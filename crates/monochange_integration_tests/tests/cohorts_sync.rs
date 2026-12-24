//! One sync pull request for the published releases of every release cohort.
//!
//! Every release is prepared, committed, and tagged by the real CLI on its own
//! frozen branch, so a sync replays what a release commit really carries.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::sync::Arc;
use std::sync::Mutex;

use httpmock::HttpMockRequest;
use httpmock::HttpMockResponse;
use httpmock::Method::GET;
use httpmock::Method::PATCH;
use httpmock::Method::POST;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output;
use monochange_test_helpers::git::git_output_trimmed;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const BACKEND_STATE: &str = ".monochange/prerelease-state/backend.json";

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/cohorts-sync")
		.join(relative)
}

fn workspace(overlays: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture_path("workspace"), root);

	for overlay in overlays {
		copy_directory(&fixture_path(overlay), root);
	}

	git(root, &["init", "--initial-branch", "main"]);
	git(root, &["config", "user.name", "monochange-tests"]);
	git(
		root,
		&["config", "user.email", "monochange-tests@example.com"],
	);
	git(root, &["config", "commit.gpgsign", "false"]);
	commit_all(root, "initial");

	tempdir
}

fn commit_all(root: &Path, message: &str) {
	git(root, &["add", "--all"]);
	git(root, &["commit", "--message", message]);
}

fn commit_overlay(root: &Path, overlay: &str) {
	copy_directory(&fixture_path(overlay), root);
	commit_all(root, overlay);
}

