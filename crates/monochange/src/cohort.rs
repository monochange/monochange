//! Release cohort selection, inspection (`monochange cohorts list`),
//! all-cohort dry-run rendering, and the effective release request settings of
//! each cohort.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::LoadedChangesetFile;
use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::ResolvedCohort;
use monochange_config::build_changeset_load_context_with_cohorts;
use monochange_config::load_changeset_contents_with_context;
use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::ChangesetTargetKind;
use monochange_core::CliStepDefinition;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ReleaseManifest;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::SourceConfiguration;
use monochange_core::SourceReleaseRequest;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::CrossCohortBumps;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::render_cohort_template;
use monochange_hosting::cohort::CohortCloseOperation;
use monochange_hosting::cohort::CohortCloseOutcome;
use monochange_hosting::cohort::LatestReleasePolicy;
use monochange_hosting::cohort::cohort_release_branch;
use serde::Serialize;

use crate::OutputFormat;
use crate::changeset_policy::configuration_package_records;
use crate::changesets::discover_changeset_paths;
use crate::changesets::load_diagnostic_changesets_with_cohorts;
use crate::cohort_affected::build_affected_cohorts_report;
use crate::cohort_affected::render_affected_cohorts;
use crate::hosted_sources;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;
use crate::parse_output_format;
use crate::release_cut::PublishedReleaseRecord;
use crate::release_cut::plan_synced_handoffs;
use crate::root_relative;
use crate::workspace_ops::collect_unsynced_published_releases_for_plan;
use crate::workspace_ops::released_changeset_paths;

/// Resolved cohort selection requested by a CLI step or workflow invocation.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum RequestedCohort {
	/// A single concrete cohort (`default` or a configured `[cohort.<id>]`).
	Single(CohortSelector),
	/// All resolved cohorts in deterministic order (read-only `--dry-run` only).
	All,
}

/// Wrapper around [`ReleaseManifest`] that attaches `cohort` on the wire only
/// for named cohorts so non-cohort / `default` output stays byte-for-byte
/// unchanged.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct CohortReleaseManifest<'a> {
	#[serde(flatten)]
	pub(crate) manifest: &'a ReleaseManifest,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub(crate) cohort: Option<&'a str>,
}

/// One element of the deterministic JSON array rendered by
/// `--cohort all --dry-run --format json`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct AllCohortPlanJsonEntry {
	/// Cohort identifier (`"default"` or a declared named cohort id).
	pub(crate) cohort: String,
	/// Full per-cohort release JSON payload (including `release_targets`).
	pub(crate) plan: serde_json::Value,
}

/// One planned cohort result collected during `--cohort all --dry-run`.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct CohortDryRunPlan {
	pub(crate) cohort: CohortSelector,
	pub(crate) prepared_release: crate::PreparedRelease,
	pub(crate) handoff_changesets: Vec<PathBuf>,
	pub(crate) file_diffs: Vec<crate::PreparedFileDiff>,
}

