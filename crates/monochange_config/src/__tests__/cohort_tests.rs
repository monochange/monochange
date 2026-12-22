use monochange_core::ProviderPullRequestBodyStyle;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::cohort::CrossCohortBumps;
use monochange_test_helpers::fs::fixture_path_from;
use rstest::rstest;

use super::*;
use crate::load_workspace_configuration_with_cohorts;
use crate::validate_workspace;

fn cohort_fixture(name: &str) -> PathBuf {
	fixture_path_from(env!("CARGO_MANIFEST_DIR"), &format!("cohorts/{name}"))
}

#[test]
fn loads_valid_rolling_cohorts_with_groups_and_pr_overrides() {
	let loaded =
		load_workspace_configuration_with_cohorts(&cohort_fixture("valid-rolling-and-groups"))
			.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));

	assert!(loaded.has_cohorts());
	assert_eq!(loaded.cohorts.len(), 2);
	assert_eq!(loaded.cohort_for_owner("api"), "backend");
	assert_eq!(loaded.cohort_for_owner("worker"), "backend");
	assert_eq!(loaded.cohort_for_owner("sdk"), "sdk");
	assert_eq!(loaded.cohort_for_owner("docs"), "default");
	assert_eq!(loaded.cohort_for_package("js"), "sdk");
	assert_eq!(loaded.cohort_for_package("swift"), "sdk");

	assert_eq!(loaded.cohort_for_package("docs"), "default");

	assert_eq!(loaded.resolved_cohorts.len(), 3);

	let default_cohort = &loaded.resolved_cohorts[0];
	assert_eq!(default_cohort.id, "default");
	assert_eq!(default_cohort.members, vec!["docs"]);
	assert_eq!(
		default_cohort.pull_requests.strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(default_cohort.release_branch, "monochange/release/release");
	assert!(!default_cohort.latest);
	assert_eq!(default_cohort.cross_cohort_bumps, CrossCohortBumps::Handoff);

	let backend = &loaded.resolved_cohorts[1];
	assert_eq!(backend.id, "backend");
	assert_eq!(backend.members, vec!["api", "worker"]);
	assert_eq!(backend.pull_requests.title, "chore(release): backend");
	assert_eq!(
		backend.pull_requests.commit_subject.as_deref(),
		Some("chore(release): prepare backend")
	);
	assert_eq!(backend.pull_requests.labels, vec!["release", "backend"]);
	assert!(backend.pull_requests.auto_merge);
	assert!(backend.pull_requests.verified_commits);

	assert_eq!(
		backend.pull_requests.body_style,
		ProviderPullRequestBodyStyle::Summary
	);
	assert_eq!(backend.pull_requests.max_body_chars, Some(8000));
	assert_eq!(backend.pull_requests.branch_prefix, "monochange/release");
	assert_eq!(backend.pull_requests.base, "main");
	assert_eq!(backend.release_branch, "monochange/release/backend");
	assert!(!backend.latest);

	let sdk = &loaded.resolved_cohorts[2];
	assert_eq!(sdk.id, "sdk");
	assert_eq!(sdk.members, vec!["sdk"]);
	assert_eq!(sdk.release_branch, "monochange/release/sdk");
	assert!(sdk.latest, "primary group owner should make sdk latest");
	assert_eq!(sdk.cross_cohort_bumps, CrossCohortBumps::Error);

	// L4 removes the rolling planning guard; rolling cohorts pass validation.
	assert!(loaded.interim_guard_errors().is_empty());
	assert!(loaded.validate_interim_guards().is_ok());
	assert_eq!(loaded.cohort_for_target("sdk"), "sdk");
	assert_eq!(loaded.cohort_for_target("js"), "sdk");
	assert_eq!(loaded.cohort_for_target("api"), "backend");
	assert_eq!(loaded.cohort_for_target("docs"), "default");
	assert_eq!(
		loaded.valid_concrete_cohort_ids(),
		vec!["default", "backend", "sdk"]
	);

	validate_workspace(&cohort_fixture("valid-rolling-and-groups")).unwrap_or_else(|error| {
		panic!("validate_workspace must succeed for valid rolling cohorts in L4: {error}")
	});
}

