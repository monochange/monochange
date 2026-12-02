#![allow(clippy::disallowed_methods)]
//! Integration tests for `monochange ci` (`auth`, `decide`, `verify`, `analytics`, `history`).
use std::fs;
use std::path::Path;
use std::process::Command as ProcessCommand;

use httpmock::Method::POST;
use httpmock::MockServer;
use monochange::ci::CI_AUTH_RELATIVE_PATH;
use monochange::ci::CI_MEMORY_RELATIVE_PATH;
use monochange::ci::CiAnalyticsReport;
use monochange::ci::CiAuthReport;
use monochange::ci::CiDecideReport;
use monochange::ci::CiHistoryReport;
use monochange::ci::CiVerificationClassification;
use monochange::ci::CiVerificationRecord;
use monochange::ci::issue_repo_token;
use serde_json::json;
use tempfile::tempdir;

/// Successful HTTP status used by the mocked providers.
const HTTP_OK: u16 = 200;
/// Arguments that initialise auth and print JSON.
const AUTH_INIT_JSON_ARGS: &[&str] = &["ci", "auth", "init", "--format", "json"];
/// Arguments that print the active auth token.
const AUTH_TOKEN_ARGS: &[&str] = &["ci", "auth", "token"];
/// Arguments that render analytics as JSON.
const ANALYTICS_JSON_ARGS: &[&str] = &["ci", "analytics", "--format", "json"];
/// Arguments that render history as JSON.
const HISTORY_JSON_ARGS: &[&str] = &["ci", "history", "--format", "json"];

/// Path of the compiled `monochange` binary.
fn mc_bin() -> std::path::PathBuf {
	insta_cmd::get_cargo_bin("monochange")
}

/// Run the CLI in `root` with a clean CI environment plus explicit overrides.
fn run_cli(root: &Path, args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
	let mut cmd = ProcessCommand::new(mc_bin());

	cmd.current_dir(root);
	cmd.env("NO_COLOR", "1");
	cmd.env_remove("MONOCHANGE_CI_TOKEN");
	cmd.env_remove("MONOCHANGE_CI_SECRET");
	cmd.env_remove("MONOCHANGE_CI_REPO_ID");
	for name in [
		"JEV_API_URL",
		"JEV_API_KEY",
		"OPENAI_API_URL",
		"OPENAI_API_KEY",
		"OPENROUTER_API_URL",
		"OPENROUTER_API_KEY",
		"CLOUDFLARE_API_URL",
		"CLOUDFLARE_API_TOKEN",
		"CLOUDFLARE_ACCOUNT_ID",
		"OPENCODE_GO_API_URL",
		"OPENCODE_GO_API_KEY",
		// The test job on main exports these. `ci decide` treats either
		// `GITHUB_REF_NAME=main` or `GITHUB_REF=refs/heads/main` as the main
		// branch and raises rigor to `strict`, which overrules a model skip.
		"GITHUB_EVENT_NAME",
		"GITHUB_REF_NAME",
		"GITHUB_REF",
		"GITHUB_SHA",
		"GITHUB_OUTPUT",
	] {
		cmd.env_remove(name);
	}

	for (key, value) in envs {
		cmd.env(key, value);
	}

	cmd.args(args);

	cmd.output().unwrap()
}

/// Create a git repository with an `origin` remote.
fn init_git_repo(root: &Path, remote_url: &str) {
	ProcessCommand::new("git")
		.current_dir(root)
		.args(["init"])
		.output()
		.unwrap();
	ProcessCommand::new("git")
		.current_dir(root)
		.args(["remote", "add", "origin", remote_url])
		.output()
		.unwrap();
}

/// Arguments that verify one auth token.
fn auth_verify_args(token: &str) -> [&str; 5] {
	["ci", "auth", "verify", "--token", token]
}

/// Arguments that request analytics with an explicit token.
fn analytics_token_args(token: &str) -> [&str; 4] {
	["ci", "analytics", "--token", token]
}

