//! End-to-end CLI integration tests for release cohort configuration parsing,
//! structural validation, `monochange cohorts list`, and formatter ordering.

use std::path::Path;
use std::process::Command;
use std::process::Output;

use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::get_cargo_bin;
use rstest::rstest;

fn run_monochange(root: &Path, args: &[&str]) -> Output {
	Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env_remove("RUST_LOG")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn stdout_str(output: &Output) -> String {
	String::from_utf8(output.stdout.clone())
		.unwrap_or_else(|error| panic!("stdout was not UTF-8: {error}"))
}

fn stderr_str(output: &Output) -> String {
	String::from_utf8(output.stderr.clone())
		.unwrap_or_else(|error| panic!("stderr was not UTF-8: {error}"))
}

#[test]
fn cohorts_list_help_works_without_configuration() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let output = run_monochange(tempdir.path(), &["cohorts", "list", "--help"]);

	assert!(
		output.status.success(),
		"cohorts list --help should succeed\nstderr:\n{}",
		stderr_str(&output)
	);
	insta::assert_snapshot!(stdout_str(&output));
}

#[test]
fn cohorts_list_json_and_text_inspect_valid_rolling_cohorts() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-rolling-and-groups",
	);

	let json_output = run_monochange(tempdir.path(), &["cohorts", "list", "--format", "json"]);
	assert!(
		json_output.status.success(),
		"cohorts list --format json should succeed\nstderr:\n{}",
		stderr_str(&json_output)
	);
	let parsed: serde_json::Value = serde_json::from_str(&stdout_str(&json_output))
		.unwrap_or_else(|error| panic!("parse cohorts list JSON: {error}"));
	insta::assert_json_snapshot!("cohorts_list_valid_rolling_json", parsed);

	let text_output = run_monochange(tempdir.path(), &["cohorts", "list"]);
	assert!(
		text_output.status.success(),
		"cohorts list should succeed\nstderr:\n{}",
		stderr_str(&text_output)
	);
	insta::assert_snapshot!("cohorts_list_valid_rolling_text", stdout_str(&text_output));
}

#[test]
fn cohorts_list_json_inspects_valid_cut_cohorts_and_no_cohorts_baseline() {
	let cut_dir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-cut-overrides");
	let cut_output = run_monochange(cut_dir.path(), &["cohorts", "list", "--format", "json"]);
	assert!(
		cut_output.status.success(),
		"cohorts list --format json should succeed for cut cohorts\nstderr:\n{}",
		stderr_str(&cut_output)
	);
	let cut_parsed: serde_json::Value = serde_json::from_str(&stdout_str(&cut_output))
		.unwrap_or_else(|error| panic!("parse cut cohorts list JSON: {error}"));
	insta::assert_json_snapshot!("cohorts_list_valid_cut_overrides_json", cut_parsed);

	let single_cut_dir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-single-cut-and-rolling",
	);
	let single_cut_output = run_monochange(
		single_cut_dir.path(),
		&["cohorts", "list", "--format", "json"],
	);
	assert!(
		single_cut_output.status.success(),
		"cohorts list --format json should succeed for single-cut + rolling\nstderr:\n{}",
		stderr_str(&single_cut_output)
	);
	let single_cut_parsed: serde_json::Value =
		serde_json::from_str(&stdout_str(&single_cut_output))
			.unwrap_or_else(|error| panic!("parse single-cut cohorts list JSON: {error}"));
	insta::assert_json_snapshot!(
		"cohorts_list_valid_single_cut_and_rolling_json",
		single_cut_parsed
	);

	let legacy_dir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-no-cohorts");
	let legacy_output = run_monochange(legacy_dir.path(), &["cohorts", "list", "--format", "json"]);
	assert!(
		legacy_output.status.success(),
		"cohorts list --format json should succeed without cohorts\nstderr:\n{}",
		stderr_str(&legacy_output)
	);
	let legacy_parsed: serde_json::Value = serde_json::from_str(&stdout_str(&legacy_output))
		.unwrap_or_else(|error| panic!("parse legacy cohorts list JSON: {error}"));
	insta::assert_json_snapshot!("cohorts_list_no_cohorts_json", legacy_parsed);
}

