#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeConfigCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_config` parses and validates the inputs that drive planning and release commands.
//!
//! Reach for this crate when you need to load `monochange.toml`, resolve package references, or turn `.changeset/*.md` files into validated change signals for the planner.
//!
//! ## Why use it?
//!
//! - centralize config parsing and validation rules in one place
//! - resolve package references against discovered workspace packages
//! - keep CLI command definitions, version groups, and change files aligned with the planner's expectations
//!
//! ## Best for
//!
//! - validating configuration before handing it to planning code
//! - parsing and resolving change files in custom automation
//! - keeping package-reference rules consistent across tools
//!
//! ## Public entry points
//!
//! - `load_workspace_configuration(root)` loads and validates `monochange.toml`
//! - `load_change_signals(root, changes_dir, packages)` parses markdown change files into change signals
//! - `resolve_package_reference(reference, workspace_root, packages)` maps package names, ids, and paths to discovered packages
//! - `apply_version_groups(packages, configuration)` attaches configured version groups to discovered packages
//!
//! ## Responsibilities
//!
//! - load `monochange.toml`
//! - validate version groups and CLI commands
//! - resolve package references against discovered packages
//! - parse change-input files, evidence, release-note `type` / `details` fields, changelog paths, changelog format overrides, source-provider config, affected-package policy config, and command release/manifest/policy steps
//!
//! ## Example
//!
//! ```rust
//! use monochange_config::load_workspace_configuration;
//! use monochange_core::ChangelogFormat;
//!
//! let root = std::env::temp_dir().join("monochange-config-changelog-format-docs");
//! let _ = std::fs::remove_dir_all(&root);
//! std::fs::create_dir_all(root.join("crates/core")).unwrap();
//! std::fs::write(
//!     root.join("crates/core/Cargo.toml"),
//!     "[package]\nname = \"core\"\nversion = \"1.0.0\"\n",
//! )
//! .unwrap();
//! std::fs::write(
//!     root.join("monochange.toml"),
//!     r#"
//! [defaults]
//! package_type = "cargo"
//!
//! [defaults.changelog]
//! path = "{{ path }}/CHANGELOG.md"
//! format = "keep_a_changelog"
//!
//! [package.core]
//! path = "crates/core"
//! "#,
//! )
//! .unwrap();
//!
//! let configuration = load_workspace_configuration(&root).unwrap();
//! let package = configuration.package_by_id("core").unwrap();
//!
//! assert_eq!(configuration.defaults.changelog_format, ChangelogFormat::KeepAChangelog);
//! assert_eq!(package.changelog.as_ref().unwrap().format, ChangelogFormat::KeepAChangelog);
//! assert_eq!(package.changelog.as_ref().unwrap().path, std::path::PathBuf::from("crates/core/CHANGELOG.md"));
//!
//! let _ = std::fs::remove_dir_all(&root);
//! ```
//! <!-- {/monochangeConfigCrateDocs} -->
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;

use glob::Pattern;
use ignore::WalkBuilder;
use miette::LabeledSpan;
use miette::SourceSpan;
use monochange_core::AutoDiscoverPackageDefaults;
use monochange_core::AutoDiscoverSettings;
use monochange_core::BumpPropagation;
use monochange_core::BumpPropagationMode;
use monochange_core::BumpSeverity;
use monochange_core::CargoSemverChecksSettings;
use monochange_core::CargoSemverMatrixCell;
use monochange_core::ChangeSignal;
use monochange_core::ChangelogDefinition;
use monochange_core::ChangelogFormat;
use monochange_core::ChangelogSettings;
use monochange_core::ChangelogTarget;
use monochange_core::ChangesetSettings;
use monochange_core::ChangesetTargetKind;
use monochange_core::CliCommandDefinition;
use monochange_core::CliInputDefinition;
use monochange_core::CliInputKind;
use monochange_core::CliSnapshotCommandDefinition;
use monochange_core::CliStepDefinition;
use monochange_core::CliStepInputValue;
use monochange_core::DiscoveredPackage;
use monochange_core::DiscoveryPathFilter;
use monochange_core::Ecosystem;
use monochange_core::EcosystemRegistry;
use monochange_core::EcosystemSettings;
use monochange_core::EcosystemType;
use monochange_core::FloatingTagFormat;
use monochange_core::GroupChangelogInclude;
use monochange_core::GroupDefinition;
use monochange_core::LockfileCommandDefinition;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageCliDefinition;
use monochange_core::PackageDefinition;
use monochange_core::PackageRecord;
use monochange_core::PackageType;
use monochange_core::PrereleaseBase;
use monochange_core::PrereleaseConfiguration;
use monochange_core::PrereleaseOverride;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseNotesSource;
use monochange_core::ProviderReleaseSettings;
use monochange_core::PublishAttestationSettings;
use monochange_core::PublishFlow;
use monochange_core::PublishMode;
use monochange_core::PublishOrderSettings;
use monochange_core::PublishRegistry;
use monochange_core::PublishSettings;
use monochange_core::RegistryKind;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::ShellConfig;
use monochange_core::SourceCapabilities;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::SyncMode;
use monochange_core::TrustedPublishingMode;
use monochange_core::TrustedPublishingSettings;
use monochange_core::VersionFormat;
use monochange_core::VersionGroup;
use monochange_core::VersionSource;
use monochange_core::VersionedFileDefinition;
use monochange_core::WorkspaceConfiguration;
use monochange_core::WorkspaceDefaults;
use monochange_core::default_cli_commands;
use monochange_core::lint::ChangesetLintSettings;
use monochange_core::lint::ChangesetScopedLintSettings;
use monochange_core::lint::ChangesetSummaryLintSettings;
use monochange_core::lint::LintRuleConfig;
use monochange_core::lint::WorkspaceLintSettings;
use monochange_core::normalize_path;
use monochange_core::relative_to_root;
use monochange_core::versioning::validate_template_variables;
use monochange_core::versioning::validate_value_definition;
use monochange_core::versioning::validate_value_id;
use regex::Regex;
use semver::Version;
use serde::Deserialize;
use serde_yaml_ng::Mapping;

mod ci;
mod ci_migrate;
mod format;
pub use ci::CI_MODEL_PROVIDERS;
pub use ci::CI_PROVIDERS;
pub use ci::CiDefault;
pub use ci::CiIgnore;
pub use ci::CiJob;
pub use ci::CiJobPackage;
pub use ci::CiModel;
pub use ci::CiModelProvider;
pub use ci::CiModelThresholds;
pub use ci::CiRigor;
pub use ci::CiRunEverything;
pub use ci::CiSettings;
pub use ci::DEFAULT_AFTER_SKIPS_ON_MAIN;
pub use ci::DEFAULT_CI_DEFAULT;
pub use ci::DEFAULT_CI_PROVIDER;
pub use ci::DEFAULT_CI_RIGOR;
pub use ci::DEFAULT_DECISION_THRESHOLDS;
pub use ci::DEFAULT_IGNORE_PATHS;
pub use ci::DEFAULT_MAX_SKIPS_ON_MAIN;
pub use ci::DEFAULT_UNCONDITIONAL_BRANCHES;
pub use ci::DEFAULT_UNCONDITIONAL_EVENTS;
pub use ci::DEFAULT_UNCONDITIONAL_PATHS;
pub use ci::FeatureSelection;
pub use ci::MAX_DECISION_THRESHOLD_BPS;
pub use ci::load_ci_settings;
pub use ci_migrate::CiConfigMigration;
pub use ci_migrate::migrate_ci_configuration;
pub use format::format_workspace_configuration;

const CONFIG_FILE: &str = "monochange.toml";
pub const RESERVED_CLI_COMMAND_NAMES: &[&str] = &[
	"agent",
	"agents",
	"analyze",
	"check",
	"command",
	"fix",
	"help",
	"init",
	"lint",
	"lsp",
	"mcp",
	"skill",
	"skills",
	"snapshot",
	"subagents",
	"validate",
	"version",
];

/// Returns whether a CLI command name is reserved by a built-in command.
///
/// New built-in commands that are not part of the historical
/// [`RESERVED_CLI_COMMAND_NAMES`] slice should be added here.
#[must_use]
pub fn is_reserved_cli_command_name(name: &str) -> bool {
	name == "format" || RESERVED_CLI_COMMAND_NAMES.contains(&name)
}

const SUPPORTED_CHANGE_TEMPLATE_VARIABLES: &[&str] = &[
	"summary",
	"details",
	"package",
	"version",
	"target_id",
	"bump",
	"type",
	"context",
	"changeset_path",
	"change_owner",
	"change_owner_link",
	"review_request",
	"review_request_link",
	"introduced_commit",
	"introduced_commit_link",
	"last_updated_commit",
	"last_updated_commit_link",
	"related_issues",
	"related_issue_links",
	"closed_issues",
	"closed_issue_links",
];

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "workspace_configuration"))]
pub(crate) struct RawWorkspaceConfiguration {
	#[serde(default)]
	defaults: RawWorkspaceDefaults,
	#[serde(default)]
	changelog: RawChangelogSettings,
	#[serde(default)]
	package: BTreeMap<String, RawPackageDefinition>,
	#[serde(default)]
	group: BTreeMap<String, RawGroupDefinition>,
	#[serde(default)]
	cli: BTreeMap<String, RawCliCommandDefinition>,
	#[serde(default)]
	changesets: ChangesetSettings,
	#[serde(default)]
	prerelease: PrereleaseConfiguration,
	#[serde(default)]
	source: Option<RawSourceConfiguration>,
	/// Reusable display-label schemes referenced by `[package.<id>].display_version`.
	#[serde(default)]
	version_scheme: BTreeMap<String, RawVersionSchemeDefinition>,
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(with = "serde_json::Value"))]
	lints: WorkspaceLintSettings,
	#[serde(default)]
	ecosystems: RawEcosystems,
	/// Conditional CI gatekeeper settings read by `monochange ci`.
	#[serde(default)]
	ci: ci::RawCiConfiguration,
}

/// Raw `[version_scheme.<id>]` value.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "version_scheme"))]
pub(crate) struct RawVersionSchemeDefinition {
	/// Template rendered into a package's display label.
	template: String,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "defaults"))]
pub(crate) struct RawWorkspaceDefaults {
	#[serde(default = "default_parent_bump")]
	parent_bump: BumpSeverity,
	/// Workspace-wide bump propagation for packages and groups with no
	/// declaration of their own: `"inherit"` matches the source's bump, and
	/// fixed severities act as floors. Precedence (most specific first):
	/// package, group, defaults, legacy `parent_bump`.
	#[serde(default)]
	bump_propagation: Option<BumpPropagationMode>,
	/// Clamp `bump_propagation` so dependents never exceed this severity
	/// (only valid with `bump_propagation = "inherit"`).
	#[serde(default)]
	bump_propagation_max: Option<BumpSeverity>,
	#[serde(default)]
	include_private: bool,
	#[serde(default = "default_warn_on_group_mismatch")]
	warn_on_group_mismatch: bool,
	#[serde(default)]
	strict_version_conflicts: bool,
	#[serde(default)]
	package_type: Option<PackageType>,
	/// Default version source for packages and groups that do not specify one.
	#[serde(default)]
	version_source: Option<VersionSource>,
	#[serde(default)]
	changelog: Option<RawChangelogConfig>,
	#[serde(default)]
	versioned_files: Vec<RawVersionedFileDefinition>,
	#[serde(default)]
	empty_update_message: Option<String>,
	#[serde(default)]
	release_title: Option<String>,
	#[serde(default)]
	changelog_version_title: Option<String>,
}

impl Default for RawWorkspaceDefaults {
	fn default() -> Self {
		Self {
			parent_bump: default_parent_bump(),
			bump_propagation: None,
			bump_propagation_max: None,
			include_private: false,
			warn_on_group_mismatch: default_warn_on_group_mismatch(),
			strict_version_conflicts: false,
			package_type: None,
			version_source: None,
			changelog: None,
			versioned_files: Vec::new(),
			empty_update_message: None,
			release_title: None,
			changelog_version_title: None,
		}
	}
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "changelog_definition"))]
pub(crate) enum RawChangelogDefinition {
	Enabled(bool),
	Path(String),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "changelog_config"))]
pub(crate) enum RawChangelogConfig {
	Legacy(RawChangelogDefinition),
	Detailed(RawChangelogTable),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "group_changelog_include"))]
pub(crate) enum RawGroupChangelogInclude {
	Mode(String),
	Packages(Vec<String>),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "changelog_table"))]
pub(crate) struct RawChangelogTable {
	#[serde(default)]
	enabled: Option<bool>,
	#[serde(default)]
	path: Option<String>,
	#[serde(default)]
	format: Option<ChangelogFormat>,
	#[serde(default)]
	initial_header: Option<String>,
	#[serde(default)]
	include: Option<RawGroupChangelogInclude>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "package_definition"))]
pub(crate) struct RawPackageDefinition {
	path: PathBuf,
	#[serde(rename = "type")]
	package_type: Option<PackageType>,
	#[serde(default)]
	changelog: Option<RawChangelogConfig>,
	#[serde(default)]
	pub excluded_changelog_types: Vec<String>,
	/// How this package's changes propagate to dependents: `"inherit"` matches
	/// this bump, fixed severities act as floors; defaults to
	/// `[defaults].bump_propagation`.
	#[serde(default)]
	bump_propagation: Option<BumpPropagationMode>,
	/// Clamp `bump_propagation` so dependents never exceed this severity.
	#[serde(default)]
	bump_propagation_max: Option<BumpSeverity>,
	#[serde(default)]
	empty_update_message: Option<String>,
	#[serde(default)]
	release_title: Option<String>,
	#[serde(default)]
	changelog_version_title: Option<String>,
	#[serde(default)]
	versioned_files: Vec<RawVersionedFileDefinition>,
	#[serde(default)]
	ignore_ecosystem_versioned_files: bool,
	#[serde(default)]
	ignored_paths: Vec<String>,
	#[serde(default)]
	additional_paths: Vec<String>,
	#[serde(default)]
	tag: Option<bool>,
	#[serde(default)]
	release: Option<bool>,
	#[serde(default)]
	version_format: VersionFormat,
	#[serde(default)]
	version_source: Option<VersionSource>,
	#[serde(default)]
	bump_ceiling: Option<BumpSeverity>,
	#[serde(default)]
	classification_enforced: Option<bool>,
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(skip))]
	initial_version: Option<Version>,
	#[serde(default)]
	floating_tags: Vec<FloatingTagFormat>,
	/// Declared release values available as template variables by id.
	#[serde(default)]
	values: BTreeMap<String, monochange_core::versioning::ValueDefinition>,
	/// Version scheme used to render this package's display label.
	#[serde(default)]
	display_version: Option<String>,
	#[serde(default)]
	publish: RawPublishSettings,
	#[serde(default)]
	cli: Option<RawPackageCliDefinition>,
	#[serde(default)]
	prerelease: Option<RawPrereleaseOverride>,
}

/// Raw prerelease override accepted on `[package.<id>]`, `[group.<id>]`, or in
/// `.monochange/overrides.toml`.
///
/// Supports three forms:
/// - `prerelease = true` / `prerelease = false`
/// - `prerelease = "rc"` (enables prerelease mode on the named channel)
/// - `[package.<id>.prerelease]` / `[group.<id>.prerelease]` detailed table
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "prerelease_override"))]
pub(crate) enum RawPrereleaseOverride {
	Enabled(bool),
	Channel(String),
	Detailed(PrereleaseOverride),
}

impl RawPrereleaseOverride {
	fn into_override(self) -> PrereleaseOverride {
		match self {
			Self::Enabled(enabled) => {
				PrereleaseOverride {
					enabled: Some(enabled),
					..PrereleaseOverride::default()
				}
			}
			Self::Channel(channel) => {
				PrereleaseOverride {
					enabled: Some(true),
					channel: Some(channel),
					..PrereleaseOverride::default()
				}
			}
			Self::Detailed(override_cfg) => override_cfg,
		}
	}
}

/// Raw `.monochange/overrides.toml` document layered onto `monochange.toml`.
///
/// Use this optional branch-scoped overlay to enable or customize prerelease
/// mode for specific packages, groups, or branch defaults without modifying
/// the canonical `monochange.toml`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "overrides_configuration"))]
#[serde(deny_unknown_fields)]
struct RawWorkspaceOverridesConfiguration {
	/// Workspace-level `[prerelease]` override or shared branch defaults.
	///
	/// When specified as a `[prerelease]` table without an explicit `enabled`
	/// field, the base `enabled` flag from `monochange.toml` is preserved so a
	/// branch can share settings (such as `start_number = 1` or `branches`)
	/// across per-package overrides without enabling workspace-wide prerelease
	/// mode.
	#[serde(default)]
	prerelease: Option<RawPrereleaseOverride>,
	/// Per-package overrides keyed by configured `[package.<id>]` id.
	#[serde(default)]
	package: BTreeMap<String, RawPackageOverride>,
	/// Per-group overrides keyed by configured `[group.<id>]` id.
	#[serde(default)]
	group: BTreeMap<String, RawGroupOverride>,
}

/// Package-level override entry inside `.monochange/overrides.toml`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "package_override"))]
#[serde(deny_unknown_fields)]
struct RawPackageOverride {
	/// Override prerelease behavior for this package (`true`, `false`, channel
	/// string such as `"rc"`, or a `[package.<id>.prerelease]` table).
	#[serde(default)]
	prerelease: Option<RawPrereleaseOverride>,
}

/// Group-level override entry inside `.monochange/overrides.toml`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "group_override"))]
#[serde(deny_unknown_fields)]
struct RawGroupOverride {
	/// Override prerelease behavior for this group (`true`, `false`, channel
	/// string such as `"rc"`, or a `[group.<id>.prerelease]` table).
	#[serde(default)]
	prerelease: Option<RawPrereleaseOverride>,
}

/// Raw `[package.<id>].cli` value: the binary name plus the command that
/// captures its normalized surface snapshot.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "package_cli"))]
#[serde(deny_unknown_fields)]
pub(crate) struct RawPackageCliDefinition {
	name: String,
	snapshot: RawCliSnapshotCommand,
}

/// Raw `cli.snapshot` value: a bare command string or a detailed definition
/// mirroring `[ecosystems.*].lockfile_commands` entries.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "cli_snapshot_command"))]
#[serde(untagged)]
pub(crate) enum RawCliSnapshotCommand {
	Command(String),
	Detailed(RawCliSnapshotCommandDefinition),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(
	feature = "schema",
	schemars(rename = "cli_snapshot_command_definition")
)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCliSnapshotCommandDefinition {
	command: String,
	#[serde(default)]
	cwd: Option<PathBuf>,
	#[serde(default)]
	shell: ShellConfig,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "group_package"))]
pub(crate) enum RawGroupPackage {
	Name(String),
	Detailed(RawGroupPackageTable),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "group_package_table"))]
pub(crate) struct RawGroupPackageTable {
	name: String,
	#[serde(default = "default_group_package_max_bump")]
	max_bump: BumpSeverity,
}

fn default_group_package_max_bump() -> BumpSeverity {
	BumpSeverity::Major
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "group_definition"))]
pub(crate) struct RawGroupDefinition {
	packages: Vec<RawGroupPackage>,
	#[serde(default)]
	changelog: Option<RawChangelogConfig>,
	#[serde(default)]
	pub excluded_changelog_types: Vec<String>,
	/// How this package's changes propagate to dependents: `"inherit"` matches
	/// this bump, fixed severities act as floors; defaults to
	/// `[defaults].bump_propagation`.
	#[serde(default)]
	bump_propagation: Option<BumpPropagationMode>,
	/// Clamp `bump_propagation` so dependents never exceed this severity.
	#[serde(default)]
	bump_propagation_max: Option<BumpSeverity>,
	#[serde(default)]
	empty_update_message: Option<String>,
	#[serde(default)]
	release_title: Option<String>,
	#[serde(default)]
	changelog_version_title: Option<String>,
	#[serde(default)]
	versioned_files: Vec<RawVersionedFileDefinition>,
	#[serde(default)]
	tag: Option<bool>,
	#[serde(default)]
	release: Option<bool>,
	#[serde(default)]
	version_format: VersionFormat,
	#[serde(default)]
	version_source: Option<VersionSource>,
	#[serde(default)]
	bump_ceiling: Option<BumpSeverity>,
	#[serde(default)]
	classification_enforced: Option<bool>,
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(skip))]
	initial_version: Option<Version>,
	#[serde(default)]
	floating_tags: Vec<FloatingTagFormat>,
	#[serde(default)]
	prerelease: Option<RawPrereleaseOverride>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "cli_command"))]
pub(crate) struct RawCliCommandDefinition {
	#[serde(default)]
	help_text: Option<String>,
	#[serde(default)]
	inputs: Vec<CliInputDefinition>,
	#[serde(default)]
	steps: Vec<CliStepDefinition>,
	#[serde(default)]
	dry_run: bool,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "ecosystems"))]
pub(crate) struct RawEcosystems {
	#[serde(default)]
	cargo: RawEcosystemSettings,
	#[serde(default)]
	npm: RawEcosystemSettings,
	#[serde(default)]
	deno: RawEcosystemSettings,
	#[serde(default)]
	dart: RawEcosystemSettings,
	#[serde(default)]
	python: RawEcosystemSettings,
	#[serde(default)]
	go: RawEcosystemSettings,
	#[serde(default)]
	swift: RawEcosystemSettings,
	#[serde(default)]
	cocoapods: RawEcosystemSettings,
	#[serde(default)]
	gradle: RawEcosystemSettings,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "ecosystem_settings"))]
pub(crate) struct RawEcosystemSettings {
	#[serde(default)]
	enabled: Option<bool>,
	#[serde(default)]
	roots: Vec<String>,
	#[serde(default)]
	exclude: Vec<String>,
	#[serde(default)]
	dependency_version_prefix: Option<String>,
	#[serde(default)]
	versioned_files: Vec<RawVersionedFileDefinition>,
	#[serde(default)]
	lockfile_commands: Vec<LockfileCommandDefinition>,
	#[serde(default)]
	publish: RawPublishSettings,
	#[serde(default)]
	publish_order: PublishOrderSettings,
	#[serde(default)]
	auto_discover: Option<RawAutoDiscoverSettings>,
	#[serde(default)]
	semver_checks: CargoSemverChecksSettings,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "auto_discover_settings"))]
pub(crate) struct RawAutoDiscoverSettings {
	#[serde(default)]
	include: Vec<String>,
	#[serde(default)]
	exclude: Vec<String>,
	#[serde(default)]
	id: Option<String>,
	#[serde(default)]
	defaults: Option<RawAutoDiscoverPackageDefaults>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(
	feature = "schema",
	schemars(rename = "auto_discover_package_defaults")
)]
pub(crate) struct RawAutoDiscoverPackageDefaults {
	#[serde(default)]
	tag: Option<bool>,
	#[serde(default)]
	release: Option<bool>,
	#[serde(default)]
	version_format: Option<VersionFormat>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "placeholder_settings"))]
pub(crate) struct RawPlaceholderSettings {
	#[serde(default)]
	readme: Option<String>,
	#[serde(default)]
	readme_file: Option<PathBuf>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "publish_settings"))]
pub(crate) struct RawPublishSettings {
	#[serde(default)]
	enabled: Option<bool>,
	#[serde(default)]
	mode: Option<PublishMode>,
	#[serde(default)]
	registry: Option<PublishRegistry>,
	#[serde(default)]
	flow: Option<PublishFlow>,
	#[serde(default)]
	trusted_publishing: Option<RawTrustedPublishingSettings>,
	#[serde(default)]
	attestations: RawPublishAttestationSettings,
	#[serde(default)]
	rate_limits: RawPublishRateLimitSettings,
	#[serde(default)]
	timeout: RawPublishTimeoutSettings,
	#[serde(default)]
	placeholder: RawPlaceholderSettings,
	#[serde(default)]
	fail_on_duplicate: Option<bool>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "publish_attestation_settings"))]
pub(crate) struct RawPublishAttestationSettings {
	#[serde(default)]
	require_registry_provenance: Option<bool>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "publish_rate_limit_settings"))]
pub(crate) struct RawPublishRateLimitSettings {
	#[serde(default)]
	enforce: Option<bool>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "publish_timeout_settings"))]
pub(crate) struct RawPublishTimeoutSettings {
	#[serde(default)]
	timeout_seconds: Option<u64>,
	#[serde(default)]
	retries: Option<u32>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "trusted_publishing_settings"))]
pub(crate) enum RawTrustedPublishingSettings {
	Enabled(bool),
	Detailed(RawTrustedPublishingDetails),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "trusted_publishing_details"))]
pub(crate) struct RawTrustedPublishingDetails {
	#[serde(default)]
	enabled: Option<bool>,
	#[serde(default)]
	mode: Option<TrustedPublishingMode>,
	#[serde(default)]
	repository: Option<String>,
	#[serde(default)]
	workflow: Option<String>,
	#[serde(default)]
	environment: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", schemars(rename = "versioned_file_definition"))]
pub(crate) enum RawVersionedFileDefinition {
	Path(String),
	Detailed(VersionedFileDefinition),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "changelog_settings"))]
pub(crate) struct RawChangelogSettings {
	#[serde(default)]
	pub templates: Vec<String>,
	#[serde(default)]
	pub sections: BTreeMap<String, monochange_core::ChangelogSectionDef>,
	#[serde(default)]
	pub section_thresholds: monochange_core::ChangelogSectionThresholds,
	#[serde(default)]
	pub types: BTreeMap<String, RawChangelogType>,
	#[serde(default)]
	pub streams: BTreeMap<String, monochange_core::ChangelogStreamDefinition>,
	#[serde(default)]
	pub outputs: BTreeMap<String, monochange_core::ChangelogOutputDefinition>,
	#[serde(default)]
	pub style: monochange_core::ChangelogStyle,
	#[serde(default)]
	pub release_notes: monochange_core::ReleaseNotesStyleOverrides,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "changelog_type"))]
pub(crate) struct RawChangelogType {
	#[serde(default)]
	pub bump: BumpSeverity,
	pub section: String,
	#[serde(default)]
	pub description: Option<String>,
	#[serde(default = "default_changelog_stream")]
	pub stream: String,
}

fn default_changelog_stream() -> String {
	monochange_core::DEFAULT_CHANGELOG_STREAM.to_string()
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "source"))]
pub(crate) struct RawSourceConfiguration {
	#[serde(default)]
	provider: SourceProvider,
	owner: String,
	repo: String,
	#[serde(default)]
	host: Option<String>,
	#[serde(default)]
	api_url: Option<String>,
	#[serde(default)]
	releases: ProviderReleaseSettings,
	#[serde(default)]
	pull_requests: ProviderMergeRequestSettings,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "schema", schemars(rename = "change_file"))]
pub(crate) struct RawChangeFile {
	#[serde(default)]
	changes: Vec<RawChangeEntry>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "change_entry"))]
