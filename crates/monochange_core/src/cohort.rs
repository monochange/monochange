//! Release cohort domain types, identifier validation, record selection, and
//! cohort-keyed local cache paths.
//!
//! A release cohort is a named, disjoint set of release owners (packages and
//! groups) that plans, reviews, merges, tags, and publishes through its own
//! release pull request. Workspaces without `[cohort.*]` configuration place
//! every owner in the implicit `default` cohort so existing behavior stays
//! unchanged.

use std::borrow::Borrow;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;

use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use thiserror::Error;

use crate::CutBranchRetention;
use crate::CutPullRequestSettings;
use crate::CutSourceCommit;
use crate::CutTrigger;
use crate::ProviderMergeRequestSettings;
use crate::ProviderPullRequestBodyStyle;
use crate::ReleasePullRequestStrategy;
use crate::ReleaseRecord;
use crate::ReleaseRecordDiscovery;
use crate::ReleaseRecordError;
use crate::ReleaseRecordResult;
use crate::extract_release_record_block_json;
use crate::migrate_release_record_json_value;
use crate::render_release_record_block_value;

/// Identifier of the implicit default release cohort.
pub const DEFAULT_COHORT_ID: &str = "default";

/// Cohort identifiers that cannot be declared under `[cohort.<id>]`.
///
/// - `default` represents unassigned workspace owners and is configured via
///   `[source.pull_requests]`.
/// - `release` collides with the default rolling release branch segment.
/// - `all` is reserved for dry-run multi-cohort CLI selection (`--cohort all`).
pub const RESERVED_COHORT_IDS: &[&str] = &[DEFAULT_COHORT_ID, "release", "all"];

/// Workspace-relative directory for gitignored local cache artifacts.
pub const LOCAL_ARTIFACTS_DIR: &str = ".monochange/local";

/// Workspace-relative prerelease state file of the `default` cohort, which is
/// also the only state file of a workspace without `[cohort.*]`.
pub const PRERELEASE_STATE_PATH: &str = ".monochange/prerelease-state.json";

/// Workspace-relative directory holding one prerelease state file per named
/// cohort.
pub const COHORT_PRERELEASE_STATE_DIR: &str = ".monochange/prerelease-state";

/// Schema version written to every prerelease state file.
pub const PRERELEASE_STATE_SCHEMA_VERSION: u32 = 1;

/// Validation error returned when a cohort identifier is empty, reserved, or
/// violates the `^[a-z0-9]+(?:[-_][a-z0-9]+)*$` syntax rule.
#[derive(Debug, Clone, Eq, PartialEq, Error)]
#[non_exhaustive]
pub enum CohortIdError {
	/// The cohort identifier was empty.
	#[error("invalid cohort id `{id}`: cohort id must not be empty")]
	Empty {
		/// The rejected cohort identifier.
		id: String,
	},
	/// The cohort identifier was the reserved `default` cohort.
	#[error(
		"invalid cohort id `default`: `default` is reserved; leave packages unassigned instead of declaring `[cohort.default]` and configure it through `[source.pull_requests]`"
	)]
	ReservedDefault,
	/// The cohort identifier matched another reserved identifier (`release` or `all`).
	#[error("invalid cohort id `{id}`: `{id}` is reserved (reserved ids: default, release, all)")]
	Reserved {
		/// The rejected cohort identifier.
		id: String,
	},
	/// The cohort identifier violated `^[a-z0-9]+(?:[-_][a-z0-9]+)*$`.
	#[error(
		"invalid cohort id `{id}`: must match `^[a-z0-9]+(?:[-_][a-z0-9]+)*$` (lowercase ASCII letters and digits separated by single `-` or `_` characters)"
	)]
	InvalidFormat {
		/// The rejected cohort identifier.
		id: String,
	},
}

/// Return `true` when `id` is one of [`RESERVED_COHORT_IDS`].
#[must_use]
pub fn is_reserved_cohort_id(id: &str) -> bool {
	RESERVED_COHORT_IDS.contains(&id)
}

