//! Shared frozen release cut branch naming, metadata markers, and status banner rendering.

use std::fmt::Write as _;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ReleaseManifest;
use monochange_core::SourceConfiguration;
use monochange_core::VersionFormat;
use monochange_core::cohort::CohortId;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::render_cohort_template;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;

use crate::cohort::COHORT_META_END;
use crate::cohort::COHORT_META_START;
use crate::cohort::CohortFingerprint;
use crate::cohort::CohortMetadata;

/// Opening HTML comment marker for the embedded release cut metadata JSON block.
pub const CUT_META_START: &str = "<!-- monochange:cut-meta:start";
/// Closing HTML comment marker for the embedded release cut metadata JSON block.
pub const CUT_META_END: &str = "monochange:cut-meta:end -->";
/// Opening HTML comment marker for the in-body sticky cut status banner.
pub const CUT_STATUS_START: &str = "<!-- monochange:cut-status:start -->";
/// Closing HTML comment marker for the in-body sticky cut status banner.
pub const CUT_STATUS_END: &str = "<!-- monochange:cut-status:end -->";

/// Resolved branch pair and identifier for one frozen release cut.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ResolvedCutBranches {
	/// Identifier for this cut (for example `v0.22.0` or `batch-1a2b3c4d`).
	pub cut_id: String,
	/// Source branch the cut was taken from (for example `main`).
	pub source_base_branch: String,
	/// Frozen base branch created from `source_base_branch` (for example `release/v0.22.0`).
	pub cut_base_branch: String,
	/// Head branch carrying the release commit (for example `monochange/release/v0.22.0`).
	pub head_branch: String,
}

/// Machine-readable cut metadata embedded in a cut PR body.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CutMetadata {
	/// Identifier for this cut (for example `v0.22.0`).
	pub cut_id: String,
	/// Source branch the cut was created from (for example `main`).
	pub base_branch: String,
	/// Frozen base branch that the cut PR targets (for example `release/v0.22.0`).
	pub cut_base_branch: String,
	/// Head branch carrying the release commit.
	pub head_branch: String,
	/// Commit SHA on `base_branch` that `cut_base_branch` was frozen at.
	pub cut_base_commit: String,
	/// Optional release commit SHA on `head_branch`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub release_commit: Option<String>,
	/// Target ids included in this cut.
	#[serde(default)]
	pub targets: Vec<String>,
}

/// [`CutMetadata`] together with the release cohort that owns the cut.
///
/// Read it with [`parse_cohort_cut_metadata_comment`], which also checks the
/// owner. [`parse_cut_metadata_comment`] accepts the same JSON but drops
/// `cohort`, so it cannot tell a named cohort's cut from a default one.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CohortCutMetadata {
	/// Cut metadata fields, flattened at the top level of the JSON.
	#[serde(flatten)]
	pub cut: CutMetadata,
	/// Named cohort that owns the cut, omitted for the `default` cohort.
	#[serde(
		default,
		deserialize_with = "deserialize_named_cohort",
		skip_serializing_if = "Option::is_none"
	)]
	pub cohort: Option<CohortId>,
}

/// Read a `cohort` key that is present, so `null` is an error instead of the
/// `default` cohort.
fn deserialize_named_cohort<'de, D>(deserializer: D) -> Result<Option<CohortId>, D::Error>
where
	D: Deserializer<'de>,
{
	CohortId::deserialize(deserializer).map(Some)
}

/// Inputs used to render the sticky cut status banner inside a cut PR body.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CutStatusBanner {
	/// Identifier for this cut (for example `v0.22.0`).
	pub cut_id: String,
	/// Full or abbreviated SHA on `base_branch` that the cut was created from.
	pub cut_base_commit: String,
	/// Name of the source branch (for example `main`).
	pub base_branch: String,
	/// Number of commits on `base_branch` since `cut_base_commit`.
	pub commits_behind: usize,
	/// Pending un-included changeset file paths added on `base_branch` since the cut.
	pub pending_changesets: Vec<String>,
	/// Slash command maintainers post to refresh the cut (for example `/refresh`).
	pub refresh_command: String,
}