pub(crate) struct RawChangeEntry {
	package: String,
	#[serde(default)]
	bump: Option<BumpSeverity>,
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(skip))]
	version: Option<Version>,
	#[serde(default)]
	reason: Option<String>,
	#[serde(default)]
	details: Option<String>,
	#[serde(rename = "type", default)]
	change_type: Option<String>,
	#[serde(default)]
	caused_by: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LoadedChangesetTarget {
	pub id: String,
	pub kind: ChangesetTargetKind,
	pub bump: Option<BumpSeverity>,
	pub explicit_version: Option<Version>,
	pub origin: String,
	pub evidence_refs: Vec<String>,
	pub change_type: Option<String>,
	pub caused_by: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LoadedChangesetFile {
	pub path: PathBuf,
	pub summary: Option<String>,
	pub details: Option<String>,
	pub targets: Vec<LoadedChangesetTarget>,
	pub signals: Vec<ChangeSignal>,
}

fn default_parent_bump() -> BumpSeverity {
	BumpSeverity::Patch
}

fn default_warn_on_group_mismatch() -> bool {
	true
}

fn merge_cli_commands(cli: BTreeMap<String, RawCliCommandDefinition>) -> Vec<CliCommandDefinition> {
	let mut merged = default_cli_commands();

	for (name, definition) in cli {
		let command = CliCommandDefinition {
			name: name.clone(),
			help_text: definition.help_text,
			inputs: definition.inputs,
			steps: definition.steps,
			dry_run: definition.dry_run,
		};

		if let Some(existing) = merged
			.iter_mut()
			.find(|cli_command| cli_command.name == name)
		{
			*existing = command;
		} else {
			merged.push(command);
		}
	}

	merged
}

fn render_changelog_path_template(template: &str, package_path: &Path) -> String {
	let path = package_path.to_string_lossy();
	let package_dir = package_path
		.file_name()
		.map(|s| s.to_string_lossy().into_owned())
		.unwrap_or_default();
	let package_name = package_path
		.file_stem()
		.map(|s| s.to_string_lossy().into_owned())
		.unwrap_or_default();

	template
		.replace("{{package_dir}}", &package_dir)
		.replace("{{package_name}}", &package_name)
		.replace("{{ path }}", &path)
}

impl RawChangelogConfig {
	fn as_defaults_definition(&self) -> ChangelogDefinition {
		match self {
			Self::Legacy(RawChangelogDefinition::Enabled(false)) => ChangelogDefinition::Disabled,
			Self::Legacy(RawChangelogDefinition::Enabled(true)) => {
				ChangelogDefinition::PackageDefault
			}
			Self::Legacy(RawChangelogDefinition::Path(path_pattern)) => {
				ChangelogDefinition::PathPattern(path_pattern.clone())
			}

			Self::Detailed(table) if matches!(table.enabled, Some(false)) => {
				ChangelogDefinition::Disabled
			}

			Self::Detailed(table) => {
				table.path.clone().map_or(
					ChangelogDefinition::PackageDefault,
					ChangelogDefinition::PathPattern,
				)
			}
		}
	}

	fn format(&self) -> Option<ChangelogFormat> {
		match self {
			Self::Legacy(_) => None,
			Self::Detailed(table) => table.format,
		}
	}

	fn include(&self) -> Option<&RawGroupChangelogInclude> {
		match self {
			Self::Legacy(_) => None,
			Self::Detailed(table) => table.include.as_ref(),
		}
	}

	fn initial_header(&self) -> Option<String> {
		match self {
			Self::Legacy(_) => None,
			Self::Detailed(table) => {
				table
					.initial_header
					.as_ref()
					.filter(|header| !header.trim().is_empty())
					.cloned()
			}
		}
	}

	fn is_disabled(&self) -> bool {
		match self {
			Self::Legacy(definition) => {
				matches!(definition, RawChangelogDefinition::Enabled(false))
			}
			Self::Detailed(table) => matches!(table.enabled, Some(false)),
		}
	}

	fn resolve_for_package(
		&self,
		package_path: &Path,
		treat_string_as_pattern: bool,
	) -> Option<PathBuf> {
		match self {
			Self::Legacy(RawChangelogDefinition::Enabled(false)) => None,
			Self::Legacy(RawChangelogDefinition::Enabled(true)) => {
				Some(package_path.join("CHANGELOG.md"))
			}
			Self::Legacy(RawChangelogDefinition::Path(path)) => {
				Some(resolve_changelog_path(
					path,
					package_path,
					treat_string_as_pattern,
				))
			}

			Self::Detailed(table) if matches!(table.enabled, Some(false)) => None,
			Self::Detailed(table) => {
				Some(table.path.as_deref().map_or_else(
					|| package_path.join("CHANGELOG.md"),
					|path| resolve_changelog_path(path, package_path, treat_string_as_pattern),
				))
			}
		}
	}

	fn resolve_for_group(&self) -> Option<PathBuf> {
		match self {
			Self::Legacy(RawChangelogDefinition::Enabled(false | true)) => None,
			Self::Legacy(RawChangelogDefinition::Path(path)) => Some(PathBuf::from(path)),

			Self::Detailed(table) if matches!(table.enabled, Some(false)) => None,
			Self::Detailed(table) => table.path.as_ref().map(PathBuf::from),
		}
	}
}

fn resolve_changelog_path(
	path: &str,
	package_path: &Path,
	treat_string_as_pattern: bool,
) -> PathBuf {
	if treat_string_as_pattern {
		return PathBuf::from(render_changelog_path_template(path, package_path));
	}

	PathBuf::from(path)
}

fn parse_group_changelog_include(
	config_contents: &str,
	group_id: &str,
	group_packages: &[String],
	include: Option<&RawGroupChangelogInclude>,
) -> MonochangeResult<GroupChangelogInclude> {
	let Some(include) = include else {
		return Ok(GroupChangelogInclude::All);
	};

	match include {
		RawGroupChangelogInclude::Mode(mode) => match mode.as_str() {
			"all" => Ok(GroupChangelogInclude::All),
			"group-only" => Ok(GroupChangelogInclude::GroupOnly),
			_ => Err(config_diagnostic(
				config_contents,
				format!(
					"group `{group_id}` changelog include must be `\"all\"`, `\"group-only\"`, or an array of member package ids"
				),
				vec![config_field_label(
					config_contents,
					"group",
					&format!("{group_id}.changelog"),
					"include",
					"group changelog include",
				)],
				Some(
					"use `include = \"all\"`, `include = \"group-only\"`, or `include = [\"member-id\"]`"
						.to_string(),
				),
			)),
		},

		RawGroupChangelogInclude::Packages(package_ids) => {
			let mut selected = BTreeSet::new();
			for package_id in package_ids {
				if package_id.trim().is_empty() {
					return Err(config_diagnostic(
						config_contents,
						format!(
							"group `{group_id}` changelog include entries must not be empty"
						),
						vec![config_field_label(
							config_contents,
							"group",
							&format!("{group_id}.changelog"),
							"include",
							"group changelog include member",
						)],
						Some(
							"remove the empty value or replace it with a package id declared in the group"
								.to_string(),
						),
					));
				}

				if !group_packages.iter().any(|member| member == package_id) {
					return Err(config_diagnostic(
						config_contents,
						format!(
							"group `{group_id}` changelog include entry `{package_id}` must reference a package declared in that group"
						),
						vec![config_field_label(
							config_contents,
							"group",
							&format!("{group_id}.changelog"),
							"include",
							"group changelog include member",
						)],
						Some(
							"list only package ids from `group.<id>.packages` in `group.<id>.changelog.include`"
								.to_string(),
						),
					));
				}

				selected.insert(package_id.clone());
			}
			if selected.is_empty() {
				Ok(GroupChangelogInclude::GroupOnly)
			} else {
				Ok(GroupChangelogInclude::Selected(selected))
			}
		}
	}
}

#[must_use]
/// Return the canonical `monochange.toml` path under `root`.
pub fn config_path(root: &Path) -> PathBuf {
	root.join(CONFIG_FILE)
}

/// Workspace-relative path to the optional branch-level configuration overrides file.
pub const OVERRIDES_CONFIG_PATH: &str = ".monochange/overrides.toml";

#[must_use]
/// Return the canonical `.monochange/overrides.toml` path under `root`.
pub fn overrides_config_path(root: &Path) -> PathBuf {
	root.join(OVERRIDES_CONFIG_PATH)
}

#[allow(clippy::match_same_arms)]
fn package_type_to_ecosystem_type(package_type: PackageType) -> EcosystemType {
	match package_type {
		PackageType::Cargo => EcosystemType::Cargo,
		PackageType::Npm => EcosystemType::Npm,
		PackageType::Deno => EcosystemType::Deno,
		PackageType::Dart => EcosystemType::Dart,
		PackageType::Python => EcosystemType::Python,
		PackageType::Go => EcosystemType::Go,
		// GitHub Actions has no registry or dependency metadata; the npm
		// mapping only matters for the injected sibling `package.json`
		// versioned file.
		PackageType::GitHubActions => EcosystemType::Npm,
		PackageType::Swift => EcosystemType::Swift,
		PackageType::CocoaPods => EcosystemType::CocoaPods,
		PackageType::Gradle => EcosystemType::Gradle,
		_ => EcosystemType::Cargo,
	}
}

/// Release-behavior defaults a package type implies when config does not
/// override them.
#[derive(Debug, Clone, Default)]
struct PackageTypePreset {
	version_source: Option<VersionSource>,
	initial_version: Option<Version>,
	floating_tags: Vec<FloatingTagFormat>,
	tag: Option<bool>,
	release: Option<bool>,
	publish_enabled: Option<bool>,
}

fn package_type_preset(package_type: PackageType) -> PackageTypePreset {
	match package_type {
		PackageType::GitHubActions => {
			PackageTypePreset {
				version_source: Some(VersionSource::Tag),
				initial_version: Some(Version::new(0, 1, 0)),
				floating_tags: vec![
					FloatingTagFormat("v{{ major }}.{{ minor }}".to_string()),
					FloatingTagFormat("v{{ major }}".to_string()),
				],
				tag: Some(true),
				release: Some(true),
				publish_enabled: Some(false),
			}
		}
		_ => PackageTypePreset::default(),
	}
}

fn normalize_versioned_files(
	contents: &str,
	versioned_files: Vec<RawVersionedFileDefinition>,
	inferred_ecosystem_type: EcosystemType,
	owner_kind: &str,
	owner_id: &str,
	allow_shorthand: bool,
) -> MonochangeResult<Vec<VersionedFileDefinition>> {
	versioned_files
		.into_iter()
		.map(|versioned_file| match versioned_file {
			RawVersionedFileDefinition::Detailed(definition) => Ok(definition),
			RawVersionedFileDefinition::Path(path) if allow_shorthand => {
				Ok(VersionedFileDefinition {
					path,
					ecosystem_type: Some(inferred_ecosystem_type),
					format: None,
					prefix: None,
					fields: None,
					name: None,
					missing_field_behavior: monochange_core::MissingFieldBehavior::default(),
					regex: None,
					value_template: None,
				})
			}

			RawVersionedFileDefinition::Path(_) => Err(config_diagnostic(
				contents,
				format!(
					"{owner_kind} `{owner_id}` uses bare-string `versioned_files`, but the ecosystem cannot be inferred here"
				),
				vec![config_section_label(
					contents,
					owner_kind,
					owner_id,
					"bare-string versioned_files not allowed here",
				)],
				Some(
					"use `versioned_files = [{ path = \"...\", type = \"cargo\" }]` (or another explicit ecosystem type) for groups"
						.to_string(),
				),
			)),
		})
		.collect()
}

// patch-coverage:ignore-start -- ecosystem normalization delegates to publish/versioned-file normalizers covered by config tests.
fn normalize_ecosystem_settings(
	contents: &str,
	owner_id: &str,
	inferred_ecosystem_type: EcosystemType,
	raw: RawEcosystemSettings,
) -> MonochangeResult<EcosystemSettings> {
	validate_semver_checks_settings(contents, owner_id, &raw.semver_checks)?;

	if owner_id != "cargo" && raw.semver_checks != CargoSemverChecksSettings::default() {
		return Err(config_diagnostic(
			contents,
			format!("`ecosystems.{owner_id}.semver_checks` is only supported for Cargo"),
			vec![config_section_label(
				contents,
				"ecosystems",
				owner_id,
				"unsupported semantic analyzer configuration",
			)],
			Some("move this table to `[ecosystems.cargo.semver_checks]`".to_string()),
		));
	}

	let publish = normalize_publish_settings(
		contents,
		None,
		raw.publish,
		"ecosystems",
		owner_id,
		inferred_ecosystem_type,
	)?;
	let versioned_files = normalize_versioned_files(
		contents,
		raw.versioned_files,
		inferred_ecosystem_type,
		"ecosystems",
		owner_id,
		true,
	)?;

	Ok(EcosystemSettings {
		enabled: raw.enabled,
		roots: raw.roots,
		exclude: raw.exclude,
		dependency_version_prefix: raw.dependency_version_prefix,
		versioned_files,
		lockfile_commands: raw.lockfile_commands,
		publish,
		publish_order: raw.publish_order,
		auto_discover: normalize_auto_discover_settings(raw.auto_discover),
		semver_checks: raw.semver_checks,
	})
}

fn validate_semver_checks_settings(
	contents: &str,
	owner_id: &str,
	settings: &CargoSemverChecksSettings,
) -> MonochangeResult<()> {
	if !(1..=1_800).contains(&settings.timeout_seconds) {
		return Err(semver_checks_config_error(
			contents,
			owner_id,
			"`timeout_seconds` must be between 1 and 1800",
		));
	}

	if settings.matrix.is_empty() {
		return Err(semver_checks_config_error(
			contents,
			owner_id,
			"`matrix` must contain at least one feature and target combination",
		));
	}

	if settings.matrix.len() > 16 {
		return Err(semver_checks_config_error(
			contents,
			owner_id,
			"`matrix` cannot contain more than 16 combinations",
		));
	}

	let mut names = BTreeSet::new();

	for cell in &settings.matrix {
		validate_semver_matrix_cell(contents, owner_id, cell, &mut names)?;
	}

	Ok(())
}

fn validate_semver_matrix_cell(
	contents: &str,
	owner_id: &str,
	cell: &CargoSemverMatrixCell,
	names: &mut BTreeSet<String>,
) -> MonochangeResult<()> {
	let name = cell.name.trim();

	if name.is_empty() {
		return Err(semver_checks_config_error(
			contents,
			owner_id,
			"every matrix cell must have a non-empty `name`",
		));
	}

	if !names.insert(name.to_string()) {
		return Err(semver_checks_config_error(
			contents,
			owner_id,
			&format!("matrix cell name `{name}` is duplicated"),
		));
	}

	if cell
		.target
		.as_deref()
		.is_some_and(|target| target.trim().is_empty())
	{
		return Err(semver_checks_config_error(
			contents,
			owner_id,
			&format!("matrix cell `{name}` has an empty `target`"),
		));
	}

	for feature in cell
		.features
		.iter()
		.chain(&cell.baseline_features)
		.chain(&cell.current_features)
	{
		if feature.trim().is_empty() || feature.contains(',') {
			return Err(semver_checks_config_error(
				contents,
				owner_id,
				&format!(
					"matrix cell `{name}` contains an empty feature or a feature with a comma"
				),
			));
		}
	}
	Ok(())
}

fn semver_checks_config_error(contents: &str, owner_id: &str, message: &str) -> MonochangeError {
	config_diagnostic(
		contents,
		message.to_string(),
		vec![config_section_label(
			contents,
			"ecosystems",
			owner_id,
			"invalid cargo-semver-checks matrix",
		)],
		Some(
			"define a bounded, uniquely named matrix under `[ecosystems.cargo.semver_checks]`"
				.to_string(),
		),
	)
}

fn normalize_auto_discover_settings(
	raw: Option<RawAutoDiscoverSettings>,
) -> Option<AutoDiscoverSettings> {
	let raw_settings = raw?;

	let id = raw_settings
		.id
		.unwrap_or_else(monochange_core::default_auto_discover_id);

	let defaults = raw_settings
		.defaults
		.map(|raw_defaults| {
			AutoDiscoverPackageDefaults {
				tag: raw_defaults.tag,
				release: raw_defaults.release,
				version_format: raw_defaults.version_format,
			}
		})
		.unwrap_or_default();

	Some(AutoDiscoverSettings {
		include: raw_settings.include,
		exclude: raw_settings.exclude,
		id,
		defaults,
	})
}
// patch-coverage:ignore-end
/// Return the manifest filename for each ecosystem type.
#[must_use]
pub(crate) fn manifest_file_for_ecosystem(
	ecosystem_type: EcosystemType,
) -> &'static [&'static str] {
	match ecosystem_type {
		EcosystemType::Cargo => &["Cargo.toml"],
		EcosystemType::Npm => &["package.json"],
		EcosystemType::Deno => &["deno.json", "deno.jsonc"],
		EcosystemType::Dart => &["pubspec.yaml"],
		EcosystemType::Python => &["pyproject.toml"],
		EcosystemType::Go => &["go.mod"],
		EcosystemType::Swift => &["Package.swift"],
		EcosystemType::Gradle => &["gradle.properties"],
		// CocoaPods podspecs are named after the pod, so config-layer
		// auto-discovery has no fixed manifest name to look for; the
		// CocoaPods adapter discovers them during workspace discovery.
		// patch-coverage:ignore-start -- future-proof fallback for non-exhaustive external enum.
		_ => &[],
		// patch-coverage:ignore-end
	}
}

/// Extract the package name from a manifest file's contents.
///
/// Uses simple string parsing (no full TOML/JSON/YAML parsing) to find the
/// `name` field. Returns `None` when the name cannot be determined.
fn extract_manifest_name(contents: &str, ecosystem_type: EcosystemType) -> Option<String> {
	match ecosystem_type {
		EcosystemType::Cargo => extract_toml_table_field(contents, "package", "name"),
		EcosystemType::Npm | EcosystemType::Deno => extract_json_name_field(contents),
		EcosystemType::Dart => extract_yaml_name_field(contents),
		EcosystemType::Python => extract_toml_table_field(contents, "project", "name"),
		EcosystemType::Swift => monochange_swift::parse_package_name(contents),
		EcosystemType::CocoaPods => monochange_cocoapods::parse_podspec_name(contents),
		EcosystemType::Gradle => {
			monochange_gradle::parse_properties(contents).remove("POM_ARTIFACT_ID")
		}
		_ => None,
	}
}

/// Extract a `name = "value"` field from a TOML `[section]` block.
fn extract_toml_table_field(contents: &str, section: &str, field: &str) -> Option<String> {
	let section_header = format!("[{section}]");
	let mut in_section = false;

	for line in contents.lines() {
		let trimmed = line.trim();

		if trimmed.starts_with('#') {
			continue;
		}

		if trimmed.starts_with('[') {
			in_section = trimmed == section_header;

			continue;
		}

		if in_section && let Some(value) = parse_toml_field(trimmed, field) {
			return Some(value);
		}
	}

	None
}

/// Parse a `field = "value"` line from TOML, returning the quoted value.
fn parse_toml_field(line: &str, field: &str) -> Option<String> {
	let prefix = format!("{field} = \"");

	if line.starts_with(&prefix) {
		let value_start = field.len() + 4;
		let rest = &line[value_start..];

		if let Some(end) = rest.find('"') {
			return Some(rest[..end].to_string());
		}
	}

	None
}

/// Extract `"name"` from a JSON document.
fn extract_json_name_field(contents: &str) -> Option<String> {
	for line in contents.lines() {
		let trimmed = line.trim();

		if trimmed.starts_with("\"name\"")
			&& let Some(value) = extract_json_string_value(trimmed)
		{
			return Some(value);
		}
	}

	None
}

/// Given a line like `"name": "value",`, extract `value`.
fn extract_json_string_value(line: &str) -> Option<String> {
	let colon_pos = line.find(':')?;
	let after_colon = line[colon_pos + 1..].trim();

	if let Some(inner) = after_colon.strip_prefix('"')
		&& let Some(end) = inner.find('"')
	{
		return Some(inner[..end].to_string());
	}
	None
}

/// Extract `name:` from a YAML document (first top-level key).
fn extract_yaml_name_field(contents: &str) -> Option<String> {
	for line in contents.lines() {
		let trimmed = line.trim();

		if trimmed.starts_with('#') || trimmed.is_empty() {
			continue;
		}

		// patch-coverage:ignore-start -- simple YAML extraction keeps parser dependency-free.
		if trimmed.starts_with("name:") || trimmed.starts_with("name :") {
			let rest = trimmed
				.strip_prefix("name:")
				.or_else(|| trimmed.strip_prefix("name :"))?;
			let value = rest.trim().trim_matches('"').trim_matches('\'');

			if !value.is_empty() {
				return Some(value.to_string());
			}
		}

		if !trimmed.starts_with("name") && !trimmed.starts_with('{') {
			break;
		}

		// patch-coverage:ignore-end
	}

	None
}

fn render_auto_discover_id(
	template: &str,
	name: &str,
	path: &Path,
	manifest: &Path,
	ecosystem_type: EcosystemType,
) -> String {
	template
		.replace("{{ name }}", name)
		.replace("{{name}}", name)
		.replace("{{ path }}", &path_to_template_value(path))
		.replace("{{path}}", &path_to_template_value(path))
		.replace("{{ sanitized_path }}", &sanitize_template_path(path))
		.replace("{{sanitized_path}}", &sanitize_template_path(path))
		.replace("{{ manifest }}", &path_to_template_value(manifest))
		.replace("{{manifest}}", &path_to_template_value(manifest))
		.replace("{{ ecosystem }}", ecosystem_name(ecosystem_type))
		.replace("{{ecosystem}}", ecosystem_name(ecosystem_type))
}

fn path_to_template_value(path: &Path) -> String {
	path.components()
		.map(|component| component.as_os_str().to_string_lossy())
		.collect::<Vec<_>>()
		.join("/")
}

fn sanitize_template_path(path: &Path) -> String {
	path.components()
		.map(|component| {
			component
				.as_os_str()
				.to_string_lossy()
				.chars()
				.map(|ch| {
					if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
						ch
					} else {
						'_'
					}
				})
				.collect::<String>()
		})
		.collect::<Vec<_>>()
		.join("__")
}

fn ecosystem_name(ecosystem_type: EcosystemType) -> &'static str {
	match ecosystem_type {
		EcosystemType::Cargo => "cargo",
		EcosystemType::Npm => "npm",
		EcosystemType::Deno => "deno",
		EcosystemType::Dart => "dart",
		EcosystemType::Python => "python",
		EcosystemType::Go => "go",
		EcosystemType::Swift => "swift",
		EcosystemType::CocoaPods => "cocoapods",
		EcosystemType::Gradle => "gradle",
		// patch-coverage:ignore-start -- future-proof fallback for non-exhaustive external enum.
		_ => "unknown",
		// patch-coverage:ignore-end
	}
}

fn literal_auto_discover_walk_root(pattern: &str) -> PathBuf {
	let mut prefix = PathBuf::new();

	for component in Path::new(pattern).components() {
		let text = component.as_os_str().to_string_lossy();

		if text.contains('*') || text.contains('?') || text.contains('[') {
			break;
		}

		prefix.push(component.as_os_str());
	}

	prefix
}

/// Discover packages from a single ecosystem using its auto-discover settings.
///
/// Walks directories matching `include` glob patterns, skips those matching
/// `exclude` patterns, and reads the ecosystem manifest file to determine
/// package identity. Returns a list of discovered packages.
pub(crate) fn discover_packages_from_ecosystem(
	root: &Path,
	ecosystem_type: EcosystemType,
	auto_discover: &AutoDiscoverSettings,
) -> MonochangeResult<Vec<DiscoveredPackage>> {
	let manifest_filenames = manifest_file_for_ecosystem(ecosystem_type);
	// patch-coverage:ignore-start -- defensive branch for future non-exhaustive ecosystem variants.
	if manifest_filenames.is_empty() && ecosystem_type != EcosystemType::CocoaPods {
		return Ok(Vec::new());
	}

	// patch-coverage:ignore-end
	let include_patterns: Vec<Pattern> = auto_discover
		.include
		.iter()
		.map(|pattern| {
			Pattern::new(pattern).map_err(|error| {
				MonochangeError::Config(format!(
					"[ecosystems.{}.auto_discover].include contains invalid glob pattern `{pattern}`: {error}",
					ecosystem_name(ecosystem_type)
				))
			})
		})
		.collect::<MonochangeResult<_>>()?;

	let exclude_patterns: Vec<Pattern> = auto_discover
		.exclude
		.iter()
		.map(|pattern| {
			Pattern::new(pattern).map_err(|error| {
				MonochangeError::Config(format!(
					"[ecosystems.{}.auto_discover].exclude contains invalid glob pattern `{pattern}`: {error}",
					ecosystem_name(ecosystem_type)
				))
			})
		})
		.collect::<MonochangeResult<_>>()?;

	if include_patterns.is_empty() {
		return Ok(Vec::new());
	}

	let mut discovered = Vec::new();
	let mut seen_paths = HashSet::<PathBuf>::new();

	for (include_pattern, include_text) in include_patterns.iter().zip(&auto_discover.include) {
		let literal_walk_root = literal_auto_discover_walk_root(include_text);
		let search_root = if literal_walk_root.as_os_str().is_empty() {
			root.to_path_buf()
		} else {
			root.join(&literal_walk_root)
		};

		if !search_root.exists() {
			continue;
		}

		let walker = WalkBuilder::new(&search_root)
			.hidden(false)
			.git_ignore(true)
			.git_global(false)
			.git_exclude(false)
			.build();

		for entry in walker.filter_map(Result::ok) {
			let path = entry.path();

			if !path.is_dir() {
				continue;
			}

			let relative = path.strip_prefix(root).unwrap_or(path);

			if !include_pattern.matches_path(relative) {
				continue;
			}

			if exclude_patterns
				.iter()
				.any(|exc| exc.matches_path(relative))
			{
				continue;
			}

			let manifest_paths = if ecosystem_type == EcosystemType::CocoaPods {
				monochange_cocoapods::find_podspec_in(path)
					.into_iter()
					.collect::<Vec<_>>()
			} else {
				manifest_filenames
					.iter()
					.map(|name| path.join(name))
					.collect()
			};

			for manifest_path in manifest_paths {
				if !manifest_path.is_file() {
					continue;
				}

				if seen_paths.contains(relative) {
					break;
				}

				let contents = fs::read_to_string(&manifest_path).map_err(|e| {
					MonochangeError::IoSource {
						path: manifest_path.clone(),
						source: e,
					}
				})?;

				let fallback_name = relative
					.file_name()
					.unwrap_or(relative.as_os_str())
					.to_string_lossy()
					.into_owned();
				let package_name = extract_manifest_name(&contents, ecosystem_type)
					.unwrap_or_else(|| fallback_name.clone());
				let manifest_relative = manifest_path.strip_prefix(root).unwrap_or(&manifest_path);
				let id = render_auto_discover_id(
					&auto_discover.id,
					&package_name,
					relative,
					manifest_relative,
					ecosystem_type,
				);

				discovered.push(DiscoveredPackage {
					id,
					path: relative.to_path_buf(),
					ecosystem_type,
				});
				seen_paths.insert(relative.to_path_buf());
				break;
			}
		}
	}

	Ok(discovered)
}

fn default_publish_registry_for_ecosystem(
	inferred_ecosystem_type: EcosystemType,
) -> Option<PublishRegistry> {
	match inferred_ecosystem_type {
		EcosystemType::Cargo => Some(PublishRegistry::Builtin(RegistryKind::CratesIo)),
		EcosystemType::Npm => Some(PublishRegistry::Builtin(RegistryKind::Npm)),
		EcosystemType::Deno => Some(PublishRegistry::Builtin(RegistryKind::Jsr)),
		EcosystemType::Dart => Some(PublishRegistry::Builtin(RegistryKind::PubDev)),
		EcosystemType::Python => Some(PublishRegistry::Builtin(RegistryKind::Pypi)),
		EcosystemType::Go => Some(PublishRegistry::Builtin(RegistryKind::GoProxy)),
		EcosystemType::CocoaPods => Some(PublishRegistry::Builtin(RegistryKind::CocoaPodsTrunk)),
		EcosystemType::Gradle => Some(PublishRegistry::Builtin(RegistryKind::MavenCentral)),
		_ => None,
	}
}

fn normalize_trusted_publishing_settings(
	base: Option<&TrustedPublishingSettings>,
	raw: Option<RawTrustedPublishingSettings>,
) -> TrustedPublishingSettings {
	let mut settings = base.cloned().unwrap_or_default();

	match raw {
		Some(RawTrustedPublishingSettings::Enabled(enabled)) => {
			settings.enabled = enabled;
		}
		Some(RawTrustedPublishingSettings::Detailed(details)) => {
			if let Some(enabled) = details.enabled {
				settings.enabled = enabled;
			}
			if let Some(mode) = details.mode {
				settings.mode = mode;
			}
			if let Some(repository) = details.repository {
				settings.repository = Some(repository);
			}
			if let Some(workflow) = details.workflow {
				settings.workflow = Some(workflow);
			}
			if let Some(environment) = details.environment {
				settings.environment = Some(environment);
			}
		}
		None => {}
	}

	settings
}

fn normalize_publish_attestation_settings(
	base: Option<&PublishAttestationSettings>,
	raw: &RawPublishAttestationSettings,
) -> PublishAttestationSettings {
	let mut settings = base.cloned().unwrap_or_default();

	if let Some(require_registry_provenance) = raw.require_registry_provenance {
		settings.require_registry_provenance = require_registry_provenance;
	}

	settings
}

fn normalize_publish_settings(
	contents: &str,
	base: Option<&PublishSettings>,
	raw: RawPublishSettings,
	owner_kind: &str,
	owner_id: &str,
	inferred_ecosystem_type: EcosystemType,
) -> MonochangeResult<PublishSettings> {
	let mut settings = base.cloned().unwrap_or_else(|| {
		PublishSettings {
			registry: default_publish_registry_for_ecosystem(inferred_ecosystem_type),
			..PublishSettings::default()
		}
	});

	if let Some(enabled) = raw.enabled {
		settings.enabled = enabled;
	}

	if let Some(mode) = raw.mode {
		settings.mode = mode;
	}

	if let Some(registry) = raw.registry {
		settings.registry = Some(registry);
	}

	if let Some(flow) = raw.flow {
		settings.flow = flow;
	}

	settings.trusted_publishing = normalize_trusted_publishing_settings(
		base.map(|settings| &settings.trusted_publishing),
		raw.trusted_publishing,
	);
	settings.attestations = normalize_publish_attestation_settings(
		base.map(|settings| &settings.attestations),
		&raw.attestations,
	);

	if let Some(enforce) = raw.rate_limits.enforce {
		settings.rate_limits.enforce = enforce;
	}

	if let Some(timeout_seconds) = raw.timeout.timeout_seconds {
		settings.timeout.timeout_seconds = timeout_seconds;
	}

	if let Some(retries) = raw.timeout.retries {
		settings.timeout.retries = retries;
	}

	if let Some(fail_on_duplicate) = raw.fail_on_duplicate {
		settings.fail_on_duplicate = fail_on_duplicate;
	}

	if raw.placeholder.readme.is_some() {
		settings.placeholder.readme_file = None;
		settings.placeholder.readme = raw.placeholder.readme;
	}

	if raw.placeholder.readme_file.is_some() {
		settings.placeholder.readme = None;
		settings.placeholder.readme_file = raw.placeholder.readme_file;
	}

	if settings.placeholder.readme.is_some() && settings.placeholder.readme_file.is_some() {
		return Err(config_diagnostic(
			contents,
			format!(
				"{owner_kind} `{owner_id}` publish.placeholder cannot set both `readme` and `readme_file`"
			),
			vec![config_section_label(
				contents,
				owner_kind,
				owner_id,
				"publish placeholder readme conflict",
			)],
			Some("set either inline `readme` text or `readme_file`, but not both".to_string()),
		));
	}

	let default_registry = default_publish_registry_for_ecosystem(inferred_ecosystem_type);

	if settings.mode == PublishMode::Builtin && settings.registry != default_registry {
		return Err(config_diagnostic(
			contents,
			format!(
				"{owner_kind} `{owner_id}` uses built-in publishing with an unsupported registry override"
			),
			vec![config_section_label(
				contents,
				owner_kind,
				owner_id,
				"unsupported built-in publish registry",
			)],
			Some(
				"remove the registry override to use the default public registry for that ecosystem, or set `mode = \"external\"` for custom/private registries".to_string(),
			),
		));
	}

	if settings.flow != PublishFlow::Direct && inferred_ecosystem_type != EcosystemType::Npm {
		return Err(config_diagnostic(
			contents,
			format!(
				"{owner_kind} `{owner_id}` uses staged publishing for an ecosystem without staged publish support"
			),
			vec![config_section_label(
				contents,
				owner_kind,
				owner_id,
				"unsupported staged publish flow",
			)],
			Some(
				"remove `flow = \"staged\"`; only `[ecosystems.npm.publish]` and npm packages support staged publishing".to_string(),
			),
		));
	}

	Ok(settings)
}

fn load_raw_configuration(root: &Path) -> MonochangeResult<(String, RawWorkspaceConfiguration)> {
	let path = config_path(root);
	let contents = if path.exists() {
		fs::read_to_string(&path).map_err(|error| {
			MonochangeError::Io(format!("failed to read {}: {error}", path.display()))
		})?
	} else {
		String::new()
	};
	let raw = if path.exists() {
		toml::from_str::<RawWorkspaceConfiguration>(&contents)
			.map_err(|error| toml_syntax_diagnostic(&path, &contents, &error))?
	} else {
		RawWorkspaceConfiguration::default()
	};

	Ok((contents, raw))
}

/// Load only CLI command metadata from `monochange.toml`.
///
/// This intentionally skips package, group, ecosystem, and versioned-file
/// validation so CLI help and command pre-parsing stay independent of expensive
/// workspace discovery.
#[must_use = "the CLI command result must be checked"]
pub fn load_cli_commands(root: &Path) -> MonochangeResult<Vec<CliCommandDefinition>> {
	let (_, raw) = load_raw_configuration(root)?;
	Ok(merge_cli_commands(raw.cli))
}

/// Pair a bump propagation mode with its optional clamp and validate the
/// pairing at one layer (`[[package]]`, `group`, or `[defaults]`):
/// `bump_propagation_max` requires `inherit`; any fixed severity passes
/// through as a floor.
#[allow(clippy::too_many_arguments, clippy::option_as_ref_cloned)]
fn resolve_bump_propagation(
	contents: &str,
	owner_kind: &str,
	id: &str,
	mode: Option<BumpPropagationMode>,
	max: Option<BumpSeverity>,
) -> MonochangeResult<Option<BumpPropagation>> {
	let Some(mode) = mode else {
		if max.is_some() {
			return Err(config_diagnostic(
				contents,
				format!(
					"{owner_kind} `{id}` sets `bump_propagation_max` without `bump_propagation = \"inherit\"`"
				),
				vec![config_section_label(
					contents,
					owner_kind,
					id,
					"bump_propagation_max without inherit",
				)],
				Some(
					"set `bump_propagation = \"inherit\"` to clamp with `bump_propagation_max`, or remove `bump_propagation_max`"
						.to_string(),
				),
			));
		}

		return Ok(None);
	};

	if mode != BumpPropagationMode::Inherit && max.is_some() {
		return Err(config_diagnostic(
			contents,
			format!(
				"{owner_kind} `{id}` sets `bump_propagation_max` without `bump_propagation = \"inherit\"`"
			),
			vec![config_section_label(
				contents,
				owner_kind,
				id,
				"bump_propagation_max without inherit",
			)],
			Some(
				"set `bump_propagation = \"inherit\"` to clamp with `bump_propagation_max`, or remove `bump_propagation_max`"
					.to_string(),
			),
		));
		// patch-coverage:ignore-end
	}

	Ok(Some(BumpPropagation { mode, max }))
}

