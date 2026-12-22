//! End-to-end tests for versions that packages require from other cohorts.
//!
//! Every registry request goes to a local mock server, and no test publishes.

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use httpmock::Method::GET;
use httpmock::Mock;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output_trimmed;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const ARTIFACT: &str = ".monochange/local/readiness.json";

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests")
		.join(relative)
}

/// Copy the workspace with `overlays` on top into a repository whose only
/// commit is the `sdk` release. `git commit-tree` needs no signing setup.
fn release_commit(overlays: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	for overlay in [&["workspace"], overlays].concat() {
		copy_directory(
			&fixture_path("cohorts-dependency-readiness").join(overlay),
			root,
		);
	}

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
			"chore(release): prepare release (sdk)",
		],
	);
	git(root, &["update-ref", "refs/heads/main", &commit]);

	tempdir
}

fn path_with_tool_stubs() -> OsString {
	let mut paths = vec![fixture_path("publish-packages-from/tools")];
	paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
	env::join_paths(paths).unwrap_or_else(|error| panic!("join PATH: {error}"))
}

fn serve<'a>(server: &'a MockServer, package: &str, versions: &[&str]) -> Mock<'a> {
	let versions = versions
		.iter()
		.map(|version| ((*version).to_string(), json!({})))
		.collect::<serde_json::Map<_, _>>();
	let path = format!("/npm/{package}");

	server.mock(|when, then| {
		when.method(GET).path(path);
		then.status(200).json_body(json!({ "versions": versions }));
	})
}

/// A registry with the previous `sdk` release and every version it needs,
/// except for `acme-api`, which each test serves itself.
fn registry() -> MockServer {
	let server = MockServer::start();
	for package in ["acme-web", "acme-cli", "acme-icons"] {
		serve(&server, package, &["1.0.0"]);
	}
	serve(&server, "acme-types", &["1.2.0", "1.3.0"]);
	serve(&server, "acme-theme", &["2.0.0"]);

	server
}

fn run(root: &Path, registry: &MockServer, args: &[&str]) -> Output {
	let mut command = Command::new(get_cargo_bin("monochange"));
	command
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_NPM_REGISTRY_URL", registry.url("/npm"))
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

	command
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn run_ok(root: &Path, registry: &MockServer, args: &[&str]) -> String {
	let output = run(root, registry, args);
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(output.status.success(), "{args:?} failed:\n{stderr}");

	String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("stdout utf8: {error}"))
}

fn run_err(root: &Path, registry: &MockServer, args: &[&str]) -> String {
	let output = run(root, registry, args);
	assert!(!output.status.success(), "{args:?} unexpectedly succeeded");

	String::from_utf8(output.stderr).unwrap_or_else(|error| panic!("stderr utf8: {error}"))
}

/// Check readiness of the release at `HEAD` as JSON.
fn readiness(root: &Path, registry: &MockServer, extra: &[&str]) -> Value {
	let mut args = vec!["publish", "readiness", "--from", "HEAD", "--format", "json"];
	args.extend(extra);
	let stdout = run_ok(root, registry, &args);

	serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("json: {error}\n{stdout}"))
}

/// The parts of a report that depend on other cohorts.
fn summary(report: &Value, registry: &MockServer) -> Value {
	let packages = report["packages"]
		.as_array()
		.unwrap_or_else(|| panic!("packages: {report}"))
		.iter()
		.map(|package| json!([package["package"], package["status"]]))
		.collect::<Vec<_>>();
	let summary = json!({
		"status": report["status"],
		"check": report["cross_cohort_dependencies"],
		"packages": packages,
		"findings": report["order_findings"],
	});

	serde_json::from_str(
		&summary
			.to_string()
			.replace(&registry.base_url(), "[registry]"),
	)
	.unwrap_or_else(|error| panic!("summary: {error}"))
}

/// Package ids in the publish plan that readiness artifact `ARTIFACT` allows.
fn planned_packages(root: &Path, registry: &MockServer, extra: &[&str]) -> Vec<String> {
	plan(
		root,
		registry,
		&[&["--readiness", ARTIFACT], extra].concat(),
	)
}

