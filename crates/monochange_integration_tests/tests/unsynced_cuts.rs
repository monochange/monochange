//! Frozen cuts that are published but not synced back to `main` yet.
//!
//! Every release is prepared, committed, and tagged by the real CLI on its own
//! frozen branch, in a workspace without cohorts and in one with cohorts.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/unsynced-cuts")
		.join(relative)
}

/// Commit the workspace fixture, with `overlays` on top, to `main`.
fn workspace(overlays: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture_path("workspace"), root);
	git(root, &["init", "--initial-branch", "main"]);
	git(root, &["config", "user.name", "monochange-tests"]);
	git(
		root,
		&["config", "user.email", "monochange-tests@example.com"],
	);
	git(root, &["config", "commit.gpgsign", "false"]);
	commit_all(root, "initial");

	for overlay in overlays {
		commit_overlay(root, overlay);
	}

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

fn run_ok(root: &Path, args: &[&str]) -> String {
	let output = Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-06-15")
		.env("GITHUB_API_URL", "http://127.0.0.1:9")
		.env("GITHUB_TOKEN", "workflow-token")
		.env_remove("GH_TOKEN")
		.env_remove("RUST_LOG")
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"));
	assert!(
		output.status.success(),
		"monochange {args:?} failed:\n{}",
		String::from_utf8_lossy(&output.stderr)
	);

	String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run_json(root: &Path, args: &[&str]) -> Value {
	let stdout = run_ok(root, args);

	serde_json::from_str(&stdout)
		.unwrap_or_else(|error| panic!("parse {args:?}: {error}\n{stdout}"))
}

/// Land a change of `package` on `main`, publish a cut of `cohort` that releases
/// it, and return to `main`.
fn publish(root: &Path, cohort: &str, package: &str) {
	commit_overlay(root, &format!("change-{package}"));
	let branch = match cohort {
		"default" => format!("release/{package}"),
		_ => format!("release/{cohort}/{package}"),
	};
	git(root, &["checkout", "-B", &branch, "main"]);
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

fn sync(root: &Path, args: &[&str]) -> Value {
	run_json(
		root,
		&[&["step", "sync-release", "--format", "json"], args].concat(),
	)
}

/// The changed lines of a `git diff`, without release bookkeeping.
fn version_changes(root: &Path, arguments: &[&str]) -> String {
	let mut command = vec!["diff", "--unified=0", "--no-renames"];
	command.extend(arguments);

	if !arguments.contains(&"--") {
		command.extend(["--", ".", ":!.changeset", ":!.monochange"]);
	}

	let diff = git_output(root, &command);

	diff.lines()
		.filter(|line| line.starts_with("+++ ") || line.starts_with('+') || line.starts_with('-'))
		.filter(|line| !line.starts_with("--- "))
		.collect::<Vec<_>>()
		.join("\n")
}

/// The configuration to add, and the cohort that owns the group `platform`.
#[rstest]
#[case::without_cohorts(&[], "default")]
#[case::with_cohorts(&["cohorts"], "platform")]
fn the_sync_updates_the_versioned_files_of_a_group(
	#[case] overlays: &[&str],
	#[case] cohort: &str,
) {
	let tempdir = workspace(overlays);
	let root = tempdir.path();
	publish(root, cohort, "platform");

	// Bookkeeping leaves every version alone.
	let bookkeeping = sync(root, &["--mode", "bookkeeping_only"]);
	assert_eq!(bookkeeping["updated_manifests"], json!([]));
	assert_eq!(version_changes(root, &["HEAD"]), "");
	git(root, &["reset", "--hard"]);
	git(root, &["clean", "--force", "-d"]);

	let report = sync(root, &[]);
	assert_eq!(report["synced_tags"], json!(["platform/v1.1.0"]));
	assert_snapshot!(
		format!("synced_group_{cohort}"),
		version_changes(root, &["HEAD"])
	);
}

/// `main` can already have a later version of a member, and of the group's files.
#[rstest]
#[case::without_cohorts(&["newer-platform"], "default")]
#[case::with_cohorts(&["cohorts", "newer-platform"], "platform")]
fn the_sync_keeps_a_newer_group_version(#[case] overlays: &[&str], #[case] cohort: &str) {
	let tempdir = workspace(&overlays[..overlays.len() - 1]);
	let root = tempdir.path();
	publish(root, cohort, "platform");
	commit_overlay(root, overlays[overlays.len() - 1]);

	let report = sync(root, &[]);
	assert_eq!(report["synced_tags"], json!(["platform/v1.1.0"]));
	let files = report["updated_manifests"].to_string();
	assert!(files.contains("crates/macros/Cargo.toml"), "{files}");
	assert_eq!(version_changes(root, &["HEAD", "--", "docs"]), "");
}
