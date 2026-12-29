#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeCargoCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_cargo` discovers Cargo packages and surfaces Rust-specific release evidence.
//!
//! Reach for this crate when you want to scan Cargo workspaces into normalized `monochange_core` records and optionally feed Rust semver evidence into release planning.
//!
//! ## Why use it?
//!
//! - discover Cargo workspaces and standalone crates with one adapter
//! - normalize crate manifests and dependency edges for the shared planner
//! - attach Rust semver evidence through `RustSemverProvider`
//!
//! ## Best for
//!
//! - building Cargo-aware discovery flows without the full CLI
//! - feeding Rust semver evidence into release planning
//! - converting Cargo workspace structure into shared `monochange_core` records
//!
//! ## Public entry points
//!
//! - `discover_cargo_packages(root)` discovers Cargo workspaces and standalone crates
//! - `CargoAdapter` exposes the shared adapter interface
//! - `RustSemverProvider` parses explicit Rust semver evidence from change input
//!
//! ## Scope
//!
//! - Cargo workspace glob expansion
//! - crate manifest parsing
//! - normalized dependency extraction
//! - Rust semver provider integration for release planning
//! <!-- {/monochangeCargoCrateDocs} -->
pub mod analysis;
pub mod lints;
mod semver_checks;

type TomlValue = Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

pub use analysis::CargoSemanticAnalyzer;
pub use analysis::semantic_analyzer;
pub use analysis::semantic_analyzer_with_settings;
use monochange_core::AdapterDiscovery;
use monochange_core::BumpSeverity;
use monochange_core::ChangeSignal;
use monochange_core::CompatibilityAssessment;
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
use monochange_core::ShellConfig;
use monochange_core::SourceConfiguration;
use monochange_core::WorkspaceDiscoveryScan;
use monochange_core::normalize_path;
use monochange_semver::CompatibilityProvider;
use semver::Version;
use toml::Value;
use toml_edit::DocumentMut;
use toml_edit::Item;
use toml_edit::TableLike;
use toml_edit::Value as EditValue;
use toml_edit::value;
use walkdir::WalkDir;

pub const CARGO_MANIFEST_FILE: &str = "Cargo.toml";
pub const RUST_SEMVER_PROVIDER_ID: &str = "rust-semver";

pub struct CargoAdapter;

/// Return the shared Cargo ecosystem adapter.
#[must_use]
pub const fn adapter() -> CargoAdapter {
	CargoAdapter
}

impl EcosystemAdapter for CargoAdapter {
	fn ecosystem(&self) -> Ecosystem {
		Ecosystem::Cargo
	}

	fn discover(&self, root: &Path) -> MonochangeResult<AdapterDiscovery> {
		discover_cargo_packages(root)
	}

	fn uses_workspace_scan(&self) -> bool {
		true
	}

	fn discover_with_scan(
		&self,
		_root: &Path,
		scan: &WorkspaceDiscoveryScan,
	) -> MonochangeResult<AdapterDiscovery> {
		discover_cargo_packages_from_manifests(&scan.normalized_root, &scan.cargo_manifests)
	}

	fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
	) -> MonochangeResult<Option<PackageRecord>> {
		load_configured_cargo_package(root, package_path)
	}

	fn load_configured_batch(
		&self,
		root: &Path,
		package_paths: &[PathBuf],
	) -> MonochangeResult<Vec<Option<PackageRecord>>> {
		load_configured_cargo_packages(root, package_paths)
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
pub enum CargoVersionedFileKind {
	Manifest,
	Lock,
}

/// Classify a Cargo versioned file path.
pub fn supported_versioned_file_kind(path: &Path) -> Option<CargoVersionedFileKind> {
	let file_name = path
		.file_name()
		.and_then(|name| name.to_str())
		.unwrap_or_default();

	if file_name == "Cargo.lock" {
		Some(CargoVersionedFileKind::Lock)
	} else if path.extension().and_then(|ext| ext.to_str()) == Some("toml") {
		Some(CargoVersionedFileKind::Manifest)
	} else {
		None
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

	let mut discovered = [scope.join("Cargo.lock")]
		.into_iter()
		.filter(|path| path.exists())
		.collect::<Vec<_>>();

	if discovered.is_empty() && scope != manifest_dir {
		discovered.extend(
			[manifest_dir.join("Cargo.lock")]
				.into_iter()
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
			LockfileCommandExecution {
				command: "cargo generate-lockfile".to_string(),
				cwd: lockfile
					.parent()
					.unwrap_or(&package.workspace_root)
					.to_path_buf(),
				shell: ShellConfig::None,
			}
		})
		.collect()
}

/// Return `true` when a lockfile still needs command-based refresh.
pub fn lockfile_requires_command_refresh(lockfile: &Path, packages: &[&PackageRecord]) -> bool {
	let Ok(contents) = fs::read_to_string(lockfile) else {
		return true;
	};
	let Ok(document) = toml::from_str::<Value>(&contents) else {
		return true;
	};

	let locked_package_names = document
		.get("package")
		.and_then(Value::as_array)
		.into_iter()
		.flatten()
		.filter_map(|package| package.get("name").and_then(Value::as_str))
		.collect::<HashSet<_>>();

	if locked_package_names.is_empty() {
		return true;
	}

	let workspace_package_names = packages
		.iter()
		.map(|package| package.name.as_str())
		.collect::<HashSet<_>>();

	packages.iter().any(|package| {
		package
			.declared_dependencies
			.iter()
			.filter(|dependency| !dependency.optional)
			.any(|dependency| {
				!workspace_package_names.contains(dependency.name.as_str())
					&& !locked_package_names.contains(dependency.name.as_str())
			})
	})
}

/// Validate version-group assignments for workspace-version Cargo packages.
#[must_use = "the validation result must be checked"]
pub fn validate_workspace_version_groups(packages: &[PackageRecord]) -> MonochangeResult<()> {
	let mut workspace_versioned = BTreeMap::<PathBuf, Vec<&PackageRecord>>::new();

	for package in packages {
		if package.ecosystem == Ecosystem::Cargo
			&& package.metadata.contains_key("config_id")
			&& package
				.metadata
				.get("uses_workspace_version")
				.map(String::as_str)
				== Some("true")
		{
			workspace_versioned
				.entry(package.workspace_root.clone())
				.or_default()
				.push(package);
		}
	}

	for packages in workspace_versioned.values() {
		if packages.len() < 2 {
			continue;
		}

		let group_ids = packages
			.iter()
			.map(|package| package.version_group_id.as_deref())
			.collect::<BTreeSet<_>>();

		if group_ids.len() > 1 || group_ids.contains(&None) {
			let details = packages
				.iter()
				.map(|package| {
					match &package.version_group_id {
						Some(group_id) => format!("`{}` in group `{}`", package.name, group_id),
						None => format!("`{}` not in any group", package.name),
					}
				})
				.collect::<Vec<_>>();

			return Err(MonochangeError::Config(format!(
				"cargo packages using `version.workspace = true` must belong to the same version group, but found mismatched assignments: {}",
				details.join(", ")
			)));
		}
	}

	Ok(())
}

/// Update a parsed Cargo manifest or lockfile in memory.
pub fn update_versioned_file(
	document: &mut DocumentMut,
	kind: CargoVersionedFileKind,
	fields: &[&str],
	owner_version: Option<&str>,
	shared_release_version: Option<&str>,
	versioned_deps: &BTreeMap<String, String>,
	raw_versions: &BTreeMap<String, String>,
) {
	match kind {
		CargoVersionedFileKind::Lock => {
			if let Some(packages) = document
				.get_mut("package")
				.and_then(Item::as_array_of_tables_mut)
			{
				for package in packages.iter_mut() {
					let Some(package_name) = package.get("name").and_then(Item::as_str) else {
						continue;
					};

					if let Some(version) = raw_versions.get(package_name) {
						set_table_value(package, "version", version);
					}
				}
			}
		}
		CargoVersionedFileKind::Manifest => {
			update_manifest_owner_version(document, owner_version);
			for field in fields {
				update_manifest_field(
					document,
					field,
					owner_version,
					shared_release_version,
					versioned_deps,
				);
			}

			if has_workspace_version(document) {
				update_manifest_workspace_version(document, shared_release_version);
			}

			if !fields_target_workspace_dependencies(fields) {
				update_workspace_dependencies(document, versioned_deps);
			}
		}
	}
}

/// Update Cargo manifest or lockfile text while preserving formatting where possible.
pub fn update_versioned_file_text(
	contents: &str,
	kind: CargoVersionedFileKind,
	fields: &[&str],
	owner_version: Option<&str>,
	shared_release_version: Option<&str>,
	versioned_deps: &BTreeMap<String, String>,
	raw_versions: &BTreeMap<String, String>,
) -> Result<String, toml_edit::TomlError> {
	if kind == CargoVersionedFileKind::Lock {
		return Ok(update_lockfile_text(contents, raw_versions));
	}

	let mut document = contents.parse::<DocumentMut>()?;
	update_versioned_file(
		&mut document,
		kind,
		fields,
		owner_version,
		shared_release_version,
		versioned_deps,
		raw_versions,
	);
	Ok(document.to_string())
}

fn update_lockfile_text(contents: &str, raw_versions: &BTreeMap<String, String>) -> String {
	use std::borrow::Cow;

	let mut lines: Vec<Cow<'_, str>> = contents.split_inclusive('\n').map(Cow::Borrowed).collect();
	let mut line_index = 0;
	let mut modified = false;

	while let Some(current_line) = lines.get(line_index) {
		if current_line.trim() != "[[package]]" {
			line_index += 1;
			continue;
		}

		let section_start = line_index + 1;
		let section_end = lines
			.iter()
			.skip(section_start)
			.position(|line| line.trim() == "[[package]]")
			.map_or(lines.len(), |offset| section_start + offset);

		let package_name = lines
			.iter()
			.skip(section_start)
			.take(section_end.saturating_sub(section_start))
			.find_map(|line| {
				parse_toml_basic_string_assignment(line, "name").map(|(_, _, value)| value)
			});
		let Some(package_name) = package_name else {
			line_index = section_end;
			continue;
		};
		let Some(version) = raw_versions.get(&package_name) else {
			line_index = section_end;
			continue;
		};

		for section_line in lines
			.iter_mut()
			.skip(section_start)
			.take(section_end.saturating_sub(section_start))
		{
			let Some((value_start, value_end, existing)) =
				parse_toml_basic_string_assignment(section_line, "version")
			else {
				continue;
			};
			if existing != *version {
				let mut owned = section_line.as_ref().to_string();
				owned.replace_range(value_start..value_end, version);
				*section_line = Cow::Owned(owned);
				modified = true;
			}
			break;
		}

		line_index = section_end;
	}

	if !modified {
		return contents.to_string();
	}

	let mut result = String::with_capacity(contents.len());
	for line in lines {
		result.push_str(&line);
	}
	result
}

fn parse_toml_basic_string_assignment(line: &str, key: &str) -> Option<(usize, usize, String)> {
	let trimmed_line = line.trim_end_matches(['\n', '\r']);
	let content_start = trimmed_line
		.char_indices()
		.find_map(|(index, ch)| (!ch.is_whitespace()).then_some(index))
		.unwrap_or(trimmed_line.len());
	let key_start = content_start;
	let key_end = key_start + key.len();
	let remainder = trimmed_line.get(key_start..)?;
	let remainder = remainder.strip_prefix(key)?;
	let equals_start = remainder
		.char_indices()
		.find_map(|(index, ch)| (!ch.is_whitespace()).then_some(index))?;

	if remainder.get(equals_start..=equals_start)? != "=" {
		return None;
	}

	let value_start_in_remainder = remainder[equals_start + 1..]
		.char_indices()
		.find_map(|(index, ch)| (!ch.is_whitespace()).then_some(equals_start + 1 + index))?;

	if remainder.get(value_start_in_remainder..=value_start_in_remainder)? != "\"" {
		return None;
	}

	let value_start = key_end + value_start_in_remainder + 1;
	let value_end = trimmed_line
		.get(value_start..)?
		.find('"')
		.map(|offset| value_start + offset)?;
	Some((
		value_start,
		value_end,
		trimmed_line[value_start..value_end].to_string(),
	))
}

fn update_manifest_owner_version(document: &mut DocumentMut, owner_version: Option<&str>) {
	let Some(owner_version) = owner_version else {
		return;
	};
	let Some(package_table) = document
		.get_mut("package")
		.and_then(Item::as_table_like_mut)
	else {
		return;
	};
	let uses_workspace_version = package_table
		.get("version")
		.is_some_and(uses_workspace_marker);

	if !uses_workspace_version {
		set_table_value(package_table, "version", owner_version);
	}
}

/// Return whether `[workspace.package]` has a version that crates can inherit.
fn has_workspace_version(document: &DocumentMut) -> bool {
	document
		.get("workspace")
		.and_then(|workspace| workspace.get("package"))
		.is_some_and(|package| package.get("version").is_some())
}

fn update_manifest_workspace_version(
	document: &mut DocumentMut,
	shared_release_version: Option<&str>,
) {
	let Some(shared_release_version) = shared_release_version else {
		return;
	};
	let Some(workspace_package) = document
		.get_mut("workspace")
		.and_then(Item::as_table_like_mut)
		.and_then(|workspace| workspace.get_mut("package"))
		.and_then(Item::as_table_like_mut)
	else {
		return;
	};
	set_table_value(workspace_package, "version", shared_release_version);
}

fn update_workspace_dependencies(
	document: &mut DocumentMut,
	versioned_deps: &BTreeMap<String, String>,
) {
	let Some(workspace_deps) = document
		.get_mut("workspace")
		.and_then(Item::as_table_like_mut)
		.and_then(|workspace| workspace.get_mut("dependencies"))
		.and_then(Item::as_table_like_mut)
	else {
		return;
	};

	for (key, entry) in workspace_deps.iter_mut() {
		if let Some(dep_version) = versioned_deps.get(key.get()) {
			update_dependency_entry(entry, dep_version);
		}
	}
}

fn update_manifest_field(
	document: &mut DocumentMut,
	field: &str,
	owner_version: Option<&str>,
	shared_release_version: Option<&str>,
	versioned_deps: &BTreeMap<String, String>,
) {
	let segments = normalized_manifest_field_segments(field);

	match segments.as_slice() {
		["package", "version"] => update_manifest_owner_version(document, owner_version),
		["workspace", "package", "version"] => {
			update_manifest_workspace_version(document, shared_release_version.or(owner_version));
		}

		[table] if is_dependency_table(table) => {
			let Some(table) = document.get_mut(table).and_then(Item::as_table_like_mut) else {
				return;
			};
			for (key, entry) in table.iter_mut() {
				if let Some(dep_version) = versioned_deps.get(key.get()) {
					update_dependency_entry(entry, dep_version);
				}
			}
		}

		["workspace", "dependencies"] => update_workspace_dependencies(document, versioned_deps),

		[table, dep_name] if is_dependency_table(table) => {
			let Some(dep_version) = versioned_deps.get(*dep_name) else {
				return;
			};
			let Some(table) = document.get_mut(table).and_then(Item::as_table_like_mut) else {
				return;
			};
			update_dependency_by_name(table, dep_name, dep_version);
		}

		[table, dep_name, "version"] if is_dependency_table(table) => {
			let Some(dep_version) = versioned_deps.get(*dep_name) else {
				return;
			};
			let Some(table) = document.get_mut(table).and_then(Item::as_table_like_mut) else {
				return;
			};
			update_dependency_version_by_name(table, dep_name, dep_version);
		}

		["workspace", "dependencies", dep_name] => {
			let Some(dep_version) = versioned_deps.get(*dep_name) else {
				return;
			};
			let Some(workspace_deps) = document
				.get_mut("workspace")
				.and_then(Item::as_table_like_mut)
				.and_then(|workspace| workspace.get_mut("dependencies"))
				.and_then(Item::as_table_like_mut)
			else {
				return;
			};
			update_dependency_by_name(workspace_deps, dep_name, dep_version);
		}
		["workspace", "dependencies", dep_name, "version"] => {
			let Some(dep_version) = versioned_deps.get(*dep_name) else {
				return;
			};
			let Some(workspace_deps) = document
				.get_mut("workspace")
				.and_then(Item::as_table_like_mut)
				.and_then(|workspace| workspace.get_mut("dependencies"))
				.and_then(Item::as_table_like_mut)
			else {
				return;
			};
			update_dependency_version_by_name(workspace_deps, dep_name, dep_version);
		}
		_ => {
			if let Some(version) = shared_release_version.or(owner_version) {
				set_table_value_by_path(document.as_table_mut(), &segments, version);
			}
		}
	}
}

fn fields_target_workspace_dependencies(fields: &[&str]) -> bool {
	fields.iter().any(|field| {
		matches!(
			normalized_manifest_field_segments(field).as_slice(),
			["workspace", "dependencies"] | ["workspace", "dependencies", ..]
		)
	})
}

fn normalized_manifest_field_segments(field: &str) -> Vec<&str> {
	let mut segments = field
		.split('.')
		.filter(|segment| !segment.is_empty())
		.map(normalize_manifest_field_segment)
		.collect::<Vec<_>>();

	if matches!(segments.as_slice(), ["workspace", "version"]) {
		segments = vec!["workspace", "package", "version"];
	}

	segments
}

fn normalize_manifest_field_segment(segment: &str) -> &str {
	match segment {
		"dev_dependencies" => "dev-dependencies",
		"build_dependencies" => "build-dependencies",
		_ => segment,
	}
}

fn is_dependency_table(segment: &str) -> bool {
	matches!(
		segment,
		"dependencies" | "dev-dependencies" | "build-dependencies"
	)
}

fn update_dependency_by_name(table: &mut dyn TableLike, dep_name: &str, version: &str) {
	let Some(entry) = table.get_mut(dep_name) else {
		return;
	};
	update_dependency_entry(entry, version);
}

fn update_dependency_version_by_name(table: &mut dyn TableLike, dep_name: &str, version: &str) {
	let Some(entry) = table.get_mut(dep_name) else {
		return;
	};
	update_dependency_version_field(entry, version);
}

fn update_dependency_entry(entry: &mut Item, version: &str) {
	if entry.is_str() {
		set_item_string(entry, version);

		return;
	}

	let Some(entry_table) = entry.as_table_like_mut() else {
		return;
	};
	let uses_workspace = entry_table
		.get("workspace")
		.is_some_and(uses_workspace_marker);

	if !uses_workspace {
		set_table_value(entry_table, "version", version);
	}
}

fn update_dependency_version_field(entry: &mut Item, version: &str) {
	let Some(entry_table) = entry.as_table_like_mut() else {
		return;
	};
	let uses_workspace = entry_table
		.get("workspace")
		.is_some_and(uses_workspace_marker);

	if !uses_workspace {
		set_table_value(entry_table, "version", version);
	}
}

fn uses_workspace_marker(item: &Item) -> bool {
	item.as_bool() == Some(true)
		|| item
			.as_inline_table()
			.and_then(|table| table.get("workspace"))
			.and_then(EditValue::as_bool)
			== Some(true)
}

fn set_table_value(table: &mut dyn TableLike, key: &str, version: &str) {
	if let Some(item) = table.get_mut(key) {
		set_item_string(item, version);
	} else {
		table.insert(key, value(version));
	}
}

fn set_table_value_by_path(table: &mut dyn TableLike, path: &[&str], version: &str) {
	let Some((head, tail)) = path.split_first() else {
		return;
	};

	if tail.is_empty() {
		set_table_value(table, head, version);

		return;
	}

	let Some(item) = table.get_mut(head) else {
		return;
	};
	let Some(next_table) = item.as_table_like_mut() else {
		return;
	};
	set_table_value_by_path(next_table, tail, version);
}

fn set_item_string(item: &mut Item, version: &str) {
	if let Some(existing_value) = item.as_value() {
		let mut new_value = EditValue::from(version);
		*new_value.decor_mut() = existing_value.decor().clone();
		*item = Item::Value(new_value);
	} else {
		*item = value(version);
	}
}

pub struct RustSemverProvider;

impl CompatibilityProvider for RustSemverProvider {
	fn provider_id(&self) -> &'static str {
		RUST_SEMVER_PROVIDER_ID
	}

	fn assess(
		&self,
		package: &PackageRecord,
		change_signal: &ChangeSignal,
	) -> Option<CompatibilityAssessment> {
		if package.ecosystem != Ecosystem::Cargo {
			return None;
		}

		change_signal
			.evidence_refs
			.iter()
			.find_map(|reference| parse_rust_semver_evidence(reference, &package.id))
	}
}

#[tracing::instrument(skip_all)]
#[must_use = "the discovery result must be checked"]
/// Discover Cargo packages rooted at `root`.
pub fn discover_cargo_packages(root: &Path) -> MonochangeResult<AdapterDiscovery> {
	// Walk the directory tree once and reuse the results for both workspace
	// manifest discovery and standalone package discovery.
	let normalized_root = normalize_path(root);
	let all_manifests = find_all_manifests(&normalized_root);
	discover_cargo_packages_from_manifests(&normalized_root, &all_manifests)
}

pub(crate) fn discover_cargo_packages_from_manifests(
	root: &Path,
	all_manifests: &[PathBuf],
) -> MonochangeResult<AdapterDiscovery> {
	let (discovery, _) = discover_cargo_packages_from_manifests_inner(root, all_manifests, false)?;
	Ok(discovery)
}

pub(crate) fn discover_cargo_packages_from_manifests_with_contents(
	root: &Path,
	all_manifests: &[PathBuf],
) -> MonochangeResult<(AdapterDiscovery, std::collections::HashMap<PathBuf, String>)> {
	discover_cargo_packages_from_manifests_inner(root, all_manifests, true)
}

fn discover_cargo_packages_from_manifests_inner(
	root: &Path,
	all_manifests: &[PathBuf],
	retain_contents: bool,
) -> MonochangeResult<(AdapterDiscovery, std::collections::HashMap<PathBuf, String>)> {
	use std::collections::HashMap;

	use rayon::prelude::*;

	let parsed_manifests = if all_manifests.len() >= 16 {
		all_manifests
			.par_iter()
			.map(|path| (path, read_and_parse_manifest_value(path, retain_contents)))
			.collect::<Vec<_>>()
	} else {
		all_manifests
			.iter()
			.map(|path| (path, read_and_parse_manifest_value(path, retain_contents)))
			.collect::<Vec<_>>()
	};

	let parsed_by_path: HashMap<&Path, &Value> = parsed_manifests
		.iter()
		.filter_map(|(path, result)| {
			result
				.as_ref()
				.ok()
				.map(|(_, value)| (path.as_path(), value))
		})
		.collect();

	let workspace_manifests: Vec<(&PathBuf, &Value)> = parsed_manifests
		.iter()
		.filter_map(|(path, result)| {
			let (_, value) = result.as_ref().ok()?;
			value.get("workspace").is_some().then_some((*path, value))
		})
		.collect();

	let root_filter = (!workspace_manifests.is_empty())
		.then(|| DiscoveryPathFilter::from_normalized_root(root.to_path_buf()));

	let mut included_manifests = HashSet::new();
	let mut packages = Vec::new();
	let mut warnings = Vec::new();

	let manifests_are_sorted = !workspace_manifests.is_empty() && all_manifests.is_sorted();

	for (workspace_manifest, parsed) in workspace_manifests {
		let workspace_root = workspace_manifest.parent().unwrap_or(root);
		let candidate_manifests = if manifests_are_sorted {
			monochange_core::sorted_manifests_under(all_manifests, workspace_root)
		} else {
			all_manifests
		};
		let (workspace_packages, workspace_warnings) = discover_workspace_packages_from_value(
			workspace_manifest,
			parsed,
			candidate_manifests,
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

	let standalone_packages = if !retain_contents && parsed_manifests.len() >= 32 {
		parsed_manifests
			.into_par_iter()
			.filter(|(manifest_path, _)| !included_manifests.contains(*manifest_path))
			.map(|(manifest_path, parsed)| {
				let Ok((_, parsed)) = parsed else {
					return parse_package_manifest(
						manifest_path,
						manifest_path.parent().unwrap_or(root),
						None,
					);
				};
				parse_package_manifest_value_normalized(
					manifest_path,
					manifest_path.parent().unwrap_or(root),
					None,
					&parsed,
					true,
				)
			})
			.collect::<MonochangeResult<Vec<_>>>()?
	} else {
		let mut built = Vec::new();
		for (manifest_path, parsed) in parsed_manifests {
			let Ok((raw, parsed)) = parsed else {
				if !included_manifests.contains(manifest_path) {
					built.push(parse_package_manifest(
						manifest_path,
						manifest_path.parent().unwrap_or(root),
						None,
					)?);
				}
				continue;
			};
			if !included_manifests.contains(manifest_path) {
				built.push(parse_package_manifest_value_normalized(
					manifest_path,
					manifest_path.parent().unwrap_or(root),
					None,
					&parsed,
					true,
				)?);
			}
			if let Some(contents) = raw {
				retained_contents.insert(manifest_path.clone(), contents);
			}
		}
		built
	};
	packages.extend(standalone_packages.into_iter().flatten());

	for package in &mut packages {
		package.rebase_id(root);
	}

	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);
	tracing::debug!(packages = packages.len(), "discovered cargo packages");

	Ok((AdapterDiscovery { packages, warnings }, retained_contents))
}

fn read_and_parse_manifest_value(
	manifest_path: &Path,
	retain_contents: bool,
) -> MonochangeResult<(Option<String>, Value)> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	let parsed = toml::from_str::<Value>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})?;
	Ok((retain_contents.then_some(contents), parsed))
}