#[allow(clippy::too_many_arguments)]
fn build_package_definitions(
	contents: &str,
	packages: BTreeMap<String, RawPackageDefinition>,
	default_package_type: Option<PackageType>,
	default_version_source: Option<VersionSource>,
	default_package_changelog: Option<&RawChangelogConfig>,
	default_changelog_format: ChangelogFormat,
	default_versioned_files: &[VersionedFileDefinition],
	cargo_ecosystem: &EcosystemSettings,
	npm_ecosystem: &EcosystemSettings,
	deno_ecosystem: &EcosystemSettings,
	dart_ecosystem: &EcosystemSettings,
	python_ecosystem: &EcosystemSettings,
	go_ecosystem: &EcosystemSettings,
	swift_ecosystem: &EcosystemSettings,
	cocoapods_ecosystem: &EcosystemSettings,
	gradle_ecosystem: &EcosystemSettings,
) -> MonochangeResult<Vec<PackageDefinition>> {
	packages
		.into_iter()
		.map(|(id, package)| {
			let package_type = package.package_type.or(default_package_type).ok_or_else(|| {
				config_diagnostic(
					contents,
					format!(
						"package `{id}` must declare `type` or set `[defaults].package_type`"
					),
					vec![config_section_label(
						contents,
						"package",
						&id,
						"package missing type",
					)],
					Some(
						"set `type = \"cargo\"` (or another supported type) on the package, or set `[defaults].package_type` for a single-ecosystem repository"
							.to_string(),
					),
				)
			})?;
			let preset = package_type_preset(package_type);
			let version_source = package
				.version_source
				.or(preset.version_source)
				.or(default_version_source)
				.unwrap_or_default();
			let initial_version = package.initial_version.or(preset.initial_version.clone());
			let floating_tags = if package.floating_tags.is_empty() {
				preset.floating_tags.clone()
			} else {
				package.floating_tags.clone()
			};

			let tag = package.tag.or(preset.tag).unwrap_or(false);
			let release = package.release.or(preset.release).unwrap_or(false);
			// An explicit `changelog = false` on the package must win over
			// `[defaults.changelog]`. `resolve_for_package` returns `None` both
			// for a disabled definition and for one it cannot resolve, so
			// consult the disabled flag directly before falling back to the
			// workspace default. Without this a package cannot opt out of a
			// default changelog path pattern.
			let changelog = match package.changelog.as_ref() {
				Some(definition) if definition.is_disabled() => None,
				Some(definition) => definition
					.resolve_for_package(&package.path, false)
					.map(|path| ChangelogTarget {
						path,
						format: definition.format().unwrap_or(default_changelog_format),
						initial_header: definition
							.initial_header()
							.or_else(|| default_package_changelog.and_then(RawChangelogConfig::initial_header)),
					}),
				None => default_package_changelog.and_then(|definition| {
					definition.resolve_for_package(&package.path, true).map(|path| ChangelogTarget {
						path,
						format: definition.format().unwrap_or(default_changelog_format),
						initial_header: definition.initial_header(),
					})
				}),
			};

			let inferred_ecosystem_type = package_type_to_ecosystem_type(package_type);
			let inherited_versioned_files = if package.ignore_ecosystem_versioned_files {
				Vec::new()
			} else {
				match inferred_ecosystem_type {
					EcosystemType::Cargo => cargo_ecosystem.versioned_files.clone(),
					EcosystemType::Npm => npm_ecosystem.versioned_files.clone(),
					EcosystemType::Deno => deno_ecosystem.versioned_files.clone(),
					EcosystemType::Dart => dart_ecosystem.versioned_files.clone(),
					EcosystemType::Python => python_ecosystem.versioned_files.clone(),
					EcosystemType::Go => go_ecosystem.versioned_files.clone(),
					EcosystemType::Swift => swift_ecosystem.versioned_files.clone(),
					EcosystemType::CocoaPods => cocoapods_ecosystem.versioned_files.clone(),
					EcosystemType::Gradle => gradle_ecosystem.versioned_files.clone(),
					_ => Vec::new(),
				}
			};

			let mut versioned_files = default_versioned_files.to_vec();
			versioned_files.extend(inherited_versioned_files);

			if package_type == PackageType::GitHubActions && !package.ignore_ecosystem_versioned_files
			{
				// Sync the version field of a sibling package.json so the
				// published action metadata and npm consumers can track the
				// released tag. Skipped automatically when the file is absent.
				versioned_files.push(VersionedFileDefinition {
					path: "package.json".to_string(),
					ecosystem_type: Some(EcosystemType::Npm),
					format: None,
					prefix: None,
					fields: None,
					name: None,
					missing_field_behavior: monochange_core::MissingFieldBehavior::Ignore,
					regex: None,
					value_template: None,
				});
			}
			versioned_files.extend(normalize_versioned_files(
				contents,
				package.versioned_files,
				inferred_ecosystem_type,
				"package",
				&id,
				true,
			)?);

			let package_publish_enabled = package.publish.enabled;
			let mut publish = normalize_publish_settings(
				contents,
				Some(match inferred_ecosystem_type {
					EcosystemType::Npm => &npm_ecosystem.publish,
					EcosystemType::Deno => &deno_ecosystem.publish,
					EcosystemType::Dart => &dart_ecosystem.publish,
					EcosystemType::Python => &python_ecosystem.publish,
					EcosystemType::Go => &go_ecosystem.publish,
					EcosystemType::Swift => &swift_ecosystem.publish,
					EcosystemType::CocoaPods => &cocoapods_ecosystem.publish,
					EcosystemType::Gradle => &gradle_ecosystem.publish,
					_ => &cargo_ecosystem.publish,
				}),

				package.publish,
				"package",
				&id,
				inferred_ecosystem_type,
			)?;

			if package_publish_enabled.is_none()
				&& let Some(publish_enabled) = preset.publish_enabled
			{
				publish.enabled = publish_enabled;
			}

			let bump_propagation = resolve_bump_propagation(
				contents,
				"package",
				&id,
				package.bump_propagation,
				package.bump_propagation_max,
			)?;

			Ok::<_, MonochangeError>(PackageDefinition {
				id,
				path: package.path,
				package_type,
				changelog,
				excluded_changelog_types: package.excluded_changelog_types,
				bump_propagation,
				empty_update_message: package.empty_update_message,
				release_title: package.release_title,
				changelog_version_title: package.changelog_version_title,
				versioned_files,
				ignore_ecosystem_versioned_files: package.ignore_ecosystem_versioned_files,
				ignored_paths: package.ignored_paths,
				additional_paths: package.additional_paths,
				tag,
				release,
				version_format: package.version_format,
				version_source,
				initial_version,
				floating_tags,
				bump_ceiling: package.bump_ceiling,
				classification_enforced: package.classification_enforced,
				cli: normalize_package_cli(package.cli),
				values: package.values,
				display_version: package.display_version,
				publish,
				prerelease: package.prerelease.map(RawPrereleaseOverride::into_override),
			})
		})
		.collect::<Result<Vec<_>, _>>()
}

/// Normalize a raw `[package.<id>].cli` value, expanding the bare command
/// string form into a detailed snapshot command definition.
fn normalize_package_cli(cli: Option<RawPackageCliDefinition>) -> Option<PackageCliDefinition> {
	let cli = cli?;

	let snapshot = match cli.snapshot {
		RawCliSnapshotCommand::Command(command) => {
			CliSnapshotCommandDefinition {
				command,
				cwd: None,
				shell: ShellConfig::default(),
			}
		}
		RawCliSnapshotCommand::Detailed(definition) => {
			CliSnapshotCommandDefinition {
				command: definition.command,
				cwd: definition.cwd,
				shell: definition.shell,
			}
		}
	};

	Some(PackageCliDefinition {
		name: cli.name,
		snapshot,
	})
}

fn normalize_group_packages(
	packages: Vec<RawGroupPackage>,
) -> (Vec<String>, BTreeMap<String, BumpSeverity>) {
	let mut package_ids = Vec::with_capacity(packages.len());
	let mut package_max_bumps = BTreeMap::new();

	for package in packages {
		match package {
			RawGroupPackage::Name(name) => package_ids.push(name),
			RawGroupPackage::Detailed(package) => {
				if package.max_bump != BumpSeverity::Major {
					package_max_bumps.insert(package.name.clone(), package.max_bump);
				}

				package_ids.push(package.name);
			}
		}
	}

	(package_ids, package_max_bumps)
}

fn build_group_definitions(
	contents: &str,
	groups: BTreeMap<String, RawGroupDefinition>,
	default_version_source: Option<VersionSource>,
	default_changelog_format: ChangelogFormat,
	default_changelog_initial_header: Option<&str>,
) -> MonochangeResult<Vec<GroupDefinition>> {
	groups
		.into_iter()
		.map(|(id, group)| {
			let (package_ids, package_max_bumps) = normalize_group_packages(group.packages);

			let changelog = match group.changelog.as_ref() {
				None => None,

				Some(definition) => match definition.resolve_for_group() {
					Some(path) => Some(ChangelogTarget {
						path,
						format: definition.format().unwrap_or(default_changelog_format),
						initial_header: definition
							.initial_header()
							.or_else(|| default_changelog_initial_header.map(str::to_string)),
					}),

					None if definition.is_disabled() => None,
					None => {
						return Err(config_diagnostic(
							contents,
							format!(
								"group `{id}` changelog must declare a `path` when changelog output is enabled"
							),
							vec![config_section_label(
								contents,
								"group",
								&id,
								"group changelog missing path",
							)],
							Some(
								"set `changelog = \"changelog.md\"` or `[group.<id>.changelog].path` when enabling grouped changelog output"
									.to_string(),
							),
						));
					}
				},
			};

			let changelog_include = parse_group_changelog_include(
				contents,
				&id,
				&package_ids,
				group.changelog.as_ref().and_then(RawChangelogConfig::include),
			)?;
			let bump_propagation = resolve_bump_propagation(
				contents,
				"group",
				&id,
				group.bump_propagation,
				group.bump_propagation_max,
			)?;

			Ok::<_, MonochangeError>(GroupDefinition {
				id: id.clone(),
				packages: package_ids,
				package_max_bumps,
				bump_propagation,
				changelog,
				changelog_include,
				excluded_changelog_types: group.excluded_changelog_types,
				empty_update_message: group.empty_update_message,
				release_title: group.release_title,
				changelog_version_title: group.changelog_version_title,
				versioned_files: normalize_versioned_files(
					contents,
					group.versioned_files,
					EcosystemType::Cargo,
					"group",
					&id,
					false,
				)?,
				tag: group.tag.unwrap_or(false),
				release: group.release.unwrap_or(false),
				version_format: group.version_format,
				version_source: group
					.version_source
					.or(default_version_source)
					.unwrap_or_default(),
				initial_version: group.initial_version,
				floating_tags: group.floating_tags,
				bump_ceiling: group.bump_ceiling,
				classification_enforced: group.classification_enforced,
				prerelease: group.prerelease.map(RawPrereleaseOverride::into_override),
			})
		})
		.collect::<Result<Vec<_>, _>>()
}

fn resolve_source_configuration(
	source: Option<RawSourceConfiguration>,
) -> Option<SourceConfiguration> {
	source.map(|source| {
		SourceConfiguration {
			provider: source.provider,
			owner: source.owner,
			repo: source.repo,
			host: source.host,
			api_url: source.api_url,
			releases: source.releases,
			pull_requests: source.pull_requests,
		}
	})
}

/// Run auto-discovery for all ecosystems that have `auto_discover` configured.
///
/// Converts discovered packages into `PackageDefinition` values that inherit
/// defaults from the workspace and ecosystem settings.
#[allow(clippy::too_many_arguments)]
fn discover_auto_packages(
	root: &Path,
	default_package_type: Option<PackageType>,
	default_version_source: Option<VersionSource>,
	default_changelog: Option<&RawChangelogConfig>,
	default_changelog_format: ChangelogFormat,
	default_versioned_files: &[VersionedFileDefinition],
	cargo_ecosystem: &EcosystemSettings,
	npm_ecosystem: &EcosystemSettings,
	deno_ecosystem: &EcosystemSettings,
	dart_ecosystem: &EcosystemSettings,
	python_ecosystem: &EcosystemSettings,
	go_ecosystem: &EcosystemSettings,
	swift_ecosystem: &EcosystemSettings,
	cocoapods_ecosystem: &EcosystemSettings,
	gradle_ecosystem: &EcosystemSettings,
) -> MonochangeResult<Vec<PackageDefinition>> {
	let mut packages = Vec::new();

	let ecosystem_pairs: [(EcosystemType, &EcosystemSettings); 9] = [
		(EcosystemType::Cargo, cargo_ecosystem),
		(EcosystemType::Npm, npm_ecosystem),
		(EcosystemType::Deno, deno_ecosystem),
		(EcosystemType::Dart, dart_ecosystem),
		(EcosystemType::Python, python_ecosystem),
		(EcosystemType::Go, go_ecosystem),
		(EcosystemType::Swift, swift_ecosystem),
		(EcosystemType::CocoaPods, cocoapods_ecosystem),
		(EcosystemType::Gradle, gradle_ecosystem),
	];

	for (ecosystem_type, ecosystem_settings) in ecosystem_pairs {
		let Some(auto_discover) = &ecosystem_settings.auto_discover else {
			continue;
		};

		let discovered = discover_packages_from_ecosystem(root, ecosystem_type, auto_discover)?;

		let package_type = ecosystem_type_to_package_type(ecosystem_type);

		for pkg in discovered {
			let mut inherited_versioned_files = default_versioned_files.to_vec();
			inherited_versioned_files.extend(ecosystem_settings.versioned_files.clone());

			let changelog = default_changelog.and_then(|definition| {
				definition.resolve_for_package(&pkg.path, true).map(|path| {
					ChangelogTarget {
						path,
						format: definition.format().unwrap_or(default_changelog_format),
						initial_header: definition.initial_header(),
					}
				})
			});

			// Merge defaults from auto_discover.defaults over workspace defaults.
			let tag = auto_discover.defaults.tag.unwrap_or(true);
			let release = auto_discover.defaults.release.unwrap_or(true);
			let version_format = auto_discover
				.defaults
				.version_format
				.clone()
				.or(default_package_type.map(default_version_format))
				.unwrap_or_default();

			packages.push(PackageDefinition {
				id: pkg.id,
				path: pkg.path,
				package_type,
				changelog,
				excluded_changelog_types: Vec::new(),
				bump_propagation: None,
				empty_update_message: None,
				release_title: None,
				changelog_version_title: None,
				versioned_files: inherited_versioned_files,
				ignore_ecosystem_versioned_files: false,
				ignored_paths: auto_discover.exclude.clone(),
				additional_paths: Vec::new(),
				tag,
				release,
				version_format,
				version_source: default_version_source.unwrap_or(VersionSource::Manifest),
				initial_version: None,
				floating_tags: Vec::new(),
				bump_ceiling: None,
				classification_enforced: None,
				cli: None,
				values: BTreeMap::new(),
				display_version: None,
				publish: ecosystem_settings.publish.clone(),
				prerelease: None,
			});
		}
	}

	Ok(packages)
}

/// Map an ecosystem type to its corresponding package type.
fn ecosystem_type_to_package_type(ecosystem_type: EcosystemType) -> PackageType {
	match ecosystem_type {
		EcosystemType::Npm => PackageType::Npm,
		EcosystemType::Deno => PackageType::Deno,
		EcosystemType::Dart => PackageType::Dart,
		EcosystemType::Python => PackageType::Python,
		EcosystemType::Go => PackageType::Go,
		EcosystemType::Cargo => PackageType::Cargo,
		EcosystemType::Swift => PackageType::Swift,
		EcosystemType::CocoaPods => PackageType::CocoaPods,
		EcosystemType::Gradle => PackageType::Gradle,
		// patch-coverage:ignore-start -- future-proof fallback for non-exhaustive external enum.
		_ => unreachable!("unsupported ecosystem type"),
		// patch-coverage:ignore-end
	}
}

/// Return the default version format for the package type (used when auto-discover
/// doesn't override it).
fn default_version_format(package_type: PackageType) -> VersionFormat {
	match package_type {
		PackageType::Npm => VersionFormat::Primary,
		_ => VersionFormat::Namespaced,
	}
}

#[must_use = "the configuration result must be checked"]
#[tracing::instrument(skip_all)]
/// Load and fully validate `monochange.toml` for `root`.
pub fn load_workspace_configuration(root: &Path) -> MonochangeResult<WorkspaceConfiguration> {
	let (contents, raw) = load_raw_configuration(root)?;

	let RawWorkspaceConfiguration {
		defaults,
		changelog,
		package,
		group,
		cli,
		changesets,
		prerelease,
		source,
		version_scheme,
		lints,
		ecosystems,
		ci: _,
	} = raw;
	let cli = merge_cli_commands(cli);
	let default_package_type = defaults.package_type;
	let default_package_changelog = defaults.changelog.clone();
	let cargo_ecosystem =
		normalize_ecosystem_settings(&contents, "cargo", EcosystemType::Cargo, ecosystems.cargo)?;
	let npm_ecosystem =
		normalize_ecosystem_settings(&contents, "npm", EcosystemType::Npm, ecosystems.npm)?;

	let deno_ecosystem =
		normalize_ecosystem_settings(&contents, "deno", EcosystemType::Deno, ecosystems.deno)?;
	let dart_ecosystem =
		normalize_ecosystem_settings(&contents, "dart", EcosystemType::Dart, ecosystems.dart)?;
	let python_ecosystem_input = ecosystems.python;
	let python_ecosystem = normalize_ecosystem_settings(
		&contents,
		"python",
		EcosystemType::Python,
		python_ecosystem_input,
	)?;
	let go_ecosystem =
		normalize_ecosystem_settings(&contents, "go", EcosystemType::Go, ecosystems.go)?;
	let swift_ecosystem =
		normalize_ecosystem_settings(&contents, "swift", EcosystemType::Swift, ecosystems.swift)?;
	// patch-coverage:ignore-start -- multi-line call terminators carry zero-count llvm-cov regions; every config load runs these calls.
	let cocoapods_ecosystem = normalize_ecosystem_settings(
		&contents,
		"cocoapods",
		EcosystemType::CocoaPods,
		ecosystems.cocoapods,
	)?;
	let gradle_ecosystem = normalize_ecosystem_settings(
		&contents,
		"gradle",
		EcosystemType::Gradle,
		ecosystems.gradle,
	)?;
	// patch-coverage:ignore-end
	let defaults_changelog_policy = defaults
		.changelog
		.as_ref()
		.map(RawChangelogConfig::as_defaults_definition);
	let default_versioned_files = normalize_versioned_files(
		&contents,
		defaults.versioned_files,
		default_package_type.map_or(EcosystemType::Cargo, package_type_to_ecosystem_type),
		"defaults",
		"workspace",
		default_package_type.is_some(),
	)?;
	let default_changelog_format = defaults
		.changelog
		.as_ref()
		.and_then(RawChangelogConfig::format)
		.unwrap_or_default();
	let version_schemes = resolve_version_schemes(&contents, version_scheme)?;
	let packages = build_package_definitions(
		&contents,
		package,
		default_package_type,
		defaults.version_source,
		default_package_changelog.as_ref(),
		default_changelog_format,
		&default_versioned_files,
		&cargo_ecosystem,
		&npm_ecosystem,
		&deno_ecosystem,
		&dart_ecosystem,
		&python_ecosystem,
		&go_ecosystem,
		&swift_ecosystem,
		&cocoapods_ecosystem,
		&gradle_ecosystem,
	)?;
	let default_changelog_initial_header = defaults
		.changelog
		.as_ref()
		.and_then(RawChangelogConfig::initial_header);

	// Auto-discover packages from ecosystems that have auto_discover configured.
	// patch-coverage:ignore-start -- error propagation is covered at the discovery helper boundary.
	let auto_discovered_packages = discover_auto_packages(
		root,
		default_package_type,
		defaults.version_source,
		default_package_changelog.as_ref(),
		default_changelog_format,
		&default_versioned_files,
		&cargo_ecosystem,
		&npm_ecosystem,
		&deno_ecosystem,
		&dart_ecosystem,
		&python_ecosystem,
		&go_ecosystem,
		&swift_ecosystem,
		&cocoapods_ecosystem,
		&gradle_ecosystem,
	)?;
	// patch-coverage:ignore-end
	// Merge explicitly defined packages with auto-discovered ones.
	// Explicit packages take priority: any auto-discovered package whose id
	// clashes with an explicit package is silently dropped.
	let explicit_ids: BTreeSet<String> = packages.iter().map(|p| p.id.clone()).collect();
	let mut packages = packages;

	for discovered in auto_discovered_packages {
		if explicit_ids.contains(&discovered.id) {
			continue;
		}

		packages.push(discovered);
	}

	let mut prerelease = prerelease;
	let mut groups = build_group_definitions(
		&contents,
		group,
		defaults.version_source,
		default_changelog_format,
		default_changelog_initial_header.as_deref(),
	)?;
	apply_workspace_overrides(root, &mut prerelease, &mut packages, &mut groups)?;
	let source = resolve_source_configuration(source);

	validate_cli(&cli)?;
	validate_changelog_configuration(&contents, &changelog, &packages, &groups)?;
	validate_changesets_configuration(&changesets, &packages)?;
	validate_all_prerelease_configurations(&prerelease, &packages, &groups)?;
	let changelog = build_changelog_settings(changelog);
	let changeset_lints = changeset_lint_settings_from_rules(&lints.rules)?;
	validate_changeset_lint_settings(&changeset_lints, &changelog)?;
	validate_source_configuration(source.as_ref())?;

	validate_source_changelog_output(source.as_ref(), &changelog)?;
	let declared_packages = packages
		.iter()
		.map(|package| package.id.as_str())
		.collect::<BTreeSet<_>>();
	let mut versioned_file_cache = VersionedFileValidationCache::default();
	for (ecosystem_id, ecosystem_settings) in [
		("cargo", &cargo_ecosystem),
		("npm", &npm_ecosystem),
		("deno", &deno_ecosystem),
		("dart", &dart_ecosystem),
		("python", &python_ecosystem),
		("go", &go_ecosystem),
		("swift", &swift_ecosystem),
		("cocoapods", &cocoapods_ecosystem),
		("gradle", &gradle_ecosystem),
	] {
		validate_versioned_files_with_cache(
			root,
			&contents,
			&ecosystem_settings.versioned_files,
			&declared_packages,
			"ecosystems",
			ecosystem_id,
			&mut versioned_file_cache,
		)?;
		validate_lockfile_commands(root, ecosystem_id, &ecosystem_settings.lockfile_commands)?;
	}
	validate_package_and_group_definitions_with_cache(
		root,
		&contents,
		&packages,
		&groups,
		&declared_packages,
		&mut versioned_file_cache,
	)?;
	validate_package_cli_definitions(&contents, &packages)?;
	validate_version_values(&contents, &packages, &version_schemes)?;

	for (key, template) in [
		("release_title", &defaults.release_title),
		("changelog_version_title", &defaults.changelog_version_title),
	] {
		if let Some(template) = template {
			validate_title_template_variables(template, &format!("defaults.{key}"))?;
		}
	}

	for group in &groups {
		for (key, template) in [
			("release_title", &group.release_title),
			("changelog_version_title", &group.changelog_version_title),
		] {
			if let Some(template) = template {
				validate_title_template_variables(
					template,
					&format!("group `{}` {key}", group.id),
				)?;
			}
		}
	}

	validate_cli_runtime_requirements(&cli, &changesets, source.as_ref())?;

	let defaults_bump_propagation = resolve_bump_propagation(
		&contents,
		"defaults",
		"defaults",
		defaults.bump_propagation,
		defaults.bump_propagation_max,
	)?;

	Ok(WorkspaceConfiguration {
		root_path: root.to_path_buf(),
		defaults: WorkspaceDefaults {
			parent_bump: defaults.parent_bump,
			bump_propagation: defaults_bump_propagation,
			include_private: defaults.include_private,
			warn_on_group_mismatch: defaults.warn_on_group_mismatch,
			strict_version_conflicts: defaults.strict_version_conflicts,
			package_type: defaults.package_type,
			version_source: defaults.version_source,
			changelog: defaults_changelog_policy,
			changelog_format: default_changelog_format,

			empty_update_message: defaults.empty_update_message,
			release_title: defaults.release_title,
			changelog_version_title: defaults.changelog_version_title,
		},
		changelog,
		prerelease,
		packages,
		groups,
		cli,
		changesets,
		source,
		version_schemes,
		lints,
		cargo: cargo_ecosystem,
		npm: npm_ecosystem,
		deno: deno_ecosystem,
		dart: dart_ecosystem,
		python: python_ecosystem,
		go: go_ecosystem,
		swift: swift_ecosystem,
		cocoapods: cocoapods_ecosystem,
		gradle: gradle_ecosystem,
	})
}

#[derive(Debug)]
struct ChangeTypeLookup<'a> {
	valid_types: Vec<&'a str>,
	default_bumps: HashMap<&'a str, BumpSeverity>,
}

#[derive(Debug)]
pub struct ChangesetLoadContext<'a> {
	configuration: &'a WorkspaceConfiguration,
	package_ids: HashSet<&'a str>,
	groups_by_id: HashMap<&'a str, &'a GroupDefinition>,
	package_reference_matches: HashMap<String, Vec<&'a str>>,
	package_versions: HashMap<&'a str, &'a Version>,
	change_types_by_target: HashMap<&'a str, ChangeTypeLookup<'a>>,
}

/// Build reusable lookup tables for loading many `.changeset/*.md` files.
///
/// Performance note:
/// release planning often parses dozens or hundreds of changesets in one run.
/// The older path rebuilt package/group lookup maps for every file and resolved
/// package references by rescanning the full discovered package list each time.
/// On the monochange repo that repeated work dominated `monochange release --dry-run`
/// once the obvious git/network costs were removed.
///
/// This context shifts that cost to a single up-front pass so each changeset can
/// reuse the same reference indexes, version lookups, and configured change-type
/// metadata. Keeping the optimization centralized here also makes it harder for a
/// future call site to accidentally fall back to the slow per-file rebuild.
#[must_use]
pub fn build_changeset_load_context<'a>(
	configuration: &'a WorkspaceConfiguration,
	packages: &'a [PackageRecord],
) -> ChangesetLoadContext<'a> {
	let package_ids = configuration
		.packages
		.iter()
		.map(|package| package.id.as_str())
		.collect::<HashSet<_>>();
	let groups_by_id = configuration
		.groups
		.iter()
		.map(|group| (group.id.as_str(), group))
		.collect::<HashMap<_, _>>();
	let package_versions = packages
		.iter()
		.filter_map(|package| {
			package
				.current_version
				.as_ref()
				.map(|version| (package.id.as_str(), version))
		})
		.collect::<HashMap<_, _>>();
	let mut package_reference_matches = HashMap::<String, Vec<&'a str>>::new();
	let mut configured_id_matches = HashMap::<String, Vec<&'a str>>::new();
	// Canonicalize the workspace root once instead of re-resolving it for every
	// package reference below; discovery usually runs this per changeset file.
	let normalized_root = normalize_path(configuration.root_path.as_path());

	for package in packages {
		if let Some(config_id) = package.metadata.get("config_id") {
			configured_id_matches
				.entry(config_id.clone())
				.or_default()
				.push(package.id.as_str());
		}

		for reference in changeset_package_references(&normalized_root, package) {
			package_reference_matches
				.entry(reference)
				.or_default()
				.push(package.id.as_str());
		}
	}

	// Explicit IDs identify one configured target even when published names overlap.
	package_reference_matches.extend(configured_id_matches);

	let mut change_types_by_target = HashMap::new();

	for package in &configuration.packages {
		change_types_by_target.insert(
			package.id.as_str(),
			build_change_type_lookup(&configuration.changelog, &package.excluded_changelog_types),
		);
	}

	for group in &configuration.groups {
		change_types_by_target.insert(
			group.id.as_str(),
			build_change_type_lookup(&configuration.changelog, &group.excluded_changelog_types),
		);
	}

	ChangesetLoadContext {
		configuration,
		package_ids,
		groups_by_id,
		package_reference_matches,
		package_versions,
		change_types_by_target,
	}
}

fn build_change_type_lookup<'a>(
	changelog: &'a ChangelogSettings,
	excluded_types: &[String],
) -> ChangeTypeLookup<'a> {
	let excluded: BTreeSet<&str> = excluded_types.iter().map(String::as_str).collect();
	let mut valid_types = changelog
		.types
		.keys()
		.filter(|key| !excluded.contains(key.as_str()))
		.map(String::as_str)
		.collect::<Vec<_>>();
	valid_types.sort_unstable();
	let default_bumps = changelog
		.types
		.iter()
		.filter(|(key, _)| !excluded.contains(key.as_str()))
		.map(|(change_type, typ)| (change_type.as_str(), typ.bump))
		.collect::<HashMap<_, _>>();
	ChangeTypeLookup {
		valid_types,
		default_bumps,
	}
}

fn changeset_package_references(normalized_root: &Path, package: &PackageRecord) -> Vec<String> {
	let mut references = vec![package.name.clone(), package.id.clone()];

	if let Some(config_id) = package.metadata.get("config_id") {
		references.push(config_id.clone());
	}

	let manifest_relative =
		path_relative_to_normalized_root(normalized_root, &package.manifest_path);

	if let Some(manifest_path) = manifest_relative
		.as_deref()
		.and_then(|path| path.to_str().map(ToString::to_string))
	{
		references.push(manifest_path);
	}

	if let Some(directory_path) = manifest_relative
		.as_deref()
		.and_then(Path::parent)
		.and_then(|path| path.to_str().map(ToString::to_string))
	{
		references.push(directory_path);
	}
	references.sort();
	references.dedup();
	references
}

/// Resolve `path` against an already-normalized workspace root.
///
/// Equivalent to [`relative_to_root`] with the root's canonicalization hoisted
/// to the caller, so batch passes resolve many paths without re-statting the
/// root for each one. Paths that are already canonical — every
/// `PackageRecord::new` normalizes its manifest path — resolve through a plain
/// component-wise `strip_prefix`, and only paths outside the root's prefix fall
/// back to canonicalization, which keeps records built without `PackageRecord::new`
/// resolving exactly as before.
fn path_relative_to_normalized_root(normalized_root: &Path, path: &Path) -> Option<PathBuf> {
	if let Ok(relative) = path.strip_prefix(normalized_root) {
		return Some(relative.to_path_buf());
	}

	let normalized_path = normalize_path(path);
	normalized_path
		.strip_prefix(normalized_root)
		.ok()
		.map(Path::to_path_buf)
}

#[must_use = "the change signals result must be checked"]
/// Load change signals from one `.changeset/*.md` file.
pub fn load_change_signals(
	changes_path: &Path,
	configuration: &WorkspaceConfiguration,
	packages: &[PackageRecord],
) -> MonochangeResult<Vec<ChangeSignal>> {
	let context = build_changeset_load_context(configuration, packages);
	Ok(load_changeset_file_with_context(changes_path, &context)?.signals)
}

#[must_use = "the changeset result must be checked"]
/// Load one `.changeset/*.md` file into the structured changeset model.
pub fn load_changeset_file(
	changes_path: &Path,
	configuration: &WorkspaceConfiguration,
	packages: &[PackageRecord],
) -> MonochangeResult<LoadedChangesetFile> {
	let context = build_changeset_load_context(configuration, packages);
	load_changeset_file_with_context(changes_path, &context)
}

