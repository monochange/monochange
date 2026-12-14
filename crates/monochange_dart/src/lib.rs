#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeDartCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_dart` discovers Dart and Flutter packages for the shared planner.
//!
//! Reach for this crate when you need to scan `pubspec.yaml` files, expand Dart or Flutter workspaces, and normalize package metadata into `monochange_core` records.
//!
//! ## Why use it?
//!
//! - cover both pure Dart and Flutter package layouts with one adapter
//! - normalize pubspec metadata and dependency edges for shared release planning
//! - detect Flutter packages without maintaining a separate discovery path
//!
//! ## Best for
//!
//! - scanning Dart or Flutter monorepos into normalized workspace records
//! - reusing the same planning pipeline for mobile and non-mobile packages
//! - discovering Flutter packages without a dedicated Flutter-only adapter layer
//!
//! ## Public entry points
//!
//! - `discover_dart_packages(root)` discovers Dart and Flutter workspaces plus standalone packages
//! - `DartAdapter` exposes the shared adapter interface
//!
//! ## Scope
//!
//! - `pubspec.yaml` workspace expansion
//! - Dart package parsing
//! - Flutter package detection
//! - normalized dependency extraction
//! <!-- {/monochangeDartCrateDocs} -->
pub mod analysis;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

pub use analysis::DartSemanticAnalyzer;
pub use analysis::semantic_analyzer;
use monochange_core::AdapterDiscovery;
use monochange_core::DependencyKind;
use monochange_core::DependencySyncChange;
use monochange_core::DiscoveryPathFilter;
use monochange_core::Ecosystem;
use monochange_core::EcosystemAdapter;
use monochange_core::LockfileCommandExecution;
use monochange_core::ManifestFileUpdate;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageDependency;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use monochange_core::ReleasePlan;
use monochange_core::ShellConfig;
use monochange_core::SourceConfiguration;
use monochange_core::VersionStrategy;
use monochange_core::WorkspaceDiscoveryScan;
use monochange_core::normalize_path;
use monochange_publish::PublishRequest;
use semver::Version;
use serde_yaml_ng::Mapping;
use serde_yaml_ng::Value;
use walkdir::WalkDir;

pub mod lints;

pub const PUBSPEC_FILE: &str = "pubspec.yaml";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DartVersionedFileKind {
	Manifest,
	Lock,
}

