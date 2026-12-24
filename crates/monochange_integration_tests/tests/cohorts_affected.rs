//! End-to-end CLI tests for `monochange cohorts affected --since`: which
//! cohorts each kind of change selects, invalid refs, and read-only behavior.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::time::SystemTime;

use monochange_test_helpers::copy_directory;
use monochange_test_helpers::fs::fixture_path_from;
use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::get_cargo_bin;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const GIT_REPO_ENV_VARS: [&str; 6] = [
	"GIT_DIR",
	"GIT_WORK_TREE",
	"GIT_COMMON_DIR",
	"GIT_INDEX_FILE",
	"GIT_OBJECT_DIRECTORY",
	"GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

fn isolated_command(program: impl AsRef<std::ffi::OsStr>, root: &Path) -> Command {
	let mut command = Command::new(program);

	for variable in GIT_REPO_ENV_VARS {
		command.env_remove(variable);
	}

	command
		.current_dir(root)
		.env_remove("RUST_LOG")
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env("GIT_CONFIG_GLOBAL", "/dev/null")
		.env("GIT_CONFIG_NOSYSTEM", "1")
		.env("GIT_AUTHOR_NAME", "Test User")
		.env("GIT_AUTHOR_EMAIL", "test@example.com")
		.env("GIT_COMMITTER_NAME", "Test User")
		.env("GIT_COMMITTER_EMAIL", "test@example.com");
	command
}

fn run_monochange(root: &Path, args: &[&str]) -> Output {
	isolated_command(get_cargo_bin("monochange"), root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn git(root: &Path, args: &[&str]) -> String {
	let output = isolated_command("git", root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed:\n{}",
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn commit_all(root: &Path, message: &str) {
	git(root, &["add", "--all"]);
	git(root, &["commit", "--quiet", "-m", message]);
}

fn apply_fixture(root: &Path, relative: &str) {
	copy_directory(
		&fixture_path_from(env!("CARGO_MANIFEST_DIR"), relative),
		root,
	);
}

/// Commit `fixture` with the given variants of `cohorts-affected` on top.
fn committed_workspace(fixture: &str, variants: &[&str]) -> TempDir {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), fixture);
	let root = tempdir.path();

	for variant in variants {
		apply_fixture(root, &format!("cohorts-affected/variants/{variant}"));
	}

	git(root, &["init", "--quiet", "-b", "main"]);
	commit_all(root, "initial commit");
	tempdir
}

fn workspace(variants: &[&str]) -> TempDir {
	committed_workspace("cohorts-affected/workspace", variants)
}

fn apply_change(root: &Path, change: &str) {
	apply_fixture(root, &format!("cohorts-affected/changes/{change}"));
}

fn affected_json(root: &Path, since: &str) -> Value {
	let output = run_monochange(
		root,
		&["cohorts", "affected", "--since", since, "--format", "json"],
	);
	assert!(
		output.status.success(),
		"cohorts affected --since {since} should succeed\nstderr:\n{}",
		String::from_utf8_lossy(&output.stderr)
	);
	serde_json::from_slice(&output.stdout)
		.unwrap_or_else(|error| panic!("parse cohorts affected JSON: {error}"))
}

/// Keep what explains the selection: the ids and each cohort's reasons.
fn selection(report: &Value) -> Value {
	let reasons = report["cohorts"]
		.as_array()
		.expect("cohorts should be a list")
		.iter()
		.filter(|cohort| cohort["affected"] == true)
		.map(|cohort| {
			(
				cohort["id"].as_str().unwrap_or_default().to_string(),
				cohort["reasons"].clone(),
			)
		})
		.collect::<serde_json::Map<_, _>>();

	json!({ "affected": report["affected"], "reasons": reasons })
}

#[rstest]
#[case::unchanged("unchanged", &[], &[])]
#[case::unrelated_source("unrelated_source", &["unrelated-source"], &[])]
#[case::changeset_added("changeset_added", &["changeset-added"], &[])]
#[case::changeset_edited("changeset_edited", &["changeset-edited"], &[])]
#[case::changeset_retargeted("changeset_retargeted", &["changeset-retargeted"], &[])]
#[case::changeset_renamed("changeset_renamed", &["changeset-renamed"], &[".changeset/api.md"])]
#[case::last_changeset_removed("last_changeset_removed", &[], &[".changeset/docs.md"])]
#[case::changelog("changelog", &["changelog"], &[])]
#[case::versioned_file("versioned_file", &["versioned-file"], &[])]
#[case::versioned_file_removed("versioned_file_removed", &[], &["packages/web/build/app.json"])]
#[case::release_value("release_value", &["release-value"], &[])]
#[case::cargo_lockfile("cargo_lockfile", &["cargo-lockfile"], &[])]
#[case::cargo_lockfile_removed("cargo_lockfile_removed", &[], &["Cargo.lock"])]
#[case::cargo_root_manifest("cargo_root_manifest", &["cargo-root-manifest"], &[])]
#[case::npm_lockfile("npm_lockfile", &["npm-lockfile"], &[])]
#[case::own_manifest("own_manifest", &["own-manifest"], &[])]
#[case::consumer_other_dependency("consumer_other_dependency", &["consumer-other-dependency"], &[])]
#[case::consumer_dependency_range("consumer_dependency_range", &["consumer-dependency-range"], &[])]
#[case::consumer_dependency_removed("consumer_dependency_removed", &["consumer-dependency-removed"], &[])]
#[case::dependency_version("dependency_version", &["dependency-version"], &[])]
#[case::dependency_metadata("dependency_metadata", &["dependency-metadata"], &[])]
#[case::configuration("configuration", &["configuration"], &[])]
#[case::overrides("overrides", &["overrides"], &[])]
#[case::prerelease_state("prerelease_state", &["prerelease-state"], &[])]
#[case::release_record("release_record", &["release-record"], &[])]
#[case::independent_changes("independent_changes", &["unrelated-source", "changeset-added", "changelog"], &[])]
fn change_selects_cohorts(#[case] name: &str, #[case] changes: &[&str], #[case] removed: &[&str]) {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	let base = git(root, &["rev-parse", "HEAD"]);

	for change in changes {
		apply_change(root, change);
	}

	for path in removed {
		fs::remove_file(root.join(path)).unwrap_or_else(|error| panic!("remove {path}: {error}"));
	}

	git(root, &["add", "--all"]);
	git(
		root,
		&["commit", "--quiet", "--allow-empty", "-m", "change"],
	);

	insta::assert_json_snapshot!(
		format!("change_{name}"),
		selection(&affected_json(root, &base))
	);
}

/// The workspace manifest a Cargo release had matters even when discovery no
/// longer finds it. Only the nearest one above the package counts, and
/// `frontend` releases no Cargo package.
#[rstest]
#[case::removed("removed", &[], &[], &["Cargo.toml"])]
#[case::invalid("invalid", &[], &["cargo-root-invalid"], &[])]
#[case::without_workspace("without_workspace", &[], &["cargo-root-without-workspace"], &[])]
#[case::moved("moved", &[], &["cargo-root-moved"], &["Cargo.toml"])]
#[case::nested_removed("nested_removed", &["cargo-nested-roots"], &[], &["crates/Cargo.toml"])]
#[case::outer_removed("outer_removed", &["cargo-nested-roots"], &[], &["Cargo.toml"])]
#[case::unrelated_removed("unrelated_removed", &["cargo-nested-roots"], &[], &["tools/Cargo.toml"])]
#[case::inherited_version_removed("inherited_version_removed", &["cargo-inherited-version"], &[], &["Cargo.toml"])]
fn former_cargo_root_selects_the_cargo_releases_below_it(
	#[case] name: &str,
	#[case] variants: &[&str],
	#[case] changes: &[&str],
	#[case] removed: &[&str],
) {
	let tempdir = workspace(variants);
	let root = tempdir.path();

	for change in changes {
		apply_change(root, change);
	}

	for path in removed {
		fs::remove_file(root.join(path)).unwrap_or_else(|error| panic!("remove {path}: {error}"));
	}

	commit_all(root, "change");

	insta::assert_json_snapshot!(
		format!("cargo_root_{name}"),
		selection(&affected_json(root, "HEAD~1"))
	);
}

/// `web` depends on `sdk-js`, which releases in group `sdk` with `sdk-core`,
/// which depends on `api-types`. So `frontend` lists pending changes of `sdk`
/// and `api-types`, but not of `api`, in its release request.
#[rstest]
#[case::last_removed("last_removed", &[], &[], &[], &[".changeset/sdk.md"])]
#[case::first_added("first_added", &[], &[], &["upstream-first"], &[])]
#[case::last_stops_releasing("last_stops_releasing", &[], &[], &["upstream-none"], &[])]
#[case::replaced_in_group("replaced_in_group", &[], &[], &["upstream-still-pending"], &[".changeset/sdk.md"])]
#[case::still_pending("still_pending", &["changes/upstream-still-pending"], &[], &[], &[".changeset/sdk.md"])]
#[case::edited("edited", &[], &[], &["upstream-edited"], &[])]
#[case::unrelated("unrelated", &[], &[], &[], &[".changeset/api.md"])]
#[case::development_dependency("development_dependency", &["variants/development-upstream"], &[], &[], &[".changeset/sdk.md"])]
#[case::no_downstream_release("no_downstream_release", &[], &[".changeset/web.md"], &[], &[".changeset/sdk.md"])]
#[case::dependency_removed("dependency_removed", &["changes/upstream-first"], &[], &["upstream-dependency-removed"], &[])]
fn upstream_change_selects_the_releases_that_list_it(
	#[case] name: &str,
	#[case] added_before: &[&str],
	#[case] removed_before: &[&str],
	#[case] changes: &[&str],
	#[case] removed: &[&str],
) {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	let remove = |paths: &[&str]| {
		for path in paths {
			fs::remove_file(root.join(path))
				.unwrap_or_else(|error| panic!("remove {path}: {error}"));
		}
	};

	for fixture in added_before {
		apply_fixture(root, &format!("cohorts-affected/{fixture}"));
	}

	remove(removed_before);
	git(root, &["add", "--all"]);
	git(root, &["commit", "--quiet", "--allow-empty", "-m", "base"]);

	for change in changes {
		apply_change(root, change);
	}

	remove(removed);
	commit_all(root, "change");

	insta::assert_json_snapshot!(
		format!("upstream_{name}"),
		selection(&affected_json(root, "HEAD~1"))
	);
}

/// A major release writes the constraint in the consumer's manifest, so any
/// change to that manifest makes the release request out of date.
#[test]
fn written_constraint_of_another_cohort_selects_the_releasing_cohort() {
	let tempdir = workspace(&["major-api-types"]);
	let root = tempdir.path();
	let manifest = root.join("crates/sdk-core/Cargo.toml");
	let contents = fs::read_to_string(&manifest)
		.unwrap_or_else(|error| panic!("read consumer manifest: {error}"));
	fs::write(&manifest, contents.replace("2021", "2024"))
		.unwrap_or_else(|error| panic!("edit consumer manifest: {error}"));
	commit_all(root, "chore: update the edition");

	insta::assert_json_snapshot!(selection(&affected_json(root, "HEAD~1")));
}

#[rstest]
#[case::with_lockfile_commands("lockfile_commands", "lockfile-commands", "npm-lockfile")]
#[case::unplannable_cohort("unplannable_cohort", "error-policy", "unrelated-source")]
#[case::unreadable_previous_changeset(
	"broken_changeset",
	"broken-changeset",
	"broken-changeset-fixed"
)]
fn variant_selects_cohorts(#[case] name: &str, #[case] variant: &str, #[case] change: &str) {
	let tempdir = workspace(&[variant]);
	let root = tempdir.path();
	apply_change(root, change);
	commit_all(root, "change");

	insta::assert_json_snapshot!(
		format!("variant_{name}"),
		selection(&affected_json(root, "HEAD~1"))
	);
	assert!(!root.join("lockfile-command-ran").exists());
}

/// Releasing one cohort empties it, so its release request can close, and
/// hands work to the cohort that consumes the released package. The release
/// request of `frontend` no longer lists it as an unreleased upstream.
#[test]
fn merged_release_selects_the_released_and_the_consuming_cohort() {
	let tempdir = workspace(&["major-api-types"]);
	let root = tempdir.path();
	let release = run_monochange(root, &["prepare", "--cohort", "backend"]);
	assert!(
		release.status.success(),
		"prepare --cohort backend should succeed\nstderr:\n{}",
		String::from_utf8_lossy(&release.stderr)
	);
	commit_all(root, "chore(release): backend");
	let report = affected_json(root, "HEAD~1");
	let backend = report["cohorts"]
		.as_array()
		.and_then(|cohorts| cohorts.iter().find(|cohort| cohort["id"] == "backend"))
		.expect("backend should be listed");

	assert_eq!(backend["affected"], true);
	assert_eq!(backend["pending_changesets"]["count"], 0);

	let settings = {
		let mut settings = insta::Settings::clone_current();
		settings.add_filter(r"handoff-[0-9a-f]+\.md", "handoff-[hash].md");
		settings
	};
	settings.bind(|| insta::assert_json_snapshot!(selection(&report)));
}

#[test]
fn merge_commit_selects_only_the_merged_cohort() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	git(root, &["switch", "--quiet", "-c", "theme"]);
	apply_change(root, "changeset-added");
	apply_change(root, "unrelated-source");
	commit_all(root, "feat: add a dark theme");
	git(root, &["switch", "--quiet", "main"]);
	fs::write(root.join("notes.txt"), "notes\n")
		.unwrap_or_else(|error| panic!("write notes: {error}"));
	commit_all(root, "docs: add notes");
	git(
		root,
		&["merge", "--quiet", "--no-ff", "-m", "merge", "theme"],
	);

	assert_eq!(
		affected_json(root, "HEAD^1")["affected"],
		json!(["frontend"])
	);
}