/// Render one invocation as a snapshot-friendly block of status and streams,
/// without the trailing whitespace clap adds to long help.
fn invocation_report(root: &Path, args: &[&str]) -> String {
	let output = run_monochange(root, args);

	format!(
		"success: {}\n----- stdout -----\n{}\n----- stderr -----\n{}",
		output.status.success(),
		stdout_str(&output),
		stderr_str(&output)
	)
	.replace(&root.display().to_string(), "<WORKSPACE>")
	.lines()
	.map(str::trim_end)
	.collect::<Vec<_>>()
	.join("\n")
}

#[rstest]
#[case::run_default("run_default", &["cohorts"])]
#[case::run_with_input("run_with_input", &["cohorts", "--team", "platform"])]
#[case::run_alias("run_alias", &["run", "cohorts"])]
#[case::command_help("command_help", &["cohorts", "--help"])]
#[case::help_command("help_command", &["help", "cohorts"])]
#[case::list_is_not_an_input("list_is_not_an_input", &["cohorts", "list"])]
fn existing_cohorts_workflow_keeps_its_command_without_declared_cohorts(
	#[case] name: &str,
	#[case] args: &[&str],
) {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-no-cohorts-cli-workflow",
	);

	insta::assert_snapshot!(
		format!("existing_cohorts_workflow_{name}"),
		invocation_report(tempdir.path(), args)
	);
}

#[rstest]
#[case::list("list", &["cohorts", "list"])]
#[case::bare("bare", &["cohorts"])]
#[case::command_help("command_help", &["cohorts", "--help"])]
#[case::run_alias("run_alias", &["run", "cohorts"])]
fn declared_cohorts_keep_the_builtin_command_over_a_cohorts_workflow(
	#[case] name: &str,
	#[case] args: &[&str],
) {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-cohorts-cli-workflow",
	);

	insta::assert_snapshot!(
		format!("declared_cohorts_with_workflow_{name}"),
		invocation_report(tempdir.path(), args)
	);
}

#[rstest]
#[case::legacy_workflow("legacy_workflow", "cohorts/valid-no-cohorts-cli-workflow")]
#[case::declared_cohorts("declared_cohorts", "cohorts/valid-cohorts-cli-workflow")]
#[case::no_workflow("no_workflow", "cohorts/valid-no-cohorts")]
fn root_help_lists_the_cohorts_command_that_runs(#[case] name: &str, #[case] fixture: &str) {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), fixture);
	let help = run_monochange(tempdir.path(), &["--help"]);
	let cohorts_rows = stdout_str(&help)
		.lines()
		.filter(|line| line.trim_start().starts_with("cohorts "))
		.collect::<Vec<_>>()
		.join("\n");

	insta::assert_snapshot!(format!("root_help_cohorts_rows_{name}"), cohorts_rows);
}

#[test]
fn no_cohorts_workspace_passes_validate_and_dry_run_prepare() {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-no-cohorts");

	let validate = run_monochange(tempdir.path(), &["step", "validate"]);
	assert!(
		validate.status.success(),
		"validate must succeed without cohorts\nstderr:\n{}",
		stderr_str(&validate)
	);

	let prepare = run_monochange(
		tempdir.path(),
		&["step", "prepare-release", "--dry-run", "--format", "json"],
	);
	assert!(
		prepare.status.success(),
		"prepare-release --dry-run must succeed without cohorts\nstderr:\n{}",
		stderr_str(&prepare)
	);
}

