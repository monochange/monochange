//! End-to-end CLI integration tests for Layer L4 cohort-scoped release planning,
//! Invariant 5 enforcement, auto-split changeset creation, cohort-aware affected
//! packages, sequential prepare/commit isolation, and `--cohort all --dry-run`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use monochange_test_helpers::copy_directory;
use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::get_cargo_bin;
use rstest::rstest;
use serde_json::Value;

const GIT_REPO_ENV_VARS: [&str; 6] = [
	"GIT_DIR",
	"GIT_WORK_TREE",
	"GIT_COMMON_DIR",
	"GIT_INDEX_FILE",
	"GIT_OBJECT_DIRECTORY",
	"GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

fn apply_isolated_git_env(command: &mut Command) -> &mut Command {
	for variable in GIT_REPO_ENV_VARS {
		command.env_remove(variable);
	}
	command
		.env("GIT_CONFIG_GLOBAL", "/dev/null")
		.env("GIT_CONFIG_NOSYSTEM", "1")
		.env("GIT_AUTHOR_NAME", "Test User")
		.env("GIT_AUTHOR_EMAIL", "test@example.com")
		.env("GIT_COMMITTER_NAME", "Test User")
		.env("GIT_COMMITTER_EMAIL", "test@example.com")
}

fn run_monochange(root: &Path, args: &[&str]) -> Output {
	let mut command = Command::new(get_cargo_bin("monochange"));
	command
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env_remove("RUST_LOG")
		.env("MONOCHANGE_NO_PROGRESS", "1");
	apply_isolated_git_env(&mut command)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn run_git(root: &Path, args: &[&str]) -> Output {
	let mut command = Command::new("git");
	command.current_dir(root);
	let output = apply_isolated_git_env(&mut command)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed:\nstdout:\n{}\nstderr:\n{}",
		stdout_str(&output),
		stderr_str(&output)
	);
	output
}

fn init_temp_git_repo(root: &Path) {
	run_git(root, &["init", "-b", "main"]);
	run_git(root, &["add", "."]);
	run_git(root, &["commit", "-m", "initial commit"]);
}

fn stdout_str(output: &Output) -> String {
	String::from_utf8(output.stdout.clone())
		.unwrap_or_else(|error| panic!("stdout was not UTF-8: {error}"))
}

fn stderr_str(output: &Output) -> String {
	String::from_utf8(output.stderr.clone())
		.unwrap_or_else(|error| panic!("stderr was not UTF-8: {error}"))
}

fn normalize_workspace_paths(text: &str, root: &Path) -> String {
	text.replace(&root.display().to_string(), "<WORKSPACE>")
}

fn redact_multiline_json(value: &mut Value) {
	match value {
		Value::String(text) if text.contains('\n') => {
			*text = "[multiline text]".to_string();
		}

		Value::Array(items) => {
			for item in items {
				redact_multiline_json(item);
			}
		}
		Value::Object(map) => {
			for val in map.values_mut() {
				redact_multiline_json(val);
			}
		}
		_ => {}
	}
}

fn redact_workspace_in_json(value: &mut Value, root: &Path) {
	let root_str = root.display().to_string();

	match value {
		Value::String(text) => {
			if text.contains(&root_str) {
				*text = text.replace(&root_str, "<WORKSPACE>");
			}
		}
		Value::Array(items) => {
			for item in items {
				redact_workspace_in_json(item, root);
			}
		}
		Value::Object(map) => {
			for val in map.values_mut() {
				redact_workspace_in_json(val, root);
			}
		}
		_ => {}
	}
}

fn collect_relative_files(root: &Path) -> BTreeSet<PathBuf> {
	fn walk(base: &Path, dir: &Path, out: &mut BTreeSet<PathBuf>) {
		if let Ok(entries) = fs::read_dir(dir) {
			for entry in entries.flatten() {
				let path = entry.path();

				if path.file_name().is_some_and(|name| name == ".git") {
					continue;
				}

				if path.is_dir() {
					walk(base, &path, out);
				} else if let Ok(rel) = path.strip_prefix(base) {
					out.insert(rel.to_path_buf());
				}
			}
		}
	}

	let mut files = BTreeSet::new();
	walk(root, root, &mut files);
	files
}

fn read_all_file_contents(root: &Path) -> Vec<(PathBuf, String)> {
	collect_relative_files(root)
		.into_iter()
		.map(|rel| {
			let content = fs::read_to_string(root.join(&rel)).unwrap_or_default();
			(rel, content)
		})
		.collect()
}

#[test]
fn preview_help_documents_durable_files_vs_local_caches_and_all_cohort() {
	let tempdir = tempfile::tempdir().unwrap();
	let output = run_monochange(tempdir.path(), &["preview", "--help"]);
	assert!(
		output.status.success(),
		"preview --help should succeed\nstderr:\n{}",
		stderr_str(&output)
	);
	let help = stdout_str(&output);
	assert!(help.contains("durable workspace files"));
	assert!(help.contains(".monochange/local/"));
	assert!(help.contains("--cohort all"));
	assert!(help.contains("always selectable") || help.contains("stays selectable"));
}

#[test]
fn no_cohorts_workspace_remains_compatible_for_default_selector_and_legacy_record() {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-no-cohorts");
	init_temp_git_repo(tempdir.path());

	let implicit = run_monochange(tempdir.path(), &["preview", "--format", "json"]);
	assert!(
		implicit.status.success(),
		"implicit preview should succeed\nstderr:\n{}",
		stderr_str(&implicit)
	);
	let explicit_default = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "default", "--format", "json"],
	);
	assert!(
		explicit_default.status.success(),
		"explicit default preview should succeed\nstderr:\n{}",
		stderr_str(&explicit_default)
	);
	let implicit_json: Value = serde_json::from_str(&stdout_str(&implicit)).unwrap();
	let default_json: Value = serde_json::from_str(&stdout_str(&explicit_default)).unwrap();
	assert_eq!(implicit_json, default_json);
	assert!(implicit_json.get("cohort").is_none());

	let unknown = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "backend", "--format", "json"],
	);
	assert!(!unknown.status.success());
	assert!(stderr_str(&unknown).contains("does not declare any release cohorts"));

	let all_err = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "all", "--format", "json"],
	);
	assert!(!all_err.status.success());
	assert!(stderr_str(&all_err).contains("does not declare any release cohorts"));

	// Real prepare + local commit keeps legacy 0.12 record format without cohort prefix.
	let prepare = run_monochange(
		tempdir.path(),
		&["step", "prepare-release", "--format", "json"],
	);
	assert!(
		prepare.status.success(),
		"prepare-release should succeed\nstderr:\n{}",
		stderr_str(&prepare)
	);
	let releases_dir = tempdir.path().join(".monochange/releases");
	let record_dirs: Vec<String> = fs::read_dir(&releases_dir)
		.unwrap()
		.flatten()
		.map(|entry| entry.file_name().to_string_lossy().to_string())
		.collect();
	assert_eq!(record_dirs.len(), 1);
	assert!(
		!record_dirs[0].contains('-'),
		"no-cohort record dir must remain unprefixed hash: {:?}",
		record_dirs
	);
	let record_json: Value = serde_json::from_str(
		&fs::read_to_string(releases_dir.join(&record_dirs[0]).join("release.json")).unwrap(),
	)
	.unwrap();
	assert_eq!(record_json["schema_version"], "0.12");

	assert!(record_json.get("cohort").is_none());
}

