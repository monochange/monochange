//! The release cohort scenario matrix: what each kind of workspace lists, plans,
//! and writes.
//!
//! Every case snapshots the same three things, so the scenarios can be compared:
//! `cohorts list`, `prepare-release --dry-run --format json`, and the files that
//! the real `prepare-release` changes. Scenarios about several releases, release
//! requests, or invalid configuration have their own tests beside this file.

use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use httpmock::Method::GET;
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

/// Commit the `layers` of fixtures, each on top of the one before it, to `main`.
/// The tag is the last release of the workspaces that read versions from tags.
fn workspace(layers: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	for layer in layers {
		let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
			.join("../../fixtures/tests")
			.join(layer);
		copy_directory(&fixture, root);
	}

	git(root, &["init", "--initial-branch", "main"]);
	git(root, &["config", "user.name", "Test User"]);
	git(root, &["config", "user.email", "test@example.com"]);
	git(root, &["config", "commit.gpgsign", "false"]);
	git(root, &["add", "--all"]);
	git(root, &["commit", "--message", "initial"]);
	git(root, &["tag", "v1.0.0"]);

	tempdir
}

fn run(root: &Path, args: &[&str]) -> String {
	// Preparing a frozen cut looks for an open one and for the latest green
	// commit. There is neither.
	let github = MockServer::start();
	github.mock(|when, then| {
		when.method(GET);
		then.status(200).json_body(json!([]));
	});
	github.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200)
			.json_body(json!({ "data": { "repository": {} } }));
	});
	let no_config = if cfg!(windows) { "NUL" } else { "/dev/null" };
	let output = Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("GIT_CONFIG_GLOBAL", no_config)
		.env("GIT_CONFIG_NOSYSTEM", "1")
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env("GITHUB_API_URL", github.base_url())
		.env_remove("GITHUB_TOKEN")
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

	String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("utf-8 output: {error}"))
}

fn run_json(root: &Path, args: &[&str]) -> Value {
	serde_json::from_str(&run(root, args)).unwrap_or_else(|error| panic!("json: {error}"))
}

/// `step prepare-release`, for `cohort` if the workspace has cohorts.
fn prepare(root: &Path, cohort: Option<&str>, options: &[&str]) -> Value {
	let mut args = vec!["step", "prepare-release", "--format", "json"];
	args.extend(cohort.into_iter().flat_map(|cohort| ["--cohort", cohort]));
	args.extend(options);

	run_json(root, &args)
}

/// Replace the path of the workspace and the hash of its only commit.
fn redact(root: &Path, text: &str) -> String {
	let commit = git_output_trimmed(root, &["rev-parse", "HEAD"]);
	let canonical = root
		.canonicalize()
		.unwrap_or_else(|error| panic!("canonicalize: {error}"));

	text.replace(&commit, "[commit]")
		.replace(&commit[..7], "[commit]")
		.replace(&canonical.display().to_string(), "[workspace]")
		.replace(&root.display().to_string(), "[workspace]")
}

/// Move every multiline string out of `value`, and return each one under a header
/// with its location.
fn take_multiline(value: &mut Value, location: &str) -> String {
	match value {
		Value::String(text) if text.contains('\n') => {
			let text = std::mem::replace(text, "[multiline text]".to_string());

			format!("=== {location} ===\n{}\n\n", text.trim_end())
		}

		Value::Array(items) => {
			items
				.iter_mut()
				.enumerate()
				.map(|(index, item)| take_multiline(item, &format!("{location}/{index}")))
				.collect()
		}

		Value::Object(fields) => {
			fields
				.iter_mut()
				.map(|(field, item)| take_multiline(item, &format!("{location}/{field}")))
				.collect()
		}

		_ => String::new(),
	}
}

/// List what `git status` reports after a release, followed by the new contents
/// of every file. A release record repeats the plan, so only its path is listed.
fn written_files(root: &Path) -> String {
	git(root, &["add", "--all"]);
	let changes = git_output(root, &["diff", "--cached", "--no-renames", "--name-status"]);
	let mut rendered = format!("{}\n", changes.replace('\t', " "));

	for (status, path) in changes.lines().filter_map(|line| line.split_once('\t')) {
		if status == "D" || path.ends_with("release.json") {
			continue;
		}

		let contents = fs::read_to_string(root.join(PathBuf::from(path)))
			.unwrap_or_else(|error| panic!("read {path}: {error}"));
		rendered.push_str(&format!("=== {path} ===\n{}\n\n", contents.trim_end()));
	}

	rendered
}

