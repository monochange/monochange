#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! # `monochange_core`
//!
//! <!-- {=monochangeCoreCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_core` is the shared vocabulary for the `monochange` workspace.
//!
//! Reach for this crate when you are building ecosystem adapters, release planners, or custom automation and need one set of types for packages, dependency edges, version groups, change signals, and release plans.
//!
//! ## Why use it?
//!
//! - avoid redefining package and release domain models in each crate
//! - share one error and result surface across discovery, planning, and command layers
//! - pass normalized workspace data between adapters and planners without extra translation
//!
//! ## Best for
//!
//! - implementing new ecosystem adapters against the shared `EcosystemAdapter` contract
//! - moving normalized package or release data between crates without custom conversion code
//! - depending on the workspace domain model without pulling in discovery or planning behavior
//!
//! ## What it provides
//!
//! - normalized package and dependency records
//! - version-group definitions, version schemes, declared release values, and planned group outcomes
//! - change signals, semantic diffs, and compatibility assessments
//! - `PackagePathMatcher` for applying configured package roots, additional paths, and ignored paths consistently
//! - changelog formats, streams, named outputs, structured release-note types, release-manifest types, source-automation config types, and changeset-policy evaluation types
//! - shared lint contracts, CLI step definitions, and error/result types
//!
//! ## Example
//!
//! ```rust
//! use monochange_core::render_release_notes;
//! use monochange_core::ChangelogFormat;
//! use monochange_core::ChangelogStyle;
//! use monochange_core::ReleaseNotesDocument;
//! use monochange_core::ReleaseNotesSection;
//!
//! let notes = ReleaseNotesDocument {
//!     title: "1.2.3".to_string(),
//!     summary: vec!["Grouped release for `sdk`.".to_string()],
//!     sections: vec![ReleaseNotesSection {
//!         title: "Features".to_string(),
//!         entries: vec!["- add keep-a-changelog output".to_string()],
//!         collapsed: false,
//!     }],
//! };
//!
//! let rendered = render_release_notes(
//!     ChangelogFormat::KeepAChangelog,
//!     &notes,
//!     &ChangelogStyle::default(),
//! );
//!
//! assert!(rendered.contains("## 1.2.3"));
//! assert!(rendered.contains("### Features"));
//! assert!(rendered.contains("- add keep-a-changelog output"));
//! ```
//!
//! Use `ReleaseNotesDocument<ReleaseNotesEntry>` with `render_structured_release_notes` to render Markdown, plain text, or JSON directly from structured release-note entries.
//! <!-- {/monochangeCoreCrateDocs} -->
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::env;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

pub mod analysis;
pub mod cohort;
pub mod git;
pub mod lint;
pub mod release_marker;
pub mod versioning;

pub use analysis::*;
use glob::MatchOptions;
use glob::Pattern;
use ignore::WalkBuilder;
use ignore::gitignore::Gitignore;
use ignore::gitignore::GitignoreBuilder;
use semver::Version;
use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;
use versioning::ValueDefinition;

pub type MonochangeResult<T> = Result<T, MonochangeError>;

/// Default release title template for primary versioning: `v1.2.3 (2026-04-06)`.
///
/// A primary release axis has one version line, so the title carries the
/// tag-style version with the date instead of repeating the release owner.
pub const DEFAULT_RELEASE_TITLE_PRIMARY: &str = "v{{ version }} ({{ date }})";
/// Default release title template for namespaced versioning: `my-pkg v1.2.3 (2026-04-06)`.
///
/// Namespaced tags already carry the owner, and a workspace releases several
/// axes at once, so the title names the package or group the release belongs to.
pub const DEFAULT_RELEASE_TITLE_NAMESPACED: &str = "{{ id }} v{{ version }} ({{ date }})";
/// Default changelog version title for primary versioning (markdown-linked when source configured).
pub const DEFAULT_CHANGELOG_VERSION_TITLE_PRIMARY: &str =
	"{% if tag_url %}[{{ version }}]({{ tag_url }}){% else %}{{ version }}{% endif %} ({{ date }})";
/// Default changelog version title for namespaced versioning (markdown-linked when source configured).
pub const DEFAULT_CHANGELOG_VERSION_TITLE_NAMESPACED: &str = "{% if tag_url %}{{ id }} [{{ version }}]({{ tag_url }}){% else %}{{ id }} {{ version }}{% endif %} ({{ date }})";

/// Default initial changelog header for the `monochange` changelog format.
pub const DEFAULT_INITIAL_CHANGELOG_HEADER_MONOCHANGE: &str = "# Changelog\n\nAll notable changes to this project will be documented in this file.\n\nThis changelog is managed by [monochange](https://github.com/monochange/monochange).";
/// Default initial changelog header for the `keep_a_changelog` changelog format.
pub const DEFAULT_INITIAL_CHANGELOG_HEADER_KEEP_A_CHANGELOG: &str = "# Changelog\n\nAll notable changes to this project will be documented in this file.\n\nThe format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),\nand this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).";

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum MonochangeError {
	#[error("io error: {0}")]
	Io(String),
	#[error("config error: {0}")]
	Config(String),
	#[error("discovery error: {0}")]
	Discovery(String),
	#[error("{0}")]
	Diagnostic(String),
	#[error("{diagnostic}")]
	Reported {
		/// The complete command result that callers can still consume on failure.
		output: String,
		/// The human-readable reason that the command failed.
		diagnostic: String,
	},
	#[error("io error at {path:?}: {source}")]
	IoSource {
		path: PathBuf,
		source: std::io::Error,
	},
	#[error("parse error at {path:?}: {source}")]
	Parse {
		path: PathBuf,
		source: Box<dyn std::error::Error + Send + Sync>,
	},
	#[cfg(feature = "http")]
	#[error("http error {context}: {source}")]
	HttpRequest {
		context: String,
		source: reqwest::Error,
	},
	#[error("interactive error: {message}")]
	Interactive { message: String },
	#[error("cancelled")]
	Cancelled,
}

impl MonochangeError {
	/// Render a stable human-readable diagnostic string for the error.
	#[must_use]
	pub fn render(&self) -> String {
		match self {
			Self::Diagnostic(report) => report.clone(),
			Self::IoSource { path, source } => {
				format!("io error at {}: {source}", path.display())
			}
			Self::Parse { path, source } => {
				format!("parse error at {}: {source}", path.display())
			}
			#[cfg(feature = "http")]
			Self::HttpRequest { context, source } => {
				format!("http error {context}: {source}")
			}
			Self::Interactive { message } => message.clone(),
			Self::Cancelled => "cancelled".to_string(),
			_ => self.to_string(),
		}
	}

	/// Return the command result that must be written to stdout before failure.
	#[must_use]
	pub fn reported_output(&self) -> Option<&str> {
		match self {
			Self::Reported { output, .. } => Some(output),
			_ => None,
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BumpSeverity {
	None,
	#[default]
	Patch,
	Minor,
	Major,
}

impl BumpSeverity {
	/// Return `true` when this severity produces a release.
	///
	/// ```rust
	/// use monochange_core::BumpSeverity;
	///
	/// assert!(BumpSeverity::Minor.is_release());
	/// assert!(!BumpSeverity::None.is_release());
	/// ```
	#[must_use]
	pub fn is_release(self) -> bool {
		self != Self::None
	}

	/// Returns `true` when the version is below `1.0.0`.
	///
	/// Pre-1.0 packages use a shifted bump policy where major changes bump
	/// the minor component and minor changes bump the patch component.
	#[must_use]
	pub fn is_pre_stable(version: &Version) -> bool {
		version.major == 0
	}

	/// The smallest severity of this and `other`.
	///
	/// Used for clamping inherited severities: `Minor.min_severity(Major)`
	/// returns `Minor`.
	#[must_use]
	pub fn min_severity(self, other: Self) -> Self {
		self.min(other)
	}

	/// Apply the severity to `version`, including pre-1.0 bump shifting.
	#[must_use]
	pub fn apply_to_version(self, version: &Version) -> Version {
		let effective = if Self::is_pre_stable(version) {
			match self {
				Self::Major => Self::Minor,
				Self::Minor => Self::Patch,
				other => other,
			}
		} else {
			self
		};

		let mut next = version.clone();

		match effective {
			Self::None => next,
			Self::Patch => {
				next.patch += 1;
				next.pre = semver::Prerelease::EMPTY;
				next.build = semver::BuildMetadata::EMPTY;
				next
			}
			Self::Minor => {
				next.minor += 1;
				next.patch = 0;
				next.pre = semver::Prerelease::EMPTY;
				next.build = semver::BuildMetadata::EMPTY;
				next
			}
			Self::Major => {
				next.major += 1;
				next.minor = 0;
				next.patch = 0;
				next.pre = semver::Prerelease::EMPTY;
				next.build = semver::BuildMetadata::EMPTY;
				next
			}
		}
	}
}

/// Declares how a target's own changes propagate to its dependents.
///
/// Configure this on a `[[package]]` or `group` with `bump_propagation` and
/// the optional `bump_propagation_max` clamp. Policy resolution is
/// most-specific-first: the package declaration wins over its owning
/// group's, which wins over `[defaults].bump_propagation`, which wins over
/// the legacy `[defaults].parent_bump` floor.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BumpPropagationMode {
	/// Dependents match this target's release severity: a breaking change in
	/// this package means breaking changes for its dependents.
	Inherit,
	/// Propagation is disabled; dependents do not release because of this
	/// target. Semantic compatibility evidence can still escalate.
	None,
	/// Dependents always receive at least a `patch` bump.
	#[default]
	Patch,
	/// Dependents always receive at least a `minor` bump (pre-stable version
	/// shifting applies).
	Minor,
	/// Dependents always receive at least a `major` bump.
	Major,
}

impl BumpPropagationMode {
	/// The fixed severity floor, or `None` for `inherit` mode.
	#[must_use]
	pub fn floor(self) -> Option<BumpSeverity> {
		match self {
			Self::Inherit => None,
			Self::None => Some(BumpSeverity::None),
			Self::Patch => Some(BumpSeverity::Patch),
			Self::Minor => Some(BumpSeverity::Minor),
			Self::Major => Some(BumpSeverity::Major),
		}
	}
}

/// The effective bump propagation policy for one release target.
///
/// Resolved most-specific-first from the package `bump_propagation`, the
/// owning group's declaration, and `[defaults].bump_propagation`; targets
/// with no declaration anywhere inherit the `[defaults].parent_bump` floor.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct BumpPropagation {
	/// Whether dependents inherit this target's severity or receive a fixed
	/// floor.
	pub mode: BumpPropagationMode,
	/// Clamp the inherited severity so dependents never exceed it. Only
	/// meaningful in `inherit` mode.
	pub max: Option<BumpSeverity>,
}

impl fmt::Display for BumpSeverity {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Self::None => "none",
			Self::Patch => "patch",
			Self::Minor => "minor",
			Self::Major => "major",
		})
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Ecosystem {
	Cargo,
	Npm,
	Deno,
	#[serde(alias = "flutter")]
	Dart,
	Python,
	Go,
	Swift,
	#[serde(rename = "cocoapods")]
	CocoaPods,
	Gradle,
}

impl Ecosystem {
	/// Return the canonical config and serialization string for the ecosystem.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Cargo => "cargo",
			Self::Npm => "npm",
			Self::Deno => "deno",
			Self::Dart => "dart",
			Self::Python => "python",
			Self::Go => "go",
			Self::Swift => "swift",
			Self::CocoaPods => "cocoapods",
			Self::Gradle => "gradle",
		}
	}

	/// Whether released versions are identified by git tags instead of a
	/// version field in the package manifest.
	///
	/// Release planning resolves the current version for these ecosystems from
	/// the highest semantic version among repository tags matching the owner's
	/// version format, without filtering by branch reachability.
	#[must_use]
	pub const fn versions_from_tags(self) -> bool {
		matches!(self, Self::Go | Self::Swift)
	}
}

impl From<EcosystemType> for Ecosystem {
	fn from(value: EcosystemType) -> Self {
		match value {
			EcosystemType::Cargo => Self::Cargo,
			EcosystemType::Npm => Self::Npm,
			EcosystemType::Deno => Self::Deno,
			EcosystemType::Dart => Self::Dart,
			EcosystemType::Python => Self::Python,
			EcosystemType::Go => Self::Go,
			EcosystemType::Swift => Self::Swift,
			EcosystemType::CocoaPods => Self::CocoaPods,
			EcosystemType::Gradle => Self::Gradle,
		}
	}
}

impl From<PackageType> for Ecosystem {
	fn from(value: PackageType) -> Self {
		match value {
			PackageType::Cargo => Self::Cargo,
			PackageType::Npm => Self::Npm,
			PackageType::Deno => Self::Deno,
			PackageType::Dart => Self::Dart,
			PackageType::Python => Self::Python,
			// GitHub Actions releases are tag-and-release only; the runtime
			// behavior matches the tag-versioned Go ecosystem.
			PackageType::Go | PackageType::GitHubActions => Self::Go,
			PackageType::Swift => Self::Swift,
			PackageType::CocoaPods => Self::CocoaPods,
			PackageType::Gradle => Self::Gradle,
		}
	}
}

impl fmt::Display for Ecosystem {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

impl std::str::FromStr for Ecosystem {
	type Err = ();

	fn from_str(string: &str) -> Result<Self, Self::Err> {
		match string {
			"cargo" => Ok(Self::Cargo),
			"npm" => Ok(Self::Npm),
			"deno" => Ok(Self::Deno),
			"dart" | "flutter" => Ok(Self::Dart),
			"python" => Ok(Self::Python),
			"go" => Ok(Self::Go),
			"swift" => Ok(Self::Swift),
			"cocoapods" => Ok(Self::CocoaPods),
			"gradle" => Ok(Self::Gradle),
			_ => Err(()),
		}
	}
}

#[must_use]
pub fn default_registry_kind_for_ecosystem(ecosystem: Ecosystem) -> Option<RegistryKind> {
	match ecosystem {
		Ecosystem::Cargo => Some(RegistryKind::CratesIo),
		Ecosystem::Npm => Some(RegistryKind::Npm),
		Ecosystem::Deno => Some(RegistryKind::Jsr),
		Ecosystem::Dart => Some(RegistryKind::PubDev),
		Ecosystem::Python => Some(RegistryKind::Pypi),
		Ecosystem::Go => Some(RegistryKind::GoProxy),
		// Swift packages release through repository tags and provider releases:
		// this adapter uses source-control distribution rather than a Swift package registry.
		Ecosystem::Swift => None,
		Ecosystem::CocoaPods => Some(RegistryKind::CocoaPodsTrunk),
		Ecosystem::Gradle => Some(RegistryKind::MavenCentral),
	}
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PublishState {
	Public,
	Private,
	Unpublished,
	Excluded,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DependencyKind {
	Runtime,
	Development,
	Build,
	Peer,
	Workspace,
	Unknown,
}

impl fmt::Display for DependencyKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Self::Runtime => "runtime",
			Self::Development => "development",
			Self::Build => "build",
			Self::Peer => "peer",
			Self::Workspace => "workspace",
			Self::Unknown => "unknown",
		})
	}
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DependencySourceKind {
	Manifest,
	Workspace,
	Transitive,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PackageDependency {
	pub name: String,
	pub kind: DependencyKind,
	pub version_constraint: Option<String>,
	pub optional: bool,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub source_field: Option<String>,
}

/// Metadata key for an adapter-provided canonical dependency lookup name.
///
/// Adapters with equivalent package spellings can supply this alias while
/// preserving `PackageRecord::name` for native manifests and display. Dependency
/// edges match the alias only for consumers in the producer's ecosystem;
/// native names retain their existing matching behavior. Adapters must use the
/// same canonical spelling in their declared dependency names.
pub const PACKAGE_DEPENDENCY_NAME_METADATA_KEY: &str = "dependency_name";

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PackageRecord {
	pub id: String,
	pub name: String,
	pub ecosystem: Ecosystem,
	pub manifest_path: PathBuf,
	pub workspace_root: PathBuf,
	pub current_version: Option<Version>,
	pub publish_state: PublishState,
	pub version_group_id: Option<String>,
	pub metadata: BTreeMap<String, String>,
	pub declared_dependencies: Vec<PackageDependency>,
}

/// A versioned package file update planned by an ecosystem adapter.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ManifestFileUpdate {
	pub path: PathBuf,
	pub content: Vec<u8>,
}

impl PackageRecord {
	#[allow(clippy::needless_pass_by_value)]
	/// Construct a normalized package record for a discovered package.
	#[must_use]
	pub fn new(
		ecosystem: Ecosystem,
		name: impl Into<String>,
		manifest_path: PathBuf,
		workspace_root: PathBuf,
		current_version: Option<Version>,
		publish_state: PublishState,
	) -> Self {
		let normalized_workspace_root = normalize_path(&workspace_root);
		let normalized_manifest_path = normalize_path(&manifest_path);
		Self::new_normalized(
			ecosystem,
			name,
			normalized_manifest_path,
			normalized_workspace_root,
			current_version,
			publish_state,
		)
	}

	/// Construct a package record from paths that are already normalized/canonicalized.
	///
	/// Avoids repeated `fs::canonicalize` syscalls when paths come from a shared
	/// [`WorkspaceDiscoveryScan`] or pre-normalized root.
	#[must_use]
	pub fn new_normalized(
		ecosystem: Ecosystem,
		name: impl Into<String>,
		normalized_manifest_path: PathBuf,
		normalized_workspace_root: PathBuf,
		current_version: Option<Version>,
		publish_state: PublishState,
	) -> Self {
		let name = name.into();
		let id_path = normalized_manifest_path
			.strip_prefix(&normalized_workspace_root)
			.ok()
			.map_or_else(|| normalized_manifest_path.clone(), Path::to_path_buf);
		let id = format!("{}:{}", ecosystem.as_str(), id_path.to_string_lossy());

		Self {
			id,
			name,
			ecosystem,
			manifest_path: normalized_manifest_path,
			workspace_root: normalized_workspace_root,
			current_version,
			publish_state,
			version_group_id: None,
			metadata: BTreeMap::new(),
			declared_dependencies: Vec::new(),
		}
	}

	/// Return the manifest path relative to `root` when possible.
	#[must_use]
	pub fn relative_manifest_path(&self, root: &Path) -> Option<PathBuf> {
		relative_to_root(root, &self.manifest_path)
	}

	/// Rebase this record's id onto `root` using the manifest path.
	///
	/// A record built without a workspace manifest carries its own directory as
	/// `workspace_root`, so every standalone package in a repository would
	/// otherwise share one id. Rebasing on the discovery root gives each
	/// standalone manifest a distinct id and keeps workspace members stable.
	pub fn rebase_id(&mut self, root: &Path) {
		let Some(relative_manifest) = relative_to_root(root, &self.manifest_path) else {
			return;
		};

		self.id = format!(
			"{}:{}",
			self.ecosystem.as_str(),
			relative_manifest.display()
		);
	}
}

/// Normalize a path to an absolute, canonicalized path when possible.
#[must_use]
pub fn normalize_path(path: &Path) -> PathBuf {
	let absolute = if path.is_absolute() {
		path.to_path_buf()
	} else {
		env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
	};

	fs::canonicalize(&absolute).unwrap_or(absolute)
}

/// Return `path` relative to `root` after normalizing both paths.
#[must_use]
pub fn relative_to_root(root: &Path, path: &Path) -> Option<PathBuf> {
	if let Ok(relative) = path.strip_prefix(root)
		&& relative
			.components()
			.all(|component| matches!(component, Component::Normal(_)))
	{
		return Some(relative.to_path_buf());
	}

	let normalized_root = normalize_path(root);
	if let Ok(relative) = path.strip_prefix(&normalized_root)
		&& relative
			.components()
			.all(|component| matches!(component, Component::Normal(_)))
	{
		return Some(relative.to_path_buf());
	}

	let normalized_path = normalize_path(path);
	normalized_path
		.strip_prefix(&normalized_root)
		.ok()
		.map(Path::to_path_buf)
}

/// Return `path` relative to `root`, falling back to `path` itself when it
/// lies outside `root`. Paths inside `root` that normalize to nothing resolve
/// to `.` so reports never print empty locations.
#[must_use]
pub fn root_relative(root: &Path, path: &Path) -> PathBuf {
	let relative = relative_to_root(root, path).unwrap_or_else(|| path.to_path_buf());

	if relative.as_os_str().is_empty() {
		PathBuf::from(".")
	} else {
		relative
	}
}

/// Apply `[ecosystems.<id>]` discovery filters to a discovered package list.
///
/// `enabled = false` drops the ecosystem's packages, `roots` keeps only
/// packages whose repository-relative manifest lives under one of the listed
/// directories, and `exclude` removes packages whose manifest matches any of
/// the glob patterns. Settings left at their defaults keep every discovered
/// package, and a package the settings keep is returned unchanged in input
/// order.
///
/// Exclude globs that fail to compile do not silently disable the filter: the
/// package list is unaffected and each broken pattern is reported as a
/// warning the caller can surface.
pub fn filter_discovered_packages_by_ecosystem_settings(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	packages: Vec<PackageRecord>,
	warnings: &mut Vec<String>,
) -> Vec<PackageRecord> {
	let mut warned_patterns = BTreeSet::new();
	let mut compiled_excludes: HashMap<Ecosystem, Vec<Pattern>> = HashMap::new();
	let mut normalized_root: Option<PathBuf> = None;
	let mut packages = packages;

	packages.retain(|package| {
		let settings = configuration.ecosystem_settings(package.ecosystem);

		if settings.enabled == Some(false) {
			return false;
		}

		if settings.roots.is_empty() && settings.exclude.is_empty() {
			return true;
		}

		let effective_root = normalized_root.get_or_insert_with(|| normalize_path(root));
		let Some(relative) = relative_to_root(effective_root, &package.manifest_path) else {
			return true;
		};

		if !settings.roots.is_empty()
			&& !settings
				.roots
				.iter()
				.any(|root_path| relative.starts_with(Path::new(root_path)))
		{
			return false;
		}

		if settings.exclude.is_empty() {
			return true;
		}

		let patterns = compiled_excludes
			.entry(package.ecosystem)
			.or_insert_with(|| {
				let mut compiled_list = Vec::with_capacity(settings.exclude.len());
				for pattern in &settings.exclude {
					match Pattern::new(&glob_pattern_text(pattern)) {
						Ok(compiled) => compiled_list.push(compiled),
						Err(error) => {
							let warned_key = format!("{}:{pattern}", package.ecosystem.as_str());
							if warned_patterns.insert(warned_key) {
								warnings.push(format!(
									"invalid exclude glob `{pattern}` for the {} ecosystem: {error}",
									package.ecosystem.as_str(),
								));
							}
						}
					}
				}
				compiled_list
			});

		let relative_text = relative.to_string_lossy();
		!patterns
			.iter()
			.any(|compiled| compiled.matches(&relative_text))
	});

	packages
}

/// Normalize a configured glob so it matches forward-slash manifest paths on
/// every platform.
fn glob_pattern_text(pattern: &str) -> String {
	pattern.replace('\\', "/")
}

#[derive(Clone, Debug)]
pub struct DiscoveryPathFilter {
	root: PathBuf,
	input_root: PathBuf,
	gitignore: Gitignore,
	nested_git_cache: std::sync::Arc<std::sync::RwLock<HashMap<PathBuf, bool>>>,
	root_has_git: bool,
	root_has_ancestor_ignore: bool,
	local_ignore_cache: std::sync::Arc<std::sync::RwLock<HashMap<PathBuf, bool>>>,
}

impl DiscoveryPathFilter {
	/// Build a discovery filter from repository gitignore rules.
	#[must_use]
	pub fn new(root: &Path) -> Self {
		let input_root = root.to_path_buf();
		let root = normalize_path(root);
		Self::from_normalized_parts(root, input_root)
	}

	/// Build a discovery filter when `root` is already canonicalized/normalized.
	#[must_use]
	pub fn from_normalized_root(root: PathBuf) -> Self {
		let input_root = root.clone();
		Self::from_normalized_parts(root, input_root)
	}

	fn from_normalized_parts(root: PathBuf, input_root: PathBuf) -> Self {
		let mut builder = GitignoreBuilder::new(&root);

		for path in [root.join(".gitignore"), root.join(".git/info/exclude")] {
			if path.is_file() {
				let _ = builder.add(path);
			}
		}

		let gitignore = builder.build().unwrap_or_else(|_| Gitignore::empty());
		let root_has_git = root.join(".git").exists();
		let root_has_ancestor_ignore = root_has_git
			&& root
				.ancestors()
				.any(|dir| dir.join(".ignore").exists() || dir.join(".rgignore").exists());

		Self {
			root,
			input_root,
			gitignore,
			nested_git_cache: std::sync::Arc::new(std::sync::RwLock::new(HashMap::new())),
			root_has_git,
			root_has_ancestor_ignore,
			local_ignore_cache: std::sync::Arc::new(std::sync::RwLock::new(HashMap::new())),
		}
	}

	/// Return `true` when `dir` cannot safely use the root-only ignore rules
	/// (either the root lacks a `.git` boundary, an ancestor has `.ignore`/`.rgignore`,
	/// `dir` is outside `self.root`, or a directory between `dir` and `self.root`
	/// has its own `.gitignore`/`.ignore`/`.rgignore`/`.git`).
	fn has_local_ignore_to_root(&self, dir: &Path) -> bool {
		if !self.root_has_git || self.root_has_ancestor_ignore {
			return true;
		}
		if !dir.starts_with(&self.root) {
			return true;
		}

		let mut uncached = Vec::new();
		let mut current = dir.to_path_buf();
		let mut found = false;

		while current != self.root {
			if let Ok(cache) = self.local_ignore_cache.read()
				&& let Some(&cached) = cache.get(&current)
			{
				found = cached;
				break;
			}

			if current.join(".gitignore").exists()
				|| current.join(".ignore").exists()
				|| current.join(".rgignore").exists()
				|| current.join(".git").exists()
			{
				found = true;
				uncached.push(current);
				break;
			}

			uncached.push(current.clone());
			let Some(parent) = current.parent() else {
				found = true;
				break;
			};
			current = parent.to_path_buf();
		}

		if !uncached.is_empty()
			&& let Ok(mut cache) = self.local_ignore_cache.write()
		{
			for path in uncached {
				cache.insert(path, found);
			}
		}

		found
	}

	/// Return `true` when `path` should be considered during discovery.
	#[must_use]
	pub fn allows(&self, path: &Path) -> bool {
		!self.is_ignored(path, path.is_dir())
	}

	/// Return `true` when a known non-directory file `path` should be considered during discovery.
	#[must_use]
	pub fn allows_file(&self, path: &Path) -> bool {
		!self.is_ignored(path, false)
	}

	/// Return `true` when directory traversal should continue into `path`.
	#[must_use]
	pub fn should_descend(&self, path: &Path) -> bool {
		!self.is_ignored(path, true)
	}

	/// Fast top-down check for descending into a child directory whose parent
	/// directories were already validated by this filter.
	#[must_use]
	pub fn should_descend_child(&self, dir_path: &Path) -> bool {
		if dir_path == self.root || dir_path == self.input_root {
			return true;
		}

		if dir_path
			.file_name()
			.and_then(|name| name.to_str())
			.is_some_and(is_ignored_discovery_dir_name_str)
		{
			return false;
		}

		if dir_path.join(".git").exists() {
			return false;
		}

		if self.gitignore.is_empty() {
			return true;
		}

		self.relative_path(dir_path)
			.is_none_or(|relative| !self.gitignore.matched(&relative, true).is_ignore())
	}

	/// Fast check for a file inside a directory already validated by
	/// [`Self::should_descend_child`].
	#[must_use]
	pub fn allows_file_in_allowed_dir(&self, file_path: &Path) -> bool {
		if self.gitignore.is_empty() {
			return true;
		}

		self.relative_path(file_path)
			.is_none_or(|relative| !self.gitignore.matched(&relative, false).is_ignore())
	}

	fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
		if self.has_ignored_discovery_component(path)
			|| self.has_nested_git_worktree_ancestor(path, is_dir)
		{
			return true;
		}

		self.matches_gitignore(path, is_dir)
	}

	/// Return `true` when a path component below the workspace root names a
	/// directory that discovery skips.
	///
	/// # Why only components below the workspace root count
	///
	/// The same repository must discover the same packages wherever it is
	/// checked out, but editors and agents nest worktrees inside ignored
	/// directories (Claude Code checks out under `.claude/worktrees/`). Testing
	/// the absolute path would ignore every manifest in such a workspace, so
	/// only the components the walker can actually descend into are checked.
	fn has_ignored_discovery_component(&self, path: &Path) -> bool {
		let relative = self.relative_path(path).unwrap_or_default();
		ignored_discovery_dir_name(&relative)
	}

	// patch-coverage:ignore-start -- llvm-cov attributes the function-exit region to the blank line after the return.
	// patch-coverage:ignore-end
	fn matches_gitignore(&self, path: &Path, is_dir: bool) -> bool {
		if self.gitignore.is_empty() {
			return false;
		}

		self.relative_path(path).is_some_and(|relative| {
			self.gitignore
				.matched_path_or_any_parents(&relative, is_dir)
				.is_ignore()
		})
	}

	fn has_nested_git_worktree_ancestor(&self, path: &Path, is_dir: bool) -> bool {
		let mut current = self.absolute_path(path);

		if !is_dir {
			current = current.parent().unwrap_or(&current).to_path_buf();
		}

		let mut uncached: Vec<PathBuf> = Vec::new();
		let mut found_nested_git = false;

		while current.starts_with(&self.root) && current != self.root {
			if let Ok(cache) = self.nested_git_cache.read()
				&& let Some(&cached) = cache.get(&current)
			{
				found_nested_git = cached;
				break;
			}

			if current.join(".git").exists() {
				found_nested_git = true;
				uncached.push(current);
				break;
			}

			uncached.push(current.clone());
			let Some(parent) = current.parent() else {
				break;
			};
			current = parent.to_path_buf();
		}

		if !uncached.is_empty()
			&& let Ok(mut cache) = self.nested_git_cache.write()
		{
			for dir in uncached {
				cache.insert(dir, found_nested_git);
			}
		}

		found_nested_git
	}

	fn relative_path(&self, path: &Path) -> Option<PathBuf> {
		if path.is_absolute() {
			return path
				.strip_prefix(&self.root)
				.or_else(|_| path.strip_prefix(&self.input_root))
				.ok()
				.map(Path::to_path_buf);
		}

		path.strip_prefix(&self.input_root).map_or_else(
			|_| Some(path.to_path_buf()),
			|relative| Some(relative.to_path_buf()),
		)
	}

	fn absolute_path(&self, path: &Path) -> PathBuf {
		if path.is_absolute() {
			return path
				.strip_prefix(&self.input_root)
				.map_or_else(|_| path.to_path_buf(), |relative| self.root.join(relative));
		}

		let relative = path.strip_prefix(&self.input_root).unwrap_or(path);
		self.root.join(relative)
	}
}

/// Return workspace files matching a glob pattern without traversing ignored workspace trees.
///
/// Literal paths are resolved directly and may target ignored directories when explicitly named.
/// Patterns containing glob metacharacters are matched through the shared discovery filter so broad
/// patterns such as `**/pubspec.yaml` do not scan local toolchains, dependency directories, or
/// nested repository checkouts.
pub fn workspace_glob_files(root: &Path, pattern: &str) -> MonochangeResult<Vec<PathBuf>> {
	workspace_glob_paths(root, pattern, false)
}

/// Return workspace files for many glob patterns without traversing ignored workspace trees.
///
/// Patterns with the same literal search root share one filesystem walk. Use this instead of
/// calling [`workspace_glob_files`] in a loop when a command needs to expand many config globs.
pub fn workspace_glob_files_many<'a, I>(
	root: &Path,
	patterns: I,
) -> MonochangeResult<BTreeMap<String, Vec<PathBuf>>>
where
	I: IntoIterator<Item = &'a str>,
{
	workspace_glob_paths_many(root, patterns, false)
}

/// Return workspace paths for many glob patterns without traversing ignored workspace trees.
///
/// When `include_directories` is `false`, only files are returned. Literal paths are resolved
/// directly and may target ignored directories when explicitly named.
pub fn workspace_glob_paths_many<'a, I>(
	root: &Path,
	patterns: I,
	include_directories: bool,
) -> MonochangeResult<BTreeMap<String, Vec<PathBuf>>>
where
	I: IntoIterator<Item = &'a str>,
{
	let patterns: Vec<&str> = patterns.into_iter().collect();
	workspace_glob_paths_many_inner(root, None, &patterns, include_directories)
}

/// Return workspace paths for many glob patterns reusing an existing
/// [`DiscoveryPathFilter`] built at the repository root.
///
/// Reusing a shared filter avoids repeated `fs::canonicalize`, `.gitignore`
/// parsing, and parent-directory ignore probes when expanding workspace member
/// globs across many nested workspaces inside a repository scan.
pub fn workspace_glob_paths_many_with_filter<'a, I>(
	root: &Path,
	path_filter: &DiscoveryPathFilter,
	patterns: I,
	include_directories: bool,
) -> MonochangeResult<BTreeMap<String, Vec<PathBuf>>>
where
	I: IntoIterator<Item = &'a str>,
{
	let patterns: Vec<&str> = patterns.into_iter().collect();
	workspace_glob_paths_many_inner(root, Some(path_filter), &patterns, include_directories)
}

/// Narrow sorted manifest paths to the contiguous run under `workspace_root`.
///
/// Repositories can hold hundreds of nested workspaces. An adapter that checks
/// the order of its manifest list once can pass each workspace only its own
/// manifests, so [`match_workspace_manifests_in_scan`] does not re-check the
/// whole list for every workspace.
///
/// `sorted_manifests` must be sorted; an unsorted slice can miss manifests.
#[must_use]
pub fn sorted_manifests_under<'a>(
	sorted_manifests: &'a [PathBuf],
	workspace_root: &Path,
) -> &'a [PathBuf] {
	let start = sorted_manifests.partition_point(|path| path.as_path() < workspace_root);
	let manifests = sorted_manifests.get(start..).unwrap_or_default();
	let end = manifests.partition_point(|path| path.starts_with(workspace_root));

	manifests.get(..end).unwrap_or_default()
}