/// Resolve and validate a `--cohort` / workflow `cohort` selector against the
/// workspace's declared release cohorts.
///
/// Rules:
/// - Without `[cohort.*]` configured: `cohort` is optional (defaults to
///   `default`) and accepts only `"default"`.
/// - With `[cohort.*]` configured: `cohort` is required; `"default"` is always
///   accepted alongside declared named cohorts.
/// - `"all"` is accepted only when `allow_all && dry_run` (read-only dry-run
///   planning).
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] with actionable valid alternatives when
/// the selector is missing, unknown, or uses `all` outside read-only dry-run
/// planning.
#[must_use = "the cohort selector resolution result must be checked"]
pub fn resolve_requested_cohort(
	loaded: &LoadedWorkspaceConfiguration,
	raw: Option<&str>,
	dry_run: bool,
	allow_all: bool,
) -> MonochangeResult<RequestedCohort> {
	let requested = raw.map(str::trim).filter(|value| !value.is_empty());

	if !loaded.has_cohorts() {
		return match requested {
			None | Some(DEFAULT_COHORT_ID) => Ok(RequestedCohort::Single(CohortSelector::Default)),
			Some(other) => {
				Err(MonochangeError::Config(format!(
					"unknown release cohort `{other}`: this workspace does not declare any release cohorts; omit `--cohort` or pass `--cohort default`"
				)))
			}
		};
	}

	let valid_ids = loaded.valid_concrete_cohort_ids();
	let valid_list = valid_ids.join(", ");

	let Some(value) = requested else {
		let suffix = if allow_all {
			"; or `all` with `--dry-run`"
		} else {
			""
		};
		return Err(MonochangeError::Config(format!(
			"this workspace defines release cohorts; pass --cohort <id> (one of: {valid_list}{suffix})"
		)));
	};

	if value == "all" {
		if !allow_all {
			return Err(MonochangeError::Config(format!(
				"`--cohort all` is only supported for read-only dry-run release planning; pass a concrete cohort id (one of: {valid_list})"
			)));
		}

		if !dry_run {
			return Err(MonochangeError::Config(format!(
				"`--cohort all` requires `--dry-run`; pass `--dry-run` or select a concrete cohort id (one of: {valid_list})"
			)));
		}

		return Ok(RequestedCohort::All);
	}

	if value == DEFAULT_COHORT_ID {
		return Ok(RequestedCohort::Single(CohortSelector::Default));
	}

	if loaded.cohorts.iter().any(|cohort| cohort.id == value) {
		return Ok(RequestedCohort::Single(
			CohortSelector::named(value)
				.map_err(|error| MonochangeError::Config(error.to_string()))?,
		));
	}

	let suffix = if allow_all {
		"; or `all` with `--dry-run`"
	} else {
		""
	};

	Err(MonochangeError::Config(format!(
		"unknown release cohort `{value}`; pass one of: {valid_list}{suffix}"
	)))
}