/// Load one explicitly configured Cargo package without walking the whole repo.
///
/// Performance note:
/// full-repository `WalkDir` scans are fine for `monochange discover`, but they become a
/// large fixed cost for release planning in repositories that vendor many test
/// fixtures. Release planning already knows the configured package paths, so this
/// helper lets higher-level code parse just the manifests it needs instead of
/// rediscovering every Cargo fixture on disk.
#[must_use = "the package result must be checked"]
pub fn load_configured_cargo_package(
	root: &Path,
	package_path: &Path,
) -> MonochangeResult<Option<PackageRecord>> {
	load_configured_cargo_package_with_cache(root, package_path, None, None)
}

type WorkspaceAncestorCache = std::sync::RwLock<
	std::collections::HashMap<PathBuf, Option<(PathBuf, WorkspacePackageDefaults)>>,
>;
type CanonicalDirCache = std::sync::RwLock<std::collections::HashMap<PathBuf, PathBuf>>;

/// Load many configured Cargo packages in parallel while sharing workspace ancestor lookups.
#[must_use = "the package results must be checked"]
pub fn load_configured_cargo_packages(
	root: &Path,
	package_paths: &[PathBuf],
) -> MonochangeResult<Vec<Option<PackageRecord>>> {
	use rayon::prelude::*;

	let cache: WorkspaceAncestorCache = std::sync::RwLock::new(std::collections::HashMap::new());
	let dir_cache: CanonicalDirCache = std::sync::RwLock::new(std::collections::HashMap::new());
	package_paths
		.par_iter()
		.map(|package_path| {
			load_configured_cargo_package_with_cache(
				root,
				package_path,
				Some(&cache),
				Some(&dir_cache),
			)
		})
		.collect()
}

