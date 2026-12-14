#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeNpmCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_npm` discovers npm-family packages and normalizes them for shared planning.
//!
//! Reach for this crate when you want one adapter for npm, pnpm, Yarn, and Bun workspaces that emits `monochange_core` package and dependency records.
//!
//! ## Why use it?
//!
//! - discover several JavaScript package-manager layouts with one crate, including Yarn Classic and Berry workspaces
//! - normalize workspace metadata into the same graph used by the rest of `monochange`
//! - capture dependency edges from `package.json` and `pnpm-workspace.yaml`
//!
//! ## Best for
//!
//! - scanning JavaScript or TypeScript monorepos into normalized package records
//! - supporting npm, pnpm, Yarn, and Bun with one discovery surface
//! - feeding JS workspace topology into shared planning code
//!
//! ## Public entry points
//!
//! - `discover_npm_packages(root)` discovers npm, pnpm, Yarn, and Bun workspaces plus standalone packages
//! - `NpmAdapter` exposes the shared adapter interface
//!
//! ## Scope
//!
//! - `package.json` workspaces
//! - `pnpm-workspace.yaml`
//! - direct lockfile rewrites for `package-lock.json`, `pnpm-lock.yaml` (single- and two-document pnpm 12 layouts), `yarn.lock` (Classic and Berry), `bun.lock`, and `bun.lockb`
//! - normalized dependency extraction
//! <!-- {/monochangeNpmCrateDocs} -->
pub mod analysis;
pub mod lints;
mod typescript;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::RwLock;

pub use analysis::NpmSemanticAnalyzer;
pub use analysis::NpmSemanticAnalyzerSession;
pub use analysis::semantic_analyzer;
pub use analysis::semantic_analyzer_session;
use monochange_core::AdapterDiscovery;
use monochange_core::DependencyKind;
use monochange_core::DependencySyncChange;
use monochange_core::DiscoveryPathFilter;
use monochange_core::Ecosystem;
use monochange_core::EcosystemAdapter;
use monochange_core::GitHubTrustContext;
use monochange_core::LockfileCommandExecution;
use monochange_core::ManifestFileUpdate;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageDependency;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use monochange_core::RegistryKind;
use monochange_core::ReleasePlan;
use monochange_core::ShellConfig;
use monochange_core::SourceConfiguration;
use monochange_core::VersionStrategy;
use monochange_core::WorkspaceDiscoveryScan;
use monochange_core::normalize_path;
use monochange_core::relative_to_root;
use monochange_publish::CommandSpec;
use monochange_publish::PublishRequest;
use monochange_publish::render_command;
use semver::Version;
use serde_json::Value;
use serde_yaml_ng::Value as YamlValue;
use walkdir::WalkDir;

pub const PACKAGE_JSON_FILE: &str = "package.json";
pub const PNPM_WORKSPACE_FILE: &str = "pnpm-workspace.yaml";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum NpmVersionedFileKind {
	Manifest,
	PackageLock,
	PnpmLock,
	YarnLock,
	BunLock,
	BunLockBinary,
}

/// Classify an npm-family versioned file path.
pub fn supported_versioned_file_kind(path: &Path) -> Option<NpmVersionedFileKind> {
	let file_name = path
		.file_name()
		.and_then(|name| name.to_str())
		.unwrap_or_default();

	match file_name {
		"package-lock.json" => Some(NpmVersionedFileKind::PackageLock),
		"pnpm-lock.yaml" => Some(NpmVersionedFileKind::PnpmLock),
		"yarn.lock" => Some(NpmVersionedFileKind::YarnLock),
		"bun.lock" => Some(NpmVersionedFileKind::BunLock),
		"bun.lockb" => Some(NpmVersionedFileKind::BunLockBinary),

		_ if path.extension().and_then(|ext| ext.to_str()) == Some("json") => {
			Some(NpmVersionedFileKind::Manifest)
		}

		_ => None,
	}
}

/// Discover lockfiles that should be refreshed for `package`.
pub fn discover_lockfiles(package: &PackageRecord) -> Vec<PathBuf> {
	let manifest_dir = package
		.manifest_path
		.parent()
		.map_or_else(|| package.workspace_root.clone(), Path::to_path_buf);
	let scope = if manifest_dir == package.workspace_root {
		manifest_dir.clone()
	} else {
		package.workspace_root.clone()
	};

	let candidate_names = [
		"pnpm-lock.yaml",
		"package-lock.json",
		"yarn.lock",
		"bun.lock",
		"bun.lockb",
	];

	let mut discovered = candidate_names
		.iter()
		.map(|name| scope.join(name))
		.filter(|path| path.exists())
		.collect::<Vec<_>>();

	if discovered.is_empty() && scope != manifest_dir {
		discovered.extend(
			candidate_names
				.iter()
				.map(|name| manifest_dir.join(name))
				.filter(|path| path.exists()),
		);
	}

	discovered
}

/// Return the default lockfile refresh commands for `package`.
pub fn default_lockfile_commands(package: &PackageRecord) -> Vec<LockfileCommandExecution> {
	discover_lockfiles(package)
		.into_iter()
		.map(|lockfile| {
			let file_name = lockfile
				.file_name()
				.and_then(|name| name.to_str())
				.unwrap_or_default();
			let command = if file_name == "package-lock.json" {
				"npm install --package-lock-only"
			} else if file_name == "pnpm-lock.yaml" {
				"pnpm install --lockfile-only"
			} else if file_name == "yarn.lock" {
				"yarn install --mode=update-lockfile"
			} else {
				"bun install --lockfile-only"
			};

			LockfileCommandExecution {
				command: command.to_string(),
				cwd: lockfile
					.parent()
					.unwrap_or(&package.workspace_root)
					.to_path_buf(),
				shell: ShellConfig::None,
			}
		})
		.collect()
}

/// Update dependency sections inside a parsed `package.json`-style value.
pub fn update_json_dependency_fields(
	value: &mut Value,
	fields: &[&str],
	versioned_deps: &BTreeMap<String, String>,
) {
	for field in fields {
		if let Some(section) = value.get_mut(*field).and_then(Value::as_object_mut) {
			for (dep_name, dep_version) in versioned_deps {
				if section.contains_key(dep_name) {
					section.insert(dep_name.clone(), Value::String(dep_version.clone()));
				}
			}
		}
	}
}

/// Update versions embedded in a parsed `package-lock.json` document.
pub fn update_package_lock(
	value: &mut Value,
	package_paths_by_name: &BTreeMap<String, PathBuf>,
	raw_versions: &BTreeMap<String, String>,
) {
	if let Some(root_name) = value.get("name").and_then(Value::as_str)
		&& let Some(version) = raw_versions.get(root_name)
		&& let Some(obj) = value.as_object_mut()
	{
		obj.insert("version".to_string(), Value::String(version.clone()));
	}

	if let Some(packages) = value.get_mut("packages").and_then(Value::as_object_mut) {
		for (entry_path, entry_value) in packages {
			let Some(entry_object) = entry_value.as_object_mut() else {
				continue;
			};

			if let Some(name) = entry_object.get("name").and_then(Value::as_str) {
				let Some(version) = raw_versions.get(name) else {
					continue;
				};

				entry_object.insert("version".to_string(), Value::String(version.clone()));
				continue;
			}

			for (name, package_dir) in package_paths_by_name {
				if entry_path == &package_dir.to_string_lossy()
					&& let Some(version) = raw_versions.get(name)
				{
					entry_object.insert("version".to_string(), Value::String(version.clone()));
				}
			}
		}
	}

	if let Some(dependencies) = value.get_mut("dependencies").and_then(Value::as_object_mut) {
		for (name, version) in raw_versions {
			if let Some(entry) = dependencies.get_mut(name).and_then(Value::as_object_mut) {
				entry.insert("version".to_string(), Value::String(version.clone()));
			}
		}
	}
}

fn uses_workspace_reference(text: &str) -> bool {
	text.starts_with("link:") || text.starts_with("workspace:")
}