#[must_use = "the changeset result must be checked"]
/// Load a changeset file with precomputed package/group indexes.
///
/// Performance note:
/// this is the hot path for `monochange release --dry-run` on repositories that keep a
/// large `.changeset/` queue. The slow version repeated all of the following for
/// every file:
///
/// - rebuild the package-id set
/// - rebuild the group lookup map
/// - rescan discovered packages for every package reference
/// - rescan package/group changelog metadata for every `type = ...` lookup
///
/// Those tiny costs multiplied by every pending changeset. Keeping the fast path
/// in a dedicated function with an explicit `ChangesetLoadContext` makes the
/// intended usage obvious and gives future maintainers one place to extend the
/// shared indexes instead of accidentally reintroducing per-file recomputation.
pub fn load_changeset_file_with_context(
	changes_path: &Path,
	context: &ChangesetLoadContext<'_>,
) -> MonochangeResult<LoadedChangesetFile> {
	let contents = fs::read_to_string(changes_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			changes_path.display()
		))
	})?;
	load_changeset_contents_with_context(changes_path, &contents, context)
}

#[must_use = "the changeset result must be checked"]
/// Parse already-loaded changeset text with the shared lookup context.
///
/// Performance note:
/// release planning can batch-read many tiny files much faster than it can let
/// worker threads fight over opening them one by one. This helper keeps the
/// actual parse/validation logic separate from file I/O so callers can choose a
/// better read strategy without duplicating the parser itself.
pub fn load_changeset_contents_with_context(
	changes_path: &Path,
	contents: &str,
	context: &ChangesetLoadContext<'_>,
) -> MonochangeResult<LoadedChangesetFile> {
	let raw = if changes_path.extension().and_then(|value| value.to_str()) == Some("md") {
		parse_markdown_change_file_with_context(contents, changes_path, context)?
	} else {
		toml::from_str::<RawChangeFile>(contents).map_err(|error| {
			MonochangeError::Config(format!(
				"failed to parse {}: {error}",
				changes_path.display()
			))
		})?
	};

	let referenced_packages: HashSet<String> = raw
		.changes
		.iter()
		.filter(|change| context.package_ids.contains(change.package.as_str()))
		.map(|change| change.package.clone())
		.collect();

	for change in &raw.changes {
		if !context.package_ids.contains(change.package.as_str())
			&& !context.groups_by_id.contains_key(change.package.as_str())
		{
			return Err(changeset_diagnostic(
				contents,
				changes_path,
				format!(
					"changeset `{}` references unknown package or group `{}`",
					changes_path.display(),
					change.package,
				),
				vec![changeset_key_label(
					contents,
					&change.package,
					"unknown package or group",
				)],
				Some("declare the package or group id in monochange.toml before referencing it in a changeset".to_string()),
			));
		}
	}

	let summary = raw.changes.first().and_then(|change| change.reason.clone());
	let details = raw
		.changes
		.first()
		.and_then(|change| change.details.clone());
	let mut seen_package_ids = HashSet::new();
	let mut signals = Vec::new();
	let mut targets = Vec::new();

	for change in raw.changes {
		if let Some(group) = context.groups_by_id.get(change.package.as_str()) {
			let explicit_version = change.version.clone();
			let caused_by = change.caused_by.clone();
			let change_type = change.change_type.clone();

			if let Some(change_type) = change_type.as_deref() {
				validate_configured_change_type_with_context(
					context,
					changes_path,
					&change.package,
					change_type,
				)?;
			}

			let type_default_bump = change_type.as_deref().and_then(|change_type| {
				configured_change_type_default_bump_with_context(
					context,
					&change.package,
					change_type,
				)
			});

			let inferred_bump = match change.bump {
				Some(bump) => Some(bump),
				None => {
					match type_default_bump {
						Some(bump) => Some(bump),
						None => {
							infer_group_bump_from_explicit_version_with_context(
								group,
								context,
								explicit_version.as_ref(),
							)?
						}
					}
				}
			};

			targets.push(LoadedChangesetTarget {
				id: change.package.clone(),
				kind: ChangesetTargetKind::Group,
				bump: inferred_bump,
				explicit_version: explicit_version.clone(),
				origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				change_type: change_type.clone(),
				caused_by: caused_by.clone(),
			});

			for member_id in &group.packages {
				if referenced_packages.contains(member_id.as_str()) {
					continue;
				}

				let package_id = resolve_package_reference_with_context(member_id, context)?;

				if !seen_package_ids.insert(package_id.clone()) {
					return Err(changeset_diagnostic(
						contents,
						changes_path,
						format!(
							"duplicate change entry for `{package_id}` in {}",
							changes_path.display()
						),
						vec![changeset_key_label(
							contents,
							member_id,
							"duplicate package target",
						)],
						Some("keep one change entry per effective package target".to_string()),
					));
				}

				signals.push(ChangeSignal {
					package_id,
					requested_bump: inferred_bump,
					explicit_version: explicit_version.clone(),
					change_origin: "direct-change".to_string(),
					evidence_refs: Vec::new(),
					notes: change.reason.clone(),
					details: change.details.clone(),
					change_type: change_type.clone(),
					caused_by: caused_by.clone(),
					source_path: changes_path.to_path_buf(),
				});
			}
		} else {
			let package_id = resolve_package_reference_with_context(&change.package, context)?;
			let explicit_version = change.version;
			let caused_by = change.caused_by;
			let change_type = change.change_type;

			if let Some(change_type) = change_type.as_deref() {
				validate_configured_change_type_with_context(
					context,
					changes_path,
					&change.package,
					change_type,
				)?;
			}

			let type_default_bump = change_type.as_deref().and_then(|change_type| {
				configured_change_type_default_bump_with_context(
					context,
					&change.package,
					change_type,
				)
			});
			let inferred_bump = change.bump.or(type_default_bump).or_else(|| {
				infer_package_bump_from_explicit_version_with_context(
					&package_id,
					context,
					explicit_version.as_ref(),
				)
			});
			targets.push(LoadedChangesetTarget {
				id: change.package.clone(),
				kind: ChangesetTargetKind::Package,
				bump: inferred_bump,
				explicit_version: explicit_version.clone(),
				origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				change_type: change_type.clone(),
				caused_by: caused_by.clone(),
			});

			if !seen_package_ids.insert(package_id.clone()) {
				return Err(changeset_diagnostic(
					contents,
					changes_path,
					format!(
						"duplicate change entry for `{package_id}` in {}",
						changes_path.display()
					),
					vec![changeset_key_label(
						contents,
						&change.package,
						"duplicate package target",
					)],
					Some("keep one change entry per effective package target".to_string()),
				));
			}

			signals.push(ChangeSignal {
				package_id,
				requested_bump: inferred_bump,
				explicit_version,
				change_origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				notes: change.reason,
				details: change.details,
				change_type,
				caused_by,
				source_path: changes_path.to_path_buf(),
			});
		}
	}

	let streams = targets
		.iter()
		.map(|target| {
			context
				.configuration
				.changelog
				.stream_for_type(target.change_type.as_deref())
		})
		.collect::<BTreeSet<_>>();

	if streams.len() > 1 {
		return Err(MonochangeError::Config(format!(
			"changeset targets resolve to multiple changelog streams: {}; split the changes into one file per stream",
			streams.into_iter().collect::<Vec<_>>().join(", ")
		)));
	}

	Ok(LoadedChangesetFile {
		path: changes_path.to_path_buf(),
		summary,
		details,
		targets,
		signals,
	})
}

fn infer_package_bump_from_explicit_version_with_context(
	package_id: &str,
	context: &ChangesetLoadContext<'_>,
	explicit_version: Option<&Version>,
) -> Option<BumpSeverity> {
	let explicit_version = explicit_version?;
	context
		.package_versions
		.get(package_id)
		.map(|current_version| infer_bump_from_versions(current_version, explicit_version))
}

fn infer_group_bump_from_explicit_version_with_context(
	group: &GroupDefinition,
	context: &ChangesetLoadContext<'_>,
	explicit_version: Option<&Version>,
) -> MonochangeResult<Option<BumpSeverity>> {
	let Some(explicit_version) = explicit_version else {
		return Ok(None);
	};
	let mut max_version: Option<&Version> = None;

	for member_id in &group.packages {
		let package_id = resolve_package_reference_with_context(member_id, context)?;

		if let Some(current_version) = context.package_versions.get(package_id.as_str()) {
			max_version = Some(match max_version {
				Some(current_max) if *current_version > current_max => current_version,
				Some(current_max) => current_max,
				None => current_version,
			});
		}
	}

	Ok(max_version
		.map(|current_version| infer_bump_from_versions(current_version, explicit_version)))
}

#[must_use = "the resolution result must be checked"]
fn resolve_package_reference_with_context(
	reference: &str,
	context: &ChangesetLoadContext<'_>,
) -> MonochangeResult<String> {
	match context
		.package_reference_matches
		.get(reference)
		.map(Vec::as_slice)
		.unwrap_or_default()
	{
		[] => {
			Err(MonochangeError::Config(format!(
				"change package reference `{reference}` did not match any discovered package"
			)))
		}
		[package_id] => Ok((*package_id).to_string()),
		package_ids => {
			Err(MonochangeError::Config(format!(
				"change package reference `{reference}` matched multiple packages: {}",
				package_ids.join(", ")
			)))
		}
	}
}

fn configured_change_type_default_bump_with_context(
	context: &ChangesetLoadContext<'_>,
	target: &str,
	change_type: &str,
) -> Option<BumpSeverity> {
	context
		.change_types_by_target
		.get(target)
		.and_then(|lookup| lookup.default_bumps.get(change_type))
		.copied()
}

fn configured_change_types_with_context<'a>(
	context: &'a ChangesetLoadContext<'_>,
	target: &str,
) -> Vec<&'a str> {
	context
		.change_types_by_target
		.get(target)
		.map(|lookup| lookup.valid_types.clone())
		.unwrap_or_default()
}

/// Normalize CRLF and bare-CR line endings to LF without copying LF-only text.
///
/// Changeset files are tiny and parsed in bulk, so the common Unix case borrows
/// the input instead of allocating two full copies per file.
fn normalize_changeset_line_endings(contents: &str) -> Cow<'_, str> {
	if contents.contains('\r') {
		Cow::Owned(contents.replace("\r\n", "\n").replace('\r', "\n"))
	} else {
		Cow::Borrowed(contents)
	}
}

fn parse_markdown_change_file_with_context(
	contents: &str,
	changes_path: &Path,
	context: &ChangesetLoadContext<'_>,
) -> MonochangeResult<RawChangeFile> {
	let contents = normalize_changeset_line_endings(contents);
	let Some(without_opening) = contents.strip_prefix("---") else {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: missing markdown frontmatter",
			changes_path.display()
		)));
	};
	let Some((frontmatter, body_with_separator)) = without_opening.split_once("\n---\n") else {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: unterminated markdown frontmatter",
			changes_path.display()
		)));
	};
	let body = body_with_separator.trim();
	let mapping = parse_changeset_frontmatter(&contents, frontmatter, changes_path)?;
	let (reason, details) = markdown_change_text(body);
	let mut changes = Vec::new();

	for (key, value) in &mapping {
		let Some(package) = key.as_str() else {
			continue;
		};
		let (requested_bump, explicit_version, change_type, caused_by) =
			parse_markdown_change_target_with_context(value, changes_path, package, context)?;
		changes.push(RawChangeEntry {
			package: package.to_string(),
			bump: requested_bump,
			version: explicit_version,
			reason: reason.clone(),
			details: details.clone(),
			change_type,
			caused_by,
		});
	}

	Ok(RawChangeFile { changes })
}

type ParsedMarkdownChangeTarget = (
	Option<BumpSeverity>,
	Option<Version>,
	Option<String>,
	Vec<String>,
);

fn parse_markdown_change_target_with_context(
	value: &serde_yaml_ng::Value,
	changes_path: &Path,
	package: &str,
	context: &ChangesetLoadContext<'_>,
) -> MonochangeResult<ParsedMarkdownChangeTarget> {
	if let Some(token) = value
		.as_str()
		.map(str::trim)
		.filter(|value| !value.is_empty())
	{
		if let Some(default_bump) =
			configured_change_type_default_bump_with_context(context, package, token)
		{
			return Ok((
				Some(default_bump),
				None,
				Some(token.to_string()),
				Vec::new(),
			));
		}

		if context.package_ids.contains(package) || context.groups_by_id.contains_key(package) {
			let valid_types = configured_change_types_with_context(context, package);
			let valid_types_help = if valid_types.is_empty() {
				"no configured types are available for this target".to_string()
			} else {
				format!("valid types: {}", valid_types.join(", "))
			};
			return Err(MonochangeError::Config(format!(
				"failed to parse {}: target `{package}` has invalid scalar change type `{token}`; {valid_types_help}",
				changes_path.display()
			)));
		}

		return Ok((None, None, Some(token.to_string()), Vec::new()));
	}

	let Some(mapping) = value.as_mapping() else {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` must map to a configured change type or to a table with `bump`, `version`, `type`, and/or `caused_by`",
			changes_path.display()
		)));
	};

	let allowed_keys = ["bump", "version", "type", "caused_by"];
	let unknown_keys = mapping
		.keys()
		.filter_map(serde_yaml_ng::Value::as_str)
		.filter(|key| !allowed_keys.contains(key))
		.collect::<Vec<_>>();

	if !unknown_keys.is_empty() {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` uses unsupported field(s): {}",
			changes_path.display(),
			unknown_keys.join(", ")
		)));
	}

	let requested_bump = mapping
		.get(serde_yaml_ng::Value::String("bump".to_string()))
		.and_then(serde_yaml_ng::Value::as_str)
		.map(|value| {
			parse_bump_severity(value).ok_or_else(|| {
				MonochangeError::Config(format!(
					"failed to parse {}: target `{package}` has invalid bump `{value}`; expected `none`, `patch`, `minor`, or `major`",
					changes_path.display()
				))
			})
		})
		.transpose()?;
	let explicit_version = mapping
		.get(serde_yaml_ng::Value::String("version".to_string()))
		.and_then(serde_yaml_ng::Value::as_str)
		.map(|value| {
			Version::parse(value).map_err(|error| {
				MonochangeError::Config(format!(
					"failed to parse {}: target `{package}` has invalid version `{value}`: {error}",
					changes_path.display()
				))
			})
		})
		.transpose()?;
	let change_type = mapping
		.get(serde_yaml_ng::Value::String("type".to_string()))
		.and_then(serde_yaml_ng::Value::as_str)
		.map(str::trim)
		.filter(|value| !value.is_empty())
		.map(ToString::to_string);

	if let Some(change_type) = change_type.as_deref() {
		validate_configured_change_type_with_context(context, changes_path, package, change_type)?;
	}

	let caused_by_value = mapping.get(serde_yaml_ng::Value::String("caused_by".to_string()));
	let caused_by = parse_caused_by_refs(caused_by_value, changes_path, package, |reference| {
		context.package_ids.contains(reference) || context.groups_by_id.contains_key(reference)
	})?;
	let requested_bump = requested_bump.or_else(|| {
		change_type.as_deref().and_then(|change_type| {
			configured_change_type_default_bump_with_context(context, package, change_type)
		})
	});

	if requested_bump.is_none() && explicit_version.is_none() && change_type.is_none() {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` must declare `bump`, `version`, `type`, or a valid scalar shorthand",
			changes_path.display()
		)));
	}

	if requested_bump == Some(BumpSeverity::None)
		&& explicit_version.is_none()
		&& change_type.is_none()
		&& caused_by.is_empty()
	{
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` must not use `bump = \"none\"` without also declaring `type`, `version`, or `caused_by`",
			changes_path.display()
		)));
	}
	Ok((requested_bump, explicit_version, change_type, caused_by))
}

fn parse_caused_by_refs(
	value: Option<&serde_yaml_ng::Value>,
	changes_path: &Path,
	target: &str,
	is_valid_reference: impl Fn(&str) -> bool,
) -> MonochangeResult<Vec<String>> {
	let Some(value) = value else {
		return Ok(Vec::new());
	};

	let references = match value {
		serde_yaml_ng::Value::String(reference) => {
			let reference = reference.trim();
			if reference.is_empty() {
				return Err(MonochangeError::Config(format!(
					"failed to parse {}: target `{target}` must not use an empty `caused_by` reference",
					changes_path.display()
				)));
			}

			vec![reference.to_string()]
		}
		serde_yaml_ng::Value::Sequence(sequence) => {
			if sequence.is_empty() {
				return Err(MonochangeError::Config(format!(
					"failed to parse {}: target `{target}` must list at least one `caused_by` reference",
					changes_path.display()
				)));
			}

			let mut references = Vec::with_capacity(sequence.len());
			for item in sequence {
				let Some(reference) = item
					.as_str()
					.map(str::trim)
					.filter(|value| !value.is_empty())
				else {
					return Err(MonochangeError::Config(format!(
						"failed to parse {}: target `{target}` must use string package or group ids in `caused_by`",
						changes_path.display()
					)));
				};
				references.push(reference.to_string());
			}

			references
		}
		_ => {
			return Err(MonochangeError::Config(format!(
				"failed to parse {}: target `{target}` must use a string or list of strings for `caused_by`",
				changes_path.display()
			)));
		}
	};

	for reference in &references {
		if !is_valid_reference(reference) {
			return Err(MonochangeError::Config(format!(
				"failed to parse {}: target `{target}` references unknown `caused_by` package or group `{reference}`",
				changes_path.display()
			)));
		}
	}

	Ok(references)
}

fn validate_configured_change_type_with_context(
	context: &ChangesetLoadContext<'_>,
	changes_path: &Path,
	target: &str,
	change_type: &str,
) -> MonochangeResult<()> {
	if !context.package_ids.contains(target) && !context.groups_by_id.contains_key(target) {
		return Ok(());
	}

	let valid_types = configured_change_types_with_context(context, target);

	if valid_types.contains(&change_type) {
		return Ok(());
	}
	let valid_types_help = if valid_types.is_empty() {
		"no configured types are available for this target".to_string()
	} else {
		format!("valid types: {}", valid_types.join(", "))
	};

	Err(MonochangeError::Config(format!(
		"failed to parse {}: target `{target}` has invalid type `{change_type}`; {valid_types_help}",
		changes_path.display()
	)))
}

fn infer_bump_from_versions(current_version: &Version, explicit_version: &Version) -> BumpSeverity {
	if explicit_version.major > current_version.major {
		BumpSeverity::Major
	} else if explicit_version.minor > current_version.minor {
		BumpSeverity::Minor
	} else if explicit_version.patch > current_version.patch
		|| explicit_version.pre != current_version.pre
		|| explicit_version.build != current_version.build
	{
		BumpSeverity::Patch
	} else {
		BumpSeverity::None
	}
}

#[must_use = "the resolution result must be checked"]
/// Resolve a package reference without a pre-built context.
/// Explicit configured IDs take precedence over published-name matches.
///
/// Prefer [`resolve_package_reference_with_context`] for batch changeset loading
/// as it reuses pre-computed lookup maps instead of scanning all packages on each call.
pub fn resolve_package_reference(
	reference: &str,
	workspace_root: &Path,
	packages: &[PackageRecord],
) -> MonochangeResult<String> {
	let matching_package_ids = find_matching_package_ids(reference, workspace_root, packages);

	match matching_package_ids.as_slice() {
		[] => {
			Err(MonochangeError::Config(format!(
				"change package reference `{reference}` did not match any discovered package"
			)))
		}
		[package_id] => Ok(package_id.clone()),
		_ => {
			Err(MonochangeError::Config(format!(
				"change package reference `{reference}` matched multiple packages: {}",
				matching_package_ids.join(", ")
			)))
		}
	}
}

/// Parse a markdown changeset file without a pre-built context.
///
/// Prefer [`parse_markdown_change_file_with_context`] for batch changeset loading
/// as it reuses pre-computed lookup maps instead of rebuilding them for each file.
fn parse_markdown_change_file(
	contents: &str,
	changes_path: &Path,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<RawChangeFile> {
	// Normalize all line ending styles to LF: CRLF (Windows), bare CR
	// (classic Mac), and mixed endings.
	let contents = normalize_changeset_line_endings(contents);
	let Some(without_opening) = contents.strip_prefix("---") else {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: missing markdown frontmatter",
			changes_path.display()
		)));
	};
	let Some((frontmatter, body_with_separator)) = without_opening.split_once("\n---\n") else {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: unterminated markdown frontmatter",
			changes_path.display()
		)));
	};
	let body = body_with_separator.trim();
	let mapping = parse_changeset_frontmatter(&contents, frontmatter, changes_path)?;
	let (reason, details) = markdown_change_text(body);
	let mut changes = Vec::new();

	for (key, value) in &mapping {
		let Some(package) = key.as_str() else {
			continue;
		};
		let (requested_bump, explicit_version, change_type, caused_by) =
			parse_markdown_change_target(value, changes_path, package, configuration)?;
		changes.push(RawChangeEntry {
			package: package.to_string(),
			bump: requested_bump,
			version: explicit_version,
			reason: reason.clone(),
			details: details.clone(),
			change_type,
			caused_by,
		});
	}

	Ok(RawChangeFile { changes })
}

fn parse_changeset_frontmatter(
	contents: &str,
	frontmatter: &str,
	changes_path: &Path,
) -> MonochangeResult<Mapping> {
	serde_yaml_ng::from_str::<Mapping>(frontmatter).map_err(|error| {
		let message = format!(
			"failed to parse {} frontmatter: {error}",
			changes_path.display()
		);
		let location = error.location().map(|location| {
			frontmatter_span_for_line_column(contents, location.line(), location.column())
		});
		let labels = location
			.map(|span| {
				vec![LabeledSpan::new_with_span(
					Some("frontmatter parse error".to_string()),
					range_to_span(span),
				)]
			})
			.unwrap_or_default();
		changeset_diagnostic(
			contents,
			changes_path,
			message,
			labels,
			Some(
				"wrap package or group ids that contain characters like `@`, `/`, `:`, or spaces in double quotes, for example `\"@scope/pkg\": patch`".to_string(),
			),
		)
	})
}

pub(crate) fn markdown_heading_level(line: &str) -> Option<usize> {
	let trimmed = line.trim_start();
	let level = trimmed
		.chars()
		.take_while(|character| *character == '#')
		.count();

	if !(1..=6).contains(&level) {
		return None;
	}

	let remainder = &trimmed[level..];

	if remainder.is_empty() || remainder.starts_with(char::is_whitespace) {
		Some(level)
	} else {
		None
	}
}

fn normalize_markdown_heading_levels(
	markdown: &str,
	summary_heading_level: Option<usize>,
	summary_render_level: usize,
) -> String {
	let mut in_fenced_code_block = false;
	let mut first_detail_heading_level = None;
	markdown
		.lines()
		.map(|line| {
			let trimmed = line.trim_start();

			if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
				in_fenced_code_block = !in_fenced_code_block;

				return line.to_string();
			}

			if in_fenced_code_block {
				return line.to_string();
			}

			let Some(authored_level) = markdown_heading_level(line) else {
				return line.to_string();
			};
			let summary_context_level = if let Some(summary_heading_level) = summary_heading_level {
				summary_render_level as isize + authored_level as isize
					- summary_heading_level as isize
			} else {
				let baseline = *first_detail_heading_level.get_or_insert(authored_level);
				(summary_render_level + 1) as isize + authored_level as isize - baseline as isize
			};

			let normalized_level = summary_context_level.clamp(1, 6) as usize;
			let text = trimmed.trim_start_matches('#').trim();
			format!("{} {text}", "#".repeat(normalized_level))
		})
		.collect::<Vec<_>>()
		.join("\n")
}

fn markdown_change_text(body: &str) -> (Option<String>, Option<String>) {
	let trimmed = body.trim();

	if trimmed.is_empty() {
		return (None, None);
	}

	let lines = trimmed.lines().collect::<Vec<_>>();
	let Some((summary_index, summary_line)) = lines.iter().enumerate().find_map(|(index, line)| {
		let candidate = line.trim();

		if candidate.is_empty() {
			None
		} else {
			Some((index, candidate))
		}
	}) else {
		return (None, None);
	};
	let summary_heading_level = markdown_heading_level(summary_line);
	let summary = summary_heading_level.map_or_else(
		|| summary_line.to_string(),
		|_| summary_line.trim_start_matches('#').trim().to_string(),
	);
	let details = lines
		.iter()
		.skip(summary_index + 1)
		.copied()
		.collect::<Vec<_>>()
		.join("\n");

	let normalized_details = normalize_markdown_heading_levels(&details, summary_heading_level, 4)
		.trim()
		.to_string();
	(
		Some(summary),
		if normalized_details.is_empty() {
			None
		} else {
			Some(normalized_details)
		},
	)
}

fn changeset_lint_settings_from_rules(
	rules: &BTreeMap<String, LintRuleConfig>,
) -> MonochangeResult<ChangesetLintSettings> {
	let mut settings = ChangesetLintSettings::default();

	for (rule_id, config) in rules {
		if !rule_id.starts_with("changesets/") || !config.severity().is_enabled() {
			continue;
		}

		match rule_id.as_str() {
			"changesets/duplicate" | "changesets/prefer-inline" => {}
			"changesets/no_section_headings" => settings.no_section_headings = true,
			"changesets/summary" => {
				settings.summary = changeset_summary_lint_settings_from_rule(rule_id, config)?;
			}
			_ => {
				if let Some(bump) = rule_id.strip_prefix("changesets/bump/") {
					let Some(bump) = parse_bump_severity(bump) else {
						return Err(MonochangeError::Config(format!(
							"[lints.rules].{rule_id} uses an unknown bump severity"
						)));
					};
					settings.bump.insert(
						bump,
						changeset_scoped_lint_settings_from_rule(rule_id, config)?,
					);
				} else if let Some(change_type) = rule_id.strip_prefix("changesets/types/") {
					if change_type.trim().is_empty() {
						return Err(MonochangeError::Config(
							"[lints.rules].changesets/types/<type> must include a type name"
								.to_string(),
						));
					}

					settings.types.insert(
						change_type.to_string(),
						changeset_scoped_lint_settings_from_rule(rule_id, config)?,
					);
				}
			}
		}
	}

	Ok(settings)
}

fn changeset_summary_lint_settings_from_rule(
	rule_id: &str,
	config: &LintRuleConfig,
) -> MonochangeResult<ChangesetSummaryLintSettings> {
	Ok(ChangesetSummaryLintSettings {
		required: lint_bool_option(rule_id, config, "required")?.unwrap_or(false),
		heading_level: lint_usize_option(rule_id, config, "heading_level")?,
		min_length: lint_usize_option(rule_id, config, "min_length")?,
		max_length: lint_usize_option(rule_id, config, "max_length")?,
		max_heading_length: lint_usize_option(rule_id, config, "max_heading_length")?,
		forbid_trailing_period: lint_bool_option(rule_id, config, "forbid_trailing_period")?
			.unwrap_or(false),
		forbid_conventional_commit_prefix: lint_bool_option(
			rule_id,
			config,
			"forbid_conventional_commit_prefix",
		)?
		.unwrap_or(false),
	})
}

fn changeset_scoped_lint_settings_from_rule(
	rule_id: &str,
	config: &LintRuleConfig,
) -> MonochangeResult<ChangesetScopedLintSettings> {
	Ok(ChangesetScopedLintSettings {
		required_sections: lint_string_list_option(rule_id, config, "required_sections")?
			.unwrap_or_default(),
		min_body_chars: lint_usize_option(rule_id, config, "min_body_chars")?,
		max_body_chars: lint_usize_option(rule_id, config, "max_body_chars")?,
		require_code_block: lint_bool_option(rule_id, config, "require_code_block")?
			.unwrap_or(false),
		required_bump: lint_bump_option(rule_id, config, "required_bump")?,
		forbidden_headings: lint_string_list_option(rule_id, config, "forbidden_headings")?
			.unwrap_or_default(),
	})
}

fn lint_bool_option(
	rule_id: &str,
	config: &LintRuleConfig,
	key: &str,
) -> MonochangeResult<Option<bool>> {
	let Some(value) = config.option(key) else {
		return Ok(None);
	};
	value.as_bool().map(Some).ok_or_else(|| {
		MonochangeError::Config(format!("[lints.rules].{rule_id}.{key} must be a boolean"))
	})
}

fn lint_usize_option(
	rule_id: &str,
	config: &LintRuleConfig,
	key: &str,
) -> MonochangeResult<Option<usize>> {
	let Some(value) = config.option(key) else {
		return Ok(None);
	};
	let Some(value) = value.as_u64().and_then(|value| usize::try_from(value).ok()) else {
		return Err(MonochangeError::Config(format!(
			"[lints.rules].{rule_id}.{key} must be a non-negative integer"
		)));
	};
	Ok(Some(value))
}

fn lint_string_list_option(
	rule_id: &str,
	config: &LintRuleConfig,
	key: &str,
) -> MonochangeResult<Option<Vec<String>>> {
	let Some(value) = config.option(key) else {
		return Ok(None);
	};
	let Some(values) = value.as_array() else {
		return Err(MonochangeError::Config(format!(
			"[lints.rules].{rule_id}.{key} must be a string array"
		)));
	};
	let mut strings = Vec::new();

	for value in values {
		let Some(value) = value.as_str() else {
			return Err(MonochangeError::Config(format!(
				"[lints.rules].{rule_id}.{key} must be a string array"
			)));
		};
		strings.push(value.to_string());
	}

	Ok(Some(strings))
}

fn lint_bump_option(
	rule_id: &str,
	config: &LintRuleConfig,
	key: &str,
) -> MonochangeResult<Option<BumpSeverity>> {
	let Some(value) = config.option(key) else {
		return Ok(None);
	};
	let Some(value) = value.as_str() else {
		return Err(MonochangeError::Config(format!(
			"[lints.rules].{rule_id}.{key} must be a bump severity string"
		)));
	};
	parse_bump_severity(value).map(Some).ok_or_else(|| {
		MonochangeError::Config(format!(
			"[lints.rules].{rule_id}.{key} uses an unknown bump severity"
		))
	})
}

#[allow(dead_code)]
fn lint_markdown_changeset(
	body: &str,
	changes: &[RawChangeEntry],
	settings: &ChangesetLintSettings,
	changes_path: &Path,
) -> MonochangeResult<()> {
	lint_markdown_summary(body, settings, changes_path)?;

	if settings.no_section_headings {
		lint_markdown_no_section_headings(body, changes, changes_path)?;
	}

	for change in changes {
		if let Some(bump) = change.bump
			&& let Some(scoped) = settings.bump.get(&bump)
		{
			lint_markdown_scope(body, change, scoped, changes_path)?;
		}

		if let Some(change_type) = &change.change_type
			&& let Some(scoped) = changeset_type_lint_settings(settings, change_type)
		{
			lint_markdown_scope(body, change, scoped, changes_path)?;
		}
	}

	Ok(())
}

#[allow(dead_code)]
fn lint_markdown_no_section_headings(
	body: &str,
	changes: &[RawChangeEntry],
	changes_path: &Path,
) -> MonochangeResult<()> {
	let change_types = changes
		.iter()
		.filter_map(|change| change.change_type.as_deref())
		.collect::<BTreeSet<_>>();

	for change_type in change_types {
		if markdown_has_heading(body, change_type) {
			return Err(changeset_lint_error(
				changes_path,
				format!("changeset type `{change_type}` must not also be used as a heading"),
			));
		}
	}

	Ok(())
}