fn normalize_manifest_with_dir_cache(
	manifest_path: &Path,
	dir_cache: Option<&CanonicalDirCache>,
) -> PathBuf {
	let Some(dir_cache) = dir_cache else {
		return normalize_path(manifest_path);
	};
	let Some(manifest_dir) = manifest_path.parent() else {
		return normalize_path(manifest_path);
	};
	let Some(file_name) = manifest_path.file_name() else {
		return normalize_path(manifest_path);
	};
	let Some(parent_dir) = manifest_dir.parent() else {
		return normalize_path(manifest_path);
	};
	let Some(dir_name) = manifest_dir.file_name() else {
		return normalize_path(manifest_path);
	};

	let canonical_parent = if let Ok(guard) = dir_cache.read()
		&& let Some(cached) = guard.get(parent_dir)
	{
		cached.clone()
	} else {
		let resolved = normalize_path(parent_dir);
		if let Ok(mut guard) = dir_cache.write() {
			guard.insert(parent_dir.to_path_buf(), resolved.clone());
		}
		resolved
	};

	let candidate_dir = canonical_parent.join(dir_name);
	if fs::symlink_metadata(&candidate_dir)
		.is_ok_and(|meta| meta.file_type().is_dir() && !meta.file_type().is_symlink())
	{
		let candidate_manifest = candidate_dir.join(file_name);
		if fs::symlink_metadata(&candidate_manifest)
			.is_ok_and(|meta| meta.file_type().is_file() && !meta.file_type().is_symlink())
		{
			return candidate_manifest;
		}
	}

	normalize_path(manifest_path)
}

