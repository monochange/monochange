#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![deny(clippy::all)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeGoCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_go` discovers Go modules from `go.mod` files for the shared planner.
//!
//! Reach for this crate when you need to scan standalone `go.mod` files, parse module metadata and `require` dependencies, infer `go mod tidy`, and preserve Go's tag-based versioning model in mixed-language release plans.
//!
//! ## Why use it?
//!
//! - discover root and multi-module Go repositories through `go.mod` manifests
//! - normalize Go module paths and `require` edges for shared release planning
//! - update internal dependency requirements without treating `go.sum` as a lockfile
//! - model Go releases as VCS tags, including path-prefixed tags for submodules
//!
//! ## Best for
//!
//! - scanning Go modules into normalized workspace records
//! - adding Go dependency edges to a mixed-language release plan
//! - refreshing `go.mod` and `go.sum` through `go mod tidy` after manifest rewrites
//! - publishing Go modules by creating tags such as `v1.2.3` or `api/v1.2.3`
//!
//! ## Public entry points
//!
//! - `discover_go_modules(root)` discovers `go.mod` modules under a repository root
//! - `parse_go_module(path, root)` parses one module manifest into package metadata
//! - `update_go_mod_text(contents, dependencies)` rewrites matching `require` directives
//! - `discover_lockfiles(package)` reports Go checksum artifacts for command-based refreshes
//!
//! ## Scope
//!
//! - `go.mod` module directive parsing
//! - direct and grouped `require` dependency extraction
//! - Go semantic import version handling through module paths
//! - command inference for `go mod tidy`
//! - metadata used by publishing for Go proxy lookup and path-prefixed VCS tags
//! <!-- {/monochangeGoCrateDocs} -->

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use monochange_core::AdapterDiscovery;
use monochange_core::DependencyKind;
use monochange_core::Ecosystem;
use monochange_core::EcosystemAdapter;
use monochange_core::LockfileCommandExecution;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageDependency;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use monochange_core::ShellConfig;
use monochange_core::WorkspaceDiscoveryScan;
use monochange_core::normalize_path;
use monochange_publish::PublishRequest;
use monochange_publish::go_module_path;
use semver::Version;
use walkdir::DirEntry;
use walkdir::WalkDir;

pub const GO_MOD_FILE: &str = "go.mod";
pub const GO_SUM_FILE: &str = "go.sum";

pub struct GoAdapter;

#[must_use]
pub const fn adapter() -> GoAdapter {
	GoAdapter
}

impl EcosystemAdapter for GoAdapter {
	fn ecosystem(&self) -> Ecosystem {
		Ecosystem::Go
	}

	fn discover(&self, root: &Path) -> MonochangeResult<AdapterDiscovery> {
		discover_go_modules(root)
	}

	fn uses_workspace_scan(&self) -> bool {
		true
	}

	fn discover_with_scan(
		&self,
		_root: &Path,
		scan: &WorkspaceDiscoveryScan,
	) -> MonochangeResult<AdapterDiscovery> {
		Ok(discover_go_modules_from_manifests(
			&scan.normalized_root,
			&scan.go_manifests,
			true,
		))
	}

	fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
	) -> MonochangeResult<Option<PackageRecord>> {
		load_configured_go_package(root, package_path)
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

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum GoVersionedFileKind {
	GoMod,
	GoSum,
}

#[must_use]
pub fn supported_versioned_file_kind(path: &Path) -> Option<GoVersionedFileKind> {
	let file_name = path
		.file_name()
		.and_then(|name| name.to_str())
		.unwrap_or_default();

	match file_name {
		GO_MOD_FILE => Some(GoVersionedFileKind::GoMod),
		GO_SUM_FILE => Some(GoVersionedFileKind::GoSum),
		_ => None,
	}
}

pub fn discover_lockfiles(package: &PackageRecord) -> Vec<PathBuf> {
	let manifest_dir = package
		.manifest_path
		.parent()
		.map_or_else(|| package.workspace_root.clone(), Path::to_path_buf);
	[manifest_dir.join(GO_SUM_FILE)]
		.into_iter()
		.filter(|path| path.exists())
		.collect()
}

pub fn default_lockfile_commands(package: &PackageRecord) -> Vec<LockfileCommandExecution> {
	let manifest_dir = package
		.manifest_path
		.parent()
		.unwrap_or(&package.workspace_root)
		.to_path_buf();
	// Always infer `go mod tidy` for Go modules — it updates both go.mod
	// (removes unused, adds missing) and go.sum (refreshes checksums).
	vec![LockfileCommandExecution {
		command: "go mod tidy".to_string(),
		cwd: manifest_dir,
		shell: ShellConfig::None,
	}]
}

pub fn write_go_placeholder_manifest(dir: &Path, request: &PublishRequest) -> MonochangeResult<()> {
	let contents = format!(
		"module {}

go 1.22
",
		go_module_path(request)
	);
	fs::write(dir.join("go.mod"), contents)
		.map_err(|error| MonochangeError::Io(format!("failed to write go.mod: {error}")))
}

/// Update a `go.mod` file's require directives for cross-module dependencies.
///
/// When module `shared` bumps to `v1.3.0`, this updates:
/// ```text
/// require github.com/org/repo/shared v1.2.0
/// ```
/// to:
/// ```text
/// require github.com/org/repo/shared v1.3.0
/// ```
pub fn update_go_mod_text(
	contents: &str,
	versioned_deps: &std::collections::BTreeMap<String, String>,
) -> String {
	if versioned_deps.is_empty() {
		return contents.to_string();
	}

	// Resolve short dependency keys against the module paths this file actually
	// requires. A short key (`shared`) names the module whose own identity is
	// that key, but only when exactly one required path claims it: when both
	// `github.com/acme/core` and `github.com/other/core` are required, a `core`
	// key cannot say which one the release owns, so neither is rewritten.
	let resolved = resolve_short_dependency_keys(contents, versioned_deps);

	let mut result = String::with_capacity(contents.len());

	for line in contents.lines() {
		let updated = update_require_line(line, versioned_deps, &resolved);
		result.push_str(&updated);
		result.push('\n');
	}

	if !contents.ends_with('\n') && result.ends_with('\n') {
		result.pop();
	}

	result
}

/// Map each short dependency key to the single module path it unambiguously names.
///
/// Returns nothing for a key that more than one required path could satisfy, so
/// callers skip rather than guess.
fn resolve_short_dependency_keys(
	contents: &str,
	versioned_deps: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
	let mut candidates =
		std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();

	for line in contents.lines() {
		let Some(module_path) = required_module_path(line) else {
			continue;
		};
		let identity = derive_module_name(&module_path);

		for key in versioned_deps.keys() {
			if identity == *key {
				candidates
					.entry(key.clone())
					.or_default()
					.insert(module_path.clone());
			}
		}
	}

	candidates
		.into_iter()
		.filter_map(|(key, paths)| {
			let mut paths = paths.into_iter();
			let first = paths.next()?;
			paths.next().is_none().then_some((key, first))
		})
		.collect()
}

/// The module path a `require` line names, with quotes removed.
fn required_module_path(line: &str) -> Option<String> {
	let trimmed = line.trim();

	if trimmed.starts_with("//")
		|| trimmed.starts_with("module ")
		|| trimmed.starts_with("go ")
		|| trimmed.starts_with("replace ")
		|| trimmed.starts_with("exclude ")
		|| trimmed.starts_with("retract ")
		|| trimmed == "require ("
		|| trimmed == ")"
		|| trimmed == "require"
	{
		return None;
	}

	let parts: Vec<&str> = match trimmed.strip_prefix("require ") {
		Some(rest) => rest.split_whitespace().collect(),
		None => trimmed.split_whitespace().collect(),
	};

	let raw = parts.first().copied()?;

	if parts.len() < 2 {
		return None;
	}

	Some(unquote_module_path(raw).to_string())
}

/// Strip the quotes Go allows around a module path.
fn unquote_module_path(path: &str) -> &str {
	path.strip_prefix('"')
		.and_then(|rest| rest.strip_suffix('"'))
		.unwrap_or(path)
}

/// Update a single `require` line if it matches a versioned dependency.
///
/// Handles both standalone require lines and lines inside a require block:
/// - `require github.com/org/shared v1.0.0`
/// - `  github.com/org/shared v1.0.0`
/// - `  github.com/org/shared v1.0.0 // indirect`
///
/// Entries are matched by full module path first so two workspace modules that
/// share a last segment (or an external module whose last segment collides with
/// a workspace package name) never rewrite each other. A short key is honored
/// only when `resolved` says exactly one required path claims it.
fn update_require_line(
	line: &str,
	versioned_deps: &std::collections::BTreeMap<String, String>,
	resolved: &std::collections::BTreeMap<String, String>,
) -> String {
	let trimmed = line.trim();

	if trimmed.is_empty()
		|| trimmed.starts_with("//")
		|| trimmed.starts_with("module ")
		|| trimmed.starts_with("go ")
		|| trimmed.starts_with("replace ")
		|| trimmed.starts_with("exclude ")
		|| trimmed.starts_with("retract ")
		|| trimmed == "require ("
		|| trimmed == ")"
		|| trimmed == "require"
	{
		return line.to_string();
	}

	let parts: Vec<&str> = if let Some(rest) = trimmed.strip_prefix("require ") {
		rest.split_whitespace().collect()
	} else {
		trimmed.split_whitespace().collect()
	};

	if parts.len() < 2 {
		return line.to_string();
	}

	let raw_module_path = parts.first().copied().unwrap_or_default();

	// A quoted module path (`"github.com/acme/core"`) is legal Go. Unquote it for
	// matching so a quoted require resolves like a bare one, while the original
	// spelling is what gets written back.
	let module_path = unquote_module_path(raw_module_path);
	let module_name = module_path.rsplit('/').next().unwrap_or(module_path);

	// Strip version suffix from module name (e.g., `shared/v2` → `shared`)
	let clean_name = module_name
		.strip_prefix('v')
		.and_then(|rest| {
			rest.chars()
				.all(|ch| ch.is_ascii_digit())
				.then_some(module_name)
		})
		.map_or(module_name, |_| {
			module_path.rsplit('/').nth(1).unwrap_or(module_path)
		});

	// The authoritative full module path wins. A short key applies only when the
	// document made it unambiguous (see `resolve_short_dependency_keys`), so a
	// key of `core` never rewrites `github.com/other/core` while
	// `github.com/acme/core` is also required.
	let resolved_short = resolved
		.get(clean_name)
		.filter(|path| path.as_str() == module_path);
	let direct = versioned_deps.get(module_path);
	let via_short = resolved_short.and_then(|_| versioned_deps.get(clean_name));

	if let Some(new_version) = direct.or(via_short) {
		let go_version = if new_version.starts_with('v') {
			new_version.clone()
		} else {
			format!("v{new_version}")
		};

		let prefix = &line[..line.len() - line.trim_start().len()];
		let comment = if let Some(comment_start) = trimmed.find("//") {
			let after_version = &trimmed[comment_start..];
			format!(" {after_version}")
		} else {
			String::new()
		};

		if trimmed.starts_with("require ") {
			format!("{prefix}require {raw_module_path} {go_version}{comment}")
		} else {
			format!("{prefix}{raw_module_path} {go_version}{comment}")
		}
	} else {
		line.to_string()
	}
}

#[tracing::instrument(skip_all)]
pub fn discover_go_modules(root: &Path) -> MonochangeResult<AdapterDiscovery> {
	let normalized_root = normalize_path(root);
	let manifests = find_all_go_mod_files(&normalized_root);
	Ok(discover_go_modules_from_manifests(
		&normalized_root,
		&manifests,
		true,
	))
}

fn discover_go_modules_from_manifests(
	root: &Path,
	manifests: &[PathBuf],
	already_normalized: bool,
) -> AdapterDiscovery {
	let mut packages = Vec::new();
	let mut warnings = Vec::new();

	for go_mod_path in manifests {
		match parse_go_module_normalized(go_mod_path, root, already_normalized) {
			Ok(Some(package)) => packages.push(package),
			Ok(None) => {}
			Err(error) => {
				warnings.push(format!("skipped {}: {error}", go_mod_path.display()));
			}
		}
	}

	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);

	tracing::debug!(packages = packages.len(), "discovered go modules");

	AdapterDiscovery { packages, warnings }
}