/// Resolve the `[source]` settings one cohort's release request uses.
///
/// Without declared cohorts the configured source is returned unchanged.
/// Otherwise the cohort's `[cohort.<id>.pull_requests]` overrides are applied
/// and the title, commit subject, and labels name the cohort. A cut uses the
/// branch template that `monochange cohorts list` reports, whose default depends
/// on how many cohorts cut releases.
#[must_use]
pub(crate) fn effective_source(
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> Option<SourceConfiguration> {
	let mut source = loaded.configuration.source.clone()?;

	if !loaded.has_cohorts() {
		return Some(source);
	}

	if let Some(definition) = loaded
		.cohorts
		.iter()
		.find(|definition| Some(definition.id.as_str()) == cohort.as_named())
	{
		source.pull_requests = definition.pull_requests.apply_to(&source.pull_requests);
	}

	if source.pull_requests.strategy.is_cut()
		&& let Some(resolved) = loaded
			.resolved_cohorts
			.iter()
			.find(|resolved| resolved.id == cohort.id())
	{
		source
			.pull_requests
			.cut
			.branch_template
			.clone_from(&resolved.pull_requests.cut.branch_template);
	}

	source.pull_requests = cohort.resolve_pull_request_settings(&source.pull_requests);

	Some(source)
}

/// Resolve the effective `[source]` settings for every concrete release cohort
/// (`default` followed by declared named cohorts in sorted order).
///
/// Returns an empty vector when `[source]` is not configured.
#[must_use]
pub(crate) fn effective_sources(
	loaded: &LoadedWorkspaceConfiguration,
) -> Vec<(CohortSelector, SourceConfiguration)> {
	if loaded.configuration.source.is_none() {
		return Vec::new();
	}

	let mut candidates = Vec::with_capacity(loaded.cohorts.len() + 1);
	if let Some(default_source) = effective_source(loaded, &CohortSelector::Default) {
		candidates.push((CohortSelector::Default, default_source));
	}

	for cohort in &loaded.cohorts {
		if let Ok(selector) = CohortSelector::named(&cohort.id)
			&& let Some(source) = effective_source(loaded, &selector)
		{
			candidates.push((selector, source));
		}
	}

	candidates
}

/// Check that a cohort's release branch cannot touch another cohort's release
/// request before anything is written.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] when release pull requests are disabled,
/// or when the command derives a default-cohort branch that a named cohort owns.
pub(crate) fn verify_release_branch(
	loaded: &LoadedWorkspaceConfiguration,
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	command: &str,
) -> MonochangeResult<()> {
	if !loaded.has_cohorts() {
		return Ok(());
	}

	if !source.pull_requests.enabled {
		return Err(MonochangeError::Config(
			"release pull requests are disabled by `[source.pull_requests].enabled = false`"
				.to_string(),
		));
	}

	// A frozen cut is never opened from the command's branch.
	if source.pull_requests.strategy.is_cut() {
		return Ok(());
	}

	let prefix = &source.pull_requests.branch_prefix;
	let branch = cohort_release_branch(prefix, command, cohort);

	match named_branch_owner(loaded, prefix, &branch) {
		Some(owner) if cohort.is_default() => {
			Err(MonochangeError::Config(format!(
				"command `{command}` would release the default cohort on `{branch}`, which belongs to cohort `{owner}`; rename the command or the cohort"
			)))
		}

		_ => Ok(()),
	}
}

/// Refuse to build one cohort's release on top of another cohort's release
/// branch, which would carry both releases into one pull request.
///
/// A branch named after a cohort belongs to that cohort. The `default` cohort
/// owns the remaining branches that a release command, including `command`,
/// derives from its own name. The head and frozen base branches of a cut belong
/// to the cohort whose settings produce their names.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] naming the checked-out cohort branch.
pub(crate) fn verify_release_checkout(
	loaded: &LoadedWorkspaceConfiguration,
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	command: &str,
	current_branch: &str,
) -> MonochangeResult<()> {
	if !loaded.has_cohorts() {
		return Ok(());
	}

	let prefix = &source.pull_requests.branch_prefix;

	let owner = named_branch_owner(loaded, prefix, current_branch)
		.or_else(|| {
			is_default_release_branch(loaded, prefix, command, current_branch)
				.then_some(DEFAULT_COHORT_ID)
		})
		.map(ToString::to_string)
		.or_else(|| cut_branch_owner(loaded, cohort, current_branch));

	match owner {
		Some(owner) if owner != cohort.id() => {
			Err(MonochangeError::Config(format!(
				"cannot release cohort `{cohort}` from `{current_branch}`, the release branch of cohort `{owner}`; check out `{}` first",
				source.pull_requests.base
			)))
		}

		_ => Ok(()),
	}
}

/// Return the named cohort whose rolling release branch is `branch`.
fn named_branch_owner<'a>(
	loaded: &'a LoadedWorkspaceConfiguration,
	branch_prefix: &str,
	branch: &str,
) -> Option<&'a str> {
	let segment = branch
		.strip_prefix(branch_prefix.trim_end_matches('/'))?
		.strip_prefix('/')?;

	loaded
		.cohorts
		.iter()
		.map(|definition| definition.id.as_str())
		.find(|id| *id == segment)
}

/// Return the cohort whose frozen cuts use `branch`, as their head or as their
/// base.
///
/// `selected` wins when the branch templates of several cohorts match. The
/// branch that cuts are taken from belongs to nobody.
fn cut_branch_owner(
	loaded: &LoadedWorkspaceConfiguration,
	selected: &CohortSelector,
	branch: &str,
) -> Option<String> {
	let owners = effective_sources(loaded)
		.into_iter()
		.filter(|(cohort, source)| {
			let settings = &source.pull_requests;

			settings.strategy.is_cut()
				&& branch != settings.base
				&& (is_cut_head(loaded, &settings.branch_prefix, cohort, branch)
					|| matches_cut_template(
						&render_cohort_template(&settings.cut.branch_template, cohort.id()),
						branch,
					))
		})
		.map(|(cohort, _)| cohort)
		.collect::<Vec<_>>();

	owners
		.iter()
		.find(|owner| *owner == selected)
		.or_else(|| owners.first())
		.map(|owner| owner.id().to_string())
}