/// Package ids in the publish plan for `extra`.
fn plan(root: &Path, registry: &MockServer, extra: &[&str]) -> Vec<String> {
	let mut args = vec!["step", "plan-publish-rate-limits", "--format", "json"];
	args.extend(extra);
	let stdout = run_ok(root, registry, &args);
	let plan = serde_json::from_str::<Value>(&stdout)
		.unwrap_or_else(|error| panic!("json: {error}\n{stdout}"));
	let mut packages = Vec::new();
	collect_batch_packages(&plan, &mut packages);
	packages.sort();
	packages.dedup();

	packages
}

fn collect_batch_packages(value: &Value, packages: &mut Vec<String>) {
	match value {
		Value::Array(items) => {
			items
				.iter()
				.for_each(|item| collect_batch_packages(item, packages));
		}
		Value::Object(fields) => {
			for (name, field) in fields {
				if name == "batches" {
					for batch in field.as_array().into_iter().flatten() {
						packages.extend(
							batch["packages"]
								.as_array()
								.into_iter()
								.flatten()
								.filter_map(Value::as_str)
								.map(ToString::to_string),
						);
					}
				} else {
					collect_batch_packages(field, packages);
				}
			}
		}
		_ => {}
	}
}

#[rstest]
#[case::available("available", &["1.4.0", "1.5.0"])]
#[case::compatible("compatible", &["1.6.0"])]
#[case::outdated("outdated", &["1.4.0"])]
#[case::next_major("next_major", &["2.0.0"])]
fn readiness_compares_required_ranges_with_published_versions(
	#[case] name: &str,
	#[case] versions: &[&str],
	#[values("warn", "block")] check: &str,
) {
	let root = release_commit(&[]);
	let registry = registry();
	let api = serve(&registry, "acme-api", versions);
	let report = readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", check],
	);

	assert_json_snapshot!(format!("{name}_{check}"), summary(&report, &registry));
	assert_eq!(api.calls(), 1);
}

#[rstest]
fn readiness_keeps_failed_lookups_apart_from_missing_versions(
	#[values("warn", "block")] check: &str,
) {
	let root = release_commit(&[]);
	let registry = registry();
	registry.mock(|when, then| {
		when.method(GET).path("/npm/acme-api");
		then.status(503);
	});
	let report = readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", check],
	);

	assert_json_snapshot!(
		format!("lookup_failed_{check}"),
		summary(&report, &registry)
	);
}

#[test]
fn readiness_warns_by_default_and_reports_text_and_markdown() {
	let root = release_commit(&[]);
	let registry = registry();
	serve(&registry, "acme-api", &["1.4.0"]);
	let default = readiness(root.path(), &registry, &[]);
	let warn = readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", "warn"],
	);
	let commit = git_output_trimmed(root.path(), &["rev-parse", "HEAD"]);

	assert_eq!(default, warn);
	insta::with_settings!({
		filters => vec![(commit.as_str(), "[commit]"), (&commit[..7], "[commit]")],
	}, {
		for format in ["text", "markdown"] {
			let output = run_ok(
				root.path(),
				&registry,
				&[
					"publish", "readiness", "--from", "HEAD", "--format", format,
					"--cross-cohort-dependencies", "block",
				],
			);
			assert_snapshot!(format!("blocked_report_{format}"), output);
		}
	});
}

#[test]
fn readiness_checks_only_the_selected_packages() {
	let root = release_commit(&[]);
	let registry = registry();
	let api = serve(&registry, "acme-api", &["1.4.0"]);
	let block = ["--cross-cohort-dependencies", "block"];
	let icons = [&block[..], &["--package", "icons"]].concat();
	let report = readiness(root.path(), &registry, &icons);

	assert_eq!(report["status"], "ready");
	assert_eq!(report.get("order_findings"), None);
	assert_eq!(api.calls(), 0);

	let web = [&block[..], &["--package", "web"]].concat();
	let report = readiness(root.path(), &registry, &web);

	assert_eq!(report["status"], "blocked");
	assert_eq!(report["order_findings"].as_array().map(Vec::len), Some(1));
}