fn load_configured_cargo_package_with_cache(
	root: &Path,
	package_path: &Path,
	ancestor_cache: Option<&WorkspaceAncestorCache>,
	dir_cache: Option<&CanonicalDirCache>,
) -> MonochangeResult<Option<PackageRecord>> {
	let manifest_path =
		if package_path.file_name().and_then(|name| name.to_str()) == Some(CARGO_MANIFEST_FILE) {
			package_path.to_path_buf()
		} else {
			package_path.join(CARGO_MANIFEST_FILE)
		};

	// Read the configured manifest once: it doubles as the first workspace
	// candidate and as the package manifest parsed below, so release planning
	// pays one read and one parse per configured package instead of three.
	let manifest = parse_manifest_value(&manifest_path)?;
	let manifest_directory = manifest_path.parent().unwrap_or(root);

	// The original nearest-workspace walk started at the manifest itself and
	// stopped at the workspace root; splitting the self-check from the ancestor
	// walk keeps that boundary while reusing the manifest parse.
	let mut workspace_root: Option<PathBuf> = None;
	let mut workspace_defaults = None;

	if manifest.get("workspace").is_some() {
		workspace_defaults = Some(workspace_package_defaults(&manifest));
	} else if manifest_directory != root {
		let ancestor_start = manifest_directory.parent().unwrap_or(manifest_directory);

		if let Some((directory, defaults)) =
			find_workspace_ancestor_cached(root, ancestor_start, ancestor_cache)
		{
			workspace_root = Some(directory);
			workspace_defaults = Some(defaults);
		}
	}

	if dir_cache.is_some() {
		let normalized_manifest = normalize_manifest_with_dir_cache(&manifest_path, dir_cache);
		let normalized_workspace_root = workspace_root.unwrap_or_else(|| {
			normalized_manifest
				.parent()
				.map_or_else(|| normalize_path(root), Path::to_path_buf)
		});
		return parse_package_manifest_value_normalized(
			&normalized_manifest,
			&normalized_workspace_root,
			workspace_defaults.as_ref(),
			&manifest,
			true,
		);
	}

	let workspace_root = workspace_root.as_deref().unwrap_or(manifest_directory);

	parse_package_manifest_value(
		&manifest_path,
		workspace_root,
		workspace_defaults.as_ref(),
		&manifest,
	)
}

/// Find the closest ancestor directory of `start_dir` whose Cargo.toml declares
/// a workspace, returning the normalized directory and the package fields its
/// members can inherit from `[workspace.package]`.
///
/// Candidate manifests that cannot be read or parsed are skipped rather than
/// surfaced as errors, matching the discovery walk's behavior.
fn find_workspace_ancestor_cached(
	root: &Path,
	start_dir: &Path,
	cache: Option<&WorkspaceAncestorCache>,
) -> Option<(PathBuf, WorkspacePackageDefaults)> {
	let mut current = Some(start_dir);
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

		let candidate = directory.join(CARGO_MANIFEST_FILE);

		if candidate.exists()
			&& let Ok(parsed) = parse_manifest_value(&candidate)
			&& parsed.get("workspace").is_some()
		{
			found = Some((
				normalize_path(directory),
				workspace_package_defaults(&parsed),
			));
			visited.push(directory.to_path_buf());
			break;
		}

		visited.push(directory.to_path_buf());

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

fn discover_workspace_packages_from_value(
	workspace_manifest: &Path,
	parsed: &Value,
	all_manifests: &[PathBuf],
	parsed_by_path: &std::collections::HashMap<&Path, &Value>,
	root_filter: &DiscoveryPathFilter,
) -> MonochangeResult<(Vec<PackageRecord>, Vec<String>)> {
	let workspace_root = workspace_manifest
		.parent()
		.unwrap_or_else(|| Path::new("."));
	let workspace_defaults = workspace_package_defaults(parsed);
	let workspace = parsed
		.get("workspace")
		.and_then(Value::as_table)
		.ok_or_else(|| {
			MonochangeError::Discovery(format!(
				"{} is missing [workspace]",
				workspace_manifest.display()
			))
		})?;
	let members = workspace
		.get("members")
		.and_then(Value::as_array)
		.cloned()
		.unwrap_or_default();
	let excludes = workspace
		.get("exclude")
		.and_then(Value::as_array)
		.cloned()
		.unwrap_or_default();

	let member_patterns = members.iter().filter_map(Value::as_str).collect::<Vec<_>>();
	let exclude_patterns = excludes
		.iter()
		.filter_map(Value::as_str)
		.collect::<Vec<_>>();
	let mut warnings = Vec::new();
	let member_manifests: Vec<PathBuf> = expand_manifest_patterns(
		workspace_root,
		all_manifests,
		root_filter,
		&member_patterns,
		&exclude_patterns,
		&mut warnings,
	)
	.into_iter()
	.collect();
	let packages = member_manifests
		.iter()
		.map(|manifest_path| {
			if let Some(cached) = parsed_by_path.get(manifest_path.as_path()) {
				parse_package_manifest_value_normalized(
					manifest_path,
					workspace_root,
					Some(&workspace_defaults),
					cached,
					true,
				)
			} else {
				parse_package_manifest(manifest_path, workspace_root, Some(&workspace_defaults))
			}
		})
		.collect::<MonochangeResult<Vec<_>>>()?
		.into_iter()
		.flatten()
		.collect();

	Ok((packages, warnings))
}

fn expand_manifest_patterns(
	root: &Path,
	all_manifests: &[PathBuf],
	filter: &DiscoveryPathFilter,
	member_patterns: &[&str],
	exclude_patterns: &[&str],
	warnings: &mut Vec<String>,
) -> BTreeSet<PathBuf> {
	let (manifests, unmatched) = monochange_core::match_workspace_manifests_in_scan(
		root,
		all_manifests,
		&[CARGO_MANIFEST_FILE],
		member_patterns,
		exclude_patterns,
		Some(filter),
	);
	for pattern in unmatched {
		warnings.push(format!(
			"cargo workspace pattern `{pattern}` under {} matched no packages",
			root.display()
		));
	}
	manifests
}

/// Read and parse one Cargo manifest, with the shared error messages used by
/// discovery and configured-package loading.
fn parse_manifest_value(manifest_path: &Path) -> MonochangeResult<Value> {
	let contents = fs::read_to_string(manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			manifest_path.display()
		))
	})?;
	toml::from_str::<Value>(&contents).map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse {}: {error}",
			manifest_path.display()
		))
	})
}

fn parse_package_manifest(
	manifest_path: &Path,
	workspace_root: &Path,
	workspace_defaults: Option<&WorkspacePackageDefaults>,
) -> MonochangeResult<Option<PackageRecord>> {
	let parsed = parse_manifest_value(manifest_path)?;
	parse_package_manifest_value_normalized(
		manifest_path,
		workspace_root,
		workspace_defaults,
		&parsed,
		false,
	)
}