#[allow(dead_code)]
fn changeset_type_lint_settings<'settings>(
	settings: &'settings ChangesetLintSettings,
	change_type: &str,
) -> Option<&'settings ChangesetScopedLintSettings> {
	settings.types.get(change_type).or_else(|| {
		settings.types.iter().find_map(|(configured_type, scoped)| {
			configured_type
				.eq_ignore_ascii_case(change_type)
				.then_some(scoped)
		})
	})
}

#[allow(dead_code)]
fn lint_markdown_summary(
	body: &str,
	settings: &ChangesetLintSettings,
	changes_path: &Path,
) -> MonochangeResult<()> {
	let summary_settings = &settings.summary;
	let Some(first_line) = first_non_empty_line(body) else {
		if summary_settings.required {
			return Err(changeset_lint_error(
				changes_path,
				"changeset body must start with a summary heading",
			));
		}

		return Ok(());
	};

	let heading_level = markdown_heading_level(first_line);

	if summary_settings.required && heading_level.is_none() {
		return Err(changeset_lint_error(
			changes_path,
			"changeset body must start with a summary heading",
		));
	}

	if let (Some(required_level), Some(actual_level)) =
		(summary_settings.heading_level, heading_level)
		&& actual_level != required_level
	{
		return Err(changeset_lint_error(
			changes_path,
			format!(
				"changeset summary heading must use level {required_level}, found level {actual_level}"
			),
		));
	}

	let summary =
		markdown_heading_text(first_line).unwrap_or_else(|| first_line.trim().to_string());

	if let Some(min_length) = summary_settings.min_length
		&& summary.chars().count() < min_length
	{
		return Err(changeset_lint_error(
			changes_path,
			format!("changeset summary must be at least {min_length} characters"),
		));
	}
	let summary_is_heading = heading_level.is_some();
	let effective_max_length = if summary_is_heading {
		summary_settings
			.max_length
			.or(summary_settings.max_heading_length)
	} else {
		summary_settings.max_length
	};

	if let Some(max) = effective_max_length
		&& summary.chars().count() > max
	{
		let subject = if summary_is_heading {
			"changeset header"
		} else {
			"changeset summary"
		};
		return Err(changeset_lint_error(
			changes_path,
			format!("{subject} must be at most {max} characters"),
		));
	}

	if summary_settings.forbid_trailing_period && summary.ends_with('.') {
		return Err(changeset_lint_error(
			changes_path,
			"changeset summary must not end with a period",
		));
	}

	if summary_settings.forbid_conventional_commit_prefix
		&& has_conventional_commit_prefix(&summary)
	{
		return Err(changeset_lint_error(
			changes_path,
			"changeset summary must not use a conventional-commit prefix",
		));
	}

	Ok(())
}

#[allow(dead_code)]
fn lint_markdown_scope(
	body: &str,
	change: &RawChangeEntry,
	settings: &ChangesetScopedLintSettings,
	changes_path: &Path,
) -> MonochangeResult<()> {
	if let Some(required_bump) = settings.required_bump
		&& change.bump != Some(required_bump)
	{
		let actual = change
			.bump
			.map_or_else(|| "auto".to_string(), |bump| bump.to_string());
		return Err(changeset_lint_error(
			changes_path,
			format!(
				"changeset type `{}` requires bump `{required_bump}`, found `{actual}`",
				change.change_type.as_deref().unwrap_or("<unknown>")
			),
		));
	}

	for section in &settings.required_sections {
		if !markdown_has_heading(body, section) {
			return Err(changeset_lint_error(
				changes_path,
				format!("changeset must include a `{section}` section"),
			));
		}
	}

	for heading in &settings.forbidden_headings {
		if markdown_has_heading(body, heading) {
			return Err(changeset_lint_error(
				changes_path,
				format!("changeset must not use `{heading}` as a heading"),
			));
		}
	}

	if let Some(min_body_chars) = settings.min_body_chars
		&& body.trim().chars().count() < min_body_chars
	{
		return Err(changeset_lint_error(
			changes_path,
			format!("changeset body must be at least {min_body_chars} characters"),
		));
	}

	if let Some(max_body_chars) = settings.max_body_chars
		&& body.trim().chars().count() > max_body_chars
	{
		return Err(changeset_lint_error(
			changes_path,
			format!("changeset body must be at most {max_body_chars} characters"),
		));
	}

	if settings.require_code_block && !markdown_has_code_block(body) {
		return Err(changeset_lint_error(
			changes_path,
			"changeset must include a fenced code block",
		));
	}

	Ok(())
}

pub(crate) fn first_non_empty_line(markdown: &str) -> Option<&str> {
	markdown.lines().find_map(|line| {
		let trimmed = line.trim();
		(!trimmed.is_empty()).then_some(trimmed)
	})
}

pub(crate) fn markdown_heading_text(line: &str) -> Option<String> {
	let level = markdown_heading_level(line)?;
	let text = line
		.trim_start()
		.chars()
		.skip(level)
		.collect::<String>()
		.trim()
		.trim_end_matches('#')
		.trim()
		.to_string();
	Some(text)
}

pub(crate) fn markdown_has_heading(markdown: &str, heading: &str) -> bool {
	markdown.lines().any(|line| {
		markdown_heading_text(line).is_some_and(|text| text.eq_ignore_ascii_case(heading.trim()))
	})
}

pub(crate) fn markdown_has_code_block(markdown: &str) -> bool {
	markdown.lines().any(|line| {
		let trimmed = line.trim_start();
		trimmed.starts_with("```") || trimmed.starts_with("~~~")
	})
}

pub(crate) fn has_conventional_commit_prefix(summary: &str) -> bool {
	let Some((prefix, _)) = summary.split_once(':') else {
		return false;
	};
	let prefix = prefix.trim();
	let kind = prefix.split('(').next().unwrap_or(prefix);
	matches!(
		kind,
		"build" | "chore" | "ci" | "docs" | "feat" | "fix" | "perf" | "refactor" | "style" | "test"
	)
}

#[allow(dead_code)]
fn changeset_lint_error(path: &Path, message: impl Into<String>) -> MonochangeError {
	MonochangeError::Config(format!(
		"changeset lint failed for {}: {}",
		path.display(),
		message.into()
	))
}

fn configured_change_sections<'config>(
	configuration: &'config WorkspaceConfiguration,
	_target: &str,
) -> &'config ChangelogSettings {
	&configuration.changelog
}

fn configured_change_type_default_bump(
	configuration: &WorkspaceConfiguration,
	target: &str,
	change_type: &str,
) -> Option<BumpSeverity> {
	let excluded = configured_excluded_types(configuration, target);

	if excluded.contains(&change_type) {
		return None;
	}

	configured_change_sections(configuration, target)
		.types
		.get(change_type)
		.map(|typ| typ.bump)
}

fn configured_change_types(configuration: &WorkspaceConfiguration, target: &str) -> Vec<String> {
	let excluded = configured_excluded_types(configuration, target);
	configured_change_sections(configuration, target)
		.types
		.keys()
		.filter(|key| !excluded.contains(&key.as_str()))
		.cloned()
		.collect::<BTreeSet<_>>()
		.into_iter()
		.collect()
}

fn configured_excluded_types<'a>(
	configuration: &'a WorkspaceConfiguration,
	target: &str,
) -> Vec<&'a str> {
	if let Some(package) = configuration.package_by_id(target) {
		return package
			.excluded_changelog_types
			.iter()
			.map(String::as_str)
			.collect();
	}

	if let Some(group) = configuration.group_by_id(target) {
		return group
			.excluded_changelog_types
			.iter()
			.map(String::as_str)
			.collect();
	}

	Vec::new()
}

fn validate_configured_change_type(
	configuration: &WorkspaceConfiguration,
	changes_path: &Path,
	target: &str,
	change_type: &str,
) -> MonochangeResult<()> {
	if configuration.package_by_id(target).is_none() && configuration.group_by_id(target).is_none()
	{
		return Ok(());
	}
	let valid_types = configured_change_types(configuration, target);

	if valid_types.iter().any(|candidate| candidate == change_type) {
		return Ok(());
	}
	let valid_types_help = if valid_types.is_empty() {
		"no configured types are available for this target".to_string()
	} else {
		format!("valid types: {}", valid_types.join(", "))
	};

	Err(MonochangeError::Config(format!(
		"failed to parse {}: target `{target}` has invalid type `{change_type}`; {valid_types_help}",
		changes_path.display()
	)))
}

/// Parse a markdown changeset target without a pre-built context.
///
/// Prefer [`parse_markdown_change_target_with_context`] for batch changeset loading.
fn parse_markdown_change_target(
	value: &serde_yaml_ng::Value,
	changes_path: &Path,
	package: &str,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<ParsedMarkdownChangeTarget> {
	if let Some(token) = value
		.as_str()
		.map(str::trim)
		.filter(|value| !value.is_empty())
	{
		if let Some(default_bump) =
			configured_change_type_default_bump(configuration, package, token)
		{
			return Ok((
				Some(default_bump),
				None,
				Some(token.to_string()),
				Vec::new(),
			));
		}

		if configuration.package_by_id(package).is_some()
			|| configuration.group_by_id(package).is_some()
		{
			let valid_types = configured_change_types(configuration, package);
			let valid_types_help = if valid_types.is_empty() {
				"no configured types are available for this target".to_string()
			} else {
				format!("valid types: {}", valid_types.join(", "))
			};
			return Err(MonochangeError::Config(format!(
				"failed to parse {}: target `{package}` has invalid scalar change type `{token}`; {valid_types_help}",
				changes_path.display()
			)));
		}

		return Ok((None, None, Some(token.to_string()), Vec::new()));
	}

	let Some(mapping) = value.as_mapping() else {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` must map to a configured change type or to a table with `bump`, `version`, `type`, and/or `caused_by`",
			changes_path.display()
		)));
	};

	let allowed_keys = ["bump", "version", "type", "caused_by"];
	let unknown_keys = mapping
		.keys()
		.filter_map(serde_yaml_ng::Value::as_str)
		.filter(|key| !allowed_keys.contains(key))
		.collect::<Vec<_>>();

	if !unknown_keys.is_empty() {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` uses unsupported field(s): {}",
			changes_path.display(),
			unknown_keys.join(", ")
		)));
	}

	let bump = mapping
		.get(serde_yaml_ng::Value::String("bump".to_string()))
		.and_then(serde_yaml_ng::Value::as_str)
		.map(|value| {
			parse_bump_severity(value).ok_or_else(|| {
				MonochangeError::Config(format!(
					"failed to parse {}: target `{package}` has invalid bump `{value}`; expected `none`, `patch`, `minor`, or `major`",
					changes_path.display()
				))
			})
		})
		.transpose()?;
	let version = mapping
		.get(serde_yaml_ng::Value::String("version".to_string()))
		.and_then(serde_yaml_ng::Value::as_str)
		.map(|value| {
			Version::parse(value).map_err(|error| {
				MonochangeError::Config(format!(
					"failed to parse {}: target `{package}` has invalid version `{value}`: {error}",
					changes_path.display()
				))
			})
		})
		.transpose()?;
	let change_type = mapping
		.get(serde_yaml_ng::Value::String("type".to_string()))
		.and_then(serde_yaml_ng::Value::as_str)
		.map(str::trim)
		.filter(|value| !value.is_empty())
		.map(ToString::to_string);
	let caused_by = parse_caused_by_refs(
		mapping.get(serde_yaml_ng::Value::String("caused_by".to_string())),
		changes_path,
		package,
		|reference| {
			configuration.package_by_id(reference).is_some()
				|| configuration.group_by_id(reference).is_some()
		},
	)?;

	if let Some(change_type) = change_type.as_deref() {
		validate_configured_change_type(configuration, changes_path, package, change_type)?;
	}

	if bump.is_none() && version.is_none() && change_type.is_none() {
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` must declare `bump`, `version`, `type`, or a valid scalar shorthand",
			changes_path.display()
		)));
	}

	if bump == Some(BumpSeverity::None)
		&& version.is_none()
		&& change_type.is_none()
		&& caused_by.is_empty()
	{
		return Err(MonochangeError::Config(format!(
			"failed to parse {}: target `{package}` must not use `bump = \"none\"` without also declaring `type`, `version`, or `caused_by`",
			changes_path.display()
		)));
	}

	Ok((bump, version, change_type, caused_by))
}

pub(crate) fn parse_bump_severity(value: &str) -> Option<BumpSeverity> {
	match value {
		"none" => Some(BumpSeverity::None),
		"major" => Some(BumpSeverity::Major),
		"minor" => Some(BumpSeverity::Minor),
		"patch" => Some(BumpSeverity::Patch),
		_ => None,
	}
}

fn validate_package_and_group_definitions_with_cache(
	root: &Path,
	config_contents: &str,
	packages: &[PackageDefinition],
	groups: &[GroupDefinition],
	declared_packages: &BTreeSet<&str>,
	versioned_file_cache: &mut VersionedFileValidationCache,
) -> MonochangeResult<()> {
	let mut ids = BTreeSet::new();
	let mut package_paths = BTreeMap::<PathBuf, String>::new();
	let mut primary_owner = Option::<String>::None;
	let mut rendered_version_format_tags = BTreeMap::<String, String>::new();

	for package in packages {
		if !ids.insert(package.id.clone()) {
			return Err(config_diagnostic(
				config_contents,
				format!("duplicate package id `{}`", package.id),
				vec![config_section_label(
					config_contents,
					"package",
					&package.id,
					"duplicate package id",
				)],
				Some("rename the package id so every [package.<id>] entry is unique".to_string()),
			));
		}

		let resolved_path = root.join(&package.path);

		if !resolved_path.exists() {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"package `{}` path `{}` does not exist",
					package.id,
					package.path.display()
				),
				vec![config_field_label(
					config_contents,
					"package",
					&package.id,
					"path",
					"missing package path",
				)],
				Some(
					"create the package directory or update `path` to the correct package root"
						.to_string(),
				),
			));
		}

		if let Some(existing_id) = package_paths.insert(package.path.clone(), package.id.clone()) {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"package path `{}` is already used by `{existing_id}`",
					package.path.display()
				),
				vec![
					config_section_label(
						config_contents,
						"package",
						&existing_id,
						"first package using this path",
					),
					config_section_label(
						config_contents,
						"package",
						&package.id,
						"conflicting package declaration",
					),
				],
				Some("declare each package path exactly once".to_string()),
			));
		}

		let manifest_names = expected_manifest_names(package.package_type);

		if let Some(manifest_name) = manifest_names.first() {
			let expected_manifest = resolved_path.join(manifest_name);

			if !manifest_names
				.iter()
				.any(|name| resolved_path.join(name).is_file())
			{
				return Err(config_diagnostic(
					config_contents,
					format!(
						"package `{}` is missing expected {} manifest at {}",
						package.id,
						package.package_type.as_str(),
						expected_manifest.display()
					),
					vec![config_section_label(
						config_contents,
						"package",
						&package.id,
						"declared package",
					)],
					Some(format!(
						"add `{manifest_name}` under `{}` or change the package type",
						package.path.display()
					)),
				));
			}
		}

		if package.version_format.is_primary() {
			assign_primary_release_owner(config_contents, &mut primary_owner, &package.id)?;
		}

		validate_release_owner_version_format(
			config_contents,
			&mut rendered_version_format_tags,
			"package",
			&package.id,
			package.package_type.as_str(),
			&package.version_format,
		)?;
		validate_floating_tag_templates(
			config_contents,
			"package",
			&package.id,
			&package.floating_tags,
		)?;
	}

	for package in packages {
		validate_versioned_files_with_cache(
			root,
			config_contents,
			&package.versioned_files,
			declared_packages,
			"package",
			&package.id,
			versioned_file_cache,
		)?;
	}

	let mut assigned_packages = BTreeMap::<String, String>::new();

	for group in groups {
		validate_versioned_files_with_cache(
			root,
			config_contents,
			&group.versioned_files,
			declared_packages,
			"group",
			&group.id,
			versioned_file_cache,
		)?;
		validate_floating_tag_templates(config_contents, "group", &group.id, &group.floating_tags)?;

		if !ids.insert(group.id.clone()) {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"group `{}` collides with an existing package or group id",
					group.id
				),
				vec![config_section_label(
					config_contents,
					"group",
					&group.id,
					"conflicting group id",
				)],
				Some("package and group ids share one namespace; rename one of them".to_string()),
			));
		}

		if group.version_format.is_primary() {
			assign_primary_release_owner(config_contents, &mut primary_owner, &group.id)?;
		}

		// patch-coverage:ignore-start -- group custom format validation is covered by fixture loading; llvm-cov attributes the `?` line inconsistently.
		validate_release_owner_version_format(
			config_contents,
			&mut rendered_version_format_tags,
			"group",
			&group.id,
			"group",
			&group.version_format,
		)?;

		// patch-coverage:ignore-end
		for package_id in &group.packages {
			if !declared_packages.contains(package_id.as_str()) {
				return Err(config_diagnostic(
					config_contents,
					format!("group `{}` references unknown package `{package_id}`", group.id),
					vec![config_group_member_label(
						config_contents,
						&group.id,
						package_id,
						"unknown package reference",
					)],
					Some("declare the package first under [package.<id>] before referencing it from a group".to_string()),
				));
			}

			if let Some(existing_group) =
				assigned_packages.insert(package_id.clone(), group.id.clone())
			{
				return Err(config_diagnostic(
					config_contents,
					format!(
						"package `{package_id}` belongs to multiple groups: `{existing_group}` and `{}`",
						group.id
					),
					vec![
						config_group_member_label(
							config_contents,
							&existing_group,
							package_id,
							"first group membership",
						),
						config_group_member_label(
							config_contents,
							&group.id,
							package_id,
							"conflicting group membership",
						),
					],
					Some("move the package into exactly one [group.<id>] declaration".to_string()),
				));
			}
		}
	}

	Ok(())
}

fn validate_cli_input_default(
	cli_command: &CliCommandDefinition,
	input: &CliInputDefinition,
	default: &str,
) -> MonochangeResult<()> {
	if matches!(input.kind, CliInputKind::Choice)
		&& !input.choices.iter().any(|choice| choice == default)
	{
		return Err(MonochangeError::Config(format!(
			"CLI command `{}` input `{}` default `{default}` is not one of the configured choices",
			cli_command.name, input.name
		)));
	}

	if matches!(input.kind, CliInputKind::Boolean) && default != "true" && default != "false" {
		return Err(MonochangeError::Config(format!(
			"CLI command `{}` input `{}` boolean default must be `true` or `false`",
			cli_command.name, input.name
		)));
	}

	Ok(())
}

fn validate_affected_packages_step_enabled(
	cli_command: &CliCommandDefinition,
	verify_enabled: bool,
) -> MonochangeResult<()> {
	if verify_enabled {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"CLI command `{}` uses `AffectedPackages` but `[changesets.affected].enabled` is false",
		cli_command.name
	)))
}

fn validate_command_step_definition(
	cli_command: &CliCommandDefinition,
	command: &str,
	dry_run_command: Option<&str>,
	step_id: Option<&str>,
	seen_step_ids: &mut BTreeSet<String>,
) -> MonochangeResult<()> {
	if let Some(step_id) = step_id {
		let trimmed = step_id.trim();

		if trimmed.is_empty() {
			return Err(MonochangeError::Config(format!(
				"CLI command `{}` has a command step with an empty id",
				cli_command.name
			)));
		}

		if !seen_step_ids.insert(trimmed.to_string()) {
			return Err(MonochangeError::Config(format!(
				"CLI command `{}` has duplicate step id `{trimmed}`",
				cli_command.name
			)));
		}
	}

	if command.trim().is_empty() {
		return Err(MonochangeError::Config(format!(
			"CLI command `{}` command steps must provide a non-empty command",
			cli_command.name
		)));
	}

	if matches!(dry_run_command, Some(value) if value.trim().is_empty()) {
		return Err(MonochangeError::Config(format!(
			"CLI command `{}` command steps with `dry_run_command` must provide a non-empty command",
			cli_command.name
		)));
	}

	Ok(())
}

fn path_uses_glob(path: &str) -> bool {
	monochange_core::workspace_glob_has_magic(path)
}

#[derive(Default)]
struct VersionedFileValidationCache {
	checked_globs: BTreeSet<(String, &'static str)>,
	workspace_files_by_root: BTreeMap<PathBuf, Vec<PathBuf>>,
}

impl VersionedFileValidationCache {
	fn insert_checked_glob(&mut self, pattern: String, ecosystem_name: &'static str) -> bool {
		self.checked_globs.insert((pattern, ecosystem_name))
	}

	fn unsupported_glob_match(
		&mut self,
		root: &Path,
		glob_path: &str,
		ecosystem_type: EcosystemType,
	) -> MonochangeResult<Option<PathBuf>> {
		let pattern_path = Path::new(glob_path);
		let pattern_text = if pattern_path.is_absolute() {
			glob_path
		} else {
			normalize_relative_glob(glob_path)
		};

		let pattern = Pattern::new(pattern_text).map_err(|error| {
			MonochangeError::Config(format!("invalid glob pattern `{glob_path}`: {error}"))
		})?;

		if glob_only_matches_supported_ecosystem_files(pattern_text, ecosystem_type) {
			return Ok(None);
		}

		if pattern_path.is_absolute() {
			let root = root.to_path_buf();
			return Ok(self
				.workspace_files_in(root.as_path(), root.as_path())?
				.iter()
				.find_map(|relative_path| {
					let absolute_path = root.join(relative_path);
					(pattern.matches_path(&absolute_path)
						&& !path_is_supported_for_ecosystem(&absolute_path, ecosystem_type))
					.then_some(absolute_path)
				}));
		}

		let search_root = monochange_core::workspace_glob_search_root(root, pattern_text);
		if !search_root.exists() {
			return Ok(None);
		}

		Ok(self
			.workspace_files_in(root, &search_root)?
			.iter()
			.find_map(|relative_path| {
				(pattern.matches_path(relative_path)
					&& !path_is_supported_for_ecosystem(relative_path, ecosystem_type))
				.then(|| root.join(relative_path))
			}))
	}

	fn workspace_files_in(
		&mut self,
		root: &Path,
		search_root: &Path,
	) -> MonochangeResult<&[PathBuf]> {
		let key = search_root.to_path_buf();
		if !self.workspace_files_by_root.contains_key(&key) {
			let files = collect_workspace_files_in(root, search_root)?;
			self.workspace_files_by_root.insert(key.clone(), files);
		}

		Ok(self
			.workspace_files_by_root
			.get(&key)
			.map_or(&[], Vec::as_slice))
	}
}

fn glob_only_matches_supported_ecosystem_files(
	pattern_text: &str,
	ecosystem_type: EcosystemType,
) -> bool {
	let last_segment = pattern_text.rsplit('/').next().unwrap_or(pattern_text);
	if last_segment.is_empty() {
		return false;
	}

	if !monochange_core::workspace_glob_has_magic(last_segment) {
		return path_is_supported_for_ecosystem(Path::new(last_segment), ecosystem_type);
	}

	if last_segment.contains("**") {
		return false;
	}

	let Some((_, ext)) = last_segment.rsplit_once('.') else {
		return false;
	};
	if monochange_core::workspace_glob_has_magic(ext) {
		return false;
	}

	match ecosystem_type {
		EcosystemType::Cargo => ext.eq_ignore_ascii_case("toml"),
		EcosystemType::Npm => ext == "json",
		_ => false,
	}
}

fn normalize_relative_glob(path: &str) -> &str {
	let mut normalized = path;

	while let Some(stripped) = normalized.strip_prefix("./") {
		normalized = stripped;
	}

	normalized
}

fn collect_workspace_files_in(root: &Path, search_root: &Path) -> MonochangeResult<Vec<PathBuf>> {
	let path_filter = DiscoveryPathFilter::new(root);
	let mut builder = WalkBuilder::new(search_root);
	builder
		.hidden(false)
		.ignore(true)
		.git_ignore(true)
		.git_exclude(true)
		.git_global(false)
		.parents(true)
		.filter_entry(move |entry| {
			entry.depth() == 0
				|| !entry
					.file_type()
					.is_some_and(|file_type| file_type.is_dir())
				|| path_filter.should_descend_child(entry.path())
		});

	let mut files = Vec::new();

	for entry in builder.build() {
		let entry = entry.map_err(|error| {
			MonochangeError::Io(format!("failed to walk {}: {error}", search_root.display()))
		})?;

		if entry
			.file_type()
			.is_some_and(|file_type| file_type.is_file())
			&& let Ok(relative_path) = entry.path().strip_prefix(root)
		{
			files.push(relative_path.to_path_buf());
		}
	}

	Ok(files)
}

fn path_is_supported_for_ecosystem(path: &Path, ecosystem_type: EcosystemType) -> bool {
	let file_name = path
		.file_name()
		.and_then(|name| name.to_str())
		.unwrap_or_default();

	match ecosystem_type {
		EcosystemType::Cargo => {
			path.extension()
				.and_then(|extension| extension.to_str())
				.is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))
				|| file_name == "Cargo.lock"
		}
		EcosystemType::Npm => {
			path.extension().and_then(|extension| extension.to_str()) == Some("json")
				|| matches!(
					file_name,
					"pnpm-lock.yaml" | "yarn.lock" | "bun.lock" | "bun.lockb"
				)
		}
		EcosystemType::Deno => matches!(file_name, "deno.json" | "deno.jsonc" | "deno.lock"),
		EcosystemType::Dart => matches!(file_name, "pubspec.yaml" | "pubspec.yml" | "pubspec.lock"),
		EcosystemType::Python => matches!(file_name, "pyproject.toml" | "uv.lock" | "poetry.lock"),
		EcosystemType::Swift => monochange_swift::supported_versioned_file_kind(path).is_some(),
		EcosystemType::CocoaPods => {
			monochange_cocoapods::supported_versioned_file_kind(path).is_some()
		}
		EcosystemType::Gradle => monochange_gradle::supported_versioned_file_kind(path).is_some(),
		_ => matches!(file_name, "go.mod" | "go.sum"),
	}
}

fn source_capabilities(provider: SourceProvider) -> SourceCapabilities {
	match provider {
		SourceProvider::GitHub => {
			SourceCapabilities {
				draft_releases: true,
				prereleases: true,
				generated_release_notes: true,
				auto_merge_change_requests: true,
				released_issue_comments: true,
				requires_host: false,
			}
		}
		SourceProvider::GitLab => {
			SourceCapabilities {
				draft_releases: false,
				prereleases: false,
				generated_release_notes: false,
				auto_merge_change_requests: false,
				released_issue_comments: false,
				requires_host: false,
			}
		}
		SourceProvider::Gitea | SourceProvider::Forgejo => {
			SourceCapabilities {
				draft_releases: true,
				prereleases: true,
				generated_release_notes: false,
				auto_merge_change_requests: false,
				released_issue_comments: false,
				requires_host: true,
			}
		}
	}
}

fn validate_versioned_files_with_cache(
	root: &Path,
	config_contents: &str,
	versioned_files: &[VersionedFileDefinition],
	declared_packages: &BTreeSet<&str>,
	owner_kind: &str,
	owner_id: &str,
	cache: &mut VersionedFileValidationCache,
) -> MonochangeResult<()> {
	for versioned_file in versioned_files {
		if versioned_file.format.is_some() {
			validate_format_versioned_file(config_contents, versioned_file, owner_kind, owner_id)?;
			continue;
		}

		if let Some(regex) = versioned_file.regex.as_deref() {
			validate_regex_versioned_file(
				config_contents,
				versioned_file,
				owner_kind,
				owner_id,
				regex,
			)?;
			continue;
		}

		let Some(ecosystem_type) = versioned_file.ecosystem_type else {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"{owner_kind} `{owner_id}` versioned_files must set `type` unless they use `regex` or package-scoped shorthand"
				),
				vec![config_section_label(
					config_contents,
					owner_kind,
					owner_id,
					"versioned_files entry is missing `type`",
				)],
				Some("set `type = \"cargo\"` (or another ecosystem) for ecosystem-aware file updates, or add `regex = '...'` for plain-text replacement".to_string()),
			));
		};

		if let Some(name) = &versioned_file.name
			&& !declared_packages.contains(name.as_str())
		{
			return Err(config_diagnostic(
					config_contents,
					format!(
						"{owner_id} references unknown versioned file name `{name}`"
					),
					vec![config_dependency_label(
						config_contents,
						owner_kind,
						owner_id,
						name,
						"unknown versioned file name",
					)],
					Some("reference a declared package id from `versioned_files` or remove the name entry".to_string()),
				));
		}

		if path_uses_glob(&versioned_file.path) {
			let pattern = root
				.join(&versioned_file.path)
				.to_string_lossy()
				.to_string();
			let ecosystem_name = Ecosystem::from(ecosystem_type).as_str();

			if !cache.insert_checked_glob(pattern, ecosystem_name) {
				continue;
			}

			if let Some(unsupported_path) =
				cache.unsupported_glob_match(root, &versioned_file.path, ecosystem_type)?
			{
				return Err(config_diagnostic(
					config_contents,
					format!(
						"{owner_kind} `{owner_id}` versioned_files glob `{}` matched unsupported file `{}` for ecosystem `{}`",
						versioned_file.path,
						unsupported_path.display(),
						ecosystem_name
					),
					vec![config_section_label(
						config_contents,
						owner_kind,
						owner_id,
						"versioned_files glob matched unsupported file type",
					)],
					Some("narrow the glob so it only matches files for that ecosystem, or change the `type` to match the files you want to update".to_string()),
				));
			}
		}
	}

	Ok(())
}

fn validate_lockfile_commands(
	root: &Path,
	ecosystem_id: &str,
	lockfile_commands: &[LockfileCommandDefinition],
) -> MonochangeResult<()> {
	for lockfile_command in lockfile_commands {
		if lockfile_command.command.trim().is_empty() {
			return Err(MonochangeError::Config(format!(
				"ecosystem `{ecosystem_id}` lockfile_commands must provide a non-empty command"
			)));
		}

		let Some(cwd) = &lockfile_command.cwd else {
			continue;
		};

		if cwd.as_os_str().is_empty() {
			return Err(MonochangeError::Config(format!(
				"ecosystem `{ecosystem_id}` lockfile_commands must provide a non-empty cwd when set"
			)));
		}

		let resolved = if cwd.is_absolute() {
			cwd.clone()
		} else {
			root.join(cwd)
		};

		if !resolved.starts_with(root) {
			return Err(MonochangeError::Config(format!(
				"ecosystem `{ecosystem_id}` lockfile_commands cwd `{}` must stay within the workspace root",
				cwd.display()
			)));
		}

		if !resolved.is_dir() {
			return Err(MonochangeError::Config(format!(
				"ecosystem `{ecosystem_id}` lockfile_commands cwd `{}` does not exist or is not a directory",
				cwd.display()
			)));
		}
	}

	Ok(())
}

