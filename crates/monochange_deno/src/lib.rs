#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeDenoCrateDocs|trim|linePrefix:"//! ":true} -->
//! > **Deprecated:** `monochange_deno`, Deno packages, and JSR publishing are deprecated. Prefer external CI workflows for Deno packages.
//!
//! `monochange_deno` discovers Deno packages and workspace members for the shared planner.
//!
//! Reach for this crate when you need to scan `deno.json` or `deno.jsonc` files, expand Deno workspaces, and normalize Deno dependencies into `monochange_core` records.
//!
//! ## Why use it?
//!
//! - discover Deno workspaces and standalone packages with one adapter
//! - normalize manifest and dependency data for cross-ecosystem release planning
//! - include Deno-specific import and dependency extraction in the shared graph
//!
//! ## Best for
//!
//! - scanning Deno repos without adopting the full workspace CLI
//! - turning `deno.json` metadata into shared package and dependency records
//! - mixing Deno packages into a broader cross-ecosystem monorepo plan
//!
//! ## Public entry points
//!
//! - `discover_deno_packages(root)` discovers Deno workspaces and standalone packages
//! - `DenoAdapter` exposes the shared adapter interface
//!
//! ## Scope
//!
//! - `deno.json` and `deno.jsonc`
//! - workspace glob expansion
//! - normalized dependency and import extraction
//! <!-- {/monochangeDenoCrateDocs} -->
pub mod analysis;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

pub use analysis::DenoSemanticAnalyzer;
pub use analysis::semantic_analyzer;
use monochange_core::AdapterDiscovery;
use monochange_core::DependencyKind;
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
use monochange_core::SourceConfiguration;
use monochange_core::WorkspaceDiscoveryScan;
use monochange_core::normalize_path;
use monochange_publish::PublishRequest;
use semver::Version;
use serde_json::Value;
use walkdir::WalkDir;

pub const DENO_MANIFEST_FILES: [&str; 2] = ["deno.json", "deno.jsonc"];

/// Notice emitted while Deno and JSR support still work.
const DEPRECATION_NOTICE: &str = "Deno and JSR support is deprecated and will be removed in monochange 1.0.0; migrate Deno packages before upgrading";

