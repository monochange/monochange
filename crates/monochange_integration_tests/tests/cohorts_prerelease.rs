//! Prerelease state isolation between release cohorts.
//!
//! Every scenario drives the real CLI against `fixtures/tests/cohorts-prerelease`
//! and moves the workspace forward by copying overlay fixtures onto it, so the
//! assertions cover the files a release commit really carries.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::process::Output;

use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::fs::fixture_path_from;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output as raw_git_output;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const DEFAULT_STATE: &str = ".monochange/prerelease-state.json";
const BACKEND_STATE: &str = ".monochange/prerelease-state/backend.json";
const SDK_STATE: &str = ".monochange/prerelease-state/sdk.json";

fn setup(workspace: &str, overlays: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture(workspace), root);

	for overlay in overlays {
		copy_overlay(root, overlay);
	}

	git(root, &["init", "--initial-branch", "main"]);
	git(root, &["config", "user.name", "monochange-tests"]);
	git(
		root,
		&["config", "user.email", "monochange-tests@example.com"],
	);
	commit_all(root, "initial");

	tempdir
}

fn fixture(name: &str) -> std::path::PathBuf {
	fixture_path_from(
		env!("CARGO_MANIFEST_DIR"),
		&format!("cohorts-prerelease/{name}"),
	)
}

fn copy_overlay(root: &Path, overlay: &str) {
	copy_directory(&fixture(&format!("overlays/{overlay}")), root);
}

fn apply_overlay(root: &Path, overlay: &str) {
	copy_overlay(root, overlay);
	commit_all(root, overlay);
}

fn commit_all(root: &Path, message: &str) {
	git(root, &["add", "."]);
	git(root, &["commit", "-m", message]);
}

