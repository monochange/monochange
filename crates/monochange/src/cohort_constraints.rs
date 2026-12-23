//! Dependency constraints on a package that another cohort releases.
//!
//! Each constraint is judged and rewritten on its own. A manifest can require
//! the same package several times, for example with a narrow range for
//! production and a wide one for development, and only the ranges that exclude
//! the new version may change.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::VersionStrategy;
use semver::Version;
use semver::VersionReq;
use toml_edit::DocumentMut;
use toml_edit::Item;
use toml_edit::TableLike;
use toml_edit::Value;

use crate::sync::extract_python_version_constraint;
use crate::sync::normalize_python_package_name;
use crate::sync::parse_python_dependency_name;
use crate::sync::target_constraint;

/// How a constraint relates to a new version.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Fit {
	Accepts,
	Excludes,
	/// Not a range monochange can compare, such as a tag or a Git URL.
	Unknown,
}

/// Constraints in one manifest that do not clearly accept a new version.
#[derive(Debug, Default)]
pub(crate) struct ConstraintReview {
	/// The manifest with every excluding range replaced. `None` when no range
	/// needs a change, or when the ecosystem needs more than a new range.
	pub(crate) updated: Option<String>,
	/// Constraints that exclude the version.
	pub(crate) excluding: BTreeSet<String>,
	/// Constraints that could not be compared with the version.
	pub(crate) unknown: BTreeSet<String>,
}

impl ConstraintReview {
	/// Judge `constraint` and return its replacement when it must change.
	fn replacement(
		&mut self,
		ecosystem: Ecosystem,
		dependency_name: &str,
		constraint: &str,
		version: &Version,
	) -> Option<String> {
		let specifier = Specifier::parse(constraint);

		match specifier.fit(ecosystem, dependency_name, version) {
			Fit::Accepts => None,

			Fit::Unknown => {
				self.unknown.insert(constraint.to_string());
				None
			}

			Fit::Excludes => {
				self.excluding.insert(constraint.to_string());
				let range =
					target_constraint(ecosystem, &version.to_string(), VersionStrategy::Default);

				Some(format!("{}{range}{}", specifier.prefix, specifier.suffix))
			}
		}
	}
}

/// Whether the published versions of a package satisfy a requirement on it.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum Availability {
	Available,
	Missing,
	/// The requirement or the published versions cannot be compared.
	Unknown,
}

/// Return the range that consumers see once `constraint` is published, or
/// `None` when it needs a workspace version that is not known.
///
/// Package managers replace `workspace:` ranges with the version the dependency
/// has in the workspace when they publish.
pub(crate) fn published_range(
	constraint: Option<&str>,
	workspace_version: Option<&Version>,
) -> Option<String> {
	let constraint = constraint.unwrap_or_default().trim();

	let Some(range) = constraint.strip_prefix("workspace:") else {
		let range = if matches!(constraint, "" | "any") {
			"*"
		} else {
			constraint
		};

		return Some(range.to_string());
	};

	match range {
		"" | "*" => Some(format!("={}", workspace_version?)),
		"^" | "~" => Some(format!("{range}{}", workspace_version?)),
		range => Some(range.to_string()),
	}
}

/// Compare a range from [`published_range`] with the versions a registry serves.
///
/// Only a comparison that covers every published version reports
/// [`Availability::Missing`].
pub(crate) fn range_availability(
	ecosystem: Ecosystem,
	range: &str,
	published: &BTreeSet<String>,
) -> Availability {
	if published.is_empty() {
		return Availability::Missing;
	}

	let exact = range.trim_start_matches('=').trim();
	let mut comparable = true;

	for text in published {
		let fit = parse_published_version(text).map_or(Fit::Unknown, |version| {
			range_fit(ecosystem, range, &version)
		});

		if fit == Fit::Accepts || text == exact {
			return Availability::Available;
		}

		comparable &= fit == Fit::Excludes;
	}

	if comparable {
		Availability::Missing
	} else {
		Availability::Unknown
	}
}

/// Parse a published version, filling in the components that Python allows to
/// be left out, as in `1.4`.
fn parse_published_version(text: &str) -> Option<Version> {
	let padding = match text.matches('.').count() {
		0 => ".0.0",
		1 => ".0",
		_ => "",
	};

	Version::parse(&format!("{text}{padding}")).ok()
}