/// Return whether `branch` is a cut's head branch: `{prefix}/{cohort}/{cut_id}`
/// for a named cohort and `{prefix}/{cut_id}` for `default`.
fn is_cut_head(
	loaded: &LoadedWorkspaceConfiguration,
	branch_prefix: &str,
	cohort: &CohortSelector,
	branch: &str,
) -> bool {
	let Some(name) = branch
		.strip_prefix(branch_prefix.trim_end_matches('/'))
		.and_then(|name| name.strip_prefix('/'))
	else {
		return false;
	};
	let series = name.split_once('/').map(|(series, _)| series);

	match cohort.as_named() {
		Some(id) => series == Some(id),
		None => {
			!loaded
				.cohorts
				.iter()
				.any(|definition| series == Some(definition.id.as_str()))
		}
	}
}

/// Return whether `branch` can come from a cut's branch `template`, with any
/// value for the placeholders that depend on the release.
fn matches_cut_template(template: &str, branch: &str) -> bool {
	let mut pattern = String::from("^");
	let mut rest = template;

	while let Some((literal, placeholder)) = rest.split_once("{{") {
		pattern.push_str(&regex::escape(literal));
		pattern.push_str(".+");
		rest = placeholder.split_once("}}").map_or("", |(_, rest)| rest);
	}

	pattern.push_str(&regex::escape(rest));
	pattern.push('$');

	regex::Regex::new(&pattern).is_ok_and(|pattern| pattern.is_match(branch))
}

/// Return whether any release command opens the `default` cohort's release
/// request from `branch`.
fn is_default_release_branch(
	loaded: &LoadedWorkspaceConfiguration,
	branch_prefix: &str,
	command: &str,
	branch: &str,
) -> bool {
	let configured = loaded
		.configuration
		.cli
		.iter()
		.filter(|command| {
			command.steps.iter().any(|step| {
				matches!(
					step,
					CliStepDefinition::CommitRelease { .. }
						| CliStepDefinition::OpenReleaseRequest { .. }
				)
			})
		})
		.map(|command| command.name.as_str());

	// Built-in `monochange step` commands always use the `release` branch.
	configured.chain(["release", command]).any(|command| {
		cohort_release_branch(branch_prefix, command, &CohortSelector::Default) == branch
	})
}

/// Resolve which provider releases of `cohort` take GitHub's `Latest` badge.
///
/// Returns `None` without declared cohorts, so the provider keeps its default.
/// A record whose cohort is no longer declared never takes the badge.
#[must_use]
pub(crate) fn latest_release_policy(
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> Option<LatestReleasePolicy> {
	if !loaded.has_cohorts() {
		return None;
	}

	let configuration = &loaded.configuration;
	let groups = configuration
		.groups
		.iter()
		.filter(|group| group.version_format.is_primary())
		.map(|group| &group.id);
	let packages = configuration
		.packages
		.iter()
		.filter(|package| package.version_format.is_primary())
		.map(|package| &package.id);

	Some(LatestReleasePolicy {
		cohort_is_latest: loaded
			.resolved_cohorts
			.iter()
			.any(|resolved| resolved.id == cohort.id() && resolved.latest),
		primary_owner: groups
			.chain(packages)
			.find(|owner| loaded.cohort_for_target(owner) == cohort.id())
			.cloned(),
	})
}

/// Serialize planned provider releases, adding `make_latest` when GitHub
/// receives it explicitly.
#[must_use]
pub(crate) fn release_requests_json(
	requests: &[SourceReleaseRequest],
	policy: Option<&LatestReleasePolicy>,
) -> serde_json::Value {
	requests
		.iter()
		.map(|request| {
			let mut value = serde_json::json!(request);

			if let Some(policy) = policy
				&& hosted_sources::supports_latest_release(request.provider)
				&& let Some(object) = value.as_object_mut()
			{
				object.insert(
					"make_latest".to_string(),
					policy.marks_latest(request).into(),
				);
			}

			value
		})
		.collect()
}

/// What `OpenReleaseRequest` did for a cohort with nothing to release.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct EmptyCohortReport {
	/// Cohort that has nothing to release.
	pub(crate) cohort: String,
	/// Repository the release pull request belongs to.
	pub(crate) repository: String,
	/// Head branch of the cohort's release pull request.
	pub(crate) head_branch: String,
	/// Base branch of the cohort's release pull request.
	pub(crate) base_branch: String,
	/// Whether this run only previewed the close.
	pub(crate) dry_run: bool,
	/// Provider outcome; omitted for a dry run, which makes no requests.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub(crate) outcome: Option<CohortCloseOutcome>,
}