/// Load the package record for a configured Go module directory.
///
/// Go module versions live in VCS tags rather than the manifest, so the
/// returned record carries no `current_version`; release planning resolves the
/// baseline from release tags.
pub fn load_configured_go_package(
	root: &Path,
	package_path: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	let go_mod_path = package_path.join(GO_MOD_FILE);

	if !go_mod_path.is_file() {
		return Ok(None);
	}

	parse_go_module(&go_mod_path, root)
}

fn parse_go_module(go_mod_path: &Path, root: &Path) -> MonochangeResult<Option<PackageRecord>> {
	parse_go_module_normalized(go_mod_path, root, false)
}

fn parse_go_module_normalized(
	go_mod_path: &Path,
	root: &Path,
	already_normalized: bool,
) -> MonochangeResult<Option<PackageRecord>> {
	let contents = fs::read_to_string(go_mod_path).map_err(|error| {
		MonochangeError::Io(format!("failed to read {}: {error}", go_mod_path.display()))
	})?;

	let module_path = parse_module_path(&contents);
	let Some(module_path) = module_path else {
		return Ok(None);
	};

	let name = derive_module_name(&module_path);

	let mut record = if already_normalized {
		PackageRecord::new_normalized(
			Ecosystem::Go,
			&name,
			go_mod_path.to_path_buf(),
			root.to_path_buf(),
			None, // Go versions come from git tags, not manifest files
			PublishState::Public,
		)
	} else {
		PackageRecord::new(
			Ecosystem::Go,
			&name,
			go_mod_path.to_path_buf(),
			root.to_path_buf(),
			None, // Go versions come from git tags, not manifest files
			PublishState::Public,
		)
	};

	record
		.metadata
		.insert("module_path".to_string(), module_path.clone());

	let normalized_dir = record
		.manifest_path
		.parent()
		.unwrap_or_else(|| Path::new("."));
	let relative_path = normalized_dir
		.strip_prefix(&record.workspace_root)
		.unwrap_or(Path::new(""))
		.to_string_lossy()
		.to_string();

	if !relative_path.is_empty() && relative_path != "." {
		record
			.metadata
			.insert("relative_path".to_string(), relative_path);
	}

	record.declared_dependencies = parse_require_directives(&contents);

	Ok(Some(record))
}