/// Build the package record from an already-parsed manifest so callers that
/// parsed the manifest for workspace detection reuse it instead of re-reading.
fn parse_package_manifest_value(
	manifest_path: &Path,
	workspace_root: &Path,
	workspace_defaults: Option<&WorkspacePackageDefaults>,
	parsed: &Value,
) -> MonochangeResult<Option<PackageRecord>> {
	parse_package_manifest_value_normalized(
		manifest_path,
		workspace_root,
		workspace_defaults,
		parsed,
		false,
	)
}

fn parse_package_manifest_value_normalized(
	manifest_path: &Path,
	workspace_root: &Path,
	workspace_defaults: Option<&WorkspacePackageDefaults>,
	parsed: &Value,
	already_normalized: bool,
) -> MonochangeResult<Option<PackageRecord>> {
	let Some(package) = parsed.get("package").and_then(Value::as_table) else {
		return Ok(None);
	};

	let name = package.get("name").and_then(Value::as_str).ok_or_else(|| {
		MonochangeError::Discovery(format!(
			"{} is missing package.name",
			manifest_path.display()
		))
	})?;
	let version = package.get("version").and_then(|value| {
		parse_package_version(
			value,
			workspace_defaults.and_then(|defaults| defaults.version.as_ref()),
		)
	});
	let publish_state = package_publish_state(package, parsed, workspace_defaults);

	let mut package_record = if already_normalized {
		PackageRecord::new_normalized(
			Ecosystem::Cargo,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			publish_state,
		)
	} else {
		PackageRecord::new(
			Ecosystem::Cargo,
			name,
			manifest_path.to_path_buf(),
			workspace_root.to_path_buf(),
			version,
			publish_state,
		)
	};
	let uses_workspace_version = package
		.get("version")
		.and_then(Value::as_table)
		.and_then(|table| table.get("workspace"))
		.and_then(Value::as_bool)
		.unwrap_or(false);

	if uses_workspace_version {
		package_record
			.metadata
			.insert("uses_workspace_version".to_string(), "true".to_string());
	}

	package_record.declared_dependencies = parse_dependencies(parsed);
	Ok(Some(package_record))
}

fn workspace_package_version(parsed: &Value) -> Option<Version> {
	parsed
		.get("workspace")
		.and_then(Value::as_table)
		.and_then(|workspace| workspace.get("package"))
		.and_then(Value::as_table)
		.and_then(|package| package.get("version"))
		.and_then(Value::as_str)
		.and_then(|value| Version::parse(value).ok())
}

/// Package fields a member manifest can inherit from its workspace root's
/// `[workspace.package]` table with `<field>.workspace = true`.
#[derive(Debug, Clone)]
struct WorkspacePackageDefaults {
	version: Option<Version>,
	/// Publish state of `workspace.package.publish`; `None` when the workspace
	/// does not declare one.
	publish_state: Option<PublishState>,
}

fn workspace_package_defaults(parsed: &Value) -> WorkspacePackageDefaults {
	WorkspacePackageDefaults {
		version: workspace_package_version(parsed),
		publish_state: workspace_package_publish_state(parsed),
	}
}

fn workspace_package_publish_state(parsed: &Value) -> Option<PublishState> {
	parsed
		.get("workspace")
		.and_then(|workspace| workspace.get("package"))
		.and_then(|package| package.get("publish"))
		.map(publish_state_from_value)
}

/// Resolve the publish state Cargo reports for a package.
///
/// `publish.workspace = true` (or `publish = { workspace = true }`) inherits
/// `workspace.package.publish`. A manifest that declares `[workspace]` is its
/// own workspace root, so its package inherits from its own table; other
/// members inherit from `workspace_defaults`. Explicit values keep their
/// meaning, and packages without `publish`, or inheriting a value the workspace
/// does not declare, stay public.
fn package_publish_state(
	package: &toml::value::Table,
	parsed: &Value,
	workspace_defaults: Option<&WorkspacePackageDefaults>,
) -> PublishState {
	let Some(publish) = package.get("publish") else {
		return PublishState::Public;
	};

	if publish.get("workspace").and_then(Value::as_bool) != Some(true) {
		return publish_state_from_value(publish);
	}

	let inherited = if parsed.get("workspace").is_some() {
		workspace_package_publish_state(parsed)
	} else {
		workspace_defaults.and_then(|defaults| defaults.publish_state)
	};

	inherited.unwrap_or(PublishState::Public)
}

fn publish_state_from_value(publish: &Value) -> PublishState {
	if publish.as_bool() == Some(false) {
		PublishState::Private
	} else {
		PublishState::Public
	}
}

fn parse_package_version(value: &Value, workspace_version: Option<&Version>) -> Option<Version> {
	value
		.as_str()
		.and_then(|version| Version::parse(version).ok())
		.or_else(|| {
			value
				.as_table()
				.and_then(|table| table.get("workspace"))
				.and_then(Value::as_bool)
				.filter(|is_workspace| *is_workspace)
				.and(workspace_version.cloned())
		})
}

fn parse_dependencies(parsed: &Value) -> Vec<PackageDependency> {
	[
		("dependencies", DependencyKind::Runtime),
		("dev-dependencies", DependencyKind::Development),
		("build-dependencies", DependencyKind::Build),
	]
	.into_iter()
	.flat_map(|(section, kind)| parse_dependency_table(parsed, section, kind))
	.collect()
}

fn parse_dependency_table(
	parsed: &Value,
	section: &str,
	kind: DependencyKind,
) -> Vec<PackageDependency> {
	parsed
		.get(section)
		.and_then(Value::as_table)
		.map(|table| {
			table
				.iter()
				.map(|(name, value)| {
					PackageDependency {
						name: name.clone(),
						kind,
						version_constraint: dependency_constraint(value),
						optional: value
							.as_table()
							.and_then(|table| table.get("optional"))
							.and_then(Value::as_bool)
							.unwrap_or(false),
						source_field: Some(section.to_string()),
					}
				})
				.collect::<Vec<_>>()
		})
		.unwrap_or_default()
}