impl EmptyCohortReport {
	/// Describe the result in one line for text and markdown output.
	#[must_use]
	pub(crate) fn summary(&self) -> String {
		let Self {
			cohort,
			repository,
			head_branch,
			base_branch,
			..
		} = self;
		let Some(outcome) = &self.outcome else {
			return format!(
				"dry-run {repository} would close any open release request {head_branch} -> {base_branch}: cohort `{cohort}` has nothing to release"
			);
		};
		let number = outcome.number.unwrap_or_default();

		match outcome.operation {
			CohortCloseOperation::Closed => {
				format!("{repository} #{number} (closed): cohort `{cohort}` has nothing to release")
			}
			CohortCloseOperation::Unmanaged => {
				format!(
					"{repository} #{number} (left open): `{head_branch}` is not marked as managed by cohort `{cohort}`"
				)
			}
			_ => {
				format!("{repository} (no pull request): cohort `{cohort}` has nothing to release")
			}
		}
	}
}

/// Add the hand-off changesets written for other cohorts to release JSON.
///
/// The key is omitted when there are none, so other output stays unchanged.
pub(crate) fn insert_handoff_changesets(value: &mut serde_json::Value, paths: &[PathBuf]) {
	if let Some(object) = value.as_object_mut()
		&& !paths.is_empty()
	{
		object.insert("handoff_changesets".to_string(), serde_json::json!(paths));
	}
}

/// Render `--cohort all --dry-run` plans in text format.
#[must_use]
pub(crate) fn render_all_cohort_plans_text(plans: &[CohortDryRunPlan]) -> String {
	let mut report = TextReport::new(TextTheme::for_stdout());
	let releasing_cohorts = plans
		.iter()
		.filter(|entry| !entry.prepared_release.released_packages.is_empty())
		.count();
	let total_targets: usize = plans
		.iter()
		.map(|entry| entry.prepared_release.release_targets.len())
		.sum();

	for entry in plans {
		report.section(
			&format!("Cohort `{}`", entry.cohort),
			Some(entry.prepared_release.release_targets.len()),
		);

		let release = &entry.prepared_release;

		// A package can release without a target, for example when it has no
		// planned version, so missing targets alone do not mean an empty plan.
		match (
			release.release_targets.as_slice(),
			release.released_packages.as_slice(),
		) {
			([], []) => report.indented("No release planned", Tone::Muted),

			([], packages) => {
				report.indented(
					&format!("Packages without a release target: {}", packages.join(", ")),
					Tone::Plain,
				);
			}

			(targets, _) => {
				let rows = targets
					.iter()
					.map(|target| {
						vec![
							TableCell::new(&target.id, Tone::Heading),
							TableCell::new(&target.tag_name, Tone::Value),
							TableCell::new(target.kind.to_string(), Tone::Muted),
						]
					})
					.collect::<Vec<_>>();
				report.table(&rows);
			}
		}
	}

	report.summary(
		Outcome::Neutral,
		"All-cohort release preview",
		&[
			plural(plans.len(), "cohort", "cohorts"),
			format!("{releasing_cohorts} releasing"),
			plural(total_targets, "release target", "release targets"),
			"dry-run, no files were changed".to_string(),
		],
	);

	report.render()
}

/// Render `--cohort all --dry-run` plans in markdown format.
#[must_use]
pub(crate) fn render_all_cohort_plans_markdown(
	command_name: &str,
	plans: &[CohortDryRunPlan],
) -> String {
	let mut lines = vec![format!("# `{command_name}` (all cohorts, dry-run)")];

	for entry in plans {
		lines.push(String::new());
		lines.push(format!("## Cohort `{}`", entry.cohort));
		lines.push(String::new());

		let release = &entry.prepared_release;

		match (
			release.release_targets.as_slice(),
			release.released_packages.as_slice(),
		) {
			([], []) => lines.push("- No release planned".to_string()),

			([], packages) => {
				lines.push(format!(
					"- Packages without a release target: `{}`",
					packages.join("`, `")
				));
			}

			(targets, _) => {
				lines.extend(targets.iter().map(|target| {
					format!(
						"- **{} `{}`** → `{}`",
						target.kind, target.id, target.tag_name
					)
				}));
			}
		}
	}

	lines.join("\n")
}

