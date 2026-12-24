//! Frozen cuts that are published but not synced back to `main` yet.
//!
//! Every release is prepared, committed, and tagged by the real CLI on its own
//! frozen branch, in a workspace without cohorts and in one with cohorts.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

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
/// it, and return to `main`. Returns the release commit.
fn publish(root: &Path, cohort: &str, package: &str) -> String {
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
	let commit = git_output_trimmed(root, &["rev-parse", "HEAD"]);
	git(root, &["checkout", "main"]);

	commit
}

fn sync(root: &Path, args: &[&str]) -> Value {
	run_json(
		root,
		&[&["step", "sync-release", "--format", "json"], args].concat(),
	)
}

/// The changed lines of a `git diff`, without changelogs and bookkeeping.
fn version_changes(root: &Path, arguments: &[&str]) -> String {
	let mut command = vec!["diff", "--unified=0", "--no-renames"];
	command.extend(arguments);

	if !arguments.contains(&"--") {
		command.extend(["--", "."]);
	}

	command.extend([":!.changeset", ":!.monochange", ":!*CHANGELOG.md"]);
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

/// Every cut in the order it is published before the first sync. The third one
/// releases a package that was published before.
const CUTS: [(&str, &str); 6] = [
	("backend", "worker"),
	("backend", "api"),
	("platform", "platform"),
	("frontend", "client"),
	("frontend", "web"),
	("backend", "api-again"),
];

/// Assert that Cargo accepts the constraints, versions, and lockfile of `root`.
fn assert_cargo_resolves(root: &Path) {
	let output = Command::new("cargo")
		.current_dir(root)
		.args(["metadata", "--locked", "--offline", "--format-version", "1"])
		.output()
		.unwrap_or_else(|error| panic!("run cargo metadata: {error}"));

	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
}

/// The release record that the release commit `revision` added.
fn record(root: &Path, revision: &str) -> Value {
	let path = git_output(
		root,
		&[
			"show",
			"--diff-filter=A",
			"--format=",
			"--name-only",
			revision,
			"--",
			".monochange/releases",
		],
	);
	let contents = git_output(root, &["show", &format!("{revision}:{}", path.trim())]);

	serde_json::from_str(&contents).unwrap_or_else(|error| panic!("record {path}: {error}"))
}

/// What a release record says was released.
fn released(record: &Value) -> Value {
	let ids = |field: &str, id: &str| {
		record[field]
			.as_array()
			.into_iter()
			.flatten()
			.map(|entry| entry[id].clone())
			.collect::<Vec<_>>()
	};

	json!({
		"packages": record["released_packages"],
		"versions": record["versions"],
		"targets": ids("release_targets", "tag_name"),
		"publications": ids("package_publications", "package"),
		"notes": ids("changelogs", "owner_id"),
	})
}

/// A cut writes the versions that its cohort published before, and nothing else
/// about those releases.
#[rstest]
#[case::without_cohorts(false)]
#[case::with_cohorts(true)]
fn a_cut_before_the_sync_contains_the_published_versions(#[case] has_cohorts: bool) {
	let overlays = if has_cohorts { &["cohorts"][..] } else { &[] };
	let mode = if has_cohorts { "cohorts" } else { "default" };
	let tempdir = workspace(overlays);
	let root = tempdir.path();
	let mut cuts = Vec::new();
	let mut records = Vec::new();

	for (cohort, package) in CUTS {
		let cohort = if has_cohorts { cohort } else { "default" };
		let commit = publish(root, cohort, package);
		git(root, &["checkout", "--quiet", &commit]);
		assert_cargo_resolves(root);
		git(root, &["checkout", "--quiet", "main"]);

		let changes = version_changes(root, &[&format!("{commit}~1"), &commit]);
		cuts.push(format!("# {package}\n{changes}"));
		records.push(released(&record(root, &commit)));
	}

	assert_snapshot!(format!("cuts_{mode}"), cuts.join("\n\n"));
	assert_json_snapshot!(format!("records_{mode}"), records);

	sync(root, &[]);
	assert_snapshot!(format!("synced_{mode}"), version_changes(root, &["HEAD"]));
	assert_cargo_resolves(root);
}

/// The version in `[workspace.package]` of the commit `revision`.
fn inherited_version(root: &Path, revision: &str) -> String {
	let manifest = git_output(root, &["show", &format!("{revision}:Cargo.toml")]);

	manifest
		.lines()
		.find_map(|line| line.strip_prefix("version = "))
		.unwrap_or_else(|| panic!("no inherited version in {manifest}"))
		.trim_matches('"')
		.to_string()
}

/// Only the group `platform` inherits `[workspace.package].version`, so other
/// versions in the same cut must not change it.
#[rstest]
#[case::without_cohorts(&["inherited-version"], ["1.0.0", "1.0.0", "1.1.0", "1.1.0"])]
#[case::with_cohorts(&["cohorts", "inherited-version"], ["1.0.0", "1.0.0", "1.1.0", "1.0.0"])]
fn a_cut_keeps_the_inherited_version_of_its_group(
	#[case] overlays: &[&str],
	#[case] expected: [&str; 4],
) {
	let tempdir = workspace(overlays);
	let root = tempdir.path();
	let has_cohorts = overlays.contains(&"cohorts");
	let publish_one = |cohort: &str, package: &str| {
		publish(root, if has_cohorts { cohort } else { "default" }, package)
	};
	let publish_next = |cohort: &str, package: &str| {
		let commit = publish_one(cohort, package);
		git(root, &["checkout", "--quiet", &commit]);
		assert_cargo_resolves(root);
		git(root, &["checkout", "--quiet", "main"]);

		inherited_version(root, &commit)
	};
	publish_one("backend", "worker");

	let versions = [
		publish_next("backend", "api"),
		publish_next("backend", "api-again"),
		publish_next("platform", "platform"),
		publish_next("frontend", "client"),
	];

	assert_eq!(versions, expected);
}

/// `api` is in another cohort than `worker`, and requires version 1 of it.
#[test]
fn a_cut_updates_the_constraints_that_exclude_a_published_version() {
	let tempdir = workspace(&["shared-upstream"]);
	let root = tempdir.path();
	publish(root, "platform", "worker-major");

	let commit = publish(root, "platform", "platform");
	git(root, &["checkout", "--quiet", &commit]);

	assert_cargo_resolves(root);
	assert_snapshot!(
		"excluded_constraint",
		version_changes(
			root,
			&["HEAD~1", "HEAD", "--", "crates/api", "crates/worker"]
		)
	);
}

/// The version of `worker` only lives in tags, and `client` publishes betas that
/// leave its manifest alone.
#[rstest]
#[case::tag_version("worker", "api", "crates/worker")]
#[case::unwritten_prerelease("client", "web", "packages/client")]
fn a_cut_leaves_unwritten_versions_out(
	#[case] published: &str,
	#[case] released: &str,
	#[case] path: &str,
) {
	let tempdir = workspace(&["unwritten-versions"]);
	let root = tempdir.path();
	publish(root, "default", published);

	let commit = publish(root, "default", released);

	assert_eq!(
		version_changes(root, &["main", &commit, "--", path, "docs"]),
		""
	);
}

/// Without the tag of its release, `worker` is only in the commit of a later cut
/// that wrote its version again.
#[rstest]
#[case::without_cohorts(&[], "default")]
#[case::with_cohorts(&["cohorts"], "backend")]
fn the_sync_ignores_the_versions_that_a_cut_only_contains(
	#[case] overlays: &[&str],
	#[case] cohort: &str,
) {
	let tempdir = workspace(overlays);
	let root = tempdir.path();
	publish(root, cohort, "worker");
	let commit = publish(root, cohort, "api");
	assert!(
		!version_changes(root, &["main", &commit, "--", "crates/worker/Cargo.toml"]).is_empty()
	);
	git(root, &["tag", "--delete", "worker/v1.1.0"]);

	let report = sync(root, &[]);

	assert_eq!(report["synced_tags"], json!(["api/v1.1.0"]));
	assert_snapshot!("synced_without_worker", version_changes(root, &["HEAD"]));
	assert_cargo_resolves(root);
}