/// Expand workspace member and exclude patterns against an already-scanned list
/// of manifest paths, avoiding per-workspace filesystem walks.
///
/// Returns `(matched_manifests, unmatched_member_patterns)`. Any member pattern
/// that matches at least one manifest under `workspace_root` in `all_manifests`
/// is resolved purely in memory using binary search when `all_manifests` is
/// sorted. Patterns that match nothing in `all_manifests` (such as missing
/// paths, empty directories, or explicitly named ignored paths) or traverse
/// above `workspace_root` fall back to [`workspace_glob_paths_many_with_filter`]
/// so warnings and edge-case discovery stay identical.
#[must_use]
pub fn match_workspace_manifests_in_scan<'a>(
	workspace_root: &Path,
	all_manifests: &[PathBuf],
	manifest_file_names: &[&str],
	member_patterns: &[&'a str],
	exclude_patterns: &[&str],
	filter: Option<&DiscoveryPathFilter>,
) -> (BTreeSet<PathBuf>, Vec<&'a str>) {
	let match_options = workspace_glob_match_options();
	let candidates: Vec<&PathBuf> = if all_manifests.is_sorted() {
		sorted_manifests_under(all_manifests, workspace_root)
			.iter()
			.filter(|path| {
				path.file_name()
					.and_then(|name| name.to_str())
					.is_some_and(|name| manifest_file_names.contains(&name))
			})
			.collect()
	} else {
		all_manifests
			.iter()
			.filter(|path| {
				path.starts_with(workspace_root)
					&& path
						.file_name()
						.and_then(|name| name.to_str())
						.is_some_and(|name| manifest_file_names.contains(&name))
			})
			.collect()
	};

	let candidate_rel: Vec<(&PathBuf, &Path, &Path)> = candidates
		.into_iter()
		.filter_map(|manifest| {
			let rel_manifest = manifest.strip_prefix(workspace_root).ok()?;
			let rel_dir = manifest
				.parent()
				.and_then(|parent| parent.strip_prefix(workspace_root).ok())
				.unwrap_or_else(|| Path::new(""));
			Some((manifest, rel_dir, rel_manifest))
		})
		.collect();

	let mut excluded_manifests: HashSet<PathBuf> = HashSet::new();
	let mut fallback_excludes: Vec<&str> = Vec::new();
	for pattern in exclude_patterns {
		if pattern_escapes_workspace(pattern) {
			fallback_excludes.push(*pattern);
			continue;
		}
		if !match_candidates_with_pattern(
			workspace_root,
			pattern,
			&candidate_rel,
			match_options,
			|manifest| {
				excluded_manifests.insert(manifest.clone());
			},
		) {
			fallback_excludes.push(*pattern);
		}
	}

	let mut manifests = BTreeSet::new();
	let mut fallback_members: Vec<&'a str> = Vec::new();

	for pattern in member_patterns {
		if pattern_escapes_workspace(pattern) {
			fallback_members.push(*pattern);
			continue;
		}
		let mut pattern_matched = false;
		match_candidates_with_pattern(
			workspace_root,
			pattern,
			&candidate_rel,
			match_options,
			|manifest| {
				pattern_matched = true;
				if !excluded_manifests.contains(manifest) {
					manifests.insert(manifest.clone());
				}
			},
		);
		if !pattern_matched {
			fallback_members.push(*pattern);
		}
	}

	let mut unmatched_patterns = Vec::new();
	let has_escaping_exclude = fallback_excludes
		.iter()
		.any(|pattern| pattern_escapes_workspace(pattern));
	if !fallback_members.is_empty() || has_escaping_exclude {
		let fallback_query: Vec<&str> = fallback_excludes
			.iter()
			.copied()
			.chain(fallback_members.iter().copied())
			.collect();
		let glob_matches = match filter {
			Some(path_filter) => {
				workspace_glob_paths_many_with_filter(
					workspace_root,
					path_filter,
					fallback_query,
					true,
				)
				.unwrap_or_default()
			}
			None => {
				workspace_glob_paths_many(workspace_root, fallback_query, true).unwrap_or_default()
			}
		};

		for pattern in &fallback_excludes {
			if let Some(paths) = glob_matches.get(*pattern) {
				for path in paths {
					if path.is_dir() {
						for file_name in manifest_file_names {
							excluded_manifests.insert(normalize_path(&path.join(file_name)));
						}
					} else {
						excluded_manifests.insert(normalize_path(path));
					}
				}
			}
		}

		if !excluded_manifests.is_empty() {
			manifests.retain(|manifest| !excluded_manifests.contains(manifest));
		}

		for pattern in fallback_members {
			let matches: Vec<&PathBuf> = glob_matches
				.get(pattern)
				.into_iter()
				.flatten()
				.filter(|path| filter.is_none_or(|f| f.allows(path)))
				.collect();

			if matches.is_empty() {
				unmatched_patterns.push(pattern);
				continue;
			}

			for matched_path in matches {
				if matched_path.is_dir() {
					for file_name in manifest_file_names {
						let candidate = matched_path.join(file_name);
						if candidate.exists() && filter.is_none_or(|f| f.allows_file(&candidate)) {
							let normalized = normalize_path(&candidate);
							if !excluded_manifests.contains(&normalized) {
								manifests.insert(normalized);
							}
							break;
						}
					}
				} else if matched_path
					.file_name()
					.and_then(|name| name.to_str())
					.is_some_and(|name| manifest_file_names.contains(&name))
					&& matched_path.exists()
					&& filter.is_none_or(|f| f.allows_file(matched_path))
				{
					let normalized = normalize_path(matched_path);
					if !excluded_manifests.contains(&normalized) {
						manifests.insert(normalized);
					}
				}
			}
		}
	}

	(manifests, unmatched_patterns)
}

fn pattern_escapes_workspace(pattern: &str) -> bool {
	let path = Path::new(pattern);
	path.is_absolute()
		|| path
			.components()
			.any(|component| matches!(component, Component::ParentDir))
}

fn normalize_literal_workspace_pattern(pattern: &str) -> &str {
	let mut trimmed = pattern.trim();
	while let Some(rest) = trimmed.strip_prefix("./") {
		trimmed = rest;
	}
	trimmed = trimmed.trim_end_matches('/');
	if trimmed == "." { "" } else { trimmed }
}

fn match_candidates_with_pattern(
	workspace_root: &Path,
	pattern: &str,
	candidates: &[(&PathBuf, &Path, &Path)],
	match_options: MatchOptions,
	mut on_match: impl FnMut(&PathBuf),
) -> bool {
	let mut matched = false;
	if !workspace_glob_has_magic(pattern) {
		let normalized = normalize_literal_workspace_pattern(pattern);
		let target = Path::new(normalized);
		for (manifest, rel_dir, rel_manifest) in candidates {
			if *rel_dir == target || *rel_manifest == target {
				matched = true;
				on_match(manifest);
			}
		}
		return matched;
	}

	let pattern_text = root_relative_workspace_glob_pattern(workspace_root, pattern);
	let pattern_text = normalize_literal_workspace_pattern(&pattern_text);
	let Ok(compiled_glob) = Pattern::new(pattern_text) else {
		return false;
	};

	for (manifest, rel_dir, rel_manifest) in candidates {
		if compiled_glob.matches_path_with(rel_dir, match_options)
			|| compiled_glob.matches_path_with(rel_manifest, match_options)
		{
			matched = true;
			on_match(manifest);
		}
	}

	matched
}

fn workspace_glob_paths_many_inner(
	root: &Path,
	existing_filter: Option<&DiscoveryPathFilter>,
	patterns: &[&str],
	include_directories: bool,
) -> MonochangeResult<BTreeMap<String, Vec<PathBuf>>> {
	let mut matched_paths_by_pattern = BTreeMap::<String, Vec<PathBuf>>::new();
	let mut glob_requests_by_search_root =
		BTreeMap::<PathBuf, (Option<usize>, Vec<WorkspaceGlobRequest>)>::new();

	for &pattern in patterns {
		if matched_paths_by_pattern.contains_key(pattern) {
			continue;
		}

		if !workspace_glob_has_magic(pattern) {
			let resolved_path = resolve_workspace_glob_literal(root, pattern);
			let matches_kind =
				resolved_path.is_file() || (include_directories && resolved_path.is_dir());
			let matched_paths = matches_kind.then_some(resolved_path).into_iter().collect();
			matched_paths_by_pattern.insert(pattern.to_string(), matched_paths);
			continue;
		}

		let pattern_text = root_relative_workspace_glob_pattern(root, pattern);
		let pattern_matcher = Pattern::new(&pattern_text).map_err(|error| {
			MonochangeError::Config(format!("invalid glob pattern `{pattern}`: {error}"))
		})?;
		let search_root = workspace_glob_search_root(root, &pattern_text);
		let pattern_max_depth = workspace_glob_max_depth(&pattern_text);
		matched_paths_by_pattern.insert(pattern.to_string(), Vec::new());

		if search_root.exists() {
			let entry = glob_requests_by_search_root
				.entry(search_root)
				.or_insert_with(|| (Some(0), Vec::new()));
			entry.0 = match (entry.0, pattern_max_depth) {
				(Some(existing), Some(depth)) => Some(existing.max(depth)),
				_ => None,
			};
			entry.1.push(WorkspaceGlobRequest {
				pattern: pattern.to_string(),
				matcher: pattern_matcher,
			});
		}
	}

	if glob_requests_by_search_root.is_empty() {
		return Ok(matched_paths_by_pattern);
	}

	let match_options = workspace_glob_match_options();
	let owned_filter = existing_filter
		.is_none()
		.then(|| DiscoveryPathFilter::new(root));
	let path_filter = existing_filter.unwrap_or_else(|| {
		owned_filter
			.as_ref()
			.expect("owned_filter initialized when existing_filter is None")
	});

	for (search_root, (search_max_depth, requests)) in glob_requests_by_search_root {
		if !path_filter.has_local_ignore_to_root(&search_root)
			&& let Some(fast_matches) = try_direct_workspace_glob(
				root,
				&search_root,
				search_max_depth,
				path_filter,
				&requests,
				match_options,
				include_directories,
			) {
			for (pattern, path) in fast_matches {
				if let Some(matched_paths) = matched_paths_by_pattern.get_mut(pattern) {
					matched_paths.push(path);
				}
			}
			continue;
		}

		let walker_filter = path_filter.clone();
		let mut builder = WalkBuilder::new(&search_root);
		builder
			.hidden(false)
			.ignore(true)
			.git_ignore(true)
			.git_exclude(true)
			.git_global(false)
			.parents(true)
			.max_depth(search_max_depth)
			.filter_entry(move |entry| {
				entry.depth() == 0
					|| !entry
						.file_type()
						.is_some_and(|file_type| file_type.is_dir())
					|| walker_filter.should_descend_child(entry.path())
			});

		for entry in builder.build() {
			// patch-coverage:ignore-start -- walk errors and None file_type entries are filesystem edge cases not reliably testable.
			let entry = entry.map_err(|error| {
				MonochangeError::Io(format!("failed to walk {}: {error}", search_root.display()))
			})?;
			let Some(file_type) = entry.file_type() else {
				continue;
			};
			// patch-coverage:ignore-end
			if !(file_type.is_file() || include_directories && file_type.is_dir()) {
				continue;
			}

			let relative_path = entry.path().strip_prefix(root).unwrap_or(entry.path());

			for request in &requests {
				if request
					.matcher
					.matches_path_with(relative_path, match_options)
					&& let Some(matched_paths) = matched_paths_by_pattern.get_mut(&request.pattern)
				{
					matched_paths.push(entry.path().to_path_buf());
				}
			}
		}
	}

	for matched_paths in matched_paths_by_pattern.values_mut() {
		matched_paths.sort();
	}

	Ok(matched_paths_by_pattern)
}

fn try_direct_workspace_glob<'a>(
	root: &Path,
	search_root: &Path,
	max_depth: Option<usize>,
	path_filter: &DiscoveryPathFilter,
	requests: &'a [WorkspaceGlobRequest],
	match_options: MatchOptions,
	include_directories: bool,
) -> Option<Vec<(&'a str, PathBuf)>> {
	if !search_root.is_dir() {
		return None;
	}

	let mut results = Vec::new();
	let mut stack = vec![(search_root.to_path_buf(), 0usize)];
	let mut entries_buf = Vec::new();

	while let Some((dir, depth)) = stack.pop() {
		if max_depth.is_some_and(|limit| depth >= limit) {
			continue;
		}
		let read_dir = fs::read_dir(&dir).ok()?;
		entries_buf.clear();
		for entry in read_dir.flatten() {
			let file_name = entry.file_name();
			if depth > 0
				&& (file_name == ".gitignore"
					|| file_name == ".ignore"
					|| file_name == ".rgignore"
					|| file_name == ".git")
			{
				return None;
			}
			let Ok(file_type) = entry.file_type() else {
				continue;
			};
			entries_buf.push((entry.path(), file_type));
		}

		let next_depth = depth + 1;
		for (path, file_type) in entries_buf.drain(..) {
			let is_dir = file_type.is_dir();
			let is_file = file_type.is_file();

			if is_dir {
				if !path_filter.should_descend_child(&path) {
					continue;
				}
				if include_directories {
					let relative_path = path.strip_prefix(root).unwrap_or(&path);
					for request in requests {
						if request
							.matcher
							.matches_path_with(relative_path, match_options)
						{
							results.push((request.pattern.as_str(), path.clone()));
						}
					}
				}
				if max_depth.is_none_or(|limit| next_depth < limit) {
					stack.push((path, next_depth));
				}
			} else if is_file {
				if !path_filter.allows_file_in_allowed_dir(&path) {
					continue;
				}
				let relative_path = path.strip_prefix(root).unwrap_or(&path);
				for request in requests {
					if request
						.matcher
						.matches_path_with(relative_path, match_options)
					{
						results.push((request.pattern.as_str(), path.clone()));
					}
				}
			}
		}
	}

	Some(results)
}

fn workspace_glob_max_depth(pattern: &str) -> Option<usize> {
	let mut saw_magic = false;
	let mut remaining = 0usize;

	for component in Path::new(pattern).components() {
		let text = component.as_os_str().to_string_lossy();
		if !saw_magic {
			if !workspace_glob_has_magic(&text) {
				continue;
			}
			saw_magic = true;
		}
		if text.contains("**") {
			return None;
		}
		remaining += 1;
	}

	Some(remaining)
}

/// Return workspace paths matching a glob pattern without traversing ignored workspace trees.
///
/// When `include_directories` is `false`, only files are returned. Literal paths are resolved
/// directly and may target ignored directories when explicitly named.
pub fn workspace_glob_paths(
	root: &Path,
	pattern: &str,
	include_directories: bool,
) -> MonochangeResult<Vec<PathBuf>> {
	workspace_glob_paths_many(root, [pattern], include_directories).map(|mut matches| {
		matches
			.remove(pattern)
			.expect("workspace glob result should include requested pattern")
	})
}

struct WorkspaceGlobRequest {
	pattern: String,
	matcher: Pattern,
}

fn workspace_glob_match_options() -> MatchOptions {
	MatchOptions {
		case_sensitive: true,
		require_literal_separator: true,
		require_literal_leading_dot: false,
	}
}

#[must_use]
pub fn workspace_glob_has_magic(path: &str) -> bool {
	path.chars()
		.any(|character| matches!(character, '*' | '?' | '['))
}

fn resolve_workspace_glob_literal(root: &Path, path: &str) -> PathBuf {
	let path = Path::new(path);

	if path.is_absolute() {
		path.to_path_buf()
	} else {
		root.join(path)
	}
}

fn root_relative_workspace_glob_pattern(root: &Path, path: &str) -> String {
	let path = Path::new(path);

	if path.is_absolute()
		&& let Ok(relative) = path.strip_prefix(root)
	{
		return relative.to_string_lossy().into_owned();
	}

	path.to_string_lossy().into_owned()
}

/// Return the narrowest literal directory under `root` that can contain matches for `pattern`.
#[must_use]
pub fn workspace_glob_search_root(root: &Path, pattern: &str) -> PathBuf {
	let literal_walk_root = literal_workspace_glob_walk_root(pattern);

	if literal_walk_root.as_os_str().is_empty() {
		root.to_path_buf()
	} else {
		root.join(literal_walk_root)
	}
}

fn literal_workspace_glob_walk_root(pattern: &str) -> PathBuf {
	let mut root = PathBuf::new();

	for component in Path::new(pattern).components() {
		let component_text = component.as_os_str().to_string_lossy();

		if workspace_glob_has_magic(&component_text) {
			break;
		}

		root.push(component.as_os_str());
	}

	root
}

fn is_ignored_discovery_dir_name_str(name: &str) -> bool {
	matches!(
		name,
		".git" | "target" | "node_modules" | ".devenv" | ".claude" | ".fvm" | ".repos" | "book"
	)
}

fn ignored_discovery_dir_name(path: &Path) -> bool {
	path.components().any(|component| {
		component
			.as_os_str()
			.to_str()
			.is_some_and(is_ignored_discovery_dir_name_str)
	})
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct DependencyEdge {
	pub from_package_id: String,
	pub to_package_id: String,
	pub dependency_kind: DependencyKind,
	pub source_kind: DependencySourceKind,
	pub version_constraint: Option<String>,
	pub is_optional: bool,
	pub is_direct: bool,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub source_field: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PackageType {
	Cargo,
	Npm,
	Deno,
	#[serde(alias = "flutter")]
	Dart,
	Python,
	Go,
	/// GitHub Actions repositories. Versions are released as git tags and
	/// provider releases; there is no registry publish target.
	#[serde(alias = "github_actions", alias = "actions")]
	GitHubActions,
	Swift,
	#[serde(rename = "cocoapods")]
	CocoaPods,
	Gradle,
}

impl PackageType {
	/// Return the canonical config string for the package type.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Cargo => "cargo",
			Self::Npm => "npm",
			Self::Deno => "deno",
			Self::Dart => "dart",
			Self::Python => "python",
			Self::Go => "go",
			Self::GitHubActions => "github_actions",
			Self::Swift => "swift",
			Self::CocoaPods => "cocoapods",
			Self::Gradle => "gradle",
		}
	}

	/// The manifest file that proves a directory hosts this package type.
	///
	/// Returns `None` for types that do not have a single version-bearing
	/// manifest, such as GitHub Actions (an `action.yml` can exist but carries
	/// no version) or `CocoaPods` (podspecs are named after the pod).
	#[must_use]
	pub fn manifest_file_name(self) -> Option<&'static str> {
		match self {
			Self::Cargo => Some("Cargo.toml"),
			Self::Npm => Some("package.json"),
			Self::Deno => Some("deno.json"),
			Self::Dart => Some("pubspec.yaml"),
			Self::Python => Some("pyproject.toml"),
			Self::Go => Some("go.mod"),
			Self::GitHubActions | Self::CocoaPods => None,
			Self::Swift => Some("Package.swift"),
			Self::Gradle => Some("gradle.properties"),
		}
	}
}

/// Where a package's current release version is read from.
///
/// Defaults to `manifest` for ecosystems that store a version field in their
/// manifest. `tag` reads the baseline from the highest semantic version among
/// repository tags matching the release owner's `version_format`, without
/// filtering by branch reachability. This suits GitHub Actions repositories
/// and other tag-only release targets.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum VersionSource {
	#[default]
	Manifest,
	Tag,
}

impl VersionSource {
	/// Whether release planning resolves the current version from git tags.
	#[must_use]
	pub const fn reads_from_tags(self) -> bool {
		matches!(self, Self::Tag)
	}
}

/// Rendered template for one floating tag alias.
///
/// `v0.9.2` also moves `v0.9` when the alias template renders
/// `v{{ major }}.{{ minor }}`. Templates may use `{{ major }}`, `{{ minor }}`,
/// `{{ patch }}`, and `{{ version }}`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FloatingTagFormat(pub String);

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "String"))]
#[derive(Debug, Clone, Eq, PartialEq, Default)]
#[non_exhaustive]
pub enum VersionFormat {
	#[default]
	Namespaced,
	Primary,
	Custom(String),
}

impl VersionFormat {
	#[must_use]
	pub fn as_template(&self) -> &str {
		match self {
			Self::Namespaced => "{{ name }}/v{{ version }}",
			Self::Primary => "v{{ version }}",
			Self::Custom(template) => template,
		}
	}

	#[must_use]
	pub fn is_primary(&self) -> bool {
		matches!(self, Self::Primary)
	}

	#[must_use]
	pub fn contains_unique_name_variable(&self) -> bool {
		self.as_template().contains("{{ name }}") || self.as_template().contains("{{name}}")
	}

	pub fn render_tag(
		&self,
		name: &str,
		version: &str,
		ecosystem: &str,
	) -> MonochangeResult<String> {
		match self {
			Self::Namespaced => Ok(format!("{name}/v{version}")),
			Self::Primary => Ok(format!("v{version}")),
			Self::Custom(template) => {
				render_version_format_template(template, name, version, ecosystem)
			}
		}
	}
}

impl Serialize for VersionFormat {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		match self {
			Self::Namespaced => serializer.serialize_str("namespaced"),
			Self::Primary => serializer.serialize_str("primary"),
			Self::Custom(template) => serializer.serialize_str(template),
		}
	}
}

impl<'de> Deserialize<'de> for VersionFormat {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: serde::Deserializer<'de>,
	{
		let value = String::deserialize(deserializer)?;

		match value.as_str() {
			"namespaced" => Ok(Self::Namespaced),
			"primary" => Ok(Self::Primary),
			_ => Ok(Self::Custom(value)),
		}
	}
}

pub fn render_version_format_template(
	template: &str,
	name: &str,
	version: &str,
	ecosystem: &str,
) -> MonochangeResult<String> {
	validate_version_format_template(template)?;
	let rendered = template
		.replace("{{ name }}", name)
		.replace("{{name}}", name)
		.replace("{{ version }}", version)
		.replace("{{version}}", version)
		.replace("{{ ecosystem }}", ecosystem)
		.replace("{{ecosystem}}", ecosystem);
	validate_version_format_tag(&rendered)?;
	Ok(rendered)
}

pub fn validate_version_format_template(template: &str) -> MonochangeResult<()> {
	if template.trim().is_empty() {
		return Err(MonochangeError::Config(
			"version_format must not be empty".to_string(),
		));
	}

	if !template.contains("{{ version }}") && !template.contains("{{version}}") {
		return Err(MonochangeError::Config(
			"custom version_format must include the `{{ version }}` variable".to_string(),
		));
	}

	validate_floating_tag_template_variables(template, "custom version_format")?;
	let mut rest = template;

	while let Some(start) = rest.find("{{") {
		let after_start = &rest[start + 2..];

		let Some(end) = after_start.find("}}") else {
			return Err(MonochangeError::Config(
				"custom version_format has an unterminated template variable".to_string(),
			));
		};
		let variable = after_start[..end].trim();

		if !matches!(variable, "name" | "version" | "ecosystem") {
			return Err(MonochangeError::Config(format!(
				"custom version_format uses unsupported variable `{{{{ {variable} }}}}`; supported variables are `{{{{ name }}}}`, `{{{{ version }}}}`, and `{{{{ ecosystem }}}}`"
			)));
		}

		rest = &after_start[end + 2..];
	}

	if rest.contains("}}") {
		return Err(MonochangeError::Config(
			"custom version_format has an unopened template variable".to_string(),
		));
	}

	Ok(())
}

pub fn validate_version_format_tag(tag: &str) -> MonochangeResult<()> {
	let invalid_reason = if tag.is_empty() {
		Some("tag is empty")
	} else if tag.chars().any(char::is_whitespace) {
		Some("tag contains whitespace")
	} else if tag.starts_with('/') || tag.ends_with('/') {
		Some("tag starts or ends with `/`")
	} else if tag.starts_with('-') {
		Some("tag starts with `-`")
	} else if tag.contains("//") {
		Some("tag contains an empty path component")
	} else if tag.contains("..") {
		Some("tag contains `..`")
	} else if tag.contains("@{") {
		Some("tag contains `@{`")
	} else if tag.ends_with('.') {
		Some("tag ends with `.`")
	} else if tag.split('/').any(|component| {
		component
			.rsplit_once('.')
			.is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("lock"))
	}) {
		Some("tag component ends with `.lock`")
	} else if tag
		.chars()
		.any(|ch| matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\') || ch.is_control())
	{
		Some("tag contains a character that is not valid in a Git ref")
	} else {
		None
	};

	if let Some(reason) = invalid_reason {
		return Err(MonochangeError::Config(format!(
			"invalid version_format tag `{tag}`: {reason}"
		)));
	}

	Ok(())
}

/// Validate that a floating-tag alias template only uses supported variables.
///
/// Alias templates must not require `{{ version }}` — a floating alias derives
/// from version *components* (`{{ major }}`, `{{ minor }}`, `{{ patch }}`) so it
/// can stay stable across patch releases.
pub fn validate_floating_tag_template_variables(
	template: &str,
	label: &str,
) -> MonochangeResult<()> {
	let mut rest = template;

	while let Some(start) = rest.find("{{") {
		let after_start = &rest[start + 2..];
		let Some(end) = after_start.find("}}") else {
			return Err(MonochangeError::Config(format!(
				"{label} has an unterminated template variable"
			)));
		};
		let variable = after_start[..end].trim();
		if !matches!(
			variable,
			"major" | "minor" | "patch" | "version" | "name" | "ecosystem"
		) {
			return Err(MonochangeError::Config(format!(
				"{label} uses unsupported variable `{{{{ {variable} }}}}`; supported variables are `{{{{ major }}}}`, `{{{{ minor }}}}`, `{{{{ patch }}}}`, `{{{{ version }}}}`, `{{{{ name }}}}`, and `{{{{ ecosystem }}}}`"
			)));
		}
		rest = &after_start[end + 2..];
	}

	Ok(())
}