#[test]
fn rolling_cohorts_plan_named_default_and_group_atomicity_without_cross_leakage() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/rolling-multi-cohort",
	);

	let validate = run_monochange(tempdir.path(), &["step", "validate"]);
	assert!(
		validate.status.success(),
		"valid rolling cohorts must pass validate\nstderr:\n{}",
		stderr_str(&validate)
	);

	// Snapshot durable files before preview runs to prove preview leaves them untouched.
	let durable_before = read_all_file_contents(tempdir.path());

	// 1. Named cohort `backend`: bumps `api` (minor) + intra-cohort dependent `worker` (patch).
	let backend_out = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "backend", "--format", "json"],
	);
	assert!(
		backend_out.status.success(),
		"backend preview should succeed\nstderr:\n{}",
		stderr_str(&backend_out)
	);
	let mut backend_json: Value = serde_json::from_str(&stdout_str(&backend_out)).unwrap();
	assert_eq!(backend_json["cohort"], "backend");
	let backend_targets: Vec<&str> = backend_json["release_targets"]
		.as_array()
		.unwrap()
		.iter()
		.map(|t| t["id"].as_str().unwrap())
		.collect();
	assert_eq!(backend_targets, vec!["api", "worker"]);
	redact_workspace_in_json(&mut backend_json, tempdir.path());
	redact_multiline_json(&mut backend_json);

	insta::assert_json_snapshot!("rolling_preview_backend_json", backend_json);

	// 2. Named cohort `sdk`: bumps group `sdk` atomically (`js` + `swift`).
	let sdk_out = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "sdk", "--format", "json"],
	);
	assert!(
		sdk_out.status.success(),
		"sdk preview should succeed\nstderr:\n{}",
		stderr_str(&sdk_out)
	);
	let mut sdk_json: Value = serde_json::from_str(&stdout_str(&sdk_out)).unwrap();
	assert_eq!(sdk_json["cohort"], "sdk");
	let sdk_targets: Vec<&str> = sdk_json["release_targets"]
		.as_array()
		.unwrap()
		.iter()
		.map(|t| t["id"].as_str().unwrap())
		.collect();
	assert_eq!(sdk_targets, vec!["sdk"]);
	let sdk_released: Vec<&str> = sdk_json["released_packages"]
		.as_array()
		.unwrap()
		.iter()
		.map(|p| p.as_str().unwrap())
		.collect();
	assert_eq!(sdk_released, vec!["js", "swift"]);

	redact_workspace_in_json(&mut sdk_json, tempdir.path());
	redact_multiline_json(&mut sdk_json);
	insta::assert_json_snapshot!("rolling_preview_sdk_json", sdk_json);

	// 3. Implicit `default` cohort: bumps `docs` only.
	let default_out = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "default", "--format", "json"],
	);
	assert!(
		default_out.status.success(),
		"default preview should succeed\nstderr:\n{}",
		stderr_str(&default_out)
	);
	let mut default_json: Value = serde_json::from_str(&stdout_str(&default_out)).unwrap();
	assert!(default_json.get("cohort").is_none());
	let default_targets: Vec<&str> = default_json["release_targets"]
		.as_array()
		.unwrap()
		.iter()
		.map(|t| t["id"].as_str().unwrap())
		.collect();
	assert_eq!(default_targets, vec!["docs"]);
	redact_workspace_in_json(&mut default_json, tempdir.path());
	redact_multiline_json(&mut default_json);

	insta::assert_json_snapshot!("rolling_preview_default_json", default_json);

	// Durable workspace files must be completely untouched by previews, while
	// cohort-scoped local caches live strictly under `.monochange/local/`.
	let durable_after: Vec<(PathBuf, String)> = read_all_file_contents(tempdir.path())
		.into_iter()
		.filter(|(rel, _)| !rel.starts_with(".monochange/local"))
		.collect();
	assert_eq!(durable_before, durable_after);
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-manifest.backend.json")
			.is_file()
	);
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-manifest.sdk.json")
			.is_file()
	);
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-manifest.json")
			.is_file()
	);
}