/// Run `ci auth init --format json` and return the parsed report.
fn init_repo_auth(repo: &Path) -> CiAuthReport {
	let output = run_cli(repo, AUTH_INIT_JSON_ARGS, &[]);

	assert!(
		output.status.success(),
		"stderr: {}",
		String::from_utf8_lossy(&output.stderr)
	);

	serde_json::from_slice(&output.stdout).unwrap()
}

/// Assert that `ci auth token` prints exactly the stored token.
fn assert_token_output(repo: &Path, auth: &CiAuthReport) {
	let output = run_cli(repo, AUTH_TOKEN_ARGS, &[]);

	assert!(output.status.success());
	assert_eq!(
		String::from_utf8_lossy(&output.stdout).trim(),
		auth.token.as_str()
	);
}

/// Assert that a token minted for another repository is rejected.
fn assert_cross_repo_token_rejected(repo: &Path, token: &str) {
	let output = run_cli(repo, &auth_verify_args(token), &[]);

	assert!(!output.status.success());

	let stderr = String::from_utf8_lossy(&output.stderr);

	assert!(stderr.contains("cross-repo access denied") || stderr.contains("repository mismatch"));
}

/// Assert that `ci decide --require-auth` rejects a foreign token.
fn assert_decide_token_rejected(repo: &Path, token: &str) {
	let output = run_cli(
		repo,
		&[
			"ci",
			"decide",
			"--require-auth",
			"--token",
			token,
			"--job",
			"rust-test",
		],
		&[],
	);

	assert!(!output.status.success());
}

/// Write the gated workspace and `[ci]` configuration used by end-to-end runs.
fn write_gated_workspace(repo: &Path) {
	for directory in ["crates/core/src", "crates/app/src"] {
		fs::create_dir_all(repo.join(directory)).unwrap();
	}

	fs::write(
		repo.join("Cargo.toml"),
		"[workspace]\nmembers = [\"crates/core\", \"crates/app\"]\nresolver = \"2\"\n",
	)
	.unwrap();
	fs::write(
		repo.join("crates/core/Cargo.toml"),
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
	)
	.unwrap();
	fs::write(repo.join("crates/core/src/lib.rs"), "pub fn core() {}\n").unwrap();
	fs::write(
		repo.join("crates/app/Cargo.toml"),
		"[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2021\"\n\n[dependencies]\ncore = { path = \"../core\" }\n",
	)
	.unwrap();
	fs::write(repo.join("crates/app/src/lib.rs"), "pub fn app() {}\n").unwrap();
	fs::write(
		repo.join("monochange.toml"),
		"[ci.jobs.rust-test]\npackages = [\"app\"]\n",
	)
	.unwrap();
}

/// Run a graph-backed decision for one job over the supplied files.
fn decide_graph(repo: &Path, job: &str, changed_files: &str, commit: &str) -> CiDecideReport {
	let output = run_cli(
		repo,
		&[
			"ci",
			"decide",
			"--job",
			job,
			"--changed-files",
			changed_files,
			"--commit",
			commit,
			"--format",
			"json",
		],
		&[],
	);

	assert!(output.status.success());

	serde_json::from_slice(&output.stdout).unwrap()
}

/// Record a failed verification for `rust-test` against commit `c1`.
fn verify_rust_test_failure(repo: &Path) -> CiVerificationRecord {
	let output = run_cli(
		repo,
		&[
			"ci",
			"verify",
			"--job",
			"rust-test",
			"--conclusion",
			"failure",
			"--duration-seconds",
			"1500",
			"--commit",
			"c1",
			"--changed-files",
			"README.md",
			"--format",
			"json",
		],
		&[],
	);

	assert!(output.status.success());

	serde_json::from_slice(&output.stdout).unwrap()
}