#[test]
fn loads_valid_cut_overrides_and_reports_cut_interim_guard() {
	let loaded = load_workspace_configuration_with_cohorts(&cohort_fixture("valid-cut-overrides"))
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));

	assert_eq!(loaded.resolved_cohorts.len(), 3);
	assert_eq!(loaded.resolved_cohorts[0].id, "default");
	assert_eq!(loaded.resolved_cohorts[0].members, vec!["docs"]);
	assert_eq!(
		loaded.resolved_cohorts[0].pull_requests.strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(
		loaded.resolved_cohorts[0].release_branch,
		"monochange/release/release"
	);
	assert!(!loaded.resolved_cohorts[0].latest);

	assert_eq!(loaded.resolved_cohorts[1].id, "runtime");
	assert_eq!(loaded.resolved_cohorts[1].members, vec!["engine"]);
	assert_eq!(
		loaded.resolved_cohorts[1].pull_requests.strategy,
		ReleasePullRequestStrategy::Cut
	);
	assert_eq!(
		loaded.resolved_cohorts[1].release_branch,
		"release/runtime/{{ cut_id }}"
	);
	assert!(!loaded.resolved_cohorts[1].latest);

	assert_eq!(loaded.resolved_cohorts[2].id, "sdk");
	assert_eq!(loaded.resolved_cohorts[2].members, vec!["bindings"]);
	assert_eq!(
		loaded.resolved_cohorts[2].pull_requests.strategy,
		ReleasePullRequestStrategy::Cut
	);
	assert_eq!(
		loaded.resolved_cohorts[2].release_branch,
		"release/sdk/{{ cut_id }}"
	);
	assert!(loaded.resolved_cohorts[2].latest);

	let guard_errors = loaded.interim_guard_errors();
	assert_eq!(guard_errors.len(), 1);
	assert!(guard_errors[0].contains("do not support `strategy = \"cut\"` yet"));
	assert!(guard_errors[0].contains("[cohort.runtime.pull_requests]"));
	assert!(guard_errors[0].contains("[cohort.sdk.pull_requests]"));
}

#[test]
fn cut_cohorts_without_explicit_source_template_default_to_cohort_placeholder() {
	let loaded =
		load_workspace_configuration_with_cohorts(&cohort_fixture("valid-cut-default-templates"))
			.unwrap_or_else(|error| panic!("load valid-cut-default-templates: {error}"));

	assert_eq!(loaded.resolved_cohorts.len(), 3);
	assert_eq!(
		loaded.resolved_cohorts[0].release_branch,
		"release/default/{{ cut_id }}"
	);
	assert_eq!(
		loaded.resolved_cohorts[1].release_branch,
		"release/backend/{{ cut_id }}"
	);
	assert_eq!(
		loaded.resolved_cohorts[2].release_branch,
		"release/frontend/{{ cut_id }}"
	);
	assert!(
		loaded.resolved_cohorts[0].latest,
		"without a primary owner, default should be latest"
	);

	let guard_errors = loaded.interim_guard_errors();
	assert_eq!(guard_errors.len(), 1);
	assert!(guard_errors[0].contains("[source.pull_requests]"));
}