fn warn_if_deprecated(in_use: bool) {
	if in_use {
		tracing::warn!("{DEPRECATION_NOTICE}");
	}
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DenoVersionedFileKind {
	Manifest,
	Lock,
}

/// Classify a Deno versioned file path.
pub fn supported_versioned_file_kind(path: &Path) -> Option<DenoVersionedFileKind> {
	let file_name = path
		.file_name()
		.and_then(|name| name.to_str())
		.unwrap_or_default();

	match file_name {
		"deno.lock" => Some(DenoVersionedFileKind::Lock),

		_ if path.extension().and_then(|ext| ext.to_str()) == Some("json")
			|| path.extension().and_then(|ext| ext.to_str()) == Some("jsonc") =>
		{
			Some(DenoVersionedFileKind::Manifest)
		}
		_ => None,
	}
}

pub fn write_jsr_placeholder_manifest(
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
		"exports".to_string(),
		Value::Object(
			[(".".to_string(), Value::String("./mod.ts".to_string()))]
				.into_iter()
				.collect(),
		),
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

	fs::write(dir.join("deno.json"), Value::Object(manifest).to_string()).map_err(|error| {
		MonochangeError::Io(format!("failed to write placeholder deno.json: {error}"))
	})?;
	fs::write(dir.join("mod.ts"), "export {};\n").map_err(|error| {
		MonochangeError::Io(format!("failed to write placeholder mod.ts: {error}"))
	})
}

fn rewrite_dependency_reference(text: &str, package_name: &str, version: &str) -> String {
	let mut updated = text.to_string();

	for prefix in [format!("npm:{package_name}@"), format!("{package_name}@")] {
		let mut cursor = 0usize;

		while let Some(found) = updated[cursor..].find(&prefix) {
			let start = cursor + found + prefix.len();
			let end = updated[start..]
				.char_indices()
				.find_map(|(index, ch)| {
					(!ch.is_ascii_alphanumeric() && ch != '.' && ch != '-' && ch != '+')
						.then_some(start + index)
				})
				.unwrap_or(updated.len());

			updated.replace_range(start..end, version);
			cursor = start + version.len();
		}
	}

	updated
}

/// Update versions embedded in a parsed `deno.lock` document.
pub fn update_lockfile(value: &mut Value, raw_versions: &BTreeMap<String, String>) {
	let Ok(mut rendered) = serde_json::to_string(value) else {
		return;
	};

	for (package_name, version) in raw_versions {
		rendered = rewrite_dependency_reference(&rendered, package_name, version);
	}

	if let Ok(updated) = serde_json::from_str::<Value>(&rendered) {
		*value = updated;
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

	let mut discovered = [scope.join("deno.lock")]
		.into_iter()
		.filter(|path| path.exists())
		.collect::<Vec<_>>();

	if discovered.is_empty() && scope != manifest_dir {
		discovered.extend(
			[manifest_dir.join("deno.lock")]
				.into_iter()
				.filter(|path| path.exists()),
		);
	}

	discovered
}

/// Return the default lockfile refresh commands for `package`.
pub fn default_lockfile_commands(_package: &PackageRecord) -> Vec<LockfileCommandExecution> {
	// Deno does not require lockfile commands for version updates.
	Vec::new()
}

pub struct DenoAdapter;

/// Return the shared Deno ecosystem adapter.
#[must_use]
pub const fn adapter() -> DenoAdapter {
	DenoAdapter
}

impl EcosystemAdapter for DenoAdapter {
	fn ecosystem(&self) -> Ecosystem {
		Ecosystem::Deno
	}

	fn discover(&self, root: &Path) -> MonochangeResult<AdapterDiscovery> {
		discover_deno_packages(root)
	}

	fn uses_workspace_scan(&self) -> bool {
		true
	}

	fn discover_with_scan(
		&self,
		_root: &Path,
		scan: &WorkspaceDiscoveryScan,
	) -> MonochangeResult<AdapterDiscovery> {
		discover_deno_packages_from_manifests(&scan.normalized_root, &scan.deno_manifests)
	}

	fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
	) -> MonochangeResult<Option<PackageRecord>> {
		load_configured_deno_package(root, package_path)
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
/// Discover Deno packages rooted at `root`.
///
/// A deprecation warning is emitted through `tracing` when at least one package
/// is found.
pub fn discover_deno_packages(root: &Path) -> MonochangeResult<AdapterDiscovery> {
	// Walk the directory tree once and reuse the results for both workspace
	// manifest discovery and standalone package discovery.
	let normalized_root = normalize_path(root);
	let all_manifests = find_all_manifests(&normalized_root);
	discover_deno_packages_from_manifests(&normalized_root, &all_manifests)
}

fn discover_deno_packages_from_manifests(
	root: &Path,
	all_manifests: &[PathBuf],
) -> MonochangeResult<AdapterDiscovery> {
	let workspace_manifests: Vec<&PathBuf> = all_manifests
		.iter()
		.filter(|path| has_workspace_section(path).unwrap_or(false))
		.collect();

	let root_filter = (!workspace_manifests.is_empty())
		.then(|| DiscoveryPathFilter::from_normalized_root(root.to_path_buf()));

	let mut included_manifests = HashSet::new();
	let mut packages = Vec::new();
	let mut warnings = Vec::new();

	for workspace_manifest in workspace_manifests {
		let (workspace_packages, workspace_warnings) = discover_workspace_packages(
			workspace_manifest,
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

	for manifest_path in all_manifests {
		if included_manifests.contains(manifest_path) {
			continue;
		}

		if let Some(package) =
			parse_manifest_normalized(manifest_path, manifest_path.parent().unwrap_or(root), true)?
		{
			packages.push(package);
		}
	}

	for package in &mut packages {
		package.rebase_id(root);
	}

	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);
	warn_if_deprecated(!packages.is_empty());
	tracing::debug!(packages = packages.len(), "discovered deno packages");

	Ok(AdapterDiscovery { packages, warnings })
}

/// Load one explicitly configured Deno package without scanning unrelated manifests.
///
/// A deprecation warning is emitted through `tracing` when a package is loaded.
#[must_use = "the package result must be checked"]
pub fn load_configured_deno_package(
	root: &Path,
	package_path: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	let manifest_path = if package_path.is_file() {
		package_path.to_path_buf()
	} else {
		DENO_MANIFEST_FILES
			.into_iter()
			.map(|name| package_path.join(name))
			.find(|candidate| candidate.exists())
			.unwrap_or_else(|| package_path.join(DENO_MANIFEST_FILES[0]))
	};

	let package = parse_manifest(&manifest_path, manifest_path.parent().unwrap_or(root))?;
	warn_if_deprecated(package.is_some());
	Ok(package)
}

fn discover_workspace_packages(
	workspace_manifest: &Path,
	root_filter: &DiscoveryPathFilter,
) -> MonochangeResult<(Vec<PackageRecord>, Vec<String>)> {
	let parsed = parse_json_manifest(workspace_manifest)?;
	let workspace_root = workspace_manifest
		.parent()
		.unwrap_or_else(|| Path::new("."));
	let patterns = parsed
		.get("workspace")
		.and_then(Value::as_array)
		.map(|items| {
			items
				.iter()
				.filter_map(Value::as_str)
				.map(ToString::to_string)
				.collect::<Vec<_>>()
		})
		.unwrap_or_default();
	let mut warnings = Vec::new();
	let member_manifests =
		expand_workspace_patterns(workspace_root, root_filter, &patterns, &mut warnings);
	let mut packages = Vec::new();

	for member_manifest in member_manifests {
		if let Some(package) = parse_manifest_normalized(&member_manifest, workspace_root, true)? {
			packages.push(package);
		}
	}

	Ok((packages, warnings))
}

fn expand_workspace_patterns(
	root: &Path,
	filter: &DiscoveryPathFilter,
	patterns: &[String],
	warnings: &mut Vec<String>,
) -> BTreeSet<PathBuf> {
	let glob_matches = monochange_core::workspace_glob_paths_many_with_filter(
		root,
		filter,
		patterns.iter().map(String::as_str),
		true,
	)
	.unwrap_or_default();
	let mut manifests = BTreeSet::new();

	for pattern in patterns {
		let matches = glob_matches
			.get(pattern.as_str())
			.into_iter()
			.flatten()
			.filter(|path| filter.allows(path))
			.collect::<Vec<_>>();

		if matches.is_empty() {
			warnings.push(format!(
				"deno workspace pattern `{pattern}` under {} matched no packages",
				root.display()
			));
		}

		for matched_path in matches {
			for manifest_name in DENO_MANIFEST_FILES {
				let manifest_path = if matched_path.is_dir() {
					matched_path.join(manifest_name)
				} else {
					matched_path.clone()
				};

				if manifest_path.file_name().and_then(|name| name.to_str()) == Some(manifest_name)
					&& manifest_path.exists()
					&& filter.allows_file(&manifest_path)
				{
					manifests.insert(manifest_path);
				}
			}
		}
	}

	manifests
}

fn parse_manifest(
	manifest_path: &Path,
	workspace_root: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	parse_manifest_normalized(manifest_path, workspace_root, false)
}

fn parse_manifest_normalized(
	manifest_path: &Path,
	workspace_root: &Path,
	already_normalized: bool,
) -> MonochangeResult<Option<PackageRecord>> {
	let parsed = parse_json_manifest(manifest_path)?;
	let Some(name) = parsed.get("name").and_then(Value::as_str) else {
		return Ok(None);
	};
	let version = parsed
		.get("version")
		.and_then(Value::as_str)
		.and_then(|value| Version::parse(value).ok());

	let mut package = if already_normalized {
		PackageRecord::new_normalized(
			Ecosystem::Deno,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			PublishState::Public,
		)
	} else {
		PackageRecord::new(
			Ecosystem::Deno,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			PublishState::Public,
		)
	};
	package.declared_dependencies = ["dependencies", "imports"]
		.into_iter()
		.flat_map(|section| parse_dependency_map(&parsed, section))
		.collect();
	Ok(Some(package))
}

fn parse_dependency_map(parsed: &Value, section: &str) -> Vec<PackageDependency> {
	parsed
		.get(section)
		.and_then(Value::as_object)
		.map(|dependencies| {
			dependencies
				.iter()
				.filter_map(|(name, value)| {
					value.as_str().map(|constraint| {
						PackageDependency {
							name: name.clone(),
							kind: DependencyKind::Runtime,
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

fn has_workspace_section(manifest_path: &Path) -> MonochangeResult<bool> {
	let parsed = parse_json_manifest(manifest_path)?;
	Ok(parsed
		.get("workspace")
		.and_then(Value::as_array)
		.is_some_and(|items| !items.is_empty()))
}

fn parse_json_manifest(manifest_path: &Path) -> MonochangeResult<Value> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	parse_manifest_contents(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})
}

/// Parse Deno JSON or JSONC manifest contents, including comments and trailing commas.
///
/// # Errors
/// Returns an error for unterminated block comments or when the normalized
/// contents cannot be parsed as JSON.
pub fn parse_manifest_contents(contents: &str) -> Result<Value, serde_json::Error> {
	let mut bytes = contents.as_bytes().to_vec();
	let mut in_string = false;
	let mut cursor = 0;

	normalize_manifest_comments(&mut bytes)?;

	while let Some(&byte) = bytes.get(cursor) {
		if in_string && byte == b'\\' {
			cursor += 2;
			continue;
		}

		if byte == b'"' {
			in_string = !in_string;
		} else if !in_string && byte == b',' {
			let next = bytes
				.get(cursor + 1..)
				.and_then(|remaining| remaining.iter().find(|byte| !byte.is_ascii_whitespace()));
			let previous = bytes
				.get(..cursor)
				.and_then(|preceding| preceding.iter().rfind(|byte| !byte.is_ascii_whitespace()));

			if matches!(next, Some(b'}' | b']'))
				&& previous.is_some_and(|byte| !matches!(byte, b'[' | b'{' | b',' | b':'))
			{
				*bytes
					.get_mut(cursor)
					.expect("cursor points to the comma being examined") = b' ';
			}
		}

		cursor += 1;
	}

	serde_json::from_slice(&bytes)
}

/// Replace comments with whitespace so tokens and diagnostic positions stay intact.
fn normalize_manifest_comments(bytes: &mut [u8]) -> Result<(), serde_json::Error> {
	let mut cursor = 0;
	let mut in_string = false;

	while let Some(&byte) = bytes.get(cursor) {
		if byte == b'"' {
			in_string = !in_string;
			cursor += 1;
			continue;
		}

		if in_string {
			cursor += if byte == b'\\' { 2 } else { 1 };
			continue;
		}

		if byte != b'/' {
			cursor += 1;
			continue;
		}

		let end = match bytes.get(cursor + 1) {
			Some(b'/') => {
				bytes
					.get(cursor + 2..)
					.and_then(|remaining| {
						remaining
							.iter()
							.position(|byte| matches!(byte, b'\r' | b'\n'))
					})
					.map_or(bytes.len(), |offset| cursor + 2 + offset)
			}
			Some(b'*') => {
				bytes
					.get(cursor + 2..)
					.and_then(|remaining| remaining.windows(2).position(|pair| pair == b"*/"))
					.map(|offset| cursor + 2 + offset + 2)
					.ok_or_else(|| {
						<serde_json::Error as serde::de::Error>::custom(
							"unterminated block comment",
						)
					})?
			}
			_ => {
				cursor += 1;
				continue;
			}
		};

		for byte in bytes
			.get_mut(cursor..end)
			.expect("the detected comment range is within the document")
		{
			if !matches!(byte, b'\r' | b'\n') {
				*byte = b' ';
			}
		}

		cursor = end;
	}

	Ok(())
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
				&& DENO_MANIFEST_FILES.contains(&entry.file_name().to_string_lossy().as_ref())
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

/// Validate that a Deno versioned file is readable and declares usable fields.
///
/// Custom fields may address a nested scalar (`metadata.version`) or a section,
/// so each dotted path only has to resolve.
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
	let json = parse_manifest_contents(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"versioned file `{display_path}` is not valid JSON: {error}"
		))
	})?;

	for field in custom_fields
		.filter(|fields| !fields.is_empty())
		.map_or_else(|| vec!["version".to_string()], <[String]>::to_vec)
	{
		if resolve_field(&json, &field).is_none() {
			return Err(MonochangeError::Config(format!(
				"versioned file `{display_path}` does not contain a `{field}` string field"
			)));
		}
	}

	Ok(())
}

/// Resolve a dotted `field` path against a parsed deno manifest.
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
	&["imports"]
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
		.filter(|package| package.ecosystem == Ecosystem::Deno)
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
#[path = "__tests__/lib_tests.rs"]
mod tests;