#[test]
fn diverged_history_selects_every_cohort() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	git(root, &["branch", "previous"]);
	git(
		root,
		&["commit", "--quiet", "--amend", "-m", "rewritten commit"],
	);

	insta::assert_json_snapshot!(selection(&affected_json(root, "previous")));
}

#[test]
fn uncommitted_changes_count_like_committed_ones() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	apply_change(root, "changeset-added");
	apply_change(root, "changeset-retargeted");

	insta::assert_json_snapshot!(selection(&affected_json(root, "HEAD")));

	git(root, &["add", "--all"]);

	assert_eq!(
		affected_json(root, "HEAD")["affected"],
		json!(["backend", "frontend", "sdk"])
	);
}

#[test]
fn workspace_below_the_repository_root_uses_its_own_paths() {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repository = tempdir.path();
	let root = repository.join("products/release tools");
	fs::create_dir_all(&root).unwrap_or_else(|error| panic!("create workspace directory: {error}"));
	apply_fixture(&root, "cohorts-affected/workspace");
	git(repository, &["init", "--quiet", "-b", "main"]);
	commit_all(repository, "initial commit");
	fs::create_dir_all(repository.join(".changeset"))
		.unwrap_or_else(|error| panic!("create outer directory: {error}"));
	fs::write(repository.join("monochange.toml"), "")
		.unwrap_or_else(|error| panic!("write outer configuration: {error}"));
	apply_change(&root, "changeset-added");
	commit_all(repository, "change");
	apply_change(&root, "changeset-edited");

	insta::assert_json_snapshot!(selection(&affected_json(&root, "HEAD~1")));
}