fn dependency_constraint(value: &Value) -> Option<String> {
	if let Some(version) = value.as_str() {
		return Some(version.to_string());
	}

	value
		.as_table()
		.and_then(|table| table.get("version"))
		.and_then(Value::as_str)
		.map(ToString::to_string)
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
				&& entry.file_name() == CARGO_MANIFEST_FILE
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

fn parse_rust_semver_evidence(
	reference: &str,
	package_id: &str,
) -> Option<CompatibilityAssessment> {
	let normalized = reference
		.strip_prefix("rust-semver:")
		.or_else(|| reference.strip_prefix("cargo-semver:"))?;
	let mut parts = normalized.splitn(2, ':');
	let severity = parse_severity(parts.next()?);
	let summary = parts
		.next()
		.map_or_else(|| "Rust semver assessment".to_string(), ToString::to_string);

	Some(CompatibilityAssessment {
		package_id: package_id.to_string(),
		provider_id: RUST_SEMVER_PROVIDER_ID.to_string(),
		severity,
		confidence: "high".to_string(),
		summary,
		evidence_location: None,
	})
}

fn parse_severity(value: &str) -> BumpSeverity {
	match value {
		"major" => BumpSeverity::Major,
		"minor" => BumpSeverity::Minor,
		"patch" => BumpSeverity::Patch,
		_ => BumpSeverity::None,
	}
}

use monochange_core::RegistryKind;
use monochange_publish::PublishRequest;

pub fn cargo_publish_readiness_blockers(
	root: &Path,
	request: &PublishRequest,
) -> MonochangeResult<Vec<String>> {
	if request.ecosystem != Ecosystem::Cargo || request.registry != RegistryKind::CratesIo {
		return Ok(Vec::new());
	}

	let contents = fs::read_to_string(&request.manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read Cargo manifest {}: {error}",
			request.manifest_path.display()
		))
	})?;
	let parsed = toml::from_str::<TomlValue>(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"failed to parse {}: {error}",
			request.manifest_path.display()
		))
	})?;
	let Some(package) = parsed.get("package").and_then(TomlValue::as_table) else {
		return Ok(vec!["Cargo manifest is missing [package]".to_string()]);
	};
	let workspace_package = read_workspace_package_table(root)?;
	let mut blockers = Vec::new();

	if package.get("publish").and_then(TomlValue::as_bool) == Some(false) {
		blockers.push("package.publish is false".to_string());
	}

	if cargo_publish_array_excludes_crates_io(package) {
		blockers.push("package.publish does not include crates-io".to_string());
	}

	if !cargo_string_field_is_present(package, workspace_package.as_ref(), "description") {
		blockers.push("package.description is required for crates.io".to_string());
	}

	if !cargo_string_field_is_present(package, workspace_package.as_ref(), "license")
		&& !cargo_string_field_is_present(package, workspace_package.as_ref(), "license-file")
	{
		blockers
			.push("package.license or package.license-file is required for crates.io".to_string());
	}

	Ok(blockers)
}

pub fn cargo_publish_array_excludes_crates_io(package: &WorkspacePackageTable) -> bool {
	let Some(publish) = package.get("publish") else {
		return false;
	};
	let Some(registries) = publish.as_array() else {
		return false;
	};

	!registries
		.iter()
		.filter_map(TomlValue::as_str)
		.any(|registry| registry == "crates-io")
}

pub fn cargo_string_field_is_present(
	package: &WorkspacePackageTable,
	workspace_package: Option<&WorkspacePackageTable>,
	field: &str,
) -> bool {
	if package
		.get(field)
		.and_then(TomlValue::as_str)
		.is_some_and(|value| !value.trim().is_empty())
	{
		return true;
	}

	let inherits_workspace_field = package
		.get(field)
		.and_then(TomlValue::as_table)
		.and_then(|table| table.get("workspace"))
		.and_then(TomlValue::as_bool)
		.unwrap_or(false);

	if !inherits_workspace_field {
		return false;
	}

	workspace_package
		.and_then(|package| package.get(field))
		.and_then(TomlValue::as_str)
		.is_some_and(|value| !value.trim().is_empty())
}

pub fn publish_blocked_message(request: &PublishRequest, blockers: &[String]) -> String {
	format!(
		"{} {} is not ready to publish to {}: {}",
		request.package_name,
		request.version,
		request.registry,
		blockers.join("; ")
	)
}

type WorkspacePackageTable = toml::map::Map<String, TomlValue>;

pub fn read_workspace_package_table(
	root: &Path,
) -> MonochangeResult<Option<WorkspacePackageTable>> {
	let workspace_manifest_path = root.join("Cargo.toml");
	let Some(contents) = maybe_read_workspace_manifest_contents(&workspace_manifest_path)? else {
		return Ok(None);
	};
	let parsed = parse_workspace_manifest_value(&workspace_manifest_path, &contents)?;
	Ok(extract_workspace_package_table(&parsed))
}

pub fn write_cargo_placeholder_manifest(
	dir: &Path,
	request: &PublishRequest,
	root: &Path,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<()> {
	let contents = fs::read_to_string(&request.manifest_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read Cargo manifest {}: {error}",
			request.manifest_path.display()
		))
	})?;
	let parsed = toml::from_str::<TomlValue>(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"failed to parse {}: {error}",
			request.manifest_path.display()
		))
	})?;
	let package = parsed
		.get("package")
		.and_then(TomlValue::as_table)
		.ok_or_else(|| {
			MonochangeError::Config(format!(
				"{} is missing [package]",
				request.manifest_path.display()
			))
		})?;
	let (license, license_file) = resolve_cargo_placeholder_license_metadata(package, root)?;
	let package_license_file = package
		.get("license-file")
		.and_then(TomlValue::as_str)
		.map(ToString::to_string);

	if license.is_none() && license_file.is_none() {
		return Err(MonochangeError::Config(format!(
			"`{}` placeholder publishing requires `package.license` or `package.license-file`",
			request.package_id
		)));
	}

	let description = package
		.get("description")
		.and_then(TomlValue::as_str)
		.unwrap_or("Placeholder crate published by monochange");
	let edition = package
		.get("edition")
		.and_then(TomlValue::as_str)
		.unwrap_or("2021");
	let repository = package
		.get("repository")
		.and_then(TomlValue::as_str)
		.map(ToString::to_string)
		.or_else(|| {
			source.map(|source| format!("https://github.com/{}/{}", source.owner, source.repo))
		});

	let mut manifest = format!(
		"[package]\nname = \"{}\"\nversion = \"{}\"\nedition = \"{}\"\ndescription = \"{}\"\nreadme = \"README.md\"\n",
		request.package_name, request.version, edition, description
	);

	if let Some(license) = license {
		let _ = writeln!(manifest, "license = \"{license}\"");
	}

	if let Some(license_file) = license_file {
		manifest.push_str("license-file = \"LICENSE\"\n");
		let source_root = if package_license_file.as_deref() == Some(license_file.as_str()) {
			request.package_root.as_path()
		} else {
			root
		};

		let source_path = source_root.join(&license_file);
		let resolved_source = if source_path.is_absolute() {
			source_path
		} else {
			root.join(source_path)
		};

		fs::copy(&resolved_source, dir.join("LICENSE")).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to copy placeholder license file {}: {error}",
				resolved_source.display()
			))
		})?;
	}

	if let Some(repository) = repository {
		let _ = writeln!(manifest, "repository = \"{repository}\"");
	}

	fs::create_dir_all(dir.join("src")).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create placeholder src directory: {error}"
		))
	})?;
	fs::write(
		dir.join("src/lib.rs"),
		"//! Placeholder crate published by monochange.\n",
	)
	.map_err(|error| {
		MonochangeError::Io(format!("failed to write placeholder src/lib.rs: {error}"))
	})?;
	fs::write(dir.join("Cargo.toml"), manifest).map_err(|error| {
		MonochangeError::Io(format!("failed to write placeholder Cargo.toml: {error}"))
	})
}

pub fn resolve_cargo_placeholder_license_metadata(
	package: &toml::map::Map<String, TomlValue>,
	root: &Path,
) -> MonochangeResult<(Option<String>, Option<String>)> {
	let license = package
		.get("license")
		.and_then(TomlValue::as_str)
		.map(ToString::to_string);
	let license_file = package
		.get("license-file")
		.and_then(TomlValue::as_str)
		.map(ToString::to_string);

	if license.is_some() || license_file.is_some() {
		return Ok((license, license_file));
	}

	let workspace_package = read_workspace_package_table(root)?;
	let workspace_license = workspace_package
		.as_ref()
		.and_then(|package| package.get("license"))
		.and_then(TomlValue::as_str)
		.map(ToString::to_string);
	let workspace_license_file = workspace_package
		.as_ref()
		.and_then(|package| package.get("license-file"))
		.and_then(TomlValue::as_str)
		.map(ToString::to_string);
	Ok((workspace_license, workspace_license_file))
}