/// Validate `[package.<id>].cli` registrations: names and snapshot commands
/// must be non-empty, and CLI names are unique across the workspace because
/// they key the committed snapshot baselines under `.monochange/cli-snapshots/`.
fn validate_package_cli_definitions(
	config_contents: &str,
	packages: &[PackageDefinition],
) -> MonochangeResult<()> {
	let mut names = BTreeMap::<&str, &str>::new();

	for package in packages {
		let Some(cli) = &package.cli else {
			continue;
		};

		if cli.name.trim().is_empty() {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"package `{}` cli registration must provide a non-empty name",
					package.id
				),
				vec![config_field_label(
					config_contents,
					"package",
					&package.id,
					"cli",
					"cli missing name",
				)],
				Some(
					"set `cli = { name = \"<binary-name>\", snapshot = \"<command>\" }` with the binary name users invoke"
						.to_string(),
				),
			));
		}

		if cli.snapshot.command.trim().is_empty() {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"package `{}` cli `{}` must provide a non-empty snapshot command",
					package.id, cli.name
				),
				vec![config_field_label(
					config_contents,
					"package",
					&package.id,
					"cli",
					"cli missing snapshot command",
				)],
				Some(
					"set `snapshot` to a command that prints a command-surface snapshot JSON document on stdout"
						.to_string(),
				),
			));
		}

		if let Some(existing_id) = names.insert(cli.name.as_str(), package.id.as_str()) {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"cli name `{}` is registered by both `{existing_id}` and `{}`",
					cli.name, package.id
				),
				vec![
					config_field_label(
						config_contents,
						"package",
						existing_id,
						"cli",
						"first package registering this cli",
					),
					config_field_label(
						config_contents,
						"package",
						&package.id,
						"cli",
						"conflicting cli registration",
					),
				],
				Some(
					"register each cli name exactly once; the name keys the committed snapshot baseline"
						.to_string(),
				),
			));
		}
	}

	Ok(())
}

/// Return every accepted identity-bearing manifest for a package type.
fn expected_manifest_names(package_type: PackageType) -> &'static [&'static str] {
	if package_type.manifest_file_name().is_none() {
		return &[];
	}

	manifest_file_for_ecosystem(package_type_to_ecosystem_type(package_type))
}

/// Resolve `[version_scheme.<id>]` tables into their domain form.
fn resolve_version_schemes(
	contents: &str,
	raw: BTreeMap<String, RawVersionSchemeDefinition>,
) -> MonochangeResult<BTreeMap<String, monochange_core::versioning::VersionSchemeDefinition>> {
	let mut schemes = BTreeMap::new();

	for (id, scheme) in raw {
		if let Err(error) = validate_identifier_key(contents, "version_scheme", &id) {
			let message = format!("invalid version scheme id `{id}`: {error}");
			let help = "use a lowercase identifier such as `calver`".to_string();
			let label = config_section_label(contents, "version_scheme", &id, "invalid scheme id");
			let labels = vec![label];

			return Err(config_diagnostic(contents, message, labels, Some(help)));
		}

		if scheme.template.trim().is_empty() {
			let message = format!("version scheme `{id}` has an empty template");

			let help = "set `template` to a value such as `{{ year }}.{{ month }}`".to_string();
			let label = config_section_label(contents, "version_scheme", &id, "empty template");
			let labels = vec![label];

			return Err(config_diagnostic(contents, message, labels, Some(help)));
		}

		let definition = monochange_core::versioning::VersionSchemeDefinition {
			template: scheme.template,
		};
		schemes.insert(id, definition);
	}

	Ok(schemes)
	// patch-coverage:ignore-start -- closing brace, blank, doc, and signature lines carry no statements; llvm-cov still emits zero-count records for them.
}

/// Validate declared package values, display schemes, and value templates.
///
/// Value templates use version variables and declared values. Package titles
/// use the separate context supplied by the release-title renderer.
fn validate_version_values(
	contents: &str,
	packages: &[PackageDefinition],
	schemes: &BTreeMap<String, monochange_core::versioning::VersionSchemeDefinition>,
) -> MonochangeResult<()> {
	// patch-coverage:ignore-end
	for package in packages {
		for (value_id, definition) in &package.values {
			if let Err(error) = validate_value_id(value_id) {
				return Err(config_diagnostic(
					contents,
					format!("package `{}` has an invalid value id: {error}", package.id),
					vec![config_section_label(
						contents,
						"package",
						&package.id,
						"invalid value id",
					)],
					None,
				));
			}

			if let Err(error) = validate_value_definition(value_id, definition) {
				return Err(config_diagnostic(
					contents,
					format!("package `{}`: {error}", package.id),
					vec![config_section_label(
						contents,
						"package",
						&package.id,
						"invalid value definition",
					)],
					Some(
						"declare exactly one source (`file`, `hash`, `env`, `git`, or `timestamp`)"
							.to_string(),
					),
				));
			}
		}

		// Declared values are available to display schemes and versioned files.
		let available = available_template_variables(package);

		if let Some(scheme_id) = package.display_version.as_deref() {
			let Some(scheme) = schemes.get(scheme_id) else {
				let declared = if schemes.is_empty() {
					"none declared".to_string()
				} else {
					schemes.keys().cloned().collect::<Vec<_>>().join(", ")
				};
				return Err(config_diagnostic(
					contents,
					format!(
						"package `{}` references unknown version scheme `{scheme_id}`; declared schemes: {declared}",
						package.id
					),
					vec![config_section_label(
						contents,
						"package",
						&package.id,
						"unknown version scheme",
					)],
					Some("add a `[version_scheme.<id>]` table for it".to_string()),
				));
			};
			validate_template_variables(
				&scheme.template,
				&available,
				&format!("package `{}` version scheme `{scheme_id}`", package.id),
			)?;
		}

		for (key, template) in [
			("release_title", &package.release_title),
			("changelog_version_title", &package.changelog_version_title),
		] {
			if let Some(template) = template {
				validate_title_template_variables(
					template,
					&format!("package `{}` {key}", package.id),
				)?;
			}
		}
		// Compare on the literal path text so `path = "."` and a bare manifest
		// name still match; `join` would produce `./package.json`.
		let manifest_paths = expected_manifest_names(package.package_type)
			.iter()
			.map(|manifest| {
				package
					.path
					.join(manifest)
					.to_string_lossy()
					.trim_start_matches("./")
					.to_string()
			})
			.collect::<Vec<_>>();

		for versioned_file in &package.versioned_files {
			let Some(template) = versioned_file.value_template.as_deref() else {
				continue;
			};
			let surface = format!(
				"package `{}` versioned file `{}`",
				package.id, versioned_file.path
			);
			validate_template_variables(template, &available, &surface)?;

			// The identity-bearing manifest must stay a bare pre-release-aware
			// SemVer: calendar, ordinal, and counter values are not valid there.
			if manifest_paths.contains(&versioned_file.path) {
				validate_manifest_value_template(contents, &surface, template, package)?;
			}
		}
	}

	Ok(())
}

/// Validate title syntax and fields against the release-title renderer's context.
fn validate_title_template_variables(template: &str, surface: &str) -> MonochangeResult<()> {
	let available = [
		"id",
		"version",
		"previous_version",
		"date",
		"time",
		"datetime",
		"changes_count",
		"tag_url",
		"compare_url",
	];
	let environment = minijinja::Environment::new();
	let template = environment.template_from_str(template).map_err(|error| {
		MonochangeError::Config(format!("{surface} has an invalid title template: {error}"))
	})?;
	let variables = template
		.undeclared_variables(true)
		.into_iter()
		.collect::<BTreeSet<_>>();

	for variable in variables {
		if !available.contains(&variable.as_str()) {
			return Err(MonochangeError::Config(format!(
				"{surface} uses unknown variable `{{{{ {variable} }}}}`; available variables are: {}",
				available.join(", ")
			)));
		}
	}

	Ok(())
}

/// Reject a manifest value template that cannot render a valid `SemVer`.
///
/// Dart and Flutter manifests legitimately carry build metadata
/// (`1.2.3+4`), so a build counter is valid there. What is not valid is a
/// template whose shape can never parse as `SemVer` — a calendar month paired
/// with a package name, a hash with letters in a numeric position, or a
/// literal that is not `SemVer`-shaped at all.
fn validate_manifest_value_template(
	contents: &str,
	surface: &str,
	template: &str,
	package: &PackageDefinition,
) -> MonochangeResult<()> {
	let variables = available_template_variables(package);

	// A variable may only appear where `SemVer` grammar allows it. Map each
	// position to whether it accepts arbitrary text or digits only.
	for variable in monochange_core::versioning::template_variables_used(template) {
		let Some(definition) = package.values.get(&variable) else {
			continue;
		};

		if definition.renders_numeric() {
			continue;
		}

		let label = config_section_label(
			contents,
			"package",
			&package.id,
			"value can contain letters",
		);
		let message = format!(
			"{surface} uses `{{{{ {variable} }}}}` in a `SemVer` position, but that value can contain letters"
		);
		let help = "use a numeric counter, a `digits`-encoded hash, or move it to another file"
			.to_string();
		return Err(config_diagnostic(
			contents,
			message,
			vec![label],
			Some(help),
		));
	}

	// patch-coverage:ignore-start -- explanatory comment carries no statements.
	// The rendered result must parse. Unknown variables are substituted with a
	// plausible value so the check reasons about shape rather than content.
	// patch-coverage:ignore-end
	let probe = probe_render_variables(template, &variables);

	if Version::parse(&probe).is_ok() {
		return Ok(());
	}

	let label = config_section_label(
		contents,
		"package",
		&package.id,
		"manifest value template is not SemVer-shaped",
	);
	let message = format!("{surface} cannot render a valid `SemVer` version");
	let help = "manifests must carry a plain SemVer such as `1.2.3` or `1.2.3+4`".to_string();
	Err(config_diagnostic(
		contents,
		message,
		vec![label],
		Some(help),
	))
}

/// Substitute template variables with representative values for a shape check.
fn probe_render_variables(template: &str, available: &BTreeMap<String, String>) -> String {
	let mut probe = template.to_string();

	for variable in monochange_core::versioning::template_variables_used(template) {
		// `SemVer` positions need a full core, so identity-bearing variables
		// probe with one; everything else probes as a single number.
		let replacement = if variable == "identity" || variable == "version" {
			"1.2.3"
		} else {
			"1"
		};

		let _ = available;
		for pattern in [
			format!("{{{{ {variable} }}}}"),
			format!("{{{{{variable}}}}}"),
		] {
			probe = probe.replace(&pattern, replacement);
		}
	}

	probe
}

/// Context variables plus declared value ids available to a package's templates.
fn available_template_variables(package: &PackageDefinition) -> BTreeMap<String, String> {
	let mut available = BTreeMap::new();
	for variable in [
		"major",
		"minor",
		"patch",
		"version",
		"identity",
		"prerelease",
		"name",
		"ecosystem",
		"year",
		"year_short",
		"month",
		"month_padded",
		"quarter",
		"day",
		"date",
		"time",
		"release_of_month",
		"release_of_quarter",
		"release_of_year",
		"label",
	] {
		available.insert(variable.to_string(), variable.to_string());
	}

	for value_id in package.values.keys() {
		available.insert(value_id.clone(), value_id.clone());
	}

	available
}

fn build_changelog_settings(raw: RawChangelogSettings) -> ChangelogSettings {
	let RawChangelogSettings {
		templates,
		mut sections,
		section_thresholds,
		types: raw_types,
		mut streams,
		outputs,
		style,
		release_notes,
	} = raw;
	let types = raw_types
		.iter()
		.map(|(name, typ)| {
			(
				name.clone(),
				monochange_core::ChangelogType {
					bump: typ.bump,
					section: typ.section.clone(),
					description: typ.description.clone(),
				},
			)
		})
		.collect::<BTreeMap<_, _>>();
	let type_streams = raw_types
		.into_iter()
		.filter_map(|(name, typ)| {
			(typ.stream != monochange_core::DEFAULT_CHANGELOG_STREAM).then_some((name, typ.stream))
		})
		.collect::<BTreeMap<_, _>>();
	streams
		.entry(monochange_core::DEFAULT_CHANGELOG_STREAM.to_string())
		.or_default();

	// A repository that declares any `[changelog.sections]` or
	// `[changelog.types]` entry inherits the built-in sections and types
	// underneath its own entries, with the declared entry winning on a key
	// collision. Replacing the whole set instead silently drops the semantic
	// aliases (`major`, `minor`, `patch`) and the stream types (`breaking`,
	// `feat`, `fix`, and the rest) the moment a project customizes a single
	// heading, which is not what adding one section or type implies. A package
	// or group that genuinely needs a narrower vocabulary restricts it with
	// `excluded_changelog_types`.
	//
	// `templates` stays replace-only: it is an ordered preference list, so a
	// declared list has to win outright rather than append to the built-in one.
	let defaults = ChangelogSettings::defaults();

	// Sections merge first because a declared type may reference either its own
	// section or a built-in one.
	let sections = if sections.is_empty() {
		defaults.sections.clone()
	} else {
		let mut merged = defaults.sections.clone();
		merged.append(&mut sections);
		merged
	};

	ChangelogSettings {
		templates: if templates.is_empty() {
			defaults.templates
		} else {
			templates
		},

		sections,
		section_thresholds,

		types: if types.is_empty() {
			defaults.types
		} else {
			let mut merged = defaults.types;
			merged.extend(types);

			merged
		},

		streams,
		type_streams,
		outputs,
		style,
		release_notes,
	}
}

/// Validates the `[changelog]` table against the packages and groups it can target.
///
/// Each part of the table has its own helper and fails on the first problem it finds, so the error
/// a user sees names the earliest offending key in the order the table is usually written:
/// templates, keys, thresholds, types, outputs, then per-target exclusions.
fn validate_changelog_configuration(
	contents: &str,
	changelog: &RawChangelogSettings,
	packages: &[PackageDefinition],
	groups: &[GroupDefinition],
) -> MonochangeResult<()> {
	validate_changelog_templates(&changelog.templates)?;
	validate_changelog_keys(contents, "section", &changelog.sections)?;
	validate_changelog_keys(contents, "type", &changelog.types)?;
	validate_changelog_keys(contents, "stream", &changelog.streams)?;
	validate_changelog_keys(contents, "output", &changelog.outputs)?;

	if changelog.section_thresholds.ignored < changelog.section_thresholds.collapse {
		return Err(MonochangeError::Config(
			"[changelog].section_thresholds.ignored must be greater than or equal to [changelog].section_thresholds.collapse".to_string(),
		));
	}

	validate_changelog_types(contents, changelog)?;

	let configured_targets = packages
		.iter()
		.map(|package| package.id.as_str())
		.chain(groups.iter().map(|group| group.id.as_str()))
		.collect::<BTreeSet<_>>();

	for (output_key, output) in &changelog.outputs {
		validate_changelog_output(output_key, output, changelog, &configured_targets)?;
	}

	// Validate excluded_changelog_types reference existing type keys. The
	// vocabulary a target may exclude from is the merged set, so a built-in type
	// stays excludable even when the repository never restates it.
	let built_in_types = ChangelogSettings::defaults().types;

	for package in packages {
		let scope = format!("package `{}`", package.id);

		validate_append_changelog_format(&scope, package.changelog.as_ref())?;
		validate_excluded_changelog_types(
			&scope,
			&package.excluded_changelog_types,
			changelog,
			&built_in_types,
		)?;
	}

	for group in groups {
		let scope = format!("group `{}`", group.id);

		validate_append_changelog_format(&scope, group.changelog.as_ref())?;
		validate_excluded_changelog_types(
			&scope,
			&group.excluded_changelog_types,
			changelog,
			&built_in_types,
		)?;
	}

	Ok(())
}

/// Rejects empty change templates and templates that use variables the renderer does not supply.
fn validate_changelog_templates(templates: &[String]) -> MonochangeResult<()> {
	for template in templates {
		if template.trim().is_empty() {
			return Err(MonochangeError::Config(
				"[changelog].templates must not include empty templates".to_string(),
			));
		}

		let unsupported_variables = change_template_variables(template)
			.into_iter()
			.filter(|variable| !SUPPORTED_CHANGE_TEMPLATE_VARIABLES.contains(&variable.as_str()))
			.collect::<BTreeSet<_>>();

		if !unsupported_variables.is_empty() {
			return Err(MonochangeError::Config(format!(
				"[changelog].templates uses unsupported variables: {}",
				unsupported_variables
					.into_iter()
					.collect::<Vec<_>>()
					.join(", ")
			)));
		}
	}

	Ok(())
}

/// Validates that each declared type sets a bump and names a section and stream that exist.
///
/// The bump check reads the raw TOML because the parsed type fills in a default, which would hide a
/// type that never declared one.
fn validate_changelog_types(
	contents: &str,
	changelog: &RawChangelogSettings,
) -> MonochangeResult<()> {
	if changelog.types.is_empty() {
		return Ok(());
	}

	let config_document = toml::from_str::<toml::Value>(contents).map_err(|error| {
		MonochangeError::Config(format!("failed to parse monochange.toml: {error}"))
	})?;

	// Types and sections inherit the built-in set, so a declared type may name
	// either a section it declares itself or a built-in one.
	let built_in_sections = ChangelogSettings::defaults().sections;

	for (type_key, typ) in &changelog.types {
		if !raw_changelog_type_has_field(&config_document, type_key, "bump") {
			return Err(MonochangeError::Config(format!(
				"[changelog].types.{type_key} must declare a `bump` default (`none`, `patch`, `minor`, or `major`)"
			)));
		}

		if !changelog.sections.contains_key(&typ.section)
			&& !built_in_sections.contains_key(&typ.section)
		{
			return Err(MonochangeError::Config(format!(
				"[changelog].types.{type_key} references section `{}` which does not exist in [changelog.sections]",
				typ.section
			)));
		}

		if typ.stream != monochange_core::DEFAULT_CHANGELOG_STREAM
			&& !changelog.streams.contains_key(&typ.stream)
		{
			return Err(MonochangeError::Config(format!(
				"[changelog].types.{type_key} references stream `{}` which does not exist in [changelog.streams]",
				typ.stream
			)));
		}
	}

	Ok(())
}

/// Validates one `[changelog.outputs.<key>]` entry: its stream, path template, targets, and mode.
fn validate_changelog_output(
	output_key: &str,
	output: &monochange_core::ChangelogOutputDefinition,
	changelog: &RawChangelogSettings,
	configured_targets: &BTreeSet<&str>,
) -> MonochangeResult<()> {
	if output_key == monochange_core::DEFAULT_CHANGELOG_OUTPUT {
		return Err(MonochangeError::Config(
			"[changelog].outputs.default is reserved for existing changelog configuration"
				.to_string(),
		));
	}

	if output.stream != monochange_core::DEFAULT_CHANGELOG_STREAM
		&& !changelog.streams.contains_key(&output.stream)
	{
		return Err(MonochangeError::Config(format!(
			"[changelog].outputs.{output_key} references stream `{}` which does not exist in [changelog.streams]",
			output.stream
		)));
	}

	if output.path.trim().is_empty() {
		return Err(MonochangeError::Config(format!(
			"[changelog].outputs.{output_key}.path must not be empty"
		)));
	}

	let unsupported_variables = change_template_variables(&output.path)
		.into_iter()
		.filter(|variable| !matches!(variable.as_str(), "path" | "id" | "version"))
		.collect::<Vec<_>>();

	if !unsupported_variables.is_empty() {
		return Err(MonochangeError::Config(format!(
			"[changelog].outputs.{output_key}.path uses unsupported variables: {}",
			unsupported_variables.join(", ")
		)));
	}

	validate_changelog_output_targets(output_key, &output.targets, configured_targets)?;

	if output.mode == monochange_core::ChangelogOutputMode::Append
		&& matches!(output.format, ChangelogFormat::Json | ChangelogFormat::Text)
	{
		let format = if output.format == ChangelogFormat::Json {
			"json"
		} else {
			"text"
		};

		return Err(MonochangeError::Config(format!(
			"[changelog].outputs.{output_key} must use `mode = \"release\"` with format `{format}`"
		)));
	}

	if output.mode == monochange_core::ChangelogOutputMode::Release
		&& output.initial_header.is_some()
	{
		return Err(MonochangeError::Config(format!(
			"[changelog].outputs.{output_key}.initial_header is only supported with `mode = \"append\"`"
		)));
	}

	Ok(())
}

/// Requires an output to name at least one configured package or group, each only once.
fn validate_changelog_output_targets(
	output_key: &str,
	targets: &[String],
	configured_targets: &BTreeSet<&str>,
) -> MonochangeResult<()> {
	if targets.is_empty() {
		return Err(MonochangeError::Config(format!(
			"[changelog].outputs.{output_key}.targets must include at least one package or group id"
		)));
	}

	let mut seen_targets = BTreeSet::new();

	for target in targets {
		if !seen_targets.insert(target) {
			return Err(MonochangeError::Config(format!(
				"[changelog].outputs.{output_key}.targets contains duplicate target `{target}`"
			)));
		}

		if !configured_targets.contains(target.as_str()) {
			return Err(MonochangeError::Config(format!(
				"[changelog].outputs.{output_key} references unknown package or group `{target}`"
			)));
		}
	}

	Ok(())
}

/// Requires every changelog type a package or group excludes to exist, declared or built in.
fn validate_excluded_changelog_types<T>(
	scope: &str,
	excluded_types: &[String],
	changelog: &RawChangelogSettings,
	built_in_types: &BTreeMap<String, T>,
) -> MonochangeResult<()> {
	for excluded in excluded_types {
		if !changelog.types.contains_key(excluded) && !built_in_types.contains_key(excluded) {
			return Err(MonochangeError::Config(format!(
				"{scope} excludes changelog type `{excluded}` which does not exist in [changelog.types]"
			)));
		}
	}

	Ok(())
}

fn validate_append_changelog_format(
	scope: &str,
	changelog: Option<&ChangelogTarget>,
) -> MonochangeResult<()> {
	let Some(changelog) = changelog else {
		return Ok(());
	};
	if !matches!(
		changelog.format,
		ChangelogFormat::Json | ChangelogFormat::Text
	) {
		return Ok(());
	}
	let format = if changelog.format == ChangelogFormat::Json {
		"json"
	} else {
		"text"
	};

	Err(MonochangeError::Config(format!(
		"{scope} changelog uses standalone format `{format}`; configure JSON or text under [changelog.outputs] with `mode = \"release\"`"
	)))
}

fn raw_changelog_type_has_field(document: &toml::Value, type_key: &str, field: &str) -> bool {
	document
		.get("changelog")
		.and_then(|changelog| changelog.get("types"))
		.and_then(|types| types.get(type_key))
		.and_then(toml::Value::as_table)
		.is_some_and(|type_config| type_config.contains_key(field))
}

fn validate_changelog_keys<K, V>(
	contents: &str,
	key_kind: &str,
	map: &BTreeMap<K, V>,
) -> MonochangeResult<()>
where
	K: AsRef<str>,
{
	for key in map.keys() {
		let key_str = key.as_ref();
		validate_identifier_key(contents, key_kind, key_str)?;
	}

	Ok(())
}

fn validate_identifier_key(_contents: &str, key_kind: &str, key: &str) -> MonochangeResult<()> {
	// Must not be empty
	if key.is_empty() {
		return Err(MonochangeError::Config(format!(
			"[changelog].{key_kind}s key must not be empty"
		)));
	}

	// Must start with a letter
	let first = key.chars().next().unwrap();

	if !first.is_ascii_lowercase() {
		if first.is_ascii_uppercase() {
			return Err(MonochangeError::Config(format!(
				"[changelog].{key_kind}s key `{key}` must be lowercase; use `{}` instead",
				key.to_ascii_lowercase()
			)));
		}
		return Err(MonochangeError::Config(format!(
			"[changelog].{key_kind}s key `{key}` must start with a letter (a-z)"
		)));
	}

	// Must be all lowercase alphanumeric or underscore
	for ch in key.chars() {
		if !ch.is_ascii_lowercase() && !ch.is_ascii_digit() && ch != '_' {
			if ch.is_ascii_uppercase() {
				return Err(MonochangeError::Config(format!(
					"[changelog].{key_kind}s key `{key}` must be lowercase; use `{}` instead",
					key.to_ascii_lowercase()
				)));
			}
			return Err(MonochangeError::Config(format!(
				"[changelog].{key_kind}s key `{key}` contains invalid character `{ch}`; only lowercase letters, digits, and underscores are allowed"
			)));
		}
	}

	// At most one underscore
	let underscore_count = key.chars().filter(|c| *c == '_').count();

	if underscore_count > 1 {
		return Err(MonochangeError::Config(format!(
			"[changelog].{key_kind}s key `{key}` must contain at most one underscore; use a single word or `word_word` format"
		)));
	}

	Ok(())
}

fn change_template_variables(template: &str) -> Vec<String> {
	let mut variables = BTreeSet::new();
	let mut remaining = template;

	while let Some(start) = remaining.find("{{") {
		let after_open = &remaining[start + 2..];
		let Some(end) = after_open.find("}}") else {
			break;
		};
		let expression = after_open[..end].trim();
		// Extract the simple variable name (first identifier in the expression)
		let variable: String = expression
			.chars()
			.take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
			.collect();

		if !variable.is_empty() {
			variables.insert(variable);
		}

		remaining = &after_open[end + 2..];
	}

	variables.into_iter().collect()
}

fn validate_source_configuration(source: Option<&SourceConfiguration>) -> MonochangeResult<()> {
	let Some(source) = source else {
		return Ok(());
	};

	if source.owner.trim().is_empty() {
		return Err(MonochangeError::Config(
			"[source].owner must not be empty".to_string(),
		));
	}

	if source.repo.trim().is_empty() {
		return Err(MonochangeError::Config(
			"[source].repo must not be empty".to_string(),
		));
	}

	if source.pull_requests.branch_prefix.trim().is_empty() {
		return Err(MonochangeError::Config(
			"[source.pull_requests].branch_prefix must not be empty".to_string(),
		));
	}

	if source.pull_requests.base.trim().is_empty() {
		return Err(MonochangeError::Config(
			"[source.pull_requests].base must not be empty".to_string(),
		));
	}

	if source.pull_requests.title.trim().is_empty() {
		return Err(MonochangeError::Config(
			"[source.pull_requests].title must not be empty".to_string(),
		));
	}

	if source.releases.branches.is_empty() {
		return Err(MonochangeError::Config(
			"[source.releases].branches must contain at least one branch pattern".to_string(),
		));
	}

	if source
		.releases
		.branches
		.iter()
		.any(|branch| branch.trim().is_empty())
	{
		return Err(MonochangeError::Config(
			"[source.releases].branches must not include empty values".to_string(),
		));
	}

	if source.releases.changeset_context_timeout_seconds == 0 {
		return Err(MonochangeError::Config(
			"[source.releases].changeset_context_timeout_seconds must be greater than 0"
				.to_string(),
		));
	}

	if source
		.releases
		.attestations
		.require_github_artifact_attestations
		&& source.provider != SourceProvider::GitHub
	{
		return Err(MonochangeError::Config(
			"[source.releases.attestations].require_github_artifact_attestations requires [source].provider = \"github\""
				.to_string(),
		));
	}

	if source
		.pull_requests
		.labels
		.iter()
		.any(|label| label.trim().is_empty())
	{
		return Err(MonochangeError::Config(
			"[source.pull_requests].labels must not include empty values".to_string(),
		));
	}

	if source.pull_requests.max_body_chars == Some(0) {
		return Err(MonochangeError::Config(
			"[source.pull_requests].max_body_chars must be greater than 0".to_string(),
		));
	}

	if source.pull_requests.strategy == ReleasePullRequestStrategy::Cut {
		let cut = &source.pull_requests.cut;
		let sync = &source.pull_requests.sync;
		let base = source.pull_requests.base.trim();

		if cut.branch_template.trim().is_empty() {
			return Err(MonochangeError::Config(
				"[source.pull_requests.cut].branch_template must not be empty".to_string(),
			));
		}

		if cut.branch_template.trim() == base {
			return Err(MonochangeError::Config(format!(
				"[source.pull_requests.cut].branch_template must not equal [source.pull_requests].base (`{base}`)"
			)));
		}

		if cut.refresh_command.trim().is_empty() {
			return Err(MonochangeError::Config(
				"[source.pull_requests.cut].refresh_command must not be empty".to_string(),
			));
		}

		if sync.mode != SyncMode::None {
			if sync.branch.trim().is_empty() {
				return Err(MonochangeError::Config(
					"[source.pull_requests.sync].branch must not be empty".to_string(),
				));
			}

			if sync.branch.trim() == base {
				return Err(MonochangeError::Config(format!(
					"[source.pull_requests.sync].branch must not equal [source.pull_requests].base (`{base}`)"
				)));
			}

			if sync.title.trim().is_empty() {
				return Err(MonochangeError::Config(
					"[source.pull_requests.sync].title must not be empty".to_string(),
				));
			}

			if sync.labels.iter().any(|label| label.trim().is_empty()) {
				return Err(MonochangeError::Config(
					"[source.pull_requests.sync].labels must not include empty values".to_string(),
				));
			}
		}
	}

	if let Some(api_url) = &source.api_url {
		validate_api_url_host(api_url, source.provider)?;
	}

	if let Some(host) = &source.host {
		validate_api_url_host(host, source.provider)?;
	}

	validate_source_provider_capabilities(source)
}

fn validate_source_changelog_output(
	source: Option<&SourceConfiguration>,
	changelog: &ChangelogSettings,
) -> MonochangeResult<()> {
	let Some(source) = source else {
		return Ok(());
	};
	let output = source.releases.changelog_output.as_str();

	if output == monochange_core::DEFAULT_CHANGELOG_OUTPUT || changelog.outputs.contains_key(output)
	{
		return Ok(());
	}
	Err(MonochangeError::Config(format!(
		"[source.releases].changelog_output references unknown [changelog.outputs] entry `{output}`"
	)))
}

fn validate_source_provider_capabilities(source: &SourceConfiguration) -> MonochangeResult<()> {
	let capabilities = source_capabilities(source.provider);

	if capabilities.requires_host && source.host.as_deref().is_none_or(str::is_empty) {
		return Err(MonochangeError::Config(format!(
			"[source].host must be set for `provider = \"{}\"`",
			source.provider
		)));
	}

	if source.releases.draft && !capabilities.draft_releases {
		return Err(MonochangeError::Config(format!(
			"[source.releases].draft is not supported for `provider = \"{}\"`",
			source.provider
		)));
	}

	if source.releases.prerelease && !capabilities.prereleases {
		return Err(MonochangeError::Config(format!(
			"[source.releases].prerelease is not supported for `provider = \"{}\"`",
			source.provider
		)));
	}

	if source.releases.generate_notes && !capabilities.generated_release_notes {
		return Err(MonochangeError::Config(format!(
			"provider-generated release notes are not supported for `provider = \"{}\"`; use `source = \"monochange\"`",
			source.provider
		)));
	}

	if source.releases.generate_notes
		&& matches!(
			source.releases.source,
			ProviderReleaseNotesSource::Monochange
		) {
		return Err(MonochangeError::Config(
			"[source.releases].generate_notes cannot be true when `source = \"monochange\"`; choose one release-note source"
				.to_string(),
		));
	}

	if source.pull_requests.auto_merge && !capabilities.auto_merge_change_requests {
		return Err(MonochangeError::Config(format!(
			"[source.pull_requests].auto_merge is not supported for `provider = \"{}\"`",
			source.provider
		)));
	}

	Ok(())
}

