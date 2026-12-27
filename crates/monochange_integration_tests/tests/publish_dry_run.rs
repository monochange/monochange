//! A dry run must not publish anything. PyPI uploads and Go module tags have
//! no dry-run flag, so these tests watch what `uv` and git are asked to do.
//!
//! `uv` is a stub that records its arguments, and every registry request goes
//! to a local mock server that knows no package.

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use httpmock::MockServer;
use insta::assert_json_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output_trimmed;
use rstest::rstest;
use serde_json::Value;
use tempfile::TempDir;

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/publish-dry-run")
		.join(relative)
}

/// Copy the workspace into a repository whose only commit is the release.
/// `git commit-tree` needs no signing setup.
fn release_commit() -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture_path("workspace"), root);

	git(root, &["init", "--quiet", "-b", "main"]);
	git(root, &["add", "."]);
	let tree = git_output_trimmed(root, &["write-tree"]);
	let commit = git_output_trimmed(
		root,
		&[
			"-c",
			"user.name=monochange tests",
			"-c",
			"user.email=tests@example.com",
			"commit-tree",
			&tree,
			"-m",
			"chore(release): prepare release",
		],
	);
	git(root, &["update-ref", "refs/heads/main", &commit]);

	tempdir
}

fn path_with_tool_stubs() -> OsString {
	let mut paths = vec![fixture_path("tools")];
	paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
	env::join_paths(paths).unwrap_or_else(|error| panic!("join PATH: {error}"))
}

/// Run monochange and return its output with every `uv` call it made.
fn run(root: &Path, args: &[&str]) -> (String, String) {
	let registry = MockServer::start();
	let logs = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let uv_log = logs.path().join("uv.log");
	let mut command = Command::new(get_cargo_bin("monochange"));
	command
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_PYPI_API_URL", registry.url("/pypi"))
		.env("MONOCHANGE_GO_PROXY_URL", registry.url("/go"))
		.env("MONOCHANGE_TEST_UV_LOG", &uv_log)
		.env("PATH", path_with_tool_stubs())
		.args(args);

	// The test process may itself run inside GitHub Actions.
	for name in [
		"RUST_LOG",
		"CI",
		"GITHUB_ACTIONS",
		"GITHUB_REF",
		"GITHUB_REPOSITORY",
		"GITHUB_WORKFLOW_REF",
		"GITLAB_CI",
		"CIRCLECI",
	] {
		command.env_remove(name);
	}

	let output = command
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"));
	assert!(
		output.status.success(),
		"{args:?} failed:\n{}",
		String::from_utf8_lossy(&output.stderr)
	);

	let stdout =
		String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("stdout utf8: {error}"));
	let uv_calls = std::fs::read_to_string(&uv_log).unwrap_or_default();

	(stdout, uv_calls)
}

#[rstest]
#[case::publish_packages(&["publish", "packages", "--dry-run"], "build --out-dir dist\n")]
#[case::publish_readiness(&["publish", "readiness", "--from", "HEAD"], "build --out-dir dist\n")]
#[case::publish_placeholder(
	&["publish", "placeholder", "--dry-run", "--package", "python-app"],
	"",
)]
fn a_dry_run_uploads_no_python_package_and_creates_no_go_tag(
	#[case] args: &[&str],
	#[case] expected_uv_calls: &str,
) {
	let repository = release_commit();
	let root = repository.path();

	let (_, uv_calls) = run(root, args);
	let tags = git_output_trimmed(root, &["tag", "--list"]);

	assert_eq!((uv_calls.as_str(), tags.as_str()), (expected_uv_calls, ""));
}

#[test]
fn a_dry_run_reports_the_commands_it_ran() {
	let repository = release_commit();
	let args = ["step", "publish-packages", "--dry-run", "--format", "json"];

	let (stdout, _) = run(repository.path(), &args);
	let report: Value =
		serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("json: {error}\n{stdout}"));

	assert_json_snapshot!(report["package_publish"]);
}