fn run(root: &Path, github_url: &str, args: &[&str]) -> Output {
	Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("GITHUB_API_URL", github_url)
		.env("GITHUB_TOKEN", "workflow-token")
		.env_remove("GH_TOKEN")
		.env_remove("RUST_LOG")
		.env_remove("MONOCHANGE_RELEASE_BACKEND")
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn run_ok(root: &Path, args: &[&str]) -> String {
	let output = run(root, "http://127.0.0.1:9", args);
	assert_success(args, &output);

	String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_success(args: &[&str], output: &Output) {
	assert!(
		output.status.success(),
		"monochange {args:?} failed\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
}

fn run_json(root: &Path, args: &[&str]) -> Value {
	let stdout = run_ok(root, args);

	serde_json::from_str(&stdout)
		.unwrap_or_else(|error| panic!("parse {args:?}: {error}\n{stdout}"))
}

/// Release `cohort` from `base` on its own frozen branch, then return to `main`.
fn release(root: &Path, cohort: &str, base: &str) {
	let branch = format!("release/{cohort}");
	git(root, &["checkout", "-B", &branch, base]);
	run_ok(root, &["step", "prepare-release", "--cohort", cohort]);
	run_ok(
		root,
		&["step", "commit-release", "--cohort", cohort, "--no-verify"],
	);
	run_ok(
		root,
		&["step", "tag-release", "--from", "HEAD", "--push=false"],
	);
	git(root, &["checkout", "main"]);
}

/// Replace every release commit with the cohort that made it.
fn redact_commits(root: &Path, text: &str) -> String {
	let mut redacted = text.to_string();

	for cohort in ["backend", "default", "sdk"] {
		let branch = format!("refs/heads/release/{cohort}");

		if git_output(root, &["for-each-ref", &branch]).is_empty() {
			continue;
		}

		let commit = git_output_trimmed(root, &["rev-parse", &branch]);
		redacted = redacted
			.replace(&commit, &format!("[{cohort} commit]"))
			.replace(&commit[..7], &format!("[{cohort} sha]"));
	}

	redacted
}

fn redact_json(root: &Path, value: &Value) -> Value {
	serde_json::from_str(&redact_commits(root, &value.to_string()))
		.unwrap_or_else(|error| panic!("redacted json: {error}"))
}

fn read(root: &Path, path: &str) -> String {
	std::fs::read_to_string(root.join(path)).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn handoff_files(root: &Path) -> Vec<String> {
	std::fs::read_dir(root.join(".changeset"))
		.into_iter()
		.flatten()
		.flatten()
		.map(|entry| entry.file_name().to_string_lossy().into_owned())
		.filter(|name| name.starts_with("handoff-"))
		.collect()
}

fn diff_from_head(root: &Path) -> String {
	git(root, &["add", "--all"]);
	let status = git_output(root, &["diff", "--cached", "--no-renames", "--name-status"]);
	let manifests = git_output(
		root,
		&["diff", "--cached", "--unified=0", "--", "*Cargo.toml"],
	);
	let changes = manifests
		.lines()
		.filter(|line| line.starts_with(['+', '-']) && !line.starts_with("---"))
		.collect::<Vec<_>>()
		.join("\n");

	format!("{status}\n{changes}\n")
}

#[test]
fn one_sync_request_covers_two_cohorts_that_released_the_same_version() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	release(root, "backend", "main");
	release(root, "default", "main");

	let preview = run_json(
		root,
		&["step", "open-sync-request", "--dry-run", "--format", "json"],
	);
	let request = &preview["release_request"];
	assert_eq!(
		git_output(root, &["status", "--porcelain"]),
		"",
		"a preview must not write"
	);
	assert_eq!(request["title"], request["commit_message"]["subject"]);
	assert_eq!(request["body"], request["commit_message"]["body"]);
	assert_json_snapshot!(
		"two_cohorts_request",
		json!({
			"title": request["title"],
			"head_branch": request["head_branch"],
			"base_branch": request["base_branch"],
		})
	);
	assert_snapshot!(
		"two_cohorts_request_body",
		redact_commits(root, request["body"].as_str().unwrap_or_default())
	);

	let report = run_json(root, &["step", "sync-release", "--format", "json"]);
	assert_json_snapshot!("two_cohorts_report", redact_json(root, &report));
	assert_snapshot!("two_cohorts_diff", diff_from_head(root));
	assert_eq!(handoff_files(root).len(), 1, "sdk still needs its handoff");

	// `main` moves before the sync request merges: a rerun syncs the same releases.
	git(root, &["reset", "--hard"]);
	commit_overlay(root, "moved-main");
	assert_snapshot!(
		"two_cohorts_text_report",
		redact_commits(
			root,
			&run_ok(root, &["step", "open-sync-request", "--dry-run"])
		)
	);
	let rerun = run_json(root, &["step", "sync-release", "--format", "json"]);
	assert_eq!(rerun, report);

	commit_all(root, "chore(release): sync");
	let after_merge = run_json(root, &["step", "sync-release", "--format", "json"]);
	assert_eq!(after_merge["status"], "up_to_date");
	assert_eq!(git_output(root, &["status", "--porcelain"]), "");
}

#[test]
fn sync_drops_a_handoff_that_another_collected_release_consumed() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	release(root, "backend", "main");
	release(root, "sdk", "release/backend");

	let report = run_json(root, &["step", "sync-release", "--format", "json"]);

	assert_json_snapshot!("consumed_handoff_report", redact_json(root, &report));
	assert_snapshot!("consumed_handoff_diff", diff_from_head(root));
	assert_eq!(handoff_files(root), Vec::<String>::new());
}

#[test]
fn sync_replays_each_cohorts_prerelease_state() {
	let tempdir = workspace(&["api-beta"]);
	let root = tempdir.path();
	release(root, "backend", "main");
	release(root, "default", "main");

	let beta = run_json(root, &["step", "sync-release", "--format", "json"]);
	assert_json_snapshot!("prerelease_report", redact_json(root, &beta));
	assert_eq!(
		read(root, BACKEND_STATE),
		git_output(root, &["show", &format!("release/backend:{BACKEND_STATE}")])
	);
	assert_eq!(
		read(root, "crates/api/CHANGELOG.md"),
		git_output(root, &["show", "release/backend:crates/api/CHANGELOG.md"])
	);
	commit_all(root, "chore(release): sync beta");

	// The stable release ends the series, so its sync removes the state.
	commit_overlay(root, "api-stable");
	release(root, "backend", "main");
	let stable = run_json(root, &["step", "sync-release", "--format", "json"]);
	assert_json_snapshot!("graduated_report", redact_json(root, &stable));
	assert!(!root.join(BACKEND_STATE).exists());
}

/// Record each request body and answer with `response`.
fn recorder(
	received: &Arc<Mutex<Vec<Value>>>,
	response: Value,
) -> impl Fn(&HttpMockRequest) -> HttpMockResponse + Send + Sync + 'static {
	let received = Arc::clone(received);

	move |request| {
		received
			.lock()
			.unwrap_or_else(|error| panic!("received: {error}"))
			.push(serde_json::from_slice(request.body_ref()).unwrap_or_default());

		HttpMockResponse::builder()
			.status(200)
			.header("content-type", "application/json")
			.body(response.to_string())
			.build()
	}
}

#[test]
fn a_rerun_on_a_moved_main_updates_the_open_sync_request() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	let origin = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	git(origin.path(), &["init", "--bare"]);
	let origin_path = origin.path().display().to_string();
	git(root, &["remote", "add", "origin", &origin_path]);
	release(root, "backend", "main");
	commit_overlay(root, "moved-main");
	release(root, "default", "main");

	let server = MockServer::start();
	let updates = Arc::new(Mutex::new(Vec::new()));
	server.mock(|when, then| {
		when.method(GET).path("/repos/acme/cohorts-sync/pulls");
		then.status(200).json_body(json!([{
			"number": 7,
			"node_id": "PR_7",
			"title": "chore(release): sync api/v1.1.0 to main",
			"body": "",
			"html_url": "https://github.com/acme/cohorts-sync/pull/7",
			"head": { "ref": "monochange/sync-release", "sha": "old" },
			"base": { "ref": "main" },
			"labels": [],
		}]));
	});
	server.mock(|when, then| {
		when.method(PATCH).path("/repos/acme/cohorts-sync/pulls/7");
		then.respond_with(recorder(
			&updates,
			json!({
				"number": 7,
				"node_id": "PR_7",
				"html_url": "https://github.com/acme/cohorts-sync/pull/7",
			}),
		));
	});
	server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/cohorts-sync/issues/7/labels");
		then.status(200).json_body(json!([]));
	});
	server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200).json_body(json!({
			"data": {
				"enablePullRequestAutoMerge": { "pullRequest": { "number": 7 } },
			},
		}));
	});

	let args = ["step", "open-sync-request", "--format", "json"];
	let output = run(root, &server.base_url(), &args);
	assert_success(&args, &output);
	let report = serde_json::from_slice::<Value>(&output.stdout)
		.unwrap_or_else(|error| panic!("json: {error}"));
	let request = &report["release_request"];

	let updates = updates
		.lock()
		.unwrap_or_else(|error| panic!("updates: {error}"));
	let [update] = updates.as_slice() else {
		panic!("expected one pull request update, got {updates:?}");
	};
	assert_eq!(
		git_output_trimmed(
			origin.path(),
			&["log", "-1", "--format=%s", "monochange/sync-release"]
		),
		update["title"].as_str().unwrap_or_default(),
	);
	assert_eq!(
		git_output_trimmed(root, &["rev-parse", "monochange/sync-release^"]),
		git_output_trimmed(root, &["rev-parse", "main"]),
	);
	assert_json_snapshot!(
		"rerun_updates_open_request",
		json!({
			"title": update["title"],
			"number": request["number"],
			"url": request["url"],
		})
	);
}