#[test]
fn output_formats_describe_the_same_report() {
	let tempdir = workspace(&[]);
	let root = tempdir.path();
	git(root, &["tag", "base"]);
	apply_change(root, "changeset-retargeted");
	fs::remove_file(root.join(".changeset/docs.md"))
		.unwrap_or_else(|error| panic!("remove changeset: {error}"));
	commit_all(root, "change");
	let args = ["cohorts", "affected", "--since", "base"];
	let text = run_monochange(root, &args);
	let compact = run_monochange(root, &[&args[..], &["--format", "json-min"]].concat());
	let matrix = run_monochange(
		root,
		&[&args[..], &["--format", "json-min", "--jq", ".affected"]].concat(),
	);
	let report = affected_json(root, "base");

	insta::assert_snapshot!("report_text", String::from_utf8_lossy(&text.stdout));
	insta::assert_json_snapshot!("report_json", report, { ".since.commit" => "[commit]" });
	assert_eq!(report["since"]["commit"], git(root, &["rev-parse", "base"]));
	assert_eq!(
		String::from_utf8_lossy(&matrix.stdout).trim(),
		r#"["default","backend","sdk"]"#
	);
	assert_eq!(
		serde_json::from_slice::<Value>(&compact.stdout)
			.unwrap_or_else(|error| panic!("parse compact JSON: {error}")),
		report
	);
	assert_eq!(
		String::from_utf8_lossy(&compact.stdout)
			.trim()
			.lines()
			.count(),
		1
	);
}