#[test]
fn mixed_cohort_changeset_is_rejected_everywhere_and_create_auto_splits() {
	let mixed_dir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/mixed-changeset",
	);

	let validate = run_monochange(mixed_dir.path(), &["step", "validate"]);
	assert!(!validate.status.success());
	let validate_err = normalize_workspace_paths(&stderr_str(&validate), mixed_dir.path());
	assert!(validate_err.contains("multiple release cohorts"));
	insta::assert_snapshot!("mixed_changeset_validate_error", validate_err);

	let preview = run_monochange(
		mixed_dir.path(),
		&["preview", "--cohort", "backend", "--format", "json"],
	);
	assert!(!preview.status.success());
	assert!(stderr_str(&preview).contains("multiple release cohorts"));

	let list = run_monochange(mixed_dir.path(), &["cohorts", "list", "--format", "json"]);
	assert!(!list.status.success());
	assert!(stderr_str(&list).contains("multiple release cohorts"));

	let diagnose = run_monochange(mixed_dir.path(), &["diagnose", "--format", "json"]);
	assert!(!diagnose.status.success());
	assert!(stderr_str(&diagnose).contains("multiple release cohorts"));

	// Remove the invalid mixed file and test `monochange create` auto-splitting.
	fs::remove_file(mixed_dir.path().join(".changeset/mixed.md")).unwrap();

	let dry_split = run_monochange(
		mixed_dir.path(),
		&[
			"create",
			"--dry-run",
			"--package",
			"api",
			"--package",
			"js",
			"--bump",
			"minor",
			"--reason",
			"Cross-cohort feature",
			"--output",
			".changeset/feature.md",
		],
	);
	assert!(
		dry_split.status.success(),
		"dry-run create auto-split should succeed\nstderr:\n{}",
		stderr_str(&dry_split)
	);
	assert!(
		!mixed_dir
			.path()
			.join(".changeset/feature-backend.md")
			.exists(),
		"dry-run must not write split files"
	);
	insta::assert_snapshot!(
		"create_auto_split_dry_run_output",
		normalize_workspace_paths(&stdout_str(&dry_split), mixed_dir.path())
	);

	let real_split = run_monochange(
		mixed_dir.path(),
		&[
			"create",
			"--package",
			"api",
			"--package",
			"js",
			"--bump",
			"minor",
			"--reason",
			"Cross-cohort feature",
			"--output",
			".changeset/feature.md",
		],
	);
	assert!(
		real_split.status.success(),
		"create auto-split should succeed\nstderr:\n{}",
		stderr_str(&real_split)
	);
	let backend_note = mixed_dir.path().join(".changeset/feature-backend.md");
	let sdk_note = mixed_dir.path().join(".changeset/feature-sdk.md");
	assert!(backend_note.is_file());
	assert!(sdk_note.is_file());
	assert!(
		fs::read_to_string(&backend_note)
			.unwrap()
			.contains("api: minor")
	);
	assert!(fs::read_to_string(&sdk_note).unwrap().contains("js: minor"));

	// After auto-split, validate succeeds!
	let validate_after = run_monochange(mixed_dir.path(), &["step", "validate"]);
	assert!(
		validate_after.status.success(),
		"auto-split changesets must pass validate\nstderr:\n{}",
		stderr_str(&validate_after)
	);

	// Cohort-aware affected-packages reports affected_cohorts and uncovered_cohorts.
	fs::remove_file(&sdk_note).unwrap();
	let affected_fail = run_monochange(
		mixed_dir.path(),
		&[
			"affected",
			"--changed-paths",
			"crates/api/src/lib.rs",
			"--changed-paths",
			"crates/js/src/lib.rs",
			"--changed-paths",
			".changeset/feature-backend.md",
			"--format",
			"json",
			"--verify",
		],
	);
	assert!(!affected_fail.status.success());
	let affected_json: Value = serde_json::from_str(&stdout_str(&affected_fail)).unwrap();
	assert_eq!(
		affected_json["affected_cohorts"],
		serde_json::json!(["backend", "sdk"])
	);
	assert_eq!(
		affected_json["uncovered_cohorts"],
		serde_json::json!(["sdk"])
	);
	assert!(
		affected_json["comment"]
			.as_str()
			.unwrap()
			.contains("keep one cohort per changeset file")
	);
}