#[rstest]
#[case::rolling("rolling", "cohorts/valid-rolling-and-groups")]
#[case::cut("cut", "cohorts/valid-cut-overrides")]
fn cohorts_pass_validate_and_prepare_requires_a_selector(
	#[case] strategy: &str,
	#[case] fixture: &str,
) {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), fixture);
	let validate = run_monochange(tempdir.path(), &["step", "validate"]);
	assert!(
		validate.status.success(),
		"{strategy} cohorts must pass validate\nstderr:\n{}",
		stderr_str(&validate)
	);

	let prepare = run_monochange(
		tempdir.path(),
		&["step", "prepare-release", "--dry-run", "--format", "json"],
	);
	assert!(!prepare.status.success());
	insta::assert_snapshot!(
		format!("prepare_{strategy}_cohorts_requires_selector"),
		stderr_str(&prepare)
	);
}

#[rstest]
#[case::reserved_default("cohorts/invalid-id-reserved-default")]
#[case::unknown_pr_repo_key("cohorts/invalid-unknown-pr-repo-key")]
#[case::invariant_1_overlap("cohorts/invalid-invariant-1-overlap")]
#[case::invariant_2_group_member_default("cohorts/invalid-invariant-2-group-member-default")]
#[case::invariant_2_group_member("cohorts/invalid-invariant-2-group-member-other-cohort")]
#[case::invariant_3_cargo_workspace_version("cohorts/invalid-invariant-3-cargo-workspace-version")]
#[case::invariant_3_shared_versioned_files("cohorts/invalid-invariant-3-shared-versioned-files")]
#[case::invariant_3_shared_versioned_files_glob(
	"cohorts/invalid-invariant-3-shared-versioned-files-glob"
)]
#[case::invariant_4_shared_changelog("cohorts/invalid-invariant-4-shared-changelog")]
#[case::invariant_4_release_output("cohorts/invalid-invariant-4-release-output-shared-path")]
#[case::invariant_4_append_output("cohorts/invalid-invariant-4-append-output-cross-cohort")]
#[case::invariant_6_multiple_latest("cohorts/invalid-invariant-6-multiple-latest")]
#[case::invariant_7_cut_branch_collision("cohorts/invalid-invariant-7-cut-branch-collision")]
#[case::invariant_7_default_cut_collision("cohorts/invalid-invariant-7-default-cut-collision")]
fn structural_config_errors_block_validate_list_and_prepare(#[case] fixture: &str) {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), fixture);
	let slug = fixture
		.strip_prefix("cohorts/")
		.unwrap_or(fixture)
		.replace('-', "_");

	let validate = run_monochange(tempdir.path(), &["step", "validate"]);
	assert!(
		!validate.status.success(),
		"validate must fail structurally for {fixture}"
	);
	let validate_stderr =
		stderr_str(&validate).replace(&tempdir.path().display().to_string(), "<WORKSPACE>");
	insta::assert_snapshot!(format!("structural_validate_{slug}"), validate_stderr);

	let list = run_monochange(tempdir.path(), &["cohorts", "list", "--format", "json"]);
	assert!(
		!list.status.success(),
		"cohorts list must also reject structurally invalid config {fixture}"
	);

	let prepare = run_monochange(
		tempdir.path(),
		&[
			"step",
			"prepare-release",
			"--cohort",
			"all",
			"--dry-run",
			"--format",
			"json",
		],
	);
	assert!(
		!prepare.status.success(),
		"prepare-release must not plan structurally invalid config {fixture}"
	);
	assert_eq!(
		stderr_str(&prepare).lines().next(),
		stderr_str(&list).lines().next(),
		"both commands must report the same error"
	);
}