/// Update versions embedded in a parsed `pnpm-lock.yaml` mapping.
pub fn update_pnpm_lock(
	mapping: &mut serde_yaml_ng::Mapping,
	raw_versions: &BTreeMap<String, String>,
) {
	for section_name in ["importers", "packages", "snapshots"] {
		let Some(serde_yaml_ng::Value::Mapping(section)) =
			mapping.get_mut(serde_yaml_ng::Value::String(section_name.to_string()))
		else {
			continue;
		};

		for value in section.values_mut() {
			let Some(entry_mapping) = value.as_mapping_mut() else {
				continue;
			};

			for dependency_field in [
				"dependencies",
				"devDependencies",
				"optionalDependencies",
				"peerDependencies",
			] {
				let Some(serde_yaml_ng::Value::Mapping(dependencies)) = entry_mapping
					.get_mut(serde_yaml_ng::Value::String(dependency_field.to_string()))
				else {
					continue;
				};

				for (name, version) in raw_versions {
					let key = serde_yaml_ng::Value::String(name.clone());
					let Some(entry) = dependencies.get_mut(&key) else {
						continue;
					};

					let Some(text) = entry.as_str() else {
						if let Some(entry_mapping) = entry.as_mapping_mut() {
							let version_key = serde_yaml_ng::Value::String("version".to_string());

							if let Some(version_value) = entry_mapping.get_mut(&version_key)
								&& let Some(text) = version_value.as_str()
								&& !uses_workspace_reference(text)
							{
								*version_value = serde_yaml_ng::Value::String(version.clone());
							}
						}

						continue;
					};

					if !uses_workspace_reference(text) {
						*entry = serde_yaml_ng::Value::String(version.clone());
					}
				}
			}
		}
	}
}

/// Update `pnpm-lock.yaml` text in place using direct YAML-aware replacements.
///
/// # Why multi-document handling exists
///
/// pnpm 12 may write the lockfile as two YAML documents: an env document with
/// `configDependencies` and `packageManagerDependencies` first, followed by the
/// main project lockfile. Both documents declare the same `lockfileVersion` and
/// separate at a `---` marker. Single-document YAML parsers reject that layout,
/// which forced every pnpm 12 release to regenerate the lockfile with
/// `pnpm install --lockfile-only` instead of rewriting it directly. Every
/// top-level section occurrence is scanned so pinned versions update in all
/// documents while formatting, ordering, and the separator stay untouched.
#[must_use = "the lockfile update result must be checked"]
pub fn update_pnpm_lock_text(
	contents: &str,
	raw_versions: &BTreeMap<String, String>,
) -> MonochangeResult<String> {
	validate_pnpm_lock_documents(contents)?;
	Ok(update_pnpm_lock_text_validated(contents, raw_versions))
}

/// Validate `pnpm-lock.yaml` documents once so batched updates can call
/// [`update_pnpm_lock_text_validated`] without re-parsing the full YAML stream
/// for each package update.
pub fn validate_pnpm_lock_text(contents: &str) -> MonochangeResult<()> {
	validate_pnpm_lock_documents(contents)
}

/// Update an already-validated `pnpm-lock.yaml` text in place.
#[must_use]
pub fn update_pnpm_lock_text_validated(
	contents: &str,
	raw_versions: &BTreeMap<String, String>,
) -> String {
	let line_ranges = yaml_line_ranges(contents);
	let mut replacements = Vec::<((usize, usize), String)>::new();

	for section_name in ["importers", "packages", "snapshots"] {
		for section_index in find_yaml_key_lines(contents, &line_ranges, 0, section_name) {
			collect_pnpm_section_replacements(
				contents,
				&line_ranges,
				section_index,
				raw_versions,
				&mut replacements,
			);
		}
	}

	if replacements.is_empty() {
		return contents.to_string();
	}

	replacements.sort_by_key(|right| std::cmp::Reverse(right.0.0));
	let mut updated = contents.to_string();

	for ((start, end), replacement) in replacements {
		updated.replace_range(start..end, &replacement);
	}

	updated
}

/// Validate that a pnpm lockfile parses as one or more YAML documents.
///
/// pnpm 12 lockfiles are multi-document YAML, so the whole stream is checked
/// instead of only the first document.
fn validate_pnpm_lock_documents(contents: &str) -> MonochangeResult<()> {
	use serde::Deserialize;

	for document in serde_yaml_ng::Deserializer::from_str(contents) {
		serde_yaml_ng::Value::deserialize(document).map_err(|error| {
			MonochangeError::Config(format!("failed to parse pnpm lock yaml: {error}"))
		})?;
	}

	Ok(())
}

fn collect_pnpm_section_replacements(
	contents: &str,
	line_ranges: &[(usize, usize)],
	section_index: usize,
	raw_versions: &BTreeMap<String, String>,
	replacements: &mut Vec<((usize, usize), String)>,
) {
	let Some(section) = line_ranges
		.get(section_index)
		.and_then(|range| parse_yaml_line(contents, *range))
	else {
		return;
	};
	let mut index = section_index + 1;

	while let Some(range) = line_ranges.get(index) {
		let Some(line) = parse_yaml_line(contents, *range) else {
			index += 1;
			continue;
		};

		if line.indent <= section.indent {
			break;
		}

		let entry_indent = line.indent;
		index += 1;

		while let Some(nested_range) = line_ranges.get(index) {
			let Some(nested_line) = parse_yaml_line(contents, *nested_range) else {
				index += 1;
				continue;
			};

			if nested_line.indent <= entry_indent {
				break;
			}

			if is_pnpm_dependency_field(&nested_line.key) {
				collect_pnpm_dependency_replacements(
					contents,
					line_ranges,
					index,
					raw_versions,
					replacements,
				);
			}

			index += 1;
		}
	}
}

fn collect_pnpm_dependency_replacements(
	contents: &str,
	line_ranges: &[(usize, usize)],
	section_index: usize,
	raw_versions: &BTreeMap<String, String>,
	replacements: &mut Vec<((usize, usize), String)>,
) {
	let Some(section) = line_ranges
		.get(section_index)
		.and_then(|range| parse_yaml_line(contents, *range))
	else {
		return;
	};
	let mut index = section_index + 1;

	while let Some(range) = line_ranges.get(index) {
		let Some(line) = parse_yaml_line(contents, *range) else {
			index += 1;
			continue;
		};

		if line.indent <= section.indent {
			break;
		}

		let Some(version) = raw_versions.get(line.key.as_ref()) else {
			index += 1;
			continue;
		};

		if let Some(value_span) = line.value_span {
			push_pnpm_scalar_replacement(contents, value_span, version, replacements);
			index += 1;
			continue;
		}

		let dependency_indent = line.indent;
		index += 1;

		while let Some(nested_range) = line_ranges.get(index) {
			let Some(nested_line) = parse_yaml_line(contents, *nested_range) else {
				index += 1;
				continue;
			};

			if nested_line.indent <= dependency_indent {
				break;
			}

			if nested_line.key == "version" {
				if let Some(value_span) = nested_line.value_span {
					push_pnpm_scalar_replacement(contents, value_span, version, replacements);
				}

				break;
			}

			index += 1;
		}
	}
}

fn push_pnpm_scalar_replacement(
	contents: &str,
	span: (usize, usize),
	version: &str,
	replacements: &mut Vec<((usize, usize), String)>,
) {
	let Some(existing) = contents.get(span.0..span.1) else {
		return;
	};

	if !yaml_scalar_is_updatable(existing) {
		return;
	}

	let replacement = render_yaml_scalar(existing, version);

	if replacement != existing {
		replacements.push((span, replacement));
	}
}

fn yaml_scalar_is_updatable(existing: &str) -> bool {
	let trimmed = existing.trim();
	if trimmed.is_empty() {
		return false;
	}
	let unquoted = if let Some(inner) = trimmed
		.strip_prefix('\'')
		.and_then(|value| value.strip_suffix('\''))
	{
		inner
	} else if let Some(inner) = trimmed
		.strip_prefix('"')
		.and_then(|value| value.strip_suffix('"'))
	{
		inner
	} else if matches!(
		trimmed,
		"~" | "null" | "Null" | "NULL" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
	) || trimmed.starts_with(['[', '{', '|', '>', '&', '*'])
	{
		return false;
	} else {
		trimmed
	};
	!unquoted.starts_with("link:") && !unquoted.starts_with("workspace:")
}