#[test]
fn selector_validation_and_workflow_cohort_templates_work_and_block_mismatch() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/rolling-multi-cohort",
	);

	// Missing selector
	let missing = run_monochange(tempdir.path(), &["preview", "--format", "json"]);
	assert!(!missing.status.success());
	insta::assert_snapshot!("selector_missing_error", stderr_str(&missing));

	// Unknown selector
	let unknown = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "ghost", "--format", "json"],
	);
	assert!(!unknown.status.success());
	insta::assert_snapshot!("selector_unknown_error", stderr_str(&unknown));

	// `--cohort all` without `--dry-run`
	let all_write = run_monochange(
		tempdir.path(),
		&["step", "prepare-release", "--cohort", "all"],
	);
	assert!(!all_write.status.success());
	assert!(stderr_str(&all_write).contains("requires `--dry-run`"));

	// `--cohort all --dry-run --release-json`
	let all_record = run_monochange(
		tempdir.path(),
		&[
			"step",
			"prepare-release",
			"--cohort",
			"all",
			"--dry-run",
			"--release-json",
		],
	);
	assert!(!all_record.status.success());
	assert!(stderr_str(&all_record).contains("cannot be combined with `--release-json`"));

	// `--cohort all` on consumer steps
	let all_commit = run_monochange(
		tempdir.path(),
		&["step", "commit-release", "--cohort", "all", "--dry-run"],
	);
	assert!(!all_commit.status.success());
	assert!(stderr_str(&all_commit).contains("only supported for read-only dry-run"));

	let all_pr = run_monochange(
		tempdir.path(),
		&[
			"step",
			"open-release-request",
			"--cohort",
			"all",
			"--dry-run",
		],
	);
	assert!(!all_pr.status.success());
	assert!(stderr_str(&all_pr).contains("only supported for read-only dry-run"));

	// Workflow `release-cohort` with `{{ cohort }}` in `when` and `Command` templates.
	let wf_backend = run_monochange(
		tempdir.path(),
		&[
			"run",
			"release-cohort",
			"--cohort",
			"backend",
			"--dry-run",
			"--format",
			"json",
		],
	);
	assert!(
		wf_backend.status.success(),
		"release-cohort --cohort backend should succeed\nstderr:\n{}",
		stderr_str(&wf_backend)
	);
	let wf_backend_json: Value = serde_json::from_str(&stdout_str(&wf_backend)).unwrap();
	assert_eq!(wf_backend_json["cohort"], "backend");
	let backend_cmds = wf_backend_json["commands"].as_array().unwrap();
	assert_eq!(backend_cmds.len(), 1);
	assert_eq!(backend_cmds[0]["command"], "printf 'dry-for-%s' 'backend'");
	assert_eq!(backend_cmds[0]["stdout"], "dry-for-backend");

	let wf_sdk = run_monochange(
		tempdir.path(),
		&[
			"run",
			"release-cohort",
			"--cohort",
			"sdk",
			"--dry-run",
			"--format",
			"json",
		],
	);
	assert!(
		wf_sdk.status.success(),
		"release-cohort --cohort sdk should succeed\nstderr:\n{}",
		stderr_str(&wf_sdk)
	);
	let wf_sdk_json: Value = serde_json::from_str(&stdout_str(&wf_sdk)).unwrap();
	assert_eq!(wf_sdk_json["cohort"], "sdk");
	let sdk_cmds = wf_sdk_json["commands"].as_array().unwrap();
	assert_eq!(sdk_cmds.len(), 1);
	assert_eq!(sdk_cmds[0]["command"], "printf 'sdk-dry-%s' 'sdk'");
	assert_eq!(sdk_cmds[0]["stdout"], "sdk-dry-sdk");

	// Empty cohort inside workflow (`allow_empty_changesets = true`) completes cleanly.
	let wf_mobile = run_monochange(
		tempdir.path(),
		&[
			"run",
			"release-cohort",
			"--cohort",
			"mobile",
			"--dry-run",
			"--format",
			"json",
		],
	);
	assert!(
		wf_mobile.status.success(),
		"release-cohort --cohort mobile should succeed with empty outcome\nstderr:\n{}",
		stderr_str(&wf_mobile)
	);
	let wf_mobile_json: Value = serde_json::from_str(&stdout_str(&wf_mobile)).unwrap();
	assert_eq!(wf_mobile_json["cohort"], "mobile");
	assert!(
		wf_mobile_json["release_targets"]
			.as_array()
			.unwrap()
			.is_empty()
	);
	assert!(
		wf_mobile_json
			.get("commands")
			.and_then(Value::as_array)
			.is_none_or(Vec::is_empty)
	);

	// Workflow cohort mismatch (PrepareRelease backend -> CommitRelease sdk) fails closed.
	let mismatch = run_monochange(tempdir.path(), &["run", "mismatch-workflow", "--dry-run"]);
	assert!(!mismatch.status.success());
	let mismatch_err = stderr_str(&mismatch);
	assert!(mismatch_err.contains("cohort `backend`"));
	assert!(mismatch_err.contains("cohort `sdk`"));
	insta::assert_snapshot!("workflow_cohort_mismatch_error", mismatch_err);
}

