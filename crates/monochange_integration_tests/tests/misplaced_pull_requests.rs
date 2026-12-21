//! Integration tests for rejecting repository-wide `pull_requests` settings
//! placed directly under `[package.<id>]` or `[group.<id>]`.

use std::path::Path;
use std::process::Command;
use std::process::Output;

use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::get_cargo_bin;

fn validate(root: &Path) -> Output {
	Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env_remove("RUST_LOG")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.args(["step", "validate"])
		.output()
		.unwrap_or_else(|error| panic!("run validate: {error}"))
}

fn assert_validate_rejected(fixture: &str) -> String {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), fixture);
	let output = validate(tempdir.path());

	assert!(
		!output.status.success(),
		"validate should fail for {fixture}\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8(output.stderr).unwrap_or_else(|error| panic!("stderr was not UTF-8: {error}"))
}

#[test]
fn validate_rejects_misplaced_package_pull_requests() {
	let stderr = assert_validate_rejected("config/rejects-misplaced-package-pull-requests");
	insta::assert_snapshot!(stderr);
}

#[test]
fn validate_rejects_misplaced_group_pull_requests() {
	let stderr = assert_validate_rejected("config/rejects-misplaced-group-pull-requests");
	insta::assert_snapshot!(stderr);
}