#[test]
fn single_cut_default_and_rolling_named_cohort_preserves_default_cut_branch() {
	let loaded =
		load_workspace_configuration_with_cohorts(&cohort_fixture("valid-single-cut-and-rolling"))
			.unwrap_or_else(|error| panic!("load valid-single-cut-and-rolling: {error}"));

	assert_eq!(loaded.resolved_cohorts.len(), 2);
	assert_eq!(loaded.resolved_cohorts[0].id, "default");
	assert_eq!(loaded.resolved_cohorts[0].members, vec!["core"]);
	assert_eq!(
		loaded.resolved_cohorts[0].pull_requests.strategy,
		ReleasePullRequestStrategy::Cut
	);
	assert_eq!(
		loaded.resolved_cohorts[0].release_branch,
		"release/{{ cut_id }}"
	);
	assert!(loaded.resolved_cohorts[0].latest);

	assert_eq!(loaded.resolved_cohorts[1].id, "app");
	assert_eq!(loaded.resolved_cohorts[1].members, vec!["app"]);
	assert_eq!(
		loaded.resolved_cohorts[1].pull_requests.strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(
		loaded.resolved_cohorts[1].release_branch,
		"monochange/release/app"
	);
	assert!(!loaded.resolved_cohorts[1].latest);

	let guard_errors = loaded.interim_guard_errors();
	assert_eq!(guard_errors.len(), 1);
	assert!(guard_errors[0].contains("[source.pull_requests]"));
	assert!(!guard_errors[0].contains("[cohort.app.pull_requests]"));
}

#[test]
fn omits_empty_default_when_all_owners_assigned_and_respects_explicit_latest() {
	let loaded = load_workspace_configuration_with_cohorts(&cohort_fixture("valid-all-assigned"))
		.unwrap_or_else(|error| panic!("load valid-all-assigned: {error}"));

	assert_eq!(loaded.resolved_cohorts.len(), 2);
	assert_eq!(loaded.resolved_cohorts[0].id, "backend");
	assert!(!loaded.resolved_cohorts[0].latest);
	assert_eq!(loaded.resolved_cohorts[1].id, "frontend");
	assert!(loaded.resolved_cohorts[1].latest);
}

#[test]
fn primary_cohort_can_opt_out_of_latest() {
	let loaded =
		load_workspace_configuration_with_cohorts(&cohort_fixture("valid-primary-opt-out"))
			.unwrap_or_else(|error| panic!("load valid-primary-opt-out: {error}"));

	assert_eq!(loaded.resolved_cohorts.len(), 2);
	assert!(!loaded.resolved_cohorts[0].latest);
	assert!(!loaded.resolved_cohorts[1].latest);
}

#[test]
fn no_cohorts_workspace_has_no_guards_and_default_cohort_only() {
	let loaded = load_workspace_configuration_with_cohorts(&cohort_fixture("valid-no-cohorts"))
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));

	assert!(!loaded.has_cohorts());
	assert!(loaded.cohorts.is_empty());
	assert!(loaded.interim_guard_errors().is_empty());
	assert!(loaded.validate_interim_guards().is_ok());
	assert_eq!(loaded.resolved_cohorts.len(), 1);
	assert_eq!(loaded.resolved_cohorts[0].id, "default");
	assert_eq!(loaded.resolved_cohorts[0].members, vec!["app", "core"]);
	assert_eq!(
		loaded.resolved_cohorts[0].release_branch,
		"monochange/release/release"
	);

	assert!(loaded.resolved_cohorts[0].latest);

	validate_workspace(&cohort_fixture("valid-no-cohorts"))
		.unwrap_or_else(|error| panic!("validate_workspace must succeed without cohorts: {error}"));
}