/// Reject `api_url` or `host` values that use insecure schemes. API tokens are
/// sent as Authorization headers, so an `http://` endpoint would transmit them
/// in cleartext.
fn validate_api_url_host(url: &str, provider: SourceProvider) -> MonochangeResult<()> {
	let lower = url.to_lowercase();

	if lower.starts_with("http://") {
		return Err(MonochangeError::Config(format!(
			"[source] url `{url}` uses an insecure scheme (http://); \
			 API tokens would be transmitted in cleartext — use https:// instead"
		)));
	}

	// Warn about non-standard hosts for GitHub — GitLab and Gitea are commonly
	// self-hosted, so custom hosts are expected for those providers.
	if provider == SourceProvider::GitHub && lower.starts_with("https://") {
		let without_scheme = &lower["https://".len()..];
		let host_part = without_scheme.split('/').next().unwrap_or("");
		let is_standard = host_part == "api.github.com"
			|| host_part.ends_with(".github.com")
			|| host_part.ends_with(".githubusercontent.com");

		if !is_standard {
			tracing::warn!(
				"[source] url points to non-standard GitHub host `{url}`; \
				 verify this is intentional — API tokens will be sent to this host"
			);
		}
	}

	Ok(())
}

fn validate_changesets_configuration(
	changesets: &ChangesetSettings,
	packages: &[PackageDefinition],
) -> MonochangeResult<()> {
	if changesets
		.affected
		.skip_labels
		.iter()
		.any(|label| label.trim().is_empty())
	{
		return Err(MonochangeError::Config(
			"[changesets.affected].skip_labels must not include empty values".to_string(),
		));
	}

	if changesets
		.classification
		.skip_labels
		.iter()
		.any(|label| label.trim().is_empty())
	{
		return Err(MonochangeError::Config(
			"[changesets.classification].skip_labels must not include empty values".to_string(),
		));
	}
	for (field, patterns) in [
		(
			"[changesets.affected].changed_paths",
			&changesets.affected.changed_paths,
		),
		(
			"[changesets.affected].ignored_paths",
			&changesets.affected.ignored_paths,
		),
	] {
		for pattern in patterns {
			if pattern.trim().is_empty() {
				return Err(MonochangeError::Config(format!(
					"{field} must not include empty values"
				)));
			}

			Pattern::new(pattern).map_err(|error| {
				MonochangeError::Config(format!(
					"{field} contains invalid glob pattern `{pattern}`: {error}"
				))
			})?;
		}
	}

	for package in packages {
		for (field, patterns) in [
			("ignored_paths", &package.ignored_paths),
			("additional_paths", &package.additional_paths),
		] {
			for pattern in patterns {
				if pattern.trim().is_empty() {
					return Err(MonochangeError::Config(format!(
						"[package.{}].{field} must not include empty values",
						package.id
					)));
				}

				Pattern::new(pattern).map_err(|error| {
					MonochangeError::Config(format!(
						"[package.{}].{field} contains invalid glob pattern `{pattern}`: {error}",
						package.id
					))
				})?;
			}
		}
	}

	Ok(())
}

fn apply_workspace_overrides(
	root: &Path,
	prerelease: &mut PrereleaseConfiguration,
	packages: &mut [PackageDefinition],
	groups: &mut [GroupDefinition],
) -> MonochangeResult<()> {
	let path = overrides_config_path(root);

	if !path.exists() {
		return Ok(());
	}

	let contents = fs::read_to_string(&path).map_err(|error| {
		MonochangeError::Io(format!("failed to read {}: {error}", path.display()))
	})?;
	let raw = toml::from_str::<RawWorkspaceOverridesConfiguration>(&contents).map_err(|error| {
		MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
	})?;

	if let Some(workspace_override) = raw.prerelease {
		match workspace_override {
			RawPrereleaseOverride::Enabled(enabled) => {
				prerelease.enabled = enabled;
			}
			RawPrereleaseOverride::Channel(channel) => {
				prerelease.enabled = true;
				prerelease.channel = channel;
			}
			RawPrereleaseOverride::Detailed(override_cfg) => {
				// A `[prerelease]` table in overrides.toml without an explicit `enabled`
				// preserves the base `enabled` flag so branches can set shared defaults
				// (such as `start_number = 1` or `branches = [...]`) alongside per-package
				// overrides without enabling workspace-wide prerelease mode.
				let effective_enabled = override_cfg.enabled.unwrap_or(prerelease.enabled);
				let mut merged = override_cfg.apply_to(prerelease);
				merged.enabled = effective_enabled;
				*prerelease = merged;
			}
		}
	}

	for (group_id, group_override) in raw.group {
		let Some(group) = groups.iter_mut().find(|group| group.id == group_id) else {
			return Err(MonochangeError::Config(format!(
				"{} references unknown group `{group_id}`",
				path.display()
			)));
		};
		if let Some(prerelease_override) = group_override.prerelease {
			let incoming = prerelease_override.into_override();
			group.prerelease = Some(
				group
					.prerelease
					.as_ref()
					.map_or(incoming.clone(), |existing| existing.merge(&incoming)),
			);
		}
	}

	for (package_id, package_override) in raw.package {
		let Some(package) = packages.iter_mut().find(|package| package.id == package_id) else {
			return Err(MonochangeError::Config(format!(
				"{} references unknown package `{package_id}`",
				path.display()
			)));
		};
		if let Some(prerelease_override) = package_override.prerelease {
			let incoming = prerelease_override.into_override();
			package.prerelease = Some(
				package
					.prerelease
					.as_ref()
					.map_or(incoming.clone(), |existing| existing.merge(&incoming)),
			);
		}
	}

	Ok(())
}

fn validate_all_prerelease_configurations(
	prerelease: &PrereleaseConfiguration,
	packages: &[PackageDefinition],
	groups: &[GroupDefinition],
) -> MonochangeResult<()> {
	validate_prerelease_configuration_at("[prerelease]", prerelease)?;

	let group_effective = groups
		.iter()
		.map(|group| {
			let effective = group
				.prerelease
				.as_ref()
				.map_or_else(|| prerelease.clone(), |cfg| cfg.apply_to(prerelease));
			if group.prerelease.is_some() {
				validate_prerelease_configuration_at(
					&format!("[group.{}.prerelease]", group.id),
					&effective,
				)?;
			}
			Ok::<_, MonochangeError>((group.id.as_str(), effective))
		})
		.collect::<MonochangeResult<BTreeMap<_, _>>>()?;

	for package in packages {
		if let Some(override_cfg) = package.prerelease.as_ref() {
			let inherited = groups
				.iter()
				.find(|group| group.packages.iter().any(|member| member == &package.id))
				.and_then(|group| group_effective.get(group.id.as_str()))
				.unwrap_or(prerelease);
			let effective = override_cfg.apply_to(inherited);
			validate_prerelease_configuration_at(
				&format!("[package.{}.prerelease]", package.id),
				&effective,
			)?;
		}
	}

	Ok(())
}

fn validate_prerelease_configuration_at(
	section: &str,
	prerelease: &PrereleaseConfiguration,
) -> MonochangeResult<()> {
	if prerelease.channel.trim().is_empty() {
		return Err(MonochangeError::Config(format!(
			"{section}.channel must not be empty"
		)));
	}

	Version::parse(&format!("0.0.0-{}.0", prerelease.channel)).map_err(|error| {
		MonochangeError::Config(format!(
			"{section}.channel must be a valid SemVer prerelease identifier: {error}"
		))
	})?;

	if prerelease
		.branches
		.iter()
		.any(|branch| branch.trim().is_empty())
	{
		return Err(MonochangeError::Config(format!(
			"{section}.branches must not contain empty branch patterns"
		)));
	}

	match (prerelease.base, prerelease.base_version.as_ref()) {
		(PrereleaseBase::Fixed, None) => {
			Err(MonochangeError::Config(format!(
				"{section}.base_version is required when base is `fixed`"
			)))
		}

		(PrereleaseBase::Fixed, Some(version))
			if !version.pre.is_empty() || !version.build.is_empty() =>
		{
			Err(MonochangeError::Config(format!(
				"{section}.base_version must be a stable SemVer version without prerelease or build metadata"
			)))
		}

		(PrereleaseBase::Planned | PrereleaseBase::CurrentStable, Some(_)) => {
			Err(MonochangeError::Config(format!(
				"{section}.base_version is only valid when base is `fixed`"
			)))
		}
		_ => Ok(()),
	}
}

fn validate_changeset_lint_settings(
	settings: &ChangesetLintSettings,
	changelog: &ChangelogSettings,
) -> MonochangeResult<()> {
	if let Some(level) = settings.summary.heading_level
		&& !(1..=6).contains(&level)
	{
		return Err(MonochangeError::Config(
			"[lints.rules].changesets/summary.heading_level must be between 1 and 6".to_string(),
		));
	}

	if let (Some(min_length), Some(max_length)) =
		(settings.summary.min_length, settings.summary.max_length)
		&& min_length > max_length
	{
		return Err(MonochangeError::Config(
			"[lints.rules].changesets/summary.min_length must not exceed max_length".to_string(),
		));
	}
	if let (Some(min_length), Some(max_heading_length)) = (
		settings.summary.min_length,
		settings.summary.max_heading_length,
	) && min_length > max_heading_length
	{
		return Err(MonochangeError::Config(
			"[lints.rules].changesets/summary.min_length must not exceed max_heading_length"
				.to_string(),
		));
	}

	for (bump, scoped) in &settings.bump {
		validate_changeset_scoped_lint_settings(
			scoped,
			&format!("[lints.rules].changesets/bump/{bump}"),
		)?;
	}

	for (change_type, scoped) in &settings.types {
		if !changelog
			.types
			.keys()
			.any(|configured| configured.eq_ignore_ascii_case(change_type))
		{
			return Err(MonochangeError::Config(format!(
				"[lints.rules].changesets/types/{change_type} references an unknown changeset type"
			)));
		}
		validate_changeset_scoped_lint_settings(
			scoped,
			&format!("[lints.rules].changesets/types/{change_type}"),
		)?;
	}

	Ok(())
}

fn validate_changeset_scoped_lint_settings(
	settings: &ChangesetScopedLintSettings,
	path: &str,
) -> MonochangeResult<()> {
	if let (Some(min_body_chars), Some(max_body_chars)) =
		(settings.min_body_chars, settings.max_body_chars)
		&& min_body_chars > max_body_chars
	{
		return Err(MonochangeError::Config(format!(
			"{path}.min_body_chars must not exceed max_body_chars"
		)));
	}

	if settings
		.required_sections
		.iter()
		.any(|section| section.trim().is_empty())
	{
		return Err(MonochangeError::Config(format!(
			"{path}.required_sections must not include empty values"
		)));
	}

	if settings
		.forbidden_headings
		.iter()
		.any(|heading| heading.trim().is_empty())
	{
		return Err(MonochangeError::Config(format!(
			"{path}.forbidden_headings must not include empty values"
		)));
	}
	Ok(())
}

#[allow(clippy::match_same_arms)]
fn validate_format_versioned_file(
	config_contents: &str,
	versioned_file: &VersionedFileDefinition,
	owner_kind: &str,
	owner_id: &str,
) -> MonochangeResult<()> {
	if versioned_file.ecosystem_type.is_some() {
		return Err(config_diagnostic(
			config_contents,
			format!("{owner_kind} `{owner_id}` format versioned_files cannot also set `type`"),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"format versioned_files cannot set `type`",
			)],
			Some("remove `type` when using `format`; format versioned_files update explicit fields without ecosystem-specific parsing".to_string()),
		));
	}

	if versioned_file.regex.is_some() {
		return Err(config_diagnostic(
			config_contents,
			format!("{owner_kind} `{owner_id}` format versioned_files cannot also set `regex`"),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"format versioned_files cannot set `regex`",
			)],
			Some("choose either `format` with explicit `fields`, or `regex` with a named version capture".to_string()),
		));
	}

	let Some(fields) = versioned_file.fields.as_ref() else {
		return Err(config_diagnostic(
			config_contents,
			format!("{owner_kind} `{owner_id}` format versioned_files must set `fields`"),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"format versioned_files must set `fields`",
			)],
			Some("add at least one explicit field path, such as `fields = [\"release.version\"]` or `fields = [\"VERSION\"]` for env files".to_string()),
		));
	};

	if fields.is_empty() || fields.iter().any(|field| field.trim().is_empty()) {
		return Err(config_diagnostic(
			config_contents,
			format!("{owner_kind} `{owner_id}` format versioned_files fields must be non-empty"),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"format versioned_files fields must be non-empty",
			)],
			Some("remove empty field entries or replace them with explicit keys like `version` or `release.version`".to_string()),
		));
	}

	Ok(())
}

fn validate_regex_versioned_file(
	config_contents: &str,
	versioned_file: &VersionedFileDefinition,
	owner_kind: &str,
	owner_id: &str,
	regex: &str,
) -> MonochangeResult<()> {
	if versioned_file.ecosystem_type.is_some() || versioned_file.format.is_some() {
		return Err(config_diagnostic(
			config_contents,
			format!("{owner_kind} `{owner_id}` regex versioned_files cannot also set `type` or `format`"),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"regex versioned_files cannot set `type` or `format`",
			)],
			Some("remove `type` and `format` when using `regex`; regex versioned_files operate on plain text files without ecosystem-specific parsing".to_string()),
		));
	}

	if versioned_file.prefix.is_some()
		|| versioned_file.fields.is_some()
		|| versioned_file.name.is_some()
	{
		return Err(config_diagnostic(
			config_contents,
			format!(
				"{owner_kind} `{owner_id}` regex versioned_files cannot also set `prefix`, `fields`, or `name`"
			),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"regex versioned_files cannot mix text and dependency settings",
			)],
			Some("remove `prefix`, `fields`, and `name` when using `regex`; those options only apply to ecosystem-aware manifest updates".to_string()),
		));
	}

	let compiled = Regex::new(regex).map_err(|error| {
		config_diagnostic(
			config_contents,
			format!("{owner_kind} `{owner_id}` regex versioned_files pattern `{regex}` is invalid"),
			vec![config_section_label(
				config_contents,
				owner_kind,
				owner_id,
				"invalid regex versioned_files pattern",
			)],
			Some(error.to_string()),
		)
	})?;

	if compiled.capture_names().any(|name| name == Some("version")) {
		return Ok(());
	}

	Err(config_diagnostic(
		config_contents,
		format!(
			"{owner_kind} `{owner_id}` regex versioned_files pattern `{regex}` must include a named `version` capture"
		),
		vec![config_section_label(
			config_contents,
			owner_kind,
			owner_id,
			"regex versioned_files must capture the version",
		)],
		Some(
			"use a named capture like `(?<version>\\d+\\.\\d+\\.\\d+)` so monochange knows which substring to replace"
				.to_string(),
		),
	))
}

fn validate_cli(cli: &[CliCommandDefinition]) -> MonochangeResult<()> {
	let mut seen_names = BTreeSet::new();

	for cli_command in cli {
		if !seen_names.insert(cli_command.name.clone()) {
			return Err(MonochangeError::Config(format!(
				"duplicate CLI command `{}`",
				cli_command.name
			)));
		}

		if is_reserved_cli_command_name(&cli_command.name) {
			return Err(MonochangeError::Config(format!(
				"CLI command `{}` collides with a reserved built-in command",
				cli_command.name
			)));
		}

		if cli_command.steps.is_empty() {
			return Err(MonochangeError::Config(format!(
				"CLI command `{}` must define at least one step",
				cli_command.name
			)));
		}

		let mut seen_inputs = BTreeSet::new();

		for input in &cli_command.inputs {
			if input.name.trim().is_empty() {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` has an input with an empty name",
					cli_command.name
				)));
			}

			if !seen_inputs.insert(input.name.clone()) {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` defines duplicate input `{}`",
					cli_command.name, input.name
				)));
			}

			if matches!(input.name.as_str(), "help" | "dry-run") {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` input `{}` collides with an implicit command flag",
					cli_command.name, input.name
				)));
			}

			if matches!(input.kind, CliInputKind::Choice) && input.choices.is_empty() {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` input `{}` must define at least one choice",
					cli_command.name, input.name
				)));
			}

			if let Some(default) = &input.default {
				validate_cli_input_default(cli_command, input, default)?;
			}
		}

		let mut seen_step_ids: BTreeSet<String> = BTreeSet::new();
		let mut seen_step_names: BTreeSet<String> = BTreeSet::new();

		for step in &cli_command.steps {
			if let Some(condition) = step.when()
				&& condition.trim().is_empty()
			{
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` step `{}` has an empty `when` condition",
					cli_command.name,
					step.kind_name()
				)));
			}

			if let Some(name) = step.name() {
				let trimmed = name.trim();

				if trimmed.is_empty() {
					return Err(MonochangeError::Config(format!(
						"CLI command `{}` step `{}` has an empty `name`",
						cli_command.name,
						step.kind_name()
					)));
				}

				if !seen_step_names.insert(trimmed.to_string()) {
					return Err(MonochangeError::Config(format!(
						"CLI command `{}` has duplicate step name `{trimmed}`",
						cli_command.name
					)));
				}
			}

			for input_name in step.inputs().keys() {
				if input_name.trim().is_empty() {
					return Err(MonochangeError::Config(format!(
						"CLI command `{}` step `{}` has an input override with an empty name",
						cli_command.name,
						step.kind_name()
					)));
				}
			}

			if let CliStepDefinition::Command {
				command,
				dry_run_command,
				id,
				..
			} = step
			{
				validate_command_step_definition(
					cli_command,
					command,
					dry_run_command.as_deref(),
					id.as_deref(),
					&mut seen_step_ids,
				)?;
			}
		}
	}

	Ok(())
}

fn validate_cli_runtime_requirements(
	cli: &[CliCommandDefinition],
	changesets: &ChangesetSettings,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<()> {
	for cli_command in cli {
		if cli_command
			.steps
			.iter()
			.any(|step| matches!(step, CliStepDefinition::PublishRelease { .. }))
		{
			let source = source.ok_or_else(|| {
				MonochangeError::Config(format!(
					"CLI command `{}` uses `PublishRelease` but `[source]` is not configured",
					cli_command.name
				))
			})?;

			if !source.releases.enabled {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` uses `PublishRelease` but `[source.releases].enabled` is false",
					cli_command.name
				)));
			}
		}

		if cli_command
			.steps
			.iter()
			.any(|step| matches!(step, CliStepDefinition::OpenReleaseRequest { .. }))
		{
			let source = source.ok_or_else(|| {
				MonochangeError::Config(format!(
					"CLI command `{}` uses `OpenReleaseRequest` but `[source]` is not configured",
					cli_command.name
				))
			})?;

			if !source.pull_requests.enabled {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` uses `OpenReleaseRequest` but `[source.pull_requests].enabled` is false",
					cli_command.name
				)));
			}
		}

		if cli_command
			.steps
			.iter()
			.any(|step| matches!(step, CliStepDefinition::OpenSyncRequest { .. }))
		{
			let source = source.ok_or_else(|| {
				MonochangeError::Config(format!(
					"CLI command `{}` uses `OpenSyncRequest` but `[source]` is not configured",
					cli_command.name
				))
			})?;

			if !source.pull_requests.enabled {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` uses `OpenSyncRequest` but `[source.pull_requests].enabled` is false",
					cli_command.name
				)));
			}
		}

		if cli_command
			.steps
			.iter()
			.any(|step| matches!(step, CliStepDefinition::CommentReleasedIssues { .. }))
		{
			let source = source.ok_or_else(|| {
				MonochangeError::Config(format!(
					"CLI command `{}` uses `CommentReleasedIssues` but `[source]` is not configured",
					cli_command.name
				))
			})?;

			if !source_capabilities(source.provider).released_issue_comments {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` uses `CommentReleasedIssues` but `[source].provider = \"{}\"` does not support released-issue comments",
					cli_command.name, source.provider
				)));
			}
		}

		for step in &cli_command.steps {
			validate_step_input_overrides(cli_command, step)?;

			if let CliStepDefinition::AffectedPackages { inputs, .. } = step {
				validate_affected_packages_step_enabled(cli_command, changesets.affected.enabled)?;

				let has_changed_paths = inputs.contains_key("changed_paths");
				let has_from = inputs.contains_key("from");

				if !has_changed_paths && !has_from {
					return Err(MonochangeError::Config(format!(
						"CLI command `{}` uses `AffectedPackages` but declares neither a `changed_paths` nor a `from` input and does not override either on the step",
						cli_command.name
					)));
				}

				validate_step_override_kind(
					cli_command,
					step,
					"changed_paths",
					inputs.get("changed_paths"),
					false,
				)?;
				validate_step_override_kind(cli_command, step, "from", inputs.get("from"), false)?;
				validate_step_override_kind(
					cli_command,
					step,
					"label",
					inputs.get("label"),
					false,
				)?;
				validate_step_override_kind(
					cli_command,
					step,
					"verify",
					inputs.get("verify"),
					true,
				)?;
			}
		}
	}

	Ok(())
}

fn cli_command_input<'a>(
	cli_command: &'a CliCommandDefinition,
	name: &str,
) -> Option<&'a CliInputDefinition> {
	cli_command.inputs.iter().find(|input| input.name == name)
}

fn validate_step_override_kind(
	cli_command: &CliCommandDefinition,
	step: &CliStepDefinition,
	input_name: &str,
	value: Option<&CliStepInputValue>,
	expect_boolean: bool,
) -> MonochangeResult<()> {
	let Some(value) = value else {
		return Ok(());
	};
	let valid = matches!(value, CliStepInputValue::Inherited)
		|| if expect_boolean {
			matches!(
				value,
				CliStepInputValue::Boolean(_) | CliStepInputValue::String(_)
			)
		} else {
			matches!(
				value,
				CliStepInputValue::String(_) | CliStepInputValue::List(_)
			)
		};

	if valid {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"CLI command `{}` step `{}` override `{}` must use a {} value",
		cli_command.name,
		step.kind_name(),
		input_name,
		if expect_boolean {
			"boolean or string template"
		} else {
			"string or string_list value"
		}
	)))
}

fn cli_input_kind_matches_step_input(actual: CliInputKind, expected: CliInputKind) -> bool {
	match expected {
		CliInputKind::Boolean => matches!(actual, CliInputKind::Boolean),
		CliInputKind::StringList => matches!(actual, CliInputKind::StringList),
		CliInputKind::String | CliInputKind::Path | CliInputKind::Choice => {
			actual == CliInputKind::String
				|| actual == CliInputKind::Path
				|| actual == CliInputKind::Choice
		}
	}
}

/// Validate that every input override key on a step is recognised and that
/// its value type matches the expected [`CliInputKind`].
fn validate_step_input_overrides(
	cli_command: &CliCommandDefinition,
	step: &CliStepDefinition,
) -> MonochangeResult<()> {
	let overrides = step.inputs();

	if overrides.is_empty() {
		return Ok(());
	}

	let valid_names = step.valid_input_names();

	for (name, value) in overrides {
		let command_input = cli_command_input(cli_command, name);

		// Reject names that are neither real step inputs nor command inputs used by
		// `when` conditions/templates. `Command` steps still accept any input name.
		if let Some(names) = valid_names
			&& !names.contains(&name.as_str())
			&& command_input.is_none()
		{
			let available = if names.is_empty() {
				let command_inputs = cli_command
					.inputs
					.iter()
					.map(|input| input.name.as_str())
					.collect::<Vec<_>>();

				if command_inputs.is_empty() {
					"this step accepts no inputs".to_string()
				} else {
					format!("valid inputs: {}", command_inputs.join(", "))
				}
			} else {
				format!("valid inputs: {}", names.join(", "))
			};
			return Err(MonochangeError::Config(format!(
				"CLI command `{}` step `{}` has unknown input override `{}`; {}",
				cli_command.name,
				step.kind_name(),
				name,
				available,
			)));
		}

		// Validate inherited command inputs and literal override types against the step schema.
		if matches!(value, CliStepInputValue::Inherited) {
			let Some(command_input) = command_input else {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` step `{}` inherits input `{}` but the command does not declare it",
					cli_command.name,
					step.kind_name(),
					name,
				)));
			};

			if let Some(expected_kind) = step.expected_input_kind(name)
				&& !cli_input_kind_matches_step_input(command_input.kind, expected_kind)
			{
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` step `{}` inherits input `{}` with incompatible type `{:?}`; expected `{:?}`",
					cli_command.name,
					step.kind_name(),
					name,
					command_input.kind,
					expected_kind,
				)));
			}
			continue;
		}

		if let Some(expected_kind) = step.expected_input_kind(name) {
			let type_ok = match expected_kind {
				CliInputKind::Boolean => {
					matches!(
						value,
						CliStepInputValue::Boolean(_) | CliStepInputValue::String(_)
					)
				}
				CliInputKind::StringList => {
					matches!(
						value,
						CliStepInputValue::String(_) | CliStepInputValue::List(_)
					)
				}
				CliInputKind::String | CliInputKind::Path | CliInputKind::Choice => {
					matches!(value, CliStepInputValue::String(_))
				}
			};

			if !type_ok {
				return Err(MonochangeError::Config(format!(
					"CLI command `{}` step `{}` override `{}` must use a {} value",
					cli_command.name,
					step.kind_name(),
					name,
					match expected_kind {
						CliInputKind::Boolean => "boolean or string template",
						CliInputKind::StringList => "string or string_list",
						CliInputKind::String | CliInputKind::Path | CliInputKind::Choice =>
							"string",
					}
				)));
			}
		}
	}

	Ok(())
}

#[allow(clippy::needless_pass_by_value)]
fn config_diagnostic(
	config_contents: &str,
	message: String,
	labels: Vec<LabeledSpan>,
	help: Option<String>,
) -> MonochangeError {
	MonochangeError::Diagnostic(render_source_diagnostic(
		CONFIG_FILE,
		config_contents,
		&message,
		&labels,
		help.as_deref(),
	))
}

fn config_section_label(
	config_contents: &str,
	kind: &str,
	id: &str,
	label: &'static str,
) -> LabeledSpan {
	let span = find_section_header_range(config_contents, kind, id).unwrap_or(0..0);
	LabeledSpan::new_with_span(Some(label.to_string()), range_to_span(span))
}

fn config_field_label(
	config_contents: &str,
	kind: &str,
	id: &str,
	field: &str,
	label: &'static str,
) -> LabeledSpan {
	let span = find_section_field_range(config_contents, kind, id, field)
		.or_else(|| find_section_header_range(config_contents, kind, id))
		.unwrap_or(0..0);
	LabeledSpan::new_with_span(Some(label.to_string()), range_to_span(span))
}

fn config_group_member_label(
	config_contents: &str,
	group_id: &str,
	member_id: &str,
	label: &'static str,
) -> LabeledSpan {
	let span = find_group_member_range(config_contents, group_id, member_id)
		.or_else(|| find_section_header_range(config_contents, "group", group_id))
		.unwrap_or(0..0);
	LabeledSpan::new_with_span(Some(label.to_string()), range_to_span(span))
}

fn config_dependency_label(
	config_contents: &str,
	owner_kind: &str,
	owner_id: &str,
	dependency: &str,
	label: &'static str,
) -> LabeledSpan {
	let span = find_dependency_range(config_contents, owner_kind, owner_id, dependency)
		.or_else(|| find_section_header_range(config_contents, owner_kind, owner_id))
		.unwrap_or(0..0);
	LabeledSpan::new_with_span(Some(label.to_string()), range_to_span(span))
}

fn config_primary_label(config_contents: &str, owner_id: &str) -> LabeledSpan {
	let span = find_section_field_range(config_contents, "package", owner_id, "version_format")
		.or_else(|| find_section_field_range(config_contents, "group", owner_id, "version_format"))
		.or_else(|| find_section_header_range(config_contents, "package", owner_id))
		.or_else(|| find_section_header_range(config_contents, "group", owner_id))
		.unwrap_or(0..0);
	LabeledSpan::new_with_span(
		Some("primary release identity".to_string()),
		range_to_span(span),
	)
}

fn validate_release_owner_version_format(
	config_contents: &str,
	rendered_tags: &mut BTreeMap<String, String>,
	section: &str,
	owner_id: &str,
	ecosystem: &str,
	version_format: &VersionFormat,
) -> MonochangeResult<()> {
	let rendered_tag = version_format
		.render_tag(owner_id, "0.0.0", ecosystem)
		.map_err(|error| {
			config_diagnostic(
				config_contents,
				format!("invalid version_format for `{owner_id}`: {}", error.render()),
				vec![config_field_label(
					config_contents,
					section,
					owner_id,
					"version_format",
					"invalid version_format",
				)],
				Some(
					"use `primary`, `namespaced`, or a custom tag template with `{{ version }}` and only valid Git tag characters"
						.to_string(),
				),
			)
		})?;

	if let Some(existing_owner) = rendered_tags.insert(rendered_tag.clone(), owner_id.to_string()) {
		return Err(config_diagnostic(
			config_contents,
			format!(
				"version_format for `{owner_id}` renders the same sample tag `{rendered_tag}` as `{existing_owner}`"
			),
			vec![
				config_primary_label(config_contents, &existing_owner),
				config_field_label(
					config_contents,
					section,
					owner_id,
					"version_format",
					"colliding version_format",
				),
			],
			Some(
				"include `{{ name }}` in custom version formats shared by multiple release owners so generated tags stay unique"
					.to_string(),
			),
		));
	}

	Ok(())
}

fn assign_primary_release_owner(
	config_contents: &str,
	primary_owner: &mut Option<String>,
	owner_id: &str,
) -> MonochangeResult<()> {
	if let Some(existing_owner) = primary_owner {
		return Err(config_diagnostic(
			config_contents,
			format!("`version_format = \"primary\"` is already used by `{existing_owner}`"),
			vec![
				config_primary_label(config_contents, existing_owner),
				config_primary_label(config_contents, owner_id),
			],
			Some(
				"choose a single package or group as the primary outward release identity"
					.to_string(),
			),
		));
	}

	*primary_owner = Some(owner_id.to_string());

	Ok(())
}

/// Validate floating-tag alias templates for a release owner.
fn validate_floating_tag_templates(
	config_contents: &str,
	owner_kind: &str,
	owner_id: &str,
	floating_tags: &[FloatingTagFormat],
) -> MonochangeResult<()> {
	for floating_tag in floating_tags {
		if let Err(error) = monochange_core::validate_floating_tag_template_variables(
			&floating_tag.0,
			"floating tag template",
		) {
			return Err(config_diagnostic(
				config_contents,
				format!(
					"{owner_kind} `{owner_id}` has an invalid `floating_tags` entry: {error}"
				),
				vec![config_section_label(
					config_contents,
					owner_kind,
					owner_id,
					"floating tag template",
				)],
				Some(
					"supported variables are `{{{{ major }}}}`, `{{{{ minor }}}}`, `{{{{ patch }}}}`, `{{{{ version }}}}`, `{{{{ name }}}}`, and `{{{{ ecosystem }}}}`"
						.to_string(),
				),
			));
		}
	}

	Ok(())
}

/// Render a TOML syntax error the way semantic config errors render: a
/// source snippet with a caret at the span the parser reported, instead of a
/// flat message that leaves the offending line to guesswork.
fn toml_syntax_diagnostic(path: &Path, contents: &str, error: &toml::de::Error) -> MonochangeError {
	let span = error.span().unwrap_or(0..0);
	let label = Some(error.message().to_string());

	MonochangeError::Diagnostic(render_source_diagnostic(
		&path.display().to_string(),
		contents,
		&format!("failed to parse {}", path.display()),
		&[LabeledSpan::new(
			label,
			span.start,
			span.end.saturating_sub(span.start),
		)],
		None,
	))
}