/// Validate a named release cohort identifier.
///
/// Valid identifiers match `^[a-z0-9]+(?:[-_][a-z0-9]+)*$` and exclude
/// [`RESERVED_COHORT_IDS`] (`default`, `release`, `all`).
///
/// # Errors
///
/// Returns [`CohortIdError::Empty`] if `id` is empty,
/// [`CohortIdError::ReservedDefault`] if `id` is `"default"`,
/// [`CohortIdError::Reserved`] if `id` is `"release"` or `"all"`, or
/// [`CohortIdError::InvalidFormat`] if `id` contains disallowed characters,
/// starts or ends with a separator, or contains consecutive separators.
pub fn validate_cohort_id(id: &str) -> Result<(), CohortIdError> {
	if id.is_empty() {
		return Err(CohortIdError::Empty { id: id.to_string() });
	}

	if id == DEFAULT_COHORT_ID {
		return Err(CohortIdError::ReservedDefault);
	}

	if is_reserved_cohort_id(id) {
		return Err(CohortIdError::Reserved { id: id.to_string() });
	}

	let mut prev_was_separator = true;

	for byte in id.bytes() {
		let is_alnum = byte.is_ascii_lowercase() || byte.is_ascii_digit();
		let is_separator = byte == b'-' || byte == b'_';

		if is_alnum {
			prev_was_separator = false;
			continue;
		}

		if is_separator && !prev_was_separator {
			prev_was_separator = true;
			continue;
		}

		return Err(CohortIdError::InvalidFormat { id: id.to_string() });
	}

	if prev_was_separator {
		return Err(CohortIdError::InvalidFormat { id: id.to_string() });
	}

	Ok(())
}

/// Policy controlling how dependency-graph bumps crossing from another cohort
/// into this cohort are handled during release planning.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum CrossCohortBumps {
	/// Update out-of-range dependency constraints and write a hand-off
	/// changeset so the consuming cohort releases independently on its next
	/// cycle.
	#[default]
	Handoff,
	/// Do not propagate bumps across the cohort boundary.
	Ignore,
	/// Fail planning whenever a bump would propagate across the cohort
	/// boundary.
	Error,
}

impl CrossCohortBumps {
	/// Return `true` when this policy is the default [`CrossCohortBumps::Handoff`].
	#[must_use]
	pub const fn is_default(&self) -> bool {
		matches!(self, Self::Handoff)
	}

	/// Return the canonical lowercase configuration string.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Handoff => "handoff",
			Self::Ignore => "ignore",
			Self::Error => "error",
		}
	}
}

impl fmt::Display for CrossCohortBumps {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// Per-cohort overrides layered onto `[source.pull_requests.cut]`.
///
/// Every field is optional so omitted keys inherit from
/// `[source.pull_requests.cut]` rather than resetting to built-in defaults,
/// while explicit `Some(...)` values (including `Some(false)` or explicit
/// default enum variants) override the inherited setting.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CohortCutPullRequestOverrides {
	/// Branch name template override for the frozen cut base branch.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub branch_template: Option<String>,
	/// Cut trigger override (`sticky` or `manual`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub trigger: Option<CutTrigger>,
	/// Cut source commit policy override (`latest_green` or `head`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub source_commit: Option<CutSourceCommit>,
	/// Pull request comment command override for refreshing an open cut PR.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub refresh_command: Option<String>,
	/// Status banner flag override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub status_banner: Option<bool>,
	/// Cut branch retention policy override (`delete` or `keep`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub retention: Option<CutBranchRetention>,
}

impl CohortCutPullRequestOverrides {
	/// Return `true` when no cut override field is set.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		*self == Self::default()
	}

	/// Layer these per-cohort cut overrides onto repository-wide
	/// `[source.pull_requests.cut]` settings.
	#[must_use]
	pub fn apply_to(&self, base: &CutPullRequestSettings) -> CutPullRequestSettings {
		CutPullRequestSettings {
			branch_template: self
				.branch_template
				.clone()
				.unwrap_or_else(|| base.branch_template.clone()),
			trigger: self.trigger.unwrap_or(base.trigger),
			source_commit: self.source_commit.unwrap_or(base.source_commit),
			refresh_command: self
				.refresh_command
				.clone()
				.unwrap_or_else(|| base.refresh_command.clone()),
			status_banner: self.status_banner.unwrap_or(base.status_banner),
			retention: self.retention.unwrap_or(base.retention),
		}
	}
}