#[test]
fn sequential_prepare_and_commit_isolate_records_caches_changesets_and_previous_release_values() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/sequential-values",
	);
	init_temp_git_repo(tempdir.path());

	// Step 1: prepare + local commit for `backend`.
	let prep_backend_1 = run_monochange(
		tempdir.path(),
		&[
			"step",
			"prepare-release",
			"--cohort",
			"backend",
			"--format",
			"json",
		],
	);
	assert!(
		prep_backend_1.status.success(),
		"prepare backend 1 failed:\n{}",
		stderr_str(&prep_backend_1)
	);
	let prep_backend_1_json: Value = serde_json::from_str(&stdout_str(&prep_backend_1)).unwrap();
	assert_eq!(prep_backend_1_json["cohort"], "backend");
	assert_eq!(
		prep_backend_1_json["labels"]["api"], "2026.09.1",
		"first backend release_of_month should be 1"
	);

	// Only backend's changeset was deleted; sdk's remains intact.
	assert!(!tempdir.path().join(".changeset/backend-1.md").exists());
	assert!(tempdir.path().join(".changeset/sdk-1.md").is_file());

	// Cross-cohort `--prepared-release` reuse must fail on both commit-release and open-release-request.
	let backend_cache = tempdir
		.path()
		.join(".monochange/local/prepared-release-cache.backend.json");
	assert!(backend_cache.is_file());

	let cross_commit = run_monochange(
		tempdir.path(),
		&[
			"step",
			"commit-release",
			"--cohort",
			"sdk",
			"--prepared-release",
			".monochange/local/prepared-release-cache.backend.json",
			"--dry-run",
		],
	);
	assert!(!cross_commit.status.success());
	assert!(stderr_str(&cross_commit).contains("cohort `backend`"));
	assert!(stderr_str(&cross_commit).contains("cohort `sdk`"));

	let cross_pr = run_monochange(
		tempdir.path(),
		&[
			"step",
			"open-release-request",
			"--cohort",
			"sdk",
			"--prepared-release",
			".monochange/local/prepared-release-cache.backend.json",
			"--dry-run",
		],
	);
	assert!(!cross_pr.status.success());
	assert!(stderr_str(&cross_pr).contains("cohort `backend`"));
	assert!(stderr_str(&cross_pr).contains("cohort `sdk`"));

	let commit_backend_1 = run_monochange(
		tempdir.path(),
		&[
			"step",
			"commit-release",
			"--cohort",
			"backend",
			"--no-verify",
		],
	);
	assert!(
		commit_backend_1.status.success(),
		"commit backend 1 failed:\n{}",
		stderr_str(&commit_backend_1)
	);

	// Verify backend record path (`backend-<hash>`), schema 0.13, and cohort field.
	let releases_dir = tempdir.path().join(".monochange/releases");
	let dirs_after_backend_1: Vec<String> = fs::read_dir(&releases_dir)
		.unwrap()
		.flatten()
		.map(|entry| entry.file_name().to_string_lossy().to_string())
		.collect();
	assert_eq!(dirs_after_backend_1.len(), 1);
	assert!(dirs_after_backend_1[0].starts_with("backend-"));
	let backend_record_1: Value = serde_json::from_str(
		&fs::read_to_string(
			releases_dir
				.join(&dirs_after_backend_1[0])
				.join("release.json"),
		)
		.unwrap(),
	)
	.unwrap();
	assert_eq!(backend_record_1["schema_version"], "0.13");
	assert_eq!(backend_record_1["cohort"], "backend");

	// Step 2: prepare + commit for `sdk` — must get release_of_month = 1 (isolated from backend)
	// and must leave backend's record dir intact.
	let prep_sdk_1 = run_monochange(
		tempdir.path(),
		&[
			"step",
			"prepare-release",
			"--cohort",
			"sdk",
			"--format",
			"json",
		],
	);
	assert!(
		prep_sdk_1.status.success(),
		"prepare sdk 1 failed:\n{}",
		stderr_str(&prep_sdk_1)
	);
	let prep_sdk_1_json: Value = serde_json::from_str(&stdout_str(&prep_sdk_1)).unwrap();
	assert_eq!(prep_sdk_1_json["cohort"], "sdk");
	assert_eq!(
		prep_sdk_1_json["labels"]["sdk"], "2026.09.1",
		"first sdk release_of_month must be 1 (isolated from backend)"
	);
	assert!(!tempdir.path().join(".changeset/sdk-1.md").exists());

	let commit_sdk_1 = run_monochange(
		tempdir.path(),
		&["step", "commit-release", "--cohort", "sdk", "--no-verify"],
	);
	assert!(
		commit_sdk_1.status.success(),
		"commit sdk 1 failed:\n{}",
		stderr_str(&commit_sdk_1)
	);

	let mut dirs_after_sdk_1: Vec<String> = fs::read_dir(&releases_dir)
		.unwrap()
		.flatten()
		.map(|entry| entry.file_name().to_string_lossy().to_string())
		.collect();
	dirs_after_sdk_1.sort();
	assert_eq!(dirs_after_sdk_1.len(), 2);
	assert!(dirs_after_sdk_1[0].starts_with("backend-"));
	assert!(dirs_after_sdk_1[1].starts_with("sdk-"));

	// Step 3: add a second backend changeset, commit it, and prepare `backend` again —
	// previous_release_versioning must find backend's own prior record (incrementing to `.2`).
	fs::create_dir_all(tempdir.path().join(".changeset")).unwrap();
	fs::write(
		tempdir.path().join(".changeset/backend-2.md"),
		"---\napi: patch\n---\n\n#### Second backend release\n",
	)
	.unwrap();
	run_git(tempdir.path(), &["add", ".changeset/backend-2.md"]);
	run_git(tempdir.path(), &["commit", "-m", "add backend-2 changeset"]);

	let prep_backend_2 = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "backend", "--format", "json"],
	);
	assert!(
		prep_backend_2.status.success(),
		"preview backend 2 failed:\n{}",
		stderr_str(&prep_backend_2)
	);
	let prep_backend_2_json: Value = serde_json::from_str(&stdout_str(&prep_backend_2)).unwrap();
	assert_eq!(
		prep_backend_2_json["labels"]["api"], "2026.09.2",
		"second backend release_of_month should increment to 2"
	);

	// Cohort-keyed local cache files exist independently per cohort.
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-manifest.backend.json")
			.is_file()
	);
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-manifest.sdk.json")
			.is_file()
	);
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-index.backend.jsonl")
			.is_file()
	);
	assert!(
		tempdir
			.path()
			.join(".monochange/local/release-index.sdk.jsonl")
			.is_file()
	);
}

