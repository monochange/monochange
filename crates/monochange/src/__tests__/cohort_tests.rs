use std::path::PathBuf;

use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::cohort::CrossCohortBumps;
use monochange_test_helpers::fs::fixture_path_from;

use super::*;

fn cohort_fixture(name: &str) -> PathBuf {
	fixture_path_from(env!("CARGO_MANIFEST_DIR"), &format!("cohorts/{name}"))
}

#[test]
fn build_cohort_list_report_maps_members_pending_changesets_branches_and_latest() {
	let root = cohort_fixture("valid-rolling-and-groups");
	let loaded = load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let report = build_cohort_list_report(&root, &loaded)
		.unwrap_or_else(|error| panic!("build cohort list report: {error}"));

	assert_eq!(report.cohorts.len(), 3);

	assert_eq!(report.cohorts[0].id, "default");
	assert_eq!(report.cohorts[0].members, vec!["docs"]);
	assert_eq!(report.cohorts[0].pending_changesets.count, 1);
	assert_eq!(
		report.cohorts[0].pending_changesets.paths,
		vec![".changeset/docs-change.md"]
	);
	assert_eq!(
		report.cohorts[0].release_branch,
		"monochange/release/release"
	);
	assert_eq!(
		report.cohorts[0].strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(
		report.cohorts[0].cross_cohort_bumps,
		CrossCohortBumps::Handoff
	);
	assert!(!report.cohorts[0].latest);

	assert_eq!(report.cohorts[1].id, "backend");
	assert_eq!(report.cohorts[1].members, vec!["api", "worker"]);
	assert_eq!(report.cohorts[1].pending_changesets.count, 1);
	assert_eq!(
		report.cohorts[1].pending_changesets.paths,
		vec![".changeset/api-change.md"]
	);
	assert_eq!(
		report.cohorts[1].release_branch,
		"monochange/release/backend"
	);
	assert_eq!(
		report.cohorts[1].cross_cohort_bumps,
		CrossCohortBumps::Handoff
	);
	assert!(!report.cohorts[1].latest);

	assert_eq!(report.cohorts[2].id, "sdk");
	assert_eq!(report.cohorts[2].members, vec!["sdk"]);
	assert_eq!(report.cohorts[2].pending_changesets.count, 1);
	assert_eq!(
		report.cohorts[2].pending_changesets.paths,
		vec![".changeset/sdk-change.md"]
	);
	assert_eq!(report.cohorts[2].release_branch, "monochange/release/sdk");
	assert_eq!(
		report.cohorts[2].cross_cohort_bumps,
		CrossCohortBumps::Error
	);
	assert!(report.cohorts[2].latest);

	let rendered_json = render_cohort_list(&report, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("render json: {error}"));
	let parsed: serde_json::Value =
		serde_json::from_str(&rendered_json).unwrap_or_else(|error| panic!("parse json: {error}"));
	assert_eq!(parsed["cohorts"][2]["id"], "sdk");
	assert_eq!(parsed["cohorts"][2]["latest"], true);
	assert_eq!(parsed["cohorts"][2]["cross_cohort_bumps"], "error");
	assert_eq!(parsed["cohorts"][0]["cross_cohort_bumps"], "handoff");
	assert_eq!(parsed["cohorts"][2]["pending_changesets"]["count"], 1);

	let rendered_min = render_cohort_list(&report, OutputFormat::JsonMin)
		.unwrap_or_else(|error| panic!("render json-min: {error}"));
	assert!(!rendered_min.contains('\n'));

	let rendered_text = render_cohort_list(&report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render text: {error}"));
	assert!(rendered_text.contains("Release cohorts"));
	assert!(rendered_text.contains("backend"));
	assert!(rendered_text.contains(".changeset/sdk-change.md"));
}

#[test]
fn build_cohort_list_report_handles_empty_changesets_and_cut_cohorts() {
	let root = cohort_fixture("valid-all-assigned");
	let loaded = load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("load valid-all-assigned: {error}"));
	let report = build_cohort_list_report(&root, &loaded)
		.unwrap_or_else(|error| panic!("build cohort list report: {error}"));

	assert_eq!(report.cohorts.len(), 2);
	assert_eq!(report.cohorts[0].pending_changesets.count, 0);
	assert!(report.cohorts[0].pending_changesets.paths.is_empty());

	let rendered_text = render_cohort_list(&report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render text: {error}"));
	assert!(!rendered_text.contains("Pending changesets"));

	let cut_root = cohort_fixture("valid-cut-overrides");
	let cut_loaded = load_workspace_configuration_with_cohorts(&cut_root)
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));
	let cut_report = build_cohort_list_report(&cut_root, &cut_loaded)
		.unwrap_or_else(|error| panic!("build cut cohort list report: {error}"));

	assert_eq!(cut_report.cohorts.len(), 3);
	assert_eq!(
		cut_report.cohorts[1].release_branch,
		"release/runtime/{{ cut_id }}"
	);
	assert_eq!(
		cut_report.cohorts[1].strategy,
		ReleasePullRequestStrategy::Cut
	);
	assert_eq!(
		cut_report.cohorts[2].release_branch,
		"release/sdk/{{ cut_id }}"
	);
	assert!(cut_report.cohorts[2].latest);

	let cut_text = render_cohort_list(&cut_report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render cut text: {error}"));
	assert!(cut_text.contains("cut"));
	assert!(cut_text.contains("release/runtime/{{ cut_id }}"));

	let empty_members_report = CohortListReport {
		cohorts: vec![CohortListEntry {
			id: "default".to_string(),
			members: Vec::new(),
			pending_changesets: CohortPendingChangesets {
				count: 0,
				paths: Vec::new(),
			},
			release_branch: "monochange/release/release".to_string(),
			strategy: ReleasePullRequestStrategy::Rolling,
			cross_cohort_bumps: CrossCohortBumps::Handoff,
			latest: true,
		}],
	};
	let empty_members_text = render_cohort_list(&empty_members_report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render empty members text: {error}"));
	assert!(empty_members_text.contains("(none)"));
}

#[test]
fn interim_guards_allow_no_cohorts_and_block_declared_cohorts() {
	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	assert!(collect_cohort_interim_guard_errors(&legacy_root, &legacy.configuration).is_empty());
	assert!(enforce_cohort_planning_guards(&legacy_root, &legacy.configuration).is_ok());

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rolling = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let rolling_errors = collect_cohort_interim_guard_errors(&rolling_root, &rolling.configuration);
	assert_eq!(rolling_errors.len(), 1);
	assert!(enforce_cohort_planning_guards(&rolling_root, &rolling.configuration).is_err());

	let cut_root = cohort_fixture("valid-cut-overrides");
	let cut = load_workspace_configuration_with_cohorts(&cut_root)
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));
	let cut_errors = collect_cohort_interim_guard_errors(&cut_root, &cut.configuration);
	assert_eq!(cut_errors.len(), 2);
	let cut_err = enforce_cohort_planning_guards(&cut_root, &cut.configuration)
		.expect_err("cut cohorts must be blocked during L3");
	assert!(cut_err.render().contains("strategy = \"cut\""));
}