pub fn write_dart_placeholder_manifest(
	dir: &Path,
	request: &PublishRequest,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<()> {
	let repository =
		source.map(|source| format!("https://github.com/{}/{}", source.owner, source.repo));
	let mut rendered = format!(
		"name: {}\nversion: {}\ndescription: Placeholder package published by monochange.\n{}",
		request.package_name,
		request.version,
		dart_placeholder_environment(request)
	);

	if let Some(repository) = repository {
		let _ = writeln!(rendered, "repository: {repository}");
	}

	fs::write(dir.join("pubspec.yaml"), rendered).map_err(|error| {
		MonochangeError::Io(format!("failed to write placeholder pubspec.yaml: {error}"))
	})
}

fn dart_placeholder_environment(request: &PublishRequest) -> String {
	let environment = fs::read_to_string(&request.manifest_path)
		.ok()
		.and_then(|contents| serde_yaml_ng::from_str::<Mapping>(&contents).ok())
		.and_then(|manifest| {
			manifest
				.get(Value::String("environment".to_string()))
				.cloned()
		})
		.and_then(|environment| serde_yaml_ng::to_string(&environment).ok())
		.map(|environment| format!("environment:\n{}", indent_yaml_block(&environment)));

	environment.unwrap_or_else(|| default_dart_placeholder_environment(request))
}

fn default_dart_placeholder_environment(request: &PublishRequest) -> String {
	let mut environment = "environment:\n  sdk: '>=3.0.0 <4.0.0'\n".to_string();

	if request.package_metadata.contains_key("is_flutter") {
		environment.push_str("  flutter: '>=3.0.0'\n");
	}

	environment
}

fn indent_yaml_block(contents: &str) -> String {
	contents.lines().fold(String::new(), |mut output, line| {
		let _ = writeln!(output, "  {line}");
		output
	})
}

/// Classify a Dart or Flutter versioned file path.
pub fn supported_versioned_file_kind(path: &Path) -> Option<DartVersionedFileKind> {
	let file_name = path
		.file_name()
		.and_then(|name| name.to_str())
		.unwrap_or_default();

	match file_name {
		"pubspec.lock" => Some(DartVersionedFileKind::Lock),

		_ if path.extension().and_then(|ext| ext.to_str()) == Some("yaml")
			|| path.extension().and_then(|ext| ext.to_str()) == Some("yml") =>
		{
			Some(DartVersionedFileKind::Manifest)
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

	let mut discovered = [scope.join("pubspec.lock")]
		.into_iter()
		.filter(|path| path.exists())
		.collect::<Vec<_>>();

	if discovered.is_empty() && scope != manifest_dir {
		discovered.extend(
			[manifest_dir.join("pubspec.lock")]
				.into_iter()
				.filter(|path| path.exists()),
		);
	}

	discovered
}

/// Return the default lockfile refresh commands for `package`.
pub fn default_lockfile_commands(package: &PackageRecord) -> Vec<LockfileCommandExecution> {
	if package.ecosystem != Ecosystem::Dart {
		return Vec::new();
	}

	let command = if package.metadata.contains_key("is_flutter") {
		"flutter pub get"
	} else {
		"dart pub get"
	};

	discover_lockfiles(package)
		.into_iter()
		.map(|lockfile| {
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

/// Update dependency sections inside a parsed `pubspec.yaml` mapping.
pub fn update_dependency_fields(
	mapping: &mut Mapping,
	fields: &[&str],
	versioned_deps: &BTreeMap<String, String>,
) {
	for field in fields {
		let Some(Value::Mapping(section)) = mapping.get_mut(Value::String(field.to_string()))
		else {
			continue;
		};

		for (dep_name, dep_version) in versioned_deps {
			let key = Value::String(dep_name.clone());

			if section.contains_key(&key) {
				section.insert(key, Value::String(dep_version.clone()));
			}
		}
	}
}

#[must_use = "the manifest update result must be checked"]
/// Update `pubspec.yaml` text while preserving the existing layout.
pub fn update_manifest_text(
	contents: &str,
	owner_version: Option<&str>,
	fields: &[&str],
	versioned_deps: &BTreeMap<String, String>,
) -> MonochangeResult<String> {
	serde_yaml_ng::from_str::<Mapping>(contents).map_err(|error| {
		MonochangeError::Config(format!("failed to parse pubspec yaml: {error}"))
	})?;

	let line_ranges = yaml_line_ranges(contents);
	let mut replacements = Vec::<((usize, usize), String)>::new();

	if let Some(owner_version) = owner_version
		&& let Some(span) = find_yaml_scalar_for_key(contents, &line_ranges, 0, "version")
	{
		replacements.push((
			span,
			render_yaml_scalar(&contents[span.0..span.1], owner_version),
		));
	}

	for field in fields {
		let Some(section_index) = find_yaml_key_line(contents, &line_ranges, 0, field) else {
			continue;
		};

		for (dep_name, dep_version) in versioned_deps {
			if let Some(span) =
				find_yaml_dependency_scalar(contents, &line_ranges, section_index, dep_name)
			{
				replacements.push((
					span,
					render_yaml_scalar(&contents[span.0..span.1], dep_version),
				));
			}
		}
	}

	replacements.sort_by_key(|right| std::cmp::Reverse(right.0.0));

	let mut updated = contents.to_string();

	for ((start, end), replacement) in replacements {
		updated.replace_range(start..end, &replacement);
	}

	Ok(updated)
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

fn find_yaml_scalar_for_key(
	contents: &str,
	line_ranges: &[(usize, usize)],
	indent: usize,
	key: &str,
) -> Option<(usize, usize)> {
	let line_index = find_yaml_key_line(contents, line_ranges, indent, key)?;
	let range = *line_ranges.get(line_index)?;
	parse_yaml_line(contents, range).and_then(|line| line.value_span)
}

fn find_yaml_key_line(
	contents: &str,
	line_ranges: &[(usize, usize)],
	indent: usize,
	key: &str,
) -> Option<usize> {
	line_ranges.iter().position(|range| {
		parse_yaml_line(contents, *range)
			.is_some_and(|line| line.indent == indent && line.key == key)
	})
}

fn find_yaml_dependency_scalar(
	contents: &str,
	line_ranges: &[(usize, usize)],
	section_index: usize,
	dep_name: &str,
) -> Option<(usize, usize)> {
	let section = parse_yaml_line(contents, *line_ranges.get(section_index)?)?;
	let section_indent = section.indent;
	let mut index = section_index + 1;

	while let Some(range) = line_ranges.get(index) {
		let Some(line) = parse_yaml_line(contents, *range) else {
			index += 1;
			continue;
		};

		if line.indent <= section_indent {
			break;
		}

		if line.key == dep_name {
			if let Some(value_span) = line.value_span {
				return Some(value_span);
			}

			let dep_indent = line.indent;
			let mut nested_index = index + 1;

			while let Some(nested_range) = line_ranges.get(nested_index) {
				let Some(nested_line) = parse_yaml_line(contents, *nested_range) else {
					nested_index += 1;
					continue;
				};

				if nested_line.indent <= dep_indent {
					break;
				}

				if nested_line.key == "version" {
					return nested_line.value_span;
				}

				nested_index += 1;
			}

			return None;
		}

		index += 1;
	}

	None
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
/// pubspec dependency sections may quote a key (`'shared':`), while the
/// version map is keyed by the bare package name. Without this the lookup
/// misses and the dependency keeps its old constraint. Only quoted keys are
/// parsed: bare keys keep their raw text so keys that are not standalone YAML
/// scalars (for example `1.0.0`) behave exactly as before.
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
	let line = &contents[range.0..range.1];
	let trimmed = line.trim_start_matches([' ', '\t']);

	if trimmed.is_empty() || trimmed.starts_with('#') {
		return None;
	}

	let indent = line.len() - trimmed.len();
	let colon = trimmed.find(':')?;
	let key = unquote_yaml_key(trimmed[..colon].trim());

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
	let value = &suffix[value_offset..];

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
		let trimmed_end = value[..comment_index].trim_end_matches([' ', '\t']).len();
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

/// Update versions embedded in a parsed `pubspec.lock` mapping.
pub fn update_pubspec_lock(mapping: &mut Mapping, raw_versions: &BTreeMap<String, String>) {
	let Some(Value::Mapping(packages)) = mapping.get_mut(Value::String("packages".to_string()))
	else {
		return;
	};

	for (name, version) in raw_versions {
		let key = Value::String(name.clone());
		let Some(Value::Mapping(entry)) = packages.get_mut(&key) else {
			continue;
		};
		entry.insert(
			Value::String("version".to_string()),
			Value::String(version.clone()),
		);
	}
}

pub struct DartAdapter;

/// Return the shared Dart and Flutter ecosystem adapter.
#[must_use]
pub const fn adapter() -> DartAdapter {
	DartAdapter
}

impl EcosystemAdapter for DartAdapter {
	fn ecosystem(&self) -> Ecosystem {
		Ecosystem::Dart
	}

	fn discover(&self, root: &Path) -> MonochangeResult<AdapterDiscovery> {
		discover_dart_packages(root)
	}

	fn uses_workspace_scan(&self) -> bool {
		true
	}

	fn discover_with_scan(
		&self,
		_root: &Path,
		scan: &WorkspaceDiscoveryScan,
	) -> MonochangeResult<AdapterDiscovery> {
		discover_dart_packages_from_manifests(&scan.normalized_root, &scan.dart_manifests)
	}

	fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
	) -> MonochangeResult<Option<PackageRecord>> {
		load_configured_dart_package(root, package_path)
	}

	fn load_configured_batch(
		&self,
		root: &Path,
		package_paths: &[PathBuf],
	) -> MonochangeResult<Vec<Option<PackageRecord>>> {
		load_configured_dart_packages(root, package_paths)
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
/// Discover Dart and Flutter packages rooted at `root`.
pub fn discover_dart_packages(root: &Path) -> MonochangeResult<AdapterDiscovery> {
	// Walk the directory tree once and reuse the results for both workspace
	// manifest discovery and standalone package discovery.  The previous
	// implementation called `find_all_manifests` twice which doubled the
	// wall-clock time for large Dart monorepos.
	let normalized_root = normalize_path(root);
	let all_manifests = find_all_manifests(&normalized_root);
	discover_dart_packages_from_manifests(&normalized_root, &all_manifests)
}

pub(crate) fn discover_dart_packages_from_manifests(
	root: &Path,
	all_manifests: &[PathBuf],
) -> MonochangeResult<AdapterDiscovery> {
	let (discovery, _) = discover_dart_packages_from_manifests_inner(root, all_manifests, false)?;
	Ok(discovery)
}

pub(crate) type CachedDartManifests = HashMap<PathBuf, (String, Mapping)>;

pub(crate) fn discover_dart_packages_from_manifests_with_contents(
	root: &Path,
	all_manifests: &[PathBuf],
) -> MonochangeResult<(AdapterDiscovery, CachedDartManifests)> {
	discover_dart_packages_from_manifests_inner(root, all_manifests, true)
}

fn discover_dart_packages_from_manifests_inner(
	root: &Path,
	all_manifests: &[PathBuf],
	retain_contents: bool,
) -> MonochangeResult<(AdapterDiscovery, CachedDartManifests)> {
	use rayon::prelude::*;

	// Read and parse every discovered `pubspec.yaml` once in parallel so
	// workspace detection, member loading, standalone loading, and lint target
	// collection reuse the parsed YAML mapping instead of reading/parsing twice.
	let parsed_manifests = if all_manifests.len() >= 16 {
		all_manifests
			.par_iter()
			.map(|path| (path, read_and_parse_yaml_manifest(path, retain_contents)))
			.collect::<Vec<_>>()
	} else {
		all_manifests
			.iter()
			.map(|path| (path, read_and_parse_yaml_manifest(path, retain_contents)))
			.collect::<Vec<_>>()
	};

	let parsed_by_path: HashMap<&Path, &Mapping> = parsed_manifests
		.iter()
		.filter_map(|(path, parsed)| {
			parsed
				.as_ref()
				.ok()
				.map(|(_, mapping)| (path.as_path(), mapping))
		})
		.collect();

	let workspace_manifests: Vec<(&PathBuf, &Mapping)> = parsed_manifests
		.iter()
		.filter_map(|(path, parsed)| {
			let (_, mapping) = parsed.as_ref().ok()?;
			mapping_has_workspace_section(mapping).then_some((*path, mapping))
		})
		.collect();

	let root_filter = (!workspace_manifests.is_empty())
		.then(|| DiscoveryPathFilter::from_normalized_root(root.to_path_buf()));

	let mut included_manifests = HashSet::new();
	let mut packages = Vec::new();
	let mut warnings = Vec::new();

	for (workspace_manifest, parsed) in workspace_manifests {
		let (workspace_packages, workspace_warnings) = discover_workspace_packages_from_mapping(
			workspace_manifest,
			parsed,
			all_manifests,
			&parsed_by_path,
			root_filter
				.as_ref()
				.expect("root_filter initialized when workspace_manifests is non-empty"),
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

	let mut standalone_packages = Vec::new();
	if !retain_contents && parsed_manifests.len() >= 32 {
		let built = parsed_manifests
			.into_par_iter()
			.filter(|(manifest_path, _)| !included_manifests.contains(*manifest_path))
			.map(|(manifest_path, parsed)| {
				let (_, parsed) = parsed?;
				Ok(build_package_from_mapping(
					manifest_path,
					manifest_path.parent().unwrap_or(root),
					&parsed,
					true,
				))
			})
			.collect::<MonochangeResult<Vec<_>>>()?;
		standalone_packages.extend(built.into_iter().flatten());
	} else {
		for (manifest_path, parsed) in parsed_manifests {
			let (raw, mapping) = match parsed {
				Ok(pair) => pair,
				Err(error) => {
					if !included_manifests.contains(manifest_path) {
						return Err(error);
					}
					continue;
				}
			};
			if !included_manifests.contains(manifest_path)
				&& let Some(package) = build_package_from_mapping(
					manifest_path,
					manifest_path.parent().unwrap_or(root),
					&mapping,
					true,
				) {
				standalone_packages.push(package);
			}
			if let Some(contents) = raw {
				retained_contents.insert(manifest_path.clone(), (contents, mapping));
			}
		}
	}
	packages.extend(standalone_packages);

	for package in &mut packages {
		package.rebase_id(root);
	}

	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);
	tracing::debug!(packages = packages.len(), "discovered dart packages");

	Ok((AdapterDiscovery { packages, warnings }, retained_contents))
}

fn read_and_parse_yaml_manifest(
	manifest_path: &Path,
	retain_contents: bool,
) -> MonochangeResult<(Option<String>, Mapping)> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	let mapping = serde_yaml_ng::from_str::<Mapping>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})?;
	Ok((retain_contents.then_some(contents), mapping))
}

/// Load one explicitly configured Dart/Flutter package without walking the repo.
#[must_use = "the package result must be checked"]
pub fn load_configured_dart_package(
	root: &Path,
	package_path: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	let manifest_path =
		if package_path.file_name().and_then(|name| name.to_str()) == Some(PUBSPEC_FILE) {
			package_path.to_path_buf()
		} else {
			package_path.join(PUBSPEC_FILE)
		};
	parse_manifest(&manifest_path, manifest_path.parent().unwrap_or(root))
}

/// Load a batch of explicitly configured Dart/Flutter packages in parallel.
#[must_use = "the package results must be checked"]
pub fn load_configured_dart_packages(
	root: &Path,
	package_paths: &[PathBuf],
) -> MonochangeResult<Vec<Option<PackageRecord>>> {
	use rayon::prelude::*;

	if package_paths.len() < 8 {
		return package_paths
			.iter()
			.map(|package_path| load_configured_dart_package(root, package_path))
			.collect();
	}

	package_paths
		.par_iter()
		.map(|package_path| load_configured_dart_package(root, package_path))
		.collect()
}

fn discover_workspace_packages_from_mapping(
	workspace_manifest: &Path,
	parsed: &Mapping,
	all_manifests: &[PathBuf],
	parsed_by_path: &HashMap<&Path, &Mapping>,
	root_filter: &DiscoveryPathFilter,
) -> MonochangeResult<(Vec<PackageRecord>, Vec<String>)> {
	let workspace_root = workspace_manifest
		.parent()
		.unwrap_or_else(|| Path::new("."));
	let patterns = yaml_array_strings(parsed, "workspace");
	let mut warnings = Vec::new();
	let manifests: Vec<PathBuf> = expand_workspace_patterns(
		workspace_root,
		all_manifests,
		root_filter,
		&patterns,
		&mut warnings,
	)
	.into_iter()
	.collect();
	let packages = manifests
		.iter()
		.map(|manifest_path| {
			if let Some(cached) = parsed_by_path.get(manifest_path.as_path()) {
				Ok(build_package_from_mapping(
					manifest_path,
					workspace_root,
					cached,
					true,
				))
			} else {
				parse_manifest(manifest_path, workspace_root)
			}
		})
		.collect::<MonochangeResult<Vec<_>>>()?
		.into_iter()
		.flatten()
		.collect();

	Ok((packages, warnings))
}

fn expand_workspace_patterns(
	root: &Path,
	all_manifests: &[PathBuf],
	filter: &DiscoveryPathFilter,
	patterns: &[String],
	warnings: &mut Vec<String>,
) -> BTreeSet<PathBuf> {
	let pattern_refs: Vec<&str> = patterns.iter().map(String::as_str).collect();
	let (manifests, unmatched) = monochange_core::match_workspace_manifests_in_scan(
		root,
		all_manifests,
		&[PUBSPEC_FILE],
		&pattern_refs,
		&[],
		Some(filter),
	);
	for pattern in unmatched {
		warnings.push(format!(
			"dart workspace pattern `{pattern}` under {} matched no packages",
			root.display()
		));
	}
	manifests
}

fn parse_manifest(
	manifest_path: &Path,
	workspace_root: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	let parsed = parse_yaml_manifest(manifest_path)?;
	Ok(build_package_from_mapping(
		manifest_path,
		workspace_root,
		&parsed,
		false,
	))
}

fn build_package_from_mapping(
	manifest_path: &Path,
	workspace_root: &Path,
	parsed: &Mapping,
	already_normalized: bool,
) -> Option<PackageRecord> {
	let name = yaml_string(parsed, "name")?;
	let is_flutter = parsed.get(Value::String("flutter".to_string())).is_some();
	let version = yaml_string(parsed, "version").and_then(|value| Version::parse(&value).ok());
	let publish_state = manifest_publish_state(parsed);

	let mut package = if already_normalized {
		PackageRecord::new_normalized(
			Ecosystem::Dart,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			publish_state,
		)
	} else {
		PackageRecord::new(
			Ecosystem::Dart,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			publish_state,
		)
	};

	if is_flutter {
		package
			.metadata
			.insert("is_flutter".to_string(), "true".to_string());
	}

	package.declared_dependencies = parse_dependencies(parsed);
	Some(package)
}

fn manifest_publish_state(parsed: &Mapping) -> PublishState {
	match parsed.get(Value::String("publish_to".to_string())) {
		Some(Value::String(value)) if value == "none" => PublishState::Private,
		Some(Value::Bool(false)) => PublishState::Private,
		_ => PublishState::Public,
	}
}

fn parse_dependencies(parsed: &Mapping) -> Vec<PackageDependency> {
	["dependencies", "dev_dependencies"]
		.into_iter()
		.filter_map(|section| {
			yaml_mapping(parsed, section).map(|dependencies| (section, dependencies))
		})
		.flat_map(|(section, dependencies)| {
			dependencies.iter().map(move |(name, value)| {
				PackageDependency {
					name: name.as_str().unwrap_or_default().to_string(),
					kind: DependencyKind::Runtime,
					version_constraint: match value {
						Value::String(text) => Some(text.clone()),
						Value::Mapping(mapping) => {
							mapping
								.get(Value::String("version".to_string()))
								.and_then(Value::as_str)
								.map(ToString::to_string)
						}
						_ => None,
					},

					optional: false,
					source_field: Some(section.to_string()),
				}
			})
		})
		.filter(|dependency| !dependency.name.is_empty())
		.collect()
}

fn mapping_has_workspace_section(parsed: &Mapping) -> bool {
	parsed
		.get(Value::String("workspace".to_string()))
		.and_then(Value::as_sequence)
		.is_some_and(|items| !items.is_empty())
}

fn parse_yaml_manifest(manifest_path: &Path) -> MonochangeResult<Mapping> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	serde_yaml_ng::from_str::<Mapping>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})
}

fn yaml_string(mapping: &Mapping, key: &str) -> Option<String> {
	mapping
		.get(Value::String(key.to_string()))
		.and_then(Value::as_str)
		.map(ToString::to_string)
}

/// Validate that a Dart versioned file is readable and declares usable fields.
///
/// With no `custom_fields`, `version` must be a string. With `custom_fields`,
/// every declared field must resolve: a field naming a dependency section such
/// as `dependencies` resolves to a mapping and is written per dependency.
pub fn validate_versioned_file(
	full_path: &Path,
	display_path: &str,
	custom_fields: Option<&[String]>,
) -> MonochangeResult<()> {
	let contents = fs::read_to_string(full_path).map_err(|error| {
		MonochangeError::Config(format!(
			"versioned file `{display_path}` is not readable: {error}"
		))
	})?;
	let yaml: Value = serde_yaml_ng::from_str(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"versioned file `{display_path}` is not valid YAML: {error}"
		))
	})?;

	match custom_fields.filter(|fields| !fields.is_empty()) {
		None => {
			if yaml.get("version").and_then(Value::as_str).is_none() {
				return Err(MonochangeError::Config(format!(
					"versioned file `{display_path}` does not contain a `version` string field"
				)));
			}
		}
		Some(fields) => {
			for field in fields {
				let writable = yaml.get(field.as_str()).is_some_and(|value| {
					value.is_string() || value.is_mapping() || value.is_sequence()
				});

				if !writable {
					return Err(MonochangeError::Config(format!(
						"versioned file `{display_path}` does not contain a `{field}` string field"
					)));
				}
			}
		}
	}

	Ok(())
}

#[must_use]
pub fn default_dependency_version_prefix() -> &'static str {
	"^"
}