#[test]
fn workspace_without_cohorts_uses_the_default_cohort() {
	let tempdir = committed_workspace("cohorts/valid-no-cohorts", &[]);
	let root = tempdir.path();
	fs::write(root.join("notes.txt"), "notes\n")
		.unwrap_or_else(|error| panic!("write notes: {error}"));
	commit_all(root, "docs: add notes");

	assert_eq!(affected_json(root, "HEAD~1")["affected"], json!([]));

	let changeset = fs::read_dir(root.join(".changeset"))
		.unwrap_or_else(|error| panic!("read changesets: {error}"))
		.filter_map(Result::ok)
		.map(|entry| entry.path())
		.next()
		.expect("fixture should have a changeset");
	fs::remove_file(changeset).unwrap_or_else(|error| panic!("remove changeset: {error}"));
	commit_all(root, "chore: drop the changeset");

	insta::assert_json_snapshot!(selection(&affected_json(root, "HEAD~1")));
}

#[rstest]
#[case::legacy_workflow("legacy_workflow", "cohorts/valid-no-cohorts-cli-workflow")]
#[case::declared_cohorts("declared_cohorts", "cohorts/valid-cohorts-cli-workflow")]
fn cohorts_workflow_keeps_its_command_until_cohorts_are_declared(
	#[case] name: &str,
	#[case] fixture: &str,
) {
	let tempdir = committed_workspace(fixture, &[]);

	insta::assert_snapshot!(
		format!("workflow_{name}"),
		invocation_report(tempdir.path(), "HEAD")
	);
}