/// Render one floating-tag alias for `version`.
///
/// Supports `{{ major }}`, `{{ minor }}`, `{{ patch }}`, and the
/// `version_format` variables (`{{ version }}`, `{{ name }}`,
/// `{{ ecosystem }}`). Unlike release tags, the rendered alias must not
/// include the full version — an alias that renders to the release tag itself
/// is rejected.
pub fn render_floating_tag(
	template: &str,
	version: &Version,
	name: &str,
	ecosystem: &str,
) -> MonochangeResult<String> {
	validate_floating_tag_template_variables(template, "floating tag template")?;
	let version_string = version.to_string();
	let rendered = template
		.replace("{{ major }}", &version.major.to_string())
		.replace("{{major}}", &version.major.to_string())
		.replace("{{ minor }}", &version.minor.to_string())
		.replace("{{minor}}", &version.minor.to_string())
		.replace("{{ patch }}", &version.patch.to_string())
		.replace("{{patch}}", &version.patch.to_string())
		.replace("{{ version }}", &version_string)
		.replace("{{version}}", &version_string)
		.replace("{{ name }}", name)
		.replace("{{name}}", name)
		.replace("{{ ecosystem }}", ecosystem)
		.replace("{{ecosystem}}", ecosystem);
	validate_version_format_tag(&rendered)?;
	let full_version_tags = [version_string.clone(), format!("v{version_string}")];

	if full_version_tags.contains(&rendered) {
		return Err(MonochangeError::Config(format!(
			"floating tag template `{template}` renders the full version `{version_string}`; floating tags must move independently of release tags"
		)));
	}

	Ok(rendered)
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EcosystemType {
	Cargo,
	Npm,
	Deno,
	Dart,
	Python,
	Go,
	Swift,
	#[serde(rename = "cocoapods")]
	CocoaPods,
	Gradle,
}

impl EcosystemType {
	/// Return the default dependency-version prefix for this ecosystem.
	///
	/// # Deprecation
	///
	/// Prefer the ecosystem crate's `default_dependency_version_prefix()`
	/// to keep ecosystem knowledge out of core.
	#[must_use]
	#[deprecated(
		since = "0.3.5",
		note = "Use the ecosystem crate's `default_dependency_version_prefix()` instead"
	)]
	pub fn default_prefix(self) -> &'static str {
		match self {
			Self::Cargo | Self::Go | Self::Swift | Self::CocoaPods | Self::Gradle => "",
			Self::Npm | Self::Deno | Self::Dart => "^",
			Self::Python => ">=",
		}
	}

	/// Return the manifest fields that usually contain dependency versions.
	///
	/// # Deprecation
	///
	/// Prefer the ecosystem crate's `default_dependency_fields()`
	/// to keep ecosystem knowledge out of core.
	#[must_use]
	#[deprecated(
		since = "0.3.5",
		note = "Use the ecosystem crate's `default_dependency_fields()` instead"
	)]
	pub fn default_fields(self) -> &'static [&'static str] {
		match self {
			Self::Cargo => &["dependencies", "dev-dependencies", "build-dependencies"],
			Self::Npm => &["dependencies", "devDependencies", "peerDependencies"],
			Self::Deno => &["imports"],
			Self::Dart => &["dependencies", "dev_dependencies"],
			Self::Python => &["dependencies"],
			Self::Go => &["require"],
			Self::Swift | Self::CocoaPods | Self::Gradle => &[],
		}
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct JsonSpan {
	start: usize,
	end: usize,
}

/// Remove `//` and `/* ... */` comments from JSON-like text.
pub fn strip_json_comments(contents: &str) -> String {
	let bytes = contents.as_bytes();
	let mut output = String::with_capacity(contents.len());
	let mut cursor = 0usize;

	while let Some(&byte) = bytes.get(cursor) {
		if byte == b'"' {
			let start = cursor;
			cursor += 1;

			while let Some(&string_byte) = bytes.get(cursor) {
				cursor += 1;

				if string_byte == b'\\' {
					cursor += usize::from(bytes.get(cursor).is_some());
					continue;
				}

				if string_byte == b'"' {
					break;
				}
			}

			output.push_str(&contents[start..cursor]);
			continue;
		}

		if byte == b'/' && bytes.get(cursor + 1) == Some(&b'/') {
			cursor += 2;

			while let Some(&line_byte) = bytes.get(cursor) {
				if line_byte == b'\n' {
					break;
				}

				cursor += 1;
			}

			continue;
		}

		if byte == b'/' && bytes.get(cursor + 1) == Some(&b'*') {
			cursor += 2;

			while bytes.get(cursor).is_some() {
				if bytes.get(cursor) == Some(&b'*') && bytes.get(cursor + 1) == Some(&b'/') {
					cursor += 2;
					break;
				}

				cursor += 1;
			}

			continue;
		}

		output.push(char::from(byte));
		cursor += 1;
	}

	output
}

/// Update JSON manifest text while preserving most existing formatting.
///
/// Supplying an owner version updates the root `version` independently of
/// `fields`, as required for native package manifests.
/// Selected dependency paths use their matching dependency constraint, even
/// when no owner version is supplied. Other selected string fields use the
/// owner version when one is supplied.
#[must_use = "the manifest update result must be checked"]
pub fn update_json_manifest_text(
	contents: &str,
	owner_version: Option<&str>,
	fields: &[&str],
	versioned_deps: &BTreeMap<String, String>,
) -> MonochangeResult<String> {
	update_json_manifest_fields_text(contents, owner_version, fields, versioned_deps, true)
}

/// Update explicitly selected JSON manifest fields while preserving formatting.
///
/// The root `version` changes only when `fields` contains `version`. Other
/// selected string fields use the owner version, while selected dependency
/// paths use their matching dependency constraint.
///
/// # Errors
///
/// Returns an error when the manifest cannot be parsed or a replacement cannot
/// be encoded as a JSON string.
#[must_use = "the manifest update result must be checked"]
pub fn update_selected_json_manifest_text(
	contents: &str,
	owner_version: Option<&str>,
	fields: &[&str],
	versioned_deps: &BTreeMap<String, String>,
) -> MonochangeResult<String> {
	update_json_manifest_fields_text(
		contents,
		owner_version,
		fields,
		versioned_deps,
		fields.contains(&"version"),
	)
}

fn update_json_manifest_fields_text(
	contents: &str,
	owner_version: Option<&str>,
	fields: &[&str],
	versioned_deps: &BTreeMap<String, String>,
	update_root_version: bool,
) -> MonochangeResult<String> {
	let root_start = json_root_object_start(contents)?;
	let mut replacements = Vec::<(JsonSpan, String)>::new();

	if update_root_version
		&& let Some(owner_version) = owner_version
		&& let Some(span) = find_json_object_field_value_span(contents, root_start, "version")?
			.filter(|span| json_span_is_string(contents, *span))
	{
		replacements.push((span, render_json_string(owner_version)?));
	}

	for field in fields {
		let Some(field_span) = find_json_path_value_span(contents, root_start, field)? else {
			continue;
		};

		if json_span_is_object(contents, field_span) {
			for (dep_name, dep_version) in versioned_deps {
				let Some(dep_span) =
					find_json_object_field_value_span(contents, field_span.start, dep_name)?
						.filter(|span| json_span_is_string(contents, *span))
				else {
					continue;
				};
				replacements.push((dep_span, render_json_string(dep_version)?));
			}

			continue;
		}

		let dependency_version = field
			.rsplit_once('.')
			.and_then(|(_, name)| versioned_deps.get(name))
			.map(String::as_str);

		if let Some(version) = dependency_version.or(owner_version)
			&& json_span_is_string(contents, field_span)
		{
			replacements.push((field_span, render_json_string(version)?));
		}
	}

	apply_json_replacements(contents, replacements)
}

fn render_json_string(value: &str) -> MonochangeResult<String> {
	serde_json::to_string(value).map_err(|error| MonochangeError::Config(error.to_string()))
}

fn apply_json_replacements(
	contents: &str,
	mut replacements: Vec<(JsonSpan, String)>,
) -> MonochangeResult<String> {
	replacements.sort_by_key(|(span, _)| std::cmp::Reverse((span.start, span.end)));
	replacements.dedup();

	for ((right, _), (left, _)) in replacements.iter().zip(replacements.iter().skip(1)) {
		if left.end > right.start {
			return Err(MonochangeError::Config(
				"json edit ranges overlap or conflict".to_string(),
			));
		}
	}

	let mut updated = contents.to_string();

	for (span, replacement) in replacements {
		if span.start > span.end || span.end > updated.len() {
			return Err(MonochangeError::Config(
				"json edit range was out of bounds".to_string(),
			));
		}

		updated.replace_range(span.start..span.end, &replacement);
	}

	Ok(updated)
}

fn json_root_object_start(contents: &str) -> MonochangeResult<usize> {
	let start = skip_json_ws_and_comments(contents, 0);

	if contents.as_bytes().get(start) == Some(&b'{') {
		Ok(start)
	} else {
		Err(MonochangeError::Config(
			"expected JSON object at document root".to_string(),
		))
	}
}

fn find_json_path_value_span(
	contents: &str,
	root_start: usize,
	path: &str,
) -> MonochangeResult<Option<JsonSpan>> {
	let mut segments = path.split('.').filter(|segment| !segment.is_empty());
	let Some(first) = segments.next() else {
		return Ok(None);
	};
	let Some(mut span) = find_json_object_field_value_span(contents, root_start, first)? else {
		return Ok(None);
	};

	for segment in segments {
		if !json_span_is_object(contents, span) {
			return Ok(None);
		}

		let Some(next_span) = find_json_object_field_value_span(contents, span.start, segment)?
		else {
			return Ok(None);
		};
		span = next_span;
	}

	Ok(Some(span))
}

fn find_json_object_field_value_span(
	contents: &str,
	object_start: usize,
	key: &str,
) -> MonochangeResult<Option<JsonSpan>> {
	let bytes = contents.as_bytes();

	if bytes.get(object_start) != Some(&b'{') {
		return Err(MonochangeError::Config(
			"expected JSON object when locating field".to_string(),
		));
	}

	let mut cursor = object_start + 1;

	loop {
		cursor = skip_json_ws_and_comments(contents, cursor);

		match bytes.get(cursor) {
			Some(b'}') => return Ok(None),
			Some(b'"') => {}
			Some(_) => {
				return Err(MonochangeError::Config(
					"expected JSON object key".to_string(),
				));
			}
			None => {
				return Err(MonochangeError::Config(
					"unterminated JSON object".to_string(),
				));
			}
		}

		let (key_span, next) = parse_json_string_span(contents, cursor)?;
		let key_text = &contents[key_span.start..key_span.end];
		cursor = skip_json_ws_and_comments(contents, next);

		if bytes.get(cursor) != Some(&b':') {
			return Err(MonochangeError::Config(
				"expected `:` after JSON object key".to_string(),
			));
		}

		cursor = skip_json_ws_and_comments(contents, cursor + 1);
		let value_start = cursor;
		let value_end = skip_json_value(contents, value_start)?;

		if key_text == key {
			return Ok(Some(JsonSpan {
				start: value_start,
				end: value_end,
			}));
		}

		cursor = skip_json_ws_and_comments(contents, value_end);

		match bytes.get(cursor) {
			Some(b',') => {
				cursor += 1;
			}
			Some(b'}') => return Ok(None),
			Some(_) => {
				return Err(MonochangeError::Config(
					"expected `,` or `}` after JSON object value".to_string(),
				));
			}
			None => {
				return Err(MonochangeError::Config(
					"unterminated JSON object".to_string(),
				));
			}
		}
	}
}

fn skip_json_value(contents: &str, start: usize) -> MonochangeResult<usize> {
	let bytes = contents.as_bytes();
	let cursor = skip_json_ws_and_comments(contents, start);

	match bytes.get(cursor) {
		Some(b'"') => parse_json_string_span(contents, cursor).map(|(_, next)| next),
		Some(b'{') => skip_json_object(contents, cursor),
		Some(b'[') => skip_json_array(contents, cursor),
		Some(_) => Ok(skip_json_primitive(contents, cursor)),
		None => {
			Err(MonochangeError::Config(
				"unexpected end of JSON input".to_string(),
			))
		}
	}
}

fn skip_json_object(contents: &str, object_start: usize) -> MonochangeResult<usize> {
	let bytes = contents.as_bytes();
	let mut cursor = object_start + 1;

	loop {
		cursor = skip_json_ws_and_comments(contents, cursor);

		match bytes.get(cursor) {
			Some(b'}') => return Ok(cursor + 1),
			Some(b'"') => {}
			Some(_) => {
				return Err(MonochangeError::Config(
					"expected JSON object key".to_string(),
				));
			}
			None => {
				return Err(MonochangeError::Config(
					"unterminated JSON object".to_string(),
				));
			}
		}

		let (_, next) = parse_json_string_span(contents, cursor)?;
		cursor = skip_json_ws_and_comments(contents, next);

		if bytes.get(cursor) != Some(&b':') {
			return Err(MonochangeError::Config(
				"expected `:` after JSON object key".to_string(),
			));
		}

		cursor = skip_json_value(contents, cursor + 1)?;
		cursor = skip_json_ws_and_comments(contents, cursor);

		match bytes.get(cursor) {
			Some(b',') => {
				cursor += 1;
			}
			Some(b'}') => return Ok(cursor + 1),
			Some(_) => {
				return Err(MonochangeError::Config(
					"expected `,` or `}` after JSON object value".to_string(),
				));
			}
			None => {
				return Err(MonochangeError::Config(
					"unterminated JSON object".to_string(),
				));
			}
		}
	}
}

fn skip_json_array(contents: &str, array_start: usize) -> MonochangeResult<usize> {
	let bytes = contents.as_bytes();
	let mut cursor = array_start + 1;

	loop {
		cursor = skip_json_ws_and_comments(contents, cursor);

		match bytes.get(cursor) {
			Some(b']') => return Ok(cursor + 1),
			Some(_) => {
				cursor = skip_json_value(contents, cursor)?;
				cursor = skip_json_ws_and_comments(contents, cursor);
				match bytes.get(cursor) {
					Some(b',') => {
						cursor += 1;
					}
					Some(b']') => return Ok(cursor + 1),
					Some(_) => {
						return Err(MonochangeError::Config(
							"expected `,` or `]` after JSON array value".to_string(),
						));
					}
					None => {
						return Err(MonochangeError::Config(
							"unterminated JSON array".to_string(),
						));
					}
				}
			}
			None => {
				return Err(MonochangeError::Config(
					"unterminated JSON array".to_string(),
				));
			}
		}
	}
}

fn skip_json_primitive(contents: &str, start: usize) -> usize {
	let bytes = contents.as_bytes();
	let mut cursor = start;

	while let Some(&byte) = bytes.get(cursor) {
		if matches!(byte, b',' | b'}' | b']') || byte.is_ascii_whitespace() {
			break;
		}

		if byte == b'/' && matches!(bytes.get(cursor + 1), Some(b'/' | b'*')) {
			break;
		}

		cursor += 1;
	}

	cursor
}

fn parse_json_string_span(contents: &str, start: usize) -> MonochangeResult<(JsonSpan, usize)> {
	let bytes = contents.as_bytes();

	if bytes.get(start) != Some(&b'"') {
		return Err(MonochangeError::Config("expected JSON string".to_string()));
	}

	let mut cursor = start + 1;

	while let Some(&byte) = bytes.get(cursor) {
		if byte == b'\\' {
			// Escape sequence: verify there is a character after the backslash.
			let Some(&escape_char) = bytes.get(cursor + 1) else {
				return Err(MonochangeError::Config(
					"unterminated escape sequence in JSON string".to_string(),
				));
			};

			if escape_char == b'u' {
				// Unicode escape \uXXXX requires exactly 4 hex digits.
				for offset in 2..6 {
					match bytes.get(cursor + offset) {
						Some(b) if b.is_ascii_hexdigit() => {}
						Some(_) => {
							return Err(MonochangeError::Config(format!(
								"invalid unicode escape sequence in JSON string: expected hex digit at position {}",
								cursor + offset
							)));
						}
						None => {
							return Err(MonochangeError::Config(
								"incomplete unicode escape sequence in JSON string".to_string(),
							));
						}
					}
				}

				cursor += 6;
			} else {
				cursor += 2;
			}

			continue;
		}

		if byte == b'"' {
			return Ok((
				JsonSpan {
					start: start + 1,
					end: cursor,
				},
				cursor + 1,
			));
		}

		cursor += 1;
	}

	Err(MonochangeError::Config(
		"unterminated JSON string".to_string(),
	))
}

fn skip_json_ws_and_comments(contents: &str, start: usize) -> usize {
	let bytes = contents.as_bytes();
	let mut cursor = start;

	loop {
		while let Some(&byte) = bytes.get(cursor) {
			if !byte.is_ascii_whitespace() {
				break;
			}

			cursor += 1;
		}

		if bytes.get(cursor) == Some(&b'/') && bytes.get(cursor + 1) == Some(&b'/') {
			cursor += 2;

			while let Some(&byte) = bytes.get(cursor) {
				if byte == b'\n' {
					break;
				}

				cursor += 1;
			}

			continue;
		}

		if bytes.get(cursor) == Some(&b'/') && bytes.get(cursor + 1) == Some(&b'*') {
			cursor += 2;

			while bytes.get(cursor).is_some() {
				if bytes.get(cursor) == Some(&b'*') && bytes.get(cursor + 1) == Some(&b'/') {
					cursor += 2;
					break;
				}

				cursor += 1;
			}

			continue;
		}

		break;
	}

	cursor
}

fn json_span_is_string(contents: &str, span: JsonSpan) -> bool {
	contents.as_bytes().get(span.start) == Some(&b'"')
		&& span.end > span.start
		&& contents.as_bytes().get(span.end - 1) == Some(&b'"')
}

fn json_span_is_object(contents: &str, span: JsonSpan) -> bool {
	contents.as_bytes().get(span.start) == Some(&b'{')
		&& span.end > span.start
		&& contents.as_bytes().get(span.end - 1) == Some(&b'}')
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionedFileFormat {
	Json,
	Toml,
	Yaml,
	#[serde(alias = "yml")]
	Yml,
	Env,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingFieldBehavior {
	#[default]
	Ignore,
	Add,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct VersionedFileDefinition {
	pub path: String,
	#[serde(rename = "type", default)]
	pub ecosystem_type: Option<EcosystemType>,
	#[serde(default)]
	pub format: Option<VersionedFileFormat>,
	#[serde(default)]
	pub prefix: Option<String>,
	#[serde(default)]
	pub fields: Option<Vec<String>>,
	#[serde(default)]
	pub name: Option<String>,
	#[serde(default)]
	pub missing_field_behavior: MissingFieldBehavior,
	#[serde(default)]
	pub regex: Option<String>,
	/// Template rendered into this file's value instead of the plain version.
	///
	/// Supports the version template namespace, including declared values such
	/// as `{{ build }}`. With an explicit `format` and `fields`, the rendered
	/// value is written to those structured fields. Otherwise the first
	/// version-looking value in the file is replaced, and `regex` is not used.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub value_template: Option<String>,
}

impl VersionedFileDefinition {
	/// Return `true` when the definition uses raw regex replacement mode.
	#[must_use]
	pub fn uses_regex(&self) -> bool {
		self.regex.is_some()
	}

	/// Return `true` when the definition uses generic format mode.
	#[must_use]
	pub fn uses_format(&self) -> bool {
		self.format.is_some()
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum ChangelogDefinition {
	Disabled,
	PackageDefault,
	PathPattern(String),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChangelogFormat {
	#[default]
	Monochange,
	KeepAChangelog,
	Json,
	Text,
}

/// Built-in changelog stream used by existing and untyped changesets.
pub const DEFAULT_CHANGELOG_STREAM: &str = "default";
/// Identity assigned to existing package and group changelog configuration.
pub const DEFAULT_CHANGELOG_OUTPUT: &str = "default";

/// Describes one configured changelog stream.
///
/// Streams partition release-note content without coupling it to a renderer or
/// destination.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogStreamDefinition {
	/// Human-readable explanation of the stream's audience or scope.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
}

/// Controls whether a changelog output accumulates releases or represents only
/// the current release.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChangelogOutputMode {
	/// Insert each release at the top of an existing changelog.
	#[default]
	Append,
	/// Replace the destination with only the current release notes.
	Release,
}

/// One named destination that renders a configured changelog stream.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogOutputDefinition {
	/// Stream selected for this output.
	#[serde(default = "default_changelog_stream_name")]
	pub stream: String,
	/// Output path template. Supports `path`, `id`, and `version` variables.
	pub path: String,
	/// Renderer used for the output artifact.
	#[serde(default)]
	pub format: ChangelogFormat,
	/// Whether releases are appended or written as standalone artifacts.
	#[serde(default)]
	pub mode: ChangelogOutputMode,
	/// Configured package or group ids rendered by this output.
	pub targets: Vec<String>,
	/// Optional initial header for append-mode Markdown changelogs.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub initial_header: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogTarget {
	pub path: PathBuf,
	#[serde(default)]
	pub format: ChangelogFormat,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub initial_header: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNotesSection<Entry = String> {
	pub title: String,
	#[serde(default)]
	pub collapsed: bool,
	pub entries: Vec<Entry>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNotesDocument<Entry = String> {
	pub title: String,
	pub summary: Vec<String>,
	pub sections: Vec<ReleaseNotesSection<Entry>>,
}

/// A label with an optional destination used in release-note provenance.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNoteReference {
	pub label: String,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub url: Option<String>,
}

/// Structured source information for one release-note entry.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNoteProvenance {
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub source_path: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub changeset_path: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub change_owner: Option<ReleaseNoteReference>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub review_request: Option<ReleaseNoteReference>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub introduced_commit: Option<ReleaseNoteReference>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub last_updated_commit: Option<ReleaseNoteReference>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub related_issues: Vec<ReleaseNoteReference>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub closed_issues: Vec<ReleaseNoteReference>,
}

/// Layout selected for one release-note entry.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ReleaseNoteEntryStyle {
	/// Keep the outcome and a short explanation together in a list item.
	#[default]
	Compact,
	/// Give migrations and complex changes their own heading and paragraphs.
	Expanded,
}

/// One package affected by a release-note entry, with the bump it received.
///
/// One changeset can target several packages with different change types, so
/// an entry that merged those targets records each package's own bump rather
/// than a single severity for the whole entry.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNotePackage {
	pub name: String,
	pub bump: BumpSeverity,
}

impl ReleaseNotePackage {
	#[must_use]
	pub fn new(name: impl Into<String>, bump: BumpSeverity) -> Self {
		Self {
			name: name.into(),
			bump,
		}
	}

	/// The symbol representing this package's bump severity.
	///
	/// A reader can then tell which package was breaking and which was minor
	/// without reading the section it was demoted out of.
	#[must_use]
	pub fn symbol(&self) -> &'static str {
		release_note_bump_symbol(self.bump)
	}
}

/// The colored hexagon shown for each bump severity in package labels.
///
/// Breaking changes stay red, minor changes are orange, patches are green, and
/// entries without a version impact are uncolored.
#[must_use]
pub fn release_note_bump_symbol(bump: BumpSeverity) -> &'static str {
	match bump {
		BumpSeverity::Major => "🔴",
		BumpSeverity::Minor => "🟠",
		BumpSeverity::Patch => "🟢",
		BumpSeverity::None => "⚪",
	}
}

/// One release-note entry kept as data until its destination format is known.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNotesEntry {
	pub summary: String,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub details_markdown: Option<String>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub packages: Vec<ReleaseNotePackage>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub change_type: Option<String>,
	pub bump: BumpSeverity,
	pub stream: String,
	#[serde(default)]
	pub style: ReleaseNoteEntryStyle,
	#[serde(default, skip_serializing_if = "ReleaseNoteProvenance::is_empty")]
	pub provenance: ReleaseNoteProvenance,
}

impl ReleaseNoteProvenance {
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self == &Self::default()
	}
}

impl ReleaseNotesDocument<ReleaseNotesEntry> {
	/// Convert typed entries to the legacy Markdown-string document shape.
	///
	/// This supports adapters that have not migrated to structured entries yet.
	#[must_use]
	pub fn to_legacy_markdown(&self, style: &ChangelogStyle) -> ReleaseNotesDocument {
		ReleaseNotesDocument {
			title: self.title.clone(),
			summary: self.summary.clone(),
			sections: self
				.sections
				.iter()
				.map(|section| {
					ReleaseNotesSection {
						title: section.title.clone(),
						collapsed: section.collapsed,
						entries: section
							.entries
							.iter()
							.map(|entry| render_release_note_entry_markdown(entry, style))
							.collect(),
					}
				})
				.collect(),
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogSectionDef {
	/// Display heading for the section in rendered changelogs.
	pub heading: String,
	/// Description of when this section should appear.
	#[serde(default)]
	pub description: Option<String>,
	/// Ordering priority for changelog rendering. Lower values appear first.
	#[serde(default = "default_changelog_section_priority")]
	pub priority: i8,
}

fn default_changelog_section_priority() -> i8 {
	100
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogSectionThresholds {
	/// Collapse sections whose priority is greater than or equal to this value.
	#[serde(default = "default_changelog_collapse_threshold")]
	pub collapse: i8,
	/// Omit sections whose priority is strictly greater than this value.
	#[serde(default = "default_changelog_ignored_threshold")]
	pub ignored: i8,
}

fn default_changelog_collapse_threshold() -> i8 {
	i8::MAX
}

fn default_changelog_ignored_threshold() -> i8 {
	i8::MAX
}

impl Default for ChangelogSectionThresholds {
	fn default() -> Self {
		Self {
			collapse: default_changelog_collapse_threshold(),
			ignored: default_changelog_ignored_threshold(),
		}
	}
}

/// How to format section headings in rendered changelogs.
/// Note: Section headings are plain strings — include emoji directly in the `heading` field
/// of `ChangelogSectionDef` if desired (e.g. `"🚀 Added"`, `"🐛 Fixed"`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SectionSeparator {
	/// Insert a blank line between sections.
	#[default]
	BlankLine,
	/// Insert a thematic break (`---`) between sections.
	ThematicBreak,
	/// No separator between sections.
	None,
}

/// How to render multi-package labels in changelog entries.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PackageLabelStyle {
	/// Render labels as emphasized package names.
	Badge,
	/// Render labels inline with the entry.
	/// Single label: `- **my-pkg**: entry`
	/// Multiple labels: `**_pkg-a_, _pkg-b_**: entry`
	#[default]
	Inline,
	/// Omit package labels entirely.
	Omit,
}

/// How to render metadata lines (owner, review link, etc.) in changelog entries.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MetadataStyle {
	/// Render metadata as block-quote lines: `> _Owner:_ @user`
	Blockquote,
	/// Render metadata as plain lines: `_Owner:_ @user`
	Plain,
	/// Render metadata as an inline paragraph joined with ` · `.
	///
	/// When a review request (PR/MR) link is available, commit links are
	/// omitted since the PR already identifies the change. When no review
	/// request link exists, commit links are included.
	#[default]
	Inline,
	/// Omit metadata entirely.
	Omit,
}

/// How to render collapsed (low-priority) sections in changelogs.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CollapsedSectionStyle {
	/// Use HTML `<details>/<summary>` collapsible sections.
	#[default]
	Details,
	/// Render as regular `### heading` sections with no collapse.
	Plain,
}

/// Rendering style options for changelog output.
///
/// Controls visual formatting of changelogs: section separators, package labels,
/// metadata lines, and collapsed section rendering. These are purely presentation
/// concerns; data-level configuration (sections, types, thresholds) lives in
/// `ChangelogSettings`.
///
/// A `ChangelogStyle::rules()` method produces a human-readable description of
/// the active style, suitable for feeding to an AI agent when reformatting
/// existing changelogs.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct ChangelogStyle {
	#[serde(default)]
	pub section_separator: SectionSeparator,
	#[serde(default)]
	pub package_label_style: PackageLabelStyle,
	#[serde(default)]
	pub metadata_style: MetadataStyle,
	#[serde(default)]
	pub collapsed_section_style: CollapsedSectionStyle,
	/// Prefix each package label with a colored symbol for its bump severity.
	///
	/// 🔴 major, 🟠 minor, 🟢 patch, ⚪ none. Enabled by default so a reader can
	/// see which package was breaking when an entry merged several targets.
	#[serde(default = "default_package_bump_symbols")]
	pub package_bump_symbols: bool,
}

fn default_package_bump_symbols() -> bool {
	true
}

impl Default for ChangelogStyle {
	fn default() -> Self {
		Self {
			section_separator: SectionSeparator::default(),
			package_label_style: PackageLabelStyle::default(),
			metadata_style: MetadataStyle::default(),
			collapsed_section_style: CollapsedSectionStyle::default(),
			package_bump_symbols: default_package_bump_symbols(),
		}
	}
}

impl ChangelogStyle {
	/// Return this style with release notes-specific overrides applied.
	#[must_use]
	pub fn with_release_notes_overrides(&self, overrides: &ReleaseNotesStyleOverrides) -> Self {
		Self {
			section_separator: overrides
				.section_separator
				.unwrap_or(self.section_separator),
			package_label_style: overrides
				.package_label_style
				.unwrap_or(self.package_label_style),
			metadata_style: overrides.metadata_style.unwrap_or(self.metadata_style),
			collapsed_section_style: overrides
				.collapsed_section_style
				.unwrap_or(self.collapsed_section_style),
			package_bump_symbols: overrides
				.package_bump_symbols
				.unwrap_or(self.package_bump_symbols),
		}
	}

	/// Return a human-readable description of the active style rules.
	///
	/// The output is designed to be handed to an AI agent that rewrites
	/// changelogs to match this style.
	#[must_use]
	pub fn rules(&self) -> String {
		let separator_rule = match self.section_separator {
			SectionSeparator::BlankLine => "Separate sections with a single blank line.",
			SectionSeparator::ThematicBreak => "Separate sections with a thematic break (---).",
			SectionSeparator::None => "Do not add any separator between sections.",
		};

		let label_rule = match self.package_label_style {
			PackageLabelStyle::Badge => {
				"Render affected packages as a `_Packages:_` metadata line above the owner line, with emphasized package names."
			}
			PackageLabelStyle::Inline => {
				"Render affected packages as a `_Packages:_` metadata line above the owner line."
			}
			PackageLabelStyle::Omit => "Omit package labels from changelog entries.",
		};

		let metadata_rule = match self.metadata_style {
			MetadataStyle::Blockquote => {
				"Render metadata lines (owner, review link, commit links, issues) as block-quote lines prefixed with >."
			}
			MetadataStyle::Plain => {
				"Render metadata lines (owner, review link, commit links, issues) as plain text — no block-quote prefix."
			}
			MetadataStyle::Inline => {
				"Render metadata as a single inline paragraph joined with ' · '. When a review request (PR/MR) link is available, omit commit links since the PR already identifies the change. When no review request link exists, include commit links."
			}
			MetadataStyle::Omit => "Omit metadata lines entirely from changelog entries.",
		};

		let collapsed_rule = match self.collapsed_section_style {
			CollapsedSectionStyle::Details => {
				"Render collapsed (low-priority) sections inside HTML <details>/<summary> elements."
			}
			CollapsedSectionStyle::Plain => {
				"Render collapsed sections as regular ### headings, no HTML collapse."
			}
		};
		let symbol_rule = if self.package_bump_symbols {
			"Prefix each package label with a symbol for its bump severity: 🔴 major, 🟠 minor, 🟢 patch, ⚪ none."
		} else {
			"Render package labels without a bump severity symbol."
		};

		format!(
			"Changelog style rules:\n\
			 - {separator_rule}\n\
			 - {label_rule}\n\
			 - {metadata_rule}\n\
			 - {collapsed_rule}\n\
			 - {symbol_rule}"
		)
	}

	#[must_use]
	pub fn is_default(&self) -> bool {
		self == &Self::default()
	}
}

/// Release notes-specific style overrides.
///
/// Any unset field inherits from the base `ChangelogStyle` configured under
/// `[changelog.style]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct ReleaseNotesStyleOverrides {
	pub section_separator: Option<SectionSeparator>,
	pub package_label_style: Option<PackageLabelStyle>,
	pub metadata_style: Option<MetadataStyle>,
	pub collapsed_section_style: Option<CollapsedSectionStyle>,
	pub package_bump_symbols: Option<bool>,
}

impl ReleaseNotesStyleOverrides {
	#[must_use]
	pub fn resolve(&self, style: &ChangelogStyle) -> ChangelogStyle {
		style.with_release_notes_overrides(self)
	}

	#[must_use]
	pub fn is_default(&self) -> bool {
		self == &Self::default()
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogType {
	/// Semver bump severity implied by this changeset type.
	#[serde(default = "default_changelog_type_bump")]
	pub bump: BumpSeverity,
	/// Section key this type routes to (references a `[changelog.sections]` key).
	pub section: String,
	/// Human-readable description of when to use this type.
	#[serde(default)]
	pub description: Option<String>,
}

fn default_changelog_type_bump() -> BumpSeverity {
	BumpSeverity::None
}

/// Top-level `[changelog]` configuration combining templates, sections, and types.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangelogSettings {
	#[serde(default)]
	pub templates: Vec<String>,
	#[serde(default)]
	pub sections: BTreeMap<String, ChangelogSectionDef>,
	#[serde(default)]
	pub section_thresholds: ChangelogSectionThresholds,
	#[serde(default)]
	pub types: BTreeMap<String, ChangelogType>,
	/// Declared streams, including the built-in `default` stream.
	#[serde(default = "default_changelog_streams")]
	pub streams: BTreeMap<String, ChangelogStreamDefinition>,
	/// Stream routing keyed by configured changelog type.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub type_streams: BTreeMap<String, String>,
	/// Named stream render destinations.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub outputs: BTreeMap<String, ChangelogOutputDefinition>,
	#[serde(default)]
	pub style: ChangelogStyle,
	#[serde(default)]
	pub release_notes: ReleaseNotesStyleOverrides,
}

impl Default for ChangelogSettings {
	fn default() -> Self {
		Self::defaults()
	}
}

impl ChangelogSettings {
	/// Resolve a changeset type to its configured stream.
	///
	/// Untyped changes and types without an explicit route use `default`, which
	/// preserves existing changelog behavior.
	#[must_use]
	pub fn stream_for_type(&self, change_type: Option<&str>) -> &str {
		change_type
			.and_then(|change_type| self.type_streams.get(change_type))
			.map_or(DEFAULT_CHANGELOG_STREAM, String::as_str)
	}

	/// Return the built-in changelog configuration with default sections and types.
	#[must_use]
	pub fn defaults() -> Self {
		let mut sections = BTreeMap::new();
		sections.insert(
			"breaking".to_string(),
			ChangelogSectionDef {
				heading: "Breaking changes".to_string(),
				description: Some("API changes requiring migration".to_string()),
				priority: 10,
			},
		);
		sections.insert(
			"feat".to_string(),
			ChangelogSectionDef {
				heading: "Features".to_string(),
				description: Some("New features added".to_string()),
				priority: 20,
			},
		);
		sections.insert(
			"change".to_string(),
			ChangelogSectionDef {
				heading: "Changed".to_string(),
				description: Some("Changes to existing functionality".to_string()),
				priority: 25,
			},
		);
		sections.insert(
			"fix".to_string(),
			ChangelogSectionDef {
				heading: "Fixes".to_string(),
				description: Some("Bug fixes".to_string()),
				priority: 30,
			},
		);
		sections.insert(
			"test".to_string(),
			ChangelogSectionDef {
				heading: "Testing".to_string(),
				description: Some("Changes that only modify tests".to_string()),
				priority: 40,
			},
		);
		sections.insert(
			"refactor".to_string(),
			ChangelogSectionDef {
				heading: "Refactoring".to_string(),
				description: Some("Code refactoring without functional changes".to_string()),
				priority: 40,
			},
		);
		sections.insert(
			"docs".to_string(),
			ChangelogSectionDef {
				heading: "Documentation".to_string(),
				description: Some("Changes that only modify documentation".to_string()),
				priority: 40,
			},
		);

		sections.insert(
			"security".to_string(),
			ChangelogSectionDef {
				heading: "Security".to_string(),
				description: Some("Security-related changes".to_string()),
				priority: 40,
			},
		);
		sections.insert(
			"perf".to_string(),
			ChangelogSectionDef {
				heading: "Performance".to_string(),
				description: Some("Performance improvements".to_string()),
				priority: 40,
			},
		);
		sections.insert(
			"none".to_string(),
			ChangelogSectionDef {
				heading: "Other".to_string(),
				description: Some("No version bump".to_string()),
				priority: 50,
			},
		);

		let mut types = BTreeMap::new();
		types.insert(
			"breaking".to_string(),
			ChangelogType {
				bump: BumpSeverity::Major,
				section: "breaking".to_string(),
				description: Some("Breaking change with major bump".to_string()),
			},
		);
		types.insert(
			"major".to_string(),
			ChangelogType {
				bump: BumpSeverity::Major,
				section: "breaking".to_string(),
				description: Some("Major version bump".to_string()),
			},
		);
		types.insert(
			"feat".to_string(),
			ChangelogType {
				bump: BumpSeverity::Minor,
				section: "feat".to_string(),
				description: Some(String::new()),
			},
		);
		types.insert(
			"minor".to_string(),
			ChangelogType {
				bump: BumpSeverity::Minor,
				section: "feat".to_string(),
				description: Some("Minor version bump".to_string()),
			},
		);
		types.insert(
			"change".to_string(),
			ChangelogType {
				bump: BumpSeverity::Minor,
				section: "change".to_string(),
				description: Some(String::new()),
			},
		);
		types.insert(
			"fix".to_string(),
			ChangelogType {
				bump: BumpSeverity::Patch,
				section: "fix".to_string(),
				description: Some(String::new()),
			},
		);
		types.insert(
			"patch".to_string(),
			ChangelogType {
				bump: BumpSeverity::Patch,
				section: "fix".to_string(),
				description: Some("Patch version bump".to_string()),
			},
		);

		types.insert(
			"refactor".to_string(),
			ChangelogType {
				bump: BumpSeverity::Patch,
				section: "refactor".to_string(),
				description: Some(String::new()),
			},
		);
		types.insert(
			"test".to_string(),
			ChangelogType {
				bump: BumpSeverity::None,
				section: "test".to_string(),
				description: Some(String::new()),
			},
		);
		types.insert(
			"none".to_string(),
			ChangelogType {
				bump: BumpSeverity::None,
				section: "none".to_string(),
				description: Some("No version bump".to_string()),
			},
		);
		types.insert(
			"docs".to_string(),
			ChangelogType {
				bump: BumpSeverity::None,
				section: "docs".to_string(),
				description: Some(String::new()),
			},
		);
		types.insert(
			"security".to_string(),
			ChangelogType {
				bump: BumpSeverity::None,
				section: "security".to_string(),
				description: Some(String::new()),
			},
		);

		Self {
			templates: vec![
				"#### {{ summary }}\n\n{{ details }}\n\n{{ context }}".to_string(),
				"#### {{ summary }}\n\n{{ context }}".to_string(),
				"#### {{ summary }}\n\n{{ details }}".to_string(),
				"- {{ summary }}".to_string(),
			],
			sections,
			section_thresholds: ChangelogSectionThresholds::default(),
			types,
			streams: default_changelog_streams(),
			type_streams: BTreeMap::new(),
			outputs: BTreeMap::new(),
			style: ChangelogStyle::default(),
			release_notes: ReleaseNotesStyleOverrides::default(),
		}
	}
}

fn default_changelog_streams() -> BTreeMap<String, ChangelogStreamDefinition> {
	BTreeMap::from([(
		DEFAULT_CHANGELOG_STREAM.to_string(),
		ChangelogStreamDefinition::default(),
	)])
}

fn default_changelog_stream_name() -> String {
	DEFAULT_CHANGELOG_STREAM.to_string()
}

fn default_changelog_output_name() -> String {
	DEFAULT_CHANGELOG_OUTPUT.to_string()
}

/// Whether monochange's built-in publisher handles release publishing for a package.
///
/// - `Builtin` – monochange runs the ecosystem-specific publish command (e.g. `npm
///   publish`, `cargo publish`) during `PublishPackages`.
/// - `External` – the package is skipped during `PublishPackages`; your own CI or
///   scripts handle release publishing instead.
///
/// This setting does **not** affect placeholder publishing (`PlaceholderPublish`),
/// which processes all packages with `publish.enabled = true` regardless of mode.
/// Placeholder publishing is a bootstrap utility, not a release publishing step.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PublishMode {
	#[default]
	/// monochange runs the built-in publish command during release publishing.
	Builtin,
	/// The package is skipped during `PublishPackages`; external CI/scripts
	/// handle release publishing. Placeholder publishing is not affected.
	External,
}

impl PublishMode {
	/// Return the canonical serialized name for the publish mode.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Builtin => "builtin",
			Self::External => "external",
		}
	}
}

impl fmt::Display for PublishMode {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// How a release publish reaches its registry.
///
/// npm supports two publish flows:
/// - `Direct` – the publish command makes the version installable immediately.
/// - `Staged` – `npm stage publish` uploads the version to a staging queue and
///   a maintainer must approve it with 2FA before it becomes installable.
///
/// Staged publishing is currently npm-only; other ecosystems reject the
/// override at configuration load time. Placeholder publishing is never
/// staged because placeholders must register the package immediately.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PublishFlow {
	#[default]
	/// The publish command makes the version installable immediately.
	Direct,
	/// The version waits in the registry's staging queue for maintainer
	/// approval (npm staged publishing).
	Staged,
}

impl PublishFlow {
	/// Return the canonical serialized name for the publish flow.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Direct => "direct",
			Self::Staged => "staged",
		}
	}

	#[must_use]
	pub fn is_default(&self) -> bool {
		*self == Self::default()
	}
}

impl fmt::Display for PublishFlow {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RegistryKind {
	CratesIo,
	Npm,
	Jsr,
	PubDev,
	Pypi,
	GoProxy,
	#[serde(rename = "cocoapods_trunk")]
	CocoaPodsTrunk,
	MavenCentral,
}

impl RegistryKind {
	/// Return the canonical serialized name for the registry.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::CratesIo => "crates_io",
			Self::Npm => "npm",
			Self::Jsr => "jsr",
			Self::PubDev => "pub_dev",
			Self::Pypi => "pypi",
			Self::GoProxy => "go_proxy",
			Self::CocoaPodsTrunk => "cocoapods_trunk",
			Self::MavenCentral => "maven_central",
		}
	}
}