/// Return the manifest fields that usually contain dependency versions.
#[must_use]
pub fn default_dependency_fields() -> &'static [&'static str] {
	&["dependencies", "dev_dependencies"]
}
/// Identify internal dependency references in a Dart pubspec.yaml that need
/// version synchronization and compute the target values.
///
/// This function scans `dependencies`, `dev_dependencies`, and
/// `dependency_overrides` for references to other workspace packages. For
/// each internal dependency found, it determines the correct version
/// constraint based on the `VersionStrategy` and `resolution: workspace`
/// setting.
///
/// # Arguments
///
/// * `contents` - The raw pubspec.yaml text.
/// * `version_map` - Map of `package_id` → canonical version.
/// * `workspace_package_names` - Set of all workspace package names.
/// * `strategy` - How to format version constraints.
///
/// # Errors
///
/// Returns an error if the YAML cannot be parsed.
pub fn sync_internal_dependency_versions(
	contents: &str,
	version_map: &BTreeMap<String, String>,
	workspace_package_names: &BTreeSet<String>,
	strategy: VersionStrategy,
) -> MonochangeResult<Vec<DependencySyncChange>> {
	let mapping: Mapping = serde_yaml_ng::from_str(contents).map_err(|error| {
		MonochangeError::Config(format!("failed to parse pubspec yaml for sync: {error}"))
	})?;

	let workspace_resolution = manifest_uses_workspace_resolution(&mapping);
	let prefix = version_prefix_for_strategy(strategy);

	let mut changes = Vec::new();

	for section in ["dependencies", "dev_dependencies", "dependency_overrides"] {
		let Some(deps) = yaml_mapping(&mapping, section) else {
			continue;
		};

		for (dep_key, dep_value) in deps {
			let Some(dep_name) = dep_key.as_str() else {
				continue;
			};

			if !workspace_package_names.contains(dep_name) {
				continue;
			}

			let Some(canonical_version) = version_map.get(dep_name) else {
				continue;
			};

			let new_constraint = format!("{prefix}{canonical_version}");

			if let Value::String(current_version) = dep_value {
				if current_version == &new_constraint {
					continue;
				}

				changes.push(DependencySyncChange {
					dependency_name: dep_name.to_string(),
					section: section.to_string(),
					old_value: current_version.clone(),
					new_value: new_constraint,
				});
			} else if let Value::Mapping(detail) = dep_value {
				// Dependency is a mapping (e.g., with path:, hosted:, version: keys).
				if workspace_resolution {
					// With workspace resolution, convert path: deps to versioned.
					// The new dep should just be a version string.
					let old_representation = detail_to_string(detail);
					changes.push(DependencySyncChange {
						dependency_name: dep_name.to_string(),
						section: section.to_string(),
						old_value: old_representation,
						new_value: new_constraint,
					});
				} else {
					// Without workspace resolution, update the version: field within
					// the mapping if it exists.
					if let Some(Value::String(current_ver)) =
						detail.get(Value::String("version".to_string()))
						&& current_ver != new_constraint.as_str()
					{
						changes.push(DependencySyncChange {
							dependency_name: dep_name.to_string(),
							section: section.to_string(),
							old_value: current_ver.clone(),
							new_value: new_constraint,
						});
					}
				}
			}
		}
	}

	Ok(changes)
}