/// A squash would drop the second parent of the bridge commit, and with it the
/// release tags from the history of `main`.
#[rstest]
#[case::merge_pr("merge_pr", "MERGE")]
#[case::semantic_pr("semantic_pr", "SQUASH")]
fn auto_merge_keeps_the_bridge_commit_of_a_merge_pr_sync(
	#[case] mode: &str,
	#[case] merge_method: &str,
) {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	let origin = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	git(origin.path(), &["init", "--bare"]);
	let origin_path = origin.path().display().to_string();
	git(root, &["remote", "add", "origin", &origin_path]);
	release(root, "backend", "main");

	let server = MockServer::start();
	let mutations = Arc::new(Mutex::new(Vec::new()));
	server.mock(|when, then| {
		when.method(GET).path("/repos/acme/cohorts-sync/pulls");
		then.status(200).json_body(json!([]));
	});
	server.mock(|when, then| {
		when.method(POST)
			.path_prefix("/repos/acme/cohorts-sync/pulls");
		then.status(201)
			.json_body(json!({ "number": 7, "node_id": "PR_7" }));
	});
	server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/cohorts-sync/issues/7/labels");
		then.status(200).json_body(json!([]));
	});
	server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.respond_with(recorder(
			&mutations,
			json!({
				"data": {
					"enablePullRequestAutoMerge": { "pullRequest": { "number": 7 } },
				},
			}),
		));
	});

	let args = ["step", "open-sync-request", "--mode", mode];
	let output = run(root, &server.base_url(), &args);
	assert_success(&args, &output);

	let mutations = mutations
		.lock()
		.unwrap_or_else(|error| panic!("mutations: {error}"));
	let [mutation] = mutations.as_slice() else {
		panic!("expected one auto-merge mutation, got {mutations:?}");
	};
	assert_eq!(mutation["variables"]["mergeMethod"], merge_method);
}