/// Review the constraints on `dependency` in `consumer`'s manifest.
///
/// # Errors
///
/// Returns [`MonochangeError`] if `contents` cannot be parsed or updated.
pub(crate) fn review_constraints(
	contents: &str,
	consumer: &PackageRecord,
	dependency: &PackageRecord,
	version: &Version,
) -> MonochangeResult<ConstraintReview> {
	let ecosystem = consumer.ecosystem;
	let name = dependency.name.as_str();
	let mut review = ConstraintReview::default();

	if matches!(ecosystem, Ecosystem::Cargo | Ecosystem::Python) {
		let mut document = parse_toml(contents)?;
		let mut replace =
			|constraint: &str| review.replacement(ecosystem, name, constraint, version);

		if ecosystem == Ecosystem::Cargo {
			replace_cargo_constraints(&mut document, name, &mut replace);
		} else {
			replace_python_constraints(&mut document, name, &mut replace);
		}

		if !review.excluding.is_empty() {
			review.updated = Some(document.to_string());
		}

		return Ok(review);
	}

	// The other manifests hold a package at most once per section.
	let mut updated = contents.to_string();

	for declared in &consumer.declared_dependencies {
		let (Some(constraint), Some(section)) =
			(&declared.version_constraint, &declared.source_field)
		else {
			continue;
		};

		if declared.name != name {
			continue;
		}

		let Some(replacement) = review.replacement(ecosystem, name, constraint, version) else {
			continue;
		};
		let replacements = BTreeMap::from([(name.to_string(), replacement)]);
		let fields = [section.as_str()];

		updated = match ecosystem {
			Ecosystem::Npm | Ecosystem::Deno => {
				monochange_core::update_json_manifest_text(&updated, None, &fields, &replacements)?
			}
			Ecosystem::Dart => {
				monochange_dart::update_manifest_text(&updated, None, &fields, &replacements)?
			}
			// A Go module changes its import path with its major version, so a
			// new number alone would point at a module that does not exist.
			_ => continue,
		};
		review.updated = Some(updated.clone());
	}

	Ok(review)
}

/// Point the root `[workspace.dependencies]` entries for `name` that exclude
/// `version` at it, or return `None` when nothing has to change.
///
/// # Errors
///
/// Returns [`MonochangeError`] if `contents` cannot be parsed.
pub(crate) fn update_cargo_workspace_dependencies(
	contents: &str,
	name: &str,
	version: &Version,
) -> MonochangeResult<Option<String>> {
	let mut document = parse_toml(contents)?;
	let mut review = ConstraintReview::default();

	if let Some(dependencies) = document
		.get_mut("workspace")
		.and_then(|workspace| table_mut(workspace, "dependencies"))
	{
		replace_in_cargo_table(dependencies, name, &mut |constraint| {
			review.replacement(Ecosystem::Cargo, name, constraint, version)
		});
	}

	Ok((!review.excluding.is_empty()).then(|| document.to_string()))
}

pub(crate) fn parse_toml(contents: &str) -> MonochangeResult<DocumentMut> {
	contents
		.parse()
		.map_err(|error: toml_edit::TomlError| MonochangeError::Config(error.to_string()))
}

fn table_mut<'a>(item: &'a mut Item, key: &str) -> Option<&'a mut dyn TableLike> {
	item.as_table_like_mut()?.get_mut(key)?.as_table_like_mut()
}

fn replace_cargo_constraints(
	document: &mut DocumentMut,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	replace_in_cargo_sections(document.as_item_mut(), name, replace);

	let Some(targets) = table_mut(document.as_item_mut(), "target") else {
		return;
	};

	for (_, target) in targets.iter_mut() {
		replace_in_cargo_sections(target, name, replace);
	}
}

fn replace_in_cargo_sections(
	parent: &mut Item,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	for section in monochange_cargo::default_dependency_fields() {
		if let Some(dependencies) = table_mut(parent, section) {
			replace_in_cargo_table(dependencies, name, replace);
		}
	}
}

fn replace_in_cargo_table(
	dependencies: &mut dyn TableLike,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	for (key, entry) in dependencies.iter_mut() {
		// `alias = { package = "name" }` renames a dependency.
		let package = entry
			.get("package")
			.and_then(Item::as_str)
			.unwrap_or(key.get());

		if package == name {
			replace_in_entry(entry, replace);
		}
	}
}

fn replace_python_constraints(
	document: &mut DocumentMut,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	replace_published_python_constraints(document, name, replace);

	let name = normalize_python_package_name(name);
	let Some(groups) = poetry_table_mut(document)
		.and_then(|poetry| poetry.get_mut("group"))
		.and_then(Item::as_table_like_mut)
	else {
		return;
	};

	for (_, group) in groups.iter_mut() {
		if let Some(dependencies) = table_mut(group, "dependencies") {
			replace_in_poetry_table(dependencies, &name, replace);
		}
	}
}