/// Assert analytics and history output for the authenticated repo.
fn assert_analytics_and_history(repo: &Path, forged_token: &str) {
	let analytics_bad = run_cli(repo, &analytics_token_args(forged_token), &[]);

	assert!(!analytics_bad.status.success());

	let analytics_ok = run_cli(repo, ANALYTICS_JSON_ARGS, &[]);

	assert!(analytics_ok.status.success());

	let analytics: CiAnalyticsReport = serde_json::from_slice(&analytics_ok.stdout).unwrap();

	assert!(analytics.authenticated);
	assert_eq!(analytics.total_decisions, 2);
	assert_eq!(analytics.false_negatives, 1);
	assert_eq!(analytics.learned_rules_count, 1);
	assert_eq!(analytics.slow_jobs.len(), 1);

	let history_ok = run_cli(repo, HISTORY_JSON_ARGS, &[]);

	assert!(history_ok.status.success());

	let history: CiHistoryReport = serde_json::from_slice(&history_ok.stdout).unwrap();

	assert_eq!(history.decisions.len(), 2);
	assert_eq!(history.verifications.len(), 1);
}

#[test]
fn cli_ci_end_to_end_auth_decide_verify_analytics_and_cross_repo_protection() {
	let repo_a = tempdir().unwrap();
	let repo_b = tempdir().unwrap();

	init_git_repo(repo_a.path(), "https://github.com/monochange/repo-a.git");
	init_git_repo(repo_b.path(), "https://github.com/monochange/repo-b.git");

	write_gated_workspace(repo_a.path());

	let auth_a = init_repo_auth(repo_a.path());

	assert_eq!(auth_a.repo_id, "github.com/monochange/repo-a");
	assert!(repo_a.path().join(CI_AUTH_RELATIVE_PATH).is_file());
	assert_token_output(repo_a.path(), &auth_a);

	let forged_b_token = issue_repo_token("https://github.com/monochange/repo-b.git", "secret-b");

	assert_cross_repo_token_rejected(repo_a.path(), &forged_b_token);
	assert_decide_token_rejected(repo_a.path(), &forged_b_token);

	// `README.md` matches `[ci] ignore_paths`, so the gated job skips.
	let decide_skip = decide_graph(repo_a.path(), "rust-test", "README.md", "c1");

	assert_eq!(decide_skip.decision, "n");
	assert!(!decide_skip.run);
	assert!(repo_a.path().join(CI_MEMORY_RELATIVE_PATH).is_file());

	let verification = verify_rust_test_failure(repo_a.path());

	assert_eq!(
		verification.classification,
		CiVerificationClassification::FalseNegative
	);
	assert!(verification.learned_rule_added.is_some());
	assert!(verification.duration_red_flag);

	let decide_learned = decide_graph(repo_a.path(), "rust-test", "README.md", "c2");

	assert_eq!(decide_learned.decision, "y");
	assert!(decide_learned.unconditional);

	assert_analytics_and_history(repo_a.path(), &forged_b_token);
}

/// Register an `OpenRouter` mock that approves the job.
fn mock_openrouter(server: &MockServer) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(POST).path("/openrouter");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"cargo-test\":{\"run\":true,\"reason\":\"openrouter matched crate change\"}}"
				}
			}]
		}));
	})
}

/// Register a Cloudflare mock that rejects the job.
fn mock_cloudflare(server: &MockServer) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(POST)
			.path("/client/v4/accounts/acc123/ai/v1/chat/completions");
		then.status(HTTP_OK).json_body(json!({
			"web-lint": {"run": false, "reason": "cloudflare skipped unaffected job"}
		}));
	})
}

/// Run an `OpenRouter` decision and return what was written to `$GITHUB_OUTPUT`.
fn run_openrouter_decide(repo: &Path, server: &MockServer) -> String {
	let github_output = repo.join("github_output.txt");
	let api_url = server.url("/openrouter");
	let output = run_cli(
		repo,
		&[
			"ci",
			"decide",
			"--provider",
			"openrouter",
			"--api-url",
			&api_url,
			"--api-key",
			"or-secret",
			"--job",
			"cargo-test",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--format",
			"github-outputs",
		],
		&[("GITHUB_OUTPUT", github_output.to_str().unwrap())],
	);

	assert!(output.status.success());

	fs::read_to_string(github_output).unwrap()
}