pub fn maybe_read_workspace_manifest_contents(
	workspace_manifest_path: &Path,
) -> MonochangeResult<Option<String>> {
	if !workspace_manifest_path.is_file() {
		return Ok(None);
	}

	fs::read_to_string(workspace_manifest_path)
		.map(Some)
		.map_err(|error| {
			MonochangeError::Io(format!(
				"failed to read Cargo manifest {}: {error}",
				workspace_manifest_path.display()
			))
		})
}

pub fn parse_workspace_manifest_value(
	workspace_manifest_path: &Path,
	contents: &str,
) -> MonochangeResult<TomlValue> {
	toml::from_str::<TomlValue>(contents).map_err(|error| {
		MonochangeError::Config(format!(
			"failed to parse {}: {error}",
			workspace_manifest_path.display()
		))
	})
}

pub fn extract_workspace_package_table(parsed: &TomlValue) -> Option<WorkspacePackageTable> {
	parsed
		.get("workspace")
		.and_then(TomlValue::as_table)
		.and_then(|workspace| workspace.get("package"))
		.and_then(TomlValue::as_table)
		.cloned()
}

/// Validate that a Cargo versioned file is readable and declares usable fields.
///
/// With no `custom_fields`, one of `package.version`, `workspace.package.version`,
/// or `version` must be a string. With `custom_fields`, every declared field must
/// resolve to a value the update path can write.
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
	let doc: Value = toml::from_str(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"versioned file `{display_path}` is not valid TOML: {error}"
		))
	})?;

	match custom_fields.filter(|fields| !fields.is_empty()) {
		None => {
			let field_paths = ["package.version", "workspace.package.version", "version"];
			let has_version = field_paths
				.iter()
				.any(|field_path| resolve_field(&doc, field_path).is_some_and(Value::is_str));
			if !has_version {
				return Err(MonochangeError::Config(format!(
					"versioned file `{display_path}` does not contain a readable version field (checked: {})",
					field_paths.join(", ")
				)));
			}
		}
		Some(fields) => {
			for field in fields {
				let writable = resolve_field(&doc, field)
					.is_some_and(|value| value.is_str() || value.is_table() || value.is_array());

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

/// Resolve a dotted `field` path against a parsed manifest.
///
/// Custom fields may address a nested scalar (`package.version`) or a whole
/// section (`dependencies`), so this only reports whether the path resolves.
fn resolve_field<'a>(doc: &'a Value, field: &str) -> Option<&'a Value> {
	let mut current = doc;

	for segment in field.split('.') {
		current = current.get(segment)?;
	}

	Some(current)
}

#[must_use]
pub fn default_dependency_version_prefix() -> &'static str {
	""
}

/// Return the manifest fields that usually contain dependency versions.
#[must_use]
pub fn default_dependency_fields() -> &'static [&'static str] {
	&["dependencies", "dev-dependencies", "build-dependencies"]
}

/// Build manifest updates for packages owned by this ecosystem.
pub fn build_manifest_updates(
	packages: &[PackageRecord],
	plan: &ReleasePlan,
) -> MonochangeResult<Vec<ManifestFileUpdate>> {
	use rayon::prelude::*;

	let released_versions = plan
		.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
		.filter_map(|decision| {
			decision
				.planned_version
				.as_ref()
				.map(|version| (decision.package_id.clone(), version.to_string()))
		})
		.collect::<BTreeMap<_, _>>();
	let released_versions_by_name = packages
		.iter()
		.filter_map(|package| {
			released_versions
				.get(&package.id)
				.map(|version| (package.name.clone(), version.clone()))
		})
		.collect::<BTreeMap<_, _>>();

	if released_versions_by_name.is_empty() {
		return Ok(Vec::new());
	}

	let mut updated_documents = packages
		.iter()
		.filter(|package| package.ecosystem == Ecosystem::Cargo)
		.par_bridge()
		.filter_map(|package| {
			let should_update_manifest = released_versions.contains_key(&package.id)
				|| package
					.declared_dependencies
					.iter()
					.any(|dependency| released_versions_by_name.contains_key(&dependency.name));
			should_update_manifest.then_some(package)
		})
		.map(|package| {
			let contents = fs::read_to_string(&package.manifest_path).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to read {}: {error}",
					package.manifest_path.display()
				))
			})?;
			let updated = update_versioned_file_text(
				&contents,
				CargoVersionedFileKind::Manifest,
				&["dependencies", "dev-dependencies", "build-dependencies"],
				released_versions.get(&package.id).map(String::as_str),
				None,
				&released_versions_by_name,
				&BTreeMap::new(),
			)
			.map_err(|error| {
				MonochangeError::Config(format!(
					"failed to parse {}: {error}",
					package.manifest_path.display()
				))
			})?;
			Ok((package.manifest_path.clone(), updated))
		})
		.collect::<MonochangeResult<BTreeMap<_, _>>>()?;

	for workspace_root in packages
		.iter()
		.filter(|package| package.ecosystem == Ecosystem::Cargo)
		.filter(|package| released_versions.contains_key(&package.id))
		.map(|package| package.workspace_root.clone())
		.collect::<BTreeSet<_>>()
	{
		let workspace_version = packages
			.iter()
			.filter(|package| {
				package.ecosystem == Ecosystem::Cargo
					&& package.workspace_root == workspace_root
					&& released_versions.contains_key(&package.id)
			})
			.filter_map(|package| released_versions.get(&package.id))
			.cloned()
			.collect::<BTreeSet<_>>();

		if workspace_version.len() != 1 {
			continue;
		}

		let shared_workspace_version = workspace_version
			.first()
			.cloned()
			.expect("workspace version set contains exactly one version");

		let workspace_manifest = workspace_root.join("Cargo.toml");

		if !workspace_manifest.exists() {
			continue;
		}
		let contents = if let Some(document) = updated_documents.get(&workspace_manifest) {
			document.clone()
		} else {
			fs::read_to_string(&workspace_manifest).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to read {}: {error}",
					workspace_manifest.display()
				))
			})?
		};

		let updated = update_versioned_file_text(
			&contents,
			CargoVersionedFileKind::Manifest,
			&["dependencies", "dev-dependencies", "build-dependencies"],
			None,
			Some(shared_workspace_version.as_str()),
			&released_versions_by_name,
			&BTreeMap::new(),
		)
		.map_err(|error| {
			MonochangeError::Config(format!(
				"failed to parse {}: {error}",
				workspace_manifest.display()
			))
		})?;

		// Most releases leave the workspace manifest alone, so do not report it as changed.
		if updated != contents {
			updated_documents.insert(workspace_manifest, updated);
		}
	}

	Ok(updated_documents
		.into_iter()
		.map(|(path, document)| {
			ManifestFileUpdate {
				path,
				content: document.into_bytes(),
			}
		})
		.collect())
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