#[rstest]
#[case("invalid-id-reserved-default", "`default` is reserved")]
#[case("invalid-id-reserved-release", "`release` is reserved")]
#[case("invalid-id-reserved-all", "`all` is reserved")]
#[case("invalid-id-format", "must match `^[a-z0-9]+(?:[-_][a-z0-9]+)*$`")]
#[case("invalid-empty-members", "must declare at least one package or group")]
#[case(
	"invalid-unknown-member",
	"references unknown package or group `missing`"
)]
#[case("invalid-duplicate-member", "lists `api` more than once")]
#[case(
	"invalid-unknown-cohort-key",
	"supported keys under `[cohort.<id>]` are `members`, `latest`, `cross_cohort_bumps`, and `pull_requests`"
)]
#[case(
	"invalid-unknown-pr-repo-key",
	"`branch_prefix` is repository-wide and cannot be overridden per cohort"
)]
#[case(
	"invalid-unknown-pr-key",
	"supported keys under `[cohort.<id>.pull_requests]`"
)]
#[case(
	"invalid-unknown-cut-key",
	"supported keys under `[cohort.<id>.pull_requests.cut]`"
)]
#[case(
	"invalid-pr-empty-title",
	"[cohort.backend.pull_requests].title must not be empty"
)]
#[case(
	"invalid-pr-empty-commit-subject",
	"[cohort.backend.pull_requests].commit_subject must not be empty"
)]
#[case(
	"invalid-pr-empty-label",
	"[cohort.backend.pull_requests].labels must not include empty values"
)]
#[case(
	"invalid-pr-zero-max-body",
	"[cohort.backend.pull_requests].max_body_chars must be greater than 0"
)]
#[case(
	"invalid-pr-cut-empty-template",
	"[cohort.backend.pull_requests.cut].branch_template must not be empty"
)]
#[case(
	"invalid-pr-cut-base-collision",
	"[cohort.backend.pull_requests.cut].branch_template must not equal [source.pull_requests].base"
)]
#[case(
	"invalid-pr-cut-empty-refresh",
	"[cohort.backend.pull_requests.cut].refresh_command must not be empty"
)]
#[case(
	"invalid-invariant-1-overlap",
	"owner `api` is assigned to both cohort `backend` and cohort `frontend`"
)]
#[case(
	"invalid-invariant-2-group-member-default",
	"belongs to group `bindings`"
)]
#[case(
	"invalid-invariant-2-group-member-other-cohort",
	"group `bindings` belongs to cohort `sdk`"
)]
#[case(
	"invalid-invariant-2-group-and-member-same-cohort",
	"group `bindings` is already assigned to cohort `sdk`"
)]
#[case(
	"invalid-invariant-3-cargo-workspace-version",
	"inheriting `[workspace.package].version`"
)]
#[case(
	"invalid-invariant-3-shared-versioned-files",
	"versioned file `shared.toml` is shared across multiple cohorts"
)]
#[case(
	"invalid-invariant-3-shared-versioned-files-glob",
	"versioned file `shared/meta.toml` is shared across multiple cohorts"
)]
#[case(
	"invalid-invariant-4-shared-changelog",
	"changelog path `CHANGELOG.md` is written by multiple cohorts"
)]
#[case(
	"invalid-invariant-4-append-output-cross-cohort",
	"append-mode changelog output `combined` spans multiple cohorts"
)]
#[case(
	"invalid-invariant-4-release-output-shared-path",
	"changelog path `release-notes/{{version}}.json` is written by multiple cohorts"
)]
#[case(
	"invalid-invariant-6-multiple-latest",
	"at most one cohort may set `latest = true`"
)]
#[case(
	"invalid-invariant-7-cut-branch-collision",
	"multiple cohorts use `strategy = \"cut\"`, so cohort `backend` effective cut `branch_template`"
)]
#[case(
	"invalid-invariant-7-default-cut-collision",
	"multiple cohorts use `strategy = \"cut\"`, so `[source.pull_requests.cut].branch_template`"
)]
fn rejects_invalid_cohort_configurations(#[case] fixture: &str, #[case] expected: &str) {
	let error = load_workspace_configuration_with_cohorts(&cohort_fixture(fixture))
		.expect_err(&format!("expected {fixture} to fail cohort validation"));
	let rendered = error.render();

	assert!(
		rendered.contains(expected),
		"fixture `{fixture}` error did not contain `{expected}`:\n{rendered}"
	);
	assert!(
		rendered.contains("monochange.toml:"),
		"fixture `{fixture}` error should include a source-located diagnostic:\n{rendered}"
	);
}

#[test]
fn render_cohort_variable_handles_whitespace_and_preserves_other_placeholders() {
	assert_eq!(
		render_cohort_variable("release/{{ cohort }}/{{ cut_id }}", "backend"),
		"release/backend/{{ cut_id }}"
	);
	assert_eq!(
		render_cohort_variable("release/{{cohort}}/{{ cut_id }}", "sdk"),
		"release/sdk/{{ cut_id }}"
	);
	assert_eq!(
		render_cohort_variable("release/{{  cohort  }}/v1", "app"),
		"release/app/v1"
	);
	assert_eq!(
		render_cohort_variable("release/{{ cut_id }}", "default"),
		"release/{{ cut_id }}"
	);
	assert_eq!(
		render_cohort_variable("release/{{ unclosed", "app"),
		"release/{{ unclosed"
	);
}

#[cfg(unix)]
#[test]
fn rejects_versioned_file_shared_through_symlinked_directory_and_glob() {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/invalid-invariant-3-shared-versioned-files-glob",
	);
	std::os::unix::fs::symlink(tempdir.path().join("shared"), tempdir.path().join("alias"))
		.unwrap_or_else(|error| panic!("create directory symlink: {error}"));

	let config_path = tempdir.path().join("monochange.toml");
	let updated = fs::read_to_string(&config_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"))
		.replace("shared/meta.toml", "alias/meta.toml");
	fs::write(&config_path, updated)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));

	let error = load_workspace_configuration_with_cohorts(tempdir.path())
		.expect_err("symlinked directory alias must not bypass invariant 3");
	let rendered = error.render();
	assert!(
		rendered.contains("versioned file `shared/meta.toml` is shared across multiple cohorts"),
		"unexpected diagnostic:\n{rendered}"
	);
}