/// Per-cohort overrides layered onto `[source.pull_requests]`.
///
/// Repository-wide settings (`enabled`, `base`, `branch_prefix`, and `sync`)
/// are intentionally excluded; omitted fields inherit from
/// `[source.pull_requests]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CohortPullRequestOverrides {
	/// Release pull request strategy override (`rolling` or `cut`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub strategy: Option<ReleasePullRequestStrategy>,
	/// Pull request title template override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
	/// Release commit subject template override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub commit_subject: Option<String>,
	/// Pull request label list override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub labels: Option<Vec<String>>,
	/// Provider auto-merge flag override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub auto_merge: Option<bool>,
	/// Verified commits flag override.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub verified_commits: Option<bool>,
	/// Pull request body style override (`full` or `summary`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub body_style: Option<ProviderPullRequestBodyStyle>,
	/// Maximum rendered pull request body length override in characters.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	#[cfg_attr(feature = "schema", schemars(range(min = 1)))]
	pub max_body_chars: Option<usize>,
	/// Frozen release cut settings overrides merged key-by-key onto
	/// `[source.pull_requests.cut]`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cut: Option<CohortCutPullRequestOverrides>,
}

impl CohortPullRequestOverrides {
	/// Return `true` when no override field is set.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.strategy.is_none()
			&& self.title.is_none()
			&& self.commit_subject.is_none()
			&& self.labels.is_none()
			&& self.auto_merge.is_none()
			&& self.verified_commits.is_none()
			&& self.body_style.is_none()
			&& self.max_body_chars.is_none()
			&& self
				.cut
				.as_ref()
				.is_none_or(CohortCutPullRequestOverrides::is_empty)
	}

	/// Layer these per-cohort overrides onto repository-wide
	/// `[source.pull_requests]` settings.
	///
	/// Omitted (`None`) fields inherit from `base`. Repository-wide settings
	/// (`enabled`, `base`, `branch_prefix`, and `sync`) are always preserved
	/// from `base`.
	#[must_use]
	pub fn apply_to(&self, base: &ProviderMergeRequestSettings) -> ProviderMergeRequestSettings {
		ProviderMergeRequestSettings {
			enabled: base.enabled,
			strategy: self.strategy.unwrap_or(base.strategy),
			branch_prefix: base.branch_prefix.clone(),
			base: base.base.clone(),
			title: self.title.clone().unwrap_or_else(|| base.title.clone()),
			commit_subject: self
				.commit_subject
				.clone()
				.or_else(|| base.commit_subject.clone()),
			labels: self.labels.clone().unwrap_or_else(|| base.labels.clone()),
			auto_merge: self.auto_merge.unwrap_or(base.auto_merge),
			verified_commits: self.verified_commits.unwrap_or(base.verified_commits),
			body_style: self.body_style.unwrap_or(base.body_style),
			max_body_chars: self.max_body_chars.or(base.max_body_chars),
			cut: self
				.cut
				.as_ref()
				.map_or_else(|| base.cut.clone(), |cut| cut.apply_to(&base.cut)),
			sync: base.sync.clone(),
		}
	}
}

/// Configuration for a named release cohort.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CohortDefinition {
	/// Validated cohort identifier (never a reserved id such as `"default"`).
	pub id: String,
	/// Non-empty list of package or group ids belonging to this cohort.
	pub members: Vec<String>,
	/// Optional override controlling whether GitHub marks this cohort's
	/// published release as `Latest`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub latest: Option<bool>,
	/// Policy controlling dependency-graph bumps crossing into this cohort.
	#[serde(default, skip_serializing_if = "CrossCohortBumps::is_default")]
	pub cross_cohort_bumps: CrossCohortBumps,
	/// Per-cohort overrides layered onto `[source.pull_requests]`.
	#[serde(default, skip_serializing_if = "CohortPullRequestOverrides::is_empty")]
	pub pull_requests: CohortPullRequestOverrides,
}

/// Validated named release cohort identifier.
///
/// Guarantees that the inner string satisfies [`validate_cohort_id`]
/// (`^[a-z0-9]+(?:[-_][a-z0-9]+)*$` and not one of [`RESERVED_COHORT_IDS`]),
/// making it impossible to construct a [`CohortSelector::Named`] or cohort-keyed
/// local cache path from an unchecked or path-traversal string.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize)]
#[serde(transparent)]
pub struct CohortId(String);

impl CohortId {
	/// Validate and construct a named cohort identifier.
	///
	/// # Errors
	///
	/// Returns [`CohortIdError`] if `id` is empty, reserved (including
	/// `"default"`), or fails format validation.
	pub fn new(id: impl Into<String>) -> Result<Self, CohortIdError> {
		let id = id.into();
		validate_cohort_id(&id)?;
		Ok(Self(id))
	}