/// Update `yarn.lock` text in place for Yarn Classic (v1) and Berry lockfiles.
///
/// # Why the entry scan is format-aware
///
/// Classic lockfiles pin each entry with `version "1.2.3"` while Berry writes
/// `version: 1.2.3` under a quoted descriptor key such as
/// `"@acme/api@npm:^1.0.0"`. Both layouts are line oriented, so the updater
/// walks top-level entry headers, resolves the package name from the first
/// `name@range` descriptor, and rewrites only that entry's `version` value.
/// Workspace-resolved entries keep their `0.0.0-use.local` placeholder, and
/// comments, key ordering, checksums, and quoting stay untouched because the
/// replacement span targets the value alone.
pub fn update_yarn_lock(contents: &str, raw_versions: &BTreeMap<String, String>) -> String {
	let line_ranges = yaml_line_ranges(contents);
	let mut replacements = Vec::<((usize, usize), String)>::new();
	let mut index = 0usize;

	while let Some(range) = line_ranges.get(index) {
		let Some(header) = parse_yarn_entry_header(contents, *range) else {
			index += 1;
			continue;
		};
		index += 1;

		if header.workspace_resolved {
			continue;
		}

		let Some(version) = raw_versions.get(header.package_name) else {
			continue;
		};
		collect_yarn_entry_version_replacement(
			contents,
			&line_ranges,
			index,
			version,
			&mut replacements,
		);
	}

	replacements.sort_by_key(|right| std::cmp::Reverse(right.0.0));
	let mut updated = contents.to_string();

	for ((start, end), replacement) in replacements {
		updated.replace_range(start..end, &replacement);
	}

	updated
}

struct YarnEntryHeader<'a> {
	package_name: &'a str,
	workspace_resolved: bool,
}

/// Parse an indent-0 lockfile entry header such as `"lodash@^4.0.0":`.
fn parse_yarn_entry_header(contents: &str, range: (usize, usize)) -> Option<YarnEntryHeader<'_>> {
	let line = contents.get(range.0..range.1)?;
	let trimmed = line.trim_start_matches([' ', '\t']);

	if trimmed.is_empty() || trimmed.starts_with('#') {
		return None;
	}

	let indent = line.len() - trimmed.len();

	if indent != 0 || !trimmed.ends_with(':') {
		return None;
	}

	let specifiers = trimmed.strip_suffix(':')?;

	let first_specifier = specifiers.split(',').next()?.trim();
	let package_name = yarn_specifier_package_name(first_specifier)?;
	Some(YarnEntryHeader {
		package_name,
		workspace_resolved: specifiers.contains("workspace:"),
	})
}

/// Extract the package name from a `name@range` specifier.
///
/// The first `@` after position 0 separates name and range, so scoped names
/// (`@acme/api@^1.0.0`) and protocol descriptors (`name@npm:1.2.3`,
/// `name@workspace:packages/name`) resolve alike.
fn yarn_specifier_package_name(specifier: &str) -> Option<&str> {
	let specifier = specifier.strip_prefix('"').unwrap_or(specifier);
	let specifier = specifier.strip_suffix('"').unwrap_or(specifier);

	if specifier.is_empty() {
		return None;
	}

	match specifier
		.char_indices()
		.find(|(index, character)| *index > 0 && *character == '@')
	{
		Some((index, _)) => specifier.get(..index),
		None => Some(specifier),
	}
}

/// Rewrite the first `version` line that belongs to the entry starting at
/// `entry_start` and stop at the next top-level entry header.
fn collect_yarn_entry_version_replacement(
	contents: &str,
	line_ranges: &[(usize, usize)],
	entry_start: usize,
	version: &str,
	replacements: &mut Vec<((usize, usize), String)>,
) {
	let mut index = entry_start;

	while let Some(range) = line_ranges.get(index) {
		index += 1;
		// Line spans come from `yaml_line_ranges`, so slicing them back out of
		// the same text always succeeds; an empty slice simply reads as a
		// blank line.
		let line = contents.get(range.0..range.1).unwrap_or_default();
		let trimmed = line.trim_start_matches([' ', '\t']);

		if trimmed.is_empty() || trimmed.starts_with('#') {
			continue;
		}

		let indent = line.len() - trimmed.len();

		if indent == 0 {
			return;
		}

		let Some(value_offset) = yarn_version_value_offset(trimmed) else {
			continue;
		};
		let value = trimmed.get(value_offset..).unwrap_or_default();

		if value.is_empty() {
			continue;
		}

		let span = (
			range.0 + indent + value_offset,
			range.0 + indent + value_offset + yarn_version_value_end(value),
		);
		let existing = contents.get(span.0..span.1).unwrap_or_default();
		let replacement = render_yaml_scalar(existing, version);

		if replacement != existing {
			replacements.push((span, replacement));
		}

		return;
	}
}

/// Offset of the version value inside a Classic `version "1.2.3"` or Berry
/// `version: 1.2.3` line, relative to the trimmed line.
fn yarn_version_value_offset(trimmed: &str) -> Option<usize> {
	let (key_length, after_key) = if let Some(rest) = trimmed.strip_prefix("version:") {
		("version:".len(), rest)
	} else {
		let rest = trimmed.strip_prefix("version")?;

		if !rest.starts_with([' ', '\t']) {
			return None;
		}

		("version".len(), rest)
	};

	let whitespace = after_key.len() - after_key.trim_start_matches([' ', '\t']).len();

	Some(key_length + whitespace)
}

/// Length of the version value at the start of `value`, quotes included.
fn yarn_version_value_end(value: &str) -> usize {
	if let Some(quote) = value
		.chars()
		.next()
		.filter(|quote| *quote == '"' || *quote == '\'')
	{
		return value
			.get(1..)
			.and_then(|rest| rest.find(quote))
			.map_or(value.len(), |end| end + 2);
	}
	value.trim_end_matches([' ', '\t']).len()
}

fn is_pnpm_dependency_field(key: &str) -> bool {
	matches!(
		key,
		"dependencies" | "devDependencies" | "optionalDependencies" | "peerDependencies"
	)
}

fn yaml_line_ranges(contents: &str) -> Vec<(usize, usize)> {
	let mut ranges = Vec::new();
	let mut start = 0usize;

	for (index, ch) in contents.char_indices() {
		if ch == '\n' {
			ranges.push((start, index));
			start = index + 1;
		}
	}

	if start <= contents.len() {
		ranges.push((start, contents.len()));
	}

	ranges
}

fn find_yaml_key_lines(
	contents: &str,
	line_ranges: &[(usize, usize)],
	indent: usize,
	key: &str,
) -> Vec<usize> {
	line_ranges
		.iter()
		.enumerate()
		.filter_map(|(index, range)| {
			parse_yaml_line(contents, *range)
				.is_some_and(|line| line.indent == indent && line.key == key)
				.then_some(index)
		})
		.collect()
}

struct ParsedYamlLine<'a> {
	indent: usize,
	key: Cow<'a, str>,
	value_span: Option<(usize, usize)>,
}

/// Strip YAML quoting from a line key so bare and quoted keys resolve alike.
///
/// # Why this exists
///
/// pnpm quotes scoped package names (`'@acme/api':`), while the version map is
/// keyed by the bare package name. Without this the lookup misses and the
/// lockfile ships pinned to the old version even though it is reported as a
/// changed file. Only quoted keys are parsed: bare keys keep their raw text so
/// keys that are not standalone YAML scalars (for example `1.0.0`) behave
/// exactly as before.
fn unquote_yaml_key(key: &str) -> Cow<'_, str> {
	let Some(quote) = key
		.chars()
		.next()
		.filter(|quote| *quote == '\'' || *quote == '"')
	else {
		return Cow::Borrowed(key);
	};

	if key.len() < 2 || !key.ends_with(quote) {
		return Cow::Borrowed(key);
	}

	if let Some(inner) = key.get(1..key.len() - 1)
		&& ((quote == '\'' && !inner.contains('\''))
			|| (quote == '"' && !inner.contains(['\\', '"'])))
	{
		return Cow::Borrowed(inner);
	}

	serde_yaml_ng::from_str::<String>(key).map_or(Cow::Borrowed(key), Cow::Owned)
}