fn run(root: &Path, args: &[&str]) -> Output {
	let mut command = Command::new(get_cargo_bin("monochange"));

	// Git hooks export these; they would point the CLI at this repository.
	for variable in [
		"GIT_DIR",
		"GIT_WORK_TREE",
		"GIT_COMMON_DIR",
		"GIT_INDEX_FILE",
	] {
		command.env_remove(variable);
	}

	command
		.current_dir(root)
		.env("GIT_CONFIG_GLOBAL", "/dev/null")
		.env("GIT_CONFIG_NOSYSTEM", "1")
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env_remove("RUST_LOG")
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn run_ok(root: &Path, args: &[&str]) -> String {
	let output = run(root, args);
	assert!(
		output.status.success(),
		"monochange {args:?} failed\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run_err(root: &Path, args: &[&str]) -> String {
	let output = run(root, args);
	assert!(!output.status.success(), "monochange {args:?} should fail");
	let canonical = root
		.canonicalize()
		.unwrap_or_else(|error| panic!("canonicalize root: {error}"));

	String::from_utf8_lossy(&output.stderr)
		.replace(&canonical.display().to_string(), "[workspace]")
		.replace(&root.display().to_string(), "[workspace]")
}

fn prepare(root: &Path, cohort: &str, extra: &[&str]) -> Value {
	let mut args = vec![
		"step",
		"prepare-release",
		"--cohort",
		cohort,
		"--format",
		"json",
	];
	args.extend(extra);
	let stdout = run_ok(root, &args);

	serde_json::from_str(&stdout)
		.unwrap_or_else(|error| panic!("parse prepare json: {error}\n{stdout}"))
}

/// Prepare and commit one cohort, then summarize what its release commit did.
fn release(root: &Path, cohort: &str) -> Value {
	let prepared = prepare(root, cohort, &[]);
	run_ok(
		root,
		&["step", "commit-release", "--cohort", cohort, "--no-verify"],
	);
	assert_eq!(
		git_output(root, &["status", "--porcelain"]),
		"",
		"the {cohort} release commit must carry every durable change"
	);

	json!({
		"cohort": cohort,
		"versions": versions(&prepared),
		"committed_state_changes": git_output(
			root,
			&["show", "--name-status", "--format=", "HEAD", "--", ".monochange/prerelease-state", DEFAULT_STATE],
		)
		.lines()
		.map(|line| line.replace('\t', " "))
		.collect::<Vec<_>>(),
		"state_versions": state_versions(root),
		"pending_changesets": git_output(root, &["ls-files", ".changeset"])
			.lines()
			.collect::<Vec<_>>(),
	})
}

fn versions(prepared: &Value) -> BTreeMap<String, Value> {
	prepared["release_targets"]
		.as_array()
		.unwrap_or_else(|| panic!("release_targets should be an array"))
		.iter()
		.map(|target| {
			(
				target["id"].as_str().unwrap_or_default().to_string(),
				target["version"].clone(),
			)
		})
		.collect()
}

fn state_files(root: &Path) -> BTreeMap<String, String> {
	[DEFAULT_STATE, BACKEND_STATE, SDK_STATE]
		.into_iter()
		.chain([
			".monochange/prerelease-state/default.json",
			".monochange/prerelease-state/web.json",
		])
		.filter_map(|path| {
			let contents = fs::read_to_string(root.join(path)).ok()?;
			Some((path.to_string(), contents))
		})
		.collect()
}

fn state_versions(root: &Path) -> Value {
	let files = state_files(root)
		.into_iter()
		.map(|(path, contents)| {
			let state: Value = serde_json::from_str(&contents)
				.unwrap_or_else(|error| panic!("parse {path}: {error}"));
			let entries = ["packages", "groups"]
				.into_iter()
				.filter_map(|kind| state[kind].as_object())
				.flatten()
				.map(|(id, entry)| {
					let original = entry["original_stable_version"]
						.as_str()
						.unwrap_or_default();
					let latest = entry["latest_prerelease_version"]
						.as_str()
						.unwrap_or_default();
					(id.clone(), format!("{original} -> {latest}"))
				})
				.collect::<BTreeMap<_, _>>();
			(path, entries)
		})
		.collect::<BTreeMap<_, _>>();

	json!(files)
}

/// Every file outside git metadata and the gitignored local caches.
fn durable_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
	fn walk(root: &Path, directory: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
		let entries = fs::read_dir(directory).unwrap_or_else(|error| panic!("read dir: {error}"));

		for entry in entries {
			let path = entry
				.unwrap_or_else(|error| panic!("dir entry: {error}"))
				.path();
			let relative = path
				.strip_prefix(root)
				.unwrap_or_else(|error| panic!("relative path: {error}"))
				.display()
				.to_string();

			if relative == ".git" || relative == ".monochange/local" {
				continue;
			}

			if path.is_dir() {
				walk(root, &path, files);
				continue;
			}

			let contents = fs::read(&path).unwrap_or_else(|error| panic!("read file: {error}"));
			files.insert(relative, contents);
		}
	}

	let mut files = BTreeMap::new();
	walk(root, root, &mut files);
	files
}

fn git_output(root: &Path, args: &[&str]) -> String {
	raw_git_output(root, args).trim_end().to_string()
}

#[test]
fn interleaved_cohort_releases_only_touch_their_own_prerelease_state() {
	let tempdir = setup("workspace", &[]);
	let root = tempdir.path();
	let mut history = Vec::new();

	history.push(release(root, "backend"));
	let backend_first = state_files(root)[BACKEND_STATE].clone();

	// A stable cohort between two prereleases writes no state of its own.
	history.push(release(root, "web"));
	history.push(release(root, "sdk"));
	let sdk_first = state_files(root)[SDK_STATE].clone();
	history.push(release(root, "default"));
	let default_first = state_files(root)[DEFAULT_STATE].clone();
	assert_eq!(state_files(root)[BACKEND_STATE], backend_first);

	// The second backend prerelease advances only the backend counter.
	apply_overlay(root, "backend-second-change");
	history.push(release(root, "backend"));
	assert_eq!(state_files(root)[SDK_STATE], sdk_first);
	assert_eq!(state_files(root)[DEFAULT_STATE], default_first);

	// Graduating backend commits the deletion of its own state file only.
	apply_overlay(root, "backend-stable");
	history.push(release(root, "backend"));
	assert!(!root.join(BACKEND_STATE).exists());
	assert_eq!(state_files(root)[SDK_STATE], sdk_first);
	assert_eq!(state_files(root)[DEFAULT_STATE], default_first);

	// The next stable release starts from the graduated version, and the sdk
	// series continues where it left off.
	apply_overlay(root, "backend-third-change");
	history.push(release(root, "backend"));
	apply_overlay(root, "web-second-change");
	history.push(release(root, "web"));
	apply_overlay(root, "sdk-second-change");
	history.push(release(root, "sdk"));
	assert_eq!(state_files(root)[DEFAULT_STATE], default_first);

	run_ok(root, &["step", "validate"]);
	assert_json_snapshot!("interleaved_cohort_releases", history);
}

#[test]
fn default_cohort_graduation_commits_only_its_own_state_deletion() {
	let tempdir = setup("workspace", &[]);
	let root = tempdir.path();
	release(root, "backend");
	release(root, "default");
	let backend_state = state_files(root)[BACKEND_STATE].clone();

	// `release` fails when the release commit leaves the tree dirty.
	apply_overlay(root, "default-stable");
	let graduated = release(root, "default");

	assert_eq!(
		state_files(root),
		BTreeMap::from([(BACKEND_STATE.to_string(), backend_state)])
	);
	run_ok(root, &["step", "validate"]);
	assert_json_snapshot!("default_cohort_graduation", graduated);
}

#[test]
fn stable_consumers_are_handed_the_graduated_version_only() {
	let tempdir = setup("workspace", &["web-depends-on-api"]);
	let root = tempdir.path();
	let web_manifest = || {
		fs::read_to_string(root.join("crates/web/Cargo.toml"))
			.unwrap_or_else(|error| panic!("read web manifest: {error}"))
	};
	let handoffs = || {
		git_output(root, &["ls-files", ".changeset/handoff-*"])
			.lines()
			.map(|path| {
				fs::read_to_string(root.join(path))
					.unwrap_or_else(|error| panic!("read {path}: {error}"))
			})
			.collect::<Vec<_>>()
	};
	let before = web_manifest();

	// `web` depends on `api`, and `~1.0.0` excludes both prereleases.
	let first = release(root, "backend");
	apply_overlay(root, "backend-second-change");
	let second = release(root, "backend");
	assert_eq!(web_manifest(), before);
	assert_eq!(handoffs(), Vec::<String>::new());

	// `web` can release in between without picking up the prerelease.
	let web_between = release(root, "web");
	assert!(web_manifest().contains("~1.0.0"));

	// Graduation is an ordinary stable release for the consumer.
	apply_overlay(root, "backend-stable");
	let graduated = release(root, "backend");
	assert!(!root.join(BACKEND_STATE).exists());
	let [handoff] = handoffs()
		.try_into()
		.unwrap_or_else(|files| panic!("expected one handoff: {files:?}"));
	assert_snapshot!("graduation_handoff_changeset", handoff);
	assert_snapshot!("graduation_consumer_manifest", web_manifest());

	let web_after = release(root, "web");
	assert_eq!(handoffs(), Vec::<String>::new());
	assert_json_snapshot!(
		"stable_consumer_versions",
		[&first, &second, &web_between, &graduated, &web_after].map(|step| &step["versions"])
	);
}

#[test]
fn dry_runs_leave_every_prerelease_state_file_intact() {
	let tempdir = setup("workspace", &["migrated-state"]);
	let root = tempdir.path();
	let before = durable_files(root);

	let next = prepare(root, "backend", &["--dry-run"]);
	run_ok(root, &["preview", "--cohort", "all", "--format", "json"]);
	assert_eq!(durable_files(root), before);

	// A graduation preview names the state file it would delete, and keeps it.
	apply_overlay(root, "backend-stable");
	let before = durable_files(root);
	let graduation = prepare(root, "backend", &["--dry-run"]);
	assert_eq!(durable_files(root), before);

	assert_json_snapshot!(
		"dry_run_prerelease_and_graduation",
		json!({
			"next_prerelease": {
				"versions": versions(&next),
				"changed_files": next["changed_files"],
			},
			"graduation": {
				"versions": versions(&graduation),
				"changed_files": graduation["changed_files"],
			},
		})
	);
}

#[test]
fn workspace_wide_prereleases_repeat_per_cohort_and_skip_stable_cohorts() {
	let tempdir = setup("workspace-wide", &[]);
	let root = tempdir.path();

	// Without changesets, every run still advances only the selected cohort.
	let history =
		["backend", "default", "backend", "web", "backend"].map(|cohort| release(root, cohort));

	// `web` opts out while `[prerelease]` stays on: its file goes away.
	apply_overlay(root, "workspace-wide-web-stable");
	apply_overlay(root, "web-second-change");
	let graduated = release(root, "web");
	apply_overlay(root, "web-third-change");
	let stable_again = release(root, "web");

	assert_json_snapshot!(
		"workspace_wide_cohort_prereleases",
		json!({
			"history": history,
			"graduated": graduated,
			"stable_again": stable_again,
		})
	);
}

#[test]
fn workspaces_without_cohorts_keep_the_single_state_file() {
	let tempdir = setup("workspace", &["no-cohorts"]);
	let root = tempdir.path();

	let first = release(root, "default");
	assert!(!root.join(".monochange/prerelease-state").exists());
	apply_overlay(root, "backend-second-change");
	let second = release(root, "default");
	assert!(!root.join(".monochange/prerelease-state").exists());

	assert_json_snapshot!("no_cohorts_single_state_file", [first, second]);
}

#[test]
fn shared_state_from_before_cohorts_blocks_planning_until_it_is_moved() {
	let tempdir = setup("workspace", &["shared-state"]);
	let root = tempdir.path();
	let before = durable_files(root);

	let backend = run_err(root, &["step", "prepare-release", "--cohort", "backend"]);
	assert_snapshot!("shared_state_blocks_backend", backend);
	assert_snapshot!(
		"shared_state_blocks_default",
		run_err(root, &["step", "prepare-release", "--cohort", "default"])
	);
	assert_snapshot!(
		"shared_state_fails_validation",
		run_err(root, &["step", "validate"])
	);
	assert_eq!(durable_files(root), before);

	// A cohort without entries in the shared file is not blocked.
	assert_eq!(
		versions(&prepare(root, "web", &["--dry-run"]))["web"],
		"1.0.1"
	);

	// Following the guidance continues each series instead of restarting it.
	apply_overlay(root, "migrated-state");
	run_ok(root, &["step", "validate"]);
	let continued = ["backend", "sdk"].map(|cohort| release(root, cohort));
	assert_json_snapshot!("moved_state_continues_each_series", continued);
}

#[test]
fn state_for_settled_or_renamed_owners_is_never_dropped_silently() {
	// `web` already released `.changeset/web-1.md`; losing that would release it
	// a second time.
	let settled = setup("workspace", &["settled-in-default"]);
	assert_snapshot!(
		"settled_targets_in_another_file",
		run_err(
			settled.path(),
			&["step", "prepare-release", "--cohort", "web"]
		)
	);

	// Renaming `platform` to `backend` leaves the old file behind.
	let renamed = setup("workspace", &["renamed-cohort-state"]);
	assert_snapshot!(
		"renamed_cohort_state",
		run_err(
			renamed.path(),
			&["step", "prepare-release", "--cohort", "backend"]
		)
	);
	prepare(renamed.path(), "web", &["--dry-run"]);

	// Removing `[cohort.*]` sends every owner back to the default file.
	let removed = setup("workspace", &["migrated-state", "no-cohorts"]);
	assert_snapshot!(
		"removed_cohorts_state",
		run_err(removed.path(), &["step", "prepare-release"])
	);

	// A file without configured owners protects nothing, so only validation
	// reports it.
	let orphaned = setup("workspace", &["orphaned-state"]);
	prepare(orphaned.path(), "backend", &["--dry-run"]);
	assert_snapshot!(
		"orphaned_cohort_state",
		run_err(orphaned.path(), &["step", "validate"])
	);
}

#[test]
fn unreadable_state_fails_closed_and_is_preserved() {
	for (overlay, name) in [
		("malformed-backend-state", "malformed_backend_state"),
		("unsupported-backend-state", "unsupported_backend_state"),
	] {
		let tempdir = setup("workspace", &[overlay]);
		let root = tempdir.path();
		let before = durable_files(root);

		for cohort in ["backend", "sdk", "default"] {
			let error = run_err(root, &["step", "prepare-release", "--cohort", cohort]);
			assert!(error.contains(BACKEND_STATE), "{cohort}: {error}");
		}

		assert_snapshot!(name, run_err(root, &["step", "validate"]));
		assert_eq!(durable_files(root), before);
	}
}

#[test]
fn leftover_cohort_state_fails_validation_until_the_cohort_graduates() {
	let tempdir = setup("workspace", &["migrated-state", "all-stable"]);
	let root = tempdir.path();
	fs::remove_file(root.join(DEFAULT_STATE))
		.unwrap_or_else(|error| panic!("remove default state: {error}"));
	commit_all(root, "drop default state");

	assert_snapshot!(
		"leftover_cohort_state",
		run_err(root, &["step", "validate"])
	);

	release(root, "backend");
	release(root, "sdk");
	run_ok(root, &["step", "validate"]);
}