/// Run a Cloudflare decision and return the parsed report.
fn run_cloudflare_decide(repo: &Path, server: &MockServer) -> CiDecideReport {
	let api_url = server.url("/client/v4/accounts/acc123/ai/v1/chat/completions");
	let output = run_cli(
		repo,
		&[
			"ci",
			"decide",
			"--provider",
			"cloudflare",
			"--api-url",
			&api_url,
			"--api-key",
			"cf-secret",
			"--account-id",
			"acc123",
			"--job",
			"web-lint",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--format",
			"json",
		],
		&[],
	);

	assert!(output.status.success());

	serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_ci_decide_providers_openrouter_cloudflare_and_github_outputs_file() {
	let server = MockServer::start();
	let openrouter_mock = mock_openrouter(&server);
	let cloudflare_mock = mock_cloudflare(&server);
	let repo = tempdir().unwrap();

	init_git_repo(repo.path(), "https://github.com/monochange/providers.git");
	write_gated_workspace(repo.path());
	fs::write(
		repo.path().join("monochange.toml"),
		"[ci]\nai_can_skip = true\n\n[ci.jobs.cargo-test]\npackages = [\"app\"]\n\n[ci.jobs.web-lint]\npackages = [\"core\"]\n",
	)
	.unwrap();

	let written = run_openrouter_decide(repo.path(), &server);

	openrouter_mock.assert();
	assert!(written.contains("decisions={\"cargo-test\":true}"));
	assert!(written.contains("affected-packages=[\"core\"]"));
	assert!(written.contains("run-all=false"));

	let report = run_cloudflare_decide(repo.path(), &server);

	cloudflare_mock.assert();
	assert_eq!(report.decision, "n");
	assert_eq!(report.provider, "cloudflare");
}

/// Register a JEV webhook mock that approves the job.
fn mock_jev_env(server: &MockServer) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(POST).path("/jev");
		then.status(HTTP_OK).json_body(json!({
			"env-jev": {"run": true, "reason": "jev env approved"}
		}));
	})
}

/// Write a workspace whose root Cargo manifest cannot be parsed by cargo.
fn break_root_manifest(repo: &Path) {
	fs::write(repo.join("Cargo.toml"), "this is [not valid toml\n").unwrap();
}

#[test]
fn cli_ci_decide_on_error_run_all_writes_outputs_file_and_exits_zero() {
	let repo = tempdir().unwrap();

	init_git_repo(repo.path(), "https://github.com/monochange/broken-gate.git");
	write_gated_workspace(repo.path());
	break_root_manifest(repo.path());

	let github_output = repo.path().join("github_output.txt");
	let output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--on-error",
			"run-all",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"github-outputs",
		],
		&[("GITHUB_OUTPUT", github_output.to_str().unwrap())],
	);

	assert!(
		output.status.success(),
		"run-all must exit 0, stderr: {}",
		String::from_utf8_lossy(&output.stderr)
	);

	let block = String::from("decisions={\"rust-test\":true}\naffected-packages=[]\nrun-all=false");

	assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), block);
	assert_eq!(
		fs::read_to_string(&github_output).unwrap(),
		format!("{block}\n")
	);

	let stderr = String::from_utf8_lossy(&output.stderr);

	assert!(
		stderr.contains("::error title=monochange ci decide::"),
		"missing annotation: {stderr}"
	);
	assert!(
		stderr.contains("cargo metadata failed"),
		"missing cargo stderr: {stderr}"
	);
}