fn render_source_diagnostic(
	source_name: &str,
	source_contents: &str,
	message: &str,
	labels: &[LabeledSpan],
	help: Option<&str>,
) -> String {
	let sorted_labels = sort_labels_by_location(labels);
	let primary = sorted_labels.first().map_or(0, LabeledSpan::offset);
	let (line_number, column_number) = line_and_column_for_offset(source_contents, primary);
	let mut lines = vec![
		format!("error: {message}"),
		format!("  --> {source_name}:{line_number}:{column_number}"),
	];

	let snippets = render_source_snippets(source_name, source_contents, &sorted_labels);

	if !snippets.is_empty() {
		lines.push(String::new());
		lines.extend(snippets);
	}

	if let Some(help) = help {
		lines.push(String::new());
		lines.push(format!("  = help: {help}"));
	}

	for note in render_diagnostic_notes(&sorted_labels) {
		lines.push(format!("  = note: {note}"));
	}

	lines.join("\n")
}

fn sort_labels_by_location(labels: &[LabeledSpan]) -> Vec<LabeledSpan> {
	let Some((first, rest)) = labels.split_first() else {
		return Vec::new();
	};
	let mut sorted = vec![first.clone()];
	let mut remaining = rest.to_vec();
	remaining.sort_by(|left, right| {
		(left.offset(), left.len(), left.label().unwrap_or("")).cmp(&(
			right.offset(),
			right.len(),
			right.label().unwrap_or(""),
		))
	});
	sorted.extend(remaining);
	sorted
}

fn render_source_snippets(
	source_name: &str,
	source_contents: &str,
	labels: &[LabeledSpan],
) -> Vec<String> {
	let mut snippets = Vec::new();

	for (index, label) in labels.iter().enumerate() {
		if index > 0 {
			snippets.push(String::new());
		}

		snippets.extend(render_source_snippet(
			source_name,
			source_contents,
			label,
			index == 0,
		));
	}

	snippets
}

fn render_source_snippet(
	source_name: &str,
	source_contents: &str,
	label: &LabeledSpan,
	is_primary: bool,
) -> Vec<String> {
	let line_index = line_index_for_offset(source_contents, label.offset());
	let line = source_contents.lines().nth(line_index).unwrap_or_default();
	let (_, column_number) = line_and_column_for_offset(source_contents, label.offset());
	let line_number = line_index + 1;
	let gutter_width = line_number.to_string().len();
	let caret_width = label.len().max(1);
	let caret_padding = column_number.saturating_sub(1);
	let label_text = label.label().unwrap_or("here");
	let mut lines = Vec::new();

	if !is_primary {
		lines.push(format!("  ::: {source_name}:{line_number}:{column_number}"));
	}

	lines.push(format!(
		"{space:>width$} |",
		space = "",
		width = gutter_width
	));
	lines.push(format!("{line_number:>gutter_width$} | {line}"));
	lines.push(format!(
		"{space:>width$} | {padding}{carets} {label_text}",
		space = "",
		width = gutter_width,
		padding = " ".repeat(caret_padding),
		carets = "^".repeat(caret_width),
		label_text = label_text,
	));
	lines
}

fn render_diagnostic_notes(labels: &[LabeledSpan]) -> Vec<&'static str> {
	if labels.len() > 1 {
		vec![
			"the first snippet marks the primary failure location",
			"additional snippets show related locations referenced by this error",
		]
	} else {
		Vec::new()
	}
}

fn line_index_for_offset(source_contents: &str, offset: usize) -> usize {
	let safe_offset = offset.min(source_contents.len());
	source_contents[..safe_offset]
		.bytes()
		.filter(|byte| *byte == b'\n')
		.count()
}

fn line_and_column_for_offset(source_contents: &str, offset: usize) -> (usize, usize) {
	let line_index = line_index_for_offset(source_contents, offset);
	let line_start = source_contents[..offset.min(source_contents.len())]
		.rfind('\n')
		.map_or(0, |index| index + 1);
	(
		line_index + 1,
		offset.min(source_contents.len()) - line_start + 1,
	)
}

fn frontmatter_span_for_line_column(
	source_contents: &str,
	line_number: usize,
	column_number: usize,
) -> Range<usize> {
	let mut line_start = 0usize;

	for (current_line, line) in (1usize..).zip(source_contents.split_inclusive('\n')) {
		let line_end = line_start + line.len();

		if current_line == line_number {
			let line_contents = line.strip_suffix('\n').unwrap_or(line);
			let offset = column_number.saturating_sub(1).min(line_contents.len());
			let start = line_start + offset;
			let end = start.saturating_add(1).min(source_contents.len());

			return start..end;
		}

		line_start = line_end;
	}

	let start = line_start.min(source_contents.len());
	start..start
}

fn range_to_span(range: Range<usize>) -> SourceSpan {
	(range.start, range.end.saturating_sub(range.start)).into()
}

fn find_section_header_range(config_contents: &str, kind: &str, id: &str) -> Option<Range<usize>> {
	section_patterns(kind, id).into_iter().find_map(|pattern| {
		config_contents
			.find(&pattern)
			.map(|start| start..start + pattern.len())
	})
}

fn find_section_field_range(
	config_contents: &str,
	kind: &str,
	id: &str,
	field: &str,
) -> Option<Range<usize>> {
	let section = find_section_range(config_contents, kind, id)?;
	let needle = format!("{field} =");
	config_contents[section.clone()]
		.find(&needle)
		.map(|offset| section.start + offset..section.start + offset + needle.len())
}

fn find_group_member_range(
	config_contents: &str,
	group_id: &str,
	member_id: &str,
) -> Option<Range<usize>> {
	let section = find_section_range(config_contents, "group", group_id)?;
	let needle = format!("\"{member_id}\"");
	config_contents[section.clone()]
		.find(&needle)
		.map(|offset| section.start + offset..section.start + offset + needle.len())
}

fn find_dependency_range(
	config_contents: &str,
	owner_kind: &str,
	owner_id: &str,
	dependency: &str,
) -> Option<Range<usize>> {
	let section = find_section_range(config_contents, owner_kind, owner_id)?;
	let needle = format!("dependency = \"{dependency}\"");
	config_contents[section.clone()]
		.find(&needle)
		.map(|offset| section.start + offset..section.start + offset + needle.len())
}

fn find_section_range(config_contents: &str, kind: &str, id: &str) -> Option<Range<usize>> {
	section_patterns(kind, id).into_iter().find_map(|pattern| {
		config_contents.find(&pattern).map(|start| {
			let rest = &config_contents[start + pattern.len()..];
			let end = rest.find("\n[").map_or(config_contents.len(), |offset| {
				start + pattern.len() + offset + 1
			});
			start..end
		})
	})
}

fn section_patterns(kind: &str, id: &str) -> [String; 2] {
	if id.is_empty() {
		return [format!("[{kind}]"), format!("[{kind}]")];
	}

	[format!("[{kind}.{id}]"), format!("[{kind}.\"{id}\"]")]
}

#[allow(clippy::needless_pass_by_value)]
fn changeset_diagnostic(
	contents: &str,
	changeset_path: &Path,
	message: String,
	labels: Vec<LabeledSpan>,
	help: Option<String>,
) -> MonochangeError {
	let source_name = changeset_path.display().to_string();
	MonochangeError::Diagnostic(render_source_diagnostic(
		&source_name,
		contents,
		&message,
		&labels,
		help.as_deref(),
	))
}

fn changeset_key_label(contents: &str, key: &str, label: &'static str) -> LabeledSpan {
	let span = find_changeset_key_range(contents, key).unwrap_or(0..0);
	LabeledSpan::new_with_span(Some(label.to_string()), range_to_span(span))
}

fn find_changeset_key_range(contents: &str, key: &str) -> Option<Range<usize>> {
	let frontmatter = extract_frontmatter(contents)?;
	let needle = format!("{key}:");
	frontmatter
		.1
		.find(&needle)
		.map(|offset| frontmatter.0.start + offset..frontmatter.0.start + offset + needle.len())
}

fn extract_frontmatter(contents: &str) -> Option<(Range<usize>, &str)> {
	let without_opening = contents.strip_prefix("---")?;
	let (frontmatter, _) = without_opening.split_once("\n---\n")?;
	let start = 4;
	Some((start..start + frontmatter.len(), frontmatter))
}

/// Resolve the effective bump propagation policy per discovered package.
///
/// Precedence is most-specific-first: the package's own declaration
/// overrides its owning group's, which overrides
/// `[defaults].bump_propagation`. Targets with no declaration anywhere are
/// absent from the map, so the legacy `[defaults].parent_bump` floor
/// applies.
#[must_use]
pub fn package_bump_propagations(
	configuration: &WorkspaceConfiguration,
	packages: &[PackageRecord],
) -> BTreeMap<String, BumpPropagation> {
	let mut propagations: BTreeMap<String, BumpPropagation> = BTreeMap::new();

	// Group layer: least specific declared layer applied first.
	for group in &configuration.groups {
		let Some(declared) = group.bump_propagation else {
			continue;
		};

		for member in &group.packages {
			let Some(member_definition) = configuration.package_by_id(member) else {
				continue;
			};
			for record in find_matching_package_indices_for_definition(
				packages,
				&configuration.root_path,
				member_definition,
			)
			.into_iter()
			.filter_map(|index| packages.get(index))
			{
				propagations.entry(record.id.clone()).or_insert(declared);
			}
		}
	}

	// Package layer: most specific declaration overrides the group.
	for definition in &configuration.packages {
		let Some(declared) = definition.bump_propagation else {
			continue;
		};
		for record in find_matching_package_indices_for_definition(
			packages,
			&configuration.root_path,
			definition,
		)
		.into_iter()
		.filter_map(|index| packages.get(index))
		{
			propagations.insert(record.id.clone(), declared);
		}
	}

	// Defaults layer: workspace-wide fallback for targets with no
	// declaration. Targets still missing from the map fall back to the
	// legacy `[defaults].parent_bump` floor in release planning.
	if let Some(declared) = configuration.defaults.bump_propagation {
		for record in packages {
			propagations.entry(record.id.clone()).or_insert(declared);
		}
	}

	propagations
}

pub fn apply_version_groups(
	packages: &mut [PackageRecord],
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<(Vec<VersionGroup>, Vec<String>)> {
	let mut warnings = Vec::new();
	let mut assigned = BTreeMap::<String, String>::new();
	let mut groups = Vec::new();
	let config_packages_by_id = configuration
		.packages
		.iter()
		.map(|package| (package.id.as_str(), package))
		.collect::<BTreeMap<_, _>>();

	let normalized_root = normalize_path(&configuration.root_path);
	let mut indices_by_eco_dir: HashMap<(Ecosystem, PathBuf), Vec<usize>> =
		HashMap::with_capacity(packages.len());
	let mut indices_by_manifest: HashMap<String, Vec<usize>> =
		HashMap::with_capacity(packages.len());
	let mut indices_by_dir: HashMap<String, Vec<usize>> = HashMap::with_capacity(packages.len());
	let mut indices_by_name: HashMap<String, Vec<usize>> = HashMap::with_capacity(packages.len());
	let mut indices_by_id: HashMap<String, Vec<usize>> = HashMap::with_capacity(packages.len());

	for (index, package) in packages.iter().enumerate() {
		let rel_manifest = package
			.manifest_path
			.strip_prefix(&normalized_root)
			.ok()
			.map(Path::to_path_buf)
			.or_else(|| relative_to_root(&normalized_root, &package.manifest_path));

		if let Some(rel_manifest) = &rel_manifest {
			if let Some(manifest_str) = rel_manifest.to_str() {
				indices_by_manifest
					.entry(manifest_str.to_string())
					.or_default()
					.push(index);
			}
			let rel_dir = rel_manifest.parent().unwrap_or_else(|| Path::new(""));
			let normalized_dir = if rel_dir.as_os_str().is_empty() {
				PathBuf::from(".")
			} else {
				rel_dir.to_path_buf()
			};
			indices_by_eco_dir
				.entry((package.ecosystem, normalized_dir))
				.or_default()
				.push(index);
			if let Some(dir_str) = rel_dir.to_str() {
				indices_by_dir
					.entry(dir_str.to_string())
					.or_default()
					.push(index);
			}
		}

		indices_by_name
			.entry(package.name.clone())
			.or_default()
			.push(index);
		indices_by_id
			.entry(package.id.clone())
			.or_default()
			.push(index);
	}

	let mut indices_by_config_id: HashMap<String, Vec<usize>> =
		HashMap::with_capacity(configuration.packages.len());

	for package_definition in &configuration.packages {
		let matching_indices = indices_for_definition(&indices_by_eco_dir, package_definition);
		for package_index in matching_indices {
			if let Some(package) = packages.get_mut(package_index) {
				package
					.metadata
					.insert("config_id".to_string(), package_definition.id.clone());
				indices_by_config_id
					.entry(package_definition.id.clone())
					.or_default()
					.push(package_index);
			}
		}
	}

	for group in &configuration.groups {
		let group_id = group.id.clone();
		let group_members = group.packages.clone();
		let mut members = Vec::new();
		let mut member_max_bumps = BTreeMap::new();
		let mut versions = BTreeSet::new();

		for member in &group_members {
			let matching_indices =
				if let Some(package_definition) = config_packages_by_id.get(member.as_str()) {
					indices_for_definition(&indices_by_eco_dir, package_definition)
				} else {
					let mut matched = BTreeSet::new();
					for map in [
						&indices_by_manifest,
						&indices_by_dir,
						&indices_by_name,
						&indices_by_id,
						&indices_by_config_id,
					] {
						if let Some(indices) = map.get(member.as_str()) {
							matched.extend(indices.iter().copied());
						}
					}
					matched.into_iter().collect()
				};

			if matching_indices.is_empty() {
				warnings.push(format!(
					"version group `{group_id}` member `{member}` did not match any discovered package"
				));
				continue;
			}

			for package_index in matching_indices {
				let package = packages.get_mut(package_index).ok_or_else(|| {
					MonochangeError::Config(format!(
						"matched package index `{package_index}` for version group `{group_id}` is invalid"
					))
				})?;

				if let Some(existing_group) = assigned.get(&package.id) {
					return Err(MonochangeError::Config(format!(
						"package `{}` belongs to conflicting version groups `{existing_group}` and `{group_id}`",
						package.id
					)));
				}

				assigned.insert(package.id.clone(), group_id.clone());
				package.version_group_id = Some(group_id.clone());

				if let Some(max_bump) = group.package_max_bumps.get(member) {
					member_max_bumps.insert(package.id.clone(), *max_bump);
				}

				members.push(package.id.clone());

				if let Some(version) = &package.current_version {
					versions.insert(version.to_string());
				}
			}
		}

		let mismatch_detected = versions.len() > 1;

		if mismatch_detected && configuration.defaults.warn_on_group_mismatch {
			warnings.push(format!(
				"version group `{group_id}` contains packages with mismatched versions"
			));
		}

		groups.push(VersionGroup {
			group_id: group_id.clone(),
			display_name: group_id,
			members,
			member_max_bumps,
			mismatch_detected,
		});
	}

	Ok((groups, warnings))
}

fn indices_for_definition(
	indices_by_eco_dir: &HashMap<(Ecosystem, PathBuf), Vec<usize>>,
	definition: &PackageDefinition,
) -> Vec<usize> {
	let Some(ecosystem) = ecosystem_for_package_type(definition.package_type) else {
		return Vec::new();
	};
	indices_by_eco_dir
		.get(&(ecosystem, definition.path.clone()))
		.cloned()
		.unwrap_or_default()
}

fn ecosystem_for_package_type(package_type: PackageType) -> Option<Ecosystem> {
	match package_type {
		PackageType::Cargo => Some(Ecosystem::Cargo),
		PackageType::Npm => Some(Ecosystem::Npm),
		PackageType::Deno => Some(Ecosystem::Deno),
		PackageType::Dart => Some(Ecosystem::Dart),
		PackageType::Python => Some(Ecosystem::Python),
		PackageType::Go => Some(Ecosystem::Go),
		PackageType::Swift => Some(Ecosystem::Swift),
		PackageType::CocoaPods => Some(Ecosystem::CocoaPods),
		PackageType::Gradle => Some(Ecosystem::Gradle),
		_ => None,
	}
}

fn find_matching_package_indices(
	packages: &[PackageRecord],
	root: &Path,
	member: &str,
) -> Vec<usize> {
	packages
		.iter()
		.enumerate()
		.filter_map(|(index, package)| {
			if package_matches_reference(package, root, member) {
				Some(index)
			} else {
				None
			}
		})
		.collect()
}

fn find_matching_package_indices_for_definition(
	packages: &[PackageRecord],
	root: &Path,
	definition: &PackageDefinition,
) -> Vec<usize> {
	packages
		.iter()
		.enumerate()
		.filter_map(|(index, package)| {
			if package_matches_definition(package, root, definition) {
				Some(index)
			} else {
				None
			}
		})
		.collect()
}

fn find_matching_package_ids(
	reference: &str,
	root: &Path,
	packages: &[PackageRecord],
) -> Vec<String> {
	let configured_ids: Vec<_> = packages
		.iter()
		.filter(|package| {
			package
				.metadata
				.get("config_id")
				.is_some_and(|config_id| config_id == reference)
		})
		.map(|package| package.id.clone())
		.collect();

	if !configured_ids.is_empty() {
		return configured_ids;
	}

	find_matching_package_indices(packages, root, reference)
		.into_iter()
		.filter_map(|index| packages.get(index).map(|package| package.id.clone()))
		.collect()
}

fn package_matches_reference(package: &PackageRecord, root: &Path, reference: &str) -> bool {
	let manifest_match = relative_to_root(root, &package.manifest_path)
		.and_then(|path| path.to_str().map(ToString::to_string))
		.is_some_and(|path| path == reference);
	let directory_match = package
		.manifest_path
		.parent()
		.and_then(|path| relative_to_root(root, path))
		.and_then(|path| path.to_str().map(ToString::to_string))
		.is_some_and(|path| path == reference);
	let name_match = package.name == reference;
	let id_match = package.id == reference;
	let config_id_match = package
		.metadata
		.get("config_id")
		.is_some_and(|config_id| config_id == reference);

	manifest_match || directory_match || name_match || id_match || config_id_match
}

fn package_matches_definition(
	package: &PackageRecord,
	root: &Path,
	definition: &PackageDefinition,
) -> bool {
	let Some(directory) = package.manifest_path.parent() else {
		return false;
	};
	let relative_directory = relative_to_root(root, directory);
	relative_directory_is(definition.path.as_path(), relative_directory.as_deref())
		&& ecosystem_matches_package_type(package.ecosystem, definition.package_type)
}

/// Compare a configured package path with a discovered package directory.
///
/// A manifest at the workspace root normalizes to an empty relative directory,
/// which is configured as `path = "."`.
fn relative_directory_is(definition_path: &Path, relative_directory: Option<&Path>) -> bool {
	match relative_directory {
		Some(directory) if directory.as_os_str().is_empty() => definition_path == Path::new("."),
		Some(directory) => directory == definition_path,
		None => false,
	}
}

fn ecosystem_matches_package_type(ecosystem: Ecosystem, package_type: PackageType) -> bool {
	matches!(
		(ecosystem, package_type),
		(Ecosystem::Cargo, PackageType::Cargo)
			| (Ecosystem::Npm, PackageType::Npm)
			| (Ecosystem::Deno, PackageType::Deno)
			| (Ecosystem::Dart, PackageType::Dart)
			| (Ecosystem::Python, PackageType::Python)
			| (Ecosystem::Go, PackageType::Go)
			| (Ecosystem::Swift, PackageType::Swift)
			| (Ecosystem::CocoaPods, PackageType::CocoaPods)
			| (Ecosystem::Gradle, PackageType::Gradle)
	)
}

#[must_use = "the validation result must be checked"]
/// Validate configured changesets and their targets for `root`.
/// Validate workspace configuration, loading the configuration from disk.
pub fn validate_workspace(root: &Path) -> MonochangeResult<()> {
	let configuration = load_workspace_configuration(root)?;
	validate_workspace_with_config(root, &configuration)
}

/// Validate workspace configuration using a pre-loaded configuration.
///
/// Use this when the configuration has already been loaded to avoid redundant I/O.
#[must_use = "the validation result must be checked"]
pub fn validate_workspace_with_config(
	root: &Path,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<()> {
	// patch-coverage:ignore-start -- stale prerelease state rejection is covered by config and CLI integration tests; the closing branch marker is compiler-generated.
	if !configuration.has_any_prerelease_enabled() {
		let prerelease_state_path = root.join(".monochange/prerelease-state.json");

		if prerelease_state_path.exists() {
			return Err(MonochangeError::Diagnostic(format!(
				"prerelease state exists at {} but prerelease mode is disabled; remove the state file or enable `[prerelease]`",
				prerelease_state_path.display()
			)));
		}
	}

	// patch-coverage:ignore-end
	let changeset_dir = root.join(".changeset");

	if !changeset_dir.exists() {
		return Ok(());
	}

	let changeset_paths = fs::read_dir(&changeset_dir)
		.map_err(|error| {
			MonochangeError::Io(format!(
				"failed to read {}: {error}",
				changeset_dir.display()
			))
		})?
		.filter_map(Result::ok)
		.map(|entry| entry.path())
		.filter(|path| path.extension().and_then(|value| value.to_str()) == Some("md"))
		.collect::<Vec<_>>();
	let mut errors = Vec::new();

	// Build the package/group target lookup once instead of rebuilding the same
	// sets for every changeset file.
	let package_ids = configuration
		.packages
		.iter()
		.map(|package| package.id.as_str())
		.collect::<BTreeSet<_>>();
	let group_members = configuration
		.groups
		.iter()
		.map(|group| {
			(
				group.id.as_str(),
				group
					.packages
					.iter()
					.map(String::as_str)
					.collect::<BTreeSet<_>>(),
			)
		})
		.collect::<BTreeMap<_, _>>();

	for changeset_path in changeset_paths {
		#[allow(clippy::needless_borrow)]
		if let Err(error) = validate_changeset_targets(
			&configuration,
			&changeset_path,
			&package_ids,
			&group_members,
		) {
			errors.push(error.render());
		}
	}

	if errors.is_empty() {
		Ok(())
	} else {
		Err(MonochangeError::Diagnostic(format!(
			"changeset target validation failed:\n{}",
			errors.join("\n\n")
		)))
	}
}

/// Validate that versioned file paths exist on disk, ecosystem-typed files
/// contain a readable version field, and regex patterns match actual file
/// content. Returns a list of non-fatal warnings (e.g. empty glob matches).
///
/// This is separate from the structural validation in
/// `validate_versioned_files()` because it performs file I/O and should only
/// run during the explicit `monochange validate` command, not on every config load.
#[must_use = "the validation result must be checked"]
/// Validate versioned-file paths and parsers against real files on disk.
/// Validate versioned-file paths and parsers against real files on disk, loading the configuration from disk.
pub fn validate_versioned_files_content(
	root: &Path,
	ecosystems: &EcosystemRegistry,
) -> MonochangeResult<Vec<String>> {
	let configuration = load_workspace_configuration(root)?;
	validate_versioned_files_content_with_config(root, &configuration, ecosystems)
}

/// Validate versioned-file paths and parsers against real files on disk,
/// using a pre-loaded configuration.
///
/// Use this when the configuration has already been loaded to avoid redundant I/O.
#[must_use = "the validation result must be checked"]
pub fn validate_versioned_files_content_with_config(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	ecosystems: &EcosystemRegistry,
) -> MonochangeResult<Vec<String>> {
	let mut warnings = Vec::new();

	// Collect all (owner_kind, owner_id, definitions) triples.
	let mut sources: Vec<(&str, String, &[VersionedFileDefinition])> = Vec::new();

	for package in &configuration.packages {
		sources.push(("package", package.id.clone(), &package.versioned_files));
	}

	for group in &configuration.groups {
		sources.push(("group", group.id.clone(), &group.versioned_files));
	}

	let ecosystem_entries: &[(&str, &EcosystemSettings)] = &[
		("cargo", &configuration.cargo),
		("npm", &configuration.npm),
		("deno", &configuration.deno),
		("dart", &configuration.dart),
		("python", &configuration.python),
	];

	for &(eco_name, settings) in ecosystem_entries {
		if !settings.versioned_files.is_empty() {
			sources.push(("ecosystem", eco_name.to_string(), &settings.versioned_files));
		}
	}

	// Deduplicate glob versioned files across all sources.
	// Packages inherit ecosystem versioned_files (e.g. `**/*.pubspec.yaml`),
	// so the same glob pattern may appear 50+ times. Only validate it once.
	let mut seen_globs: Vec<String> = Vec::new();

	// Warn when one owner declares several entries for the same file: the
	// entries apply in declaration order, so a divergent later entry can
	// overwrite an earlier write. Different owners legitimately share files
	// (workspace lockfiles, shared manifests), so the check stays per owner
	// and exact duplicates are silent because the writer already collapses
	// them.
	let mut warned_owner_paths: Vec<(&str, &str)> = Vec::new();

	for (owner_kind, owner_id, definitions) in &sources {
		let mut seen_definitions: Vec<(&str, &VersionedFileDefinition)> = Vec::new();

		for definition in *definitions {
			if path_uses_glob(&definition.path) {
				continue;
			}

			if seen_definitions
				.iter()
				.any(|(path, previous)| *path == definition.path && **previous == *definition)
			{
				continue;
			}
			let path_already_declared = seen_definitions
				.iter()
				.any(|(path, _)| *path == definition.path);

			if path_already_declared
				&& !warned_owner_paths
					.iter()
					.any(|(owner, path)| *owner == owner_id.as_str() && *path == definition.path)
			{
				warned_owner_paths.push((owner_id, &definition.path));
				warnings.push(format!(
					"{owner_kind} `{owner_id}` declares multiple versioned file entries for `{}`; entries apply in declaration order, so a later entry can overwrite an earlier write — merge the fields into one entry or move each value to its own file",
					definition.path
				));
			}
			seen_definitions.push((&definition.path, definition));
		}
	}

	let mut errors = Vec::new();

	for (owner_kind, owner_id, definitions) in &sources {
		for definition in *definitions {
			if path_uses_glob(&definition.path) {
				if seen_globs.contains(&definition.path) {
					continue;
				}

				seen_globs.push(definition.path.clone());
			}
			if let Err(error) = validate_single_versioned_file_content(
				root,
				definition,
				owner_kind,
				owner_id,
				ecosystems,
				&mut warnings,
			) {
				errors.push(error.render());
			}
		}
	}

	if errors.is_empty() {
		Ok(warnings)
	} else {
		Err(MonochangeError::Diagnostic(format!(
			"versioned file validation failed:\n{}",
			errors.join("\n\n")
		)))
	}
}

fn validate_single_versioned_file_content(
	root: &Path,
	definition: &VersionedFileDefinition,
	owner_kind: &str,
	owner_id: &str,
	// patch-coverage:ignore-start -- the parameter line carries a zero-count llvm-cov region; every call below is exercised.
	ecosystems: &EcosystemRegistry,
	// patch-coverage:ignore-end
	warnings: &mut Vec<String>,
) -> MonochangeResult<()> {
	if path_uses_glob(&definition.path) {
		// Glob path: warn if zero files match.
		let matches = monochange_core::workspace_glob_files(root, &definition.path)?;

		if matches.is_empty() {
			warnings.push(format!(
				"{owner_kind} `{owner_id}` versioned file glob `{}` matches no files",
				definition.path
			));
		}

		// For globs we skip per-file content validation since the set of
		// matched files may change between validation and release time.
		return Ok(());
	}

	let full_path = root.join(&definition.path);

	if !full_path.exists() {
		return Err(MonochangeError::Config(format!(
			"{owner_kind} `{owner_id}` versioned file `{}` does not exist",
			definition.path
		)));
	}

	if let Some(regex_pattern) = &definition.regex {
		// Regex versioned file: verify pattern matches file content.
		let contents = fs::read_to_string(&full_path).map_err(|error| {
			MonochangeError::Io(format!("failed to read `{}`: {error}", definition.path))
		})?;
		let compiled = Regex::new(regex_pattern).map_err(|error| {
			MonochangeError::Config(format!(
				"{owner_kind} `{owner_id}` regex `{regex_pattern}` is invalid: {error}"
			))
		})?;

		if !compiled.is_match(&contents) {
			return Err(MonochangeError::Config(format!(
				"{owner_kind} `{owner_id}` versioned file `{}` regex `{regex_pattern}` does not match any content in the file",
				definition.path
			)));
		}

		return Ok(());
	}

	if let Some(ecosystem_type) = definition.ecosystem_type {
		// Ecosystem-typed versioned file: verify version field is readable.
		validate_ecosystem_version_readable(
			ecosystems,
			&full_path,
			&definition.path,
			ecosystem_type,
			definition.fields.as_deref(),
			owner_kind,
			owner_id,
		)?;
	}

	Ok(())
}

fn validate_ecosystem_version_readable(
	ecosystems: &EcosystemRegistry,
	full_path: &Path,
	display_path: &str,
	ecosystem_type: EcosystemType,
	fields: Option<&[String]>,
	owner_kind: &str,
	owner_id: &str,
) -> MonochangeResult<()> {
	if !path_is_supported_for_ecosystem(full_path, ecosystem_type) {
		return Err(MonochangeError::Config(format!(
			"{owner_kind} `{owner_id}` versioned file `{display_path}` is not supported for ecosystem `{ecosystem_type:?}`"
		)));
	}

	let validated =
		ecosystems.validate_versioned_file(full_path, display_path, ecosystem_type.into(), fields);
	validated.map_err(|error| {
		let detail = match &error {
			MonochangeError::Config(message) => message.clone(),
			// patch-coverage:ignore-start -- ecosystem validators report failures as `Config`; keep a safe fallback.
			other => other.to_string(),
			// patch-coverage:ignore-end
		};

		MonochangeError::Config(format!("{owner_kind} `{owner_id}` {detail}"))
	})
}

fn validate_changeset_targets(
	configuration: &WorkspaceConfiguration,
	changeset_path: &Path,
	package_ids: &BTreeSet<&str>,
	group_members: &BTreeMap<&str, BTreeSet<&str>>,
) -> MonochangeResult<()> {
	let contents = fs::read_to_string(changeset_path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read {}: {error}",
			changeset_path.display()
		))
	})?;
	let raw = if changeset_path.extension().and_then(|value| value.to_str()) == Some("md") {
		parse_markdown_change_file(&contents, changeset_path, configuration)?
	} else {
		return Ok(());
	};

	let mut errors = Vec::new();

	for change in &raw.changes {
		if !package_ids.contains(change.package.as_str())
			&& !group_members.contains_key(change.package.as_str())
		{
			errors.push(
				changeset_diagnostic(
					&contents,
					changeset_path,
					format!(
						"changeset `{}` references unknown package or group `{}`",
						changeset_path.display(),
						change.package,
					),
					vec![changeset_key_label(
						&contents,
						&change.package,
						"unknown package or group",
					)],
					Some("declare the package or group id in monochange.toml before referencing it in a changeset".to_string()),
				)
				.render(),
			);
		}
	}

	if errors.is_empty() {
		Ok(())
	} else {
		Err(MonochangeError::Diagnostic(errors.join("\n\n")))
	}
}

pub mod lints;

#[cfg(feature = "schema")]
pub mod schema {
	/// Generate the JSON Schema for `monochange.toml` workspace configuration.
	pub fn workspace_configuration() -> schemars::Schema {
		schemars::schema_for!(super::RawWorkspaceConfiguration)
	}
}

/// Generate the JSON Schema for `.monochange/overrides.toml` branch-level overrides.
#[cfg(feature = "schema")]
pub fn workspace_overrides_schema() -> schemars::Schema {
	schemars::schema_for!(RawWorkspaceOverridesConfiguration)
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