/// Pending `.changeset/*.md` files attributed to one release cohort.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct CohortPendingChangesets {
	/// Number of pending changeset files belonging to this cohort.
	pub count: usize,
	/// Sorted workspace-relative paths to pending changeset files.
	pub paths: Vec<String>,
}

/// A handoff changeset that a published cut wrote for a cohort, and that only
/// becomes pending when the sync brings it to the base branch.
#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct WaitingHandoff {
	/// Cohort that releases it after the sync.
	pub(crate) cohort: String,
	/// Workspace-relative path the changeset gets on the base branch.
	pub(crate) path: String,
	/// Tag of the release that wrote it.
	pub(crate) release: String,
}

/// Summary of one effective release cohort rendered by `monochange cohorts list`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct CohortListEntry {
	/// Cohort identifier (`"default"` or a declared `[cohort.<id>]`).
	pub id: String,
	/// Sorted release owner ids (group ids and ungrouped package ids).
	pub members: Vec<String>,
	/// Pending changeset count and workspace-relative paths.
	pub pending_changesets: CohortPendingChangesets,
	/// Effective release branch (or cut branch template with `{{ cohort }}` resolved).
	pub release_branch: String,
	/// Effective release pull request strategy (`rolling` or `cut`).
	pub strategy: ReleasePullRequestStrategy,
	/// Effective cross-cohort dependency bump policy (`handoff`, `ignore`, or `error`).
	pub cross_cohort_bumps: CrossCohortBumps,
	/// Whether this cohort owns GitHub's `Latest` release badge.
	pub latest: bool,
}

/// Structured output of `monochange cohorts list`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct CohortListReport {
	/// Effective cohorts in display order (`default` first when present, then
	/// named cohorts sorted alphabetically).
	pub cohorts: Vec<CohortListEntry>,
}

/// Build the read-only cohort listing report for `root` from a validated
/// configuration.
///
/// # Errors
///
/// Returns an error if pending `.changeset/*.md` files cannot be read or fail
/// changeset parsing/target resolution.
#[must_use = "the cohort list report must be checked"]
pub async fn build_cohort_list_report(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
) -> MonochangeResult<CohortListReport> {
	let changesets = load_pending_changesets(root, loaded).await?;

	Ok(cohort_list_report(root, loaded, &changesets))
}

/// List the handoffs that the next sync brings to the base branch, sorted by
/// cohort and then by path.
///
/// # Errors
///
/// Returns an error if a handoff cannot be read from its release commit, or
/// names a package that is no longer configured.
pub(crate) async fn waiting_handoffs(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	unsynced: &[PublishedReleaseRecord],
) -> MonochangeResult<Vec<WaitingHandoff>> {
	let mut waiting = Vec::new();

	if !loaded.has_cohorts() {
		return Ok(waiting);
	}

	let packages = configuration_package_records(&loaded.configuration);
	let context = build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&packages,
		&loaded.cohorts,
	);

	for (path, handoff) in plan_synced_handoffs(root, unsynced).await? {
		let changeset =
			load_changeset_contents_with_context(&root.join(&path), &handoff.contents, &context)?;

		for cohort in changeset_cohorts(loaded, &changeset) {
			waiting.push(WaitingHandoff {
				cohort,
				path: path.to_string_lossy().replace('\\', "/"),
				release: handoff.release.clone(),
			});
		}
	}

	waiting.sort();

	Ok(waiting)
}

/// Load every pending changeset of the workspace.
///
/// Changesets that a published cut already released are not pending, although
/// they stay in the working tree until the cut is synced back.
pub(crate) async fn load_pending_changesets(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
) -> MonochangeResult<Vec<LoadedChangesetFile>> {
	let mut paths = discover_changeset_paths(root, true)?;

	if !paths.is_empty() {
		let released = released_changeset_paths(root, loaded).await?;
		paths.retain(|path| !released.contains(&root_relative(root, path)));
	}

	if paths.is_empty() {
		return Ok(Vec::new());
	}

	load_diagnostic_changesets_with_cohorts(root, &loaded.configuration, &loaded.cohorts, &paths)
}