fn parse_module_path(contents: &str) -> Option<String> {
	for line in contents.lines() {
		let trimmed = line.trim();

		if let Some(path) = trimmed.strip_prefix("module ") {
			return Some(path.trim().to_string());
		}
	}

	None
}

/// Derive a human-friendly module name from a Go module path.
///
/// This is also the identity `require` directive matching uses: the last
/// non-major-version segment of the module path.
///
/// `github.com/org/repo` → `repo`
/// `github.com/org/repo/api` → `api`
/// `github.com/org/repo/api/v2` → `api`
#[must_use]
pub fn derive_module_name(module_path: &str) -> String {
	let segments: Vec<&str> = module_path.split('/').collect();

	for segment in segments.iter().rev() {
		if !is_major_version_suffix(segment) {
			return (*segment).to_string();
		}
	}

	module_path.to_string()
}

/// Check if a path segment is a major version suffix like `v2`, `v3`, etc.
/// In Go, only v2+ appear as import path suffixes. `v0` and `v1` are not
/// path suffixes.
fn is_major_version_suffix(segment: &str) -> bool {
	segment.strip_prefix('v').is_some_and(|rest| {
		!rest.is_empty()
			&& rest.chars().all(|ch| ch.is_ascii_digit())
			&& rest.parse::<u64>().is_ok_and(|n| n >= 2)
	})
}

fn parse_require_directives(contents: &str) -> Vec<PackageDependency> {
	let mut deps = Vec::new();
	let mut in_require_block = false;

	for line in contents.lines() {
		let trimmed = line.trim();

		if trimmed == "require (" {
			in_require_block = true;
			continue;
		}

		if trimmed == ")" {
			in_require_block = false;
			continue;
		}

		if let Some(rest) = trimmed.strip_prefix("require ") {
			if !rest.starts_with('(')
				&& let Some(dep) = parse_require_entry(rest)
			{
				deps.push(dep);
			}
			continue;
		}

		if in_require_block && let Some(dep) = parse_require_entry(trimmed) {
			deps.push(dep);
		}
	}

	deps
}

fn parse_require_entry(entry: &str) -> Option<PackageDependency> {
	let parts: Vec<&str> = entry.split_whitespace().collect();

	if parts.len() < 2 {
		return None;
	}

	let module_path = *parts.first()?;
	let version_str = *parts.get(1)?;
	let is_indirect = parts.contains(&"indirect");
	let name = derive_module_name(module_path);

	let constraint = version_str
		.strip_prefix('v')
		.map(ToString::to_string)
		.or_else(|| Some(version_str.to_string()));

	let kind = if is_indirect {
		DependencyKind::Development
	} else {
		DependencyKind::Runtime
	};

	Some(PackageDependency {
		name,
		kind,
		version_constraint: constraint,
		optional: false,
		source_field: Some("require".to_string()),
	})
}

/// Parse a Go semver version string like `v1.2.3` into a `semver::Version`.
pub fn parse_go_version(version_str: &str) -> Option<Version> {
	let stripped = version_str.strip_prefix('v').unwrap_or(version_str);
	Version::parse(stripped).ok()
}

fn find_all_go_mod_files(root: &Path) -> Vec<PathBuf> {
	WalkDir::new(root)
		.into_iter()
		.filter_entry(should_descend)
		.filter_map(Result::ok)
		.filter(|entry| entry.file_name() == GO_MOD_FILE)
		.map(DirEntry::into_path)
		.map(|path| normalize_path(&path))
		.collect()
}

fn should_descend(entry: &DirEntry) -> bool {
	let file_name = entry.file_name().to_string_lossy();
	!matches!(
		file_name.as_ref(),
		".git" | "vendor" | "node_modules" | "target" | ".devenv" | "book" | "testdata"
	)
}

/// Validate that a Go versioned file contains a readable version field.
///
/// Currently returns `Ok(())` because Go ecosystem files (`go.mod`)
/// are not validated at the config layer.
pub fn validate_versioned_file(
	_full_path: &Path,
	_display_path: &str,
	_custom_fields: Option<&[String]>,
) -> MonochangeResult<()> {
	Ok(())
}

/// Return the default dependency-version prefix for this ecosystem.
#[must_use]
pub fn default_dependency_version_prefix() -> &'static str {
	""
}

/// Return the manifest fields that usually contain dependency versions.
#[must_use]
pub fn default_dependency_fields() -> &'static [&'static str] {
	&["require"]
}
#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