/// Derive a deterministic cut identifier from a prepared [`ReleaseManifest`].
#[must_use]
pub fn resolve_cut_id(manifest: &ReleaseManifest) -> String {
	if let Some(primary) = manifest.release_targets.iter().find(|target| {
		target.version_format == VersionFormat::Primary && !target.tag_name.is_empty()
	}) {
		return sanitize_branch_segment(&primary.tag_name);
	}

	if manifest.release_targets.len() == 1
		&& let Some(target) = manifest.release_targets.first()
		&& !target.tag_name.is_empty()
	{
		return sanitize_branch_segment(&target.tag_name);
	}

	if let Some(version) = manifest
		.version
		.as_deref()
		.filter(|version| !version.trim().is_empty())
	{
		return sanitize_branch_segment(&format!("v{}", version.trim()));
	}

	let mut sorted_targets = manifest
		.release_targets
		.iter()
		.map(|target| (target.id.as_str(), target.version.as_str()))
		.collect::<Vec<_>>();
	sorted_targets.sort_unstable();

	let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
	for (id, version) in sorted_targets {
		for byte in id
			.bytes()
			.chain(std::iter::once(b':'))
			.chain(version.bytes())
		{
			hash ^= u64::from(byte);
			hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
		}
	}

	format!("batch-{hash:08x}")
}

/// Render a branch template (for example `release/{{ cut_id }}`) with cut variables.
#[must_use]
pub fn render_cut_branch_name(
	template: &str,
	cut_id: &str,
	version: Option<&str>,
	tag: Option<&str>,
) -> String {
	normalize_branch_name(&expand_cut_template(template, cut_id, version, tag))
}

fn expand_cut_template(
	template: &str,
	cut_id: &str,
	version: Option<&str>,
	tag: Option<&str>,
) -> String {
	let tag_value = tag.unwrap_or(cut_id);
	let version_value = version
		.map(str::trim)
		.filter(|value| !value.is_empty())
		.unwrap_or_else(|| cut_id.strip_prefix('v').unwrap_or(cut_id));
	let parsed_semver = semver::Version::parse(version_value).ok();
	let major = parsed_semver
		.as_ref()
		.map_or_else(|| "0".to_string(), |semver| semver.major.to_string());
	let minor = parsed_semver
		.as_ref()
		.map_or_else(|| "0".to_string(), |semver| semver.minor.to_string());

	template
		.replace("{{ cut_id }}", cut_id)
		.replace("{{cut_id}}", cut_id)
		.replace("{{ tag }}", tag_value)
		.replace("{{tag}}", tag_value)
		.replace("{{ version }}", version_value)
		.replace("{{version}}", version_value)
		.replace("{{ major }}", &major)
		.replace("{{major}}", &major)
		.replace("{{ minor }}", &minor)
		.replace("{{minor}}", &minor)
}

fn normalize_branch_name(branch: &str) -> String {
	branch
		.split('/')
		.map(sanitize_branch_segment)
		.filter(|segment| !segment.is_empty())
		.collect::<Vec<_>>()
		.join("/")
}

fn primary_tag(manifest: &ReleaseManifest) -> Option<&str> {
	manifest
		.release_targets
		.iter()
		.find(|target| {
			target.version_format == VersionFormat::Primary && !target.tag_name.is_empty()
		})
		.or_else(|| manifest.release_targets.first())
		.map(|target| target.tag_name.as_str())
		.filter(|tag| !tag.is_empty())
}