fn poetry_table_mut(document: &mut DocumentMut) -> Option<&mut dyn TableLike> {
	let tool = document.as_table_mut().get_mut("tool")?;

	table_mut(tool, "poetry")
}

/// Visit the constraints that end up in a published Python package: its
/// dependencies and extras, but not its development groups.
fn replace_published_python_constraints(
	document: &mut DocumentMut,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	let name = normalize_python_package_name(name);
	let root = document.as_item_mut();

	if let Some(project) = table_mut(root, "project") {
		if let Some(requirements) = project.get_mut("dependencies") {
			replace_in_requirements(requirements, &name, replace);
		}

		if let Some(extras) = project
			.get_mut("optional-dependencies")
			.and_then(Item::as_table_like_mut)
		{
			for (_, requirements) in extras.iter_mut() {
				replace_in_requirements(requirements, &name, replace);
			}
		}
	}

	if let Some(dependencies) = poetry_table_mut(document)
		.and_then(|poetry| poetry.get_mut("dependencies"))
		.and_then(Item::as_table_like_mut)
	{
		replace_in_poetry_table(dependencies, &name, replace);
	}
}

/// Collect the constraints a published Python package puts on `name`.
///
/// # Errors
///
/// Returns [`MonochangeError`] if `contents` cannot be parsed.
pub(crate) fn published_python_constraints(
	contents: &str,
	name: &str,
) -> MonochangeResult<BTreeSet<String>> {
	let mut document = parse_toml(contents)?;
	let mut constraints = BTreeSet::new();

	replace_published_python_constraints(&mut document, name, &mut |constraint| {
		constraints.insert(constraint.to_string());
		None
	});

	Ok(constraints)
}

/// Update PEP 508 requirements, keeping extras and environment markers.
fn replace_in_requirements(
	requirements: &mut Item,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	for requirement in requirements
		.as_array_mut()
		.into_iter()
		.flat_map(toml_edit::Array::iter_mut)
	{
		if let Some(updated) = requirement
			.as_str()
			.and_then(|text| replace_in_requirement(text, name, replace))
		{
			set_string(requirement, updated);
		}
	}
}

fn replace_in_requirement(
	requirement: &str,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<String> {
	let declared = parse_python_dependency_name(requirement)?;

	if normalize_python_package_name(&declared) != name {
		return None;
	}

	let constraint = extract_python_version_constraint(requirement, &declared)?;
	let (before, after) = requirement.split_once(&constraint)?;
	let replacement = replace(&constraint)?;

	Some(format!("{before}{replacement}{after}"))
}

fn replace_in_poetry_table(
	dependencies: &mut dyn TableLike,
	name: &str,
	replace: &mut dyn FnMut(&str) -> Option<String>,
) {
	for (key, entry) in dependencies.iter_mut() {
		if normalize_python_package_name(key.get()) != name {
			continue;
		}

		// Poetry allows a list of tables, one per Python version or platform.
		let Some(alternatives) = entry.as_array_mut() else {
			replace_in_entry(entry, replace);
			continue;
		};

		for constraint in alternatives
			.iter_mut()
			.filter_map(Value::as_inline_table_mut)
			.filter_map(|table| table.get_mut("version"))
		{
			replace_in_value(constraint, replace);
		}
	}
}

/// Update a dependency written as `"range"` or `{ version = "range" }`.
fn replace_in_entry(entry: &mut Item, replace: &mut dyn FnMut(&str) -> Option<String>) {
	let constraint = if entry.is_str() {
		Some(entry)
	} else {
		entry
			.as_table_like_mut()
			.and_then(|table| table.get_mut("version"))
	};

	if let Some(constraint) = constraint.and_then(Item::as_value_mut) {
		replace_in_value(constraint, replace);
	}
}

fn replace_in_value(constraint: &mut Value, replace: &mut dyn FnMut(&str) -> Option<String>) {
	if let Some(updated) = constraint.as_str().and_then(replace) {
		set_string(constraint, updated);
	}
}

fn set_string(value: &mut Value, text: String) {
	let decor = value.decor().clone();
	*value = Value::from(text);
	*value.decor_mut() = decor;
}

/// A constraint split into its range and the text around it, such as `jsr:@acme/api@`
/// in `jsr:@acme/api@^1.0.0`.
#[derive(Debug, Eq, PartialEq)]
struct Specifier<'a> {
	prefix: &'a str,
	/// Package the specifier names, when it names one.
	package: Option<&'a str>,
	range: &'a str,
	suffix: &'a str,
}