/// Build the report of [`build_cohort_list_report`] from loaded `changesets`.
pub(crate) fn cohort_list_report(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	changesets: &[LoadedChangesetFile],
) -> CohortListReport {
	let mut pending_by_cohort = BTreeMap::<String, BTreeSet<String>>::new();

	for changeset in changesets {
		let relative_path = root_relative(root, &changeset.path)
			.to_string_lossy()
			.replace('\\', "/");

		for cohort_id in changeset_cohorts(loaded, changeset) {
			pending_by_cohort
				.entry(cohort_id)
				.or_default()
				.insert(relative_path.clone());
		}
	}

	let cohorts = loaded
		.resolved_cohorts
		.iter()
		.map(|cohort| {
			let paths = pending_by_cohort
				.remove(&cohort.id)
				.map_or_else(Vec::new, |set| set.into_iter().collect());

			CohortListEntry {
				id: cohort.id.clone(),
				members: cohort.members.clone(),
				pending_changesets: CohortPendingChangesets {
					count: paths.len(),
					paths,
				},
				release_branch: listed_release_branch(loaded, cohort),
				strategy: cohort.pull_requests.strategy,
				cross_cohort_bumps: cohort.cross_cohort_bumps,
				latest: cohort.latest,
			}
		})
		.collect();

	CohortListReport { cohorts }
}

/// Return the branch of `cohort`'s release request.
///
/// The rolling branch of `default` is named after the command that opens the
/// request. With several such commands, `release` wins over the first one.
fn listed_release_branch(loaded: &LoadedWorkspaceConfiguration, cohort: &ResolvedCohort) -> String {
	let configured = &cohort.release_branch;

	if cohort.id != DEFAULT_COHORT_ID || cohort.pull_requests.strategy.is_cut() {
		return configured.clone();
	}

	let branches = loaded
		.configuration
		.cli
		.iter()
		.filter(|command| {
			command
				.steps
				.iter()
				.any(|step| matches!(step, CliStepDefinition::OpenReleaseRequest { .. }))
		})
		.map(|command| {
			cohort_release_branch(
				&cohort.pull_requests.branch_prefix,
				&command.name,
				&CohortSelector::Default,
			)
		})
		.collect::<Vec<_>>();

	if branches.contains(configured) {
		return configured.clone();
	}

	branches.first().unwrap_or(configured).clone()
}

/// Return the cohorts that own the targets of `changeset`.
pub(crate) fn changeset_cohorts(
	loaded: &LoadedWorkspaceConfiguration,
	changeset: &LoadedChangesetFile,
) -> BTreeSet<String> {
	changeset
		.targets
		.iter()
		.map(|target| {
			match target.kind {
				ChangesetTargetKind::Group => loaded.cohort_for_owner(&target.id),
				ChangesetTargetKind::Package => loaded.cohort_for_package(&target.id),
			}
			.to_string()
		})
		.collect()
}

/// Render a [`CohortListReport`] in the requested CLI output format.
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
#[must_use = "the rendered cohort list must be checked"]
pub fn render_cohort_list(
	report: &CohortListReport,
	format: OutputFormat,
) -> MonochangeResult<String> {
	render_cohort_list_with_handoffs(report, &[], format)
}

/// Render `report` together with the handoffs that wait for the sync.
fn render_cohort_list_with_handoffs(
	report: &CohortListReport,
	waiting_handoffs: &[WaitingHandoff],
	format: OutputFormat,
) -> MonochangeResult<String> {
	#[derive(Serialize)]
	struct Output<'a> {
		#[serde(flatten)]
		report: &'a CohortListReport,
		#[serde(skip_serializing_if = "<[_]>::is_empty")]
		waiting_handoffs: &'a [WaitingHandoff],
	}

	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			let output = Output {
				report,
				waiting_handoffs,
			};

			format.render_json_value(&output, "release cohorts")
		}
		OutputFormat::Text | OutputFormat::Markdown => {
			Ok(render_cohort_list_text(report, waiting_handoffs))
		}
	}
}