#[cfg(unix)]
#[test]
fn rejects_versioned_file_shared_through_direct_file_symlink() {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/invalid-invariant-3-shared-versioned-files-glob",
	);
	std::os::unix::fs::symlink(
		tempdir.path().join("shared/meta.toml"),
		tempdir.path().join("alias.toml"),
	)
	.unwrap_or_else(|error| panic!("create file symlink: {error}"));

	let config_path = tempdir.path().join("monochange.toml");
	let updated = fs::read_to_string(&config_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"))
		.replace("shared/meta.toml", "alias.toml");
	fs::write(&config_path, updated)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));

	let error = load_workspace_configuration_with_cohorts(tempdir.path())
		.expect_err("direct file symlink must not bypass invariant 3");
	let rendered = error.render();
	assert!(
		rendered.contains("versioned file `shared/meta.toml` is shared across multiple cohorts"),
		"unexpected diagnostic:\n{rendered}"
	);
}

#[cfg(unix)]
#[test]
fn rejects_future_changelog_shared_through_symlinked_directory() {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/invalid-invariant-4-shared-changelog",
	);
	let shared_dir = tempdir.path().join("shared");
	fs::create_dir_all(&shared_dir)
		.unwrap_or_else(|error| panic!("create shared directory: {error}"));
	std::os::unix::fs::symlink(&shared_dir, tempdir.path().join("alias"))
		.unwrap_or_else(|error| panic!("create directory symlink: {error}"));

	let config_path = tempdir.path().join("monochange.toml");
	let updated = fs::read_to_string(&config_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"))
		.replacen(
			"changelog = \"CHANGELOG.md\"",
			"changelog = \"shared/notes/CHANGELOG.md\"",
			1,
		)
		.replacen(
			"changelog = \"CHANGELOG.md\"",
			"changelog = \"alias/notes/CHANGELOG.md\"",
			1,
		);
	fs::write(&config_path, updated)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));

	let error = load_workspace_configuration_with_cohorts(tempdir.path())
		.expect_err("nonexistent changelog under symlinked directory must not bypass invariant 4");
	let rendered = error.render();
	assert!(
		rendered
			.contains("changelog path `shared/notes/CHANGELOG.md` is written by multiple cohorts"),
		"unexpected diagnostic:\n{rendered}"
	);
}

#[test]
fn load_declared_cohorts_handles_missing_and_unreadable_config() {
	let empty = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let loaded = load_declared_cohorts(empty.path())
		.unwrap_or_else(|error| panic!("missing config should return empty cohorts: {error}"));
	assert!(loaded.is_empty());

	let unreadable = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	fs::create_dir_all(unreadable.path().join("monochange.toml"))
		.unwrap_or_else(|error| panic!("create dir named monochange.toml: {error}"));
	let error = load_declared_cohorts(unreadable.path())
		.expect_err("directory at monochange.toml must return an IO error");
	assert!(
		matches!(error, MonochangeError::Io(_)),
		"expected MonochangeError::Io, got: {error:?}"
	);
}

