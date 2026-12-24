//! A Cargo release leaves the workspace root manifest alone unless something in
//! it follows the released versions.

use std::path::Path;
use std::process::Command;

use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const COHORT: &[&str] = &["--cohort", "backend"];

/// Release `api` in the workspace fixture with `overlays` on top. Return the
/// workspace and the release manifest.
fn release_api(overlays: &[&str], args: &[&str]) -> (TempDir, Value) {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let fixtures =
		Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/tests/cargo-workspace-manifest");
	copy_directory(&fixtures.join("workspace"), tempdir.path());

	for overlay in overlays {
		copy_directory(&fixtures.join(overlay), tempdir.path());
	}

	let output = Command::new(get_cargo_bin("monochange"))
		.current_dir(tempdir.path())
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env_remove("RUST_LOG")
		.args(["step", "prepare-release", "--format", "json"])
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("prepare release: {error}"));
	let manifest = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
		panic!(
			"release manifest: {error}\n{}",
			String::from_utf8_lossy(&output.stderr)
		)
	});

	(tempdir, manifest)
}

#[rstest]
#[case::without_cohorts(&[], &[])]
#[case::cohort(&["cohorts"], COHORT)]
fn a_release_adds_no_workspace_version(#[case] overlays: &[&str], #[case] args: &[&str]) {
	let (workspace, _) = release_api(overlays, args);
	let manifest = std::fs::read_to_string(workspace.path().join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("read Cargo.toml: {error}"));

	insta::allow_duplicates! {
		insta::assert_snapshot!("workspace_manifest", manifest);
	}
}

#[rstest]
#[case::without_cohorts(&[], &[])]
#[case::cohort(&["cohorts"], COHORT)]
fn an_unchanged_workspace_manifest_is_not_a_changed_file(
	#[case] overlays: &[&str],
	#[case] args: &[&str],
) {
	let (_workspace, manifest) = release_api(overlays, args);

	assert_eq!(manifest["changed_files"], json!(["crates/api/Cargo.toml"]));
}