impl fmt::Display for RegistryKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PublishRegistry {
	Builtin(RegistryKind),
	Custom(String),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct PlaceholderSettings {
	#[serde(default)]
	pub readme: Option<String>,
	#[serde(default)]
	pub readme_file: Option<PathBuf>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct PublishRateLimitSettings {
	#[serde(default)]
	pub enforce: bool,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PublishTimeoutSettings {
	#[serde(default = "default_publish_timeout_seconds")]
	pub timeout_seconds: u64,
	#[serde(default = "default_publish_timeout_retries")]
	pub retries: u32,
}

impl Default for PublishTimeoutSettings {
	fn default() -> Self {
		Self {
			timeout_seconds: default_publish_timeout_seconds(),
			retries: default_publish_timeout_retries(),
		}
	}
}

impl PublishTimeoutSettings {
	#[must_use]
	pub fn is_default(&self) -> bool {
		self == &Self::default()
	}

	#[must_use]
	pub fn disabled(&self) -> bool {
		self.timeout_seconds == 0
	}
}

fn default_publish_timeout_seconds() -> u64 {
	300
}

fn default_publish_timeout_retries() -> u32 {
	2
}

/// How strictly trusted publishing is enforced for a package publish.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrustedPublishingMode {
	/// Publishing must run from a verifiable CI/OIDC identity; local/manual
	/// publishing fails before any registry mutation.
	#[default]
	Required,
	/// Use trusted publishing when a verifiable CI/OIDC identity is available
	/// and fall back to local/manual credentials otherwise. CI runs still
	/// verify the configured repository, workflow, and environment.
	Preferred,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct TrustedPublishingSettings {
	#[serde(default = "default_true")]
	pub enabled: bool,
	#[serde(default)]
	pub mode: TrustedPublishingMode,
	#[serde(default)]
	pub repository: Option<String>,
	#[serde(default)]
	pub workflow: Option<String>,
	#[serde(default)]
	pub environment: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct GitHubTrustContext {
	pub repository: String,
	pub workflow: String,
	pub environment: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct PublishAttestationSettings {
	#[serde(default)]
	pub require_registry_provenance: bool,
}

impl PublishAttestationSettings {
	#[must_use]
	pub fn is_default(&self) -> bool {
		self == &Self::default()
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct ReleaseAttestationSettings {
	#[serde(default)]
	pub require_github_artifact_attestations: bool,
}

impl ReleaseAttestationSettings {
	#[must_use]
	pub fn is_default(&self) -> bool {
		self == &Self::default()
	}
}

impl Default for TrustedPublishingSettings {
	fn default() -> Self {
		Self {
			enabled: true,
			mode: TrustedPublishingMode::Required,
			repository: None,
			workflow: None,
			environment: None,
		}
	}
}

#[allow(clippy::struct_excessive_bools)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PublishSettings {
	#[serde(default = "default_true")]
	pub enabled: bool,
	#[serde(default)]
	pub mode: PublishMode,
	#[serde(default)]
	pub registry: Option<PublishRegistry>,
	#[serde(default, skip_serializing_if = "PublishFlow::is_default")]
	pub flow: PublishFlow,
	#[serde(default)]
	pub trusted_publishing: TrustedPublishingSettings,
	#[serde(
		default,
		skip_serializing_if = "PublishAttestationSettings::is_default"
	)]
	pub attestations: PublishAttestationSettings,
	#[serde(default)]
	pub rate_limits: PublishRateLimitSettings,
	#[serde(default, skip_serializing_if = "PublishTimeoutSettings::is_default")]
	pub timeout: PublishTimeoutSettings,
	#[serde(default)]
	pub placeholder: PlaceholderSettings,
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub fail_on_duplicate: bool,
}

impl Default for PublishSettings {
	fn default() -> Self {
		Self {
			enabled: true,
			mode: PublishMode::default(),
			registry: None,
			flow: PublishFlow::default(),
			trusted_publishing: TrustedPublishingSettings::default(),
			attestations: PublishAttestationSettings::default(),
			rate_limits: PublishRateLimitSettings::default(),
			timeout: PublishTimeoutSettings::default(),
			placeholder: PlaceholderSettings::default(),
			fail_on_duplicate: false,
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct PackageDefinition {
	pub id: String,
	pub path: PathBuf,
	pub package_type: PackageType,
	pub changelog: Option<ChangelogTarget>,
	pub excluded_changelog_types: Vec<String>,
	/// How this package's changes propagate to dependent packages. When
	/// unset, `[defaults].parent_bump` applies.
	#[cfg_attr(feature = "schema", schemars(default))]
	pub bump_propagation: Option<BumpPropagation>,
	pub empty_update_message: Option<String>,
	#[serde(default)]
	pub release_title: Option<String>,
	#[serde(default)]
	pub changelog_version_title: Option<String>,
	pub versioned_files: Vec<VersionedFileDefinition>,
	#[serde(default)]
	pub ignore_ecosystem_versioned_files: bool,
	#[serde(default)]
	pub ignored_paths: Vec<String>,
	#[serde(default)]
	pub additional_paths: Vec<String>,
	pub tag: bool,
	pub release: bool,
	pub version_format: VersionFormat,
	/// Where the package's current release version is read from.
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(default))]
	pub version_source: VersionSource,
	/// Version used as the release baseline when `version_source = "tag"` and
	/// no matching release tag exists yet.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	#[cfg_attr(feature = "schema", schemars(skip))]
	pub initial_version: Option<Version>,
	/// Floating tag aliases moved to every non-prerelease release tag.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub floating_tags: Vec<FloatingTagFormat>,
	/// Cap for this package's classified release bump. Overrides the group's
	/// ceiling when the package declares one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub bump_ceiling: Option<BumpSeverity>,
	/// Whether the changeset policy enforces classified bumps for this package.
	/// Overrides the group's setting when the package declares one; `None` and
	/// `Some(true)` both enforce.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub classification_enforced: Option<bool>,
	/// CLI binary shipped by this package. Additive to `package_type`: the
	/// package keeps its ecosystem surface and gains a command-surface
	/// identity for change classification.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cli: Option<PackageCliDefinition>,
	/// Declared release values available as template variables by id.
	///
	/// Each id becomes `{{ <id> }}` in every version template that renders for
	/// this package.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub values: BTreeMap<String, ValueDefinition>,
	/// Version scheme used to render this package's display label.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub display_version: Option<String>,
	#[serde(default)]
	pub publish: PublishSettings,
	/// Optional per-package prerelease configuration override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub prerelease: Option<PrereleaseOverride>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub enum GroupChangelogInclude {
	#[default]
	All,
	GroupOnly,
	Selected(BTreeSet<String>),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct GroupDefinition {
	pub id: String,
	pub packages: Vec<String>,
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub package_max_bumps: BTreeMap<String, BumpSeverity>,
	/// How this group's changes propagate to dependents of its members.
	/// Overrides member declarations.
	#[cfg_attr(feature = "schema", schemars(default))]
	pub bump_propagation: Option<BumpPropagation>,
	pub changelog: Option<ChangelogTarget>,
	#[serde(default)]
	pub changelog_include: GroupChangelogInclude,
	pub excluded_changelog_types: Vec<String>,
	pub empty_update_message: Option<String>,
	#[serde(default)]
	pub release_title: Option<String>,
	#[serde(default)]
	pub changelog_version_title: Option<String>,
	pub versioned_files: Vec<VersionedFileDefinition>,
	pub tag: bool,
	pub release: bool,
	pub version_format: VersionFormat,
	/// Where member packages read their current release version from.
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(default))]
	pub version_source: VersionSource,
	/// Version used as the release baseline when `version_source = "tag"` and
	/// no matching release tag exists yet.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	#[cfg_attr(feature = "schema", schemars(skip))]
	pub initial_version: Option<Version>,
	/// Floating tag aliases moved to every non-prerelease release tag.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub floating_tags: Vec<FloatingTagFormat>,
	/// Cap for the group's classified release bump. Members that declare their
	/// own ceiling override it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub bump_ceiling: Option<BumpSeverity>,
	/// Whether the changeset policy enforces classified bumps for members that
	/// do not declare `classification_enforced` themselves.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub classification_enforced: Option<bool>,
	/// Optional per-group prerelease configuration override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub prerelease: Option<PrereleaseOverride>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceDefaults {
	pub parent_bump: BumpSeverity,
	/// The workspace-wide bump propagation policy for packages and groups
	/// without a declaration of their own. Precedence (most specific first):
	/// package, group, defaults, legacy `parent_bump` floor. When unset, the
	/// legacy `parent_bump` floor applies.
	#[cfg_attr(feature = "schema", schemars(default))]
	pub bump_propagation: Option<BumpPropagation>,
	#[serde(default)]
	pub include_private: bool,
	pub warn_on_group_mismatch: bool,
	pub strict_version_conflicts: bool,
	pub package_type: Option<PackageType>,
	/// Default version source for packages and groups that do not specify one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub version_source: Option<VersionSource>,
	pub changelog: Option<ChangelogDefinition>,
	pub changelog_format: ChangelogFormat,
	pub empty_update_message: Option<String>,
	pub release_title: Option<String>,
	pub changelog_version_title: Option<String>,
}

impl Default for WorkspaceDefaults {
	fn default() -> Self {
		Self {
			bump_propagation: None,
			parent_bump: BumpSeverity::Patch,
			include_private: false,
			warn_on_group_mismatch: true,
			strict_version_conflicts: false,
			package_type: None,
			version_source: None,
			changelog: None,
			changelog_format: ChangelogFormat::Monochange,
			empty_update_message: None,
			release_title: None,
			changelog_version_title: None,
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct EcosystemSettings {
	#[serde(default)]
	pub enabled: Option<bool>,
	#[serde(default)]
	pub roots: Vec<String>,
	#[serde(default)]
	pub exclude: Vec<String>,
	#[serde(default)]
	pub dependency_version_prefix: Option<String>,
	#[serde(default)]
	pub versioned_files: Vec<VersionedFileDefinition>,
	#[serde(default)]
	pub lockfile_commands: Vec<LockfileCommandDefinition>,
	#[serde(default)]
	pub publish: PublishSettings,
	#[serde(default)]
	pub publish_order: PublishOrderSettings,
	#[serde(default)]
	#[serde(skip_serializing_if = "Option::is_none")]
	pub auto_discover: Option<AutoDiscoverSettings>,
	/// Opt-in Rust compatibility matrix. Used only by the Cargo ecosystem.
	#[serde(default, skip_serializing_if = "cargo_semver_checks_is_default")]
	pub semver_checks: CargoSemverChecksSettings,
}

fn cargo_semver_checks_is_default(settings: &CargoSemverChecksSettings) -> bool {
	settings == &CargoSemverChecksSettings::default()
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct AutoDiscoverPackageDefaults {
	#[serde(default)]
	#[serde(skip_serializing_if = "Option::is_none")]
	pub tag: Option<bool>,
	#[serde(default)]
	#[serde(skip_serializing_if = "Option::is_none")]
	pub release: Option<bool>,
	#[serde(default)]
	#[serde(skip_serializing_if = "Option::is_none")]
	pub version_format: Option<VersionFormat>,
}

#[must_use]
pub fn default_auto_discover_id() -> String {
	"{{ name }}".to_string()
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct AutoDiscoverSettings {
	#[serde(default)]
	pub include: Vec<String>,
	#[serde(default)]
	pub exclude: Vec<String>,
	#[serde(default = "default_auto_discover_id")]
	pub id: String,
	#[serde(default)]
	pub defaults: AutoDiscoverPackageDefaults,
}

/// A package discovered through auto-discovery.
///
/// Contains the bare minimum information needed to register a package
/// found by scanning the filesystem for ecosystem manifest files.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct DiscoveredPackage {
	/// The package identifier, derived from the auto-discover `id` template.
	pub id: String,
	/// The path to the package directory, relative to the workspace root.
	pub path: PathBuf,
	/// The ecosystem type inferred from the manifest file found.
	pub ecosystem_type: EcosystemType,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct PublishOrderSettings {
	#[serde(default)]
	pub dependency_fields: Option<Vec<String>>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LockfileCommandDefinition {
	pub command: String,
	#[serde(default)]
	pub cwd: Option<PathBuf>,
	#[serde(default)]
	pub shell: ShellConfig,
}

/// Registration of a CLI binary shipped by a package. The package keeps its
/// ecosystem type and public-API surface; `cli` adds a command-surface
/// identity that change classification can reason about.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PackageCliDefinition {
	/// Binary name as users invoke it. Also names the committed baseline file
	/// under `.monochange/cli-snapshots/`.
	pub name: String,
	/// Command that prints a normalized command-surface snapshot JSON document
	/// on stdout.
	pub snapshot: CliSnapshotCommandDefinition,
}

/// How a package CLI's surface snapshot is captured.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CliSnapshotCommandDefinition {
	pub command: String,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cwd: Option<PathBuf>,
	#[serde(default)]
	pub shell: ShellConfig,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LockfileCommandExecution {
	pub command: String,
	pub cwd: PathBuf,
	pub shell: ShellConfig,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliInputKind {
	String,
	StringList,
	Path,
	Choice,
	Boolean,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CliInputDefinition {
	pub name: String,
	#[serde(rename = "type")]
	pub kind: CliInputKind,
	#[serde(default)]
	pub help_text: Option<String>,
	#[serde(default)]
	pub required: bool,

	#[serde(default, deserialize_with = "deserialize_cli_input_default")]
	#[cfg_attr(feature = "schema", schemars(with = "Option<CliInputDefault>"))]
	pub default: Option<String>,
	#[serde(default)]
	pub choices: Vec<String>,
	#[serde(default)]
	pub short: Option<char>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CliInputDefault {
	String(String),
	Boolean(bool),
	Integer(i64),
	Number(f64),
}

fn deserialize_cli_input_default<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
	D: serde::Deserializer<'de>,
{
	let value = Option::<CliInputDefault>::deserialize(deserializer)?;
	Ok(value.map(|value| {
		match value {
			CliInputDefault::String(value) => value,
			CliInputDefault::Boolean(value) => value.to_string(),
			CliInputDefault::Integer(value) => value.to_string(),
			CliInputDefault::Number(value) => value.to_string(),
		}
	}))
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CliStepInputValue {
	#[serde(skip)]
	Inherited,
	String(String),
	Boolean(bool),
	List(Vec<String>),
}

#[cfg(feature = "schema")]
#[allow(dead_code)]
#[derive(schemars::JsonSchema, Serialize, Deserialize)]
#[serde(untagged)]
enum CliStepInputOverrideValueSchema {
	String(String),
	Boolean(bool),
	Number(f64),
	List(Vec<String>),
}

#[cfg(feature = "schema")]
#[allow(dead_code)]
#[derive(schemars::JsonSchema, Serialize, Deserialize)]
#[serde(untagged)]
enum CliStepInputsSchema {
	Overrides(BTreeMap<String, CliStepInputOverrideValueSchema>),
	Inherited(Vec<String>),
}

fn serialize_cli_step_inputs<S>(
	inputs: &BTreeMap<String, CliStepInputValue>,
	serializer: S,
) -> Result<S::Ok, S::Error>
where
	S: serde::Serializer,
{
	if inputs
		.values()
		.all(|value| matches!(value, CliStepInputValue::Inherited))
	{
		return inputs.keys().collect::<Vec<_>>().serialize(serializer);
	}

	#[derive(Serialize)]
	#[serde(untagged)]
	enum SerializableCliStepInputValue {
		String(String),
		Boolean(bool),
		List(Vec<String>),
	}

	let serialized_inputs = inputs
		.iter()
		.map(|(name, value)| {
			let value = match value {
				CliStepInputValue::Inherited => {
					SerializableCliStepInputValue::String(format!("{{{{ inputs.{name} }}}}"))
				}
				CliStepInputValue::String(value) => {
					SerializableCliStepInputValue::String(value.clone())
				}
				CliStepInputValue::Boolean(value) => SerializableCliStepInputValue::Boolean(*value),
				CliStepInputValue::List(value) => {
					SerializableCliStepInputValue::List(value.clone())
				}
			};

			(name, value)
		})
		.collect::<BTreeMap<_, _>>();
	serialized_inputs.serialize(serializer)
}

fn deserialize_cli_step_inputs<'de, D>(
	deserializer: D,
) -> Result<BTreeMap<String, CliStepInputValue>, D::Error>
where
	D: serde::Deserializer<'de>,
{
	#[derive(Deserialize)]
	#[serde(untagged)]
	enum RawInputs {
		Overrides(BTreeMap<String, RawCliStepInputValue>),
		Inherited(Vec<String>),
	}

	match RawInputs::deserialize(deserializer)? {
		RawInputs::Overrides(overrides) => {
			Ok(overrides
				.into_iter()
				.map(|(name, value)| (name, coerce_raw_cli_step_input_value(value)))
				.collect())
		}
		RawInputs::Inherited(names) => {
			Ok(names
				.into_iter()
				.map(|name| (name, CliStepInputValue::Inherited))
				.collect())
		}
	}
}

/// The literal shapes accepted for CLI step input overrides in `monochange.toml`.
///
/// TOML authors can write strings, booleans, and numbers. Booleans stay native
/// through parsing and are stringified when the step runs; numbers are coerced
/// to their string form immediately (`2.5` becomes `"2.5"`) so downstream input
/// handling keeps operating on strings.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawCliStepInputValue {
	String(String),
	Boolean(bool),
	Integer(i64),
	Float(f64),
	List(Vec<String>),
}

fn coerce_raw_cli_step_input_value(value: RawCliStepInputValue) -> CliStepInputValue {
	match value {
		RawCliStepInputValue::String(value) => CliStepInputValue::String(value),
		RawCliStepInputValue::Boolean(value) => CliStepInputValue::Boolean(value),
		RawCliStepInputValue::Integer(value) => CliStepInputValue::String(value.to_string()),
		RawCliStepInputValue::Float(value) => CliStepInputValue::String(value.to_string()),
		RawCliStepInputValue::List(values) => CliStepInputValue::List(values),
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandVariable {
	Version,
	GroupVersion,
	ReleasedPackages,
	ChangedFiles,
	Changesets,
}

/// Shell configuration for `Command` steps.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Default)]
pub enum ShellConfig {
	#[default]
	None,
	Default,
	Custom(String),
}

impl ShellConfig {
	/// Return the shell binary used to execute a `Command` step, if any.
	#[must_use]
	pub fn shell_binary(&self) -> Option<&str> {
		match self {
			Self::None => None,
			Self::Default => Some("sh"),
			Self::Custom(shell) => Some(shell),
		}
	}
}

impl Serialize for ShellConfig {
	fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		match self {
			Self::None => serializer.serialize_bool(false),
			Self::Default => serializer.serialize_bool(true),
			Self::Custom(shell) => serializer.serialize_str(shell),
		}
	}
}

impl<'de> Deserialize<'de> for ShellConfig {
	fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		use serde::de;

		struct ShellConfigVisitor;

		impl de::Visitor<'_> for ShellConfigVisitor {
			type Value = ShellConfig;

			fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
				formatter.write_str("a boolean or a shell name string")
			}

			fn visit_bool<E: de::Error>(self, value: bool) -> Result<ShellConfig, E> {
				Ok(if value {
					ShellConfig::Default
				} else {
					ShellConfig::None
				})
			}

			fn visit_str<E: de::Error>(self, value: &str) -> Result<ShellConfig, E> {
				if value.is_empty() {
					return Err(de::Error::invalid_value(
						de::Unexpected::Str(value),
						&"a non-empty shell name",
					));
				}

				Ok(ShellConfig::Custom(value.to_string()))
			}

			fn visit_string<E: de::Error>(self, value: String) -> Result<ShellConfig, E> {
				self.visit_str(&value)
			}
		}

		deserializer.deserialize_any(ShellConfigVisitor)
	}
}

/// Built-in execution units for `[[cli.<command>.steps]]`.
///
/// `monochange` runs steps in order and lets later steps consume state created by
/// earlier ones. Use standalone steps such as `Validate`, `Discover`,
/// `AffectedPackages`, `DiagnoseChangesets`, and `RetargetRelease` when you want
/// inspection or repair. Use `PrepareRelease` when later steps need structured
/// release state.
///
/// See the CLI step reference in the book for full workflow guidance.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
#[non_exhaustive]
pub enum CliStepDefinition {
	/// Expose the resolved `monochange` configuration and workspace root.
	Config {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Validate `monochange` configuration and changesets.
	Validate {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Discover packages across supported ecosystems and render the result.
	Discover {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Display planned package and group versions without mutating release files.
	DisplayVersions {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Create a `.changeset/*.md` file from typed CLI inputs or interactive
	/// prompts.
	CreateChangeFile {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(default)]
		show_progress: Option<bool>,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Prepare a release and expose structured `release.*` context to later
	/// steps.
	PrepareRelease {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
		/// When true, do not error when there are no pending changesets.
		/// Instead, succeed with zero changesets, allowing downstream steps
		/// to check `number_of_changesets` in their `when` conditions.
		#[serde(default)]
		allow_empty_changesets: bool,
	},
	/// Create a local release commit with an embedded durable `ReleaseRecord`.
	///
	/// Requires a previous `PrepareRelease` step.
	CommitRelease {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(default)]
		no_verify: bool,
		#[serde(default)]
		update_release_json: bool,
		#[serde(default)]
		stage_all: bool,
		/// Backend that writes the release commit. Defaults to `local`; hosted
		/// sends the prepared files to the monochange app so the monochange
		/// GitHub App creates a verified commit that triggers workflows.
		#[serde(default)]
		commit_backend: ReleaseBackend,
		/// Authentication the hosted backend uses to reach the monochange app.
		#[serde(default)]
		hosted_auth: HostedCommitAuth,
		/// Base URL of the hosted monochange app. Defaults to `https://monochange.dev`.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		hosted_url: Option<String>,
		/// Audience for the GitHub Actions OIDC token. Defaults to the hosted
		/// URL host, e.g. `monochange.dev`.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		oidc_audience: Option<String>,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Verify a commit is reachable from one of the configured release branches.
	VerifyReleaseBranch {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Publish hosted releases from a prepared `monochange` release.
	///
	/// Requires a previous `PrepareRelease` step and `[source]`
	/// configuration.
	PublishRelease {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Publish placeholder package versions for missing registry packages.
	PlaceholderPublish {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Publish package versions from durable monochange release state.
	///
	/// Reads a prepared release artifact, or the release record at a git ref
	/// (default `HEAD`) when no prepared release is available. The ref selects
	/// release metadata only and does not check out source; a real publish with
	/// an explicit ref fails closed unless the current checkout matches it.
	PublishPackages {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Plan package-registry rate-limit windows for publish operations.
	PlanPublishRateLimits {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Open or update a hosted release request from prepared release state.
	///
	/// Requires a previous `PrepareRelease` step and `[source]`
	/// configuration.
	OpenReleaseRequest {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(default)]
		no_verify: bool,
		#[serde(default)]
		stage_all: bool,
		/// Backend that publishes the release request. Defaults to `local`;
		/// hosted asks the monochange app to open the pull request through the
		/// monochange GitHub App installation so the pull request, its
		/// comments, and its checks run under the bot identity.
		#[serde(default)]
		backend: ReleaseBackend,
		/// Authentication the hosted backend uses to reach the monochange app.
		#[serde(default)]
		hosted_auth: HostedCommitAuth,
		/// Base URL of the hosted monochange app. Defaults to `https://monochange.dev`.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		hosted_url: Option<String>,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Comment on linked released issues after a prepared release.
	///
	/// Requires a previous `PrepareRelease` step and expects
	/// `[source].provider = "github"`.
	CommentReleasedIssues {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Evaluate affected packages and changeset coverage for changed files.
	///
	/// Standalone CI-oriented step.
	AffectedPackages {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Inspect parsed changeset data, provenance, and linked metadata.
	DiagnoseChangesets {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Inspect the monochange release record associated with a tag or commit.
	ReleaseRecord {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Check package registry publishing readiness without publishing packages.
	PublishReadiness {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Create and push release tags from the monochange release record on a commit.
	TagRelease {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Repair a recent release by retargeting its stored release tag set.
	///
	/// This step is independent from `PrepareRelease` and exposes structured
	/// `retarget.*` state to later commands.
	RetargetRelease {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Replay published release bookkeeping from one or more release tags onto the base branch.
	SyncRelease {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Open or update the coalesced post-release sync pull request targeting the base branch.
	OpenSyncRequest {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(default)]
		no_verify: bool,
		#[serde(default)]
		stage_all: bool,
		#[serde(default)]
		backend: ReleaseBackend,
		#[serde(default)]
		hosted_auth: HostedCommitAuth,
		#[serde(default, skip_serializing_if = "Option::is_none")]
		hosted_url: Option<String>,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
	/// Run an arbitrary command with `monochange` template context.
	///
	/// Use this to bridge built-in `monochange` state into external tooling.
	Command {
		#[serde(default)]
		name: Option<String>,
		#[serde(default)]
		when: Option<String>,
		#[serde(default)]
		always_run: bool,
		#[serde(default)]
		show_progress: Option<bool>,
		command: String,
		#[serde(default)]
		dry_run_command: Option<String>,
		#[serde(default)]
		shell: ShellConfig,
		#[serde(default)]
		id: Option<String>,
		#[serde(default)]
		variables: Option<BTreeMap<String, CommandVariable>>,
		#[serde(
			default,
			deserialize_with = "deserialize_cli_step_inputs",
			serialize_with = "serialize_cli_step_inputs"
		)]
		#[cfg_attr(feature = "schema", schemars(with = "CliStepInputsSchema"))]
		inputs: BTreeMap<String, CliStepInputValue>,
	},
}

impl CliStepDefinition {
	/// Return the step-local input overrides configured for this step.
	#[must_use]
	pub fn inputs(&self) -> &BTreeMap<String, CliStepInputValue> {
		match self {
			Self::Config { inputs, .. }
			| Self::Validate { inputs, .. }
			| Self::Discover { inputs, .. }
			| Self::DisplayVersions { inputs, .. }
			| Self::CreateChangeFile { inputs, .. }
			| Self::PrepareRelease { inputs, .. }
			| Self::CommitRelease { inputs, .. }
			| Self::VerifyReleaseBranch { inputs, .. }
			| Self::PublishRelease { inputs, .. }
			| Self::PlaceholderPublish { inputs, .. }
			| Self::PublishPackages { inputs, .. }
			| Self::PlanPublishRateLimits { inputs, .. }
			| Self::OpenReleaseRequest { inputs, .. }
			| Self::CommentReleasedIssues { inputs, .. }
			| Self::AffectedPackages { inputs, .. }
			| Self::DiagnoseChangesets { inputs, .. }
			| Self::ReleaseRecord { inputs, .. }
			| Self::PublishReadiness { inputs, .. }
			| Self::TagRelease { inputs, .. }
			| Self::RetargetRelease { inputs, .. }
			| Self::SyncRelease { inputs, .. }
			| Self::OpenSyncRequest { inputs, .. }
			| Self::Command { inputs, .. } => inputs,
		}
	}

	/// Return a copy of this step that explicitly inherits every supported
	/// command input for the step kind.
	#[must_use]
	pub fn with_inherited_step_inputs(mut self) -> Self {
		let inherited = self
			.step_inputs_schema()
			.into_iter()
			.map(|input| (input.name, CliStepInputValue::Inherited))
			.collect();

		match &mut self {
			Self::Config { inputs, .. }
			| Self::Validate { inputs, .. }
			| Self::Discover { inputs, .. }
			| Self::DisplayVersions { inputs, .. }
			| Self::CreateChangeFile { inputs, .. }
			| Self::PrepareRelease { inputs, .. }
			| Self::CommitRelease { inputs, .. }
			| Self::VerifyReleaseBranch { inputs, .. }
			| Self::PublishRelease { inputs, .. }
			| Self::PlaceholderPublish { inputs, .. }
			| Self::PublishPackages { inputs, .. }
			| Self::PlanPublishRateLimits { inputs, .. }
			| Self::OpenReleaseRequest { inputs, .. }
			| Self::CommentReleasedIssues { inputs, .. }
			| Self::AffectedPackages { inputs, .. }
			| Self::DiagnoseChangesets { inputs, .. }
			| Self::ReleaseRecord { inputs, .. }
			| Self::PublishReadiness { inputs, .. }
			| Self::TagRelease { inputs, .. }
			| Self::RetargetRelease { inputs, .. }
			| Self::SyncRelease { inputs, .. }
			| Self::OpenSyncRequest { inputs, .. }
			| Self::Command { inputs, .. } => *inputs = inherited,
		}

		self
	}

	/// Return the optional configured display name for this step.
	#[must_use]
	pub fn name(&self) -> Option<&str> {
		match self {
			Self::Config { name, .. }
			| Self::Validate { name, .. }
			| Self::Discover { name, .. }
			| Self::DisplayVersions { name, .. }
			| Self::CreateChangeFile { name, .. }
			| Self::PrepareRelease { name, .. }
			| Self::CommitRelease { name, .. }
			| Self::VerifyReleaseBranch { name, .. }
			| Self::PublishRelease { name, .. }
			| Self::PlaceholderPublish { name, .. }
			| Self::PublishPackages { name, .. }
			| Self::PlanPublishRateLimits { name, .. }
			| Self::OpenReleaseRequest { name, .. }
			| Self::CommentReleasedIssues { name, .. }
			| Self::AffectedPackages { name, .. }
			| Self::DiagnoseChangesets { name, .. }
			| Self::ReleaseRecord { name, .. }
			| Self::PublishReadiness { name, .. }
			| Self::TagRelease { name, .. }
			| Self::RetargetRelease { name, .. }
			| Self::SyncRelease { name, .. }
			| Self::OpenSyncRequest { name, .. }
			| Self::Command { name, .. } => name.as_deref(),
		}
	}

	/// Return the label shown in human-readable progress output.
	#[must_use]
	pub fn display_name(&self) -> &str {
		self.name().unwrap_or(self.kind_name())
	}

	/// Return the optional `when` condition for this step.
	#[must_use]
	pub fn when(&self) -> Option<&str> {
		match self {
			Self::Config { when, .. }
			| Self::Validate { when, .. }
			| Self::Discover { when, .. }
			| Self::DisplayVersions { when, .. }
			| Self::CreateChangeFile { when, .. }
			| Self::PrepareRelease { when, .. }
			| Self::CommitRelease { when, .. }
			| Self::VerifyReleaseBranch { when, .. }
			| Self::PublishRelease { when, .. }
			| Self::PlaceholderPublish { when, .. }
			| Self::PublishPackages { when, .. }
			| Self::PlanPublishRateLimits { when, .. }
			| Self::OpenReleaseRequest { when, .. }
			| Self::CommentReleasedIssues { when, .. }
			| Self::AffectedPackages { when, .. }
			| Self::DiagnoseChangesets { when, .. }
			| Self::ReleaseRecord { when, .. }
			| Self::PublishReadiness { when, .. }
			| Self::TagRelease { when, .. }
			| Self::RetargetRelease { when, .. }
			| Self::SyncRelease { when, .. }
			| Self::OpenSyncRequest { when, .. }
			| Self::Command { when, .. } => when.as_deref(),
		}
	}

	/// Return whether this step should always execute even when earlier
	/// steps fail.
	#[must_use]
	pub fn always_run(&self) -> bool {
		match self {
			Self::Config { always_run, .. }
			| Self::Validate { always_run, .. }
			| Self::Discover { always_run, .. }
			| Self::DisplayVersions { always_run, .. }
			| Self::CreateChangeFile { always_run, .. }
			| Self::PrepareRelease { always_run, .. }
			| Self::CommitRelease { always_run, .. }
			| Self::VerifyReleaseBranch { always_run, .. }
			| Self::PublishRelease { always_run, .. }
			| Self::PlaceholderPublish { always_run, .. }
			| Self::PublishPackages { always_run, .. }
			| Self::PlanPublishRateLimits { always_run, .. }
			| Self::OpenReleaseRequest { always_run, .. }
			| Self::CommentReleasedIssues { always_run, .. }
			| Self::AffectedPackages { always_run, .. }
			| Self::DiagnoseChangesets { always_run, .. }
			| Self::ReleaseRecord { always_run, .. }
			| Self::PublishReadiness { always_run, .. }
			| Self::TagRelease { always_run, .. }
			| Self::RetargetRelease { always_run, .. }
			| Self::SyncRelease { always_run, .. }
			| Self::OpenSyncRequest { always_run, .. }
			| Self::Command { always_run, .. } => *always_run,
		}
	}

	/// Return whether progress output is explicitly enabled or disabled.
	#[must_use]
	pub fn show_progress(&self) -> Option<bool> {
		match self {
			Self::CreateChangeFile { show_progress, .. } | Self::Command { show_progress, .. } => {
				*show_progress
			}
			_ => None,
		}
	}

	/// Return the built-in step kind name.
	#[must_use]
	pub fn kind_name(&self) -> &'static str {
		match self {
			Self::Config { .. } => "Config",
			Self::Validate { .. } => "Validate",
			Self::Discover { .. } => "Discover",
			Self::DisplayVersions { .. } => "DisplayVersions",
			Self::CreateChangeFile { .. } => "CreateChangeFile",
			Self::PrepareRelease { .. } => "PrepareRelease",
			Self::CommitRelease { .. } => "CommitRelease",
			Self::VerifyReleaseBranch { .. } => "VerifyReleaseBranch",
			Self::PublishRelease { .. } => "PublishRelease",
			Self::PlaceholderPublish { .. } => "PlaceholderPublish",
			Self::PublishPackages { .. } => "PublishPackages",
			Self::PlanPublishRateLimits { .. } => "PlanPublishRateLimits",
			Self::OpenReleaseRequest { .. } => "OpenReleaseRequest",
			Self::CommentReleasedIssues { .. } => "CommentReleasedIssues",
			Self::AffectedPackages { .. } => "AffectedPackages",
			Self::DiagnoseChangesets { .. } => "DiagnoseChangesets",
			Self::ReleaseRecord { .. } => "ReleaseRecord",
			Self::PublishReadiness { .. } => "PublishReadiness",
			Self::TagRelease { .. } => "TagRelease",
			Self::RetargetRelease { .. } => "RetargetRelease",
			Self::SyncRelease { .. } => "SyncRelease",
			Self::OpenSyncRequest { .. } => "OpenSyncRequest",
			Self::Command { .. } => "Command",
		}
	}

	/// Returns the set of input names that this step kind recognises.
	///
	/// `Command` steps accept any input (returns `None`).
	/// All built-in step kinds return `Some(…)` with the exhaustive set of
	/// input names they consume at runtime.
	#[must_use]
	pub fn valid_input_names(&self) -> Option<&'static [&'static str]> {
		match self {
			Self::Validate { .. } => Some(&[]),
			Self::CommitRelease { .. } => {
				Some(&[
					"format",
					"no_verify",
					"update_release_json",
					"stage_all",
					"commit_backend",
					"hosted_auth",
					"hosted_url",
					"oidc_audience",
					"from",
					"refresh",
					"pull_request",
					"cohort",
				])
			}
			Self::VerifyReleaseBranch { .. } => Some(&["from"]),
			Self::Config { .. } | Self::Discover { .. } | Self::DisplayVersions { .. } => {
				Some(&["format"])
			}
			Self::PrepareRelease { .. } => {
				Some(&[
					"format",
					"write_empty_release_record",
					"release_json",
					"from",
					"refresh",
					"pull_request",
					"cohort",
				])
			}
			Self::CommentReleasedIssues { .. } => {
				Some(&["format", "from-ref", "auto-close-issues"])
			}
			Self::PublishRelease { .. } => Some(&["format", "from-ref", "draft"]),
			Self::OpenReleaseRequest { .. } => {
				Some(&[
					"format",
					"no_verify",
					"stage_all",
					"backend",
					"hosted_auth",
					"hosted_url",
					"oidc_audience",
					"from",
					"refresh",
					"pull_request",
					"banner_only",
					"cohort",
				])
			}
			Self::PlaceholderPublish { .. } => Some(&["format", "package", "show-all", "otp"]),
			Self::PublishPackages { .. } => {
				Some(&[
					"from",
					"format",
					"output",
					"package",
					"group",
					"ecosystem",
					"resume",
					"all",
					"show-all",
					"stream-output",
					"fail-on-duplicate",
				])
			}
			Self::PlanPublishRateLimits { .. } => {
				Some(&["format", "mode", "package", "ci", "readiness", "all"])
			}
			Self::CreateChangeFile { .. } => {
				Some(&[
					"interactive",
					"package",
					"bump",
					"version",
					"reason",
					"type",
					"details",
					"output",
				])
			}
			Self::AffectedPackages { .. } => {
				Some(&["format", "changed_paths", "from", "verify", "label"])
			}
			Self::DiagnoseChangesets { .. } => Some(&["format", "changeset"]),
			Self::ReleaseRecord { .. } => Some(&["from", "format", "sha"]),
			Self::PublishReadiness { .. } => {
				Some(&[
					"from",
					"format",
					"package",
					"output",
					"cross_cohort_dependencies",
					"require_published",
					"require_trusted_publisher",
				])
			}
			Self::TagRelease { .. } => Some(&["from", "format", "push"]),
			Self::RetargetRelease { .. } => Some(&["from", "target", "force", "sync_provider"]),
			Self::SyncRelease { .. } => Some(&["format", "from", "mode"]),
			Self::OpenSyncRequest { .. } => {
				Some(&[
					"format",
					"from",
					"mode",
					"no_verify",
					"stage_all",
					"backend",
					"hosted_auth",
					"hosted_url",
					"oidc_audience",
				])
			}
			Self::Command { .. } => None,
		}
	}

	/// Returns the valid choice values for a named input on this step, if any.
	#[must_use]
	pub fn valid_input_choices(&self, name: &str) -> Option<&'static [&'static str]> {
		match self {
			Self::Config { .. }
			| Self::Discover { .. }
			| Self::DisplayVersions { .. }
			| Self::PrepareRelease { .. }
			| Self::PublishRelease { .. }
			| Self::CommentReleasedIssues { .. }
			| Self::AffectedPackages { .. }
			| Self::DiagnoseChangesets { .. }
			| Self::ReleaseRecord { .. }
			| Self::TagRelease { .. }
			| Self::PlaceholderPublish { .. }
			| Self::PublishPackages { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					_ => None,
				}
			}
			Self::PublishReadiness { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					"cross_cohort_dependencies" => Some(&["warn", "block"]),
					_ => None,
				}
			}
			Self::SyncRelease { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					"mode" => Some(&["semantic_pr", "bookkeeping_only", "merge_pr", "none"]),
					_ => None,
				}
			}
			Self::PlanPublishRateLimits { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					"mode" => Some(&["publish", "placeholder"]),
					"ci" => Some(&["github-actions", "gitlab-ci"]),
					_ => None,
				}
			}
			Self::CreateChangeFile { .. } => {
				match name {
					"bump" => Some(&["major", "minor", "patch", "none"]),
					_ => None,
				}
			}
			Self::CommitRelease { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					"commit_backend" => Some(&["local", "hosted"]),
					"hosted_auth" => Some(&["auto", "oidc", "token"]),
					_ => None,
				}
			}
			Self::OpenReleaseRequest { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					"backend" => Some(&["local", "hosted"]),
					"hosted_auth" => Some(&["auto", "oidc", "token"]),
					_ => None,
				}
			}
			Self::OpenSyncRequest { .. } => {
				match name {
					"format" => Some(&["text", "json", "json-min", "md"]),
					"mode" => Some(&["semantic_pr", "bookkeeping_only", "merge_pr", "none"]),
					"backend" => Some(&["local", "hosted"]),
					"hosted_auth" => Some(&["auto", "oidc", "token"]),
					_ => None,
				}
			}
			_ => None,
		}
	}

	/// Returns the expected [`CliInputKind`] for a named input on this step,
	/// or `None` when the step is a `Command` (accepts anything) or the name
	/// is unrecognised.
	#[must_use]
	pub fn expected_input_kind(&self, name: &str) -> Option<CliInputKind> {
		match self {
			Self::CommitRelease { .. } => {
				match name {
					"no_verify" | "update_release_json" | "stage_all" | "refresh" => {
						Some(CliInputKind::Boolean)
					}
					"format" | "commit_backend" | "hosted_auth" => Some(CliInputKind::Choice),
					"hosted_url" | "oidc_audience" | "from" | "pull_request" | "cohort" => {
						Some(CliInputKind::String)
					}
					_ => None,
				}
			}
			Self::VerifyReleaseBranch { .. } => {
				match name {
					"from" => Some(CliInputKind::String),
					_ => None,
				}
			}
			Self::Command { .. } | Self::Validate { .. } => None,
			Self::Config { .. } | Self::Discover { .. } | Self::DisplayVersions { .. } => {
				matches!(name, "format").then_some(CliInputKind::Choice)
			}
			Self::PrepareRelease { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"write_empty_release_record" | "release_json" | "refresh" => {
						Some(CliInputKind::Boolean)
					}
					"from" | "pull_request" | "cohort" => Some(CliInputKind::String),
					_ => None,
				}
			}
			Self::CommentReleasedIssues { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"from-ref" => Some(CliInputKind::String),
					"auto-close-issues" => Some(CliInputKind::Boolean),
					_ => None,
				}
			}
			Self::PublishRelease { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"from-ref" => Some(CliInputKind::String),
					"draft" => Some(CliInputKind::Boolean),
					_ => None,
				}
			}
			Self::OpenReleaseRequest { .. } => {
				match name {
					"format" | "backend" | "hosted_auth" => Some(CliInputKind::Choice),
					"no_verify" | "stage_all" | "refresh" | "banner_only" => {
						Some(CliInputKind::Boolean)
					}
					"hosted_url" | "oidc_audience" | "from" | "pull_request" | "cohort" => {
						Some(CliInputKind::String)
					}
					_ => None,
				}
			}
			Self::OpenSyncRequest { .. } => {
				match name {
					"format" | "mode" | "backend" | "hosted_auth" => Some(CliInputKind::Choice),
					"no_verify" | "stage_all" => Some(CliInputKind::Boolean),
					"from" | "hosted_url" | "oidc_audience" => Some(CliInputKind::String),
					_ => None,
				}
			}
			Self::SyncRelease { .. } => {
				match name {
					"format" | "mode" => Some(CliInputKind::Choice),
					"from" => Some(CliInputKind::String),
					_ => None,
				}
			}
			Self::PlaceholderPublish { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"package" => Some(CliInputKind::StringList),
					"show-all" => Some(CliInputKind::Boolean),
					"otp" => Some(CliInputKind::String),
					_ => None,
				}
			}
			Self::PublishPackages { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"package" => Some(CliInputKind::StringList),
					"output" | "resume" => Some(CliInputKind::Path),
					"all" | "show-all" | "stream-output" | "fail-on-duplicate" => {
						Some(CliInputKind::Boolean)
					}
					"from" => Some(CliInputKind::String),
					_ => None,
				}
			}
			Self::PlanPublishRateLimits { .. } => {
				match name {
					"package" => Some(CliInputKind::StringList),
					"readiness" => Some(CliInputKind::Path),
					"all" => Some(CliInputKind::Boolean),
					"format" | "mode" | "ci" => Some(CliInputKind::Choice),
					_ => None,
				}
			}
			Self::CreateChangeFile { .. } => {
				match name {
					"interactive" => Some(CliInputKind::Boolean),
					"package" => Some(CliInputKind::StringList),
					"bump" => Some(CliInputKind::Choice),
					"version" | "reason" | "type" | "details" => Some(CliInputKind::String),
					"output" => Some(CliInputKind::Path),
					_ => None,
				}
			}
			Self::AffectedPackages { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"changed_paths" | "label" => Some(CliInputKind::StringList),
					"from" => Some(CliInputKind::String),
					"verify" => Some(CliInputKind::Boolean),
					_ => None,
				}
			}
			Self::DiagnoseChangesets { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"changeset" => Some(CliInputKind::StringList),
					_ => None,
				}
			}
			Self::ReleaseRecord { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"from" => Some(CliInputKind::String),
					"sha" => Some(CliInputKind::Boolean),
					_ => None,
				}
			}
			Self::PublishReadiness { .. } => {
				match name {
					"format" | "cross_cohort_dependencies" => Some(CliInputKind::Choice),
					"from" => Some(CliInputKind::String),
					"package" => Some(CliInputKind::StringList),
					"output" => Some(CliInputKind::Path),
					"require_published" | "require_trusted_publisher" => {
						Some(CliInputKind::Boolean)
					}
					_ => None,
				}
			}
			Self::TagRelease { .. } => {
				match name {
					"format" => Some(CliInputKind::Choice),
					"from" => Some(CliInputKind::String),
					"push" => Some(CliInputKind::Boolean),
					_ => None,
				}
			}
			Self::RetargetRelease { .. } => {
				match name {
					"from" | "target" => Some(CliInputKind::String),
					"force" | "sync_provider" => Some(CliInputKind::Boolean),
					_ => None,
				}
			}
		}
	}

	pub fn step_kebab_name(&self) -> String {
		let name = self.kind_name();
		let mut result = String::new();
		let mut prev_upper = false;

		for ch in name.chars() {
			if ch.is_uppercase() {
				if !result.is_empty() && !prev_upper {
					result.push('-');
				}

				result.push(ch.to_ascii_lowercase());

				prev_upper = true;
			} else {
				result.push(ch);
				prev_upper = false;
			}
		}

		result
	}

	/// Return the set of input definitions for this step kind.
	#[must_use]
	pub fn step_inputs_schema(&self) -> Vec<CliInputDefinition> {
		let Some(names) = self.valid_input_names() else {
			return Vec::new();
		};
		names
			.iter()
			.map(|name| {
				let kind = self
					.expected_input_kind(name)
					.unwrap_or(CliInputKind::String);
				let choices = self
					.valid_input_choices(name)
					.map(|c| {
						#[allow(clippy::redundant_closure_for_method_calls)]
						c.iter().map(|s| s.to_string()).collect::<Vec<_>>()
					})
					.unwrap_or_default();
				let default = if *name == "sync_provider" || *name == "push" {
					Some("true".to_string())
				} else {
					None
				};

				CliInputDefinition {
					name: name.to_string(),
					kind,
					help_text: Some(step_input_help_text(name).to_string()),
					required: false,
					default,
					choices,

					short: match *name {
						"interactive" => Some('i'),
						_ => None,
					},
				}
			})
			.collect()
	}
}

fn step_input_help_text(name: &str) -> &'static str {
	match name {
		"format" => "Output format for the command result",
		"no_verify" => "Skip Git commit hooks for this operation",
		"update_release_json" => "Update the committed release record before committing",
		"stage_all" => "Stage every workspace change instead of release files only",
		"commit_backend" => {
			"Backend that writes the release commit: local git or the hosted monochange app"
		}
		"backend" => {
			"Backend that publishes the release request: local credentials or the hosted monochange app"
		}
		"hosted_auth" => {
			"Authentication the hosted backend uses: GitHub Actions OIDC or a monochange token"
		}
		"hosted_url" => "Base URL of the hosted monochange app",
		"oidc_audience" => "Audience required in the GitHub Actions OIDC token for the hosted app",
		"from" => "Git ref to use as the release, comparison, or verification source",
		"write_empty_release_record" => "Write a release record even when no packages change",
		"release_json" => "Write the prepared release record as JSON",
		"from-ref" => "Git ref that contains the release record to publish",
		"auto-close-issues" => {
			"Close issues that the release review requests claim via closing keywords after adding the release comment"
		}
		"draft" => "Create hosted releases as drafts",
		"package" => "Limit the operation to one or more package ids",
		"show-all" => "Include unchanged and skipped package details",
		"otp" => "One-time password for registries that require two-factor authentication",
		"output" => "Write the complete result to this path",
		"cross_cohort_dependencies" => {
			"Whether to warn about (default) or block packages that need a version another release cohort has not published"
		}
		"require_published" => {
			"Require every selected package to have a published registry version (0.0.0 counts), blocking and exiting nonzero otherwise"
		}
		"require_trusted_publisher" => {
			"Require every trust-enabled package to match its crates.io GitHub trusted publisher, blocking and exiting nonzero otherwise"
		}
		"group" => "Limit the operation to one or more version-group ids",
		"ecosystem" => "Limit the operation to one or more package ecosystems",
		"resume" => "Resume publishing from a saved publish report",
		"all" => "Include every matching package instead of the default subset",
		"stream-output" => "Stream package-manager output while publishing",
		"fail-on-duplicate" => "Treat an already-published package version as a failure",
		"mode" => "Plan limits for release or placeholder publishing",
		"ci" => "Render a CI configuration snippet for the selected provider",
		"readiness" => "Read package readiness decisions from this report",
		"interactive" => "Collect changeset fields with an interactive prompt",
		"bump" => "Semver bump to request for the selected packages",
		"version" => "Explicit version associated with this changeset",
		"reason" => "Short outcome-focused summary for the changeset",
		"type" => "Configured changeset type, which selects bump and changelog stream",
		"details" => "Additional changeset details or migration guidance",
		"changed_paths" => "Changed workspace paths to evaluate",
		"verify" => "Fail when affected packages are missing required changesets",
		"label" => "Pull-request labels that affect changeset policy",
		"changeset" => "Limit diagnostics to one or more changeset paths",
		"sha" => "Print only the resolved release-record commit SHA",
		"push" => "Push created release tags to the configured remote",
		"target" => "Git ref to retarget releases to",
		"force" => "Allow the operation when the normal safety check rejects it",
		"sync_provider" => "Update hosted-provider releases as well as local Git state",
		"refresh" => {
			"Explicitly re-cut an already-open frozen release cut from the latest base commit"
		}
		"pull_request" => {
			"GitHub pull request number of an open frozen release cut to refresh (requires `--refresh`)"
		}
		"banner_only" => {
			"Update only the status banner on an already-open cut PR without mutating branches"
		}
		"cohort" => {
			"Select the release cohort to plan or release (`default`, a configured cohort id, or `all` with `--dry-run`)"
		}
		_ => "Configure this built-in step input",
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct CliCommandDefinition {
	pub name: String,
	#[serde(default)]
	pub help_text: Option<String>,
	#[serde(default)]
	pub inputs: Vec<CliInputDefinition>,
	#[serde(default)]
	pub steps: Vec<CliStepDefinition>,
	/// When true, this command always runs in dry-run mode regardless of
	/// whether `--dry-run` is passed on the CLI.
	#[serde(default)]
	pub dry_run: bool,
}

/// Render release notes in the selected changelog format.
#[must_use]
pub fn render_release_notes(
	format: ChangelogFormat,
	document: &ReleaseNotesDocument,
	style: &ChangelogStyle,
) -> String {
	match format {
		ChangelogFormat::Monochange => render_monochange_release_notes(document, style),
		ChangelogFormat::KeepAChangelog => render_keep_a_changelog_release_notes(document, style),
		ChangelogFormat::Json => {
			serde_json::to_string_pretty(document).unwrap_or_else(|error| {
				// patch-coverage:ignore-start -- ReleaseNotesDocument contains no fallible JSON values.
				panic!("release-note documents contain only serializable values: {error}")
				// patch-coverage:ignore-end
			})
		}
		ChangelogFormat::Text => render_text_release_notes(document),
	}
}

/// Render structured release notes in the selected changelog format.
///
/// Unlike [`render_release_notes`], JSON output exposes each entry's fields and
/// text output is produced directly from those fields rather than by stripping
/// a previously rendered Markdown document.
#[must_use]
pub fn render_structured_release_notes(
	format: ChangelogFormat,
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	style: &ChangelogStyle,
) -> String {
	render_structured_release_notes_with(
		format,
		document,
		style,
		render_release_note_entry_markdown,
	)
}

/// Render structured release notes while allowing a caller to provide the
/// final Markdown layout for an entry.
///
/// The callback is used only for Markdown formats. Text and JSON always render
/// from the structured fields so their output cannot inherit Markdown blobs.
#[must_use]
pub fn render_structured_release_notes_with(
	format: ChangelogFormat,
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	style: &ChangelogStyle,
	render_markdown_entry: impl Fn(&ReleaseNotesEntry, &ChangelogStyle) -> String,
) -> String {
	match format {
		ChangelogFormat::Monochange | ChangelogFormat::KeepAChangelog => {
			render_structured_markdown_release_notes(document, style, render_markdown_entry)
		}
		ChangelogFormat::Json => {
			serde_json::to_string_pretty(document).unwrap_or_else(|error| {
				// patch-coverage:ignore-start -- Structured release notes contain no fallible JSON values.
				panic!("release-note documents contain only serializable values: {error}")
				// patch-coverage:ignore-end
			})
		}
		ChangelogFormat::Text => render_structured_text_release_notes(document, style),
	}
}

fn render_structured_markdown_release_notes(
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	style: &ChangelogStyle,
	render_entry: impl Fn(&ReleaseNotesEntry, &ChangelogStyle) -> String,
) -> String {
	let mut lines = vec![format!("## {}", document.title), String::new()];

	for (index, paragraph) in document.summary.iter().enumerate() {
		if index > 0 {
			lines.push(String::new());
		}

		lines.push(paragraph.clone());
	}

	let mut first_non_empty = true;

	for section in &document.sections {
		if section.entries.is_empty() {
			continue;
		}

		if first_non_empty {
			first_non_empty = false;

			if !document.summary.is_empty() {
				lines.push(String::new());
			}
		} else {
			push_release_note_section_separator(&mut lines, style.section_separator);
		}

		if section.collapsed && style.collapsed_section_style == CollapsedSectionStyle::Details {
			lines.push("<details>".to_string());
			lines.push(format!(
				"<summary><strong>{}</strong></summary>",
				section.title
			));
			lines.push(String::new());
			push_structured_markdown_entries(&mut lines, &section.entries, style, &render_entry);
			lines.push("</details>".to_string());
			continue;
		}

		lines.push(format!("### {}", section.title));
		lines.push(String::new());
		push_structured_markdown_entries(&mut lines, &section.entries, style, &render_entry);
	}

	lines.join("\n")
}

fn push_release_note_section_separator(lines: &mut Vec<String>, separator: SectionSeparator) {
	match separator {
		SectionSeparator::BlankLine => lines.push(String::new()),
		SectionSeparator::ThematicBreak => {
			lines.push(String::new());
			lines.push("---".to_string());
			lines.push(String::new());
		}
		SectionSeparator::None => {}
	}
}

fn push_structured_markdown_entries(
	lines: &mut Vec<String>,
	entries: &[ReleaseNotesEntry],
	style: &ChangelogStyle,
	render_entry: &impl Fn(&ReleaseNotesEntry, &ChangelogStyle) -> String,
) {
	for (index, entry) in entries.iter().enumerate() {
		lines.extend(
			render_entry(entry, style)
				.trim()
				.lines()
				.map(ToString::to_string),
		);

		if entry.style == ReleaseNoteEntryStyle::Expanded && index + 1 < entries.len() {
			lines.push(String::new());
		}
	}
}

fn render_structured_text_release_notes(
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	style: &ChangelogStyle,
) -> String {
	let mut lines = vec![plain_markdown(&document.title)];

	for paragraph in &document.summary {
		lines.push(String::new());
		lines.push(plain_markdown(paragraph));
	}

	for section in &document.sections {
		if section.entries.is_empty() {
			continue;
		}

		lines.push(String::new());
		lines.push(plain_markdown(&section.title));

		for entry in &section.entries {
			lines.push(String::new());

			lines.push(render_release_note_entry_text(entry, style));
		}
	}

	lines.join("\n")
}

/// Render one structured entry as Markdown with the selected style.
///
/// Only the first sentence of a multi-sentence summary is emphasized; the
/// remainder keeps the plain formatting it had in the changeset file so a long
/// line cannot turn into one bold block.
#[must_use]
pub fn render_release_note_entry_markdown(
	entry: &ReleaseNotesEntry,
	style: &ChangelogStyle,
) -> String {
	let (lead, summary_rest) = split_release_note_summary(entry.summary.trim());
	let summary = sentence_case_release_note_summary(lead);
	let details = entry
		.details_markdown
		.as_deref()
		.map(str::trim)
		.filter(|details| !details.is_empty());
	let package_label =
		markdown_package_label(entry, style.package_label_style, style.package_bump_symbols);
	let metadata = markdown_release_note_metadata(&entry.provenance, style.metadata_style);
	// Packages describe the change, so they sit on their own line directly above
	// the owner line. `Inline` joins the remaining metadata into one line, and
	// packages must not be folded into it.
	let package_line = match style.metadata_style {
		MetadataStyle::Blockquote => format!("> {package_label}"),
		MetadataStyle::Plain | MetadataStyle::Inline => package_label,
		MetadataStyle::Omit => String::new(),
	};

	match entry.style {
		ReleaseNoteEntryStyle::Compact => {
			let mut rendered = String::from("- ");
			if !summary.is_empty() {
				push_release_note_chunk_separator(&mut rendered);
				let _ = write!(rendered, "**{summary}**");
			}
			if !summary_rest.is_empty() {
				push_release_note_chunk_separator(&mut rendered);
				rendered.push_str(summary_rest);
			}
			if let Some(details) = details {
				push_release_note_chunk_separator(&mut rendered);
				rendered.push_str(details);
			}
			for line in [package_line, metadata]
				.into_iter()
				.filter(|l| !l.is_empty())
			{
				rendered.push_str("\n  ");
				rendered.push_str(&line.replace('\n', "\n  "));
			}
			rendered
		}
		ReleaseNoteEntryStyle::Expanded => {
			let mut parts = vec![format!("#### {}", lead)];
			if !summary_rest.is_empty() {
				parts.push(summary_rest.to_string());
			}

			// Packages open the provenance block directly beneath the heading, so a
			// reader learns what the change affects before reading its details.
			parts.extend(
				[package_line, metadata]
					.into_iter()
					.filter(|part| !part.is_empty()),
			);
			if let Some(details) = details {
				parts.push(details.to_string());
			}

			parts.join("\n\n")
		}
	}
}

fn render_release_note_entry_text(entry: &ReleaseNotesEntry, style: &ChangelogStyle) -> String {
	let mut lines = vec![plain_markdown(&sentence_case_release_note_summary(
		&entry.summary,
	))];

	if !entry.packages.is_empty() {
		lines.push(format!(
			"  Packages: {}",
			render_release_note_packages_text(&entry.packages, style.package_bump_symbols)
		));
	}

	if let Some(details) = entry
		.details_markdown
		.as_deref()
		.map(str::trim)
		.filter(|details| !details.is_empty())
	{
		lines.extend(
			plain_markdown(details)
				.lines()
				.map(|line| format!("  {line}")),
		);
	}

	for metadata in text_release_note_metadata(&entry.provenance) {
		lines.push(format!("  {metadata}"));
	}

	lines.join("\n")
}

fn sentence_case_release_note_summary(summary: &str) -> String {
	let summary = summary.trim();

	if summary.is_empty() || summary.ends_with(['.', '!', '?']) {
		summary.to_string()
	} else {
		format!("{summary}.")
	}
}

/// Punctuation that may sit between sentence-terminal punctuation and the next
/// sentence, such as a closing quote or the end of a bold span.
const RELEASE_NOTE_SENTENCE_CLOSERS: [char; 7] = ['"', '\'', ')', ']', '’', '”', '*'];

/// Words whose terminal period does not end a sentence in a summary.
const RELEASE_NOTE_SENTENCE_ABBREVIATIONS: [&str; 21] = [
	"al", "approx", "cf", "co", "dr", "e.g", "etc", "fig", "i.e", "inc", "jr", "ltd", "max", "min",
	"mr", "mrs", "ms", "no", "sr", "st", "vs",
];

/// Split a release-note summary into its lead sentence and the remainder.
///
/// A boundary exists at sentence punctuation followed by whitespace and a new
/// word. Periods inside inline code spans, in abbreviations such as `e.g.`, in
/// version numbers like `3.13.0`, and after single-letter initials never start
/// a new sentence. Returns the unchanged summary as the lead when it holds a
/// single sentence.
fn split_release_note_summary(summary: &str) -> (&str, &str) {
	let mut in_code_span = false;
	let mut word_start = 0;

	for (index, character) in summary.char_indices() {
		if character == '`' {
			in_code_span = !in_code_span;
			continue;
		}

		if matches!(character, '.' | '!' | '?') && !in_code_span {
			let end = release_note_sentence_end(summary, index + character.len_utf8());

			if release_note_starts_new_sentence(&summary[end..])
				&& !is_release_note_abbreviation(&summary[word_start..index])
			{
				return (&summary[..end], summary[end..].trim_start());
			}
			continue;
		}

		if !character.is_alphanumeric() {
			word_start = index + character.len_utf8();
		}
	}

	(summary, "")
}

/// Advance past closing punctuation that belongs to the sentence ending.
fn release_note_sentence_end(summary: &str, mut end: usize) -> usize {
	while let Some(closer) = summary[end..].chars().next() {
		if !RELEASE_NOTE_SENTENCE_CLOSERS.contains(&closer) {
			break;
		}

		end += closer.len_utf8();
	}

	end
}

/// Require whitespace plus a leading word character so decimals such as
/// `3.13` and paths such as `Node.js` stay inside one sentence.
fn release_note_starts_new_sentence(rest: &str) -> bool {
	let trimmed = rest.trim_start();
	trimmed.len() < rest.len()
		&& trimmed
			.chars()
			.next()
			.is_some_and(|next| next.is_alphabetic() || next == '`')
}

fn is_release_note_abbreviation(word: &str) -> bool {
	let lowercase = word.to_ascii_lowercase();
	RELEASE_NOTE_SENTENCE_ABBREVIATIONS.contains(&lowercase.as_str())
		|| (word.chars().count() == 1 && word.chars().next().is_some_and(char::is_alphabetic))
}

/// Separate inline compact-entry chunks with exactly one space. The
/// multi-package label has no trailing whitespace of its own.
fn push_release_note_chunk_separator(rendered: &mut String) {
	if !rendered.ends_with(char::is_whitespace) {
		rendered.push(' ');
	}
}

/// Render one package label with its optional bump symbol.
///
/// The symbol is opt-out through `[changelog.style].package_bump_symbols`, so
/// the returned text has no leading or trailing whitespace of its own.
fn release_note_package_label(package: &ReleaseNotePackage, symbols: bool) -> String {
	if symbols {
		format!("{} {}", package.symbol(), package.name)
	} else {
		package.name.clone()
	}
}

fn render_release_note_packages_text(packages: &[ReleaseNotePackage], symbols: bool) -> String {
	packages
		.iter()
		.map(|package| release_note_package_label(package, symbols))
		.collect::<Vec<_>>()
		.join(", ")
}

/// Render the `_Packages:_` provenance line for an entry.
///
/// Packages are metadata about a change, never part of its heading, so this
/// always returns a standalone line that the entry renderer places inside the
/// provenance block. A single package is listed the same way as several, which
/// keeps grouped output uniform and lets a reader scan one column.
fn markdown_package_label(
	entry: &ReleaseNotesEntry,
	style: PackageLabelStyle,
	symbols: bool,
) -> String {
	if entry.packages.is_empty() || style == PackageLabelStyle::Omit {
		return String::new();
	}

	let packages = entry
		.packages
		.iter()
		.map(|package| markdown_package_name(package, style, symbols))
		.collect::<Vec<_>>()
		.join(", ");
	format!("_Packages:_ {packages}")
}

fn markdown_package_name(
	package: &ReleaseNotePackage,
	style: PackageLabelStyle,
	symbols: bool,
) -> String {
	let name = match style {
		PackageLabelStyle::Badge => format!("*{}*", package.name),
		PackageLabelStyle::Inline | PackageLabelStyle::Omit => format!("_{}_", package.name),
	};

	if symbols {
		format!("{} {name}", package.symbol())
	} else {
		name
	}
}

fn markdown_release_note_metadata(
	provenance: &ReleaseNoteProvenance,
	style: MetadataStyle,
) -> String {
	let mut items = Vec::new();

	if let Some(owner) = &provenance.change_owner {
		items.push(format!("_Owner:_ {}", markdown_reference(owner)));
	}

	if let Some(review) = &provenance.review_request {
		items.push(format!("_Review:_ {}", markdown_reference(review)));
	} else {
		if let Some(commit) = &provenance.introduced_commit {
			items.push(format!("_Introduced in:_ {}", markdown_reference(commit)));
		}

		if let Some(commit) = &provenance.last_updated_commit {
			items.push(format!("_Last updated in:_ {}", markdown_reference(commit)));
		}
	}

	if !provenance.closed_issues.is_empty() {
		items.push(format!(
			"_Closed issues:_ {}",
			markdown_references(&provenance.closed_issues)
		));
	}

	if !provenance.related_issues.is_empty() {
		items.push(format!(
			"_Related issues:_ {}",
			markdown_references(&provenance.related_issues)
		));
	}

	match style {
		MetadataStyle::Inline => items.join(" · "),
		MetadataStyle::Blockquote => {
			items
				.into_iter()
				.map(|item| format!("> {item}"))
				.collect::<Vec<_>>()
				.join("\n")
		}
		MetadataStyle::Plain => items.join("\n"),
		MetadataStyle::Omit => String::new(),
	}
}

fn text_release_note_metadata(provenance: &ReleaseNoteProvenance) -> Vec<String> {
	let mut items = Vec::new();

	if let Some(owner) = &provenance.change_owner {
		items.push(format!("Owner: {}", owner.label));
	}

	if let Some(review) = &provenance.review_request {
		items.push(format!("Review: {}", review.label));
	} else {
		if let Some(commit) = &provenance.introduced_commit {
			items.push(format!("Introduced in: {}", commit.label));
		}

		if let Some(commit) = &provenance.last_updated_commit {
			items.push(format!("Last updated in: {}", commit.label));
		}
	}

	if !provenance.closed_issues.is_empty() {
		items.push(format!(
			"Closed issues: {}",
			plain_references(&provenance.closed_issues)
		));
	}

	if !provenance.related_issues.is_empty() {
		items.push(format!(
			"Related issues: {}",
			plain_references(&provenance.related_issues)
		));
	}

	items
}

fn markdown_reference(reference: &ReleaseNoteReference) -> String {
	reference.url.as_deref().map_or_else(
		|| reference.label.clone(),
		|url| format!("[{}]({url})", reference.label),
	)
}

fn markdown_references(references: &[ReleaseNoteReference]) -> String {
	references
		.iter()
		.map(markdown_reference)
		.collect::<Vec<_>>()
		.join(", ")
}

fn plain_references(references: &[ReleaseNoteReference]) -> String {
	references
		.iter()
		.map(|reference| reference.label.as_str())
		.collect::<Vec<_>>()
		.join(", ")
}

fn plain_markdown(markdown: &str) -> String {
	markdown
		.lines()
		.filter(|line| !line.trim_start().starts_with("```"))
		.map(|line| {
			let line = line.trim_start_matches(['#', '>', ' ']);
			let line = line
				.strip_prefix("- ")
				.or_else(|| line.strip_prefix("* "))
				.unwrap_or(line);
			plain_markdown_inline(line)
		})
		.collect::<Vec<_>>()
		.join("\n")
}

fn plain_markdown_inline(markdown: &str) -> String {
	let mut plain = String::with_capacity(markdown.len());
	let mut remaining = markdown;

	while let Some(open) = remaining.find('[') {
		plain.push_str(&remaining[..open]);
		let after_open = &remaining[open + 1..];
		let Some(close) = after_open.find("](") else {
			plain.push_str(&remaining[open..]);
			remaining = "";

			break;
		};
		let after_url = &after_open[close + 2..];
		let Some(end) = after_url.find(')') else {
			plain.push_str(&remaining[open..]);
			remaining = "";
			break;
		};
		plain.push_str(&after_open[..close]);
		remaining = &after_url[end + 1..];
	}

	plain.push_str(remaining);
	let plain = plain.replace(['*', '`'], "");
	strip_underscore_emphasis(&plain)
}

fn strip_underscore_emphasis(value: &str) -> String {
	let mut rendered = String::with_capacity(value.len());
	let mut characters = value.char_indices().peekable();

	while let Some((index, character)) = characters.next() {
		if character != '_'
			|| index > 0
				&& value
					.get(..index)
					.unwrap_or_default()
					.chars()
					.next_back()
					.is_some_and(char::is_alphanumeric)
		{
			rendered.push(character);
			continue;
		}
		let remainder = value
			.get(index + character.len_utf8()..)
			.unwrap_or_default();

		let Some(relative_end) = remainder.find('_') else {
			rendered.push(character);
			continue;
		};
		let end = index + character.len_utf8() + relative_end;
		let after_end = value.get(end + 1..).unwrap_or_default();

		if after_end.chars().next().is_some_and(char::is_alphanumeric) {
			rendered.push(character);
			continue;
		}

		rendered.push_str(value.get(index + 1..end).unwrap_or_default());

		while characters.peek().is_some_and(|(next, _)| *next <= end) {
			let _ = characters.next();
		}
	}

	rendered
}

fn render_text_release_notes(document: &ReleaseNotesDocument) -> String {
	let mut lines = vec![document.title.clone()];

	for paragraph in &document.summary {
		lines.push(String::new());
		lines.push(plain_text_release_note_entry(paragraph));
	}

	for section in &document.sections {
		if section.entries.is_empty() {
			continue;
		}

		lines.push(String::new());
		lines.push(section.title.clone());

		for entry in &section.entries {
			lines.push(String::new());
			lines.push(plain_text_release_note_entry(entry));
		}
	}

	lines.join("\n")
}

fn plain_text_release_note_entry(entry: &str) -> String {
	entry
		.lines()
		.map(|line| {
			let line = line.trim_start_matches('#').trim_start();
			line.strip_prefix("- ").unwrap_or(line)
		})
		.collect::<Vec<_>>()
		.join("\n")
}

fn render_monochange_release_notes(
	document: &ReleaseNotesDocument,
	style: &ChangelogStyle,
) -> String {
	let mut lines = vec![format!("## {}", document.title), String::new()];

	for (index, paragraph) in document.summary.iter().enumerate() {
		if index > 0 {
			lines.push(String::new());
		}

		lines.push(paragraph.clone());
	}

	let mut first_non_empty = true;

	for section in &document.sections {
		if section.entries.is_empty() {
			continue;
		}

		if first_non_empty {
			first_non_empty = false;

			if !document.summary.is_empty() {
				lines.push(String::new());
			}
		} else {
			match style.section_separator {
				SectionSeparator::BlankLine => lines.push(String::new()),
				SectionSeparator::ThematicBreak => {
					lines.push(String::new());
					lines.push("---".to_string());
					lines.push(String::new());
				}
				SectionSeparator::None => {}
			}
		}

		if section.collapsed {
			push_collapsed_release_note_section(&mut lines, section, style);
			continue;
		}

		lines.push(format!("### {}", section.title));
		lines.push(String::new());
		push_release_note_entries(&mut lines, &section.entries);
	}

	lines.join("\n")
}

fn render_keep_a_changelog_release_notes(
	document: &ReleaseNotesDocument,
	style: &ChangelogStyle,
) -> String {
	let mut lines = vec![format!("## {}", document.title), String::new()];

	for (index, paragraph) in document.summary.iter().enumerate() {
		if index > 0 {
			lines.push(String::new());
		}

		lines.push(paragraph.clone());
	}

	let mut first_non_empty = true;

	for section in &document.sections {
		if section.entries.is_empty() {
			continue;
		}

		if first_non_empty {
			first_non_empty = false;

			if !document.summary.is_empty() {
				lines.push(String::new());
			}
		} else {
			match style.section_separator {
				SectionSeparator::BlankLine => lines.push(String::new()),
				SectionSeparator::ThematicBreak => {
					lines.push(String::new());
					lines.push("---".to_string());
					lines.push(String::new());
				}
				SectionSeparator::None => {}
			}
		}

		if section.collapsed {
			push_collapsed_release_note_section(&mut lines, section, style);
			continue;
		}

		lines.push(format!("### {}", section.title));
		lines.push(String::new());
		push_release_note_entries(&mut lines, &section.entries);
	}

	lines.join("\n")
}

fn push_collapsed_release_note_section(
	lines: &mut Vec<String>,
	section: &ReleaseNotesSection,
	style: &ChangelogStyle,
) {
	match style.collapsed_section_style {
		CollapsedSectionStyle::Details => {
			lines.push("<details>".to_string());
			lines.push(format!(
				"<summary><strong>{}</strong></summary>",
				section.title
			));
			lines.push(String::new());
			push_release_note_entries(lines, &section.entries);
			lines.push("</details>".to_string());
		}
		CollapsedSectionStyle::Plain => {
			lines.push(format!("### {}", section.title));
			lines.push(String::new());
			push_release_note_entries(lines, &section.entries);
		}
	}
}

fn push_release_note_entries(lines: &mut Vec<String>, entries: &[String]) {
	for (index, entry) in entries.iter().enumerate() {
		let trimmed = entry.trim();

		if trimmed.contains('\n') {
			lines.extend(trimmed.lines().map(ToString::to_string));

			if index + 1 < entries.len() {
				lines.push(String::new());
			}

			continue;
		}

		if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with('#') {
			lines.push(trimmed.to_string());
		} else {
			lines.push(format!("- {trimmed}"));
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseOwnerKind {
	Package,
	Group,
}

impl ReleaseOwnerKind {
	/// Return the canonical serialized name for the release-owner kind.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Package => "package",
			Self::Group => "group",
		}
	}
}

impl fmt::Display for ReleaseOwnerKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifestTarget {
	pub id: String,
	pub kind: ReleaseOwnerKind,
	pub version: String,
	pub tag: bool,
	pub release: bool,
	pub version_format: VersionFormat,
	pub tag_name: String,
	pub members: Vec<String>,
	#[serde(default)]
	pub rendered_title: String,
	#[serde(default)]
	pub rendered_changelog_title: String,
	/// Floating tag aliases moved to this target's release tag.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub floating_tags: Vec<FloatingTagFormat>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifestChangelog {
	pub owner_id: String,
	pub owner_kind: ReleaseOwnerKind,
	/// Stable destination name used by provider release-note selection.
	#[serde(default = "default_changelog_output_name")]
	pub output: String,
	/// Audience stream rendered into this artifact.
	#[serde(default = "default_changelog_stream_name")]
	pub stream: String,
	pub path: PathBuf,
	pub format: ChangelogFormat,
	pub notes: ReleaseNotesDocument,
	pub rendered: String,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PackagePublicationTarget {
	pub package: String,
	pub ecosystem: Ecosystem,
	#[serde(default)]
	pub registry: Option<PublishRegistry>,
	pub version: String,
	#[serde(default)]
	pub mode: PublishMode,
	#[serde(default, skip_serializing_if = "PublishFlow::is_default")]
	pub flow: PublishFlow,
	#[serde(default)]
	pub trusted_publishing: TrustedPublishingSettings,
	#[serde(
		default,
		skip_serializing_if = "PublishAttestationSettings::is_default"
	)]
	pub attestations: PublishAttestationSettings,
	#[serde(default, skip_serializing_if = "PublishTimeoutSettings::is_default")]
	pub timeout: PublishTimeoutSettings,
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub fail_on_duplicate: bool,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitOperation {
	PlaceholderPublish,
	Publish,
	Update,
}

impl RateLimitOperation {
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::PlaceholderPublish => "placeholder_publish",
			Self::Publish => "publish",
			Self::Update => "update",
		}
	}
}

impl fmt::Display for RateLimitOperation {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitEvidenceKind {
	Official,
	SourceCode,
	Secondary,
	ConservativeDefault,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitConfidence {
	High,
	Medium,
	Low,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RateLimitEvidence {
	pub title: String,
	pub url: String,
	pub kind: RateLimitEvidenceKind,
	pub notes: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RegistryRateLimitPolicy {
	pub registry: RegistryKind,
	pub operation: RateLimitOperation,
	pub limit: Option<u32>,
	pub window_seconds: Option<u64>,
	pub confidence: RateLimitConfidence,
	pub notes: String,
	pub evidence: Vec<RateLimitEvidence>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RegistryRateLimitWindowPlan {
	pub registry: RegistryKind,
	pub operation: RateLimitOperation,
	pub limit: Option<u32>,
	pub window_seconds: Option<u64>,
	pub pending: usize,
	pub batches_required: usize,
	pub fits_single_window: bool,
	pub confidence: RateLimitConfidence,
	pub notes: String,
	pub evidence: Vec<RateLimitEvidence>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PublishRateLimitBatch {
	pub registry: RegistryKind,
	pub operation: RateLimitOperation,
	pub batch_index: usize,
	pub total_batches: usize,
	pub packages: Vec<String>,
	pub recommended_wait_seconds: Option<u64>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PublishRateLimitReport {
	pub dry_run: bool,
	pub windows: Vec<RegistryRateLimitWindowPlan>,
	pub batches: Vec<PublishRateLimitBatch>,
	pub warnings: Vec<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HostingProviderKind {
	#[default]
	#[serde(rename = "generic_git")]
	GenericGit,
	#[serde(rename = "github")]
	GitHub,
	#[serde(rename = "gitlab")]
	GitLab,
	#[serde(rename = "gitea")]
	Gitea,
	#[serde(rename = "forgejo")]
	Forgejo,
	#[serde(rename = "bitbucket")]
	Bitbucket,
}

impl HostingProviderKind {
	/// Return the canonical serialized name for the hosting provider.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::GenericGit => "generic_git",
			Self::GitHub => "github",
			Self::GitLab => "gitlab",
			Self::Gitea => "gitea",
			Self::Forgejo => "forgejo",
			Self::Bitbucket => "bitbucket",
		}
	}
}

impl fmt::Display for HostingProviderKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[allow(clippy::struct_excessive_bools)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct HostingCapabilities {
	pub commit_web_urls: bool,
	pub actor_profiles: bool,
	pub review_request_lookup: bool,
	pub related_issues: bool,
	pub issue_comments: bool,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HostedActorSourceKind {
	#[default]
	CommitAuthor,
	CommitCommitter,
	ReviewRequestAuthor,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct HostedActorRef {
	pub provider: HostingProviderKind,
	#[serde(default)]
	pub host: Option<String>,
	#[serde(default)]
	pub id: Option<String>,
	#[serde(default)]
	pub login: Option<String>,
	#[serde(default)]
	pub display_name: Option<String>,
	#[serde(default)]
	pub url: Option<String>,
	pub source: HostedActorSourceKind,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct HostedCommitRef {
	pub provider: HostingProviderKind,
	#[serde(default)]
	pub host: Option<String>,
	pub sha: String,
	pub short_sha: String,
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub authored_at: Option<String>,
	#[serde(default)]
	pub committed_at: Option<String>,
	#[serde(default)]
	pub author_name: Option<String>,
	#[serde(default)]
	pub author_email: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HostedReviewRequestKind {
	#[default]
	PullRequest,
	MergeRequest,
}

impl HostedReviewRequestKind {
	/// Return the canonical serialized name for the review-request kind.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::PullRequest => "pull_request",
			Self::MergeRequest => "merge_request",
		}
	}
}

impl fmt::Display for HostedReviewRequestKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct HostedReviewRequestRef {
	pub provider: HostingProviderKind,
	#[serde(default)]
	pub host: Option<String>,
	pub kind: HostedReviewRequestKind,
	pub id: String,
	#[serde(default)]
	pub title: Option<String>,
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub author: Option<HostedActorRef>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HostedIssueRelationshipKind {
	#[default]
	ClosedByReviewRequest,
	ReferencedByReviewRequest,
	Mentioned,
	Manual,
}

impl HostedIssueRelationshipKind {
	/// Return the canonical serialized name for the issue relationship kind.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::ClosedByReviewRequest => "closed_by_review_request",
			Self::ReferencedByReviewRequest => "referenced_by_review_request",
			Self::Mentioned => "mentioned",
			Self::Manual => "manual",
		}
	}
}

impl fmt::Display for HostedIssueRelationshipKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct HostedIssueRef {
	pub provider: HostingProviderKind,
	#[serde(default)]
	pub host: Option<String>,
	pub id: String,
	#[serde(default)]
	pub title: Option<String>,
	#[serde(default)]
	pub url: Option<String>,
	pub relationship: HostedIssueRelationshipKind,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct ChangesetRevision {
	#[serde(default)]
	pub actor: Option<HostedActorRef>,
	#[serde(default)]
	pub commit: Option<HostedCommitRef>,
	#[serde(default)]
	pub review_request: Option<HostedReviewRequestRef>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct ChangesetContext {
	pub provider: HostingProviderKind,
	#[serde(default)]
	pub host: Option<String>,
	#[serde(default)]
	pub capabilities: HostingCapabilities,
	#[serde(default)]
	pub introduced: Option<ChangesetRevision>,
	#[serde(default)]
	pub last_updated: Option<ChangesetRevision>,
	#[serde(default)]
	pub related_issues: Vec<HostedIssueRef>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangesetTargetKind {
	Package,
	Group,
}

impl ChangesetTargetKind {
	/// Return the canonical serialized name for the changeset target kind.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Package => "package",
			Self::Group => "group",
		}
	}
}

impl fmt::Display for ChangesetTargetKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreparedChangesetTarget {
	pub id: String,
	pub kind: ChangesetTargetKind,
	#[serde(default)]
	pub bump: Option<BumpSeverity>,
	pub origin: String,
	#[serde(default)]
	pub evidence_refs: Vec<String>,
	#[serde(default)]
	pub change_type: Option<String>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub caused_by: Vec<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreparedChangeset {
	pub path: PathBuf,
	#[serde(default)]
	pub summary: Option<String>,
	#[serde(default)]
	pub details: Option<String>,
	pub targets: Vec<PreparedChangesetTarget>,
	#[serde(default, alias = "context")]
	pub context: Option<ChangesetContext>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifestPlanDecision {
	pub package: String,
	pub bump: BumpSeverity,
	pub trigger: String,
	pub planned_version: Option<String>,
	pub reasons: Vec<String>,
	pub upstream_sources: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifestPlanGroup {
	pub id: String,
	pub planned_version: Option<String>,
	pub members: Vec<String>,
	pub bump: BumpSeverity,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifestCompatibilityEvidence {
	pub package: String,
	pub provider: String,
	pub severity: BumpSeverity,
	pub summary: String,
	pub confidence: String,
	pub evidence_location: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifestPlan {
	pub workspace_root: PathBuf,
	pub decisions: Vec<ReleaseManifestPlanDecision>,
	pub groups: Vec<ReleaseManifestPlanGroup>,
	pub warnings: Vec<String>,
	pub unresolved_items: Vec<String>,
	pub compatibility_evidence: Vec<ReleaseManifestCompatibilityEvidence>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseManifest {
	pub command: String,
	pub dry_run: bool,
	#[serde(default)]
	pub version: Option<String>,
	#[serde(default)]
	pub group_version: Option<String>,
	pub release_targets: Vec<ReleaseManifestTarget>,
	pub released_packages: Vec<String>,
	pub changed_files: Vec<PathBuf>,
	pub changelogs: Vec<ReleaseManifestChangelog>,
	#[serde(default)]
	pub package_publications: Vec<PackagePublicationTarget>,
	#[serde(default)]
	pub changesets: Vec<PreparedChangeset>,
	#[serde(default)]
	pub deleted_changesets: Vec<PathBuf>,
	/// Declared release values rendered at prepare time.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub values: BTreeMap<String, String>,
	/// Display labels rendered at prepare time, keyed by package id.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub labels: BTreeMap<String, String>,
	/// Context values the labels and ordinals were computed from.
	#[serde(default, skip_serializing_if = "versioning::LabelInputs::is_empty")]
	pub label_inputs: versioning::LabelInputs,
	pub plan: ReleaseManifestPlan,
}

/// Current supported `ReleaseRecord` schema version text.
pub const RELEASE_RECORD_SCHEMA_VERSION: &str = monochange_schema::CURRENT_SCHEMA_VERSION_TEXT;
/// Required `ReleaseRecord.kind` discriminator.
pub const RELEASE_RECORD_KIND: &str = "monochange.releaseRecord";
/// Human-readable heading used for commit-embedded release records.
pub const RELEASE_RECORD_HEADING: &str = "## monochange Release Record";
/// Opening marker for a commit-embedded release record block.
pub const RELEASE_RECORD_START_MARKER: &str = "<!-- monochange:release-record:start -->";
/// Closing marker for a commit-embedded release record block.
pub const RELEASE_RECORD_END_MARKER: &str = "<!-- monochange:release-record:end -->";

fn release_record_schema_version() -> String {
	monochange_schema::CURRENT_SCHEMA_VERSION_TEXT.to_string()
}

fn default_release_record_kind() -> String {
	RELEASE_RECORD_KIND.to_string()
}

fn default_true() -> bool {
	true
}

fn default_pull_request_branch_prefix() -> String {
	"monochange/release".to_string()
}

fn default_pull_request_base() -> String {
	"main".to_string()
}

fn default_pull_request_title() -> String {
	"chore(release): prepare release".to_string()
}

fn default_pull_request_labels() -> Vec<String> {
	vec!["release".to_string(), "automated".to_string()]
}

/// Normalize legacy schema-version fields before passing to `migrate_value`.
///
/// - Moves `"v"` values to `"schema_version"`.
/// - Replaces the pre-public integer `schema_version: 1` with the current
///   `RELEASE_RECORD_SCHEMA_VERSION` text.
fn normalize_legacy_schema_version(raw: &mut serde_json::Value) {
	let Some(object) = raw.as_object_mut() else {
		return;
	};
	let integer_schema_version_key = ["schema_version", "schemaVersion"].into_iter().find(|key| {
		object
			.get(*key)
			.is_some_and(|version| version.is_u64() && version.as_u64() == Some(1))
	});

	if let Some(key) = integer_schema_version_key {
		object.remove(key);
		object.insert(
			"schema_version".to_string(),
			serde_json::Value::String(RELEASE_RECORD_SCHEMA_VERSION.to_string()),
		);
	}

	if !object.contains_key("schema_version")
		&& !object.contains_key("schemaVersion")
		&& object.contains_key("v")
		&& let Some(v) = object.remove("v")
	{
		object.insert("schema_version".to_string(), v);
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseRecordTarget {
	pub id: String,
	pub kind: ReleaseOwnerKind,
	pub version: String,
	pub version_format: VersionFormat,
	pub tag: bool,
	pub release: bool,
	pub tag_name: String,
	/// Release title rendered at prepare time; publishing from the record
	/// replays it so provider release names keep the prepare-time date even
	/// when the release is published from git history.
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub rendered_title: String,
	/// Changelog version title rendered at prepare time.
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub rendered_changelog_title: String,
	#[serde(default)]
	pub members: Vec<String>,
	/// Floating tag aliases moved to this target's release tag.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub floating_tags: Vec<FloatingTagFormat>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseRecordProvider {
	pub kind: SourceProvider,
	pub owner: String,
	pub repo: String,
	#[serde(default)]
	pub host: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseRecord {
	#[serde(default = "release_record_schema_version")]
	pub schema_version: String,
	#[serde(default = "default_release_record_kind")]
	pub kind: String,
	pub created_at: String,
	pub command: String,
	#[serde(default)]
	pub version: Option<String>,
	#[serde(default)]
	pub versions: BTreeMap<String, String>,
	pub release_targets: Vec<ReleaseRecordTarget>,
	pub released_packages: Vec<String>,
	pub changed_files: Vec<PathBuf>,
	#[serde(default)]
	pub package_publications: Vec<PackagePublicationTarget>,
	#[serde(default)]
	pub updated_changelogs: Vec<PathBuf>,
	#[serde(default)]
	pub deleted_changesets: Vec<PathBuf>,
	#[serde(default)]
	pub changesets: Vec<PreparedChangeset>,
	#[serde(default)]
	pub changelogs: Vec<ReleaseManifestChangelog>,
	/// Declared release values rendered at prepare time, keyed by value id.
	///
	/// Frozen so re-rendering a historical release cannot pick up a different
	/// timestamp, hash, or counter.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub values: BTreeMap<String, String>,
	/// Display labels rendered for this release, keyed by package id.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub labels: BTreeMap<String, String>,
	/// Context values the labels and ordinals were computed from.
	#[serde(default, skip_serializing_if = "versioning::LabelInputs::is_empty")]
	pub label_inputs: versioning::LabelInputs,
	/// Source-branch commit SHA from which a frozen release cut was created.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cut_base_commit: Option<String>,
	/// Release commit SHA that this synced bookkeeping record was replayed from.
	///
	/// Set only on sync commits written back to `base` (`main`) after a frozen cut
	/// release was already tagged and published, so release automation never
	/// re-tags or re-publishes a sync commit.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub synced_from_commit: Option<String>,
	#[serde(default)]
	pub provider: Option<ReleaseRecordProvider>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseRecordDiscovery {
	pub input_ref: String,
	pub resolved_commit: String,
	pub record_commit: String,
	pub distance: usize,
	pub record: ReleaseRecord,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetargetOperation {
	Planned,
	Moved,
	AlreadyUpToDate,
	Skipped,
	Failed,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RetargetTagResult {
	pub tag_name: String,
	pub from_commit: String,
	pub to_commit: String,
	pub operation: RetargetOperation,
	#[serde(default)]
	pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetargetProviderOperation {
	Planned,
	Synced,
	AlreadyAligned,
	Unsupported,
	Skipped,
	Failed,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RetargetProviderResult {
	pub provider: SourceProvider,
	pub tag_name: String,
	pub target_commit: String,
	pub operation: RetargetProviderOperation,
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub message: Option<String>,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RetargetPlan {
	pub record_commit: String,
	pub target_commit: String,
	pub is_descendant: bool,
	pub force: bool,
	pub git_tag_updates: Vec<RetargetTagResult>,
	pub provider_updates: Vec<RetargetProviderResult>,
	pub sync_provider: bool,
	pub dry_run: bool,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RetargetResult {
	pub record_commit: String,
	pub target_commit: String,
	pub force: bool,
	pub git_tag_results: Vec<RetargetTagResult>,
	pub provider_results: Vec<RetargetProviderResult>,
	pub sync_provider: bool,
	pub dry_run: bool,
}

/// Return all tag names owned by the release record, deduplicated and sorted.
#[must_use]
pub fn release_record_tag_names(record: &ReleaseRecord) -> Vec<String> {
	record
		.release_targets
		.iter()
		.filter(|target| target.tag)
		.map(|target| target.tag_name.clone())
		.collect::<BTreeSet<_>>()
		.into_iter()
		.collect()
}

/// Return tag names that correspond to outward hosted releases.
#[must_use]
pub fn release_record_release_tag_names(record: &ReleaseRecord) -> Vec<String> {
	record
		.release_targets
		.iter()
		.filter(|target| target.release)
		.map(|target| target.tag_name.clone())
		.collect::<BTreeSet<_>>()
		.into_iter()
		.collect()
}

#[derive(Debug, Error)]
pub enum ReleaseRecordError {
	#[error("no monochange release record block found")]
	NotFound,
	#[error("found multiple monochange release record blocks")]
	MultipleBlocks,
	#[error("found a release record start marker without a matching end marker")]
	MissingEndMarker,
	#[error("found a malformed release record block without a fenced json payload")]
	MissingJsonBlock,
	#[error("release record is missing required `kind`")]
	MissingKind,
	#[error("release record is missing required `schema_version`")]
	MissingSchemaVersion,
	#[error("release record uses unsupported kind `{0}`")]
	UnsupportedKind(String),
	#[error("release record uses unsupported schema version `{0}`")]
	UnsupportedSchemaVersionValue(String),
	#[error("release record schema error: {0}")]
	Schema(String),
	#[error("release record json error: {0}")]
	InvalidJson(#[from] serde_json::Error),
}

/// Result type used by release-record parsing and rendering helpers.
pub type ReleaseRecordResult<T> = Result<T, ReleaseRecordError>;

fn release_record_schema_error_to_error(
	error: monochange_schema::SchemaError,
) -> ReleaseRecordError {
	match error {
		monochange_schema::SchemaError::MissingKind => ReleaseRecordError::MissingKind,
		monochange_schema::SchemaError::UnsupportedKind { actual, .. } => {
			ReleaseRecordError::UnsupportedKind(actual)
		}
		monochange_schema::SchemaError::MissingVersion => ReleaseRecordError::MissingSchemaVersion,
		monochange_schema::SchemaError::UnsupportedVersion { actual, .. }
		| monochange_schema::SchemaError::InvalidVersion {
			version: actual, ..
		} => ReleaseRecordError::UnsupportedSchemaVersionValue(actual),
		other => ReleaseRecordError::Schema(other.to_string()),
	}
}

/// Render a `ReleaseRecord` into the reserved commit-message block format.
#[must_use = "the rendered record result must be checked"]
pub fn render_release_record_block(record: &ReleaseRecord) -> ReleaseRecordResult<String> {
	render_release_record_block_value(
		&record.kind,
		&record.schema_version,
		serde_json::to_value(record)?,
	)
}

pub(crate) fn render_release_record_block_value(
	kind: &str,
	schema_version: &str,
	raw: serde_json::Value,
) -> ReleaseRecordResult<String> {
	if kind != RELEASE_RECORD_KIND {
		return Err(ReleaseRecordError::UnsupportedKind(kind.to_string()));
	}

	if schema_version != RELEASE_RECORD_SCHEMA_VERSION {
		return Err(ReleaseRecordError::UnsupportedSchemaVersionValue(
			schema_version.to_string(),
		));
	}

	let current = monochange_schema::release_record::render_current_value(raw)
		.map_err(release_record_schema_error_to_error)?;
	let json = serde_json::to_string_pretty(&current)?;
	Ok(format!(
		"{RELEASE_RECORD_HEADING}\n\n{RELEASE_RECORD_START_MARKER}\n```json\n{json}\n```\n{RELEASE_RECORD_END_MARKER}"
	))
}

/// Migrate release-record JSON text into the current durable wire shape.
#[must_use = "the migrated release-record value must be checked"]
pub fn migrate_release_record_json_value(
	json_text: &str,
) -> ReleaseRecordResult<serde_json::Value> {
	let mut raw = serde_json::from_str::<serde_json::Value>(json_text)
		.map_err(ReleaseRecordError::InvalidJson)?;
	normalize_legacy_schema_version(&mut raw);
	let kind = raw
		.get("kind")
		.and_then(serde_json::Value::as_str)
		.ok_or(ReleaseRecordError::MissingKind)?;

	if kind != RELEASE_RECORD_KIND {
		return Err(ReleaseRecordError::UnsupportedKind(kind.to_string()));
	}

	monochange_schema::release_record::migrate_value(raw)
		.map_err(release_record_schema_error_to_error)
}

/// Parse a `ReleaseRecord` from JSON text.
#[must_use = "the parsed record result must be checked"]
pub fn parse_release_record_json(json_text: &str) -> ReleaseRecordResult<ReleaseRecord> {
	let current = migrate_release_record_json_value(json_text)?;
	serde_json::from_value(current).map_err(ReleaseRecordError::InvalidJson)
}

pub(crate) fn extract_release_record_block_json(
	commit_message: &str,
) -> ReleaseRecordResult<String> {
	let start_matches = commit_message
		.match_indices(RELEASE_RECORD_START_MARKER)
		.collect::<Vec<_>>();

	if start_matches.is_empty() {
		return Err(ReleaseRecordError::NotFound);
	}

	let end_matches = commit_message
		.match_indices(RELEASE_RECORD_END_MARKER)
		.collect::<Vec<_>>();

	if end_matches.is_empty() {
		return Err(ReleaseRecordError::MissingEndMarker);
	}

	if start_matches.len() > 1 || end_matches.len() > 1 {
		return Err(ReleaseRecordError::MultipleBlocks);
	}

	let (start_index, _) = start_matches
		.first()
		.copied()
		.unwrap_or_else(|| unreachable!("start marker count was validated"));
	let (end_index, _) = end_matches
		.first()
		.copied()
		.unwrap_or_else(|| unreachable!("end marker count was validated"));

	if end_index <= start_index {
		return Err(ReleaseRecordError::MissingEndMarker);
	}

	let block_contents =
		&commit_message[start_index + RELEASE_RECORD_START_MARKER.len()..end_index];
	extract_release_record_json(block_contents)
}

pub fn parse_release_record_block(commit_message: &str) -> ReleaseRecordResult<ReleaseRecord> {
	let json_text = extract_release_record_block_json(commit_message)?;
	parse_release_record_json(&json_text)
}

fn extract_release_record_json(block_contents: &str) -> ReleaseRecordResult<String> {
	let lines = block_contents.trim().lines().collect::<Vec<_>>();

	if lines.first().map(|line| line.trim_end()) != Some("```json") {
		return Err(ReleaseRecordError::MissingJsonBlock);
	}

	let Some(closing_index) = lines
		.iter()
		.enumerate()
		.skip(1)
		.find_map(|(index, line)| (line.trim_end() == "```").then_some(index))
	else {
		return Err(ReleaseRecordError::MissingJsonBlock);
	};

	if lines
		.iter()
		.skip(closing_index + 1)
		.any(|line| !line.trim().is_empty())
	{
		return Err(ReleaseRecordError::MissingJsonBlock);
	}
	let json = lines
		.iter()
		.skip(1)
		.take(closing_index.saturating_sub(1))
		.copied()
		.collect::<Vec<_>>()
		.join("\n");

	if json.trim().is_empty() {
		return Err(ReleaseRecordError::MissingJsonBlock);
	}

	Ok(json)
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderReleaseNotesSource {
	#[default]
	Monochange,
	#[serde(rename = "github_generated")]
	GitHubGenerated,
}

#[allow(clippy::struct_excessive_bools)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderReleaseSettings {
	/// Maximum hosted release body size. GitHub defaults to 125,000 characters;
	/// larger configured values are clamped to that provider limit.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	#[cfg_attr(feature = "schema", schemars(range(min = 1)))]
	pub max_body_chars: Option<usize>,
	#[serde(default = "default_true")]
	pub enabled: bool,
	#[serde(default)]
	pub draft: bool,
	#[serde(default)]
	pub prerelease: bool,
	#[serde(default)]
	pub generate_notes: bool,
	#[serde(default)]
	pub source: ProviderReleaseNotesSource,
	/// Named changelog output used as the hosted release body.
	#[serde(default = "default_changelog_output_name")]
	pub changelog_output: String,
	#[serde(default = "default_release_branch_patterns")]
	pub branches: Vec<String>,
	#[serde(default = "default_true")]
	pub enforce_for_tags: bool,
	#[serde(default = "default_true")]
	pub enforce_for_publish: bool,
	#[serde(default)]
	pub enforce_for_commit: bool,
	#[serde(default = "default_changeset_context_timeout_seconds")]
	#[cfg_attr(feature = "schema", schemars(range(min = 1)))]
	pub changeset_context_timeout_seconds: u64,
	#[serde(
		default,
		skip_serializing_if = "ReleaseAttestationSettings::is_default"
	)]
	pub attestations: ReleaseAttestationSettings,
}

impl Default for ProviderReleaseSettings {
	fn default() -> Self {
		Self {
			max_body_chars: None,
			enabled: true,
			draft: false,
			prerelease: false,
			generate_notes: false,
			source: ProviderReleaseNotesSource::default(),
			changelog_output: default_changelog_output_name(),
			branches: default_release_branch_patterns(),
			enforce_for_tags: true,
			enforce_for_publish: true,
			enforce_for_commit: false,
			changeset_context_timeout_seconds: default_changeset_context_timeout_seconds(),
			attestations: ReleaseAttestationSettings::default(),
		}
	}
}

#[allow(clippy::struct_excessive_bools)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderMergeRequestSettings {
	#[serde(default = "default_true")]
	pub enabled: bool,
	/// Release pull request strategy: `"rolling"` (default) refreshes one PR
	/// against `base`, whereas `"cut"` freezes a snapshot of `base` into a cut
	/// branch and opens the release PR against that cut branch.
	#[serde(
		default,
		skip_serializing_if = "ReleasePullRequestStrategy::is_rolling"
	)]
	pub strategy: ReleasePullRequestStrategy,
	#[serde(default = "default_pull_request_branch_prefix")]
	pub branch_prefix: String,
	#[serde(default = "default_pull_request_base")]
	pub base: String,
	#[serde(default = "default_pull_request_title")]
	pub title: String,
	/// Overrides the release commit subject while keeping `title` for the pull request.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub commit_subject: Option<String>,
	#[serde(default = "default_pull_request_labels")]
	pub labels: Vec<String>,
	#[serde(default)]
	pub auto_merge: bool,
	#[serde(default)]
	pub verified_commits: bool,
	/// How much of the release notes the release request body carries.
	#[serde(default)]
	pub body_style: ProviderPullRequestBodyStyle,
	/// Hard cap for the rendered release request body in characters.
	///
	/// Defaults to the provider's own limit. Raise it for self-hosted providers
	/// that accept more, or lower it to keep the review surface short.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	#[cfg_attr(feature = "schema", schemars(range(min = 1)))]
	pub max_body_chars: Option<usize>,
	/// Settings for frozen release cuts under `strategy = "cut"`.
	#[serde(default, skip_serializing_if = "CutPullRequestSettings::is_default")]
	pub cut: CutPullRequestSettings,
	/// Settings for post-release bookkeeping sync back to `base` under `strategy = "cut"`.
	#[serde(default, skip_serializing_if = "SyncPullRequestSettings::is_default")]
	pub sync: SyncPullRequestSettings,
}

/// Release pull request strategy configured under `[source.pull_requests]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ReleasePullRequestStrategy {
	/// Maintain one continuously refreshed release pull request targeting `base`.
	#[default]
	Rolling,
	/// Freeze a commit from `base` into a cut branch and open the release pull
	/// request against that cut branch so `base` never needs to pause.
	Cut,
}

impl ReleasePullRequestStrategy {
	/// Return whether this strategy is the default rolling strategy.
	#[must_use]
	pub const fn is_rolling(&self) -> bool {
		matches!(self, Self::Rolling)
	}

	/// Return whether this strategy uses frozen release cut branches.
	#[must_use]
	pub const fn is_cut(&self) -> bool {
		matches!(self, Self::Cut)
	}
}

/// When a frozen cut pull request is opened under `strategy = "cut"`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CutTrigger {
	/// Automatically open a cut PR when pending changesets exist and no cut PR
	/// is open; stay frozen while open and update only the status banner on
	/// subsequent pushes to `base`.
	#[default]
	Sticky,
	/// Open a cut PR only when invoked explicitly (for example via workflow
	/// dispatch or CLI).
	Manual,
}

/// Which commit on `base` a release cut branches from when `--from` is omitted.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CutSourceCommit {
	/// Pick the newest commit on `base` whose required checks passed.
	#[default]
	LatestGreen,
	/// Cut directly from the current tip of `base`.
	Head,
}

/// Lifecycle of the frozen cut base branch after publishing finishes.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CutBranchRetention {
	/// Delete the cut branch after publishing finishes; the git tag retains history.
	#[default]
	Delete,
	/// Retain the cut branch after publishing for backports or patch hotfixes.
	Keep,
}

/// Settings under `[source.pull_requests.cut]` for `strategy = "cut"`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CutPullRequestSettings {
	/// Branch name template for the frozen base branch created from `base`.
	#[serde(default = "default_cut_branch_template")]
	pub branch_template: String,
	/// Whether cuts open automatically on pending changesets (`sticky`) or only manually.
	#[serde(default)]
	pub trigger: CutTrigger,
	/// Commit selection policy on `base` when `--from` is omitted.
	#[serde(default)]
	pub source_commit: CutSourceCommit,
	/// Pull request comment command that authorizes re-cutting an open cut PR.
	#[serde(default = "default_cut_refresh_command")]
	pub refresh_command: String,
	/// Maintain an in-body status banner showing commits and changesets behind `base`.
	#[serde(default = "default_true")]
	pub status_banner: bool,
	/// Whether the cut branch is deleted or retained after publishing completes.
	#[serde(default)]
	pub retention: CutBranchRetention,
}

impl CutPullRequestSettings {
	/// Return whether every cut setting matches its default value.
	#[must_use]
	pub fn is_default(&self) -> bool {
		*self == Self::default()
	}
}

impl Default for CutPullRequestSettings {
	fn default() -> Self {
		Self {
			branch_template: default_cut_branch_template(),
			trigger: CutTrigger::default(),
			source_commit: CutSourceCommit::default(),
			refresh_command: default_cut_refresh_command(),
			status_banner: true,
			retention: CutBranchRetention::default(),
		}
	}
}

/// How published release bookkeeping flows back to `base` under `strategy = "cut"`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SyncMode {
	/// Replay consumed changeset deletions, changelogs, release records, manifest
	/// versions, and freshly regenerated lockfiles onto `base` in one coalesced PR.
	#[default]
	SemanticPr,
	/// Sync only consumed changeset deletions, changelogs, and release records,
	/// leaving manifests and lockfiles untouched (pair with `version_source = "tag"`).
	BookkeepingOnly,
	/// Build the clean sync tree as a two-parent bridge commit `(base_head, C_rel)`
	/// so merging the sync PR puts the release tag into `git log` on `base`.
	MergePr,
	/// Do not open a sync pull request; rely on tag-aware planning.
	None,
}

impl std::str::FromStr for SyncMode {
	type Err = MonochangeError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value.trim() {
			"semantic_pr" => Ok(Self::SemanticPr),
			"bookkeeping_only" => Ok(Self::BookkeepingOnly),
			"merge_pr" => Ok(Self::MergePr),
			"none" => Ok(Self::None),
			other => {
				Err(MonochangeError::Config(format!(
					"invalid sync mode `{other}`; expected one of: semantic_pr, bookkeeping_only, merge_pr, none"
				)))
			}
		}
	}
}

/// Settings under `[source.pull_requests.sync]` for post-release bookkeeping sync.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct SyncPullRequestSettings {
	/// How published release bookkeeping is reconciled onto `base`.
	#[serde(default)]
	pub mode: SyncMode,
	/// Head branch used for the coalesced sync pull request.
	#[serde(default = "default_sync_branch")]
	pub branch: String,
	/// Pull request title template for the sync pull request.
	#[serde(default = "default_sync_title")]
	pub title: String,
	/// Labels applied to the sync pull request.
	#[serde(default = "default_sync_labels")]
	pub labels: Vec<String>,
	/// Whether to enable provider auto-merge on the sync pull request.
	#[serde(default = "default_true")]
	pub auto_merge: bool,
}

impl SyncPullRequestSettings {
	/// Return whether every sync setting matches its default value.
	#[must_use]
	pub fn is_default(&self) -> bool {
		*self == Self::default()
	}
}

impl Default for SyncPullRequestSettings {
	fn default() -> Self {
		Self {
			mode: SyncMode::default(),
			branch: default_sync_branch(),
			title: default_sync_title(),
			labels: default_sync_labels(),
			auto_merge: true,
		}
	}
}

fn default_cut_branch_template() -> String {
	"release/{{ cut_id }}".to_string()
}

fn default_cut_refresh_command() -> String {
	"/refresh".to_string()
}

fn default_sync_branch() -> String {
	"monochange/sync-release".to_string()
}

fn default_sync_title() -> String {
	"chore(release): sync {{ cut_id }} to {{ base }}".to_string()
}

fn default_sync_labels() -> Vec<String> {
	vec![
		"release".to_string(),
		"automated".to_string(),
		"release-sync".to_string(),
	]
}

/// How much of the release notes a provider release request body carries.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProviderPullRequestBodyStyle {
	/// Inline the release notes for every outward target, bounded by the body cap.
	#[default]
	Full,
	/// Render only the prepared-release header, the target list, and the changelog
	/// paths, leaving the notes to the changelog files and the hosted release body.
	Summary,
}

impl ProviderMergeRequestSettings {
	/// Returns the commit subject for the release commit, falling back to `title`.
	#[must_use]
	pub fn effective_commit_subject(&self) -> String {
		self.commit_subject
			.clone()
			.unwrap_or_else(|| self.title.clone())
	}

	/// Resolve the body cap for one provider.
	///
	/// The configured value always wins; otherwise the provider's own limit
	/// applies, and providers without a known limit stay unbounded.
	#[must_use]
	pub fn effective_max_body_chars(&self, provider: SourceProvider) -> Option<usize> {
		self.max_body_chars
			.or_else(|| provider.default_max_body_chars())
	}
}

impl Default for ProviderMergeRequestSettings {
	fn default() -> Self {
		Self {
			enabled: true,
			strategy: ReleasePullRequestStrategy::default(),
			branch_prefix: default_pull_request_branch_prefix(),
			base: default_pull_request_base(),
			title: default_pull_request_title(),
			commit_subject: None,
			labels: default_pull_request_labels(),
			auto_merge: false,
			verified_commits: false,
			body_style: ProviderPullRequestBodyStyle::default(),
			max_body_chars: None,
			cut: CutPullRequestSettings::default(),
			sync: SyncPullRequestSettings::default(),
		}
	}
}

#[allow(clippy::struct_excessive_bools)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangesetAffectedSettings {
	#[serde(default = "default_true")]
	pub enabled: bool,
	#[serde(default = "default_true")]
	pub required: bool,
	#[serde(default)]
	pub skip_labels: Vec<String>,
	#[serde(default = "default_true")]
	pub comment_on_failure: bool,
	#[serde(default)]
	pub changed_paths: Vec<String>,
	#[serde(default)]
	pub ignored_paths: Vec<String>,
}

impl Default for ChangesetAffectedSettings {
	fn default() -> Self {
		Self {
			enabled: true,
			required: true,
			skip_labels: Vec::new(),
			comment_on_failure: true,
			changed_paths: Vec::new(),
			ignored_paths: Vec::new(),
		}
	}
}

/// Pull-request label policy for `monochange change classify`.
///
/// Classification describes the compatibility impact of pending work. A pull
/// request that only bumps versions, such as the release request monochange
/// opens itself, has no such pending work, so classifying it produces noise.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangesetClassificationSettings {
	/// Pull-request labels that skip classification entirely. When any label on
	/// the pull request matches an entry here, the command reports a skipped
	/// result instead of analyzing packages.
	///
	/// Defaults to `["release"]` so the release pull request monochange opens is
	/// not classified. Set this to `[]` to always classify.
	#[serde(default = "default_classification_skip_labels")]
	pub skip_labels: Vec<String>,
}

fn default_classification_skip_labels() -> Vec<String> {
	vec!["release".to_string()]
}

impl Default for ChangesetClassificationSettings {
	fn default() -> Self {
		Self {
			skip_labels: default_classification_skip_labels(),
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct ChangesetSettings {
	#[serde(default)]
	pub affected: ChangesetAffectedSettings,
	#[serde(default)]
	pub classification: ChangesetClassificationSettings,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangesetPolicyStatus {
	Passed,
	Failed,
	Skipped,
	NotRequired,
}

impl ChangesetPolicyStatus {
	/// Return the canonical serialized name for the policy status.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Passed => "passed",
			Self::Failed => "failed",
			Self::Skipped => "skipped",
			Self::NotRequired => "not_required",
		}
	}
}

impl fmt::Display for ChangesetPolicyStatus {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

fn default_release_branch_patterns() -> Vec<String> {
	vec!["main".to_string()]
}

fn default_changeset_context_timeout_seconds() -> u64 {
	120
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ChangesetPolicyEvaluation {
	pub status: ChangesetPolicyStatus,
	pub required: bool,
	#[serde(default)]
	pub enforce: bool,
	pub summary: String,
	#[serde(default)]
	pub comment: Option<String>,
	#[serde(default)]
	pub labels: Vec<String>,
	#[serde(default)]
	pub matched_skip_labels: Vec<String>,
	#[serde(default)]
	pub changed_paths: Vec<String>,
	#[serde(default)]
	pub matched_paths: Vec<String>,
	#[serde(default)]
	pub ignored_paths: Vec<String>,
	#[serde(default)]
	pub changeset_paths: Vec<String>,
	#[serde(default)]
	pub affected_package_ids: Vec<String>,
	#[serde(default)]
	pub covered_package_ids: Vec<String>,
	#[serde(default)]
	pub uncovered_package_ids: Vec<String>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub warnings: Vec<String>,
	#[serde(default)]
	pub errors: Vec<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
pub enum SourceProvider {
	#[default]
	#[serde(rename = "github")]
	GitHub,
	#[serde(rename = "gitlab")]
	GitLab,
	#[serde(rename = "gitea")]
	Gitea,
	#[serde(rename = "forgejo")]
	Forgejo,
}

impl SourceProvider {
	/// Return the canonical serialized name for the source provider.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::GitHub => "github",
			Self::GitLab => "gitlab",
			Self::Gitea => "gitea",
			Self::Forgejo => "forgejo",
		}
	}

	/// Return the default hostname for a provider.
	///
	/// Returns e.g. `github.com` for GitHub or `gitlab.com` for GitLab.
	#[must_use]
	pub fn default_host(self) -> &'static str {
		match self {
			Self::GitHub => "github.com",
			Self::GitLab => "gitlab.com",
			Self::Gitea => "gitea.com",
			Self::Forgejo => "forgejo.com",
		}
	}

	/// Return the provider's own character limit for a release request body.
	///
	/// GitHub rejects a pull request body above 65536 characters on create, so
	/// that limit is enforced even when the repository configures nothing.
	/// GitLab, Gitea, and Forgejo document no comparable body limit, so they
	/// stay unbounded unless `[source.pull_requests].max_body_chars` is set.
	#[must_use]
	pub fn default_max_body_chars(self) -> Option<usize> {
		match self {
			Self::GitHub => Some(GITHUB_PULL_REQUEST_BODY_LIMIT),
			Self::GitLab | Self::Gitea | Self::Forgejo => None,
		}
	}
}

/// Character limit GitHub applies to a pull request body on the create call.
///
/// The limit is enforced here rather than only reported by the API because the
/// update call accepts far more, letting a long-lived release pull request grow
/// past the cap and then block the create call that replaces it.
pub const GITHUB_PULL_REQUEST_BODY_LIMIT: usize = 65_536;

impl fmt::Display for SourceProvider {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct SourceCapabilities {
	pub draft_releases: bool,
	pub prereleases: bool,
	pub generated_release_notes: bool,
	pub auto_merge_change_requests: bool,
	pub released_issue_comments: bool,
	pub requires_host: bool,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct SourceConfiguration {
	#[serde(default)]
	pub provider: SourceProvider,
	pub owner: String,
	pub repo: String,
	#[serde(default)]
	pub host: Option<String>,
	#[serde(default)]
	pub api_url: Option<String>,
	#[serde(default)]
	pub releases: ProviderReleaseSettings,
	#[serde(default)]
	pub pull_requests: ProviderMergeRequestSettings,
}

impl SourceConfiguration {
	/// Build the canonical repository URL from the source configuration.
	///
	/// Returns e.g. `https://github.com/monochange/monochange` for GitHub, or
	/// `https://gitlab.com/owner/repo` for GitLab. Self-hosted instances use the
	/// configured `host` field.
	#[must_use]
	pub fn repository_url(&self) -> String {
		let host = self
			.host
			.as_deref()
			.unwrap_or_else(|| self.provider.default_host());
		format!("https://{host}/{}/{}", self.owner, self.repo)
	}

	/// Return the default branch name for the repository.
	///
	/// Falls back to `"main"` when no pull request base is configured.
	#[must_use]
	pub fn default_branch(&self) -> &str {
		if self.pull_requests.base.is_empty() {
			"main"
		} else {
			&self.pull_requests.base
		}
	}
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct HostedSourceFeatures {
	pub batched_changeset_context_lookup: bool,
	pub released_issue_comments: bool,
	pub release_retarget_sync: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedIssueCommentPlan {
	pub repository: String,
	pub issue_id: String,
	pub issue_url: Option<String>,
	pub body: String,
	#[serde(default)]
	pub close: bool,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostedIssueCommentOperation {
	Created,
	SkippedExisting,
	/// The referenced issue no longer exists (deleted or private), so no
	/// comment was posted and no close was attempted.
	SkippedMissing,
	Closed,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedIssueCommentOutcome {
	pub repository: String,
	pub issue_id: String,
	pub operation: HostedIssueCommentOperation,
	pub url: Option<String>,
}

/// Summary of an active open cut pull request discovered on the source host.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ActiveCutPullRequest {
	pub number: u64,
	pub head_branch: String,
	pub base_branch: String,
	pub title: String,
	pub body: String,
	pub url: String,
	pub head_sha: Option<String>,
}

#[async_trait::async_trait]
pub trait HostedSourceAdapter: Sync {
	fn provider(&self) -> SourceProvider;

	fn features(&self) -> HostedSourceFeatures {
		HostedSourceFeatures::default()
	}

	fn tag_url(&self, _source: &SourceConfiguration, _tag_name: &str) -> String {
		String::new()
	}

	fn compare_url(
		&self,
		_source: &SourceConfiguration,
		_previous_tag: &str,
		_current_tag: &str,
	) -> String {
		String::new()
	}

	fn build_release_requests(
		&self,
		_source: &SourceConfiguration,
		_manifest: &ReleaseManifest,
	) -> Vec<SourceReleaseRequest> {
		Vec::new()
	}

	fn build_release_pull_request_request(
		&self,
		_source: &SourceConfiguration,
		_manifest: &ReleaseManifest,
	) -> SourceChangeRequest {
		unimplemented!(
			"release pull request planning is not supported for {}",
			self.provider()
		)
	}

	fn annotate_changeset_context(
		&self,
		source: &SourceConfiguration,
		changesets: &mut [PreparedChangeset],
	);

	async fn enrich_changeset_context(
		&self,
		source: &SourceConfiguration,
		changesets: &mut [PreparedChangeset],
	) {
		self.annotate_changeset_context(source, changesets);
	}

	fn plan_released_issue_comments(
		&self,
		_source: &SourceConfiguration,
		_manifest: &ReleaseManifest,
	) -> Vec<HostedIssueCommentPlan> {
		Vec::new()
	}

	async fn comment_released_issues(
		&self,
		source: &SourceConfiguration,
		manifest: &ReleaseManifest,
	) -> MonochangeResult<Vec<HostedIssueCommentOutcome>> {
		let plans = self.plan_released_issue_comments(source, manifest);

		if plans.is_empty() {
			return Ok(Vec::new());
		}

		self.comment_released_issues_with_plans(source, &plans)
			.await
	}

	/// Post release comments for the given plans, honoring the `close` flag of
	/// every plan as adjusted by the caller (for example via
	/// `--auto-close-issues`).
	async fn comment_released_issues_with_plans(
		&self,
		_source: &SourceConfiguration,
		_plans: &[HostedIssueCommentPlan],
	) -> MonochangeResult<Vec<HostedIssueCommentOutcome>> {
		Err(MonochangeError::Config(format!(
			"released issue comments are not yet supported for {}",
			self.provider()
		)))
	}

	fn plan_retargeted_releases(
		&self,
		tag_results: &[RetargetTagResult],
	) -> Vec<RetargetProviderResult> {
		let provider = self.provider();
		let supports_sync = self.features().release_retarget_sync;
		tag_results
			.iter()
			.map(|update| {
				RetargetProviderResult {
					provider,
					tag_name: update.tag_name.clone(),
					target_commit: update.to_commit.clone(),

					operation: if supports_sync {
						RetargetProviderOperation::Planned
					} else {
						RetargetProviderOperation::Unsupported
					},

					url: None,
					message: (!supports_sync).then_some(format!(
						"provider sync is not yet supported for {provider} release retargeting"
					)),
				}
			})
			.collect()
	}

	async fn sync_retargeted_releases(
		&self,
		source: &SourceConfiguration,
		tag_results: &[RetargetTagResult],
		dry_run: bool,
	) -> MonochangeResult<Vec<RetargetProviderResult>> {
		if dry_run {
			return Ok(self.plan_retargeted_releases(tag_results));
		}

		Err(MonochangeError::Config(format!(
			"provider sync is not yet supported for {} release retargeting",
			source.provider
		)))
	}
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SourceReleaseRequest {
	pub provider: SourceProvider,
	pub repository: String,
	pub owner: String,
	pub repo: String,
	pub target_id: String,
	pub target_kind: ReleaseOwnerKind,
	pub tag_name: String,
	pub name: String,
	pub body: Option<String>,
	pub draft: bool,
	pub prerelease: bool,
	pub generate_release_notes: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceReleaseOperation {
	Created,
	Updated,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SourceReleaseOutcome {
	pub provider: SourceProvider,
	pub repository: String,
	pub tag_name: String,
	pub operation: SourceReleaseOperation,
	pub url: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CommitMessage {
	pub subject: String,
	#[serde(default)]
	pub body: Option<String>,
}

/// How a `CommitRelease` step writes the release commit.
///
/// The default `Local` backend keeps the existing behaviour: stage and commit
/// release files with the local git client. The `Hosted` backend sends the
/// prepared release files to the monochange app so the monochange GitHub App
/// creates a verified commit that triggers repository workflows.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseBackend {
	/// Stage and commit release files with the local git client.
	#[default]
	Local,
	/// Send prepared release files to the monochange app, which commits
	/// through the monochange GitHub App installation.
	Hosted,
}

impl std::str::FromStr for ReleaseBackend {
	type Err = MonochangeError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value {
			"local" => Ok(Self::Local),
			"hosted" => Ok(Self::Hosted),
			other => {
				Err(MonochangeError::Config(format!(
					"invalid commit backend `{other}`; expected `local` or `hosted`"
				)))
			}
		}
	}
}

/// How the hosted `CommitRelease` backend authenticates to the monochange app.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostedCommitAuth {
	/// Prefer a GitHub Actions OIDC token and fall back to `MONOCHANGE_TOKEN`.
	#[default]
	Auto,
	/// Require a GitHub Actions OIDC token.
	Oidc,
	/// Require the `MONOCHANGE_TOKEN` secret.
	Token,
}

impl std::str::FromStr for HostedCommitAuth {
	type Err = MonochangeError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value {
			"auto" => Ok(Self::Auto),
			"oidc" => Ok(Self::Oidc),
			"token" => Ok(Self::Token),
			other => {
				Err(MonochangeError::Config(format!(
					"invalid hosted auth `{other}`; expected `auto`, `oidc`, or `token`"
				)))
			}
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SourceChangeRequest {
	pub provider: SourceProvider,
	pub repository: String,
	pub owner: String,
	pub repo: String,
	pub base_branch: String,
	pub head_branch: String,
	pub title: String,
	pub body: String,
	pub labels: Vec<String>,
	pub auto_merge: bool,
	pub commit_message: CommitMessage,
	/// Set when the rendered body was shortened to stay inside the provider limit.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub body_truncation: Option<SourceChangeRequestBodyTruncation>,
}

/// Records that a release request body was shortened to fit a provider limit.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SourceChangeRequestBodyTruncation {
	/// Character limit that was applied.
	pub max_chars: usize,
	/// Length of the body before it was shortened.
	pub original_chars: usize,
	/// Number of release-note entries dropped from the end of the body.
	pub dropped_entries: usize,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceChangeRequestOperation {
	Created,
	Updated,
	Skipped,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SourceChangeRequestOutcome {
	pub provider: SourceProvider,
	pub repository: String,
	pub number: u64,
	pub head_branch: String,
	pub operation: SourceChangeRequestOperation,
	pub url: Option<String>,
}

/// A request for the monochange app to create a release commit through the
/// monochange GitHub App installation on the caller's repository.
///
/// The CLI still computes the release locally: it uploads the release files
/// as a git tree with the workflow's own token (or, without one, sends their
/// contents in `files`), resolves the target branch and the commit the files
/// were prepared against, and posts this compact request so the server can
/// create the commit remotely without a local checkout.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedCommitRequest {
	/// Source provider for the repository. Only `github` is hosted today.
	pub provider: String,
	/// Repository owner, e.g. `monochange`.
	pub owner: String,
	/// Repository name, e.g. `monochange`.
	pub repository: String,
	/// Release branch the commit must land on, e.g. `monochange/release/release`.
	pub branch: String,
	/// Branch the release was prepared from, e.g. `main`.
	///
	/// The server only replaces an existing release branch while `base_commit`
	/// is still the head of this branch, so a stale run never overwrites the
	/// release prepared by a newer one. Older clients omit it and can only
	/// create the release branch or fast-forward it from `base_commit`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub base_branch: Option<String>,
	/// Commit SHA the files were prepared from and the release commit's parent.
	pub base_commit: String,
	/// Release commit subject, e.g. `chore(release): prepare release`.
	pub subject: String,
	/// Release commit body.
	#[serde(default)]
	pub body: String,
	/// Release-managed files to commit. A `None` content deletes the path.
	///
	/// Empty when [`tree`](Self::tree) is set: the files were already
	/// uploaded to the repository by the workflow. Servers that predate
	/// `tree` require this field, so they reject a tree request instead of
	/// committing an empty change.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub files: Vec<HostedCommitFile>,
	/// Git tree the workflow already created in the repository with its own
	/// `GITHUB_TOKEN`, layered on `base_commit`.
	///
	/// When set, the server skips uploading blobs and building a tree and
	/// only creates the commit and moves the release branch, so the request
	/// carries no file contents.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub tree: Option<String>,
	/// Whether this request is a dry run; the server validates without writing.
	#[serde(default)]
	pub dry_run: bool,
	/// Idempotency key for safe retries, e.g. `owner/repo:run-id:attempt:command`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub idempotency_key: Option<String>,
	/// Frozen cut base branch created or updated at `base_commit` before moving
	/// `branch` to the new release commit (used under `strategy = "cut"`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cut_base_branch: Option<String>,
	/// Additional parent commit SHAs beyond `base_commit` (used for two-parent
	/// semantic merge-back bridge commits under `sync.mode = "merge_pr"`).
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub additional_parents: Vec<String>,
	/// Allow `base_commit` to be any ancestor of `base_branch` rather than its
	/// exact current tip (used for frozen release cuts while `main` keeps moving).
	#[serde(default, skip_serializing_if = "bool_is_false")]
	pub allow_base_ancestor: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn bool_is_false(value: &bool) -> bool {
	!*value
}

/// One release-managed file inside a [`HostedCommitRequest`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedCommitFile {
	/// Repository-relative path with forward slashes.
	pub path: String,
	/// File contents; `None` deletes the path from the commit.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub content: Option<String>,
}

/// The monochange app's response to a [`HostedCommitRequest`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedCommitResponse {
	/// SHA of the commit the monochange GitHub App created.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub commit: Option<String>,
	/// Whether GitHub reports the commit as verified.
	#[serde(default)]
	pub verified: bool,
	/// Machine-readable server status, e.g. `completed` or `dry_run`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub status: Option<String>,
	/// Human-readable explanation for failures or skipped verification.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub message: Option<String>,
}

/// A request for the monochange app to open or refresh the release pull
/// request through the monochange GitHub App installation.
///
/// The CLI computes the full `SourceChangeRequest` locally (title, rendered
/// body, labels, base and head branch) and posts it; the server only needs to
/// create or update the pull request with its installation token.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedReleaseRequest {
	/// The locally computed change request to publish.
	pub request: SourceChangeRequest,
	/// Paths the commit tracked, reported back for CLI output.
	#[serde(default)]
	pub tracked_paths: Vec<String>,
	/// Whether this request is a dry run.
	#[serde(default)]
	pub dry_run: bool,
	/// Patch only the status banner of an existing open pull request without
	/// creating a new pull request or changing branch refs.
	#[serde(default, skip_serializing_if = "bool_is_false")]
	pub banner_only: bool,
	/// Optional pull request number to close as superseded after opening or
	/// updating the replacement cut pull request (for example when `/refresh`
	/// changes the versioned cut branch name).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub supersede_pr_number: Option<u64>,
}

/// The monochange app's response to a [`HostedReleaseRequest`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedReleaseResponse {
	/// Pull request number, when a pull request exists.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub number: Option<u64>,
	/// Whether the pull request was created, updated, or skipped.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub operation: Option<SourceChangeRequestOperation>,
	/// Pull request URL.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub url: Option<String>,
	/// Head branch the pull request tracks.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub head_branch: Option<String>,
	/// Human-readable explanation for failures.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub message: Option<String>,
}

/// A request for the monochange app to dispatch a GitHub Actions workflow
/// through the monochange GitHub App installation.
///
/// The app authorizes the caller against the installation that owns both the
/// calling repository and the target repository, so a workflow in one
/// organisation repository can trigger a release in another without a
/// personal access token.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedWorkflowDispatchRequest {
	/// Source provider for the target repository. Only `github` is hosted today.
	pub provider: String,
	/// Repository owner, e.g. `monochange`.
	pub owner: String,
	/// Repository name, e.g. `actions`.
	pub repository: String,
	/// Workflow file name or numeric workflow id, e.g. `release.yml`.
	pub workflow: String,
	/// Git ref to run the workflow from, e.g. `main` or a tag.
	#[serde(rename = "ref")]
	pub git_ref: String,
	/// Workflow inputs keyed by the names declared in the workflow.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub inputs: BTreeMap<String, String>,
	/// Whether this request is a dry run; the server validates without dispatching.
	#[serde(default)]
	pub dry_run: bool,
}

/// The monochange app's response to a [`HostedWorkflowDispatchRequest`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HostedWorkflowDispatchResponse {
	/// Machine-readable server status, e.g. `dispatched` or `dry_run`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub status: Option<String>,
	/// Workflow file name or id that was dispatched.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub workflow: Option<String>,
	/// Git ref the workflow was dispatched from.
	#[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
	pub git_ref: Option<String>,
	/// Human-readable explanation for failures or skipped dispatch.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub message: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct EffectiveReleaseIdentity {
	pub owner_id: String,
	pub owner_kind: ReleaseOwnerKind,
	pub group_id: Option<String>,
	pub tag: bool,
	pub release: bool,
	pub version_format: VersionFormat,
	pub members: Vec<String>,
	/// Where member packages read their current release version from.
	#[serde(default)]
	pub version_source: VersionSource,
	/// Version used as the release baseline when `version_source` is `tag` and
	/// no matching release tag exists yet.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub initial_version: Option<Version>,
	/// Floating tag aliases moved to every non-prerelease release tag.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub floating_tags: Vec<FloatingTagFormat>,
	/// Cap for classified release bumps across this identity.
	pub bump_ceiling: Option<BumpSeverity>,
	/// Whether the changeset policy enforces classified bumps.
	pub classification_enforced: bool,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PrereleaseNumbering {
	#[default]
	Increment,
	Date,
	Datetime,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PrereleaseBase {
	#[default]
	Planned,
	CurrentStable,
	Fixed,
}

fn default_prerelease_channel() -> String {
	"alpha".to_string()
}

fn default_prerelease_keep_changesets() -> bool {
	true
}

fn default_prerelease_release_notes() -> bool {
	true
}

fn default_prerelease_write_manifests() -> bool {
	true
}

#[allow(clippy::struct_excessive_bools)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PrereleaseConfiguration {
	#[serde(default)]
	pub enabled: bool,
	#[serde(default = "default_prerelease_channel")]
	pub channel: String,
	#[serde(default)]
	pub numbering: PrereleaseNumbering,
	/// Starting counter for `numbering = "increment"` (defaults to `0`, producing
	/// `<channel>.0`, `<channel>.1`, ...; set to `1` for `<channel>.1`, `<channel>.2`, ...).
	#[serde(default)]
	pub start_number: u64,
	#[serde(default)]
	pub branches: Vec<String>,
	#[serde(default)]
	pub base: PrereleaseBase,
	#[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
	#[serde(default)]
	pub base_version: Option<Version>,
	#[serde(default = "default_prerelease_keep_changesets")]
	pub keep_changesets: bool,
	#[serde(default)]
	pub changelog: bool,
	#[serde(default = "default_prerelease_release_notes")]
	pub release_notes: bool,
	#[serde(default)]
	pub publish_packages: bool,
	#[serde(default = "default_prerelease_write_manifests")]
	pub write_manifests: bool,
}

impl Default for PrereleaseConfiguration {
	fn default() -> Self {
		Self {
			enabled: false,
			channel: default_prerelease_channel(),
			numbering: PrereleaseNumbering::default(),
			start_number: 0,
			branches: Vec::new(),
			base: PrereleaseBase::default(),
			base_version: None,
			keep_changesets: default_prerelease_keep_changesets(),
			changelog: false,
			release_notes: default_prerelease_release_notes(),
			publish_packages: false,
			write_manifests: default_prerelease_write_manifests(),
		}
	}
}

impl PrereleaseConfiguration {
	/// Return `true` when two prerelease configurations belong to the same release lane.
	///
	/// Two disabled configurations share the normal stable lane regardless of unused
	/// prerelease settings. Two enabled configurations share a lane only when their
	/// effective prerelease behavior matches.
	#[must_use]
	pub fn shares_release_lane(&self, other: &Self) -> bool {
		if !self.enabled && !other.enabled {
			return true;
		}
		if self.enabled != other.enabled {
			return false;
		}
		self.channel.eq_ignore_ascii_case(&other.channel)
			&& self.numbering == other.numbering
			&& self.start_number == other.start_number
			&& self.base == other.base
			&& self.base_version == other.base_version
			&& self.keep_changesets == other.keep_changesets
			&& self.changelog == other.changelog
			&& self.release_notes == other.release_notes
			&& self.publish_packages == other.publish_packages
			&& self.write_manifests == other.write_manifests
	}
}

/// Return `true` when `version` parses as a `SemVer` prerelease version.
#[must_use]
pub fn is_prerelease_version(version: &str) -> bool {
	Version::parse(version).is_ok_and(|parsed| !parsed.pre.is_empty())
}

/// Extract a registry dist-tag (such as `"rc"`, `"alpha"`, or `"beta"`) for a
/// `SemVer` prerelease version, returning `None` for stable versions.
///
/// Falls back to `"next"` when the prerelease identifier has no leading
/// alphabetic segment (for example `1.0.0-0`).
#[must_use]
pub fn prerelease_dist_tag(version: &str) -> Option<String> {
	let parsed = Version::parse(version).ok()?;
	if parsed.pre.is_empty() {
		return None;
	}
	let candidate = parsed
		.pre
		.as_str()
		.split('.')
		.next()
		.unwrap_or_default()
		.trim();
	if !candidate.is_empty() && candidate.chars().any(|ch| ch.is_ascii_alphabetic()) {
		Some(candidate.to_ascii_lowercase())
	} else {
		Some("next".to_string())
	}
}

/// Partial prerelease configuration override layered onto workspace, group, or
/// package settings (from `monochange.toml` or `.monochange/overrides.toml`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrereleaseOverride {
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub enabled: Option<bool>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub channel: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub numbering: Option<PrereleaseNumbering>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub start_number: Option<u64>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub branches: Option<Vec<String>>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub base: Option<PrereleaseBase>,
	#[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub base_version: Option<Version>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub keep_changesets: Option<bool>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub changelog: Option<bool>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub release_notes: Option<bool>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub publish_packages: Option<bool>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub write_manifests: Option<bool>,
}

impl PrereleaseOverride {
	/// Layer `higher_priority` onto `self`, preferring set fields from `higher_priority`.
	#[must_use]
	pub fn merge(&self, higher_priority: &Self) -> Self {
		let base = higher_priority.base.or(self.base);
		let base_version = if higher_priority.base_version.is_some() {
			higher_priority.base_version.clone()
		} else if matches!(
			higher_priority.base,
			Some(PrereleaseBase::Planned | PrereleaseBase::CurrentStable)
		) {
			None
		} else {
			self.base_version.clone()
		};
		Self {
			enabled: higher_priority.enabled.or(self.enabled),
			channel: higher_priority
				.channel
				.clone()
				.or_else(|| self.channel.clone()),
			numbering: higher_priority.numbering.or(self.numbering),
			start_number: higher_priority.start_number.or(self.start_number),
			branches: higher_priority
				.branches
				.clone()
				.or_else(|| self.branches.clone()),
			base,
			base_version,
			keep_changesets: higher_priority.keep_changesets.or(self.keep_changesets),
			changelog: higher_priority.changelog.or(self.changelog),
			release_notes: higher_priority.release_notes.or(self.release_notes),
			publish_packages: higher_priority.publish_packages.or(self.publish_packages),
			write_manifests: higher_priority.write_manifests.or(self.write_manifests),
		}
	}

	/// Resolve this override on top of `base`.
	///
	/// When `enabled` is omitted on a present override, it defaults to `true` so
	/// declaring `[package.<id>.prerelease]` with `channel = "rc"` enables prerelease
	/// mode without redundant boilerplate. Set `enabled = false` (or `prerelease = false`)
	/// to explicitly opt out.
	#[must_use]
	pub fn apply_to(&self, base: &PrereleaseConfiguration) -> PrereleaseConfiguration {
		let resolved_base = self.base.unwrap_or(base.base);
		let base_version = if self.base_version.is_some() {
			self.base_version.clone()
		} else if matches!(
			self.base,
			Some(PrereleaseBase::Planned | PrereleaseBase::CurrentStable)
		) {
			None
		} else {
			base.base_version.clone()
		};
		PrereleaseConfiguration {
			enabled: self.enabled.unwrap_or(true),
			channel: self.channel.clone().unwrap_or_else(|| base.channel.clone()),
			numbering: self.numbering.unwrap_or(base.numbering),
			start_number: self.start_number.unwrap_or(base.start_number),
			branches: self
				.branches
				.clone()
				.unwrap_or_else(|| base.branches.clone()),
			base: resolved_base,
			base_version,
			keep_changesets: self.keep_changesets.unwrap_or(base.keep_changesets),
			changelog: self.changelog.unwrap_or(base.changelog),
			release_notes: self.release_notes.unwrap_or(base.release_notes),
			publish_packages: self.publish_packages.unwrap_or(base.publish_packages),
			write_manifests: self.write_manifests.unwrap_or(base.write_manifests),
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceConfiguration {
	pub root_path: PathBuf,
	pub defaults: WorkspaceDefaults,
	pub changelog: ChangelogSettings,
	pub prerelease: PrereleaseConfiguration,
	pub packages: Vec<PackageDefinition>,
	pub groups: Vec<GroupDefinition>,
	pub cli: Vec<CliCommandDefinition>,
	pub changesets: ChangesetSettings,
	pub source: Option<SourceConfiguration>,
	/// Reusable display-label schemes referenced by `[package.<id>].display_version`.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub version_schemes: BTreeMap<String, versioning::VersionSchemeDefinition>,
	#[cfg_attr(feature = "schema", schemars(skip))]
	pub lints: lint::WorkspaceLintSettings,
	pub cargo: EcosystemSettings,
	pub npm: EcosystemSettings,
	pub deno: EcosystemSettings,
	pub dart: EcosystemSettings,
	pub python: EcosystemSettings,
	pub go: EcosystemSettings,
	#[serde(default)]
	pub swift: EcosystemSettings,
	#[serde(default)]
	pub cocoapods: EcosystemSettings,
	#[serde(default)]
	pub gradle: EcosystemSettings,
}

impl WorkspaceConfiguration {
	/// Look up a configured package by its package id.
	#[must_use]
	pub fn package_by_id(&self, package_id: &str) -> Option<&PackageDefinition> {
		self.packages
			.iter()
			.find(|package| package.id == package_id)
	}

	/// The `[ecosystems.<id>]` settings for an ecosystem.
	#[must_use]
	pub fn ecosystem_settings(&self, ecosystem: Ecosystem) -> &EcosystemSettings {
		match ecosystem {
			Ecosystem::Cargo => &self.cargo,
			Ecosystem::Npm => &self.npm,
			Ecosystem::Deno => &self.deno,
			Ecosystem::Dart => &self.dart,
			Ecosystem::Python => &self.python,
			Ecosystem::Go => &self.go,
			Ecosystem::Swift => &self.swift,
			Ecosystem::CocoaPods => &self.cocoapods,
			Ecosystem::Gradle => &self.gradle,
		}
	}

	/// Look up a configured group by its group id.
	#[must_use]
	pub fn group_by_id(&self, group_id: &str) -> Option<&GroupDefinition> {
		self.groups.iter().find(|group| group.id == group_id)
	}

	/// Return the configured group that directly owns `package_id`, if any.
	#[must_use]
	pub fn group_for_package(&self, package_id: &str) -> Option<&GroupDefinition> {
		self.groups
			.iter()
			.find(|group| group.packages.iter().any(|member| member == package_id))
	}

	/// Resolve the effective prerelease configuration for a group, falling back
	/// to the workspace-wide `[prerelease]` configuration.
	#[must_use]
	pub fn effective_group_prerelease(&self, group_id: &str) -> PrereleaseConfiguration {
		self.group_by_id(group_id)
			.and_then(|group| group.prerelease.as_ref())
			.map_or_else(
				|| self.prerelease.clone(),
				|override_cfg| override_cfg.apply_to(&self.prerelease),
			)
	}

	/// Resolve the effective prerelease configuration for a package.
	///
	/// Precedence (most specific first): package override → owning group override →
	/// workspace `[prerelease]`.
	#[must_use]
	pub fn effective_package_prerelease(&self, package_id: &str) -> PrereleaseConfiguration {
		let inherited = self.group_for_package(package_id).map_or_else(
			|| self.prerelease.clone(),
			|group| self.effective_group_prerelease(&group.id),
		);
		match self
			.package_by_id(package_id)
			.and_then(|package| package.prerelease.as_ref())
		{
			Some(override_cfg) => override_cfg.apply_to(&inherited),
			None => inherited,
		}
	}

	/// Return `true` when prerelease mode is enabled at the workspace level or
	/// for any configured package or group.
	#[must_use]
	pub fn has_any_prerelease_enabled(&self) -> bool {
		self.prerelease.enabled
			|| self.groups.iter().any(|group| {
				group
					.prerelease
					.as_ref()
					.is_some_and(|override_cfg| override_cfg.enabled.unwrap_or(true))
			}) || self.packages.iter().any(|package| {
			package
				.prerelease
				.as_ref()
				.is_some_and(|override_cfg| override_cfg.enabled.unwrap_or(true))
		})
	}

	/// Return `true` when `package_id` has an effective prerelease configuration
	/// in a different release lane from `group_id` and must release independently
	/// of the group while the override is active.
	#[must_use]
	pub fn is_package_prerelease_detached(&self, package_id: &str, group_id: &str) -> bool {
		let group_cfg = self.effective_group_prerelease(group_id);
		let package_cfg = self.effective_package_prerelease(package_id);
		!package_cfg.shares_release_lane(&group_cfg)
	}

	/// Collect branch patterns allowed by active prerelease configurations.
	#[must_use]
	pub fn active_prerelease_branches(&self) -> Vec<String> {
		let mut branches = Vec::new();
		let mut push_unique = |list: &[String]| {
			for branch in list {
				if !branches.contains(branch) {
					branches.push(branch.clone());
				}
			}
		};

		if self.prerelease.enabled {
			push_unique(&self.prerelease.branches);
		}
		for group in &self.groups {
			let cfg = self.effective_group_prerelease(&group.id);
			if cfg.enabled {
				push_unique(&cfg.branches);
			}
		}
		for package in &self.packages {
			let cfg = self.effective_package_prerelease(&package.id);
			if cfg.enabled {
				push_unique(&cfg.branches);
			}
		}

		branches
	}

	/// Resolve the effective outward release identity for a package.
	///
	/// Group-owned fields come from the group. Classification policy
	/// (`bump_ceiling`, `classification_enforced`) is per package: the member's
	/// own declaration wins, and the group's declaration is the fallback.
	#[must_use]
	pub fn effective_release_identity(&self, package_id: &str) -> Option<EffectiveReleaseIdentity> {
		let package = self.package_by_id(package_id)?;

		if let Some(group) = self.group_for_package(package_id) {
			return Some(EffectiveReleaseIdentity {
				owner_id: group.id.clone(),
				owner_kind: ReleaseOwnerKind::Group,
				group_id: Some(group.id.clone()),
				tag: group.tag,
				release: group.release,
				version_format: group.version_format.clone(),
				members: group.packages.clone(),
				version_source: group.version_source,
				initial_version: group.initial_version.clone(),
				floating_tags: group.floating_tags.clone(),
				bump_ceiling: package.bump_ceiling.or(group.bump_ceiling),
				classification_enforced: package
					.classification_enforced
					.or(group.classification_enforced)
					.unwrap_or(true),
			});
		}

		Some(EffectiveReleaseIdentity {
			owner_id: package.id.clone(),
			owner_kind: ReleaseOwnerKind::Package,
			group_id: None,
			tag: package.tag,
			release: package.release,
			version_format: package.version_format.clone(),
			members: vec![package.id.clone()],
			version_source: package.version_source,
			initial_version: package.initial_version.clone(),
			floating_tags: package.floating_tags.clone(),
			bump_ceiling: package.bump_ceiling,
			classification_enforced: package.classification_enforced.unwrap_or(true),
		})
	}
}

/// Return the built-in CLI command definitions used when config omits them.
#[must_use]
pub fn default_cli_commands() -> Vec<CliCommandDefinition> {
	vec![]
}

/// Return all built-in step variants except `Command`.
#[must_use]
pub fn all_step_variants() -> Vec<CliStepDefinition> {
	vec![
		CliStepDefinition::Config {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::Validate {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::Discover {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::DisplayVersions {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::CreateChangeFile {
			name: None,
			when: None,
			always_run: false,
			show_progress: None,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::PrepareRelease {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
			allow_empty_changesets: false,
		},
		CliStepDefinition::CommitRelease {
			name: None,
			when: None,
			always_run: false,
			no_verify: false,
			update_release_json: false,
			stage_all: false,
			commit_backend: ReleaseBackend::default(),
			hosted_auth: HostedCommitAuth::default(),
			hosted_url: None,
			oidc_audience: None,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::VerifyReleaseBranch {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::PublishRelease {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::PlaceholderPublish {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::PublishPackages {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::PlanPublishRateLimits {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::OpenReleaseRequest {
			name: None,
			when: None,
			always_run: false,
			no_verify: false,
			stage_all: false,
			backend: ReleaseBackend::default(),
			hosted_auth: HostedCommitAuth::default(),
			hosted_url: None,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::CommentReleasedIssues {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::AffectedPackages {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::DiagnoseChangesets {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::ReleaseRecord {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::PublishReadiness {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::TagRelease {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::RetargetRelease {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::SyncRelease {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		},
		CliStepDefinition::OpenSyncRequest {
			name: None,
			when: None,
			always_run: false,
			no_verify: false,
			stage_all: false,
			backend: ReleaseBackend::default(),
			hosted_auth: HostedCommitAuth::default(),
			hosted_url: None,
			inputs: BTreeMap::new(),
		},
	]
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct VersionGroup {
	pub group_id: String,
	pub display_name: String,
	pub members: Vec<String>,
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub member_max_bumps: BTreeMap<String, BumpSeverity>,
	pub mismatch_detected: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PlannedVersionGroup {
	pub group_id: String,
	pub display_name: String,
	pub members: Vec<String>,
	pub mismatch_detected: bool,
	pub planned_version: Option<Version>,
	pub recommended_bump: BumpSeverity,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangeSignal {
	pub package_id: String,
	pub requested_bump: Option<BumpSeverity>,
	pub explicit_version: Option<Version>,
	pub change_origin: String,
	pub evidence_refs: Vec<String>,
	pub notes: Option<String>,
	pub details: Option<String>,
	pub change_type: Option<String>,
	pub caused_by: Vec<String>,
	pub source_path: PathBuf,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CompatibilityAssessment {
	pub package_id: String,
	pub provider_id: String,
	pub severity: BumpSeverity,
	pub confidence: String,
	pub summary: String,
	pub evidence_location: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseDecision {
	pub package_id: String,
	pub trigger_type: String,
	pub recommended_bump: BumpSeverity,
	pub planned_version: Option<Version>,
	pub group_id: Option<String>,
	pub reasons: Vec<String>,
	pub upstream_sources: Vec<String>,
	pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleasePlan {
	pub workspace_root: PathBuf,
	pub decisions: Vec<ReleaseDecision>,
	pub groups: Vec<PlannedVersionGroup>,
	pub warnings: Vec<String>,
	pub unresolved_items: Vec<String>,
	pub compatibility_evidence: Vec<CompatibilityAssessment>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryReport {
	pub workspace_root: PathBuf,
	pub packages: Vec<PackageRecord>,
	pub dependencies: Vec<DependencyEdge>,
	pub version_groups: Vec<VersionGroup>,
	pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct AdapterDiscovery {
	pub packages: Vec<PackageRecord>,
	pub warnings: Vec<String>,
}

const SCAN_CARGO: u16 = 1 << 0;
const SCAN_NPM: u16 = 1 << 1;
const SCAN_DENO: u16 = 1 << 2;
const SCAN_DART: u16 = 1 << 3;
const SCAN_PYTHON: u16 = 1 << 4;
const SCAN_GO: u16 = 1 << 5;
const SCAN_SWIFT: u16 = 1 << 6;
const SCAN_COCOAPODS: u16 = 1 << 7;
const SCAN_GRADLE: u16 = 1 << 8;
const SCAN_FILTERED: u16 = SCAN_CARGO | SCAN_NPM | SCAN_DENO | SCAN_DART;

/// Pre-scanned manifest paths collected in a single directory traversal so
/// multi-ecosystem workspace discovery does not walk the repository once per
/// adapter.
#[derive(Debug, Default)]
pub struct WorkspaceDiscoveryScan {
	pub normalized_root: PathBuf,
	pub cargo_manifests: Vec<PathBuf>,
	pub npm_package_jsons: Vec<PathBuf>,
	pub pnpm_workspaces: Vec<PathBuf>,
	pub deno_manifests: Vec<PathBuf>,
	pub dart_manifests: Vec<PathBuf>,
	pub python_manifests: Vec<PathBuf>,
	pub go_manifests: Vec<PathBuf>,
	pub swift_manifests: Vec<PathBuf>,
	pub cocoapods_manifests: Vec<PathBuf>,
	pub gradle_manifests: Vec<PathBuf>,
}

impl WorkspaceDiscoveryScan {
	#[must_use]
	pub fn ecosystem_bit(ecosystem: Ecosystem) -> u16 {
		match ecosystem {
			Ecosystem::Cargo => SCAN_CARGO,
			Ecosystem::Npm => SCAN_NPM,
			Ecosystem::Deno => SCAN_DENO,
			Ecosystem::Dart => SCAN_DART,
			Ecosystem::Python => SCAN_PYTHON,
			Ecosystem::Go => SCAN_GO,
			Ecosystem::Swift => SCAN_SWIFT,
			Ecosystem::CocoaPods => SCAN_COCOAPODS,
			Ecosystem::Gradle => SCAN_GRADLE,
		}
	}

	/// Return `true` when the single-pass scan found at least one manifest for `ecosystem`.
	#[must_use]
	pub fn has_manifests_for(&self, ecosystem: Ecosystem) -> bool {
		match ecosystem {
			Ecosystem::Cargo => !self.cargo_manifests.is_empty(),
			Ecosystem::Npm => {
				!self.npm_package_jsons.is_empty() || !self.pnpm_workspaces.is_empty()
			}
			Ecosystem::Deno => !self.deno_manifests.is_empty(),
			Ecosystem::Dart => !self.dart_manifests.is_empty(),
			Ecosystem::Python => !self.python_manifests.is_empty(),
			Ecosystem::Go => !self.go_manifests.is_empty(),
			Ecosystem::Swift => !self.swift_manifests.is_empty(),
			Ecosystem::CocoaPods => !self.cocoapods_manifests.is_empty(),
			Ecosystem::Gradle => !self.gradle_manifests.is_empty(),
		}
	}

	/// Walk `root` once, applying each ecosystem's directory pruning rules and
	/// bucketing every discovered manifest path.
	#[must_use]
	pub fn scan(root: &Path, initial_mask: u16) -> Self {
		Self::scan_pruned(root, initial_mask, |_| false)
	}

	/// Walk `root` once, skipping any relative child directory for which
	/// `should_skip_dir` returns `true` before descending into it.
	#[must_use]
	pub fn scan_pruned(
		root: &Path,
		initial_mask: u16,
		should_skip_dir: impl Fn(&Path) -> bool,
	) -> Self {
		let normalized_root = normalize_path(root);
		let mut scan = Self {
			normalized_root: normalized_root.clone(),
			..Self::default()
		};

		if initial_mask == 0 {
			return scan;
		}

		let filter = (initial_mask & SCAN_FILTERED != 0)
			.then(|| DiscoveryPathFilter::from_normalized_root(normalized_root.clone()));
		let mut stack: Vec<(PathBuf, u16, bool)> = vec![(normalized_root, initial_mask, false)];
		let mut dir_files: Vec<(PathBuf, std::ffi::OsString, bool)> = Vec::new();
		let mut dir_subdirs: Vec<(PathBuf, std::ffi::OsString)> = Vec::new();

		while let Some((dir, mut mask, is_child)) = stack.pop() {
			let Ok(entries) = fs::read_dir(&dir) else {
				continue;
			};

			dir_files.clear();
			dir_subdirs.clear();
			let mut has_nested_git = false;

			for entry in entries.flatten() {
				let file_name = entry.file_name();
				if is_child && file_name == ".git" {
					has_nested_git = true;
					continue;
				}
				let Ok(file_type) = entry.file_type() else {
					continue;
				};
				if file_type.is_dir() {
					dir_subdirs.push((entry.path(), file_name));
				} else {
					dir_files.push((entry.path(), file_name, file_type.is_symlink()));
				}
			}

			if has_nested_git {
				mask &= !SCAN_FILTERED;
				if mask == 0 {
					continue;
				}
			}

			for (path, file_name, is_symlink) in dir_files.drain(..) {
				let Some(name) = file_name.to_str() else {
					continue;
				};

				let resolve = |raw_path: PathBuf| {
					if is_symlink {
						normalize_path(&raw_path)
					} else {
						raw_path
					}
				};

				match name {
					"Cargo.toml" if mask & SCAN_CARGO != 0 => {
						if filter
							.as_ref()
							.is_none_or(|f| f.allows_file_in_allowed_dir(&path))
						{
							scan.cargo_manifests.push(resolve(path));
						}
					}
					"package.json" if mask & SCAN_NPM != 0 => {
						if filter
							.as_ref()
							.is_none_or(|f| f.allows_file_in_allowed_dir(&path))
						{
							scan.npm_package_jsons.push(resolve(path));
						}
					}
					"pnpm-workspace.yaml" if mask & SCAN_NPM != 0 => {
						if filter
							.as_ref()
							.is_none_or(|f| f.allows_file_in_allowed_dir(&path))
						{
							scan.pnpm_workspaces.push(resolve(path));
						}
					}
					"deno.json" | "deno.jsonc" if mask & SCAN_DENO != 0 => {
						if filter
							.as_ref()
							.is_none_or(|f| f.allows_file_in_allowed_dir(&path))
						{
							scan.deno_manifests.push(resolve(path));
						}
					}
					"pubspec.yaml" if mask & SCAN_DART != 0 => {
						if filter
							.as_ref()
							.is_none_or(|f| f.allows_file_in_allowed_dir(&path))
						{
							scan.dart_manifests.push(resolve(path));
						}
					}
					"pyproject.toml" if mask & SCAN_PYTHON != 0 => {
						scan.python_manifests.push(resolve(path));
					}
					"go.mod" if mask & SCAN_GO != 0 => {
						scan.go_manifests.push(resolve(path));
					}
					"Package.swift" if mask & SCAN_SWIFT != 0 => {
						scan.swift_manifests.push(resolve(path));
					}
					"gradle.properties" if mask & SCAN_GRADLE != 0 => {
						scan.gradle_manifests.push(resolve(path));
					}
					_ if mask & SCAN_COCOAPODS != 0
						&& (name.ends_with(".podspec") || name.ends_with(".podspec.json")) =>
					{
						scan.cocoapods_manifests.push(resolve(path));
					}
					_ => {}
				}
			}

			for (child_path, file_name) in dir_subdirs.drain(..) {
				let name = file_name.to_string_lossy();
				if matches!(
					name.as_ref(),
					".git"
						| "target" | "node_modules"
						| ".devenv" | "book"
						| ".venv" | "venv" | "__pycache__"
						| ".dart_tool" | "Pods"
						| "DerivedData" | ".gradle"
						| "coverage" | ".monochange"
						| ".next" | ".nuxt"
						| ".svelte-kit" | ".turbo"
						| ".cache"
				) {
					continue;
				}

				if child_path
					.strip_prefix(&scan.normalized_root)
					.ok()
					.is_some_and(&should_skip_dir)
				{
					continue;
				}

				let mut child_mask = mask;

				if child_mask & SCAN_FILTERED != 0 {
					let ignored_name = is_ignored_discovery_dir_name_str(name.as_ref());
					let ignored_git = !ignored_name
						&& filter.as_ref().is_some_and(|f| {
							!f.gitignore.is_empty()
								&& child_path
									.strip_prefix(&scan.normalized_root)
									.ok()
									.is_some_and(|relative| {
										f.gitignore.matched(relative, true).is_ignore()
									})
						});
					if ignored_name || ignored_git {
						child_mask &= !SCAN_FILTERED;
					}
				}

				if child_mask & SCAN_PYTHON != 0
					&& (matches!(
						name.as_ref(),
						".venv"
							| "venv" | "__pycache__"
							| ".mypy_cache" | ".ruff_cache"
							| ".pytest_cache" | ".tox"
							| "dist" | "build" | ".eggs"
					) || name.ends_with(".egg-info"))
				{
					child_mask &= !SCAN_PYTHON;
				}

				if child_mask & SCAN_GO != 0 && matches!(name.as_ref(), "vendor" | "testdata") {
					child_mask &= !SCAN_GO;
				}

				if child_mask & (SCAN_SWIFT | SCAN_COCOAPODS) != 0
					&& matches!(
						name.as_ref(),
						".build" | ".gradle" | "DerivedData" | "Pods" | "testdata" | "vendor"
					) {
					child_mask &= !(SCAN_SWIFT | SCAN_COCOAPODS);
				}

				if child_mask & SCAN_GRADLE != 0
					&& matches!(name.as_ref(), ".gradle" | "build" | "testdata" | "vendor")
				{
					child_mask &= !SCAN_GRADLE;
				}

				if child_mask != 0 {
					stack.push((child_path, child_mask, true));
				}
			}
		}

		scan.cargo_manifests.sort();
		scan.npm_package_jsons.sort();
		scan.pnpm_workspaces.sort();
		scan.deno_manifests.sort();
		scan.dart_manifests.sort();
		scan.python_manifests.sort();
		scan.go_manifests.sort();
		scan.swift_manifests.sort();
		scan.cocoapods_manifests.sort();
		scan.gradle_manifests.sort();

		scan
	}
}

pub trait EcosystemAdapter: Send + Sync {
	fn ecosystem(&self) -> Ecosystem;

	fn discover(&self, root: &Path) -> MonochangeResult<AdapterDiscovery>;

	/// Return `true` when this adapter consumes pre-scanned manifest paths from
	/// [`WorkspaceDiscoveryScan`] via [`Self::discover_with_scan`].
	fn uses_workspace_scan(&self) -> bool {
		false
	}

	/// Discover packages using manifest paths already collected in a shared
	/// single-pass workspace scan.
	fn discover_with_scan(
		&self,
		root: &Path,
		_scan: &WorkspaceDiscoveryScan,
	) -> MonochangeResult<AdapterDiscovery> {
		self.discover(root)
	}

	fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
	) -> MonochangeResult<Option<PackageRecord>>;

	fn load_configured_batch(
		&self,
		root: &Path,
		package_paths: &[PathBuf],
	) -> MonochangeResult<Vec<Option<PackageRecord>>> {
		package_paths
			.iter()
			.map(|package_path| self.load_configured(root, package_path))
			.collect()
	}

	fn supported_versioned_file_kind(&self, path: &Path) -> bool;

	fn validate_versioned_file(
		&self,
		full_path: &Path,
		display_path: &str,
		custom_fields: Option<&[String]>,
	) -> MonochangeResult<()>;
}

/// Build dependency edges by matching declared dependency names to known packages.
#[must_use]
/// A registry of ecosystem adapters used to dispatch ecosystem-specific operations.
///
/// This replaces hardcoded match arms in workspace discovery, versioned-file validation,
/// publish command construction, and lockfile command planning.
#[derive(Default)]
pub struct EcosystemRegistry {
	adapters: Vec<Box<dyn EcosystemAdapter>>,
}

/// Strategy for formatting version constraints when syncing internal dependencies.
///
/// Controls how version constraints are formatted when `monochange versions` updates
/// internal dependency references to match canonical package versions.
///
/// ```rust
/// use monochange_core::VersionStrategy;
///
/// // The default strategy follows each ecosystem's own constraint style:
/// // caret for npm/dart, exact for cargo, compatible for python.
/// assert_eq!(VersionStrategy::default(), VersionStrategy::Default);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum VersionStrategy {
	/// Use each ecosystem's configured or built-in default constraint format.
	///
	/// - npm/dart: caret (`^1.2.3`)
	/// - cargo: exact (`1.2.3`)
	/// - python: compatible (`>=1.2.3`)
	/// - go: exact (`v1.2.3`)
	#[default]
	Default,
	/// Use exact version strings without range operators (e.g., `1.2.3`).
	Exact,
	/// Use caret ranges where applicable (e.g., `^1.2.3` for npm/dart, `1.2.3` for cargo).
	Caret,
	/// Use compatible ranges (e.g., `>=1.2.3` for python, `^1.2.3` for npm/dart).
	Compatible,
}

/// A single dependency version change made during sync.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DependencySyncChange {
	/// The dependency package name (e.g., `my_workspace_lib`).
	pub dependency_name: String,
	/// The manifest section where the dependency was found
	/// (e.g., `dependencies`, `dev_dependencies`).
	pub section: String,
	/// The value before the sync (e.g., `path: ../my_lib` or `^1.0.0`).
	pub old_value: String,
	/// The value after the sync (e.g., `^1.2.3`).
	pub new_value: String,
}

impl EcosystemRegistry {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn with_adapter(mut self, adapter: Box<dyn EcosystemAdapter>) -> Self {
		self.adapters.push(adapter);
		self
	}

	pub fn push_adapter(&mut self, adapter: Box<dyn EcosystemAdapter>) {
		self.adapters.push(adapter);
	}

	pub fn discover_all(&self, root: &Path) -> MonochangeResult<AdapterDiscovery> {
		Ok(self.discover_with_enabled_filter(root, |_| true))
	}

	/// Discover packages across all ecosystems that are not explicitly disabled
	/// (`enabled = false`) in `configuration`, using a single shared directory scan.
	pub fn discover_all_for_configuration(
		&self,
		root: &Path,
		configuration: &WorkspaceConfiguration,
	) -> MonochangeResult<AdapterDiscovery> {
		Ok(self.discover_with_enabled_filter(root, |ecosystem| {
			configuration.ecosystem_settings(ecosystem).enabled != Some(false)
		}))
	}

	fn discover_with_enabled_filter<F>(&self, root: &Path, is_enabled: F) -> AdapterDiscovery
	where
		F: Fn(Ecosystem) -> bool,
	{
		let active_adapters: Vec<&dyn EcosystemAdapter> = self
			.adapters
			.iter()
			.map(AsRef::as_ref)
			.filter(|adapter| is_enabled(adapter.ecosystem()))
			.collect();

		let mut scan_mask = 0u16;
		for adapter in &active_adapters {
			if adapter.uses_workspace_scan() {
				scan_mask |= WorkspaceDiscoveryScan::ecosystem_bit(adapter.ecosystem());
			}
		}

		let scan = (scan_mask != 0).then(|| WorkspaceDiscoveryScan::scan(root, scan_mask));
		let runnable_adapters: Vec<&dyn EcosystemAdapter> = active_adapters
			.into_iter()
			.filter(|adapter| {
				!adapter.uses_workspace_scan()
					|| scan
						.as_ref()
						.is_some_and(|scan| scan.has_manifests_for(adapter.ecosystem()))
			})
			.collect();

		let run_adapter = |adapter: &dyn EcosystemAdapter| {
			if let Some(scan_ref) = scan.as_ref()
				&& adapter.uses_workspace_scan()
			{
				adapter.discover_with_scan(root, scan_ref)
			} else {
				adapter.discover(root)
			}
		};

		let results: Vec<(Ecosystem, Result<AdapterDiscovery, MonochangeError>)> =
			if runnable_adapters.len() <= 1 {
				runnable_adapters
					.into_iter()
					.map(|adapter| {
						let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
							run_adapter(adapter)
						}))
						.unwrap_or_else(|_| {
							Err(MonochangeError::Discovery(
								"ecosystem discovery worker panicked".to_string(),
							))
						});
						(adapter.ecosystem(), result)
					})
					.collect()
			} else {
				std::thread::scope(|scope| {
					let handles: Vec<_> = runnable_adapters
						.into_iter()
						.map(|adapter| {
							let ecosystem = adapter.ecosystem();
							let handle = scope.spawn(move || run_adapter(adapter));
							(ecosystem, handle)
						})
						.collect();

					handles
						.into_iter()
						.map(|(ecosystem, handle)| {
							(
								ecosystem,
								handle.join().unwrap_or_else(|_| {
									Err(MonochangeError::Discovery(
										"ecosystem discovery worker panicked".to_string(),
									))
								}),
							)
						})
						.collect()
				})
			};

		let mut packages = Vec::new();
		let mut warnings = Vec::new();

		for (ecosystem, result) in results {
			match result {
				Ok(mut discovery) => {
					packages.append(&mut discovery.packages);
					warnings.append(&mut discovery.warnings);
				}
				Err(error) => {
					warnings.push(format!("{} discovery failed: {error}", ecosystem.as_str()));
				}
			}
		}

		AdapterDiscovery { packages, warnings }
	}

	pub fn adapter_for_ecosystem(&self, ecosystem: Ecosystem) -> Option<&dyn EcosystemAdapter> {
		self.adapters
			.iter()
			.find(|a| a.ecosystem() == ecosystem)
			.map(AsRef::as_ref)
	}

	pub fn load_configured(
		&self,
		root: &Path,
		package_path: &Path,
		ecosystem: Ecosystem,
	) -> MonochangeResult<Option<PackageRecord>> {
		match self.adapter_for_ecosystem(ecosystem) {
			Some(adapter) => adapter.load_configured(root, package_path),
			None => Ok(None),
		}
	}

	pub fn load_configured_batch(
		&self,
		root: &Path,
		package_paths: &[PathBuf],
		ecosystem: Ecosystem,
	) -> MonochangeResult<Vec<Option<PackageRecord>>> {
		match self.adapter_for_ecosystem(ecosystem) {
			Some(adapter) => adapter.load_configured_batch(root, package_paths),
			None => Ok(vec![None; package_paths.len()]),
		}
	}

	pub fn supported_versioned_file_kind(&self, path: &Path, ecosystem: Ecosystem) -> bool {
		self.adapter_for_ecosystem(ecosystem)
			.is_some_and(|adapter| adapter.supported_versioned_file_kind(path))
	}

	pub fn validate_versioned_file(
		&self,
		full_path: &Path,
		display_path: &str,
		ecosystem: Ecosystem,
		custom_fields: Option<&[String]>,
	) -> MonochangeResult<()> {
		match self.adapter_for_ecosystem(ecosystem) {
			Some(adapter) => {
				adapter.validate_versioned_file(full_path, display_path, custom_fields)
			}
			None => {
				Err(MonochangeError::Config(format!(
					"no adapter registered for ecosystem `{ecosystem}`"
				)))
			}
		}
	}
}

#[must_use]
pub fn default_publish_order_dependency_fields(ecosystem: Ecosystem) -> &'static [&'static str] {
	match ecosystem {
		Ecosystem::Cargo => &["dependencies", "dev-dependencies", "build-dependencies"],
		Ecosystem::Npm => &["dependencies", "devDependencies"],
		Ecosystem::Deno => &["dependencies", "imports"],
		Ecosystem::Dart => &["dependencies", "dev_dependencies"],
		Ecosystem::Python => &["dependencies"],
		Ecosystem::Go => &["require"],
		Ecosystem::Swift | Ecosystem::CocoaPods | Ecosystem::Gradle => &[],
	}
}

pub fn materialize_dependency_edges(packages: &[PackageRecord]) -> Vec<DependencyEdge> {
	let mut package_ids_by_name =
		HashMap::<&str, Vec<(&str, Option<Ecosystem>)>>::with_capacity(packages.len());

	for package in packages {
		let names = std::iter::once((package.name.as_str(), None)).chain(
			package
				.metadata
				.get(PACKAGE_DEPENDENCY_NAME_METADATA_KEY)
				.filter(|alias| *alias != &package.name)
				.map(|alias| (alias.as_str(), Some(package.ecosystem))),
		);

		for (name, ecosystem) in names {
			let ids = package_ids_by_name.entry(name).or_default();

			if !ids.iter().any(|(id, _)| *id == package.id.as_str()) {
				ids.push((package.id.as_str(), ecosystem));
			}
		}
	}

	let mut edges = Vec::new();

	for package in packages {
		for dependency in &package.declared_dependencies {
			if let Some(target_package_ids) = package_ids_by_name.get(dependency.name.as_str()) {
				for &(target_package_id, ecosystem) in target_package_ids {
					if ecosystem.is_some_and(|ecosystem| ecosystem != package.ecosystem) {
						continue;
					}

					edges.push(DependencyEdge {
						from_package_id: package.id.clone(),
						to_package_id: target_package_id.to_string(),
						dependency_kind: dependency.kind,
						source_kind: DependencySourceKind::Manifest,
						version_constraint: dependency.version_constraint.clone(),
						is_optional: dependency.optional,
						is_direct: true,
						source_field: dependency.source_field.clone(),
					});
				}
			}
		}
	}

	edges
}

#[cfg(feature = "schema")]
pub mod schema {
	/// Generate the JSON Schema for the monochange release record.
	pub fn release_record() -> schemars::Schema {
		schemars::schema_for!(super::cohort::CohortReleaseRecord)
	}
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