#[test]
fn unknown_cohort_key_help_distinguishes_nested_tables_by_key_span() {
	let contents = r#"[cohort.api]
members = ["api"]
extra_cohort_key = true

[cohort.api.pull_requests]
strategy = "cut"

[cohort.api.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"
"#;
	let start = contents
		.find("extra_cohort_key")
		.expect("extra_cohort_key should exist");
	let span = start..(start + "extra_cohort_key".len());
	let help = unknown_cohort_key_help(
		contents,
		&span,
		"unknown field `extra_cohort_key`, expected one of `members`",
	)
	.expect("expected cohort key help");
	assert!(
		help.contains("supported keys under `[cohort.<id>]`"),
		"unexpected help: {help}"
	);

	let pr_contents = r#"[cohort.api]
members = ["api"]

[cohort.api.pull_requests]
strategy = "cut"
base = "main"

[cohort.api.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"
"#;
	let pr_start = pr_contents.find("base =").expect("base key should exist");
	let pr_span = pr_start..(pr_start + "base".len());
	let pr_help = unknown_cohort_key_help(
		pr_contents,
		&pr_span,
		"unknown field `base`, expected one of `strategy`",
	)
	.expect("expected repo-wide key help");
	assert!(
		pr_help.contains("`base` is repository-wide"),
		"unexpected help: {pr_help}"
	);
}

#[test]
fn find_cargo_workspace_manifest_and_path_helpers_cover_boundary_cases() {
	let workspace_root = cohort_fixture("valid-rolling-and-groups");
	let found = find_cargo_workspace_manifest(&workspace_root, &workspace_root.join("crates/api"))
		.expect("expected Cargo workspace manifest");
	assert_eq!(found, normalize_path(&workspace_root).join("Cargo.toml"));

	let no_workspace = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let pkg_dir = no_workspace.path().join("crates/solo");
	fs::create_dir_all(&pkg_dir).unwrap_or_else(|error| panic!("mkdir: {error}"));
	fs::write(
		pkg_dir.join("Cargo.toml"),
		"[package]\nname = \"solo\"\nversion = \"0.1.0\"\n",
	)
	.unwrap_or_else(|error| panic!("write Cargo.toml: {error}"));
	assert_eq!(
		find_cargo_workspace_manifest(no_workspace.path(), &pkg_dir),
		None
	);

	assert_eq!(
		normalize_relative_pattern("./shared/*.toml"),
		"shared/*.toml"
	);
	assert_eq!(normalize_relative_pattern("././a/b/*.json"), "a/b/*.json");
	assert_eq!(normalize_relative_pattern("shared/*.toml"), "shared/*.toml");

	assert_eq!(
		clean_lexical_path(Path::new("a/b/../c")),
		PathBuf::from("a/c")
	);
	assert_eq!(clean_lexical_path(Path::new("../c")), PathBuf::from("../c"));
}

#[test]
fn single_cut_default_keeps_the_implicit_branch_template_beside_a_rolling_cohort() {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-single-cut-and-rolling",
	);
	let config_path = tempdir.path().join("monochange.toml");
	let contents = fs::read_to_string(&config_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"));
	let explicit_template =
		"[source.pull_requests.cut]\nbranch_template = \"release/{{ cut_id }}\"\n";
	assert!(contents.contains(explicit_template));
	fs::write(&config_path, contents.replace(explicit_template, ""))
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));

	let loaded = load_workspace_configuration_with_cohorts(tempdir.path())
		.unwrap_or_else(|error| panic!("implicit cut template should be valid: {error}"));

	assert_eq!(loaded.resolved_cohorts[0].id, "default");
	assert_eq!(
		loaded.resolved_cohorts[0].release_branch,
		"release/{{ cut_id }}"
	);
}

#[test]
fn valid_single_cohort_append_output_and_single_cut_branch_rules() {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-rolling-and-groups",
	);
	let config_path = tempdir.path().join("monochange.toml");
	let mut contents = fs::read_to_string(&config_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"));
	contents.push_str(
		"\n[changelog.outputs.backend_notes]\npath = \"backend-notes.md\"\ntargets = [\"api\", \"worker\"]\nmode = \"append\"\n",
	);
	fs::write(&config_path, contents)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));
	let loaded = load_workspace_configuration_with_cohorts(tempdir.path())
		.unwrap_or_else(|error| panic!("single-cohort append output should be valid: {error}"));
	assert_eq!(loaded.resolved_cohorts.len(), 3);

	let single_cut =
		load_workspace_configuration_with_cohorts(&cohort_fixture("valid-single-cut-and-rolling"))
			.unwrap_or_else(|error| panic!("load valid-single-cut-and-rolling: {error}"));
	assert_eq!(single_cut.resolved_cohorts[0].id, "default");
	assert_eq!(
		single_cut.resolved_cohorts[0].release_branch,
		"release/{{ cut_id }}"
	);
	assert_eq!(single_cut.resolved_cohorts[1].id, "app");
	assert_eq!(
		single_cut.resolved_cohorts[1].release_branch,
		"monochange/release/app"
	);

	let rolling_default_dir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-rolling-and-groups",
	);
	let rolling_cfg_path = rolling_default_dir.path().join("monochange.toml");
	let mut rolling_cfg = fs::read_to_string(&rolling_cfg_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"));
	rolling_cfg.push_str(
		"\n[source.pull_requests.cut]\nbranch_template = \"release/{{ cut_id }}\"\n\n[cohort.sdk.pull_requests]\nstrategy = \"cut\"\n",
	);
	fs::write(&rolling_cfg_path, rolling_cfg)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));
	let rolling_loaded = load_workspace_configuration_with_cohorts(rolling_default_dir.path())
		.unwrap_or_else(|error| {
			panic!("rolling default + single cutting named cohort should be valid: {error}")
		});
	assert_eq!(
		rolling_loaded.resolved_cohorts[0].release_branch,
		"monochange/release/release"
	);
	assert_eq!(
		rolling_loaded.resolved_cohorts[2].release_branch,
		"release/{{ cut_id }}"
	);
}