#[test]
fn empty_and_absent_cohorts_including_explicit_default_when_all_assigned_behave_safely() {
	// 1. Standalone empty cohort (`mobile`) fails cleanly naming the cohort.
	let rolling_dir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/rolling-multi-cohort",
	);
	let empty_mobile = run_monochange(
		rolling_dir.path(),
		&["preview", "--cohort", "mobile", "--format", "json"],
	);
	assert!(!empty_mobile.status.success());
	assert!(
		stderr_str(&empty_mobile)
			.contains("no releaseable packages were found for cohort `mobile`")
	);

	// 2. Explicit `--cohort default` when all owners are assigned is still selectable
	// (NOT rejected as unknown) and produces the safe empty-cohort outcome.
	let all_assigned_dir =
		setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-all-assigned");
	let explicit_default = run_monochange(
		all_assigned_dir.path(),
		&["preview", "--cohort", "default", "--format", "json"],
	);
	assert!(!explicit_default.status.success());
	let err = stderr_str(&explicit_default);
	assert!(
		!err.contains("unknown release cohort"),
		"explicit `default` must remain selectable even when all owners are assigned:\n{err}"
	);
	assert!(err.contains("no releaseable packages were found for cohort `default`"));

	// 3. Absent `.changeset/` directory with `--cohort all --dry-run` returns empty cohort plans safely.
	let _ = fs::remove_dir_all(all_assigned_dir.path().join(".changeset"));
	let all_absent = run_monochange(
		all_assigned_dir.path(),
		&["preview", "--cohort", "all", "--format", "json"],
	);
	assert!(
		all_absent.status.success(),
		"preview --cohort all with absent .changeset/ should succeed\nstderr:\n{}",
		stderr_str(&all_absent)
	);
	let parsed: Value = serde_json::from_str(&stdout_str(&all_absent)).unwrap();
	let items = parsed.as_array().unwrap();
	assert_eq!(items.len(), 2);
	assert_eq!(items[0]["cohort"], "backend");
	assert!(
		items[0]["plan"]["release_targets"]
			.as_array()
			.unwrap()
			.is_empty()
	);

	assert_eq!(items[1]["cohort"], "frontend");
	assert!(
		items[1]["plan"]["release_targets"]
			.as_array()
			.unwrap()
			.is_empty()
	);
}