	/// Return the validated identifier as a string slice.
	#[must_use]
	pub fn as_str(&self) -> &str {
		&self.0
	}
}

impl AsRef<str> for CohortId {
	fn as_ref(&self) -> &str {
		self.as_str()
	}
}

impl Borrow<str> for CohortId {
	fn borrow(&self) -> &str {
		self.as_str()
	}
}

impl fmt::Display for CohortId {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

impl TryFrom<String> for CohortId {
	type Error = CohortIdError;

	fn try_from(value: String) -> Result<Self, Self::Error> {
		Self::new(value)
	}
}

impl TryFrom<&str> for CohortId {
	type Error = CohortIdError;

	fn try_from(value: &str) -> Result<Self, Self::Error> {
		Self::new(value)
	}
}

impl FromStr for CohortId {
	type Err = CohortIdError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		Self::new(value)
	}
}

impl<'de> Deserialize<'de> for CohortId {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		let raw = String::deserialize(deserializer)?;
		Self::new(raw).map_err(serde::de::Error::custom)
	}
}

/// Additive cohort-aware wire representation of a durable release record.
///
/// Wraps the unchanged [`ReleaseRecord`] with `#[serde(flatten)]` so existing
/// Rust callers constructing `ReleaseRecord` struct literals remain
/// source-compatible while cohort-aware producers, consumers, and the v0.13
/// `release-record.schema.json` contract carry the optional top-level `cohort`
/// and `handoff_changesets` JSON fields.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CohortReleaseRecord {
	/// Base durable release record fields, flattened at the top level on the wire.
	#[serde(flatten)]
	pub record: ReleaseRecord,
	/// Named release cohort that produced this record, omitted for the `default` cohort.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cohort: Option<String>,
	/// Generated hand-off changeset paths written for downstream cohorts during
	/// this release.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub handoff_changesets: Vec<String>,
}

impl CohortReleaseRecord {
	/// Wrap a base [`ReleaseRecord`] for the implicit `default` cohort with no
	/// hand-off changesets.
	#[must_use]
	pub const fn new(record: ReleaseRecord) -> Self {
		Self {
			record,
			cohort: None,
			handoff_changesets: Vec::new(),
		}
	}

	/// Extract the base [`ReleaseRecord`], discarding cohort metadata.
	#[must_use]
	pub fn into_record(self) -> ReleaseRecord {
		self.record
	}
}

impl From<ReleaseRecord> for CohortReleaseRecord {
	fn from(record: ReleaseRecord) -> Self {
		Self::new(record)
	}
}

/// Result of discovering a cohort-aware durable release record from git history.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CohortReleaseRecordDiscovery {
	/// Input git ref or tag supplied by the caller.
	pub input_ref: String,
	/// Resolved commit SHA of `input_ref`.
	pub resolved_commit: String,
	/// Commit SHA containing the matched release record.
	pub record_commit: String,
	/// First-parent commit distance from `record_commit` to `resolved_commit`.
	pub distance: usize,
	/// Cohort-aware release record loaded from `record_commit`.
	pub record: CohortReleaseRecord,
}

impl CohortReleaseRecordDiscovery {
	/// Convert this cohort-aware discovery into the legacy
	/// [`ReleaseRecordDiscovery`] representation.
	#[must_use]
	pub fn into_legacy(self) -> ReleaseRecordDiscovery {
		ReleaseRecordDiscovery {
			input_ref: self.input_ref,
			resolved_commit: self.resolved_commit,
			record_commit: self.record_commit,
			distance: self.distance,
			record: self.record.into_record(),
		}
	}
}

impl From<CohortReleaseRecordDiscovery> for ReleaseRecordDiscovery {
	fn from(discovery: CohortReleaseRecordDiscovery) -> Self {
		discovery.into_legacy()
	}
}

/// Render a [`CohortReleaseRecord`] into the reserved commit-message block
/// format while preserving optional `cohort` and `handoff_changesets` fields.
///
/// # Errors
///
/// Returns [`ReleaseRecordError`] if `record.record.kind` or
/// `record.record.schema_version` is unsupported or serialization fails.
#[must_use = "the rendered record result must be checked"]
pub fn render_cohort_release_record_block(
	record: &CohortReleaseRecord,
) -> ReleaseRecordResult<String> {
	render_release_record_block_value(
		&record.record.kind,
		&record.record.schema_version,
		serde_json::to_value(record)?,
	)
}

