//! Release cohort inspection (`monochange cohorts list`), selector
//! validation, all-cohort dry-run rendering, and interim guard helpers.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::cohort_interim_guard_errors;
use monochange_config::load_declared_cohorts;
use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::ChangesetTargetKind;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ReleaseManifest;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::CrossCohortBumps;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use serde::Serialize;

use crate::OutputFormat;
use crate::changesets::discover_changeset_paths;
use crate::changesets::load_diagnostic_changesets_with_cohorts;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;
use crate::parse_output_format;
use crate::root_relative;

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

/// Fail closed before L5 whenever a hosted write (hosted `CommitRelease` or
/// non-dry-run `OpenReleaseRequest`) runs in a workspace with declared release
/// cohorts, preventing cohort releases from targeting a shared release PR.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] when cohorts are configured and
/// `dry_run` is false.
pub(crate) fn enforce_hosted_release_write_guard(
	loaded: &LoadedWorkspaceConfiguration,
	step_name: &str,
	dry_run: bool,
) -> MonochangeResult<()> {
	if !loaded.has_cohorts() || dry_run {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"{step_name} cannot perform hosted release PR writes for release cohorts yet (planned for L5) so cohort releases do not target a shared release pull request; run with `--dry-run` or wait for L5"
	)))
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
/// This command intentionally runs without enforcing the L3 interim planning
/// guards so valid `[cohort.*]` configuration can be inspected before scoped
/// planning lands.
///
/// # Errors
///
/// Returns an error if pending `.changeset/*.md` files cannot be read or fail
/// changeset parsing/target resolution.
#[must_use = "the cohort list report must be checked"]
pub fn build_cohort_list_report(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
) -> MonochangeResult<CohortListReport> {
	let changeset_paths = discover_changeset_paths(root, true)?;
	let mut pending_by_cohort = BTreeMap::<String, BTreeSet<String>>::new();

	if !changeset_paths.is_empty() {
		let loaded_changesets = load_diagnostic_changesets_with_cohorts(
			root,
			&loaded.configuration,
			&loaded.cohorts,
			&changeset_paths,
		)?;

		for changeset in loaded_changesets {
			let relative_path = root_relative(root, &changeset.path)
				.to_string_lossy()
				.replace('\\', "/");

			for target in &changeset.targets {
				let cohort_id = match target.kind {
					ChangesetTargetKind::Group => loaded.cohort_for_owner(&target.id),
					ChangesetTargetKind::Package => loaded.cohort_for_package(&target.id),
				};

				pending_by_cohort
					.entry(cohort_id.to_string())
					.or_default()
					.insert(relative_path.clone());
			}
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
				release_branch: cohort.release_branch.clone(),
				strategy: cohort.pull_requests.strategy,
				cross_cohort_bumps: cohort.cross_cohort_bumps,
				latest: cohort.latest,
			}
		})
		.collect();

	Ok(CohortListReport { cohorts })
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
	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(report, "release cohorts")
		}
		OutputFormat::Text | OutputFormat::Markdown => Ok(render_cohort_list_text(report)),
	}
}

fn render_cohort_list_text(report: &CohortListReport) -> String {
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

	text.render()
}

/// Dispatch `monochange cohorts <subcommand>`.
pub(crate) fn run_cohorts_subcommand(
	root: &Path,
	matches: &clap::ArgMatches,
) -> MonochangeResult<String> {
	let loaded = load_workspace_configuration_with_cohorts(root)?;
	let Some(list_matches) = matches.subcommand_matches("list") else {
		return Err(MonochangeError::Config(
			"expected `monochange cohorts list` subcommand".to_string(),
		));
	};
	let format = list_matches
		.get_one::<String>("format")
		.map_or(Ok(OutputFormat::Text), |value| parse_output_format(value))?;
	let report = build_cohort_list_report(root, &loaded)?;

	render_cohort_list(&report, format)
}

/// Collect L3 interim cohort guard errors for workspace validation without
/// hiding structural config errors.
pub(crate) fn collect_cohort_interim_guard_errors(
	root: &Path,
	configuration: &WorkspaceConfiguration,
) -> Vec<String> {
	match load_declared_cohorts(root) {
		Ok(cohorts) => cohort_interim_guard_errors(configuration, &cohorts),
		Err(error) => vec![error.render()],
	}
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