#[test]
fn cohort_diagnostic_span_helpers_locate_exact_member_pr_and_cut_ranges() {
	let contents = r#"[cohort.backend]
members = ["api", "worker"]

[cohort.backend.pull_requests]
title = "chore(release): backend"

[cohort.backend.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"
"#;

	let member_range = find_cohort_member_range(contents, "backend", "worker")
		.expect("expected exact member span");
	assert_eq!(&contents[member_range], "\"worker\"");

	let pr_range = find_cohort_pr_range(contents, "backend", Some("title"))
		.expect("expected exact pull_requests field span");
	assert_eq!(&contents[pr_range], "\"chore(release): backend\"");

	let cut_range = find_cohort_pr_cut_range(contents, "backend", Some("branch_template"))
		.expect("expected exact pull_requests.cut field span");
	assert_eq!(
		&contents[cut_range],
		"\"release/{{ cohort }}/{{ cut_id }}\""
	);
}

#[test]
fn invariant_5_rejects_mixed_cohort_changeset_on_validate_and_load() {
	let mixed_root = fixture_path_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/mixed-changeset",
	);
	let validate_err = validate_workspace(&mixed_root)
		.expect_err("mixed-cohort changeset must fail validate_workspace");
	let rendered = validate_err.render();
	assert!(
		rendered.contains("multiple release cohorts"),
		"expected invariant 5 diagnostic, got:\n{rendered}"
	);
	assert!(
		rendered.contains("backend"),
		"missing backend cohort:\n{rendered}"
	);
	assert!(rendered.contains("sdk"), "missing sdk cohort:\n{rendered}");

	let loaded = load_workspace_configuration_with_cohorts(&mixed_root)
		.unwrap_or_else(|error| panic!("load mixed-changeset config: {error}"));
	let packages = synthetic_packages_for_config(&loaded.configuration);
	let context = crate::build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&packages,
		&loaded.cohorts,
	);
	let changeset_path = mixed_root.join(".changeset/mixed.md");
	let contents = fs::read_to_string(&changeset_path).unwrap();
	let load_err =
		crate::load_changeset_contents_with_context(&changeset_path, &contents, &context)
			.expect_err("mixed-cohort changeset must fail load_changeset_contents_with_context");
	assert!(load_err.render().contains("multiple release cohorts"));
}

fn synthetic_packages_for_config(
	configuration: &WorkspaceConfiguration,
) -> Vec<monochange_core::PackageRecord> {
	configuration
		.packages
		.iter()
		.map(|definition| {
			let mut record = monochange_core::PackageRecord::new(
				monochange_core::Ecosystem::Cargo,
				definition.id.clone(),
				configuration
					.root_path
					.join(&definition.path)
					.join("Cargo.toml"),
				configuration.root_path.clone(),
				Some(semver::Version::new(1, 0, 0)),
				monochange_core::PublishState::Public,
			);
			record
				.metadata
				.insert("config_id".to_string(), definition.id.clone());
			record
		})
		.collect()
}

#[test]
fn invariant_5_allows_group_and_member_in_same_cohort_and_rejects_group_plus_other_cohort() {
	let rolling_root = fixture_path_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/rolling-multi-cohort",
	);
	let loaded = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load rolling-multi-cohort: {error}"));
	let packages = synthetic_packages_for_config(&loaded.configuration);
	let context = crate::build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&packages,
		&loaded.cohorts,
	);

	let same_cohort_path = rolling_root.join(".changeset/same.md");
	let same_cohort = "---\napi: minor\nworker: patch\n---\n\n#### Same cohort\n";
	crate::load_changeset_contents_with_context(&same_cohort_path, same_cohort, &context)
		.unwrap_or_else(|error| panic!("same-cohort changeset should succeed: {error}"));

	let cross_group_path = rolling_root.join(".changeset/cross-group.md");
	let cross_group = "---\nsdk: minor\ndocs: patch\n---\n\n#### Cross group and default\n";
	let cross_err =
		crate::load_changeset_contents_with_context(&cross_group_path, cross_group, &context)
			.expect_err("group in sdk + package in default must fail Invariant 5");
	let rendered = cross_err.render();
	assert!(rendered.contains("multiple release cohorts"));
	assert!(rendered.contains("sdk"));
	assert!(rendered.contains("default"));
}