/// Parse a [`CohortReleaseRecord`] from JSON text, migrating older schema
/// versions through [`monochange_schema`] and preserving `cohort` and
/// `handoff_changesets` metadata.
///
/// # Errors
///
/// Returns [`ReleaseRecordError`] if the JSON is malformed, its `kind` or
/// `schema_version` is unsupported, or schema migration fails.
#[must_use = "the parsed record result must be checked"]
pub fn parse_cohort_release_record_json(
	json_text: &str,
) -> ReleaseRecordResult<CohortReleaseRecord> {
	let current = migrate_release_record_json_value(json_text)?;
	serde_json::from_value(current).map_err(ReleaseRecordError::InvalidJson)
}

/// Parse a [`CohortReleaseRecord`] from a commit message containing the
/// reserved release-record block.
///
/// # Errors
///
/// Returns [`ReleaseRecordError`] if the block markers or JSON payload are
/// missing, duplicated, malformed, or use an unsupported schema version.
#[must_use = "the parsed record result must be checked"]
pub fn parse_cohort_release_record_block(
	commit_message: &str,
) -> ReleaseRecordResult<CohortReleaseRecord> {
	let json_text = extract_release_record_block_json(commit_message)?;
	parse_cohort_release_record_json(&json_text)
}

/// Selects which release cohort a discovery, versioning, or local-cache
/// operation applies to.
///
/// [`CohortSelector::Default`] matches release records without a `cohort`
/// field; [`CohortSelector::Named`] carries a validated [`CohortId`] and
/// matches records whose `cohort` equals its identifier.
#[derive(Debug, Clone, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum CohortSelector {
	/// The implicit `default` cohort (matches records where `cohort` is `None`).
	#[default]
	Default,
	/// A validated named cohort (matches records where `cohort` equals this id).
	Named(CohortId),
}

impl CohortSelector {
	/// Construct a selector for a validated named cohort.
	///
	/// # Errors
	///
	/// Returns [`CohortIdError`] if `id` is empty, reserved (including
	/// `"default"`), or fails format validation.
	pub fn named(id: impl Into<String>) -> Result<Self, CohortIdError> {
		Ok(Self::Named(CohortId::new(id)?))
	}

	/// Parse a cohort selector, accepting `"default"` as [`Self::Default`] and
	/// any valid named cohort id as [`Self::Named`].
	///
	/// # Errors
	///
	/// Returns [`CohortIdError`] if `id` is empty, reserved (`"release"` or
	/// `"all"`), or fails format validation.
	pub fn parse(id: &str) -> Result<Self, CohortIdError> {
		if id == DEFAULT_COHORT_ID {
			return Ok(Self::Default);
		}

		Self::named(id)
	}

	/// Return the named cohort identifier, or `None` for the default cohort.
	#[must_use]
	pub fn as_named(&self) -> Option<&str> {
		match self {
			Self::Default => None,
			Self::Named(id) => Some(id.as_str()),
		}
	}

	/// Return the cohort identifier string (`"default"` for [`Self::Default`]).
	#[must_use]
	pub fn id(&self) -> &str {
		self.as_named().unwrap_or(DEFAULT_COHORT_ID)
	}

	/// Return `true` when this selector targets the default cohort.
	#[must_use]
	pub const fn is_default(&self) -> bool {
		matches!(self, Self::Default)
	}

	/// Return the extra pull request label identifying a named cohort
	/// (`release:<cohort>`), or `None` for the default cohort.
	#[must_use]
	pub fn release_label(&self) -> Option<String> {
		self.as_named().map(|id| format!("release:{id}"))
	}

	/// Render a release pull request title or commit subject for this cohort.
	///
	/// `{{ cohort }}` renders as the cohort id. A named cohort whose template
	/// lacks the placeholder gets ` (<cohort>)` appended so its pull request
	/// stays distinguishable; the default cohort is never suffixed.
	#[must_use]
	pub fn render_release_subject(&self, template: &str) -> String {
		let rendered = render_cohort_template(template, self.id());

		match self.as_named() {
			Some(id) if rendered == template => format!("{} ({id})", template.trim_end()),
			_ => rendered,
		}
	}

