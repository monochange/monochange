//! Workspace dependencies that a package carries into its registry.
//!
//! Discovery records are not enough here. They mark Dart development
//! dependencies as runtime ones and Python extras as development ones, and they
//! leave out npm optional dependencies, Cargo target tables, renamed crates, and
//! versions inherited from `[workspace.dependencies]`.

use std::collections::BTreeSet;
use std::path::Path;

use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PACKAGE_DEPENDENCY_NAME_METADATA_KEY;
use monochange_core::PackageRecord;
use toml_edit::DocumentMut;
use toml_edit::Item;

use crate::cohort_constraints::parse_toml;
use crate::cohort_constraints::published_python_constraints;
use crate::sync::read_manifest;

/// Manifest sections that never reach consumers of the published package.
const DEVELOPMENT_SECTIONS: &[&str] = &["dev_dependencies", "group.dependencies"];

/// A dependency on another workspace package that consumers must install.
#[derive(Debug, Clone)]
pub(crate) struct PublishedDependency<'a> {
	pub(crate) upstream: &'a PackageRecord,
	/// Constraint from the manifest, or `None` when it sets no version.
	pub(crate) constraint: Option<String>,
}

/// A dependency as written in a manifest.
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Requirement {
	ecosystem: Ecosystem,
	name: String,
	constraint: Option<String>,
}

/// List the workspace packages that a published `consumer` depends on, each
/// with every distinct constraint, in a stable order.
///
/// Development dependencies are left out. Swift, `CocoaPods`, and Gradle
/// manifests declare no dependencies that monochange can read.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a manifest cannot be read or parsed.
pub(crate) fn published_dependencies<'a>(
	consumer: &PackageRecord,
	packages: &'a [PackageRecord],
) -> MonochangeResult<Vec<PublishedDependency<'a>>> {
	let requirements = match consumer.ecosystem {
		Ecosystem::Cargo => cargo_requirements(consumer)?,
		Ecosystem::Npm => npm_requirements(consumer)?,
		Ecosystem::Python => python_requirements(consumer)?,
		_ => declared_requirements(consumer),
	};

	Ok(requirements
		.into_iter()
		.flat_map(|requirement| {
			packages
				.iter()
				.filter(|package| package.id != consumer.id && is_named(package, &requirement))
				.map(|upstream| {
					PublishedDependency {
						upstream,
						constraint: requirement.constraint.clone(),
					}
				})
				.collect::<Vec<_>>()
		})
		.collect())
}

fn is_named(package: &PackageRecord, requirement: &Requirement) -> bool {
	package.ecosystem == requirement.ecosystem
		&& (package.name == requirement.name
			|| package.metadata.get(PACKAGE_DEPENDENCY_NAME_METADATA_KEY)
				== Some(&requirement.name))
}

fn parse_error(path: &Path, error: impl std::fmt::Display) -> MonochangeError {
	MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
}

fn read_toml(path: &Path) -> MonochangeResult<DocumentMut> {
	parse_toml(&read_manifest(path)?).map_err(|error| parse_error(path, error))
}

fn declared_requirements(consumer: &PackageRecord) -> BTreeSet<Requirement> {
	consumer
		.declared_dependencies
		.iter()
		.filter(|dependency| {
			dependency
				.source_field
				.as_deref()
				.is_none_or(|section| !DEVELOPMENT_SECTIONS.contains(&section))
		})
		.map(|dependency| {
			requirement(
				consumer.ecosystem,
				&dependency.name,
				dependency.version_constraint.as_deref(),
			)
		})
		.collect()
}

fn python_requirements(consumer: &PackageRecord) -> MonochangeResult<BTreeSet<Requirement>> {
	let path = &consumer.manifest_path;
	let contents = read_manifest(path)?;
	let mut requirements = BTreeSet::new();

	for declared in declared_requirements(consumer) {
		let constraints = published_python_constraints(&contents, &declared.name)
			.map_err(|error| parse_error(path, error))?;

		if constraints.is_empty() {
			requirements.insert(declared);
			continue;
		}

		requirements.extend(constraints.into_iter().map(|constraint| {
			Requirement {
				ecosystem: Ecosystem::Python,
				name: declared.name.clone(),
				constraint: Some(constraint),
			}
		}));
	}

	Ok(requirements)
}