fn invocation_report(root: &Path, since: &str) -> String {
	let output = run_monochange(root, &["cohorts", "affected", &format!("--since={since}")]);

	format!(
		"success: {}\n----- stdout -----\n{}\n----- stderr -----\n{}",
		output.status.success(),
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	)
	.lines()
	.map(str::trim_end)
	.collect::<Vec<_>>()
	.join("\n")
}

#[rstest]
#[case::missing("missing", "origin/main")]
#[case::empty("empty", " ")]
#[case::git_option("git_option", "--output=written-by-git")]
#[case::exclusion("exclusion", "^HEAD")]
#[case::file("file", "HEAD:monochange.toml")]
#[case::zero_commit("zero_commit", "0000000000000000000000000000000000000000")]
fn invalid_since_ref_explains_what_to_pass(#[case] name: &str, #[case] since: &str) {
	let tempdir = workspace(&[]);

	insta::assert_snapshot!(
		format!("invalid_since_{name}"),
		invocation_report(tempdir.path(), since)
	);
	assert!(!tempdir.path().join("written-by-git").exists());
}

#[test]
fn since_is_required_and_the_workspace_must_be_a_git_repository() {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts-affected/workspace");
	let missing = run_monochange(tempdir.path(), &["cohorts", "affected"]);

	assert!(!missing.status.success());
	insta::assert_snapshot!("since_required", String::from_utf8_lossy(&missing.stderr));

	let outside = invocation_report(tempdir.path(), "HEAD");

	assert!(outside.starts_with("success: false"));
	assert!(outside.contains("not a git repository"), "{outside}");
}

#[test]
fn cut_cohorts_are_reported_like_rolling_ones() {
	let tempdir = committed_workspace("cohorts/valid-cut-overrides", &[]);

	insta::assert_snapshot!(invocation_report(tempdir.path(), "HEAD"));
}

#[test]
fn affected_help_works_without_configuration() {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let help = run_monochange(tempdir.path(), &["cohorts", "affected", "--help"]);

	assert!(help.status.success());
	insta::assert_snapshot!(String::from_utf8_lossy(&help.stdout));
}

/// Every file below `root`, including `.git`, with its contents and time.
fn file_states(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
	let mut states = BTreeMap::new();
	let mut directories = vec![root.to_path_buf()];

	while let Some(directory) = directories.pop() {
		for entry in
			fs::read_dir(&directory).unwrap_or_else(|error| panic!("read directory: {error}"))
		{
			let path = entry
				.unwrap_or_else(|error| panic!("read entry: {error}"))
				.path();

			if path.is_dir() {
				directories.push(path);
				continue;
			}

			let modified = fs::metadata(&path)
				.and_then(|metadata| metadata.modified())
				.unwrap_or_else(|error| panic!("read file time: {error}"));
			states.insert(
				path.clone(),
				(
					fs::read(&path).unwrap_or_else(|error| panic!("read file: {error}")),
					modified,
				),
			);
		}
	}

	states
}

/// A rewritten file with the same contents makes git's index stale, which a
/// plain `git status` or `git diff` would repair by writing the index.
#[test]
fn affected_writes_nothing_even_with_a_stale_index_and_edited_files() {
	let tempdir = workspace(&["major-api-types"]);
	let root = tempdir.path();
	git(root, &["config", "core.untrackedCache", "true"]);
	let source = root.join("crates/docs/src/lib.rs");
	let contents = fs::read(&source).unwrap_or_else(|error| panic!("read source: {error}"));
	fs::write(&source, contents).unwrap_or_else(|error| panic!("rewrite source: {error}"));
	fs::File::options()
		.write(true)
		.open(&source)
		.and_then(|file| file.set_modified(SystemTime::UNIX_EPOCH))
		.unwrap_or_else(|error| panic!("change the source time: {error}"));
	apply_change(root, "unrelated-source");
	apply_change(root, "changeset-added");
	let before = file_states(root);
	let report = affected_json(root, "HEAD");

	assert_eq!(report["affected"], json!(["frontend"]));
	assert!(file_states(root) == before, "the command changed a file");
}