fn parse_yaml_line(contents: &str, range: (usize, usize)) -> Option<ParsedYamlLine<'_>> {
	let line = contents.get(range.0..range.1)?;
	let trimmed = line.trim_start_matches([' ', '\t']);

	if trimmed.is_empty() || trimmed.starts_with('#') {
		return None;
	}

	let indent = line.len() - trimmed.len();
	let colon = trimmed.find(':')?;
	let key = unquote_yaml_key(trimmed.get(..colon)?.trim());

	if key.is_empty() {
		return None;
	}

	let value_span = yaml_value_span(line, range.0, indent + colon + 1);
	Some(ParsedYamlLine {
		indent,
		key,
		value_span,
	})
}

fn yaml_value_span(
	line: &str,
	line_start: usize,
	value_start_in_line: usize,
) -> Option<(usize, usize)> {
	let suffix = line.get(value_start_in_line..)?;
	let value_offset = suffix.find(|ch: char| !matches!(ch, ' ' | '\t'))?;
	let value = suffix.get(value_offset..)?;

	if value.starts_with('#') {
		return None;
	}

	let span_start = line_start + value_start_in_line + value_offset;
	let span_end = if let Some(quote) = value
		.chars()
		.next()
		.filter(|quote| *quote == '"' || *quote == '\'')
	{
		let quote_end = find_yaml_quote_end(value, quote)?;
		span_start + quote_end + 1
	} else {
		let comment_index = value.find('#').unwrap_or(value.len());
		let trimmed_end = value
			.get(..comment_index)?
			.trim_end_matches([' ', '\t'])
			.len();
		span_start + trimmed_end
	};
	(span_end > span_start).then_some((span_start, span_end))
}

fn find_yaml_quote_end(value: &str, quote: char) -> Option<usize> {
	let mut chars = value.char_indices();
	chars.next()?;

	for (index, ch) in chars {
		if ch == quote {
			return Some(index);
		}
	}

	None
}

fn render_yaml_scalar(existing: &str, value: &str) -> String {
	if existing.starts_with('"') && existing.ends_with('"') {
		return format!("\"{value}\"");
	}

	if existing.starts_with('\'') && existing.ends_with('\'') {
		return format!("'{value}'");
	}

	value.to_string()
}

/// Update text-based Bun lockfiles by replacing package version literals.
///
/// # Why replacements are restricted to exact versions
///
/// `bun.lock` is JSONC: dependency values carry resolved pins
/// (`"left-pad": "1.3.0"`), protocol references (`"ui": "workspace:packages/ui"`),
/// ranges, and registry descriptors (`"ui": ["ui@1.3.0", ...]`). Only exact
/// semver pins and `name@version` package-map descriptors of released packages
/// are rewritten, so workspace links, ranges, aliases, and git or URL
/// references survive untouched along with the JSONC formatting (trailing
/// commas and comments).
pub fn update_bun_lock(contents: &str, raw_versions: &BTreeMap<String, String>) -> String {
	let mut replacements = Vec::<((usize, usize), String)>::new();

	for (name, version) in raw_versions {
		collect_bun_pin_replacements(contents, name, version, &mut replacements);
		collect_bun_descriptor_replacements(contents, name, version, &mut replacements);
	}

	replacements.sort_by_key(|right| std::cmp::Reverse(right.0.0));
	let mut updated = contents.to_string();

	for ((start, end), replacement) in replacements {
		updated.replace_range(start..end, &replacement);
	}

	updated
}

/// Replace `"name": "1.3.0"` pins whose current value is an exact version.
fn collect_bun_pin_replacements(
	contents: &str,
	name: &str,
	version: &str,
	replacements: &mut Vec<((usize, usize), String)>,
) {
	let key = format!("\"{name}\":");
	let mut cursor = 0usize;

	while let Some(remainder) = contents.get(cursor..) {
		let Some(key_offset) = remainder.find(&key) else {
			break;
		};
		let key_start = cursor + key_offset;
		cursor = key_start + key.len();
		let Some(value_span) = bun_string_value_span(contents, cursor) else {
			continue;
		};

		if let Some(existing) = contents.get(value_span.0..value_span.1)
			&& Version::parse(existing).is_ok()
		{
			replacements.push((value_span, version.to_string()));
		}
	}
}

/// Replace the `name@version` descriptor that opens a `"name": [...]` entry.
///
/// Workspace (`name@workspace:path`), alias, and protocol descriptors are left
/// alone because their suffix is not an exact version.
fn collect_bun_descriptor_replacements(
	contents: &str,
	name: &str,
	version: &str,
	replacements: &mut Vec<((usize, usize), String)>,
) {
	let entry = format!("\"{name}\": [\"");
	let descriptor_prefix = format!("{name}@");
	let mut cursor = 0usize;

	while let Some(remainder) = contents.get(cursor..) {
		let Some(entry_offset) = remainder.find(&entry) else {
			break;
		};
		let entry_start = cursor + entry_offset;
		let descriptor_start = entry_start + entry.len();

		cursor = descriptor_start;
		// The pattern was found inside `contents`, so slicing from its end
		// stays in bounds; a truncated tail simply has no closing quote.
		let descriptor_remainder = contents.get(descriptor_start..).unwrap_or_default();
		let Some(descriptor_end) = descriptor_remainder.find('"') else {
			continue;
		};
		let descriptor_span = (descriptor_start, descriptor_start + descriptor_end);
		let descriptor = contents
			.get(descriptor_span.0..descriptor_span.1)
			.unwrap_or_default();
		let Some(current_version) = descriptor.strip_prefix(&descriptor_prefix) else {
			continue;
		};

		if Version::parse(current_version).is_ok() {
			let version_start = descriptor_start + descriptor_prefix.len();
			replacements.push(((version_start, descriptor_span.1), version.to_string()));
		}
	}
}

/// Return the inner span of the quoted string that starts at or after `offset`.
fn bun_string_value_span(contents: &str, offset: usize) -> Option<(usize, usize)> {
	let quote_offset = contents.get(offset..)?.find('"')?;
	let value_start = offset + quote_offset + 1;
	let value_end = contents.get(value_start..)?.find('"')?;
	Some((value_start, value_start + value_end))
}

/// Update a binary `bun.lockb` file in place.
pub fn update_bun_lock_binary(
	contents: &[u8],
	old_versions: &BTreeMap<String, String>,
	raw_versions: &BTreeMap<String, String>,
) -> Vec<u8> {
	let mut updated = contents.to_vec();

	for (name, old_version) in old_versions {
		let Some(new_version) = raw_versions.get(name) else {
			continue;
		};
		let old_bytes = old_version.as_bytes();
		let new_bytes = new_version.as_bytes();

		if old_bytes == new_bytes {
			continue;
		}

		if old_bytes.is_empty() {
			continue;
		}

		let mut cursor = 0usize;

		while let Some(remaining) = updated.get(cursor..) {
			let Some(relative_index) = remaining
				.windows(old_bytes.len())
				.position(|window| window == old_bytes)
			else {
				break;
			};
			let index = cursor + relative_index;
			updated.splice(index..index + old_bytes.len(), new_bytes.iter().copied());
			cursor = index + new_bytes.len();
		}
	}

	updated
}

/// Shared npm-family ecosystem adapter.
pub struct NpmAdapter;

/// Return the shared npm-family ecosystem adapter.
#[must_use]
pub const fn adapter() -> NpmAdapter {
	NpmAdapter
}

impl EcosystemAdapter for NpmAdapter {
	fn ecosystem(&self) -> Ecosystem {
		Ecosystem::Npm
	}

	fn discover(&self, root: &Path) -> MonochangeResult<AdapterDiscovery> {
		discover_npm_packages(root)
	}