/// Determine the version constraint prefix for the given strategy.
fn version_prefix_for_strategy(strategy: VersionStrategy) -> &'static str {
	match strategy {
		VersionStrategy::Default | VersionStrategy::Caret => default_dependency_version_prefix(),
		VersionStrategy::Exact => "",
		VersionStrategy::Compatible => ">=",
	}
}

/// Convert a YAML mapping dependency detail to a readable string.
fn detail_to_string(detail: &Mapping) -> String {
	let mut parts: Vec<String> = detail
		.iter()
		.filter_map(|(k, v)| {
			let key = k.as_str()?;

			let val = match v {
				Value::String(s) => s.clone(),
				Value::Bool(b) => b.to_string(),
				Value::Number(n) => n.to_string(),
				Value::Null => "null".to_string(),
				_ => "[...]".to_string(),
			};

			Some(format!("{key}: {val}"))
		})
		.collect();
	parts.sort();
	parts.join(", ")
}

/// Check if a pubspec manifest declares `resolution: workspace`.
fn manifest_uses_workspace_resolution(mapping: &Mapping) -> bool {
	mapping
		.get(Value::String("resolution".to_string()))
		.and_then(Value::as_str)
		.is_some_and(|resolution| resolution.trim() == "workspace")
}

fn yaml_mapping<'map>(mapping: &'map Mapping, key: &str) -> Option<&'map Mapping> {
	mapping
		.get(Value::String(key.to_string()))
		.and_then(Value::as_mapping)
}