#[test]
fn cli_ci_decide_on_error_run_all_respects_default_skip_and_always_jobs() {
	let repo = tempdir().unwrap();

	init_git_repo(
		repo.path(),
		"https://github.com/monochange/broken-defaults.git",
	);
	write_gated_workspace(repo.path());
	fs::write(
		repo.path().join("monochange.toml"),
		r#"
[ci]
default = "run"

[ci.jobs.rust-test]
packages = ["app"]

[ci.jobs.ios]
default = "skip"
packages = ["app"]

[ci.jobs.lint]
default = "skip"
always = true
"#,
	)
	.unwrap();
	break_root_manifest(repo.path());

	let github_output = repo.path().join("github_output.txt");
	let output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--on-error",
			"run-all",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"github-outputs",
		],
		&[("GITHUB_OUTPUT", github_output.to_str().unwrap())],
	);

	assert!(
		output.status.success(),
		"on-error run-all must exit 0, stderr: {}",
		String::from_utf8_lossy(&output.stderr)
	);

	let expected = "decisions={\"ios\":false,\"lint\":true,\"rust-test\":true}\naffected-packages=[]\nrun-all=false";

	assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), expected);
	assert_eq!(
		fs::read_to_string(&github_output).unwrap(),
		format!("{expected}\n")
	);

	let stderr = String::from_utf8_lossy(&output.stderr);
	let annotation = stderr
		.lines()
		.find(|line| line.starts_with("::error title=monochange ci decide::"))
		.unwrap_or_else(|| panic!("missing ::error:: annotation on stderr: {stderr}"));

	assert!(
		annotation.contains("%0A"),
		"multi-line cargo error must be escaped with %0A on the annotation line: {annotation}"
	);
	assert!(
		stderr.contains("default-skip jobs will be skipped"),
		"missing stderr fallback line: {stderr}"
	);

	// `--format json --on-error run-all` must keep stdout valid JSON while
	// still emitting the annotation and fallback line on stderr.
	let json_github_output = repo.path().join("github_output_json.txt");
	let json_output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--on-error",
			"run-all",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
		&[("GITHUB_OUTPUT", json_github_output.to_str().unwrap())],
	);

	assert!(
		json_output.status.success(),
		"json on-error run-all must exit 0, stderr: {}",
		String::from_utf8_lossy(&json_output.stderr)
	);

	let parsed_json: CiDecideReport =
		serde_json::from_slice(&json_output.stdout).unwrap_or_else(|error| {
			panic!(
				"expected valid JSON on stdout, got error `{error}`, stdout: {}",
				String::from_utf8_lossy(&json_output.stdout)
			)
		});
	assert!(parsed_json.run);
	assert!(!parsed_json.unconditional);
	assert_eq!(parsed_json.jobs.len(), 3);
	assert!(
		!parsed_json
			.jobs
			.iter()
			.find(|j| j.job == "ios")
			.unwrap()
			.run
	);
	assert!(
		parsed_json
			.jobs
			.iter()
			.find(|j| j.job == "lint")
			.unwrap()
			.run
	);
	assert!(
		parsed_json
			.jobs
			.iter()
			.find(|j| j.job == "rust-test")
			.unwrap()
			.run
	);
	assert_eq!(
		fs::read_to_string(&json_github_output).unwrap(),
		format!("{expected}\n")
	);

	let json_stderr = String::from_utf8_lossy(&json_output.stderr);
	assert!(json_stderr.contains("::error title=monochange ci decide::"));
	assert!(json_stderr.contains("default-skip jobs will be skipped"));
}