fn npm_requirements(consumer: &PackageRecord) -> MonochangeResult<BTreeSet<Requirement>> {
	let path = &consumer.manifest_path;
	let manifest = serde_json::from_str::<serde_json::Value>(&read_manifest(path)?)
		.map_err(|error| parse_error(path, error))?;

	Ok(["dependencies", "optionalDependencies", "peerDependencies"]
		.iter()
		.filter_map(|section| manifest.get(section)?.as_object())
		.flatten()
		.map(|(name, constraint)| requirement(Ecosystem::Npm, name, constraint.as_str()))
		.collect())
}

/// Resolve a dependency entry whose value can name another package, such as
/// `"types": "npm:@acme/types@^1.0.0"`.
fn requirement(ecosystem: Ecosystem, key: &str, constraint: Option<&str>) -> Requirement {
	let schemes = [
		("npm:", Ecosystem::Npm),
		("jsr:", Ecosystem::Deno),
		("workspace:", ecosystem),
	];
	let protocol = schemes.iter().find_map(|(scheme, ecosystem)| {
		let target = constraint?.strip_prefix(scheme)?;

		Some((*scheme, *ecosystem, target.trim_start_matches('/')))
	});
	let Some((scheme, ecosystem, target)) = protocol else {
		return Requirement {
			ecosystem,
			name: key.to_string(),
			constraint: constraint.map(ToString::to_string),
		};
	};

	let (name, range) = split_package_target(target);
	let keep_scheme = if scheme == "workspace:" { scheme } else { "" };

	// `workspace:packages/ui` is a path and `npm:^1.0.0` a range for `key`.
	let (name, range) = match (name, range) {
		(Some(name), Some(range)) => (name, range),
		(Some(name), None) if keep_scheme.is_empty() => (name, ""),
		_ => (key, target),
	};

	Requirement {
		ecosystem,
		name: name.to_string(),
		constraint: Some(format!("{keep_scheme}{range}")),
	}
}

/// Split `@acme/api@^1.0.0/module` into its package name and range.
fn split_package_target(target: &str) -> (Option<&str>, Option<&str>) {
	if !target.starts_with(|character: char| character == '@' || character.is_ascii_alphabetic()) {
		return (None, Some(target));
	}

	// Skip the `@` that starts a scope.
	let range_start = target
		.char_indices()
		.skip(1)
		.find(|(_, character)| *character == '@');

	if let Some((index, _)) = range_start {
		let (name, versioned) = target.split_at(index);
		let range = versioned.trim_start_matches('@');

		return (Some(name), range.split('/').next());
	}

	let segments = if target.starts_with('@') { 2 } else { 1 };
	let name_end = target
		.match_indices('/')
		.nth(segments - 1)
		.map_or(target.len(), |(index, _)| index);

	(Some(&target[..name_end]), None)
}

fn cargo_requirements(consumer: &PackageRecord) -> MonochangeResult<BTreeSet<Requirement>> {
	let manifest = read_toml(&consumer.manifest_path)?;
	let root_path = consumer.workspace_root.join("Cargo.toml");
	let root = if root_path.is_file() {
		Some(read_toml(&root_path)?)
	} else {
		None
	};
	let inherited = root
		.as_ref()
		.and_then(|root| root.get("workspace")?.get("dependencies"));
	let targets = manifest
		.get("target")
		.and_then(Item::as_table_like)
		.into_iter()
		.flat_map(|targets| targets.iter().map(|(_, target)| target));

	Ok(std::iter::once(manifest.as_item())
		.chain(targets)
		.flat_map(|parent| {
			["dependencies", "build-dependencies"]
				.into_iter()
				.filter_map(|section| parent.get(section)?.as_table_like())
		})
		.flat_map(|section| section.iter())
		.map(|(key, entry)| {
			let inherits = entry.get("workspace").and_then(Item::as_bool) == Some(true);
			let source = inherited
				.filter(|_| inherits)
				.and_then(|dependencies| dependencies.get(key))
				.unwrap_or(entry);
			let version = source
				.as_str()
				.or_else(|| source.get("version").and_then(Item::as_str));

			Requirement {
				ecosystem: Ecosystem::Cargo,
				// `alias = { package = "name" }` renames a dependency.
				name: source
					.get("package")
					.and_then(Item::as_str)
					.unwrap_or(key)
					.to_string(),
				constraint: version.map(ToString::to_string),
			}
		})
		.collect())
}

#[cfg(test)]
#[path = "__tests__/cohort_dependencies_tests.rs"]
mod tests;