#[test]
fn readiness_ignores_packages_that_are_already_published() {
	let root = release_commit(&[]);
	let registry = MockServer::start();
	for package in ["acme-web", "acme-cli", "acme-icons"] {
		serve(&registry, package, &["1.1.0"]);
	}
	let api = serve(&registry, "acme-api", &["1.4.0"]);
	let report = readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", "block"],
	);

	assert_eq!(report["status"], "ready");
	assert_eq!(report["packages"][0]["status"], "already_published");
	assert_eq!(api.calls(), 0);
}

#[test]
fn readiness_without_cohorts_checks_nothing_new() {
	let root = release_commit(&["no-cohorts"]);
	let registry = registry();
	let api = serve(&registry, "acme-api", &["1.4.0"]);
	let default = readiness(root.path(), &registry, &[]);
	let block = readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", "block"],
	);

	assert_eq!(default, block);
	assert_eq!(api.calls(), 0);
	assert_json_snapshot!("no_cohorts", default, {
		".resolved_commit" => "[commit]",
		".record_commit" => "[commit]",
		".input_fingerprint" => "[fingerprint]",
		".package_set_fingerprint" => "[multiline text]",
	});
	assert_snapshot!(
		"no_cohorts_package_set",
		default["package_set_fingerprint"].as_str().unwrap()
	);
}

#[test]
fn blocking_artifacts_never_plan_blocked_packages() {
	let root = release_commit(&[]);
	let registry = registry();
	serve(&registry, "acme-api", &["1.4.0"]);
	readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", "block", "--output", ARTIFACT],
	);

	// `cli` needs `web`, which needs the missing version of `api`.
	assert_eq!(planned_packages(root.path(), &registry, &[]), ["icons"]);
	assert_snapshot!(
		"artifact_all_blocked",
		run_err(
			root.path(),
			&registry,
			&[
				"step",
				"plan-publish-rate-limits",
				"--readiness",
				ARTIFACT,
				"--package",
				"web",
			],
		)
	);
}

#[test]
fn blocking_artifacts_are_checked_again_when_they_are_used() {
	let root = release_commit(&[]);
	let registry = registry();
	let mut published = serve(&registry, "acme-api", &["1.5.0"]);
	let block = ["--cross-cohort-dependencies", "block", "--output", ARTIFACT];
	let report = readiness(root.path(), &registry, &block);
	assert_eq!(report["status"], "ready");
	assert_eq!(
		planned_packages(root.path(), &registry, &[]),
		["cli", "icons", "web"]
	);

	published.delete();
	serve(&registry, "acme-api", &["1.4.0"]);

	assert_eq!(planned_packages(root.path(), &registry, &[]), ["icons"]);
}

#[test]
fn warning_artifacts_plan_every_package_without_more_lookups() {
	let root = release_commit(&[]);
	let registry = registry();
	let api = serve(&registry, "acme-api", &["1.4.0"]);
	readiness(root.path(), &registry, &["--output", ARTIFACT]);

	assert_eq!(
		planned_packages(root.path(), &registry, &[]),
		["cli", "icons", "web"]
	);
	assert_eq!(api.calls(), 1);
}

/// npm rejects trusted publishing for a package it has never served, so the
/// `trusted` release blocks every package that `registry` does not know.
fn registry_with_previous_versions_of(packages: &[&str]) -> MockServer {
	let registry = MockServer::start();
	for package in packages {
		serve(&registry, package, &["1.0.0"]);
	}

	registry
}

#[rstest]
#[case::release(&[])]
#[case::all(&["--all"])]
#[case::package(&["--package", "web"])]
#[case::all_package(&["--all", "--package", "web"])]
fn warning_artifacts_never_plan_an_entirely_blocked_selection(#[case] selection: &[&str]) {
	let root = release_commit(&["trusted"]);
	let registry = registry_with_previous_versions_of(&[]);
	let report = readiness(root.path(), &registry, &["--output", ARTIFACT]);
	assert_eq!(report["status"], "blocked");

	let mut args = vec!["step", "plan-publish-rate-limits", "--readiness", ARTIFACT];
	args.extend(selection);
	assert_snapshot!(
		"warning_artifact_all_blocked",
		run_err(root.path(), &registry, &args)
	);
}