	fn uses_workspace_scan(&self) -> bool {
		true
	}

	fn discover_with_scan(
		&self,
		_root: &Path,
		scan: &WorkspaceDiscoveryScan,
	) -> MonochangeResult<AdapterDiscovery> {
		discover_npm_packages_from_manifests(
			&scan.normalized_root,
			&scan.npm_package_jsons,
			&scan.pnpm_workspaces,
		)
	}

	fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
	) -> MonochangeResult<Option<PackageRecord>> {
		load_configured_npm_package(root, package_path)
	}

	fn load_configured_batch(
		&self,
		root: &Path,
		package_paths: &[PathBuf],
	) -> MonochangeResult<Vec<Option<PackageRecord>>> {
		load_configured_npm_packages(root, package_paths)
	}

	fn supported_versioned_file_kind(&self, path: &Path) -> bool {
		supported_versioned_file_kind(path).is_some()
	}

	fn validate_versioned_file(
		&self,
		full_path: &Path,
		display_path: &str,
		custom_fields: Option<&[String]>,
	) -> MonochangeResult<()> {
		validate_versioned_file(full_path, display_path, custom_fields)
	}
}

#[tracing::instrument(skip_all)]
#[must_use = "the discovery result must be checked"]
/// Discover npm, pnpm, and Bun packages rooted at `root`.
pub fn discover_npm_packages(root: &Path) -> MonochangeResult<AdapterDiscovery> {
	// Walk the directory tree once and reuse the results for workspace
	// discovery (npm + pnpm) and standalone package discovery.
	let normalized_root = normalize_path(root);
	let (all_package_json, pnpm_workspace_manifests) = find_all_npm_manifests(&normalized_root);
	discover_npm_packages_from_manifests(
		&normalized_root,
		&all_package_json,
		&pnpm_workspace_manifests,
	)
}

pub(crate) fn discover_npm_packages_from_manifests(
	root: &Path,
	all_package_json: &[PathBuf],
	pnpm_workspace_manifests: &[PathBuf],
) -> MonochangeResult<AdapterDiscovery> {
	let (discovery, _) = discover_npm_packages_from_manifests_inner(
		root,
		all_package_json,
		pnpm_workspace_manifests,
		false,
	)?;
	Ok(discovery)
}

pub(crate) type CachedNpmManifests = HashMap<PathBuf, (String, Value)>;

pub(crate) fn discover_npm_packages_from_manifests_with_contents(
	root: &Path,
	all_package_json: &[PathBuf],
	pnpm_workspace_manifests: &[PathBuf],
) -> MonochangeResult<(AdapterDiscovery, CachedNpmManifests)> {
	discover_npm_packages_from_manifests_inner(
		root,
		all_package_json,
		pnpm_workspace_manifests,
		true,
	)
}

fn discover_npm_packages_from_manifests_inner(
	root: &Path,
	all_package_json: &[PathBuf],
	pnpm_workspace_manifests: &[PathBuf],
	retain_contents: bool,
) -> MonochangeResult<(AdapterDiscovery, CachedNpmManifests)> {
	use rayon::prelude::*;

	// Read and parse every discovered `package.json` once in parallel so
	// workspace detection, member loading, standalone loading, and lint target
	// collection share the parsed JSON instead of re-reading every manifest twice.
	let parsed_manifests = if all_package_json.len() >= 16 {
		all_package_json
			.par_iter()
			.map(|path| {
				(
					path,
					read_and_parse_package_json_value(path, retain_contents),
				)
			})
			.collect::<Vec<_>>()
	} else {
		all_package_json
			.iter()
			.map(|path| {
				(
					path,
					read_and_parse_package_json_value(path, retain_contents),
				)
			})
			.collect::<Vec<_>>()
	};

	let parsed_by_path: HashMap<&Path, &Value> = parsed_manifests
		.iter()
		.filter_map(|(path, parsed)| {
			parsed
				.as_ref()
				.ok()
				.map(|(_, value)| (path.as_path(), value))
		})
		.collect();

	let npm_workspace_manifests: Vec<(&PathBuf, &Value)> = parsed_manifests
		.iter()
		.filter_map(|(path, parsed)| {
			let (_, value) = parsed.as_ref().ok()?;
			(!workspace_patterns_from_package_json(value).is_empty()).then_some((*path, value))
		})
		.collect();

	let root_filter = (!npm_workspace_manifests.is_empty() || !pnpm_workspace_manifests.is_empty())
		.then(|| DiscoveryPathFilter::from_normalized_root(root.to_path_buf()));

	let mut included_manifests = HashSet::new();
	let mut packages = Vec::new();
	let mut warnings = Vec::new();

	for (workspace_manifest, parsed) in npm_workspace_manifests {
		let (workspace_packages, workspace_warnings) = discover_package_json_workspace_from_value(
			workspace_manifest,
			parsed,
			all_package_json,
			&parsed_by_path,
			root_filter
				.as_ref()
				.expect("root_filter initialized when workspace manifests exist"),
		)?;
		warnings.extend(workspace_warnings);

		for package in workspace_packages {
			included_manifests.insert(package.manifest_path.clone());
			packages.push(package);
		}
	}

	for workspace_manifest in pnpm_workspace_manifests {
		let (workspace_packages, workspace_warnings) = discover_pnpm_workspace_with_cache(
			workspace_manifest,
			all_package_json,
			&parsed_by_path,
			root_filter
				.as_ref()
				.expect("root_filter initialized when workspace manifests exist"),
		)?;
		warnings.extend(workspace_warnings);

		for package in workspace_packages {
			included_manifests.insert(package.manifest_path.clone());
			packages.push(package);
		}
	}

	drop(parsed_by_path);

	let mut retained_contents = if retain_contents {
		HashMap::with_capacity(parsed_manifests.len())
	} else {
		HashMap::new()
	};

	let pnpm_workspace_dirs: HashSet<&Path> = pnpm_workspace_manifests
		.iter()
		.filter_map(|path| path.parent())
		.collect();

	let mut standalone_packages = Vec::new();
	if !retain_contents && parsed_manifests.len() >= 32 {
		let built = parsed_manifests
			.into_par_iter()
			.filter(|(manifest_path, _)| !included_manifests.contains(*manifest_path))
			.map(|(manifest_path, parsed)| {
				let dir = manifest_path.parent().unwrap_or(root);
				let (_, parsed) = parsed?;
				Ok(build_npm_package_from_value(
					manifest_path,
					dir,
					detect_npm_manager_with_pnpm_dirs(dir, &pnpm_workspace_dirs),
					&parsed,
					true,
				))
			})
			.collect::<MonochangeResult<Vec<_>>>()?;
		standalone_packages.extend(built.into_iter().flatten());
	} else {
		for (manifest_path, parsed) in parsed_manifests {
			let (raw, parsed) = match parsed {
				Ok(pair) => pair,
				Err(error) => {
					if !included_manifests.contains(manifest_path) {
						return Err(error);
					}
					continue;
				}
			};
			if !included_manifests.contains(manifest_path) {
				let dir = manifest_path.parent().unwrap_or(root);
				if let Some(package) = build_npm_package_from_value(
					manifest_path,
					dir,
					detect_npm_manager_with_pnpm_dirs(dir, &pnpm_workspace_dirs),
					&parsed,
					true,
				) {
					standalone_packages.push(package);
				}
			}
			if let Some(contents) = raw {
				retained_contents.insert(manifest_path.clone(), (contents, parsed));
			}
		}
	}
	packages.extend(standalone_packages);

	normalize_package_ids(root, &mut packages);
	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);
	tracing::debug!(packages = packages.len(), "discovered npm packages");

	Ok((AdapterDiscovery { packages, warnings }, retained_contents))
}

fn read_and_parse_package_json_value(
	manifest_path: &Path,
	retain_contents: bool,
) -> MonochangeResult<(Option<String>, Value)> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	let parsed = serde_json::from_str::<Value>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})?;
	Ok((retain_contents.then_some(contents), parsed))
}