#[test]
fn cli_ci_decide_on_error_run_all_exits_nonzero_on_unparseable_config_with_escaped_annotation() {
	let repo = tempdir().unwrap();

	init_git_repo(
		repo.path(),
		"https://github.com/monochange/broken-config.git",
	);
	write_gated_workspace(repo.path());
	fs::write(
		repo.path().join("monochange.toml"),
		"[ci]\nbroken = [100%\n",
	)
	.unwrap();

	let github_output = repo.path().join("github_output.txt");
	let output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--on-error",
			"run-all",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"github-outputs",
		],
		&[("GITHUB_OUTPUT", github_output.to_str().unwrap())],
	);

	assert!(
		!output.status.success(),
		"unparseable config must exit non-zero even under --on-error run-all"
	);
	assert!(
		!github_output.exists(),
		"unparseable config must not write empty fallback outputs to $GITHUB_OUTPUT"
	);

	let stderr = String::from_utf8_lossy(&output.stderr);
	let annotation = stderr
		.lines()
		.find(|line| line.starts_with("::error title=monochange ci decide::"))
		.unwrap_or_else(|| panic!("missing ::error:: annotation on stderr: {stderr}"));

	assert!(
		annotation.contains("%0A"),
		"multi-line TOML parse error must be escaped with %0A: {annotation}"
	);
	assert!(
		annotation.contains("%25"),
		"percent sign in config parse error must be escaped with %25: {annotation}"
	);
	assert!(
		stderr.contains("default-skip jobs will be skipped"),
		"missing stderr fallback line: {stderr}"
	);

	// `--format json` on unparseable config exits non-zero without leaking annotations to stdout.
	let json_output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--on-error",
			"run-all",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
		&[],
	);

	assert!(!json_output.status.success());
	assert!(
		json_output.stdout.is_empty(),
		"stderr annotation must not leak into --format json stdout: {}",
		String::from_utf8_lossy(&json_output.stdout)
	);
	let json_stderr = String::from_utf8_lossy(&json_output.stderr);
	assert!(json_stderr.contains("::error title=monochange ci decide::"));
	assert!(json_stderr.contains("default-skip jobs will be skipped"));
}

