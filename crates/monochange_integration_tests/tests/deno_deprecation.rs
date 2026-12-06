//! Integration coverage for the Deno/JSR deprecation warning.
//!
//! Deno packages must keep working: `discover` still finds them while the
//! deprecation warning is rendered once on stderr. Repositories without Deno
//! manifests must not see the warning.

#![allow(clippy::disallowed_methods)]

use std::path::Path;
use std::process::Command;
use std::process::Output;

use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use serde_json::Value;
use tempfile::TempDir;

const FIXTURE_ROOT: &str = "../../fixtures";

fn setup_workspace(relative: &str) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join(FIXTURE_ROOT)
		.join(relative);
	copy_directory(&fixture, tempdir.path());
	git(tempdir.path(), &["init"]);
	git(tempdir.path(), &["config", "user.name", "monochange-tests"]);
	git(
		tempdir.path(),
		&["config", "user.email", "monochange-tests@example.com"],
	);
	git(tempdir.path(), &["config", "commit.gpgsign", "false"]);
	git(tempdir.path(), &["add", "."]);

	git(tempdir.path(), &["commit", "-m", "initial"]);
	tempdir
}

fn run_cli(root: &Path, args: &[&str]) -> Output {
	Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env_remove("RUST_LOG")
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange: {error}"))
}

fn stdout_of(output: &Output) -> String {
	String::from_utf8(output.stdout.clone())
		.unwrap_or_else(|error| panic!("stdout was not UTF-8: {error}"))
}

fn stderr_of(output: &Output) -> String {
	String::from_utf8(output.stderr.clone())
		.unwrap_or_else(|error| panic!("stderr was not UTF-8: {error}"))
}

#[test]
fn discover_warns_about_deno_deprecation_and_still_finds_packages() {
	let tempdir = setup_workspace("deno/workspace");

	let text_output = run_cli(tempdir.path(), &["discover"]);
	assert!(
		text_output.status.success(),
		"discover failed\nstdout:\n{}\nstderr:\n{}",
		stdout_of(&text_output),
		stderr_of(&text_output)
	);
	let stderr = stderr_of(&text_output);
	assert_snapshot!(stderr);

	let json_output = run_cli(tempdir.path(), &["discover", "--format", "json"]);
	assert!(
		json_output.status.success(),
		"discover --format json failed\nstdout:\n{}\nstderr:\n{}",
		stdout_of(&json_output),
		stderr_of(&json_output)
	);
	let discovery: Value = serde_json::from_str(&stdout_of(&json_output))
		.unwrap_or_else(|error| panic!("discover JSON output: {error}"));
	assert_json_snapshot!(discovery);
}

#[test]
fn discover_without_deno_packages_prints_no_deprecation_warning() {
	let tempdir = setup_workspace("tests/cli-output/ungrouped-basic");

	let output = run_cli(tempdir.path(), &["discover"]);
	assert!(
		output.status.success(),
		"discover failed\nstdout:\n{}\nstderr:\n{}",
		stdout_of(&output),
		stderr_of(&output)
	);
	let stderr = stderr_of(&output);
	assert_snapshot!(stderr);
}