/// Load one explicitly configured npm package without recursively scanning the repo.
///
/// Performance note:
/// release planning only needs the configured package manifests. Walking the
/// entire repository is wasted work in workspaces that contain fixture package
/// trees, so higher-level code uses this helper to parse only the known package.
///
/// # Why the workspace root is resolved by walking up
///
/// Configured packages live below their workspace manifest, and lockfile
/// discovery plus manager detection read `pnpm-lock.yaml`, `yarn.lock`, and the
/// other npm-family lockfiles from the workspace root. Anchoring the record to
/// the manifest's own directory would hide those root lockfiles, so the nearest
/// ancestor declaring the workspace (`pnpm-workspace.yaml` or a `package.json`
/// with `workspaces`) becomes the root, mirroring how the cargo adapter
/// resolves its workspace manifest.
#[must_use = "the package result must be checked"]
pub fn load_configured_npm_package(
	root: &Path,
	package_path: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	load_configured_npm_package_with_caches(root, package_path, None, None)
}

/// Load a batch of explicitly configured npm packages in parallel, sharing
/// workspace-root and package-manager lookups across all packages.
#[must_use = "the package results must be checked"]
pub fn load_configured_npm_packages(
	root: &Path,
	package_paths: &[PathBuf],
) -> MonochangeResult<Vec<Option<PackageRecord>>> {
	use rayon::prelude::*;

	let workspace_root_cache: RwLock<HashMap<PathBuf, Option<PathBuf>>> =
		RwLock::new(HashMap::new());
	let manager_cache: RwLock<HashMap<PathBuf, &'static str>> = RwLock::new(HashMap::new());

	package_paths
		.par_iter()
		.map(|package_path| {
			load_configured_npm_package_with_caches(
				root,
				package_path,
				Some(&workspace_root_cache),
				Some(&manager_cache),
			)
		})
		.collect()
}

fn load_configured_npm_package_with_caches(
	root: &Path,
	package_path: &Path,
	workspace_root_cache: Option<&RwLock<HashMap<PathBuf, Option<PathBuf>>>>,
	manager_cache: Option<&RwLock<HashMap<PathBuf, &'static str>>>,
) -> MonochangeResult<Option<PackageRecord>> {
	let manifest_path =
		if package_path.file_name().and_then(|name| name.to_str()) == Some(PACKAGE_JSON_FILE) {
			package_path.to_path_buf()
		} else {
			package_path.join(PACKAGE_JSON_FILE)
		};
	let manifest_directory = manifest_path.parent().unwrap_or(root);
	let workspace_root =
		find_nearest_npm_workspace_root_cached(root, &manifest_path, workspace_root_cache)
			.unwrap_or_else(|| manifest_directory.to_path_buf());
	let manager = detect_npm_manager_cached(&workspace_root, manager_cache);
	let mut package = parse_package_json(&manifest_path, &workspace_root, manager)?;

	if let Some(package) = package.as_mut() {
		normalize_package_id(root, package);
	}

	Ok(package)
}

fn detect_npm_manager_cached(
	workspace_root: &Path,
	cache: Option<&RwLock<HashMap<PathBuf, &'static str>>>,
) -> &'static str {
	if let Some(cache) = cache
		&& let Ok(guard) = cache.read()
		&& let Some(&manager) = guard.get(workspace_root)
	{
		return manager;
	}

	let manager = detect_npm_manager(workspace_root);
	if let Some(cache) = cache
		&& let Ok(mut guard) = cache.write()
	{
		guard.insert(workspace_root.to_path_buf(), manager);
	}
	manager
}

/// Find the closest ancestor directory of `manifest_path` that declares an
/// npm-family workspace, stopping the walk at `root`.
fn find_nearest_npm_workspace_root_cached(
	root: &Path,
	manifest_path: &Path,
	cache: Option<&RwLock<HashMap<PathBuf, Option<PathBuf>>>>,
) -> Option<PathBuf> {
	let mut current = manifest_path.parent();
	let mut visited = Vec::new();
	let mut found = None;

	while let Some(directory) = current {
		if let Some(cache) = cache
			&& let Ok(guard) = cache.read()
			&& let Some(cached) = guard.get(directory)
		{
			found.clone_from(cached);
			break;
		}

		if cache.is_some() {
			visited.push(directory.to_path_buf());
		}

		if directory.join(PNPM_WORKSPACE_FILE).exists()
			|| package_json_declares_workspaces(&directory.join(PACKAGE_JSON_FILE)).unwrap_or(false)
		{
			found = Some(directory.to_path_buf());
			break;
		}

		if directory == root {
			break;
		}

		current = directory.parent();
	}

	if let Some(cache) = cache
		&& !visited.is_empty()
		&& let Ok(mut guard) = cache.write()
	{
		for dir in visited {
			guard.insert(dir, found.clone());
		}
	}

	found
}

fn normalize_package_ids(root: &Path, packages: &mut [PackageRecord]) {
	for package in packages {
		normalize_package_id(root, package);
	}
}

fn normalize_package_id(root: &Path, package: &mut PackageRecord) {
	let Some(relative_manifest) = relative_to_root(root, &package.manifest_path) else {
		return;
	};
	package.id = format!(
		"{}:{}",
		package.ecosystem.as_str(),
		relative_manifest.display()
	);
}

fn discover_package_json_workspace_from_value(
	workspace_manifest: &Path,
	parsed: &Value,
	all_package_json: &[PathBuf],
	parsed_by_path: &HashMap<&Path, &Value>,
	root_filter: &DiscoveryPathFilter,
) -> MonochangeResult<(Vec<PackageRecord>, Vec<String>)> {
	let workspace_root = workspace_manifest
		.parent()
		.unwrap_or_else(|| Path::new("."));
	let patterns = workspace_patterns_from_package_json(parsed);
	let mut warnings = Vec::new();
	let manifests: Vec<PathBuf> = expand_member_patterns(
		workspace_root,
		all_package_json,
		root_filter,
		&patterns,
		&mut warnings,
	)
	.into_iter()
	.collect();
	let manager = detect_npm_manager(workspace_root);
	let packages = manifests
		.iter()
		.map(|manifest| {
			if let Some(cached) = parsed_by_path.get(manifest.as_path()) {
				Ok(build_npm_package_from_value(
					manifest,
					workspace_root,
					manager,
					cached,
					true,
				))
			} else {
				parse_package_json(manifest, workspace_root, manager)
			}
		})
		.collect::<MonochangeResult<Vec<_>>>()?
		.into_iter()
		.flatten()
		.collect();

	Ok((packages, warnings))
}

fn discover_pnpm_workspace_with_cache(
	workspace_manifest: &Path,
	all_package_json: &[PathBuf],
	parsed_by_path: &HashMap<&Path, &Value>,
	root_filter: &DiscoveryPathFilter,
) -> MonochangeResult<(Vec<PackageRecord>, Vec<String>)> {
	let contents = fs::read_to_string(workspace_manifest).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			workspace_manifest.display()
		))
	})?;
	let parsed = serde_yaml_ng::from_str::<YamlValue>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			workspace_manifest.display()
		))
	})?;
	let workspace_root = workspace_manifest
		.parent()
		.unwrap_or_else(|| Path::new("."));
	let patterns = parsed
		.get("packages")
		.and_then(YamlValue::as_sequence)
		.map(|items| {
			items
				.iter()
				.filter_map(YamlValue::as_str)
				.map(ToString::to_string)
				.collect::<Vec<_>>()
		})
		.unwrap_or_default();
	let mut warnings = Vec::new();
	let manifests: Vec<PathBuf> = expand_member_patterns(
		workspace_root,
		all_package_json,
		root_filter,
		&patterns,
		&mut warnings,
	)
	.into_iter()
	.collect();
	let packages = manifests
		.iter()
		.map(|manifest| {
			if let Some(cached) = parsed_by_path.get(manifest.as_path()) {
				Ok(build_npm_package_from_value(
					manifest,
					workspace_root,
					"pnpm",
					cached,
					true,
				))
			} else {
				parse_package_json(manifest, workspace_root, "pnpm")
			}
		})
		.collect::<MonochangeResult<Vec<_>>>()?
		.into_iter()
		.flatten()
		.collect();

	Ok((packages, warnings))
}