#[test]
fn cli_migrate_ci_config_and_check_surface_legacy_warnings() {
	let repo = tempdir().unwrap();

	init_git_repo(repo.path(), "https://github.com/monochange/migrate-ci.git");
	write_gated_workspace(repo.path());
	fs::write(
		repo.path().join("monochange.toml"),
		r#"[defaults]
package_type = "cargo"

[lints]
exclude = ["crates/**"]

[package.core]
path = "crates/core"

[package.app]
path = "crates/app"

# Legacy CI block
[ci]
provider = "graph"
ai_can_skip = false
max_skips_on_main = 3
ignore_paths = ["**/*.md"]

[ci.jobs.rust-test]
packages = ["app"]
"#,
	)
	.unwrap();

	let check_output = run_cli(repo.path(), &["check"], &[]);
	let check_stdout = String::from_utf8_lossy(&check_output.stdout);
	assert!(
		check_output.status.success(),
		"legacy keys should warn, not fail check; stdout={check_stdout}, stderr={}",
		String::from_utf8_lossy(&check_output.stderr)
	);
	assert!(
		check_stdout.contains(r#"model = "off""#)
			&& check_stdout.contains(r#"rigor = "strict""#)
			&& check_stdout.contains("run_everything.after_skips_on_main")
			&& check_stdout.contains("ignore.paths"),
		"expected legacy deprecation warnings in `monochange check` output:\n{check_stdout}"
	);

	let dry_run = run_cli(repo.path(), &["migrate", "ci-config", "--dry-run"], &[]);
	assert!(dry_run.status.success());
	let dry_stdout = String::from_utf8_lossy(&dry_run.stdout);
	assert!(dry_stdout.contains("--- a/monochange.toml"));
	assert!(dry_stdout.contains("+model = \"off\""));
	assert!(dry_stdout.contains("+rigor = \"strict\""));

	let apply = run_cli(repo.path(), &["migrate", "ci-config"], &[]);
	assert!(apply.status.success());
	let migrated = fs::read_to_string(repo.path().join("monochange.toml")).unwrap();
	assert!(migrated.contains("# Legacy CI block"));
	assert!(migrated.contains(r#"model = "off""#));
	assert!(migrated.contains(r#"rigor = "strict""#));
	assert!(migrated.contains("[ci.run_everything]"));
	assert!(migrated.contains("[ci.ignore]"));

	let check_after = run_cli(repo.path(), &["check"], &[]);
	assert!(check_after.status.success());
	assert!(
		!String::from_utf8_lossy(&check_after.stdout).contains("deprecated"),
		"warnings should disappear after migration"
	);
}

#[test]
fn cli_ci_decide_fails_loudly_by_default_when_the_graph_cannot_be_built() {
	let repo = tempdir().unwrap();

	init_git_repo(
		repo.path(),
		"https://github.com/monochange/broken-gate-default.git",
	);
	write_gated_workspace(repo.path());
	break_root_manifest(repo.path());

	let output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-test",
			"--changed-files",
			"crates/app/src/lib.rs",
		],
		&[],
	);

	assert!(
		!output.status.success(),
		"default `--on-error fail` must exit non-zero"
	);

	let stderr = String::from_utf8_lossy(&output.stderr);

	assert!(stderr.contains("cargo metadata failed"), "stderr: {stderr}");
}

#[test]
fn cli_ci_env_fallbacks_cover_repo_identity_secret_token_and_jev_endpoint() {
	let repo = tempdir().unwrap();

	init_git_repo(repo.path(), "https://github.com/monochange/env-repo.git");

	let init_output = run_cli(
		repo.path(),
		AUTH_INIT_JSON_ARGS,
		&[("MONOCHANGE_CI_SECRET", "fixed-secret")],
	);

	assert!(init_output.status.success());

	let auth: CiAuthReport = serde_json::from_slice(&init_output.stdout).unwrap();

	assert_eq!(auth.repo_id, "github.com/monochange/env-repo");

	let secret_repo = tempdir().unwrap();

	init_git_repo(
		secret_repo.path(),
		"https://github.com/monochange/secret-repo.git",
	);

	let env_secret_output = run_cli(
		secret_repo.path(),
		&["ci", "auth", "verify", "--format", "json"],
		&[("MONOCHANGE_CI_SECRET", "fixed-secret")],
	);

	assert!(
		env_secret_output.status.success(),
		"stderr: {}",
		String::from_utf8_lossy(&env_secret_output.stderr)
	);

	let env_secret: CiAuthReport = serde_json::from_slice(&env_secret_output.stdout).unwrap();

	assert_eq!(env_secret.source, "MONOCHANGE_CI_SECRET");
	assert_eq!(env_secret.repo_id, "github.com/monochange/secret-repo");

	let token_output = run_cli(
		repo.path(),
		&["ci", "auth", "verify", "--format", "json"],
		&[("MONOCHANGE_CI_TOKEN", auth.token.as_str())],
	);

	assert!(token_output.status.success());

	let token_report: CiAuthReport = serde_json::from_slice(&token_output.stdout).unwrap();

	assert_eq!(token_report.source, "MONOCHANGE_CI_TOKEN");

	let override_output = run_cli(
		repo.path(),
		&["ci", "auth", "init", "--force", "--format", "json"],
		&[(
			"MONOCHANGE_CI_REPO_ID",
			"https://github.com/monochange/Overridden.git",
		)],
	);

	assert!(override_output.status.success());

	let overridden: CiAuthReport = serde_json::from_slice(&override_output.stdout).unwrap();

	assert_eq!(overridden.repo_id, "github.com/monochange/overridden");

	let blank_output = run_cli(
		repo.path(),
		&["ci", "auth", "init", "--force", "--format", "json"],
		&[("MONOCHANGE_CI_REPO_ID", "   ")],
	);

	assert!(blank_output.status.success());

	let blank: CiAuthReport = serde_json::from_slice(&blank_output.stdout).unwrap();

	assert_eq!(blank.repo_id, "github.com/monochange/env-repo");

	let server = MockServer::start();
	let jev_mock = mock_jev_env(&server);
	let jev_url = server.url("/jev");
	let decide_output = run_cli(
		repo.path(),
		&[
			"ci",
			"decide",
			"--provider",
			"jev",
			"--job",
			"env-jev",
			"--changed-files",
			"src/lib.rs",
			"--format",
			"json",
		],
		&[("JEV_API_URL", jev_url.as_str())],
	);

	assert!(
		decide_output.status.success(),
		"stderr: {}",
		String::from_utf8_lossy(&decide_output.stderr)
	);

	let report: CiDecideReport = serde_json::from_slice(&decide_output.stdout).unwrap();

	jev_mock.assert();
	assert_eq!(report.provider, "jev");
	assert!(report.run);
}

#[test]
fn cli_ci_decide_pedantic_runs_on_readme_typo_and_changeset_only_pr_and_overrules_model_skip() {
	let server = MockServer::start();
	let skip_mock = server.mock(|when, then| {
		when.method(POST).path("/pedantic-skip");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"rust-test\":{\"run\":false,\"reason\":\"docs or changeset only\"},\"ios\":{\"run\":false,\"reason\":\"docs or changeset only\"},\"docs-check\":{\"run\":false,\"reason\":\"docs or changeset only\"}}"
				}
			}]
		}));
	});

	let repo = tempdir().unwrap();
	init_git_repo(
		repo.path(),
		"https://github.com/monochange/pedantic-unowned.git",
	);
	write_gated_workspace(repo.path());

	let api_url = server.url("/pedantic-skip");

	let run_with_config = |rigor: &str, extra_jobs: &str, changed_file: &str| -> CiDecideReport {
		fs::write(
			repo.path().join("monochange.toml"),
			format!(
				r#"
[ci]
rigor = "{rigor}"

[ci.model]
provider = "openrouter"
api_key_env = "TEST_PEDANTIC_CLI_KEY"

[ci.jobs.rust-test]
default = "run"
packages = ["app"]

[ci.jobs.ios]
default = "skip"
packages = ["app"]
{extra_jobs}
"#
			),
		)
		.unwrap();

		let output = run_cli(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs-or-changeset",
				"--api-url",
				api_url.as_str(),
				"--changed-files",
				changed_file,
				"--format",
				"json",
			],
			&[("TEST_PEDANTIC_CLI_KEY", "test-pedantic-key")],
		);

		assert!(
			output.status.success(),
			"stderr: {}",
			String::from_utf8_lossy(&output.stderr)
		);

		serde_json::from_slice(&output.stdout).unwrap()
	};

	let find_job = |report: &CiDecideReport, id: &str| {
		report
			.jobs
			.iter()
			.find(|entry| entry.job == id)
			.unwrap()
			.clone()
	};

	// 1. README typo (`README.md`) and 2. Changeset-only PR (`.changeset/fix-typo.md`):
	//    At `pedantic`, `[ci.ignore].paths` is disabled so both files become unowned and
	//    run every model-governed job (including `default = "skip"`), overruling the model's skip.
	//    At `strict` and `balanced`, `[ci.ignore].paths` ignores `**/*.md`, so both jobs skip.
	for file in ["README.md", ".changeset/fix-typo.md"] {
		let pedantic = run_with_config("pedantic", "", file);
		for id in ["rust-test", "ios"] {
			let job = find_job(&pedantic, id);
			assert!(
				job.run,
				"pedantic must run `{id}` on `{file}` even when the model says skip"
			);
			assert!(
				job.reason.contains(&format!(
					"model skip overruled at pedantic rigor: unowned changed file `{file}` cannot be vetoed"
				)),
				"missing overrule reason for `{id}` on `{file}`: {}",
				job.reason
			);
		}

		for rigor in ["balanced", "strict"] {
			let report = run_with_config(rigor, "", file);
			assert!(
				!find_job(&report, "rust-test").run,
				"{rigor} should ignore `{file}` for rust-test"
			);
			assert!(
				!find_job(&report, "ios").run,
				"{rigor} should ignore `{file}` for ios"
			);
		}
	}

	// When a dedicated job explicitly claims `README.md` via `paths`, `README.md` is owned
	// by that job (not unowned), so unrelated jobs are NOT dragged in at `pedantic`.
	let claimed = run_with_config(
		"pedantic",
		"\n[ci.jobs.docs-check]\ndefault = \"run\"\npaths = [\"README.md\"]\n",
		"README.md",
	);
	assert!(find_job(&claimed, "docs-check").run);
	assert!(!find_job(&claimed, "rust-test").run);
	assert!(!find_job(&claimed, "ios").run);

	assert!(skip_mock.calls() >= 7);
}