fn render_cohort_list_text(
	report: &CohortListReport,
	waiting_handoffs: &[WaitingHandoff],
) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());
	let total_pending: usize = report
		.cohorts
		.iter()
		.map(|cohort| cohort.pending_changesets.count)
		.sum();

	text.summary(
		Outcome::Neutral,
		"Release cohorts",
		&[
			plural(report.cohorts.len(), "cohort", "cohorts"),
			plural(total_pending, "pending changeset", "pending changesets"),
		],
	);

	let mut rows = vec![vec![
		TableCell::new("Cohort", Tone::Heading),
		TableCell::new("Members", Tone::Heading),
		TableCell::new("Pending", Tone::Heading),
		TableCell::new("Strategy", Tone::Heading),
		TableCell::new("Cross-cohort", Tone::Heading),
		TableCell::new("Latest", Tone::Heading),
		TableCell::new("Release branch", Tone::Heading),
	]];

	for cohort in &report.cohorts {
		let members = if cohort.members.is_empty() {
			"(none)".to_string()
		} else {
			cohort.members.join(", ")
		};
		let strategy = if cohort.strategy.is_cut() {
			"cut"
		} else {
			"rolling"
		};
		let latest = if cohort.latest { "yes" } else { "no" };

		rows.push(vec![
			TableCell::new(&cohort.id, Tone::Accent),
			TableCell::new(members, Tone::Plain),
			TableCell::new(cohort.pending_changesets.count.to_string(), Tone::Value),
			TableCell::new(strategy, Tone::Plain),
			TableCell::new(cohort.cross_cohort_bumps.as_str(), Tone::Plain),
			TableCell::new(
				latest,
				if cohort.latest {
					Tone::Success
				} else {
					Tone::Muted
				},
			),
			TableCell::new(&cohort.release_branch, Tone::Muted),
		]);
	}

	text.section("Cohorts", Some(report.cohorts.len()));
	text.table(&rows);

	let pending_lines: Vec<String> = report
		.cohorts
		.iter()
		.filter(|cohort| !cohort.pending_changesets.paths.is_empty())
		.map(|cohort| {
			format!(
				"{}: {}",
				cohort.id,
				cohort.pending_changesets.paths.join(", ")
			)
		})
		.collect();

	if !pending_lines.is_empty() {
		text.section("Pending changesets", Some(total_pending));
		text.list(pending_lines, usize::MAX);
	}

	let waiting_lines = waiting_handoffs
		.iter()
		.map(|handoff| {
			format!(
				"{}: {} from {}",
				handoff.cohort, handoff.path, handoff.release
			)
		})
		.collect::<Vec<_>>();

	if !waiting_lines.is_empty() {
		text.section(
			"Handoffs waiting for the sync pull request",
			Some(waiting_lines.len()),
		);
		text.list(waiting_lines, usize::MAX);
	}

	text.render()
}

/// Dispatch `monochange cohorts <subcommand>`.
pub(crate) async fn run_cohorts_subcommand(
	root: &Path,
	matches: &clap::ArgMatches,
) -> MonochangeResult<String> {
	let loaded = load_workspace_configuration_with_cohorts(root)?;
	let output_format = |matches: &clap::ArgMatches| {
		matches
			.get_one::<String>("format")
			.map_or(Ok(OutputFormat::Text), |value| parse_output_format(value))
	};

	match matches.subcommand() {
		Some(("list", list_matches)) => {
			let format = output_format(list_matches)?;
			let report = build_cohort_list_report(root, &loaded).await?;
			let unsynced = collect_unsynced_published_releases_for_plan(root, &loaded).await?;
			let waiting = waiting_handoffs(root, &loaded, &unsynced).await?;

			render_cohort_list_with_handoffs(&report, &waiting, format)
		}

		Some(("affected", affected_matches)) => {
			let format = output_format(affected_matches)?;
			let since = affected_matches
				.get_one::<String>("since")
				.map_or("", String::as_str);
			let report = build_affected_cohorts_report(root, &loaded, since).await?;

			render_affected_cohorts(&report, format)
		}

		_ => {
			Err(MonochangeError::Config(
				"expected a `monochange cohorts list` or `monochange cohorts affected` subcommand"
					.to_string(),
			))
		}
	}
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