fn yaml_array_strings(mapping: &Mapping, key: &str) -> Vec<String> {
	mapping
		.get(Value::String(key.to_string()))
		.and_then(Value::as_sequence)
		.map(|items| {
			items
				.iter()
				.filter_map(Value::as_str)
				.map(ToString::to_string)
				.collect::<Vec<_>>()
		})
		.unwrap_or_default()
}

fn find_all_manifests(root: &Path) -> Vec<PathBuf> {
	let normalized_root = normalize_path(root);
	let filter = DiscoveryPathFilter::new(&normalized_root);
	WalkDir::new(&normalized_root)
		.into_iter()
		.filter_entry(|entry| {
			entry.depth() == 0
				|| !entry.file_type().is_dir()
				|| filter.should_descend_child(entry.path())
		})
		.filter_map(Result::ok)
		.filter(|entry| {
			!entry.file_type().is_dir()
				&& entry.file_name() == PUBSPEC_FILE
				&& filter.allows_file_in_allowed_dir(entry.path())
		})
		.map(|entry| {
			let is_symlink = entry.file_type().is_symlink();
			let path = entry.into_path();
			if is_symlink {
				normalize_path(&path)
			} else {
				path
			}
		})
		.collect()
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
		.filter(|package| package.ecosystem == Ecosystem::Dart)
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
			let rendered = update_manifest_text(&contents, Some(version), &[], &BTreeMap::new())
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