#[rstest]
// Scenario 1: workspaces without cohorts.
#[case::no_cohorts_rolling("no_cohorts_rolling", &["cohorts/valid-no-cohorts"], &[None])]
#[case::no_cohorts_cut("no_cohorts_cut", &["release-cut/basic"], &[None])]
#[case::no_cohorts_tag_versions("no_cohorts_tag_versions", &["release-cut/versionless"], &[None])]
#[case::no_cohorts_prerelease(
	"no_cohorts_prerelease",
	&["cohorts-prerelease/workspace", "cohorts-prerelease/overlays/no-cohorts"],
	&[None]
)]
// Scenario 2: one named cohort plus `default`.
#[case::one_named(
	"one_named",
	&["cohorts-matrix/one-named-cohort"],
	&[Some("backend"), Some("default")]
)]
// Scenarios 3 and 4: a Cargo cohort, an npm cohort, and a group across both.
#[case::three_ecosystem_cohorts(
	"three_ecosystem_cohorts",
	&["cohorts-cuts/workspace"],
	&[Some("backend"), Some("client"), Some("frontend")]
)]
// Scenario 6: a major version that `sdk` and `docs` are handed and `app` ignores.
#[case::cross_cohort_major(
	"cross_cohort_major",
	&["cohorts-handoffs/workspace"],
	&[Some("backend"), Some("sdk")]
)]
// Scenario 9: a cohort on `alpha` beside a stable one.
#[case::prerelease_beside_stable(
	"prerelease_beside_stable",
	&["cohorts-prerelease/workspace"],
	&[Some("backend"), Some("web")]
)]
// Scenario 12: `api` is the primary owner, but gives up the badge. `frontend`
// claims it in the first workspace, and nobody does in the second.
#[case::explicit_latest("explicit_latest", &["cohorts/valid-all-assigned"], &[])]
#[case::primary_opt_out("primary_opt_out", &["cohorts/valid-primary-opt-out"], &[])]
fn cohort_scenario(#[case] name: &str, #[case] layers: &[&str], #[case] cohorts: &[Option<&str>]) {
	let listed = workspace(layers);
	assert_json_snapshot!(
		format!("{name}_list"),
		run_json(listed.path(), &["cohorts", "list", "--format", "json"])
	);

	for cohort in cohorts {
		let tempdir = workspace(layers);
		let root = tempdir.path();
		let slug = cohort.map_or_else(|| name.to_string(), |cohort| format!("{name}_{cohort}"));

		let planned = prepare(root, *cohort, &["--dry-run"]);
		assert_eq!(git_output(root, &["status", "--porcelain"]), "");
		let mut planned = serde_json::from_str(&redact(root, &planned.to_string()))
			.unwrap_or_else(|error| panic!("redacted plan: {error}"));
		let texts = take_multiline(&mut planned, "");
		assert_json_snapshot!(format!("{slug}_plan"), planned, {
			".changesets[].context.*.commit.authored_at" => "[date]",
			".changesets[].context.*.commit.committed_at" => "[date]",
		});

		if !texts.is_empty() {
			assert_snapshot!(format!("{slug}_plan_texts"), texts);
		}

		prepare(root, *cohort, &[]);
		// Prerelease state files record when they were written.
		insta::with_settings!({ filters => [(r#"_at": "[^"]+""#, r#"_at": "[date]""#)] }, {
			assert_snapshot!(format!("{slug}_files"), redact(root, &written_files(root)));
		});
	}
}

/// `serde_json::Value` sorts its fields, so the snapshots above cannot show that
/// a plan without cohorts still prints them in the order it always has.
#[test]
fn a_plan_without_cohorts_keeps_its_field_order() {
	let tempdir = workspace(&["cohorts/valid-no-cohorts"]);
	let plan = run(
		tempdir.path(),
		&["step", "prepare-release", "--dry-run", "--format", "json"],
	);
	let fields = plan
		.lines()
		.filter_map(|line| line.strip_prefix("  \""))
		.filter_map(|line| line.split_once("\": "))
		.map(|(field, _)| field)
		.collect::<Vec<_>>();

	assert_eq!(
		fields,
		[
			"command",
			"dry_run",
			"version",
			"group_version",
			"release_targets",
			"released_packages",
			"changed_files",
			"changelogs",
			"package_publications",
			"changesets",
			"deleted_changesets",
			"plan",
		]
	);
}