/// Resolve the cut base and head branch names for a release manifest and source config.
#[must_use]
pub fn resolve_cut_branches(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> ResolvedCutBranches {
	let cut_id = resolve_cut_id(manifest);
	let cut_base_branch = render_cut_branch_name(
		&source.pull_requests.cut.branch_template,
		&cut_id,
		manifest.version.as_deref(),
		primary_tag(manifest),
	);
	let prefix = source.pull_requests.branch_prefix.trim_end_matches('/');
	let head_suffix = if source.pull_requests.cut.branch_template.contains("{{") {
		cut_id.clone()
	} else {
		cut_base_branch
			.rsplit_once('/')
			.map_or_else(|| cut_base_branch.clone(), |(_, suffix)| suffix.to_string())
	};
	let head_branch = format!("{prefix}/{head_suffix}");

	ResolvedCutBranches {
		cut_id,
		source_base_branch: source.pull_requests.base.clone(),
		cut_base_branch,
		head_branch,
	}
}

/// Resolve the cut base and head branch names for one release cohort.
///
/// `source` must hold the cohort's effective settings, and `manifest` only the
/// cohort's release. The base branch comes from `cut.branch_template`, where
/// `{{ cohort }}` renders as the cohort id. A template without the placeholder
/// is used as it is.
///
/// A named cohort's head branch is always `{branch_prefix}/{cohort}/{cut_id}`.
/// The `default` cohort keeps `{branch_prefix}/{cut_id}`, and gets the same
/// result as from [`resolve_cut_branches`] unless its template contains
/// `{{ cohort }}`.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] for every cohort, including `default`,
/// when the template has a placeholder that cut branches do not support, when
/// the cut id or a branch is not a valid Git name, or when the branches cannot
/// exist next to each other and the source branch.
pub fn resolve_cohort_cut_branches(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
	cohort: &CohortSelector,
) -> MonochangeResult<ResolvedCutBranches> {
	let settings = &source.pull_requests;
	let template = &settings.cut.branch_template;
	let cohort_template = render_cohort_template(template, cohort.id());

	let cut_id = resolve_cut_id(manifest);
	let expanded = expand_cut_template(
		&cohort_template,
		&cut_id,
		manifest.version.as_deref(),
		primary_tag(manifest),
	);

	if expanded.contains(['{', '}']) {
		return Err(MonochangeError::Config(format!(
			"cut `branch_template` `{template}` of cohort `{cohort}` has an unsupported placeholder; use `{{{{ cohort }}}}`, `{{{{ cut_id }}}}`, `{{{{ tag }}}}`, `{{{{ version }}}}`, `{{{{ major }}}}`, or `{{{{ minor }}}}`"
		)));
	}

	let branches = if cohort.is_default() && cohort_template == *template {
		resolve_cut_branches(source, manifest)
	} else {
		ResolvedCutBranches {
			source_base_branch: settings.base.clone(),
			cut_base_branch: normalize_branch_name(&expanded),
			head_branch: cohort_cut_head_branch(
				&settings.branch_prefix,
				cohort.as_named(),
				&cut_id,
			),
			cut_id,
		}
	};
	verify_cut_branches(&branches, cohort)?;

	Ok(branches)
}

fn cohort_cut_head_branch(branch_prefix: &str, cohort: Option<&str>, cut_id: &str) -> String {
	let prefix = branch_prefix.trim_end_matches('/');

	match cohort {
		Some(id) => format!("{prefix}/{id}/{cut_id}"),
		None => format!("{prefix}/{cut_id}"),
	}
}

fn verify_cut_branches(
	branches: &ResolvedCutBranches,
	cohort: &CohortSelector,
) -> MonochangeResult<()> {
	let source = branches.source_base_branch.as_str();
	let base = branches.cut_base_branch.as_str();
	let head = branches.head_branch.as_str();

	// A static template leaves the cut id out of the default cohort's branches.
	if !is_valid_cut_id(&branches.cut_id) {
		return Err(MonochangeError::Config(format!(
			"cut id `{}` of cohort `{cohort}` is not a valid Git branch name segment; check the release tag",
			branches.cut_id
		)));
	}

	for branch in [base, head] {
		if !is_valid_branch_name(branch) {
			return Err(MonochangeError::Config(format!(
				"cut branch `{branch}` of cohort `{cohort}` is not a valid Git branch name; check `branch_prefix`, the cut `branch_template`, and the release tag"
			)));
		}
	}

	for (left, right) in [(source, base), (source, head), (base, head)] {
		if branches_overlap(left, right) {
			return Err(MonochangeError::Config(format!(
				"branches `{left}` and `{right}` cannot both exist for a cut of cohort `{cohort}`; change `branch_prefix` or the cut `branch_template`"
			)));
		}
	}

	Ok(())
}

/// Check the parts of `git check-ref-format` that configuration can violate.
fn is_valid_branch_name(branch: &str) -> bool {
	let has_forbidden_character = branch.contains(|character: char| {
		character.is_ascii_control() || " ~^:?*[\\".contains(character)
	});

	!has_forbidden_character
		&& !branch.starts_with('-')
		&& !branch.ends_with('.')
		&& !branch.contains("..")
		&& !branch.contains("@{")
		&& branch.split('/').all(|segment| {
			!segment.is_empty()
				&& !segment.starts_with('.')
				&& segment.strip_suffix(".lock").is_none()
		})
}

/// Whether `cut_id` can be one segment of a branch name without being changed.
fn is_valid_cut_id(cut_id: &str) -> bool {
	is_valid_branch_name(cut_id) && sanitize_branch_segment(cut_id) == cut_id
}

/// Whether two branches are equal, or one is a parent path of the other.
///
/// Git cannot store `a` and `a/b` at the same time.
fn branches_overlap(left: &str, right: &str) -> bool {
	let left = format!("{left}/");
	let right = format!("{right}/");

	left.starts_with(&right) || right.starts_with(&left)
}

/// Render a release or sync PR title template with `cut_id`, `version`, `tag`, and `base`.
#[must_use]
pub fn render_cut_or_sync_title(
	template: &str,
	cut_id: &str,
	base: &str,
	version: Option<&str>,
) -> String {
	let version_value = version
		.map(str::trim)
		.filter(|value| !value.is_empty())
		.unwrap_or_else(|| cut_id.strip_prefix('v').unwrap_or(cut_id));

	template
		.replace("{{ cut_id }}", cut_id)
		.replace("{{cut_id}}", cut_id)
		.replace("{{ tag }}", cut_id)
		.replace("{{tag}}", cut_id)
		.replace("{{ version }}", version_value)
		.replace("{{version}}", version_value)
		.replace("{{ base }}", base)
		.replace("{{base}}", base)
}

/// Render the embedded machine-readable cut metadata comment block.
#[must_use]
pub fn render_cut_metadata_comment(metadata: &CutMetadata) -> String {
	let encoded = serde_json::to_string(metadata).unwrap_or_else(|_| "{}".to_string());
	format!("{CUT_META_START} {encoded} {CUT_META_END}")
}

/// Render the cut metadata comment block with its owning cohort.
///
/// Without a named cohort the result equals [`render_cut_metadata_comment`].
#[must_use]
pub fn render_cohort_cut_metadata_comment(metadata: &CohortCutMetadata) -> String {
	let encoded = serde_json::to_string(metadata).unwrap_or_else(|_| "{}".to_string());
	format!("{CUT_META_START} {encoded} {CUT_META_END}")
}

/// Parse the cut metadata of a PR body and check which cohort owns it.
///
/// `cohorts` lists the owners the caller accepts: one cohort when looking for
/// its open cut, or every cohort of the workspace when resolving the owner from
/// a pull request. A block without `cohort` belongs to the `default` cohort.
/// Returns `None` only when the body has no cut metadata.
///
/// The caller must still compare the branches with the pull request's own head
/// and base, because anyone who can edit the body can change this block.
///
/// # Errors
///
/// Returns [`MonochangeError::Diagnostic`] when the body has more than one
/// block or an incomplete one, the JSON, cohort id, cut id, or head branch is
/// invalid, the owner is not in `cohorts`, or the head branch belongs to another
/// cohort. A release cohort marker is optional, but the body may hold only one,
/// and it must be valid and name the same owner. Invalid metadata never counts
/// as a `default` cut.
pub fn parse_cohort_cut_metadata_comment(
	body: &str,
	branch_prefix: &str,
	cohorts: &[CohortSelector],
) -> MonochangeResult<Option<CohortCutMetadata>> {
	if !body.contains(CUT_META_START) && !body.contains(CUT_META_END) {
		return Ok(None);
	}

	let json = only_cut_metadata_json(body)
		.ok_or_else(|| invalid_cut_metadata("expected exactly one complete block"))?;
	let metadata = serde_json::from_str::<CohortCutMetadata>(json).map_err(invalid_cut_metadata)?;
	let owner = metadata.cohort.as_ref().map(CohortId::as_str);
	let owner_id = owner.unwrap_or(DEFAULT_COHORT_ID);
	let head_branch = &metadata.cut.head_branch;

	if !cohorts.iter().any(|cohort| cohort.as_named() == owner) {
		return Err(invalid_cut_metadata(format!(
			"cohort `{owner_id}` is not an expected owner"
		)));
	}

	if !is_valid_cut_id(&metadata.cut.cut_id) {
		return Err(invalid_cut_metadata(format!(
			"cut id `{}` is not a valid Git branch name segment",
			metadata.cut.cut_id
		)));
	}

	if !owns_cut_head(branch_prefix, owner, &metadata.cut) {
		return Err(invalid_cut_metadata(format!(
			"head branch `{head_branch}` does not belong to cut `{}` of cohort `{owner_id}`",
			metadata.cut.cut_id
		)));
	}

	if !body.contains(COHORT_META_START) {
		return Ok(Some(metadata));
	}

	let marker = only_cohort_marker(body)
		.ok_or_else(|| invalid_cut_metadata("expected at most one valid release cohort marker"))?;

	if marker.cohort != owner_id {
		return Err(invalid_cut_metadata(format!(
			"it belongs to cohort `{owner_id}`, but the release cohort marker names `{}`",
			marker.cohort
		)));
	}

	Ok(Some(metadata))
}

fn invalid_cut_metadata(reason: impl std::fmt::Display) -> MonochangeError {
	MonochangeError::Diagnostic(format!("invalid release cut metadata: {reason}"))
}

/// Return the JSON of the body's only cut metadata block.
fn only_cut_metadata_json(body: &str) -> Option<&str> {
	let (before, rest) = body.split_once(CUT_META_START)?;
	let (json, after) = rest.split_once(CUT_META_END)?;
	let has_other_marker = [before, json, after]
		.iter()
		.any(|text| text.contains(CUT_META_START) || text.contains(CUT_META_END));

	(!has_other_marker).then(|| json.trim())
}

/// Parse the body's only release cohort marker, including its fingerprint.
///
/// Rolling pull requests read the last marker and ignore a bad one. A cut must
/// not, because the ignored marker could name another owner.
fn only_cohort_marker(body: &str) -> Option<CohortMetadata> {
	let (_, rest) = body.split_once(COHORT_META_START)?;

	if rest.contains(COHORT_META_START) {
		return None;
	}

	let (json, _) = rest.split_once(COHORT_META_END)?;
	let fields = serde_json::from_str::<serde_json::Map<_, _>>(json).ok()?;
	let has_fingerprint = fields.contains_key("changesets") || fields.contains_key("writes");

	if has_fingerprint {
		serde_json::from_str::<CohortFingerprint>(json).ok()?;
	}

	serde_json::from_str(json).ok()
}

fn owns_cut_head(branch_prefix: &str, cohort: Option<&str>, cut: &CutMetadata) -> bool {
	if !is_valid_branch_name(&cut.head_branch) {
		return false;
	}

	if cohort.is_some() {
		return cut.head_branch == cohort_cut_head_branch(branch_prefix, cohort, &cut.cut_id);
	}

	// Static templates name the default head after the template instead of the
	// cut id, but it is always one segment. A named cohort's head has two.
	cut.head_branch
		.strip_prefix(branch_prefix.trim_end_matches('/'))
		.and_then(|rest| rest.strip_prefix('/'))
		.is_some_and(|name| !name.contains('/'))
}

/// Parse the embedded machine-readable cut metadata block from a PR body.
#[must_use]
pub fn parse_cut_metadata_comment(body: &str) -> Option<CutMetadata> {
	let start = body.find(CUT_META_START)? + CUT_META_START.len();
	let rest = body.get(start..)?;
	let end = rest.find(CUT_META_END)?;
	let json = rest.get(..end)?.trim();
	serde_json::from_str(json).ok()
}

/// Insert or replace the embedded cut metadata block in a PR body.
#[must_use]
pub fn upsert_cut_metadata_comment(body: &str, metadata: &CutMetadata) -> String {
	let rendered = render_cut_metadata_comment(metadata);

	if let Some(start) = body.find(CUT_META_START)
		&& let Some(rest) = body.get(start..)
		&& let Some(end_offset) = rest.find(CUT_META_END)
	{
		let end = start + end_offset + CUT_META_END.len();
		let mut updated = String::with_capacity(body.len() + rendered.len());
		if let Some(before) = body.get(..start) {
			updated.push_str(before);
		}
		updated.push_str(&rendered);
		if let Some(after) = body.get(end..) {
			updated.push_str(after);
		}
		return updated;
	}

	let trimmed = body.trim_end();
	if trimmed.is_empty() {
		rendered
	} else {
		format!("{trimmed}\n\n{rendered}")
	}
}

/// Render the sticky cut status banner block with HTML comment delimiters.
#[must_use]
pub fn render_cut_status_banner(banner: &CutStatusBanner) -> String {
	let short_sha = banner
		.cut_base_commit
		.get(..7)
		.unwrap_or(&banner.cut_base_commit);
	let mut out = String::new();
	out.push_str(CUT_STATUS_START);
	out.push('\n');

	if banner.commits_behind == 0 {
		let _ = writeln!(
			out,
			"> **Frozen release cut `{}`** from `{}` (`{short_sha}`) — up to date with `{}`.",
			banner.cut_id, banner.base_branch, banner.base_branch
		);
		let _ = writeln!(
			out,
			"> Merge this PR once checks pass to tag and publish immediately without pausing `{}`.",
			banner.base_branch
		);
	} else {
		let commit_word = if banner.commits_behind == 1 {
			"commit"
		} else {
			"commits"
		};
		let changeset_count = banner.pending_changesets.len();
		let changeset_word = if changeset_count == 1 {
			"changeset"
		} else {
			"changesets"
		};
		let _ = writeln!(
			out,
			"> **Frozen release cut `{}`** from `{}` (`{short_sha}`) · **{} newer {commit_word}** ({changeset_count} {changeset_word}) on `{}` since this cut.",
			banner.cut_id, banner.base_branch, banner.commits_behind, banner.base_branch
		);
		let _ = writeln!(
			out,
			"> Merge as-is to ship `{}` now, or comment `{}` to re-cut from the latest green commit on `{}`.",
			banner.cut_id, banner.refresh_command, banner.base_branch
		);

		if !banner.pending_changesets.is_empty() {
			out.push_str(">\n> Newer un-included changesets:\n");
			for path in banner.pending_changesets.iter().take(10) {
				let _ = writeln!(out, "> - `{path}`");
			}
			if banner.pending_changesets.len() > 10 {
				let remaining = banner.pending_changesets.len() - 10;
				let _ = writeln!(out, "> - …and {remaining} more");
			}
		}
	}

	out.push_str(CUT_STATUS_END);
	out
}

/// Insert or replace the sticky cut status banner block inside a PR body.
#[must_use]
pub fn upsert_cut_status_banner(body: &str, banner_block: &str) -> String {
	if let Some(start) = body.find(CUT_STATUS_START)
		&& let Some(rest) = body.get(start..)
		&& let Some(end_offset) = rest.find(CUT_STATUS_END)
	{
		let end = start + end_offset + CUT_STATUS_END.len();
		let mut updated = String::with_capacity(body.len() + banner_block.len());
		if let Some(before) = body.get(..start) {
			updated.push_str(before);
		}
		updated.push_str(banner_block);
		if let Some(after) = body.get(end..) {
			updated.push_str(after);
		}
		return updated;
	}

	let trimmed = body.trim_start();
	if trimmed.is_empty() {
		banner_block.to_string()
	} else {
		format!("{banner_block}\n\n{trimmed}")
	}
}

fn sanitize_branch_segment(segment: &str) -> String {
	segment
		.trim()
		.chars()
		.map(|character| {
			if character.is_ascii_alphanumeric()
				|| character == '.'
				|| character == '-'
				|| character == '_'
			{
				character
			} else {
				'-'
			}
		})
		.collect::<String>()
		.trim_matches('-')
		.to_string()
}

#[cfg(test)]
#[path = "__tests__/cut_tests.rs"]
mod tests;
