#![allow(clippy::disallowed_methods)]

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use httpmock::Method::GET;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output_trimmed;
use serde_json::Value;
use tempfile::TempDir;

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/publish-packages-from")
		.join(relative)
}

fn commit_synthetic_tree(root: &Path, parent: Option<&str>, message: &str, date: &str) -> String {
	git(root, &["add", "."]);
	let tree = git_output_trimmed(root, &["write-tree"]);
	let mut command = Command::new("git");
	command.current_dir(root);
	for variable in [
		"GIT_DIR",
		"GIT_WORK_TREE",
		"GIT_COMMON_DIR",
		"GIT_INDEX_FILE",
		"GIT_OBJECT_DIRECTORY",
		"GIT_ALTERNATE_OBJECT_DIRECTORIES",
	] {
		command.env_remove(variable);
	}
	command
		.env("GIT_AUTHOR_NAME", "monochange tests")
		.env("GIT_AUTHOR_EMAIL", "monochange-tests@example.com")
		.env("GIT_AUTHOR_DATE", date)
		.env("GIT_COMMITTER_NAME", "monochange tests")
		.env("GIT_COMMITTER_EMAIL", "monochange-tests@example.com")
		.env("GIT_COMMITTER_DATE", date)
		.args(["commit-tree", tree.as_str(), "-m", message]);
	if let Some(parent) = parent {
		command.args(["-p", parent]);
	}
	let output = command
		.output()
		.unwrap_or_else(|error| panic!("commit-tree: {error}"));
	assert!(
		output.status.success(),
		"git commit-tree failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let commit = String::from_utf8(output.stdout)
		.unwrap_or_else(|error| panic!("commit-tree output utf8: {error}"))
		.trim()
		.to_string();
	git(root, &["update-ref", "refs/heads/main", commit.as_str()]);
	commit
}

fn setup_release_history() -> (TempDir, String) {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture_path("release-commit"), root);
	git(root, &["init", "-b", "main"]);
	let release_commit = commit_synthetic_tree(
		root,
		None,
		"chore(release): prepare release",
		"2026-01-01T00:00:00Z",
	);

	copy_directory(&fixture_path("head-update"), root);
	let head_commit = commit_synthetic_tree(
		root,
		Some(&release_commit),
		"chore(release): prepare next release",
		"2026-01-02T00:00:00Z",
	);
	assert_ne!(release_commit, head_commit);

	(tempdir, release_commit)
}

fn path_with_tool_stubs() -> OsString {
	let mut paths = vec![fixture_path("tools")];
	paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
	env::join_paths(paths).unwrap_or_else(|error| panic!("join PATH: {error}"))
}

fn unpublished_npm_registry() -> MockServer {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(GET).path("/npm/app");
		then.status(404).json_body(serde_json::json!({
			"error": "Not found"
		}));
	});
	server
}

fn run_publish_packages_command(
	root: &Path,
	registry: &MockServer,
	extra_args: &[&str],
	dry_run: bool,
) -> Output {
	let mut command = Command::new(get_cargo_bin("monochange"));
	command
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_NPM_REGISTRY_URL", registry.url("/npm"))
		.env("MONOCHANGE_TEST_NPM_LOG", root.join(".npm-stub.log"))
		.env("PATH", path_with_tool_stubs())
		.env_remove("RUST_LOG");

	// The test process may itself run inside GitHub Actions; the run must be
	// deterministic outside any CI context.
	for name in [
		"CI",
		"GITHUB_ACTIONS",
		"GITHUB_EVENT_NAME",
		"GITHUB_REF",
		"GITHUB_REF_NAME",
		"GITHUB_REF_TYPE",
		"GITHUB_REPOSITORY",
		"GITHUB_WORKFLOW",
		"GITHUB_WORKFLOW_REF",
		"GITHUB_ENVIRONMENT",
		"GITLAB_CI",
		"CIRCLECI",
		"PUB_TOKEN",
		"ACTIONS_ID_TOKEN_REQUEST_URL",
		"ACTIONS_ID_TOKEN_REQUEST_TOKEN",
	] {
		command.env_remove(name);
	}

	command.args(["step", "publish-packages", "--format", "json"]);
	if dry_run {
		command.arg("--dry-run");
	}
	command.args(extra_args);
	command
		.output()
		.unwrap_or_else(|error| panic!("run publish packages: {error}"))
}

fn run_publish_packages(root: &Path, registry: &MockServer, extra_args: &[&str]) -> Output {
	run_publish_packages_command(root, registry, extra_args, true)
}

fn assert_success(output: &Output, what: &str) {
	assert!(
		output.status.success(),
		"{what} failed\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
}

fn package_publish_json(output: &Output) -> Value {
	let value: Value = serde_json::from_slice(&output.stdout)
		.unwrap_or_else(|error| panic!("parse publish packages json: {error}"));
	value["package_publish"].clone()
}

#[test]
fn publish_packages_from_reads_the_release_record_at_the_selected_ref() {
	let (tempdir, release_commit) = setup_release_history();
	let registry = unpublished_npm_registry();

	let output = run_publish_packages(
		tempdir.path(),
		&registry,
		&["--from", release_commit.as_str()],
	);
	assert_success(&output, "publish packages --from release commit");

	assert_json_snapshot!("from_release_commit", package_publish_json(&output));
}

#[test]
fn publish_packages_without_from_reads_the_release_record_at_head() {
	let (tempdir, _release_commit) = setup_release_history();
	let registry = unpublished_npm_registry();

	let output = run_publish_packages(tempdir.path(), &registry, &[]);
	assert_success(&output, "publish packages without --from");

	assert_json_snapshot!("default_head", package_publish_json(&output));
}

#[test]
fn publish_packages_from_rejects_a_historical_ref_during_a_real_publish() {
	let (tempdir, release_commit) = setup_release_history();
	let registry = MockServer::start();
	let lookup = registry.mock(|when, then| {
		when.method(GET).path("/npm/app");
		then.status(200)
			.json_body(serde_json::json!({ "versions": {} }));
	});

	let output = run_publish_packages_command(
		tempdir.path(),
		&registry,
		&["--from", release_commit.as_str()],
		false,
	);
	assert!(
		!output.status.success(),
		"historical --from real publish should fail closed"
	);
	assert_eq!(
		lookup.calls(),
		0,
		"mismatched --from must not contact the registry"
	);
	assert!(
		!tempdir.path().join(".npm-stub.log").exists(),
		"mismatched --from must not invoke npm publish"
	);
	let head_commit = git_output_trimmed(tempdir.path(), &["rev-parse", "HEAD"]);
	let release_short = &release_commit[..7];
	let head_short = &head_commit[..7];
	let stderr = String::from_utf8_lossy(&output.stderr);
	insta::with_settings!({
		filters => vec![
			(release_commit.as_str(), "[release-commit]"),
			(head_commit.as_str(), "[head-commit]"),
			(release_short, "[release-commit-short]"),
			(head_short, "[head-commit-short]"),
		],
	}, {
		assert_snapshot!("historical_ref_mismatch", stderr.trim_end());
	});
}

#[test]
fn publish_packages_from_rejects_an_invalid_ref() {
	let (tempdir, _release_commit) = setup_release_history();
	let registry = unpublished_npm_registry();

	let output = run_publish_packages(tempdir.path(), &registry, &["--from", "missing-ref"]);
	assert!(!output.status.success(), "--from missing-ref should fail");
	let stderr = String::from_utf8_lossy(&output.stderr);

	assert_snapshot!("invalid_ref", stderr.trim_end());
}