#[test]
fn cohort_all_dry_run_emits_deterministic_json_array_with_zero_writes() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/rolling-multi-cohort",
	);
	let snapshot_before = read_all_file_contents(tempdir.path());

	let json_out = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "all", "--format", "json"],
	);
	assert!(
		json_out.status.success(),
		"preview --cohort all --format json should succeed\nstderr:\n{}",
		stderr_str(&json_out)
	);
	let mut parsed: Value = serde_json::from_str(&stdout_str(&json_out)).unwrap();
	let entries = parsed
		.as_array()
		.expect("all-cohort output must be JSON array");
	let cohort_ids: Vec<&str> = entries
		.iter()
		.map(|entry| entry["cohort"].as_str().unwrap())
		.collect();
	assert_eq!(cohort_ids, vec!["default", "backend", "mobile", "sdk"]);
	// Verify every entry nests the full per-cohort plan including `release_targets`.
	assert_eq!(entries[0]["plan"]["release_targets"][0]["id"], "docs");
	assert_eq!(entries[1]["plan"]["release_targets"][0]["id"], "api");

	assert_eq!(entries[1]["plan"]["release_targets"][1]["id"], "worker");
	assert!(
		entries[2]["plan"]["release_targets"]
			.as_array()
			.unwrap()
			.is_empty()
	);
	assert_eq!(entries[3]["plan"]["release_targets"][0]["id"], "sdk");

	redact_workspace_in_json(&mut parsed, tempdir.path());
	redact_multiline_json(&mut parsed);
	insta::assert_json_snapshot!("cohort_all_dry_run_json", parsed);

	// Text and markdown renderings also succeed without writing anything.
	let text_out = run_monochange(tempdir.path(), &["preview", "--cohort", "all"]);
	assert!(
		text_out.status.success(),
		"stderr:\n{}",
		stderr_str(&text_out)
	);
	insta::assert_snapshot!("cohort_all_dry_run_text", stdout_str(&text_out));

	let md_out = run_monochange(
		tempdir.path(),
		&["preview", "--cohort", "all", "--format", "markdown"],
	);
	assert!(md_out.status.success(), "stderr:\n{}", stderr_str(&md_out));
	insta::assert_snapshot!("cohort_all_dry_run_markdown", stdout_str(&md_out));

	// ZERO writes anywhere — not even `.monochange/local/` caches!
	assert!(
		!tempdir.path().join(".monochange").exists(),
		"--cohort all --dry-run must not create .monochange/ or any local caches"
	);
	let snapshot_after = read_all_file_contents(tempdir.path());
	assert_eq!(snapshot_before, snapshot_after);
}