#[test]
fn render_config_step_includes_cohorts_only_when_declared() {
	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	let legacy_json: serde_json::Value = serde_json::from_str(
		&crate::render_config_step(&legacy_root, &legacy.configuration, OutputFormat::Json)
			.unwrap_or_else(|error| panic!("render legacy config json: {error}")),
	)
	.unwrap_or_else(|error| panic!("parse legacy config json: {error}"));
	assert!(legacy_json["config"].get("cohorts").is_none());

	let legacy_text =
		crate::render_config_step(&legacy_root, &legacy.configuration, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render legacy config text: {error}"));
	assert!(!legacy_text.contains("Release cohorts:"));

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rolling = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let rolling_json: serde_json::Value = serde_json::from_str(
		&crate::render_config_step(&rolling_root, &rolling.configuration, OutputFormat::Json)
			.unwrap_or_else(|error| panic!("render rolling config json: {error}")),
	)
	.unwrap_or_else(|error| panic!("parse rolling config json: {error}"));
	let cohorts = rolling_json["config"]["cohorts"]
		.as_array()
		.expect("cohorts array should be present when declared");
	assert_eq!(cohorts.len(), 2);
	assert_eq!(cohorts[0]["id"], "backend");
	assert_eq!(cohorts[1]["id"], "sdk");
	assert_eq!(cohorts[1]["cross_cohort_bumps"], "error");

	let rolling_text =
		crate::render_config_step(&rolling_root, &rolling.configuration, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render rolling config text: {error}"));
	assert!(rolling_text.contains("Release cohorts: 2"));
	assert!(rolling_text.contains("monochange cohorts list --format json"));
}

#[test]
fn cohorts_cli_subcommand_config_help_and_validation_issues_cover_all_entry_points() {
	let subcommand = crate::cli::build_cohorts_subcommand();
	assert_eq!(subcommand.get_name(), "cohorts");
	let matches = subcommand
		.clone()
		.try_get_matches_from(["cohorts", "list", "--format", "json"])
		.unwrap_or_else(|error| panic!("parse cohorts list args: {error}"));

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rendered = run_cohorts_subcommand(&rolling_root, &matches)
		.unwrap_or_else(|error| panic!("run_cohorts_subcommand: {error}"));
	assert!(rendered.contains("\"backend\""));
	assert!(rendered.contains("\"cross_cohort_bumps\": \"error\""));

	let root_cmd =
		crate::cli::build_command_with_cli("monochange", &monochange_core::default_cli_commands());
	assert!(
		root_cmd
			.get_subcommands()
			.any(|cmd| cmd.get_name() == "cohorts")
	);

	let config_cmd = monochange_core::CliCommandDefinition {
		name: "config".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: Vec::new(),
		dry_run: false,
	};
	let after_help = crate::cli::cli_command_after_help(&config_cmd)
		.expect("config command should include cohort after_help");
	assert!(after_help.contains("monochange cohorts list --format json"));

	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	let (legacy_warnings, legacy_errors) =
		crate::lint::collect_workspace_validation_issues(&legacy_root, &legacy.configuration);
	assert!(legacy_warnings.is_empty());
	assert!(legacy_errors.is_empty());

	let rolling = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let (rolling_warnings, rolling_errors) =
		crate::lint::collect_workspace_validation_issues(&rolling_root, &rolling.configuration);
	assert!(rolling_warnings.is_empty());
	assert_eq!(rolling_errors.len(), 1);
	assert!(rolling_errors[0].contains("cohort-scoped release planning is not available yet"));
}

#[test]
fn cohorts_workflow_owns_the_command_only_without_declared_cohorts() {
	let owns_cohorts = |fixture: &str| {
		let root = cohort_fixture(fixture);
		let cli = crate::cli::cli_commands_for_root(&root);

		crate::cli::workflow_owns_cohorts(&root, &cli)
	};

	assert!(owns_cohorts("valid-no-cohorts-cli-workflow"));
	assert!(!owns_cohorts("valid-cohorts-cli-workflow"));
	assert!(!owns_cohorts("valid-no-cohorts"));
	assert!(!owns_cohorts("valid-rolling-and-groups"));
}

#[test]
fn cohorts_snapshot_describes_the_command_that_runs() {
	let cohorts_subcommands = |fixture: &str| {
		let root = cohort_fixture(fixture);
		let cli = crate::cli::cli_commands_for_root(&root);
		let command =
			crate::cli::build_snapshot_command("monochange", &root, &cli, &["cohorts".to_string()]);

		command
			.find_subcommand("cohorts")
			.expect("cohorts command should exist")
			.get_subcommands()
			.map(|subcommand| subcommand.get_name().to_string())
			.collect::<Vec<_>>()
	};

	assert!(cohorts_subcommands("valid-no-cohorts-cli-workflow").is_empty());
	assert_eq!(
		cohorts_subcommands("valid-cohorts-cli-workflow"),
		vec!["list"]
	);
}
