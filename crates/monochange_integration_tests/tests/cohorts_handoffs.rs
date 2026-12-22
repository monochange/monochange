//! End-to-end tests for dependency bumps that cross release cohorts.
//!
//! In the fixture `api-types` and `client` release in `backend`. The `js` and
//! `swift` packages of the `sdk` group and the `docs` package in the implicit
//! `default` cohort depend on them with the `handoff` policy, and `app` uses
//! `ignore`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

fn isolated(program: impl AsRef<std::ffi::OsStr>, root: &Path) -> Command {
	let mut command = Command::new(program);
	command
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env_remove("RUST_LOG")
		.env("GIT_CONFIG_GLOBAL", "/dev/null")
		.env("GIT_CONFIG_NOSYSTEM", "1")
		.env("GIT_AUTHOR_NAME", "Test User")
		.env("GIT_AUTHOR_EMAIL", "test@example.com")
		.env("GIT_COMMITTER_NAME", "Test User")
		.env("GIT_COMMITTER_EMAIL", "test@example.com");
	command
}

fn run(root: &Path, args: &[&str]) -> Output {
	isolated(get_cargo_bin("monochange"), root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn run_json(root: &Path, args: &[&str]) -> Value {
	let output = run(root, args);
	assert!(
		output.status.success(),
		"monochange {args:?} failed:\n{}",
		text(&output.stderr)
	);

	serde_json::from_slice(&output.stdout)
		.unwrap_or_else(|error| panic!("monochange {args:?} JSON: {error}"))
}

fn git(root: &Path, args: &[&str]) {
	let output = isolated("git", root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed:\n{}",
		text(&output.stderr)
	);
}

fn text(bytes: &[u8]) -> String {
	String::from_utf8_lossy(bytes).into_owned()
}

/// Copy the fixtures named by `layers` over each other into a fresh repository.
fn workspace(layers: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	for layer in layers {
		overlay(root, layer);
	}

	git(root, &["init", "--quiet", "-b", "main"]);
	commit_all(root);

	tempdir
}

fn overlay(root: &Path, layer: &str) {
	let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/cohorts-handoffs")
		.join(layer);
	copy_directory(&fixture, root);
}

fn commit_all(root: &Path) {
	git(root, &["add", "."]);
	git(root, &["commit", "--quiet", "-m", "fixture"]);
}

fn prepare(root: &Path, cohort: &str) -> Value {
	run_json(
		root,
		&[
			"step",
			"prepare-release",
			"--cohort",
			cohort,
			"--format",
			"json",
		],
	)
}

fn preview(root: &Path, cohort: &str) -> Value {
	run_json(root, &["preview", "--cohort", cohort, "--format", "json"])
}

/// Prepare and commit one cohort's release in two processes, so the commit
/// step has to accept the record the prepare step wrote.
fn release(root: &Path, cohort: &str) -> Value {
	let prepared = prepare(root, cohort);
	let output = run(
		root,
		&["step", "commit-release", "--cohort", cohort, "--no-verify"],
	);
	assert!(
		output.status.success(),
		"commit {cohort} release failed:\n{}",
		text(&output.stderr)
	);

	prepared
}

/// The release facts these tests are about.
fn summary(prepared: &Value) -> Value {
	json!({
		"released_packages": prepared["released_packages"],
		"release_targets": prepared["release_targets"]
			.as_array()
			.unwrap_or_else(|| panic!("release targets"))
			.iter()
			.map(|target| format!("{} {}", target["id"], target["version"]).replace('"', ""))
			.collect::<Vec<_>>(),
		"changed_files": prepared["changed_files"],
		"deleted_changesets": prepared["deleted_changesets"],
		"handoff_changesets": prepared["handoff_changesets"],
	})
}

fn handoff_paths(value: &Value) -> Vec<String> {
	serde_json::from_value(value["handoff_changesets"].clone())
		.unwrap_or_else(|error| panic!("hand-off changesets: {error}"))
}

/// Every workspace file outside `.git`, keyed by path.
fn files(root: &Path) -> BTreeMap<PathBuf, String> {
	fn visit(root: &Path, directory: &Path, files: &mut BTreeMap<PathBuf, String>) {
		for entry in fs::read_dir(directory)
			.unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
		{
			let path = entry
				.unwrap_or_else(|error| panic!("entry: {error}"))
				.path();

			if path.ends_with(".git") {
				continue;
			}

			if path.is_dir() {
				visit(root, &path, files);
				continue;
			}

			let contents = fs::read(&path).unwrap_or_else(|error| panic!("read file: {error}"));
			let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
			files.insert(relative, text(&contents));
		}
	}

	let mut files_by_path = BTreeMap::new();
	visit(root, root, &mut files_by_path);
	files_by_path
}

/// Files except the ignored caches under `.monochange/local/`.
fn durable_files(root: &Path) -> BTreeMap<PathBuf, String> {
	files(root)
		.into_iter()
		.filter(|(path, _)| !path.starts_with(".monochange/local"))
		.collect()
}

/// Concatenate the selected files under a header naming each path.
fn render(files: &BTreeMap<PathBuf, String>, keep: impl Fn(&str) -> bool) -> String {
	files
		.iter()
		.map(|(path, contents)| (path.to_string_lossy().replace('\\', "/"), contents))
		.filter(|(path, _)| keep(path))
		.map(|(path, contents)| format!("=== {path} ===\n{contents}"))
		.collect::<Vec<_>>()
		.join("\n")
}

fn record(root: &Path, cohort: &str) -> Value {
	let (_, contents) = files(root)
		.into_iter()
		.find(|(path, _)| {
			path.to_string_lossy()
				.contains(&format!("releases/{cohort}-"))
		})
		.unwrap_or_else(|| panic!("release record of `{cohort}`"));

	serde_json::from_str(&contents).unwrap_or_else(|error| panic!("release record: {error}"))
}

#[test]
fn major_release_hands_off_to_consumers_and_repairs_their_constraints() {
	let tempdir = workspace(&["workspace"]);
	let root = tempdir.path();
	let before = durable_files(root);

	// A preview reports the same hand-offs without writing them.
	let previewed = preview(root, "backend");
	assert_eq!(durable_files(root), before);

	let prepared = prepare(root, "backend");
	assert_eq!(
		previewed["handoff_changesets"],
		prepared["handoff_changesets"]
	);
	assert_json_snapshot!("major_backend_release", summary(&prepared));

	let after = durable_files(root);
	assert_snapshot!(
		"major_manifests_and_changesets",
		render(&after, |path| {
			path.starts_with(".changeset/") || path.ends_with("Cargo.toml")
		})
	);

	let record = record(root, "backend");
	assert_eq!(record["handoff_changesets"], prepared["handoff_changesets"]);
	assert_json_snapshot!(
		"major_backend_record",
		json!({
			"schema_version": record["schema_version"],
			"cohort": record["cohort"],
			"deleted_changesets": record["deleted_changesets"],
			"handoff_changesets": record["handoff_changesets"],
		})
	);

	let validate = run(root, &["step", "validate"]);
	assert!(validate.status.success(), "{}", text(&validate.stderr));
}

#[test]
fn major_release_warns_about_a_constraint_it_may_not_change() {
	let tempdir = workspace(&["workspace"]);
	let output = run(
		tempdir.path(),
		&["step", "prepare-release", "--cohort", "backend"],
	);
	assert!(output.status.success(), "{}", text(&output.stderr));
	assert_snapshot!("ignored_constraint_warning", text(&output.stderr));
}

#[test]
fn compatible_release_leaves_consumer_manifests_alone() {
	let tempdir = workspace(&["workspace", "minor"]);
	let root = tempdir.path();
	let before = durable_files(root);

	assert_json_snapshot!("minor_backend_release", summary(&prepare(root, "backend")));

	let after = durable_files(root);

	for consumer in ["app", "docs", "js", "swift"] {
		let manifest = PathBuf::from(format!("crates/{consumer}/Cargo.toml"));
		assert_eq!(after[&manifest], before[&manifest]);
	}
}

#[test]
fn preparing_the_same_release_again_writes_the_same_files() {
	let first = workspace(&["workspace"]);
	let second = workspace(&["workspace"]);
	prepare(first.path(), "backend");
	prepare(second.path(), "backend");

	let changesets = |root: &Path| render(&files(root), |path| path.starts_with(".changeset/"));
	assert_eq!(changesets(first.path()), changesets(second.path()));

	// Rebuild the release on top of files left over from the first attempt.
	git(first.path(), &["checkout", "--quiet", "--", "."]);
	let rebuilt = prepare(first.path(), "backend");
	assert_eq!(changesets(first.path()), changesets(second.path()));
	assert_eq!(
		rebuilt["handoff_changesets"],
		record(second.path(), "backend")["handoff_changesets"]
	);
}

#[test]
fn consumers_release_their_handoffs_on_their_own_schedule() {
	let tempdir = workspace(&["workspace"]);
	let root = tempdir.path();
	let first = handoff_paths(&release(root, "backend"));

	// A second release adds notes beside the ones that are still pending.
	overlay(root, "follow-up");
	commit_all(root);
	let pending = durable_files(root);
	let second = handoff_paths(&release(root, "backend"));
	let after_second = durable_files(root);

	for path in &first {
		let path = Path::new(path);
		assert_eq!(after_second[path], pending[path]);
		assert!(!second.contains(&path.display().to_string()));
	}

	let sdk = release(root, "sdk");
	assert_json_snapshot!("sequential_sdk_release", summary(&sdk));
	assert_eq!(sdk.get("handoff_changesets"), None);

	let docs = release(root, "default");
	assert_json_snapshot!("sequential_default_release", summary(&docs));

	let released = durable_files(root);
	// Release commits have no fixed date, so their hashes change on every run.
	insta::with_settings!({ filters => [(r"_Introduced in:_ [0-9a-f]+", "_Introduced in:_ [commit]")] }, {
		assert_snapshot!(
			"sequential_consumer_changelogs",
			render(&released, |path| {
				path.ends_with("CHANGELOG.md")
					&& !path.contains("api-types")
					&& !path.contains("client")
			})
		);
	});
	assert!(!released.keys().any(|path| path.starts_with(".changeset")));

	// `ignore` never queued a release.
	let app = run(root, &["preview", "--cohort", "app"]);
	assert!(!app.status.success());
}

#[test]
fn error_policy_blocks_the_release_before_anything_is_written() {
	let tempdir = workspace(&["workspace", "error"]);
	let root = tempdir.path();
	let before = files(root);
	let output = run(root, &["step", "prepare-release", "--cohort", "backend"]);

	assert!(!output.status.success());
	assert_snapshot!("error_policy", text(&output.stderr));
	assert_eq!(files(root), before);

	// The policy protects consumers; it does not restrict their own releases.
	assert_eq!(
		preview(root, "sdk")["released_packages"],
		json!(["js", "swift"])
	);
}

#[test]
fn all_cohort_preview_lists_handoffs_per_cohort_without_writing() {
	let tempdir = workspace(&["workspace"]);
	let root = tempdir.path();
	let before = files(root);
	let plans = preview(root, "all");
	let handoffs = plans
		.as_array()
		.unwrap_or_else(|| panic!("cohort plans"))
		.iter()
		.map(|entry| json!([entry["cohort"], entry["plan"]["handoff_changesets"]]))
		.collect::<Vec<_>>();

	assert_json_snapshot!("all_cohort_handoffs", handoffs);
	assert_eq!(files(root), before);
}

#[test]
fn without_cohorts_dependents_release_together() {
	let tempdir = workspace(&["workspace", "no-cohorts"]);
	let root = tempdir.path();
	let prepared = run_json(root, &["step", "prepare-release", "--format", "json"]);
	assert_json_snapshot!("no_cohorts_release", summary(&prepared));

	let after = durable_files(root);
	let record = after
		.iter()
		.find(|(path, _)| path.starts_with(".monochange/releases"))
		.map(|(_, contents)| serde_json::from_str::<Value>(contents))
		.unwrap_or_else(|| panic!("release record"))
		.unwrap_or_else(|error| panic!("release record: {error}"));
	assert_eq!(record["schema_version"], "0.12");
	assert_eq!(record.get("handoff_changesets"), None);
}

#[test]
fn release_keeps_the_version_another_cohort_inherits() {
	let tempdir = workspace(&["inherited-version"]);
	let root = tempdir.path();
	let before = durable_files(root);
	let prepared = prepare(root, "backend");

	assert_eq!(prepared["released_packages"], json!(["api"]));
	assert_eq!(
		prepared["changed_files"],
		json!([prepared["handoff_changesets"][0], "crates/api/Cargo.toml",])
	);
	assert_eq!(
		durable_files(root)[Path::new("Cargo.toml")],
		before[Path::new("Cargo.toml")]
	);
}

#[test]
fn major_release_updates_the_shared_dependency_but_not_the_inherited_version() {
	let tempdir = workspace(&["inherited-version", "inherited-version-major"]);
	let root = tempdir.path();
	prepare(root, "backend");

	assert_snapshot!(
		"inherited_version_manifests",
		render(&durable_files(root), |path| path.ends_with("Cargo.toml"))
	);
}