#[test]
fn disabled_propagation_hands_off_nothing_and_cut_cohorts_preview() {
	// 1. A cross-cohort dependency with `parent_bump = "none"` neither bumps nor hands off.
	let no_prop_dir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/cross-cohort-dep-no-prop",
	);
	let no_prop_out = run_monochange(
		no_prop_dir.path(),
		&["preview", "--cohort", "backend", "--format", "json"],
	);
	assert!(
		no_prop_out.status.success(),
		"non-propagating cross-cohort dependency should succeed\nstderr:\n{}",
		stderr_str(&no_prop_out)
	);
	let no_prop_json: Value = serde_json::from_str(&stdout_str(&no_prop_out)).unwrap();
	let targets: Vec<&str> = no_prop_json["release_targets"]
		.as_array()
		.unwrap()
		.iter()
		.map(|t| t["id"].as_str().unwrap())
		.collect();
	assert_eq!(targets, vec!["api-types"]);
	assert_eq!(no_prop_json.get("handoff_changesets"), None);

	// 2. A cut cohort previews its own release.
	let cut_dir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts/valid-cut-overrides");
	init_temp_git_repo(cut_dir.path());
	let cut_out = run_monochange(
		cut_dir.path(),
		&["preview", "--cohort", "runtime", "--format", "json"],
	);
	assert!(
		cut_out.status.success(),
		"previewing a cut cohort should succeed\nstderr:\n{}",
		stderr_str(&cut_out)
	);
	let cut_json: Value = serde_json::from_str(&stdout_str(&cut_out)).unwrap();
	assert_eq!(cut_json["release_targets"][0]["id"], "engine");
	assert_eq!(
		cut_json["release_targets"].as_array().map(Vec::len),
		Some(1)
	);
}

fn listed_release_branch(root: &Path, cohort: &str) -> Value {
	let output = run_monochange(root, &["cohorts", "list", "--format", "json"]);
	let report: Value = serde_json::from_slice(&output.stdout)
		.unwrap_or_else(|error| panic!("json: {error}\n{}", stderr_str(&output)));

	report["cohorts"]
		.as_array()
		.into_iter()
		.flatten()
		.find(|entry| entry["id"] == cohort)
		.map_or(Value::Null, |entry| entry["release_branch"].clone())
}

/// The `default` cohort's branch is named after the command that opens its
/// release pull request.
#[test]
fn cohorts_list_shows_the_branch_that_the_release_command_opens() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/named-release-command",
	);
	let root = tempdir.path();
	init_temp_git_repo(root);

	let output = run_monochange(
		root,
		&[
			"run",
			"release-pr",
			"--cohort",
			"default",
			"--dry-run",
			"--format",
			"json",
		],
	);
	let release: Value = serde_json::from_slice(&output.stdout)
		.unwrap_or_else(|error| panic!("json: {error}\n{}", stderr_str(&output)));

	assert_eq!(
		listed_release_branch(root, "default"),
		release["release_request"]["head_branch"]
	);
	insta::assert_snapshot!(
		"named_release_command_list",
		stdout_str(&run_monochange(root, &["cohorts", "list"]))
	);
}

/// With several release commands, the built-in `release` name wins.
#[test]
fn cohorts_list_prefers_the_release_command() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/named-release-command",
	);
	let root = tempdir.path();
	copy_directory(
		&Path::new(env!("CARGO_MANIFEST_DIR"))
			.join("../../fixtures/tests/cohorts-planning/several-release-commands"),
		root,
	);

	assert_eq!(
		listed_release_branch(root, "default"),
		"monochange/release/release"
	);
	assert_eq!(
		listed_release_branch(root, "backend"),
		"monochange/release/backend"
	);
}

/// `monochange next` plans the `default` cohort only, and says so without
/// touching the output that scripts read.
#[rstest]
#[case::text("text")]
#[case::json("json")]
fn next_says_that_it_shows_only_the_default_cohort(#[case] format: &str) {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts-planning/rolling-multi-cohort",
	);
	let root = tempdir.path();
	init_temp_git_repo(root);

	let output = run_monochange(root, &["next", "--format", format]);

	assert!(output.status.success(), "{}", stderr_str(&output));
	insta::assert_snapshot!(
		format!("next_default_cohort_only_{format}"),
		format!(
			"----- stdout -----\n{}\n----- stderr -----\n{}",
			stdout_str(&output),
			stderr_str(&output)
		)
	);
}