impl<'a> Specifier<'a> {
	fn parse(constraint: &'a str) -> Self {
		let plain = Self {
			prefix: "",
			package: None,
			range: constraint,
			suffix: "",
		};

		if let Some(range) = constraint.strip_prefix("workspace:") {
			return Self {
				prefix: "workspace:",
				range,
				..plain
			};
		}

		let Some(target) = ["npm:", "jsr:"]
			.iter()
			.find_map(|scheme| constraint.strip_prefix(scheme))
			.map(|target| target.trim_start_matches('/'))
		else {
			return plain;
		};
		// Skip the `@` that starts a scope.
		let scope = usize::from(target.starts_with('@'));
		let Some((name_end, _)) = target
			.char_indices()
			.skip(scope)
			.find(|(_, character)| *character == '@')
		else {
			return Self {
				package: Some(target),
				range: "",
				..plain
			};
		};
		let (package, versioned) = target.split_at(name_end);
		let range_and_path = versioned.trim_start_matches('@');
		let (range, suffix) =
			range_and_path.split_at(range_and_path.find('/').unwrap_or(range_and_path.len()));
		let prefix = constraint.strip_suffix(range_and_path).unwrap_or_default();

		Self {
			prefix,
			package: Some(package),
			range,
			suffix,
		}
	}

	fn fit(&self, ecosystem: Ecosystem, dependency_name: &str, version: &Version) -> Fit {
		let names_another_package = self
			.package
			.is_some_and(|package| package != dependency_name);
		// These follow the package in the workspace, whatever its version.
		let follows_workspace = matches!(self.range, "" | "any")
			|| self.prefix == "workspace:" && matches!(self.range, "^" | "~")
			|| ["file:", "link:", "portal:", "@ file:"]
				.iter()
				.any(|scheme| self.range.starts_with(scheme));

		if names_another_package || follows_workspace {
			return Fit::Accepts;
		}

		range_fit(ecosystem, self.range, version)
	}
}

fn range_fit(ecosystem: Ecosystem, range: &str, version: &Version) -> Fit {
	let ranges = match ecosystem {
		Ecosystem::Cargo => vec![VersionReq::parse(range).ok()],

		// A `require` line is a minimum within one major version, and majors
		// below 2 share one import path.
		Ecosystem::Go => {
			return Version::parse(range.trim_start_matches('v')).map_or(
				Fit::Unknown,
				|required| {
					if required.major.max(1) == version.major.max(1) {
						Fit::Accepts
					} else {
						Fit::Excludes
					}
				},
			);
		}

		_ => {
			range
				.split("||")
				.map(|range| parse_range(ecosystem, range))
				.collect()
		}
	};

	if ranges.iter().flatten().any(|range| range.matches(version)) {
		Fit::Accepts
	} else if ranges.iter().all(Option::is_some) {
		Fit::Excludes
	} else {
		Fit::Unknown
	}
}

/// Parse one npm, Deno, Dart, or Python range, where whitespace or commas join
/// comparators and a version without an operator is exact.
fn parse_range(ecosystem: Ecosystem, range: &str) -> Option<VersionReq> {
	let mut comparators = Vec::new();
	let mut operator = String::new();

	for token in range
		.split(|character: char| character.is_whitespace() || character == ',')
		.filter(|token| !token.is_empty())
	{
		operator.push_str(token);

		// Allow `>= 1.0.0` as well as `>=1.0.0`.
		if !token.contains(|character: char| character.is_ascii_alphanumeric() || character == '*')
		{
			continue;
		}

		comparators.push(parse_comparator(ecosystem, &std::mem::take(&mut operator))?);
	}

	operator.is_empty().then(|| {
		VersionReq {
			comparators: comparators.into_iter().flatten().collect(),
		}
	})
}

fn parse_comparator(ecosystem: Ecosystem, token: &str) -> Option<Vec<semver::Comparator>> {
	let normalized = match token {
		// Python's compatible release: `~=1.4.2` allows `1.4.*` and `~=1.4`
		// allows `1.*`, also below 1.0.
		_ if ecosystem == Ecosystem::Python && token.starts_with("~=") => {
			let version = token.trim_start_matches("~=");

			match version.split('.').collect::<Vec<_>>().as_slice() {
				[major, _] => format!(">={version}, <{}", major.parse::<u64>().ok()? + 1),
				_ => format!("~{version}"),
			}
		}
		_ if token.starts_with("==") => format!("={}", token.trim_start_matches('=')),
		_ if token.starts_with(|character: char| character.is_ascii_digit()) => format!("={token}"),
		_ => token.to_string(),
	};
	let range = VersionReq::parse(&normalized).ok()?;

	Some(range.comparators)
}

#[cfg(test)]
#[path = "__tests__/cohort_constraints_tests.rs"]
mod tests;