	/// Resolve cohort-specific title, commit subject, and labels on top of
	/// already inherited `[source.pull_requests]` settings.
	///
	/// Call this only when the workspace declares release cohorts, after
	/// [`CohortPullRequestOverrides::apply_to`].
	#[must_use]
	pub fn resolve_pull_request_settings(
		&self,
		settings: &ProviderMergeRequestSettings,
	) -> ProviderMergeRequestSettings {
		let mut resolved = settings.clone();
		resolved.title = self.render_release_subject(&settings.title);
		resolved.commit_subject = settings
			.commit_subject
			.as_deref()
			.map(|subject| self.render_release_subject(subject));

		if let Some(label) = self.release_label()
			&& !resolved.labels.contains(&label)
		{
			resolved.labels.push(label);
		}

		resolved
	}

	/// Return `true` when a release record's `cohort` field matches this selector.
	#[must_use]
	pub fn matches_record_cohort(&self, record_cohort: Option<&str>) -> bool {
		self.as_named() == record_cohort
	}

	/// Return `true` when `record` belongs to the selected cohort.
	#[must_use]
	pub fn matches_record(&self, record: &CohortReleaseRecord) -> bool {
		self.matches_record_cohort(record.cohort.as_deref())
	}
}

impl fmt::Display for CohortSelector {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.id())
	}
}

/// Replace every `{{ cohort }}` placeholder (allowing any whitespace around
/// `cohort`) with `cohort_id`, leaving other placeholders such as
/// `{{ cut_id }}` and unclosed braces intact.
#[must_use]
pub fn render_cohort_template(template: &str, cohort_id: &str) -> String {
	let mut rendered = String::with_capacity(template.len() + cohort_id.len());
	let mut remaining = template;

	while let Some((before, after_open)) = remaining.split_once("{{") {
		rendered.push_str(before);

		let Some((inner, after_close)) = after_open.split_once("}}") else {
			rendered.push_str("{{");
			remaining = after_open;
			break;
		};

		if inner.trim() == "cohort" {
			rendered.push_str(cohort_id);
		} else {
			rendered.push_str("{{");
			rendered.push_str(inner);
			rendered.push_str("}}");
		}

		remaining = after_close;
	}

	rendered.push_str(remaining);
	rendered
}

/// Build the workspace-relative path for a local cache file under
/// `.monochange/local/`.
///
/// The default cohort keeps `file_name` unchanged (for example
/// `.monochange/local/release-manifest.json`). A named cohort inserts
/// `.<cohort>` before the file extension (for example
/// `.monochange/local/release-manifest.backend.json`), or appends `.<cohort>`
/// when `file_name` has no non-empty stem and extension.
#[must_use]
pub fn local_cache_relative_path(file_name: &str, cohort: &CohortSelector) -> PathBuf {
	let Some(id) = cohort.as_named() else {
		return Path::new(LOCAL_ARTIFACTS_DIR).join(file_name);
	};

	let keyed = match file_name.rsplit_once('.') {
		Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
			format!("{stem}.{id}.{extension}")
		}
		_ => format!("{file_name}.{id}"),
	};

	Path::new(LOCAL_ARTIFACTS_DIR).join(keyed)
}

/// Resolve the full path for a cohort-keyed local cache file under `root`.
#[must_use]
pub fn local_cache_path(root: &Path, file_name: &str, cohort: &CohortSelector) -> PathBuf {
	root.join(local_cache_relative_path(file_name, cohort))
}

/// Build the workspace-relative path of the committed prerelease state file for
/// `cohort`.
///
/// The default cohort keeps [`PRERELEASE_STATE_PATH`]. A named cohort uses
/// `.monochange/prerelease-state/<cohort>.json`, so preparing one cohort never
/// reads, rewrites, or deletes another cohort's prerelease series.
#[must_use]
pub fn prerelease_state_relative_path(cohort: &CohortSelector) -> PathBuf {
	cohort.as_named().map_or_else(
		|| PathBuf::from(PRERELEASE_STATE_PATH),
		|id| Path::new(COHORT_PRERELEASE_STATE_DIR).join(format!("{id}.json")),
	)
}

/// Resolve the full path of the prerelease state file for `cohort` under `root`.
#[must_use]
pub fn prerelease_state_path(root: &Path, cohort: &CohortSelector) -> PathBuf {
	root.join(prerelease_state_relative_path(cohort))
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