#[rstest]
#[case::release(&[])]
#[case::all(&["--all"])]
fn packages_need_approval_from_the_artifact_and_the_current_check(#[case] selection: &[&str]) {
	let root = release_commit(&["trusted"]);
	let before = registry_with_previous_versions_of(&["acme-icons"]);
	readiness(root.path(), &before, &["--output", ARTIFACT]);

	// The artifact approves only `icons`, and the current check only `web`.
	let now = registry_with_previous_versions_of(&["acme-web"]);
	let mut args = vec!["step", "plan-publish-rate-limits", "--readiness", ARTIFACT];
	args.extend(selection);
	assert_snapshot!(
		"warning_artifact_all_blocked",
		run_err(root.path(), &now, &args)
	);
}

#[rstest]
#[case::release(&[], &["icons", "web"])]
#[case::all(&["--all"], &["icons", "web"])]
#[case::approved(&["--package", "web"], &["web"])]
#[case::partly_approved(&["--package", "cli", "--package", "icons"], &["icons"])]
#[case::all_partly_approved(&["--all", "--package", "cli", "--package", "icons"], &["icons"])]
fn warning_artifacts_plan_the_approved_part_of_a_selection(
	#[case] selection: &[&str],
	#[case] expected: &[&str],
) {
	let root = release_commit(&["trusted"]);
	let registry = registry_with_previous_versions_of(&["acme-icons", "acme-web"]);
	readiness(root.path(), &registry, &["--output", ARTIFACT]);

	assert_eq!(
		planned_packages(root.path(), &registry, selection),
		expected
	);
}

/// `api` belongs to another cohort, so the `sdk` release does not publish it.
#[rstest]
#[case::no_publications("no-publications", &[])]
#[case::no_publications_all("no-publications", &["--all"])]
#[case::unreleased_package("workspace", &["--package", "api"])]
#[case::unreleased_package_all("workspace", &["--all", "--package", "api"])]
fn artifacts_keep_a_plan_without_publications_empty(
	#[case] overlay: &str,
	#[case] selection: &[&str],
	#[values("warn", "block")] check: &str,
) {
	let root = release_commit(&[overlay]);
	let registry = registry();
	serve(&registry, "acme-api", &["1.5.0"]);
	readiness(
		root.path(),
		&registry,
		&["--cross-cohort-dependencies", check, "--output", ARTIFACT],
	);

	assert_eq!(
		planned_packages(root.path(), &registry, selection),
		Vec::<String>::new()
	);
}

#[rstest]
#[case::release(&[])]
#[case::all(&["--all"])]
fn warning_artifacts_keep_a_plan_of_external_packages_empty(#[case] selection: &[&str]) {
	let root = release_commit(&["external"]);
	let registry = registry();
	readiness(root.path(), &registry, &["--output", ARTIFACT]);

	assert_eq!(
		planned_packages(root.path(), &registry, selection),
		Vec::<String>::new()
	);
}

#[test]
fn plans_without_an_artifact_keep_every_package_by_default() {
	let root = release_commit(&["trusted"]);
	let registry = registry_with_previous_versions_of(&[]);

	assert_eq!(plan(root.path(), &registry, &[]), ["cli", "icons", "web"]);
	assert_eq!(
		plan(root.path(), &registry, &["--all"]),
		["api", "cli", "icons", "theme", "tooling", "types", "web"]
	);
	assert_eq!(plan(root.path(), &registry, &["--package", "web"]), ["web"]);
}

#[test]
fn workflows_configure_the_check_as_a_step_input() {
	let root = release_commit(&["workflow"]);
	let registry = registry();
	serve(&registry, "acme-api", &["1.4.0"]);
	let stdout = run_ok(root.path(), &registry, &["run", "preflight"]);
	let report = serde_json::from_str::<Value>(&stdout)
		.unwrap_or_else(|error| panic!("json: {error}\n{stdout}"));

	assert_eq!(report["status"], "blocked");
	assert_eq!(report["cross_cohort_dependencies"], "block");
	assert_snapshot!(
		"workflow_invalid_value",
		run_err(root.path(), &registry, &["run", "preflight-typo"])
	);
}