fn workspace_patterns_from_package_json(parsed: &Value) -> Vec<String> {
	if let Some(array) = parsed.get("workspaces").and_then(Value::as_array) {
		return array
			.iter()
			.filter_map(Value::as_str)
			.map(ToString::to_string)
			.collect();
	}

	parsed
		.get("workspaces")
		.and_then(Value::as_object)
		.and_then(|object| object.get("packages"))
		.and_then(Value::as_array)
		.map(|items| {
			items
				.iter()
				.filter_map(Value::as_str)
				.map(ToString::to_string)
				.collect::<Vec<_>>()
		})
		.unwrap_or_default()
}

fn parse_package_json_value(manifest_path: &Path) -> MonochangeResult<Value> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	serde_json::from_str::<Value>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})
}

fn parse_package_json(
	manifest_path: &Path,
	workspace_root: &Path,
	manager: &str,
) -> MonochangeResult<Option<PackageRecord>> {
	let parsed = parse_package_json_value(manifest_path)?;
	Ok(build_npm_package_from_value(
		manifest_path,
		workspace_root,
		manager,
		&parsed,
		false,
	))
}

fn build_npm_package_from_value(
	manifest_path: &Path,
	workspace_root: &Path,
	manager: &str,
	parsed: &Value,
	already_normalized: bool,
) -> Option<PackageRecord> {
	let name = parsed.get("name").and_then(Value::as_str)?;
	let version = parsed
		.get("version")
		.and_then(Value::as_str)
		.and_then(|value| Version::parse(value).ok());
	let publish_state = if parsed.get("private").and_then(Value::as_bool) == Some(true) {
		PublishState::Private
	} else {
		PublishState::Public
	};

	let mut package = if already_normalized {
		PackageRecord::new_normalized(
			Ecosystem::Npm,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			publish_state,
		)
	} else {
		PackageRecord::new(
			Ecosystem::Npm,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			publish_state,
		)
	};
	package
		.metadata
		.insert("manager".to_string(), manager.to_string());
	package.declared_dependencies = parse_dependencies(parsed);
	Some(package)
}

fn parse_dependencies(parsed: &Value) -> Vec<PackageDependency> {
	[
		("dependencies", DependencyKind::Runtime),
		("devDependencies", DependencyKind::Development),
		("peerDependencies", DependencyKind::Peer),
	]
	.into_iter()
	.flat_map(|(section, kind)| parse_dependency_map(parsed, section, kind))
	.collect()
}

fn parse_dependency_map(
	parsed: &Value,
	section: &str,
	kind: DependencyKind,
) -> Vec<PackageDependency> {
	parsed
		.get(section)
		.and_then(Value::as_object)
		.map(|dependencies| {
			dependencies
				.iter()
				.filter_map(|(name, version)| {
					version.as_str().map(|constraint| {
						PackageDependency {
							name: name.clone(),
							kind,
							version_constraint: Some(constraint.to_string()),
							optional: false,
							source_field: Some(section.to_string()),
						}
					})
				})
				.collect::<Vec<_>>()
		})
		.unwrap_or_default()
}

fn detect_npm_manager(workspace_root: &Path) -> &'static str {
	if workspace_root.join("bun.lockb").exists() || workspace_root.join("bun.lock").exists() {
		"bun"
	} else if workspace_root.join("yarn.lock").exists() {
		"yarn"
	} else if workspace_root.join(PNPM_WORKSPACE_FILE).exists() {
		"pnpm"
	} else {
		"npm"
	}
}

fn detect_npm_manager_with_pnpm_dirs(
	workspace_root: &Path,
	pnpm_workspace_dirs: &HashSet<&Path>,
) -> &'static str {
	if workspace_root.join("bun.lockb").exists() || workspace_root.join("bun.lock").exists() {
		"bun"
	} else if workspace_root.join("yarn.lock").exists() {
		"yarn"
	} else if pnpm_workspace_dirs.contains(workspace_root) {
		"pnpm"
	} else {
		"npm"
	}
}

fn package_json_declares_workspaces(manifest_path: &Path) -> MonochangeResult<bool> {
	let parsed = parse_package_json_value(manifest_path)?;
	Ok(!workspace_patterns_from_package_json(&parsed).is_empty())
}

fn expand_member_patterns(
	root: &Path,
	all_package_json: &[PathBuf],
	filter: &DiscoveryPathFilter,
	patterns: &[String],
	warnings: &mut Vec<String>,
) -> BTreeSet<PathBuf> {
	let pattern_refs: Vec<&str> = patterns.iter().map(String::as_str).collect();
	let (manifests, unmatched) = monochange_core::match_workspace_manifests_in_scan(
		root,
		all_package_json,
		&[PACKAGE_JSON_FILE],
		&pattern_refs,
		&[],
		Some(filter),
	);
	for pattern in unmatched {
		warnings.push(format!(
			"npm workspace pattern `{pattern}` under {} matched no packages",
			root.display()
		));
	}
	manifests
}

fn find_all_npm_manifests(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
	let normalized_root = normalize_path(root);
	let filter = DiscoveryPathFilter::new(&normalized_root);
	let mut package_jsons = Vec::new();
	let mut pnpm_workspaces = Vec::new();

	for entry in WalkDir::new(&normalized_root)
		.into_iter()
		.filter_entry(|entry| {
			entry.depth() == 0
				|| !entry.file_type().is_dir()
				|| filter.should_descend_child(entry.path())
		})
		.filter_map(Result::ok)
	{
		if entry.file_type().is_dir() {
			continue;
		}
		let name = entry.file_name();
		let is_symlink = entry.file_type().is_symlink();
		if name == PACKAGE_JSON_FILE && filter.allows_file_in_allowed_dir(entry.path()) {
			let path = entry.into_path();
			package_jsons.push(if is_symlink {
				normalize_path(&path)
			} else {
				path
			});
		} else if name == PNPM_WORKSPACE_FILE && filter.allows_file_in_allowed_dir(entry.path()) {
			let path = entry.into_path();
			pnpm_workspaces.push(if is_symlink {
				normalize_path(&path)
			} else {
				path
			});
		}
	}

	(package_jsons, pnpm_workspaces)
}