/// The guide's setup example must stay copyable: the fixture holds the same
/// tables, and the commands the guide lists accept them.
#[test]
fn documented_rolling_cohort_setup_passes_the_documented_checks() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-documented-rolling-setup",
	);
	let skill = run_monochange(tempdir.path(), &["skill", "read", "configuration"]);
	let skill_text = stdout_str(&skill);
	let documented_setup = skill_text
		.split_once("### Set up independent release pull requests")
		.and_then(|(_, section)| section.split_once("```toml\n"))
		.and_then(|(_, example)| example.split_once("```"))
		.map(|(example, _)| example)
		.expect("the configuration skill should show a cohort setup example");
	let fixture_config = std::fs::read_to_string(tempdir.path().join("monochange.toml"))
		.unwrap_or_else(|error| panic!("read fixture config: {error}"));
	assert!(
		fixture_config.contains(documented_setup),
		"copy the documented cohort setup into the fixture:\n{documented_setup}"
	);

	let validate = run_monochange(tempdir.path(), &["step", "validate"]);
	assert!(
		validate.status.success(),
		"the documented setup must pass validate\nstderr:\n{}",
		stderr_str(&validate)
	);

	let list = run_monochange(tempdir.path(), &["cohorts", "list", "--format", "json"]);
	assert!(
		list.status.success(),
		"cohorts list must accept the documented setup\nstderr:\n{}",
		stderr_str(&list)
	);
	let cohorts: serde_json::Value = serde_json::from_str(&stdout_str(&list))
		.unwrap_or_else(|error| panic!("parse cohorts list JSON: {error}"));
	insta::assert_json_snapshot!("cohorts_list_documented_rolling_setup_json", cohorts);

	let preview = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "all", "--format", "json"],
	);
	assert!(
		preview.status.success(),
		"preview --cohort all must accept the documented setup\nstderr:\n{}",
		stderr_str(&preview)
	);
}

#[test]
fn config_command_exposes_declared_cohorts_opt_in_and_skill_documents_cohorts() {
	let legacy_dir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-no-cohorts");
	let legacy_config = run_monochange(legacy_dir.path(), &["config", "--format", "json"]);
	assert!(
		legacy_config.status.success(),
		"config --format json should succeed without cohorts\nstderr:\n{}",
		stderr_str(&legacy_config)
	);
	let legacy_parsed: serde_json::Value = serde_json::from_str(&stdout_str(&legacy_config))
		.unwrap_or_else(|error| panic!("parse legacy config json: {error}"));
	assert!(legacy_parsed["config"].get("cohorts").is_none());

	let cut_dir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-cut-overrides");
	let cut_config = run_monochange(cut_dir.path(), &["config", "--format", "json"]);
	assert!(
		cut_config.status.success(),
		"config --format json should succeed with cohorts\nstderr:\n{}",
		stderr_str(&cut_config)
	);
	let cut_parsed: serde_json::Value = serde_json::from_str(&stdout_str(&cut_config))
		.unwrap_or_else(|error| panic!("parse cut config json: {error}"));
	let cohorts = cut_parsed["config"]["cohorts"]
		.as_array()
		.expect("config.cohorts should be included when cohorts are declared");
	assert_eq!(cohorts.len(), 2);
	assert_eq!(cohorts[0]["id"], "runtime");
	assert_eq!(cohorts[1]["id"], "sdk");
	assert_eq!(cohorts[1]["cross_cohort_bumps"], "error");

	let config_help = run_monochange(cut_dir.path(), &["config", "--help"]);
	assert!(config_help.status.success());
	assert!(stdout_str(&config_help).contains("monochange cohorts list --format json"));

	let skill = run_monochange(cut_dir.path(), &["skill", "read", "configuration"]);
	assert!(
		skill.status.success(),
		"skill read configuration should succeed\nstderr:\n{}",
		stderr_str(&skill)
	);
	let skill_text = stdout_str(&skill);
	assert!(skill_text.contains("cross_cohort_bumps"));
	assert!(skill_text.contains("monochange cohorts list --format json"));
	assert!(skill_text.contains("Run `monochange format` to sort cohort tables and members, then `monochange format --check` to verify."));

	let format_help = run_monochange(cut_dir.path(), &["format", "--help"]);
	assert!(format_help.status.success());
	let format_help_text = stdout_str(&format_help);
	assert!(format_help_text.contains("cohort tables by id"));
	assert!(format_help_text.contains("cohort members"));
}
