//! Read-only release cohort inspection (`monochange cohorts list`) and L3
//! interim guard enforcement helpers.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::cohort_interim_guard_errors;
use monochange_config::load_declared_cohorts;
use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_config::validate_cohort_interim_guards;
use monochange_core::ChangesetTargetKind;
use monochange_core::MonochangeResult;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::CrossCohortBumps;
use serde::Serialize;

use crate::OutputFormat;
use crate::changesets::discover_changeset_paths;
use crate::changesets::load_diagnostic_changesets;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;
use crate::parse_output_format;
use crate::root_relative;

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
		let loaded_changesets =
			load_diagnostic_changesets(root, &loaded.configuration, &changeset_paths)?;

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

	let mut rows = Vec::with_capacity(report.cohorts.len() + 1);
	rows.push(vec![
		TableCell::new("Cohort", Tone::Heading),
		TableCell::new("Members", Tone::Heading),
		TableCell::new("Pending", Tone::Heading),
		TableCell::new("Strategy", Tone::Heading),
		TableCell::new("Cross-cohort", Tone::Heading),
		TableCell::new("Latest", Tone::Heading),
		TableCell::new("Release branch", Tone::Heading),
	]);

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
		return Err(monochange_core::MonochangeError::Config(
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

/// Enforce L3 interim cohort guards before release planning begins.
pub(crate) fn enforce_cohort_planning_guards(
	root: &Path,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<()> {
	let cohorts = load_declared_cohorts(root)?;
	validate_cohort_interim_guards(configuration, &cohorts)
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