pub fn write_npm_placeholder_manifest(
	dir: &Path,
	request: &PublishRequest,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<()> {
	let mut manifest = serde_json::Map::new();
	manifest.insert(
		"name".to_string(),
		Value::String(request.package_name.clone()),
	);
	manifest.insert(
		"version".to_string(),
		Value::String(request.version.clone()),
	);
	manifest.insert(
		"description".to_string(),
		Value::String(format!("Placeholder package for {}", request.package_name)),
	);

	if let Some(source) = source {
		manifest.insert(
			"repository".to_string(),
			Value::String(format!(
				"https://github.com/{}/{}",
				source.owner, source.repo
			)),
		);
	}

	fs::write(
		dir.join("package.json"),
		Value::Object(manifest).to_string(),
	)
	.map_err(|error| {
		MonochangeError::Io(format!("failed to write placeholder package.json: {error}"))
	})
}

pub fn build_npm_trust_command(
	request: &PublishRequest,
	context: &GitHubTrustContext,
) -> CommandSpec {
	let mut args = vec![
		"trust".to_string(),
		"github".to_string(),
		request.package_name.clone(),
		"--file".to_string(),
		context.workflow.clone(),
		"--repo".to_string(),
		context.repository.clone(),
		"--yes".to_string(),
	];
	append_npm_trust_environment_arg(&mut args, context.environment.as_ref());
	build_npm_cli_command(request, args)
}

pub fn render_npm_trust_command(request: &PublishRequest, context: &GitHubTrustContext) -> String {
	render_command(&build_npm_trust_command(request, context))
}

pub fn append_npm_trust_environment_arg(args: &mut Vec<String>, environment: Option<&String>) {
	let Some(environment) = environment else {
		return;
	};
	args.extend(["--env".to_string(), environment.clone()]);
}

fn build_npm_cli_command(request: &PublishRequest, args: Vec<String>) -> CommandSpec {
	if uses_pnpm_publish_manager(request) {
		let mut wrapped_args = vec!["exec".to_string(), "npm".to_string()];
		wrapped_args.extend(args);

		return CommandSpec {
			program: "pnpm".to_string(),
			args: wrapped_args,
			cwd: request.package_root.clone(),
			env: BTreeMap::new(),
			timeout: None,
		};
	}

	CommandSpec {
		program: "npm".to_string(),
		args,
		cwd: request.package_root.clone(),
		env: BTreeMap::new(),
		timeout: None,
	}
}

fn uses_pnpm_publish_manager(request: &PublishRequest) -> bool {
	request.registry == RegistryKind::Npm && request.package_manager.as_deref() == Some("pnpm")
}

/// Validate that an npm versioned file is readable and declares usable fields.
///
/// Custom fields may address a nested scalar (`metadata.bin.version`) or a
/// section, so each dotted path only has to resolve.
pub fn validate_versioned_file(
	full_path: &Path,
	display_path: &str,
	custom_fields: Option<&[String]>,
) -> MonochangeResult<()> {
	match supported_versioned_file_kind(full_path) {
		// JSON documents keep the manifest-style field validation.
		Some(NpmVersionedFileKind::Manifest | NpmVersionedFileKind::PackageLock) => {
			validate_json_versioned_file(full_path, display_path, custom_fields)
		}
		// pnpm lockfiles are validated by parsing every YAML document; their
		// updater rewrites pinned versions across sections instead of writing
		// one addressable field, so declared fields do not apply.
		Some(NpmVersionedFileKind::PnpmLock) => {
			let contents = fs::read_to_string(full_path).map_err(|error| {
				MonochangeError::Config(format!(
					"versioned file `{display_path}` is not readable: {error}"
				))
			})?;
			validate_pnpm_lock_documents(&contents).map_err(|error| {
				MonochangeError::Config(format!(
					"versioned file `{display_path}` is not valid pnpm lock yaml: {error}"
				))
			})
		}
		// Yarn text, Bun text, and Bun binary lockfiles are rewritten with
		// span-preserving updaters that have no addressable field to check.
		Some(
			NpmVersionedFileKind::YarnLock
			| NpmVersionedFileKind::BunLock
			| NpmVersionedFileKind::BunLockBinary,
		) => Ok(()),
		None => {
			Err(MonochangeError::Config(format!(
				"versioned file `{display_path}` is not supported for the npm ecosystem"
			)))
		}
	}
}

/// Validate a JSON manifest or package lock and its writable fields.
fn validate_json_versioned_file(
	full_path: &Path,
	display_path: &str,
	custom_fields: Option<&[String]>,
) -> MonochangeResult<()> {
	let contents = fs::read_to_string(full_path).map_err(|error| {
		MonochangeError::Config(format!(
			"versioned file `{display_path}` is not readable: {error}"
		))
	})?;
	let json: Value = serde_json::from_str(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"versioned file `{display_path}` is not valid JSON: {error}"
		))
	})?;

	for field in custom_fields
		.filter(|fields| !fields.is_empty())
		.map_or_else(|| vec!["version".to_string()], <[String]>::to_vec)
	{
		let writable = resolve_field(&json, &field)
			.is_some_and(|value| value.is_string() || value.is_object() || value.is_array());

		if !writable {
			return Err(MonochangeError::Config(format!(
				"versioned file `{display_path}` does not contain a `{field}` string field"
			)));
		}
	}

	Ok(())
}

/// Resolve a dotted `field` path against a parsed manifest.
fn resolve_field<'a>(doc: &'a Value, field: &str) -> Option<&'a Value> {
	let mut current = doc;

	for segment in field.split('.') {
		current = current.get(segment)?;
	}

	Some(current)
}

#[must_use]
pub fn default_dependency_version_prefix() -> &'static str {
	"^"
}

/// Return the manifest fields that usually contain dependency versions.
#[must_use]
pub fn default_dependency_fields() -> &'static [&'static str] {
	&["dependencies", "devDependencies", "peerDependencies"]
}
/// Identify internal dependency references in a package.json that need
/// version synchronization and compute the target values.
///
/// For npm/pnpm workspaces, workspace protocol references
/// (`workspace:*`, `workspace:^`, `workspace:~`) are left unchanged as they
/// resolve correctly at install time. Only plain version strings for
/// internal packages are updated.
pub fn sync_internal_dependency_versions(
	contents: &str,
	version_map: &BTreeMap<String, String>,
	workspace_package_names: &BTreeSet<String>,
	strategy: VersionStrategy,
) -> MonochangeResult<Vec<DependencySyncChange>> {
	let mut json: Value = serde_json::from_str(contents).map_err(|error| {
		MonochangeError::Config(format!("failed to parse package.json for sync: {error}"))
	})?;

	let prefix = version_prefix_for_strategy_npm(strategy);
	let mut changes = Vec::new();

	for section in ["dependencies", "devDependencies", "peerDependencies"] {
		let Some(deps) = json.get_mut(section).and_then(|v| v.as_object_mut()) else {
			continue;
		};

		let dep_names: Vec<String> = deps
			.keys()
			.filter(|name| workspace_package_names.contains(*name))
			.cloned()
			.collect();

		for dep_name in dep_names {
			let Some(canonical_version) = version_map.get(&dep_name) else {
				continue;
			};

			let dep_value = &deps[&dep_name];

			let Some(current_str) = dep_value.as_str() else {
				continue;
			};

			// Skip workspace protocol references — they resolve correctly at install time.
			if current_str.starts_with("workspace:") {
				continue;
			}

			let new_constraint = format!("{prefix}{canonical_version}");

			if current_str == new_constraint {
				continue;
			}

			changes.push(DependencySyncChange {
				dependency_name: dep_name.clone(),
				section: section.to_string(),
				old_value: current_str.to_string(),
				new_value: new_constraint,
			});
		}
	}

	Ok(changes)
}

/// Determine the version constraint prefix for the given strategy (npm variant).
fn version_prefix_for_strategy_npm(strategy: VersionStrategy) -> &'static str {
	match strategy {
		VersionStrategy::Default | VersionStrategy::Caret => default_dependency_version_prefix(),
		VersionStrategy::Exact => "",
		VersionStrategy::Compatible => ">=",
	}
}

/// Build manifest updates for packages owned by this ecosystem.
pub fn build_manifest_updates(
	packages: &[PackageRecord],
	plan: &ReleasePlan,
) -> MonochangeResult<Vec<ManifestFileUpdate>> {
	use rayon::prelude::*;

	let released_versions = released_versions_by_package_id(plan, packages);
	packages
		.iter()
		.filter(|package| package.ecosystem == Ecosystem::Npm)
		.par_bridge()
		.filter_map(|package| {
			released_versions
				.get(&package.id)
				.map(|version| (package, version))
		})
		.map(|(package, version)| {
			let contents = fs::read_to_string(&package.manifest_path).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to read {}: {error}",
					package.manifest_path.display()
				))
			})?;
			let rendered = monochange_core::update_json_manifest_text(
				&contents,
				Some(version),
				&[],
				&BTreeMap::new(),
			)
			.map_err(|error| {
				MonochangeError::Config(format!(
					"failed to parse {}: {error}",
					package.manifest_path.display()
				))
			})?;
			Ok(ManifestFileUpdate {
				path: package.manifest_path.clone(),
				content: rendered.into_bytes(),
			})
		})
		.collect()
}

fn released_versions_by_package_id(
	plan: &ReleasePlan,
	packages: &[PackageRecord],
) -> BTreeMap<String, String> {
	let package_ids = packages
		.iter()
		.map(|package| package.id.as_str())
		.collect::<BTreeSet<_>>();
	plan.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
		.filter(|decision| package_ids.contains(decision.package_id.as_str()))
		.filter_map(|decision| {
			decision
				.planned_version
				.as_ref()
				.map(|version| (decision.package_id.clone(), version.to_string()))
		})
		.collect()
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