fn write_invalid_toml(config_path: &Path) {
	fs::write(config_path, "[cohort.backend\nmembers = [\"api\"]\n")
		.unwrap_or_else(|error| panic!("write invalid monochange.toml: {error}"));
}

fn replace_with_directory(config_path: &Path) {
	fs::remove_file(config_path).unwrap_or_else(|error| panic!("remove monochange.toml: {error}"));
	fs::create_dir(config_path)
		.unwrap_or_else(|error| panic!("create directory at monochange.toml: {error}"));
}

#[rstest]
#[case::invalid_toml(write_invalid_toml, false)]
#[case::directory(replace_with_directory, true)]
fn changeset_loaders_surface_cohort_config_that_breaks_after_the_initial_load(
	#[case] break_config: fn(&Path),
	#[case] is_io_error: bool,
) {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/mixed-changeset",
	);
	let loaded = load_workspace_configuration_with_cohorts(tempdir.path())
		.unwrap_or_else(|error| panic!("load mixed-changeset config: {error}"));
	let configuration = &loaded.configuration;
	let packages = synthetic_packages_for_config(configuration);
	let changeset_path = tempdir.path().join(".changeset/mixed.md");
	let config_path = tempdir.path().join("monochange.toml");
	let valid_contents =
		fs::read(&config_path).unwrap_or_else(|error| panic!("read monochange.toml: {error}"));
	let preloaded_context = crate::build_changeset_load_context(configuration, &packages);

	break_config(&config_path);

	let broken_context = crate::build_changeset_load_context(configuration, &packages);
	let assert_config_error = |error: MonochangeError| {
		let rendered = error.render();
		assert_eq!(
			matches!(error, MonochangeError::Io(_)),
			is_io_error,
			"{error:?}"
		);
		assert!(rendered.contains("monochange.toml"), "{rendered}");
		assert!(!rendered.contains("multiple release cohorts"), "{rendered}");
	};

	assert_config_error(
		crate::load_change_signals(&changeset_path, configuration, &packages)
			.expect_err("load_change_signals must surface the config error"),
	);
	assert_config_error(
		crate::load_changeset_file(&changeset_path, configuration, &packages)
			.expect_err("load_changeset_file must surface the config error"),
	);

	// The preloaded context never rereads the now-broken file.
	let preloaded_error =
		crate::load_changeset_file_with_context(&changeset_path, &preloaded_context)
			.expect_err("preloaded cohorts must still reject the mixed changeset");
	assert!(
		preloaded_error
			.render()
			.contains("multiple release cohorts")
	);

	// A failed load is kept for every changeset, even once the file is valid again.
	if config_path.is_dir() {
		fs::remove_dir(&config_path)
			.unwrap_or_else(|error| panic!("remove config directory: {error}"));
	}
	fs::write(&config_path, valid_contents)
		.unwrap_or_else(|error| panic!("restore monochange.toml: {error}"));

	for _ in 0..2 {
		assert_config_error(
			crate::load_changeset_file_with_context(&changeset_path, &broken_context)
				.expect_err("a broken context must fail for every changeset"),
		);
	}
}

#[test]
fn changeset_loaders_treat_a_missing_config_as_no_declared_cohorts() {
	let tempdir = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/mixed-changeset",
	);
	let loaded = load_workspace_configuration_with_cohorts(tempdir.path())
		.unwrap_or_else(|error| panic!("load mixed-changeset config: {error}"));
	let packages = synthetic_packages_for_config(&loaded.configuration);
	fs::remove_file(tempdir.path().join("monochange.toml"))
		.unwrap_or_else(|error| panic!("remove monochange.toml: {error}"));

	let changeset = crate::load_changeset_file(
		&tempdir.path().join(".changeset/mixed.md"),
		&loaded.configuration,
		&packages,
	)
	.unwrap_or_else(|error| panic!("missing config declares no cohorts: {error}"));

	assert!(changeset.targets.len() > 1);
}
