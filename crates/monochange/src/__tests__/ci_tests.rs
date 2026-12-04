#![allow(clippy::disallowed_methods)]

#[path = "ci_tests_support.rs"]
mod support;

use std::fs;
use std::path::Path;

use httpmock::Method::POST;
use httpmock::MockServer;
use monochange_core::Ecosystem;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use serde_json::json;
use support::init_git_repo_with_origin;
use support::run_mc;
use support::run_mc_with_env;
use support::without_github_actions_context;
use tempfile::tempdir;

use super::*;

/// Successful HTTP status used by the mocked providers.
const HTTP_OK: u16 = 200;
/// Arguments that initialise auth and print JSON.
const AUTH_INIT_JSON_ARGS: &[&str] = &["ci", "auth", "init", "--format", "json"];

/// Arguments that request the newest history entry as JSON.
const HISTORY_LIMIT_JSON_ARGS: &[&str] = &["ci", "history", "--limit", "1", "--format", "json"];

/// Arguments that request analytics with an explicit token.
fn analytics_token_json_args(token: &str) -> [&str; 6] {
	["ci", "analytics", "--token", token, "--format", "json"]
}

/// Initialise auth in `repo` and return the parsed report.
fn init_auth(repo: &Path) -> CiAuthReport {
	let auth_json = run_mc(repo, AUTH_INIT_JSON_ARGS).unwrap();

	serde_json::from_str(&auth_json).unwrap()
}

#[test]
fn ci_auth_init_verify_token_and_rejects_cross_repo_or_tampered_tokens() {
	let repo_a = tempdir().unwrap();
	let repo_b = tempdir().unwrap();
	init_git_repo_with_origin(repo_a.path(), "https://github.com/acme/repo-a.git");
	init_git_repo_with_origin(repo_b.path(), "https://github.com/acme/repo-b.git");

	let init_out = run_mc(repo_a.path(), &["ci", "auth", "init", "--format", "json"]).unwrap();
	let init_report: CiAuthReport = serde_json::from_str(&init_out).unwrap();
	assert!(init_report.authenticated);
	assert_eq!(init_report.repo_id, "github.com/acme/repo-a");
	assert!(
		init_report
			.token
			.starts_with(&format!("mc_ci_{}_", init_report.repo_hash))
	);

	let auth_file = repo_a.path().join(CI_AUTH_RELATIVE_PATH);
	assert!(auth_file.is_file());
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		let mode = fs::metadata(&auth_file).unwrap().permissions().mode() & 0o777;
		assert_eq!(mode, 0o600, "ci-auth.json should have 0600 permissions");
	}

	// Re-running init without --force must fail
	let duplicate_err = run_mc(repo_a.path(), &["ci", "auth", "init"]).unwrap_err();
	assert!(duplicate_err.to_string().contains("already exists"));

	// `monochange ci auth token` prints the active token
	let token_out = run_mc(repo_a.path(), &["ci", "auth", "token"]).unwrap();
	assert_eq!(token_out.trim(), init_report.token);

	// `monochange ci auth verify` succeeds for repo A
	let verify_out = run_mc(
		repo_a.path(),
		&[
			"ci",
			"auth",
			"verify",
			"--token",
			&init_report.token,
			"--format",
			"json",
		],
	)
	.unwrap();
	let verify_report: CiAuthReport = serde_json::from_str(&verify_out).unwrap();
	assert!(verify_report.authenticated);

	// Cross-repo rejection: init repo B, then try using repo A's token on repo B
	run_mc(repo_b.path(), &["ci", "auth", "init"]).unwrap();
	let cross_repo_err = run_mc(
		repo_b.path(),
		&["ci", "auth", "verify", "--token", &init_report.token],
	)
	.unwrap_err();
	assert!(
		cross_repo_err
			.to_string()
			.contains("cross-repo access denied")
			|| cross_repo_err.to_string().contains("repository mismatch"),
		"unexpected error: {cross_repo_err}"
	);

	// Tampered signature rejection on repo A
	let tampered_suffix = if init_report.token.ends_with("00") {
		"ff"
	} else {
		"00"
	};
	let tampered_token = format!(
		"{}{tampered_suffix}",
		&init_report.token[..init_report.token.len() - 2]
	);
	let tampered_err = run_mc(
		repo_a.path(),
		&["ci", "auth", "verify", "--token", &tampered_token],
	)
	.unwrap_err();
	assert!(
		tampered_err
			.to_string()
			.contains("HMAC signature verification failed")
	);
}

/// Write a two-crate cargo workspace plus `[ci]` configuration.
fn write_ci_workspace(root: &Path, ci_toml: &str) {
	write_graph_workspace(root);

	let existing = fs::read_to_string(root.join("monochange.toml")).unwrap();

	fs::write(
		root.join("monochange.toml"),
		format!("{existing}\n{ci_toml}\n"),
	)
	.unwrap();
}

#[test]
fn ci_decide_evaluates_unconditional_overrides_and_max_skips_on_main() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/monorepo.git");
	write_ci_workspace(
		repo.path(),
		"[ci]\nmax_skips_on_main = 2\n\n[ci.jobs.rust-tests]\npackages = [\"app\"]\n\n[ci.jobs.main-gate-job]\npackages = [\"app\"]\n",
	);

	// 1. Docs-only change on PR should skip (`n`) for rust-tests
	let out_skip = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--branch",
			"feat/docs",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report_skip: CiDecideReport = serde_json::from_str(&out_skip).unwrap();
	assert_eq!(report_skip.decision, "n");
	assert!(!report_skip.run);
	assert!(!report_skip.unconditional);

	// 2. Unconditional via --unconditional flag
	let out_flag = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--unconditional",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report_flag: CiDecideReport = serde_json::from_str(&out_flag).unwrap();
	assert_eq!(report_flag.decision, "y");
	assert!(report_flag.run);
	assert!(report_flag.unconditional);

	// 3. Unconditional via schedule event
	let out_event = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--event",
			"schedule",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report_event: CiDecideReport = serde_json::from_str(&out_event).unwrap();
	assert_eq!(report_event.decision, "y");
	assert!(report_event.unconditional);

	// 4. Unconditional via release/* branch
	let out_branch = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--branch",
			"release/v1.2",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report_branch: CiDecideReport = serde_json::from_str(&out_branch).unwrap();
	assert_eq!(report_branch.decision, "y");
	assert!(report_branch.unconditional);

	// 5. Unconditional via [ci:full] commit message or label
	let out_msg = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--commit-message",
			"chore: update readme [ci:full]",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report_msg: CiDecideReport = serde_json::from_str(&out_msg).unwrap();
	assert_eq!(report_msg.decision, "y");
	assert!(report_msg.unconditional);

	// 6. Unconditional via Cargo.lock path
	let out_path = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--changed-files",
			"Cargo.lock",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report_path: CiDecideReport = serde_json::from_str(&out_path).unwrap();
	assert_eq!(report_path.decision, "y");
	assert!(report_path.unconditional);

	// 7. Consecutive skips on `main` reaching `[ci] max_skips_on_main` (set to 2)
	for expected_skips in 1..=2 {
		let out_main_skip = run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--job",
				"main-gate-job",
				"--branch",
				"main",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		)
		.unwrap();
		let rep: CiDecideReport = serde_json::from_str(&out_main_skip).unwrap();
		assert_eq!(rep.decision, "n");
		assert_eq!(rep.jobs[0].consecutive_skips_on_main, expected_skips);
	}

	// Next run on `main` after reaching 2 skips must force unconditional `y` and reset counter to 0
	let out_main_forced = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"main-gate-job",
			"--branch",
			"main",
			"--changed-files",
			"docs/readme.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let rep_forced: CiDecideReport = serde_json::from_str(&out_main_forced).unwrap();
	assert_eq!(rep_forced.decision, "y");
	assert!(rep_forced.unconditional);
	assert_eq!(rep_forced.jobs[0].consecutive_skips_on_main, 0);
}

/// Record a skipped job that later failed (false negative).
fn record_false_negative(repo: &Path) {
	run_mc(
		repo,
		&[
			"ci",
			"verify",
			"--job",
			"e2e",
			"--conclusion",
			"failure",
			"--prior-decision",
			"n",
			"--duration-seconds",
			"700",
			"--commit",
			"sha-fn",
			"--pr",
			"42",
			"--changed-files",
			"packages/web/index.ts",
		],
	)
	.unwrap();
}

/// Record a docs-only run that passed (false positive).
fn record_false_positive(repo: &Path) {
	run_mc(
		repo,
		&[
			"ci",
			"decide",
			"--provider",
			"graph",
			"--job",
			"unit-tests",
			"--unconditional",
			"--changed-files",
			"docs/notes.md",
			"--commit",
			"sha-fp",
		],
	)
	.unwrap();
	run_mc(
		repo,
		&[
			"ci",
			"verify",
			"--job",
			"unit-tests",
			"--conclusion",
			"success",
			"--duration-seconds",
			"300",
			"--commit",
			"sha-fp",
			"--changed-files",
			"docs/notes.md",
		],
	)
	.unwrap();
}

/// Record a skipped job that stayed green (true negative).
fn record_true_negative(repo: &Path) {
	run_mc(
		repo,
		&[
			"ci",
			"decide",
			"--provider",
			"graph",
			"--job",
			"lint-job",
			"--changed-files",
			"docs/notes.md",
			"--commit",
			"sha-tn",
		],
	)
	.unwrap();
	run_mc(
		repo,
		&[
			"ci",
			"verify",
			"--job",
			"lint-job",
			"--conclusion",
			"success",
			"--duration-seconds",
			"120",
			"--commit",
			"sha-tn",
			"--changed-files",
			"docs/notes.md",
		],
	)
	.unwrap();
}

/// Record a run on code that passed (true positive).
fn record_true_positive(repo: &Path) {
	run_mc(
		repo,
		&[
			"ci",
			"verify",
			"--job",
			"build-job",
			"--conclusion",
			"success",
			"--prior-decision",
			"y",
			"--duration-seconds",
			"180",
			"--commit",
			"sha-tp",
			"--changed-files",
			"src/main.ts",
		],
	)
	.unwrap();
}

/// Record one incident of each verification classification.
fn record_classification_fixtures(repo: &Path) {
	record_false_negative(repo);
	record_false_positive(repo);
	record_true_negative(repo);
	record_true_positive(repo);
}

/// Assert analytics and history reject a token from another repository.
fn assert_foreign_token_rejected(repo: &Path, token: &str) {
	assert!(
		run_mc(repo, &["ci", "analytics", "--token", token]).is_err(),
		"analytics must reject cross-repo token"
	);
	assert!(
		run_mc(repo, &["ci", "history", "--token", token]).is_err(),
		"history must reject cross-repo token"
	);
}

/// Assert JSON, Markdown, and text analytics output for the fixtures.
fn assert_analytics_reports(repo: &Path, token: &str) {
	let analytics_json = run_mc(repo, &analytics_token_json_args(token)).unwrap();
	let report: CiAnalyticsReport = serde_json::from_str(&analytics_json).unwrap();

	assert!(report.authenticated);
	assert_eq!(report.total_decisions, 2);
	assert_eq!(report.run_decisions, 1);
	assert_eq!(report.skip_decisions, 1);
	assert_eq!(report.false_negatives, 1);
	assert_eq!(report.false_positives, 1);

	assert_eq!(report.true_negatives, 1);
	assert_eq!(report.true_positives, 1);
	assert_eq!(report.false_negative_incidents.len(), 1);
	assert_eq!(report.false_positive_incidents.len(), 1);
	assert!(!report.slow_jobs.is_empty(), "expected slow jobs");

	let analytics_md = run_mc(repo, &["ci", "analytics", "--format", "markdown"]).unwrap();

	assert!(analytics_md.contains("# CI Gatekeeper Analytics"));
	assert!(analytics_md.contains("false_negative"));
	assert!(analytics_md.contains("false_positive"));

	let analytics_text = run_mc(repo, &["ci", "analytics", "--format", "text"]).unwrap();

	assert!(analytics_text.contains("false_negatives"));
	assert!(analytics_text.contains("false_positives"));
}

/// Assert that `--limit 1` keeps the newest history entries.
fn assert_history_limit(repo: &Path) {
	let history_json = run_mc(repo, HISTORY_LIMIT_JSON_ARGS).unwrap();
	let history: CiHistoryReport = serde_json::from_str(&history_json).unwrap();

	assert_eq!(history.decisions.len(), 1);
	assert_eq!(history.verifications.len(), 1);
}

#[test]
fn ci_analytics_and_history_enforce_repo_auth_and_report_classifications() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/analytics-repo.git");
	write_ci_workspace(
		repo.path(),
		"[ci.jobs.unit-tests]\npackages = [\"app\"]\n\n[ci.jobs.lint-job]\npackages = [\"app\"]\n",
	);

	// Calling analytics before `ci auth init` must fail
	let uninit_err = run_mc(repo.path(), &["ci", "analytics"]).unwrap_err();

	assert!(
		uninit_err
			.to_string()
			.contains("authentication is not initialized")
	);

	let auth_report = init_auth(repo.path());

	record_classification_fixtures(repo.path());

	let bad_token = issue_repo_token("https://github.com/other/repo.git", "wrong-secret");

	assert_foreign_token_rejected(repo.path(), &bad_token);
	assert_analytics_reports(repo.path(), &auth_report.token);
	assert_history_limit(repo.path());
}

/// Register an `opencode-go` mock that skips the job.
fn mock_opencode_go(server: &MockServer) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(POST).path("/v1/chat/completions");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"api-tests\":{\"run\":false,\"reason\":\"opencode-go determined job is unaffected\"}}"
				}
			}]
		}));
	})
}

/// Register a JEV webhook mock that runs the job.
fn mock_jev(server: &MockServer) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(POST).path("/jev");
		then.status(HTTP_OK).json_body(json!({
			"api-tests": {
				"run": true,
				"reason": "jev webhook requested execution"
			}
		}));
	})
}

/// Run an `opencode-go` decision against the mock server.
fn run_opencode_go_decide(repo: &Path, server: &MockServer) -> CiDecideReport {
	let api_url = server.url("/v1/chat/completions");
	let output = run_mc(
		repo,
		&[
			"ci",
			"decide",
			"--provider",
			"opencode-go",
			"--api-url",
			&api_url,
			"--api-key",
			"test-key",
			"--job",
			"api-tests",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();

	serde_json::from_str(&output).unwrap()
}

/// Run a JEV decision against the mock server and return the GitHub outputs.
fn run_jev_decide(repo: &Path, server: &MockServer) -> String {
	let api_url = server.url("/jev");

	run_mc(
		repo,
		&[
			"ci",
			"decide",
			"--provider",
			"jev",
			"--api-url",
			&api_url,
			"--job",
			"api-tests",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"github-outputs",
		],
	)
	.unwrap()
}

#[test]
fn ci_decide_supports_opencode_go_and_jev_providers_and_github_outputs_format() {
	let server = MockServer::start();
	let opencode_mock = mock_opencode_go(&server);
	let jev_mock = mock_jev(&server);
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/provider-test.git");
	write_ci_workspace(
		repo.path(),
		"[ci]\nrigor = \"strict\"\n\n[ci.jobs.api-tests]\npackages = [\"app\"]\n",
	);

	// The graph wants to run (`app` root is affected) and rigor is `strict`,
	// so `D = run, R = strict, M = skip, G = run` keeps the job running.
	let opencode_report = run_opencode_go_decide(repo.path(), &server);

	opencode_mock.assert();
	assert_eq!(opencode_mock.calls(), 1, "one request per decide run");
	assert_eq!(opencode_report.decision, "y");
	assert_eq!(opencode_report.provider, "opencode-go");
	assert_eq!(opencode_report.model, DEFAULT_OPENCODE_GO_MODEL);
	assert!(
		opencode_report.jobs.first().is_some_and(|job| {
			job.reason.contains("default run, rigor strict")
				&& job.reason.contains("model said skip")
				&& job.reason.contains("graph: run")
		}),
		"unexpected reason: {}",
		opencode_report.reason
	);

	let jev_output = run_jev_decide(repo.path(), &server);

	jev_mock.assert();
	assert!(jev_output.contains("decisions={\"api-tests\":true}"));
	assert!(jev_output.contains("affected-packages=[\"app\"]"));
	assert!(jev_output.contains("run-all=false"));
}

#[test]
fn ci_decide_falls_back_to_the_graph_when_the_provider_response_omits_a_job() {
	let server = MockServer::start();
	let chat_mock = server.mock(|when, then| {
		when.method(POST).path("/v1/chat/completions");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"unit\":{\"run\":false,\"reason\":\"provider skipped unit\"}}"
				}
			}]
		}));
	});
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/omitted-job.git");
	write_ci_workspace(
		repo.path(),
		"[ci]\nai_can_skip = true\n\n[ci.jobs.unit]\npackages = [\"app\"]\n\n[ci.jobs.e2e]\npackages = [\"core\"]\n",
	);

	// `crates/core` is owned by the `e2e` root, so its graph verdict is `run`
	// even though the provider response never mentions the job.
	let output = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--provider",
			"opencode-go",
			"--api-url",
			&server.url("/v1/chat/completions"),
			"--api-key",
			"test-key",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();

	chat_mock.assert();

	let e2e = report
		.jobs
		.iter()
		.find(|job| job.job == "e2e")
		.unwrap_or_else(|| panic!("e2e job missing"));

	assert!(
		e2e.reason.contains("provider response omitted this job"),
		"unexpected reason: {}",
		e2e.reason
	);
	assert!(e2e.run, "the graph verdict must stand: {}", e2e.reason);
}

/// Write a two-crate cargo workspace where `app` depends on `core`.
fn write_graph_workspace(root: &Path) {
	for directory in ["crates/core/src", "crates/app/src"] {
		fs::create_dir_all(root.join(directory)).unwrap();
	}

	fs::write(
		root.join("Cargo.toml"),
		"[workspace]\nmembers = [\"crates/core\", \"crates/app\"]\nresolver = \"2\"\n",
	)
	.unwrap();
	fs::write(
		root.join("crates/core/Cargo.toml"),
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
	)
	.unwrap();
	fs::write(root.join("crates/core/src/lib.rs"), "pub fn core() {}\n").unwrap();
	fs::write(
		root.join("crates/app/Cargo.toml"),
		"[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2021\"\n\n[dependencies]\ncore = { path = \"../core\" }\n",
	)
	.unwrap();
	fs::write(
		root.join("crates/app/src/lib.rs"),
		"pub fn app() {\n\tcore::core();\n}\n",
	)
	.unwrap();
	fs::write(
		root.join("monochange.toml"),
		"[defaults]\npackage_type = \"cargo\"\n\n[package.core]\npath = \"crates/core\"\n\n[package.app]\npath = \"crates/app\"\n",
	)
	.unwrap();
}

/// Copy the committed gatekeeper fixture workspace into a temp directory.
///
/// Tests mutate the copy (adding crates, letting `cargo metadata` write a
/// `Cargo.lock`) so the committed fixture stays pristine.
fn gatekeeper_fixture() -> tempfile::TempDir {
	let dir = tempdir().unwrap();
	let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ci/gatekeeper");

	monochange_test_helpers::copy_directory(&fixture, dir.path());

	dir
}

#[test]
fn ci_decide_runs_always_jobs_and_unowned_changes_and_unconfigured_jobs() {
	let repo = gatekeeper_fixture();

	// A change inside a package: `test-windows` runs (root glob), `lint` runs
	// (`always = true`), `docs` skips.
	let output = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"crates/leptoskit_plugin_windowkit/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();

	assert_eq!(report.jobs.len(), 4, "every configured job is evaluated");
	assert!(
		report
			.jobs
			.iter()
			.any(|job| job.job == "test-windows" && job.run)
	);
	let lint = report
		.jobs
		.iter()
		.find(|job| job.job == "lint")
		.unwrap_or_else(|| panic!("lint job missing"));
	assert!(lint.run);
	assert!(
		lint.reason.contains("default run, rigor balanced")
			&& lint.reason.contains("`always = true` in `[ci.jobs]`"),
		"unexpected lint reason: {}",
		lint.reason
	);
	assert!(report.jobs.iter().any(|job| job.job == "docs" && !job.run));

	// An explicit main ref still raises the floor. `run_mc` drops inherited
	// `GITHUB_REF`, so this override is the only way the test process is on main.
	let on_main = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"crates/leptoskit_plugin_windowkit/src/lib.rs",
			"--format",
			"json",
		],
		&[
			("GITHUB_REF_NAME", Some("main")),
			("GITHUB_REF", Some("refs/heads/main")),
		],
	)
	.unwrap();
	let on_main_report: CiDecideReport = serde_json::from_str(&on_main).unwrap();
	let lint_on_main = on_main_report
		.jobs
		.iter()
		.find(|job| job.job == "lint")
		.unwrap_or_else(|| panic!("lint job missing"));
	assert!(lint_on_main.run);
	assert!(
		lint_on_main.reason.contains("default run, rigor strict")
			&& lint_on_main
				.reason
				.contains("`always = true` in `[ci.jobs]`"),
		"main floor should raise lint rigor: {}",
		lint_on_main.reason
	);

	// An unowned change runs every configured job.
	let output = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"scripts/deploy.sh",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();

	assert!(
		report.jobs.iter().all(|job| job.run),
		"unowned changes run every job"
	);
	assert!(
		report
			.jobs
			.iter()
			.filter(|job| job.job != "lint")
			.all(|job| {
				job.reason
					.contains("unowned changed file `scripts/deploy.sh`")
			})
	);

	// An unconfigured `--job` id runs with a warning and the no-rule reason.
	let output = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"brand-new-job",
			"--changed-files",
			"crates/gallery/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();

	assert_eq!(report.jobs.len(), 1);
	assert!(report.jobs[0].run);
	assert!(
		report.jobs[0]
			.reason
			.contains("default run, rigor balanced")
			&& report.jobs[0]
				.reason
				.contains("no ci rule for `brand-new-job`"),
		"unexpected unconfigured job reason: {}",
		report.jobs[0].reason
	);

	// Neither `--job` nor configured jobs is a configuration error.
	let empty = tempdir().unwrap();

	support::init_git_repo_with_origin(empty.path(), "https://github.com/acme/empty-ci.git");
	let error = run_mc(empty.path(), &["ci", "decide"]).unwrap_err();

	assert!(
		error.to_string().contains("no `[ci.jobs]` configured"),
		"unexpected error: {error}"
	);
}

#[test]
fn ci_check_reports_every_configuration_problem_class() {
	let repo = gatekeeper_fixture();

	// Track files so the path-glob check can see them.
	support::init_git_repo_with_origin(repo.path(), "https://github.com/acme/check.git");
	fs::write(
		repo.path().join(".monochange-tmp-marker"),
		"marker so git add has something",
	)
	.unwrap();
	run_git(repo.path(), &["add", "."]);

	// Inject every problem class into the configuration and workflow wiring.
	fs::write(
		repo.path().join("monochange.toml"),
		"[ci.jobs.test-windows]\npackages = [\"leptoskit_windows\", \"ghost_crate\", \"missing_plugin_*\", { name = \"ghost_table\" }, { name = \"gone_plugin_*\", all_features = true }]\npaths = [\"docs/**\", \"vanished/**/*.snap\"]\n\n[ci.jobs.Broken_Name]\npackages = [\"leptoskit_windows\"]\n\n[ci.jobs.empty-job]\n",
	)
	.unwrap();
	fs::create_dir_all(repo.path().join(".github/workflows")).unwrap();
	fs::write(
		repo.path().join(".github/workflows/ci.yml"),
		"jobs:\n  gate:\n    outputs:\n      decisions: ${{ steps.gate.outputs.decisions }}\n      run-all: ${{ steps.gate.outputs.run-all }}\n  a:\n    needs: gate\n    if: !cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['ghost-job'])\n  b:\n    needs: gate\n    if: !cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions).another-ghost)\n",
	)
	.unwrap();

	let error = run_mc(
		repo.path(),
		&["ci", "check", "--workflow", ".github/workflows/ci.yml"],
	)
	.unwrap_err();
	let problems = error.to_string();

	assert!(
		problems.contains("ci check found"),
		"unexpected output: {problems}"
	);
	assert!(
		problems.contains("names unknown root package `ghost_crate`"),
		"missing unknown-package problem: {problems}"
	);
	assert!(
		problems.contains("package glob `missing_plugin_*` matches zero workspace packages"),
		"missing zero-match glob problem: {problems}"
	);
	assert!(
		problems.contains("names unknown root package `ghost_table`"),
		"missing unknown-table-package problem: {problems}"
	);
	assert!(
		problems.contains("package glob `gone_plugin_*` matches zero workspace packages"),
		"missing zero-match table-glob problem: {problems}"
	);
	assert!(
		problems.contains("path glob `vanished/**/*.snap` matches zero tracked files"),
		"missing zero-match path problem: {problems}"
	);
	assert!(
		problems.contains("`empty-job` sets none of `packages`, `paths`, or `always`"),
		"missing empty-job problem: {problems}"
	);
	assert!(
		problems.contains("job id `Broken_Name` is not kebab-case"),
		"missing job-id problem: {problems}"
	);
	assert!(
		problems.contains("workflow references job `ghost-job`"),
		"missing bracket-reference problem: {problems}"
	);
	assert!(
		problems.contains("workflow references job `another-ghost`"),
		"missing dot-reference problem: {problems}"
	);
	assert!(
		problems.contains("configured job `empty-job` is never referenced"),
		"missing never-referenced problem: {problems}"
	);

	// The pristine fixture configuration passes, including its workflow wiring.
	let repo_ok = gatekeeper_fixture();

	support::init_git_repo_with_origin(repo_ok.path(), "https://github.com/acme/check-ok.git");
	run_git(repo_ok.path(), &["add", "."]);

	let output = run_mc(
		repo_ok.path(),
		&[
			"ci",
			"check",
			"--workflow",
			".github/workflows/ci.yml",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: serde_json::Value = serde_json::from_str(&output).unwrap();

	assert_eq!(report["ok"], serde_json::json!(true));
}

#[test]
fn ci_check_requires_status_override_and_guards_for_decisions_references() {
	let repo = gatekeeper_fixture();

	support::init_git_repo_with_origin(repo.path(), "https://github.com/acme/check-guards.git");
	run_git(repo.path(), &["add", "."]);

	fs::create_dir_all(repo.path().join(".github/workflows")).unwrap();
	fs::write(
		repo.path().join(".github/workflows/guards.yml"),
		r"jobs:
  gate:
    outputs:
      decisions: ${{ steps.gate.outputs.decisions }}
      run-all: ${{ steps.gate.outputs.run-all }}
  safe-cancelled:
    needs: gate
    if: !cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-windows'])
  safe-always:
    needs: gate
    if: always() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['lint'])
  folded-safe:
    needs: gate
    if: >-
      !cancelled() &&
      (needs.gate.result != 'success' ||
      needs.gate.outputs.run-all == 'true' ||
      fromJSON(needs.gate.outputs.decisions)['docs'])
  missing-status:
    needs: gate
    if: needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['facade-nightly']
  folded-missing:
    needs: gate
    if: |-
      needs.gate.outputs.run-all == 'true' ||
      fromJSON(needs.gate.outputs.decisions)['facade-nightly']
  commented:
    needs: gate
    # if: fromJSON(needs.gate.outputs.decisions)['test-windows']
    env:
      DECISIONS: ${{ needs.gate.outputs.decisions }}
    steps:
      - run: echo needs.gate.outputs.decisions
",
	)
	.unwrap();

	let error = run_mc(
		repo.path(),
		&["ci", "check", "--workflow", ".github/workflows/guards.yml"],
	)
	.unwrap_err();
	let problems = error.to_string();

	assert!(
		problems.contains(
			"gates on `needs.gate.outputs.decisions` without a status-check override (`always()` or `!cancelled()`)"
		),
		"missing status-override problem: {problems}"
	);
	assert!(
		problems.contains(
			"without a status-check override (`always()` or `!cancelled()`) and `needs.gate.result != 'success'`"
		),
		"folded expression must report both missing guards: {problems}"
	);
	assert_eq!(
		problems
			.matches("gates on `needs.gate.outputs.decisions`")
			.count(),
		2,
		"only unguarded if expressions should be reported: {problems}"
	);
}

#[test]
fn ci_check_renders_text_success_and_json_problems() {
	let repo = gatekeeper_fixture();

	support::init_git_repo_with_origin(repo.path(), "https://github.com/acme/check-formats.git");
	run_git(repo.path(), &["add", "."]);

	// Without `--workflow` no workflow scan runs; text is the default format.
	let text = run_mc(repo.path(), &["ci", "check"]).unwrap();

	assert!(
		text.contains("ci configuration valid: 4 job(s) checked (graph: cargo metadata)"),
		"unexpected text output: {text}"
	);

	// An unreadable workflow becomes a problem; JSON rendering carries it.
	let error = run_mc(
		repo.path(),
		&[
			"ci",
			"check",
			"--workflow",
			".github/workflows/missing.yml",
			"--format",
			"json",
		],
	)
	.unwrap_err();
	let problems = error.to_string();

	assert!(
		problems.contains("could not read workflow"),
		"missing problem: {problems}"
	);
	assert!(
		problems.contains("\"ok\":false"),
		"expected JSON problems payload: {problems}"
	);
}

/// Run a git command inside `root`.
fn run_git(root: &Path, args: &[&str]) {
	let output = std::process::Command::new("git")
		.current_dir(root)
		.args(args)
		.output()
		.unwrap();

	assert!(
		output.status.success(),
		"git {:?} failed: {}",
		args,
		String::from_utf8_lossy(&output.stderr)
	);
}

/// Overwrite the fixture's `[ci]` configuration with one `facade` root job.
fn write_facade_job(root: &Path, packages_toml: &str) -> monochange_config::CiSettings {
	fs::write(
		root.join("monochange.toml"),
		format!("[ci.jobs.facade-job]\npackages = [{packages_toml}]\n"),
	)
	.unwrap();

	monochange_config::load_ci_settings(root).unwrap()
}

/// Evaluate one changed file against the `facade-job` root entry.
fn facade_verdict(
	root: &Path,
	settings: &monochange_config::CiSettings,
	file: &str,
) -> graph::GraphVerdict {
	let context = graph::evaluate_graph_context(root, &[file.to_string()], settings).unwrap();

	graph::evaluate_graph_decision_for_job("facade-job", settings.jobs.get("facade-job"), &context)
}

/// Assert a table of changed-file expectations against the facade job.
fn assert_facade_closure(
	root: &Path,
	settings: &monochange_config::CiSettings,
	expectations: &[(&str, bool)],
) {
	for (file, expected) in expectations {
		let verdict = facade_verdict(root, settings, file);

		assert_eq!(verdict.run, *expected, "{file}: {}", verdict.reason);
	}
}

#[test]
fn feature_aware_roots_follow_only_the_edges_the_selection_builds() {
	let repo = gatekeeper_fixture();
	let root = repo.path();

	// `default_features = false` builds no optional dependency: `opt_dep`
	// (implicit optional feature), `opt_hidden` (`dep:`), and their leaves
	// stay out. The root's normal edge `mid` and root dev-edge `testkit`
	// still build, and `testkit` re-enables `mid`'s defaults so `shared`
	// joins through feature unification even though `facade`'s own `mid`
	// entry disables them.
	let no_defaults = write_facade_job(root, r#"{ name = "facade", default_features = false }"#);

	assert_facade_closure(
		root,
		&no_defaults,
		&[
			("crates/mid/src/lib.rs", true),
			("crates/testkit/src/lib.rs", true),
			("crates/shared/src/lib.rs", true),
			("crates/opt_dep/src/lib.rs", false),
			("crates/opt_hidden/src/lib.rs", false),
			("crates/hidden_leaf/src/lib.rs", false),
			("crates/shared_extra/src/lib.rs", false),
			("crates/opt_boosted/src/lib.rs", false),
			("crates/mid_dev_only/src/lib.rs", false),
		],
	);

	// `features = ["nightly"]` activates `dep:opt_hidden` (whose dependency
	// entry enables `opt_hidden`'s `extra_kit`, pulling `hidden_leaf`) and
	// `mid/extra` (`shared_extra`), while `opt_dep?/boosted` stays dormant
	// because nothing else activates `opt_dep`. `mid_dev_only` is a dev edge
	// of a transitive dependency and never builds.
	let nightly = write_facade_job(root, r#"{ name = "facade", features = ["nightly"] }"#);

	assert_facade_closure(
		root,
		&nightly,
		&[
			("crates/opt_hidden/src/lib.rs", true),
			("crates/hidden_leaf/src/lib.rs", true),
			("crates/shared_extra/src/lib.rs", true),
			("crates/shared/src/lib.rs", true),
			("crates/opt_dep/src/lib.rs", false),
			("crates/opt_boosted/src/lib.rs", false),
			("crates/mid_dev_only/src/lib.rs", false),
		],
	);

	// Adding the implicit `opt_dep` feature activates the optional dep and
	// arms `opt_dep?/boosted`, whose `boosted` pulls `opt_boosted`.
	let nightly_with_opt_dep = write_facade_job(
		root,
		r#"{ name = "facade", features = ["nightly", "opt_dep"] }"#,
	);

	assert_facade_closure(
		root,
		&nightly_with_opt_dep,
		&[
			("crates/opt_dep/src/lib.rs", true),
			("crates/opt_boosted/src/lib.rs", true),
			("crates/mid_dev_only/src/lib.rs", false),
		],
	);

	// A package without a `default` feature starts its selection empty.
	let empty_selection = write_facade_job(root, r#"{ name = "opt_dep", features = [] }"#);

	assert_facade_closure(
		root,
		&empty_selection,
		&[("crates/opt_boosted/src/lib.rs", false)],
	);

	// `facade` lists `opt_dep` twice: once plainly and once under a target
	// table that enables `boosted`. Activating `opt_dep` (without `nightly`,
	// so `opt_dep?/boosted` stays dormant) must follow both entries, so
	// `opt_boosted` builds through the target entry's feature list.
	let duplicate_entries =
		write_facade_job(root, r#"{ name = "facade", features = ["opt_dep"] }"#);

	assert_facade_closure(
		root,
		&duplicate_entries,
		&[
			("crates/opt_dep/src/lib.rs", true),
			("crates/opt_boosted/src/lib.rs", true),
		],
	);
}

#[test]
fn ci_decide_reports_feature_fallback_warnings_in_job_reasons() {
	let repo = gatekeeper_fixture();

	fs::write(
		repo.path().join("monochange.toml"),
		"[ci.jobs.facade-job]\npackages = [{ name = \"facade\", features = [\"bogus\"] }]\n",
	)
	.unwrap();

	let output = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"facade-job",
			"--changed-files",
			"crates/opt_dep/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();

	assert_eq!(report.jobs.len(), 1);
	assert!(report.jobs[0].run);
	assert!(
		report.jobs[0]
			.reason
			.contains("feature `bogus` is not defined by root package `facade`"),
		"missing fallback warning: {}",
		report.jobs[0].reason
	);
}

#[test]
fn graph_package_dir_helpers_cover_root_and_outside_workspace_records() {
	let dir = tempdir().unwrap();
	let root = dir.path();
	let inside = PackageRecord::new(
		Ecosystem::Cargo,
		"core",
		root.join("crates/core/Cargo.toml"),
		root.to_path_buf(),
		None,
		PublishState::Public,
	);
	let at_root = PackageRecord::new(
		Ecosystem::Cargo,
		"root",
		root.join("Cargo.toml"),
		root.to_path_buf(),
		None,
		PublishState::Public,
	);
	let outside = PackageRecord::new(
		Ecosystem::Cargo,
		"outside",
		root.join("..").join("outside/Cargo.toml"),
		root.to_path_buf(),
		None,
		PublishState::Public,
	);
	let parentless = PackageRecord::new(
		Ecosystem::Cargo,
		"parentless",
		std::path::PathBuf::from("/"),
		root.to_path_buf(),
		None,
		PublishState::Public,
	);

	assert_eq!(graph::relative_package_dir(&inside, root), "crates/core");
	assert_eq!(graph::relative_package_dir(&at_root, root), "");
	assert_eq!(graph::relative_package_dir(&outside, root), "../outside");
	assert_eq!(graph::relative_package_dir(&parentless, root), "");
	assert_eq!(
		graph::relative_package_dir(&inside, &root.join("nested")),
		""
	);

	assert!(graph::package_dir_matches("crates/core", "crates/core"));
	assert!(graph::package_dir_matches(
		"crates/core",
		"crates/core/src/lib.rs"
	));
	assert!(!graph::package_dir_matches(
		"crates/core",
		"crates/core-extra/src/lib.rs"
	));
	assert!(!graph::package_dir_matches("", "crates/core/src/lib.rs"));
	assert!(!graph::package_dir_matches("crates/core", "docs/guide.md"));
}

#[test]
fn detect_changed_files_and_diff_specifications_use_git() {
	let dir = tempdir().unwrap();
	let root = dir.path();

	init_git_repo_with_origin(root, "https://github.com/acme/diff-repo.git");
	fs::write(root.join("first.txt"), "first\n").unwrap();
	git_commit_all(root, "first");
	fs::write(root.join("second.txt"), "second\n").unwrap();
	git_commit_all(root, "second");

	let both = graph::detect_changed_files_from_git(root, Some("HEAD~1"), Some("HEAD")).unwrap();

	assert_eq!(both, vec!["second.txt".to_string()]);

	let base_only = graph::detect_changed_files_from_git(root, Some("HEAD~1"), None).unwrap();

	assert_eq!(base_only, vec!["second.txt".to_string()]);

	let head_only = graph::detect_changed_files_from_git(root, None, Some("HEAD")).unwrap();

	assert!(head_only.is_empty());
	assert_eq!(
		graph::detect_changed_files_from_git(root, None, None).unwrap(),
		Vec::<String>::new()
	);

	assert_eq!(graph::diff_specification(Some("a"), Some("b")), "a...b");
	assert_eq!(graph::diff_specification(Some("a"), None), "a");
	assert_eq!(graph::diff_specification(None, Some("b")), "b");
	assert_eq!(graph::diff_specification(None, None), "HEAD");
}

/// Stage every file in `root` and commit it with `message`.
fn git_commit_all(root: &Path, message: &str) {
	for args in [
		vec!["config", "user.name", "monochange"],
		vec!["config", "user.email", "monochange@example.com"],
		vec!["add", "-A"],
		vec!["commit", "-m", message],
	] {
		let status = std::process::Command::new("git")
			.current_dir(root)
			.args(["-c", "commit.gpgsign=false"])
			.args(&args)
			.output()
			.unwrap();

		assert!(
			status.status.success(),
			"git {args:?} failed: {}",
			String::from_utf8_lossy(&status.stderr)
		);
	}
}

#[test]
fn auth_file_errors_cover_unreadable_unparsable_and_foreign_files() {
	let dir = tempdir().unwrap();
	let root = dir.path();

	fs::create_dir_all(auth::ci_auth_file_path(root)).unwrap();

	let read_error =
		authenticate_repo_access(root, Some("github.com/acme/auth"), None).unwrap_err();

	assert!(
		read_error.to_string().contains("failed to read"),
		"unexpected error: {read_error}"
	);

	fs::remove_dir(auth::ci_auth_file_path(root)).unwrap();
	fs::create_dir_all(root.join(".monochange")).unwrap();
	fs::write(auth::ci_auth_file_path(root), "{ not json").unwrap();

	let parse_error =
		authenticate_repo_access(root, Some("github.com/acme/auth"), None).unwrap_err();

	assert!(
		parse_error.to_string().contains("failed to parse"),
		"unexpected error: {parse_error}"
	);

	let foreign = CiAuthFile {
		schema_version: auth::AUTH_SCHEMA_VERSION,
		repo_id: "github.com/other/repo".to_string(),
		repo_hash: compute_repo_hash("github.com/other/repo"),
		secret: "other-secret".to_string(),
		token: issue_repo_token("github.com/other/repo", "other-secret"),
		created_at: "2026-01-01T00:00:00Z".to_string(),
	};

	fs::write(
		auth::ci_auth_file_path(root),
		serde_json::to_string(&foreign).unwrap(),
	)
	.unwrap();

	let foreign_error =
		authenticate_repo_access(root, Some("github.com/acme/auth"), None).unwrap_err();

	assert!(
		foreign_error
			.to_string()
			.contains("belongs to `github.com/other/repo`"),
		"unexpected error: {foreign_error}"
	);

	let blocked = tempdir().unwrap();

	fs::write(blocked.path().join(".monochange"), "not a directory").unwrap();

	let create_error = auth::save_ci_auth_file(blocked.path(), &foreign).unwrap_err();

	assert!(
		create_error.to_string().contains("failed to create"),
		"unexpected error: {create_error}"
	);

	let write_blocked = tempdir().unwrap();

	fs::create_dir_all(auth::ci_auth_file_path(write_blocked.path())).unwrap();

	let write_error = auth::save_ci_auth_file(write_blocked.path(), &foreign).unwrap_err();

	assert!(
		write_error.to_string().contains("failed to write"),
		"unexpected error: {write_error}"
	);
}

#[test]
fn auth_worktree_git_config_resolves_absolute_relative_and_common_configs() {
	let dir = tempdir().unwrap();
	let direct_root = dir.path().join("direct-checkout");

	fs::create_dir_all(&direct_root).unwrap();

	let direct_git_dir = dir.path().join("direct-git-dir");

	fs::create_dir_all(&direct_git_dir).unwrap();
	fs::write(
		direct_git_dir.join("config"),
		"[remote \"origin\"]\n\turl = https://github.com/Acme/Direct.git\n",
	)
	.unwrap();
	fs::write(
		direct_root.join(".git"),
		format!("gitdir: {}\n", direct_git_dir.display()),
	)
	.unwrap();

	assert_eq!(
		derive_canonical_repo_id(&direct_root, None),
		"github.com/acme/direct"
	);

	let relative_root = dir.path().join("relative-checkout");

	fs::create_dir_all(relative_root.join("nested/git-dir")).unwrap();
	fs::write(
		relative_root.join("nested/git-dir/config"),
		"[remote \"origin\"]\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n\turl = git@github.com:Acme/Relative.git\n",
	)
	.unwrap();
	fs::write(relative_root.join(".git"), "gitdir: nested/git-dir\n").unwrap();

	assert_eq!(
		derive_canonical_repo_id(&relative_root, None),
		"github.com/acme/relative"
	);

	let common_git = dir.path().join("common/.git");
	let common_branch = common_git.join("worktrees/branch");
	let linked_root = dir.path().join("linked-worktree");

	fs::create_dir_all(&common_branch).unwrap();
	fs::create_dir_all(&linked_root).unwrap();
	fs::write(
		common_git.join("config"),
		"[remote \"origin\"]\n\turl = https://github.com/Acme/Common.git\n",
	)
	.unwrap();
	fs::write(
		linked_root.join(".git"),
		format!("gitdir: {}\n", common_branch.display()),
	)
	.unwrap();

	assert_eq!(
		derive_canonical_repo_id(&linked_root, None),
		"github.com/acme/common"
	);

	let missing_pointer = dir.path().join("missing-pointer");

	fs::create_dir_all(&missing_pointer).unwrap();
	fs::write(missing_pointer.join(".git"), "no pointer here\n").unwrap();

	assert!(
		derive_canonical_repo_id(&missing_pointer, None).starts_with("local:"),
		"expected local fallback"
	);

	let orphan_worktree = dir.path().join("orphan-worktree");
	let missing_gitdir = dir.path().join("orphan-git/worktrees/branch");

	fs::create_dir_all(&orphan_worktree).unwrap();
	fs::write(
		orphan_worktree.join(".git"),
		format!("gitdir: {}\n", missing_gitdir.display()),
	)
	.unwrap();

	assert!(
		derive_canonical_repo_id(&orphan_worktree, None).starts_with("local:"),
		"expected local fallback for a worktree without any config file"
	);
}

#[test]
fn auth_token_and_secret_helpers_report_format_and_encoding_errors() {
	let repo = "https://github.com/acme/token-repo.git";
	let secret = "shhh";
	let token = issue_repo_token(repo, secret);

	verify_repo_token(&token, repo, secret).unwrap();

	let missing_prefix = verify_repo_token("nope", repo, secret).unwrap_err();

	assert!(
		missing_prefix
			.to_string()
			.contains("expected token starting with `mc_ci_`"),
		"unexpected error: {missing_prefix}"
	);

	let missing_underscore = verify_repo_token("mc_ci_abc", repo, secret).unwrap_err();

	assert!(
		missing_underscore
			.to_string()
			.contains("expected `mc_ci_<repo_hash>_<hmac>`"),
		"unexpected error: {missing_underscore}"
	);

	let repo_hash = compute_repo_hash(repo);
	let odd = verify_repo_token(&format!("mc_ci_{repo_hash}_abc"), repo, secret).unwrap_err();

	assert!(
		odd.to_string()
			.contains("invalid CI auth token signature encoding"),
		"unexpected error: {odd}"
	);

	let invalid = verify_repo_token(&format!("mc_ci_{repo_hash}_zz"), repo, secret).unwrap_err();

	assert!(
		invalid
			.to_string()
			.contains("invalid CI auth token signature encoding"),
		"unexpected error: {invalid}"
	);

	let cross_repo = verify_repo_token(
		&issue_repo_token("https://github.com/acme/other.git", secret),
		repo,
		secret,
	)
	.unwrap_err();

	assert!(
		cross_repo.to_string().contains("cross-repo access denied"),
		"unexpected error: {cross_repo}"
	);
}

#[test]
fn auth_memory_store_errors_cover_corrupt_missing_and_foreign_stores() {
	let dir = tempdir().unwrap();
	let root = dir.path();
	let repo_id = "github.com/acme/memory-repo";

	let store = auth::load_ci_memory_store(root, Some(repo_id), false, None).unwrap();

	assert_eq!(store.repo_id, repo_id);

	auth::save_ci_memory_store(root, &store).unwrap();

	assert_eq!(
		auth::load_ci_memory_store(root, Some(repo_id), false, None).unwrap(),
		store
	);

	let memory_path = root.join(CI_MEMORY_RELATIVE_PATH);

	fs::write(&memory_path, "{ not json").unwrap();

	let parse_error = auth::load_ci_memory_store(root, Some(repo_id), false, None).unwrap_err();

	assert!(
		parse_error.to_string().contains("failed to parse"),
		"unexpected error: {parse_error}"
	);

	fs::remove_file(&memory_path).unwrap();
	fs::create_dir(&memory_path).unwrap();

	let read_error = auth::load_ci_memory_store(root, Some(repo_id), false, None).unwrap_err();

	assert!(
		read_error.to_string().contains("failed to read"),
		"unexpected error: {read_error}"
	);

	fs::remove_dir(&memory_path).unwrap();

	let mut foreign = store.clone();

	foreign.repo_id = "github.com/other/repo".to_string();
	foreign.repo_hash = compute_repo_hash(&foreign.repo_id);
	fs::write(&memory_path, serde_json::to_string(&foreign).unwrap()).unwrap();

	let mismatch = auth::load_ci_memory_store(root, Some(repo_id), false, None).unwrap_err();

	assert!(
		mismatch
			.to_string()
			.contains("CI memory repository mismatch"),
		"unexpected error: {mismatch}"
	);

	let blocked = tempdir().unwrap();

	fs::write(blocked.path().join(".monochange"), "not a directory").unwrap();

	let create_error = auth::save_ci_memory_store(blocked.path(), &store).unwrap_err();

	assert!(
		create_error.to_string().contains("failed to create"),
		"unexpected error: {create_error}"
	);

	let write_blocked = tempdir().unwrap();

	fs::create_dir_all(write_blocked.path().join(CI_MEMORY_RELATIVE_PATH)).unwrap();

	let write_error = auth::save_ci_memory_store(write_blocked.path(), &store).unwrap_err();

	assert!(
		write_error.to_string().contains("failed to write"),
		"unexpected error: {write_error}"
	);
}

#[test]
fn decide_unconditional_ref_labels_and_configured_paths_force_runs() {
	let dir = tempdir().unwrap();

	init_git_repo_with_origin(dir.path(), "https://github.com/acme/unconditional.git");
	write_ci_workspace(
		dir.path(),
		"[ci]\nunconditional_paths = [\"custom/*\"]\n\n[ci.jobs.rust-tests]\npackages = [\"app\"]\n",
	);

	let output = run_mc(
		dir.path(),
		&[
			"ci",
			"decide",
			"--job",
			"release-job",
			"--ref",
			"refs/tags/v1.0.0",
			"--label",
			"[ci:full]",
			"--changed-files",
			"custom/extra.txt,docs/guide.md",
			"--duration-seconds",
			"2000",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();
	let reasons = report.jobs[0].unconditional_reasons.join("\n");

	assert!(report.unconditional);
	assert!(report.jobs[0].duration_red_flag);
	assert!(
		reasons.contains("ref `refs/tags/v1.0.0` matches run-everything branch/ref pattern"),
		"unexpected reasons: {reasons}"
	);
	assert!(reasons.contains("label `[ci:full]` forces unconditional CI"));
	assert!(
		reasons.contains(
			"changed file `custom/extra.txt` matches run-everything path pattern `custom/*`"
		),
		"unexpected reasons: {reasons}"
	);

	let text = run_mc(
		dir.path(),
		&[
			"ci",
			"decide",
			"--job",
			"rust-tests",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--duration-seconds",
			"2000",
		],
	)
	.unwrap();

	assert!(
		text.contains("speed suggestion:"),
		"unexpected text: {text}"
	);
}

#[test]
fn provider_payloads_cover_direct_nested_fenced_and_error_responses() {
	let run =
		provider::parse_provider_decisions(r#"{"job-a": {"run": true, "reason": "affected"}}"#)
			.unwrap();

	assert_eq!(run.get("job-a").map(|decision| decision.run), Some(true));
	assert_eq!(
		run.get("job-a").map(|decision| decision.reason.as_str()),
		Some("affected")
	);

	let default_reason =
		provider::parse_provider_decisions(r#"{"job-a": {"run": false}}"#).unwrap();

	assert_eq!(
		default_reason
			.get("job-a")
			.map(|decision| decision.reason.as_str()),
		Some("provider decided to skip job")
	);

	let decision_alias =
		provider::parse_provider_decisions(r#"{"job-a": {"decision": "y"}}"#).unwrap();

	assert_eq!(
		decision_alias.get("job-a").map(|decision| decision.run),
		Some(true)
	);

	let nested = provider::parse_provider_decisions(
		r#"{"choices":[{"message":{"content":"{\"job-a\":{\"run\":false,\"reason\":\"nested\"}}"}}]}"#,
	)
	.unwrap();

	assert_eq!(
		nested.get("job-a").map(|decision| decision.run),
		Some(false)
	);
	assert_eq!(
		nested.get("job-a").map(|decision| decision.reason.as_str()),
		Some("nested")
	);

	let fenced =
		provider::parse_provider_decisions("```json\n{\"job-a\": {\"run\": true}}\n```").unwrap();

	assert_eq!(fenced.get("job-a").map(|decision| decision.run), Some(true));

	let missing =
		provider::parse_provider_decisions(r#"{"job-a": {"reason": "no verdict"}}"#).unwrap_err();

	assert!(
		missing.contains("did not include `run`"),
		"unexpected error: {missing}"
	);

	let not_object = provider::parse_provider_decisions(r#"["job-a"]"#).unwrap_err();

	assert!(
		not_object.contains("was not a JSON object"),
		"unexpected error: {not_object}"
	);

	let invalid = provider::parse_provider_decisions("not json").unwrap_err();

	assert!(
		invalid.contains("invalid JSON response"),
		"unexpected error: {invalid}"
	);
}

#[test]
fn provider_endpoint_resolution_covers_every_chat_provider() {
	temp_env::with_vars(
		[
			("OPENCODE_GO_API_KEY", None::<&str>),
			("OPENCODE_GO_API_URL", None),
			("OPENROUTER_API_KEY", None),
			("OPENROUTER_API_URL", None),
			("CLOUDFLARE_API_TOKEN", None),
			("CLOUDFLARE_API_URL", None),
			("CLOUDFLARE_ACCOUNT_ID", None),
			("OPENAI_API_URL", None),
			("OPENAI_API_KEY", None),
			("JEV_API_URL", None),
		],
		assert_provider_endpoint_resolution,
	);
}

/// Assert endpoint resolution with every provider environment variable cleared.
fn assert_provider_endpoint_resolution() {
	let with_key = provider::ProviderOverrides {
		model: None,
		api_url: None,
		api_key: Some("key"),
		api_key_env: None,
		account_id: Some("acc123"),
		thresholds: None,
	};

	let opencode =
		provider::resolve_chat_endpoint(CiDecisionProvider::OpencodeGo, &with_key).unwrap();

	assert_eq!(opencode.url, DEFAULT_OPENCODE_GO_API_URL);
	assert_eq!(
		opencode.url,
		"https://opencode.ai/inference/go/openai/v1/chat/completions"
	);
	assert_eq!(opencode.api_key, "key");
	assert_eq!(opencode.default_model, DEFAULT_OPENCODE_GO_MODEL);
	assert_eq!(opencode.default_model, "deepseek-v4.1-flash");

	let openrouter =
		provider::resolve_chat_endpoint(CiDecisionProvider::Openrouter, &with_key).unwrap();

	assert_eq!(openrouter.url, DEFAULT_OPENROUTER_API_URL);
	assert_eq!(
		openrouter.url,
		"https://openrouter.ai/api/v1/chat/completions"
	);
	assert_eq!(openrouter.api_key, "key");
	assert_eq!(openrouter.default_model, DEFAULT_OPENROUTER_MODEL);
	assert_eq!(openrouter.default_model, "deepseek/deepseek-v4.1-flash");

	let cloudflare =
		provider::resolve_chat_endpoint(CiDecisionProvider::Cloudflare, &with_key).unwrap();

	assert_eq!(
		cloudflare.url,
		"https://api.cloudflare.com/client/v4/accounts/acc123/ai/v1/chat/completions"
	);
	assert_eq!(cloudflare.default_model, DEFAULT_CLOUDFLARE_MODEL);

	let custom = provider::ProviderOverrides {
		model: Some("custom"),
		api_url: Some("http://localhost:9/v1/chat/completions"),
		api_key: Some("key"),
		api_key_env: None,
		account_id: None,
		thresholds: None,
	};

	assert_eq!(
		provider::resolve_chat_endpoint(CiDecisionProvider::Openrouter, &custom)
			.unwrap()
			.url,
		"http://localhost:9/v1/chat/completions"
	);

	let compatible =
		provider::resolve_chat_endpoint(CiDecisionProvider::OpenaiCompatible, &custom).unwrap();

	assert_eq!(compatible.url, "http://localhost:9/v1/chat/completions");
	assert_eq!(compatible.default_model, DEFAULT_OPENCODE_GO_MODEL);

	let missing_key = provider::ProviderOverrides {
		model: None,
		api_url: Some("http://localhost:9"),
		api_key: None,
		api_key_env: None,
		account_id: None,
		thresholds: None,
	};

	assert!(provider::resolve_chat_endpoint(CiDecisionProvider::OpencodeGo, &missing_key).is_err());
	assert!(provider::resolve_chat_endpoint(CiDecisionProvider::Openrouter, &missing_key).is_err());
	assert!(provider::resolve_chat_endpoint(CiDecisionProvider::Cloudflare, &missing_key).is_err());

	let missing_custom_env = provider::ProviderOverrides {
		model: None,
		api_url: Some("http://localhost:9"),
		api_key: None,
		api_key_env: Some("CUSTOM_CI_MODEL_KEY"),
		account_id: None,
		thresholds: None,
	};
	assert!(
		provider::resolve_chat_endpoint(CiDecisionProvider::Openrouter, &missing_custom_env)
			.unwrap_err()
			.contains("missing CUSTOM_CI_MODEL_KEY or --api-key")
	);

	let no_url = provider::ProviderOverrides {
		model: None,
		api_url: None,
		api_key: Some("key"),
		api_key_env: None,
		account_id: None,
		thresholds: None,
	};

	assert!(
		provider::resolve_chat_endpoint(CiDecisionProvider::OpenaiCompatible, &no_url).is_err()
	);
	assert!(
		provider::resolve_provider_url(CiDecisionProvider::Jev, &no_url)
			.unwrap_err()
			.contains("missing --api-url or JEV_API_URL for jev")
	);
}

/// Run `ci verify` with `args` and parse the JSON record.
fn verify_record(root: &Path, args: &[&str]) -> CiVerificationRecord {
	let mut full_args = vec!["ci", "verify"];

	full_args.extend_from_slice(args);
	full_args.extend_from_slice(&["--format", "json"]);

	let output = run_mc(root, &full_args).unwrap();

	serde_json::from_str(&output).unwrap()
}

#[test]
fn verify_classifies_outcomes_from_prior_decisions_and_reuses_learned_rules() {
	let dir = tempdir().unwrap();
	let root = dir.path();

	init_git_repo_with_origin(root, "https://github.com/acme/verify-repo.git");
	run_mc(root, &["ci", "auth", "init"]).unwrap();
	fs::write(
		root.join("monochange.toml"),
		"[ci.jobs.prose-job]\npaths = [\"rare/**\"]\n\n[ci.jobs.forced-job]\npaths = [\"rare/**\"]\n\n[ci.jobs.text-job]\npaths = [\"rare/**\"]\n",
	)
	.unwrap();

	let code = verify_record(
		root,
		&[
			"--job",
			"code-job",
			"--conclusion",
			"success",
			"--changed-files",
			"crates/core/src/lib.rs",
		],
	);

	assert_eq!(code.prior_decision, "y");
	assert_eq!(
		code.classification,
		CiVerificationClassification::TruePositive
	);

	let docs = verify_record(
		root,
		&[
			"--job",
			"prose-job",
			"--conclusion",
			"success",
			"--changed-files",
			"docs/guide.md",
		],
	);

	assert_eq!(docs.prior_decision, "n");
	assert_eq!(
		docs.classification,
		CiVerificationClassification::TrueNegative
	);

	// An unconfigured job always runs, so a passing verification of it with
	// no files is a useful run, not a safe skip.
	let orphan = verify_record(root, &["--job", "orphan-job", "--conclusion", "success"]);

	assert!(orphan.changed_files.is_empty());
	assert_eq!(orphan.prior_decision, "y");
	assert_eq!(
		orphan.classification,
		CiVerificationClassification::TruePositive
	);

	let caught = verify_record(
		root,
		&[
			"--job",
			"caught-job",
			"--conclusion",
			"failure",
			"--prior-decision",
			"y",
			"--changed-files",
			"crates/core/src/lib.rs",
		],
	);

	assert_eq!(
		caught.classification,
		CiVerificationClassification::TruePositive
	);

	run_mc(
		root,
		&[
			"ci",
			"decide",
			"--provider",
			"graph",
			"--job",
			"forced-job",
			"--unconditional",
			"--changed-files",
			"docs/guide.md",
			"--commit",
			"forced-c1",
		],
	)
	.unwrap();

	let forced = verify_record(
		root,
		&[
			"--job",
			"forced-job",
			"--conclusion",
			"failure",
			"--commit",
			"forced-c1",
		],
	);

	assert_eq!(forced.prior_decision, "n");
	assert_eq!(
		forced.classification,
		CiVerificationClassification::FalseNegative
	);
	assert_eq!(forced.changed_files, vec!["docs/guide.md".to_string()]);

	let forced_rule = forced.learned_rule_added.clone().unwrap();
	let repeated = verify_record(
		root,
		&[
			"--job",
			"forced-job",
			"--conclusion",
			"failure",
			"--commit",
			"forced-c1",
		],
	);

	assert_eq!(repeated.learned_rule_added.unwrap().id, forced_rule.id);

	let history_output = run_mc(
		root,
		&["ci", "history", "--job", "forced-job", "--format", "json"],
	)
	.unwrap();
	let history: CiHistoryReport = serde_json::from_str(&history_output).unwrap();

	assert_eq!(history.learned_rules.len(), 1);

	let text = run_mc(
		root,
		&[
			"ci",
			"verify",
			"--job",
			"text-job",
			"--conclusion",
			"success",
			"--changed-files",
			"docs/guide.md",
		],
	)
	.unwrap();

	assert!(
		text.contains("classification: true_negative"),
		"unexpected: {text}"
	);
}

#[test]
fn verify_rejects_skipped_or_cancelled_conclusions_without_recording() {
	let dir = tempdir().unwrap();
	let root = dir.path();

	init_git_repo_with_origin(root, "https://github.com/acme/verify-no-evidence.git");
	run_mc(root, &["ci", "auth", "init"]).unwrap();
	fs::write(
		root.join("monochange.toml"),
		"[ci.jobs.docs]\npaths = [\"rare/**\"]\n",
	)
	.unwrap();

	for conclusion in ["skipped", "cancelled"] {
		let error = run_mc(
			root,
			&[
				"ci",
				"verify",
				"--job",
				"docs",
				"--conclusion",
				conclusion,
				"--changed-files",
				"docs/guide.md",
			],
		)
		.unwrap_err();

		assert!(
			error
				.to_string()
				.contains(&format!("job `docs` concluded `{conclusion}`")),
			"unexpected error for `{conclusion}`: {error}"
		);
	}

	// A refused outcome leaves no verification record behind.
	let history_output = run_mc(root, &["ci", "history", "--format", "json"]).unwrap();
	let history: CiHistoryReport = serde_json::from_str(&history_output).unwrap();

	assert!(history.verifications.is_empty());

	// `success` is still the one conclusion that verifies a skip as a true negative.
	let success = verify_record(
		root,
		&[
			"--job",
			"docs",
			"--conclusion",
			"success",
			"--changed-files",
			"docs/guide.md",
		],
	);

	assert_eq!(success.prior_decision, "n");
	assert_eq!(
		success.classification,
		CiVerificationClassification::TrueNegative
	);
}

#[test]
fn analytics_uses_fallback_minutes_for_unmeasured_durations() {
	let dir = tempdir().unwrap();
	let root = dir.path();

	init_git_repo_with_origin(root, "https://github.com/acme/analytics-fallback.git");
	run_mc(root, &["ci", "auth", "init"]).unwrap();
	fs::write(
		root.join("monochange.toml"),
		"[ci.jobs.unmeasured]\npackages = [\"never_a_package\"]\n",
	)
	.unwrap();
	run_mc(
		root,
		&[
			"ci",
			"decide",
			"--provider",
			"graph",
			"--job",
			"unmeasured",
			"--changed-files",
			"docs/a.md",
		],
	)
	.unwrap();
	run_mc(
		root,
		&[
			"ci",
			"decide",
			"--provider",
			"graph",
			"--job",
			"ghost",
			"--unconditional",
			"--changed-files",
			"docs/b.md",
		],
	)
	.unwrap();
	run_mc(
		root,
		&[
			"ci",
			"verify",
			"--job",
			"ghost",
			"--conclusion",
			"success",
			"--duration-seconds",
			"0",
			"--changed-files",
			"docs/b.md",
		],
	)
	.unwrap();

	let output = run_mc(root, &["ci", "analytics", "--format", "json"]).unwrap();
	let report: CiAnalyticsReport = serde_json::from_str(&output).unwrap();

	assert_eq!(report.false_positives, 1);
	assert!((report.wasted_vm_minutes - 5.0).abs() < 1e-9);
	assert!((report.estimated_vm_minutes_saved - 5.0).abs() < 1e-9);

	let history_text = run_mc(root, &["ci", "history", "--format", "text"]).unwrap();

	assert!(
		history_text.contains("decision ["),
		"unexpected: {history_text}"
	);
	assert!(
		history_text.contains("verification ["),
		"unexpected: {history_text}"
	);

	let unlimited = run_mc(
		root,
		&["ci", "history", "--limit", "10", "--format", "json"],
	)
	.unwrap();
	let unlimited_report: CiHistoryReport = serde_json::from_str(&unlimited).unwrap();

	assert_eq!(unlimited_report.decisions.len(), 2);
	assert_eq!(unlimited_report.verifications.len(), 1);
}

#[test]
fn render_analytics_helpers_cover_empty_sections_and_missing_learned_rules() {
	let report = CiAnalyticsReport {
		repo_id: "github.com/acme/render".to_string(),
		repo_hash: "hash".to_string(),
		authenticated: true,
		total_decisions: 0,
		run_decisions: 0,
		skip_decisions: 0,
		unconditional_decisions: 0,
		skip_rate: 0.0,
		estimated_vm_minutes_saved: 0.0,
		wasted_vm_minutes: 0.0,
		true_positives: 0,
		true_negatives: 0,
		false_positives: 0,
		false_negatives: 1,
		precision: 1.0,
		recall: 1.0,
		false_negative_rate: 0.0,
		learned_rules_count: 0,
		false_negative_incidents: vec![CiFalseNegativeIncident {
			id: "fn-1".to_string(),
			job: "job".to_string(),
			commit: None,
			pr: None,
			changed_files: vec!["src/lib.rs".to_string()],
			reason: "reason".to_string(),
			learned_rule: None,
			timestamp: "2026-01-01T00:00:00Z".to_string(),
		}],
		false_positive_incidents: Vec::new(),
		tuning_recommendations: Vec::new(),
		slow_jobs: Vec::new(),
	};

	let markdown = render::render_analytics_report(&report, "markdown").unwrap();

	assert!(
		markdown.contains("learned rule: `none`"),
		"unexpected: {markdown}"
	);
	assert!(
		markdown.contains("(`false_positive`)\nNone."),
		"unexpected: {markdown}"
	);
	assert!(
		markdown.contains("## Slow Job Red Flags\nNone."),
		"unexpected: {markdown}"
	);

	let text = render::render_analytics_report(&report, "text").unwrap();

	assert!(text.contains("learned_rule=none"), "unexpected: {text}");
	assert!(
		text.contains("false_positives (ran `y`, but shouldn't have):\n  none"),
		"unexpected: {text}"
	);
	assert!(text.contains("slow_jobs:\n  none"), "unexpected: {text}");

	let mut empty = report.clone();

	empty.false_negative_incidents.clear();

	let empty_markdown = render::render_analytics_report(&empty, "markdown").unwrap();

	assert!(
		empty_markdown.contains("(`false_negative`)\nNone."),
		"unexpected: {empty_markdown}"
	);

	let empty_text = render::render_analytics_report(&empty, "text").unwrap();

	assert!(
		empty_text.contains("false_negatives (didn't run `n`, but should have):\n  none"),
		"unexpected: {empty_text}"
	);
}

#[test]
fn decision_provider_parsing_labels_and_classifications_cover_every_variant() {
	for (name, provider) in [
		("opencode-go", CiDecisionProvider::OpencodeGo),
		(
			"opencode-go-decision",
			CiDecisionProvider::OpencodeGoDecision,
		),
		("openrouter", CiDecisionProvider::Openrouter),
		("cloudflare", CiDecisionProvider::Cloudflare),
		("jev", CiDecisionProvider::Jev),
		("openai-compatible", CiDecisionProvider::OpenaiCompatible),
		("graph", CiDecisionProvider::Graph),
	] {
		assert_eq!(CiDecisionProvider::parse(name).unwrap(), provider);
		assert_eq!(provider.as_str(), name);
	}

	let matches = build_ci_subcommand()
		.try_get_matches_from([
			"ci",
			"decide",
			"--provider",
			"opencode-go-decision",
			"--job",
			"unit",
		])
		.unwrap_or_else(|error| {
			panic!("clap must accept --provider opencode-go-decision: {error}")
		});
	let (_, decide_matches) = matches.subcommand().expect("decide subcommand");
	assert_eq!(
		decide_matches
			.get_one::<String>("provider")
			.map(String::as_str),
		Some("opencode-go-decision")
	);

	assert_eq!(
		CiDecisionProvider::parse(" graph ").unwrap(),
		CiDecisionProvider::Graph
	);

	let unsupported = CiDecisionProvider::parse("bogus").unwrap_err();

	assert!(
		unsupported
			.to_string()
			.contains("unsupported CI decision provider `bogus`"),
		"unexpected error: {unsupported}"
	);

	for (classification, label) in [
		(CiVerificationClassification::TruePositive, "true_positive"),
		(CiVerificationClassification::TrueNegative, "true_negative"),
		(
			CiVerificationClassification::FalsePositive,
			"false_positive",
		),
		(
			CiVerificationClassification::FalseNegative,
			"false_negative",
		),
	] {
		assert_eq!(classification.as_str(), label);
	}
}

#[test]
fn decision_matrix_covers_every_combination_of_default_rigor_model_and_graph() {
	use decide::ModelVerdict;
	use monochange_config::CiDefault;
	use monochange_config::CiRigor;

	#[derive(Debug, Clone, Copy)]
	enum GraphCase {
		Skip,
		DependencyOnly,
		UnownedOnly,
		DependencyAndUnowned,
	}

	impl GraphCase {
		const fn graph_run(self) -> bool {
			!matches!(self, Self::Skip)
		}

		const fn has_unowned_files(self) -> bool {
			matches!(self, Self::UnownedOnly | Self::DependencyAndUnowned)
		}
	}

	let defaults = [CiDefault::Run, CiDefault::Skip];
	let rigors = [
		CiRigor::Lenient,
		CiRigor::Balanced,
		CiRigor::Strict,
		CiRigor::Pedantic,
	];
	let models = [ModelVerdict::Run, ModelVerdict::Skip, ModelVerdict::None];
	let graph_cases = [
		GraphCase::Skip,
		GraphCase::DependencyOnly,
		GraphCase::UnownedOnly,
		GraphCase::DependencyAndUnowned,
	];

	let mut checked = 0usize;

	for default in defaults {
		for rigor in rigors {
			for model in models {
				for graph_case in graph_cases {
					let graph_run = graph_case.graph_run();
					let has_unowned_files = graph_case.has_unowned_files();
					let actual = decide::evaluate_decision_rule(
						default,
						rigor,
						model,
						graph_run,
						has_unowned_files,
					);
					let expected = match model {
						ModelVerdict::None => graph_run,
						ModelVerdict::Run => true,
						ModelVerdict::Skip => {
							match rigor {
								CiRigor::Lenient | CiRigor::Balanced => false,
								CiRigor::Strict | CiRigor::Pedantic => {
									match default {
										CiDefault::Run => graph_run,
										CiDefault::Skip => graph_run && has_unowned_files,
									}
								}
							}
						}
					};

					assert_eq!(
						actual, expected,
						"mismatch for D={default}, R={rigor}, M={model:?}, G={graph_case:?}"
					);
					checked += 1;
				}
			}
		}
	}

	assert_eq!(checked, 96, "expected all 2x4x3x4 = 96 combinations");

	// `always = true` and `--unconditional` override every combination, including
	// default=skip + model=skip + graph=skip across every rigor level.
	let server = MockServer::start();
	let skip_mock = server.mock(|when, then| {
		when.method(POST).path("/always-skip");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"always-skip\":{\"run\":false,\"reason\":\"no-op\"},\"normal-skip\":{\"run\":false,\"reason\":\"no-op\"}}"
				}
			}]
		}));
	});
	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/matrix-overrides.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
default = "skip"
rigor = "lenient"

[ci.model]
provider = "openrouter"
api_key_env = "TEST_MATRIX_OVERRIDE_KEY"

[ci.jobs.always-skip]
default = "skip"
always = true
packages = ["app"]

[ci.jobs.normal-skip]
default = "skip"
packages = ["app"]
"#,
	);

	// Rule 2 (`always = true`) runs even with D=skip, G=skip, M=skip.
	let always_out = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/docs",
			"--api-url",
			&server.url("/always-skip"),
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
		&[("TEST_MATRIX_OVERRIDE_KEY", Some("k"))],
	)
	.unwrap();
	let always_report: CiDecideReport = serde_json::from_str(&always_out).unwrap();
	assert!(
		always_report
			.jobs
			.iter()
			.find(|j| j.job == "always-skip")
			.unwrap()
			.run
	);
	assert!(
		!always_report
			.jobs
			.iter()
			.find(|j| j.job == "normal-skip")
			.unwrap()
			.run
	);

	// Rule 1 (`--unconditional`) forces every job to run, even D=skip + G=skip + M=skip.
	let uncond_out = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/docs",
			"--unconditional",
			"--api-url",
			&server.url("/always-skip"),
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
		&[("TEST_MATRIX_OVERRIDE_KEY", Some("k"))],
	)
	.unwrap();
	let uncond_report: CiDecideReport = serde_json::from_str(&uncond_out).unwrap();
	assert!(uncond_report.unconditional);
	assert!(uncond_report.jobs.iter().all(|j| j.run));
	assert_eq!(skip_mock.calls(), 2);
}

#[test]
fn labels_raise_rigor_never_lower_it_and_main_enforces_strict_floor() {
	use monochange_config::CiJob;
	use monochange_config::CiRigor;

	assert_eq!(decide::parse_label_rigor(&[]), None);
	assert_eq!(
		decide::parse_label_rigor(&["bug".to_string(), "ci:rigor:invalid".to_string()]),
		None
	);
	assert_eq!(
		decide::parse_label_rigor(&[
			"ci:rigor:lenient".to_string(),
			"ci:rigor:strict".to_string(),
			"ci:rigor:balanced".to_string(),
		]),
		Some(CiRigor::Strict)
	);

	let dir = tempdir().unwrap();
	fs::write(
		dir.path().join("monochange.toml"),
		"[ci]\nrigor = \"strict\"\n",
	)
	.unwrap();
	let settings = monochange_config::load_ci_settings(dir.path()).unwrap();

	let lenient_job = CiJob {
		rigor: Some(CiRigor::Lenient),
		..CiJob::default()
	};
	let pedantic_job = CiJob {
		rigor: Some(CiRigor::Pedantic),
		..CiJob::default()
	};

	// Label cannot lower repo `strict` rigor.
	assert_eq!(
		decide::effective_rigor(None, &settings, Some(CiRigor::Lenient), false),
		CiRigor::Strict
	);
	// Label raises repo `strict` rigor to `pedantic`.
	assert_eq!(
		decide::effective_rigor(None, &settings, Some(CiRigor::Pedantic), false),
		CiRigor::Pedantic
	);
	// Label raises job `lenient` rigor to `balanced`.
	assert_eq!(
		decide::effective_rigor(
			Some(&lenient_job),
			&settings,
			Some(CiRigor::Balanced),
			false
		),
		CiRigor::Balanced
	);
	// Main branch enforces at least `strict` on `lenient` and `balanced`.
	assert_eq!(
		decide::effective_rigor(Some(&lenient_job), &settings, None, true),
		CiRigor::Strict
	);
	assert_eq!(
		decide::effective_rigor(Some(&lenient_job), &settings, Some(CiRigor::Balanced), true),
		CiRigor::Strict
	);
	// Main branch preserves `pedantic`.
	assert_eq!(
		decide::effective_rigor(Some(&pedantic_job), &settings, None, true),
		CiRigor::Pedantic
	);
}

#[test]
fn ci_decide_pedantic_bypasses_ignore_paths_and_main_floor_applies_end_to_end() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/pedantic-repo.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
rigor = "balanced"

[ci.jobs.unit]
packages = ["app"]

[ci.jobs.audit]
rigor = "pedantic"
packages = ["app"]

[ci.jobs.ios]
default = "skip"
rigor = "balanced"
packages = ["app"]
"#,
	);

	// On a PR touching only an ignored file (`docs/guide.md`):
	// - `unit` (default run, balanced): ignores `docs/guide.md` -> G=skip -> skip.
	// - `audit` (default run, pedantic): bypasses `[ci.ignore].paths`, so `docs/guide.md` is unowned -> G=run -> run.
	// - `ios` (default skip, balanced, model off): M=none -> skip.
	let out = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/docs",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&out).unwrap();
	let by_id = |id: &str| report.jobs.iter().find(|job| job.job == id).unwrap();

	assert!(!by_id("unit").run);
	assert!(by_id("unit").reason.contains("default run, rigor balanced"));
	assert!(by_id("audit").run);
	assert!(
		by_id("audit")
			.reason
			.contains("default run, rigor pedantic")
	);
	assert!(
		by_id("audit")
			.reason
			.contains("unowned changed file `docs/guide.md`")
	);
	assert!(!by_id("ios").run);
	assert!(by_id("ios").reason.contains("default skip, rigor balanced"));

	// PR label `ci:rigor:pedantic` raises `unit` to pedantic as well, so it runs on `docs/guide.md`.
	let out_label = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/docs",
			"--label",
			"ci:rigor:pedantic",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let label_report: CiDecideReport = serde_json::from_str(&out_label).unwrap();
	let unit_labeled = label_report
		.jobs
		.iter()
		.find(|job| job.job == "unit")
		.unwrap();
	assert!(unit_labeled.run);
	assert!(unit_labeled.reason.contains("default run, rigor pedantic"));

	// On `main`, `ios` (default skip, balanced) is raised to `strict`; with model off and G=run (`crates/app/src/lib.rs`),
	// rule 5 (`D=skip, R=strict, M=none, G=run`) runs `ios`.
	let out_main = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"main",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();
	let main_report: CiDecideReport = serde_json::from_str(&out_main).unwrap();
	let ios_main = main_report
		.jobs
		.iter()
		.find(|job| job.job == "ios")
		.unwrap();
	assert!(ios_main.run);
	assert!(ios_main.reason.contains("default skip, rigor strict"));
	assert!(ios_main.reason.contains("graph: run"));
}

#[test]
fn ci_decide_account_model_provider_failure_and_run_all_rule_one_outputs() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/account-repo.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
model = "account"

[ci.jobs.unit]
packages = ["app"]

[ci.jobs.ios]
default = "skip"
rigor = "balanced"
packages = ["app"]
"#,
	);

	// `model = "account"` is treated as model unavailable (M=none) with the exact reserved reason.
	let out = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/x",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
	)
	.unwrap();
	let report: CiDecideReport = serde_json::from_str(&out).unwrap();
	let unit = report.jobs.iter().find(|job| job.job == "unit").unwrap();
	let ios = report.jobs.iter().find(|job| job.job == "ios").unwrap();

	assert!(unit.run);
	assert!(
		unit.reason
			.contains(decide::ACCOUNT_MODEL_UNAVAILABLE_REASON)
	);
	assert!(
		ios.run,
		"D=skip, R=balanced, M=none must fall back to G=true"
	);
	assert!(
		ios.reason
			.contains(decide::ACCOUNT_MODEL_UNAVAILABLE_REASON)
	);

	// On an unaffected change (`docs/guide.md`), G=false so both `unit` and `ios` skip.
	let unaffected_out = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/docs",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
	)
	.unwrap();
	let unaffected_report: CiDecideReport = serde_json::from_str(&unaffected_out).unwrap();
	assert!(
		!unaffected_report
			.jobs
			.iter()
			.find(|job| job.job == "ios")
			.unwrap()
			.run,
		"D=skip, R=balanced, M=none must skip when G=false"
	);

	// Rule 1 (`--unconditional`) runs even D=skip jobs and emits `run-all=true`.
	let gh_out = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--unconditional",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"github-outputs",
		],
	)
	.unwrap();
	assert!(gh_out.contains("decisions={\"ios\":true,\"unit\":true}"));
	assert!(gh_out.contains("run-all=true"));

	// Without rule 1, `run-all` is `false` even when every job runs.
	let gh_normal = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--job",
			"unit",
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"github-outputs",
		],
	)
	.unwrap();
	assert!(gh_normal.contains("decisions={\"unit\":true}"));
	assert!(gh_normal.contains("run-all=false"));
}

#[test]
fn chat_request_body_uses_shared_system_prompt_and_includes_default_and_rigor() {
	use monochange_config::CiDefault;
	use monochange_config::CiRigor;

	let prompt_jobs = [provider::PromptJob {
		id: "ios",
		default: CiDefault::Skip,
		rigor: CiRigor::Strict,
		graph_run: true,
		graph_reason: "changed files affect root package `ios`",
	}];
	let changed = vec!["crates/ios/src/lib.rs".to_string()];
	let affected = vec!["ios".to_string()];
	let history = vec!["ios=n".to_string()];
	let prompt = provider::DecisionPrompt {
		jobs: &prompt_jobs,
		changed_files: &changed,
		affected_packages: &affected,
		recent_history: &history,
	};

	let body = provider::chat_request_body(
		CiDecisionProvider::Openrouter,
		"deepseek/deepseek-v4.1-flash",
		&prompt,
	);
	let system = body["messages"][0]["content"].as_str().unwrap();
	let user = body["messages"][1]["content"].as_str().unwrap();

	assert_eq!(system, CI_DECIDE_SYSTEM_PROMPT);
	assert!(system.contains(
		"lenient: run only when the change clearly affects what the job tests; prefer skipping"
	));
	assert!(system.contains("balanced: run when the change is likely to affect it"));
	assert!(
		system.contains("strict: run whenever it could plausibly be affected; when unsure, run")
	);
	assert!(system.contains("pedantic: run unless the change certainly cannot affect it"));
	assert!(system.contains("expensive"));
	assert!(user.contains(r#""default": String("skip")"#) || user.contains("skip"));
	assert!(user.contains(r#""rigor": String("strict")"#) || user.contains("strict"));
}

#[test]
fn ci_decide_model_table_reads_custom_api_key_env_and_url() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(POST)
			.path("/custom-chat")
			.header("authorization", "Bearer custom-env-secret");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"ios\":{\"run\":true,\"reason\":\"ios bridge changed\"}}"
				}
			}]
		}));
	});
	let repo = tempdir().unwrap();
	let url = server.url("/custom-chat");

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/model-table.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
default = "run"
rigor = "balanced"

[ci.model]
provider = "openrouter"
name = "deepseek/deepseek-v4.1-flash"
api_key_env = "TEST_CI_CUSTOM_OR_KEY"
url = "https://openrouter.example.test/v1/chat/completions"

[ci.jobs.ios]
default = "skip"
rigor = "strict"
packages = ["app"]
"#,
	);

	// `--api-url` (and provider URL env vars) can still target local HTTP mock servers
	// even though `[ci.model].url` itself requires `https://`.
	let output = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/ios",
			"--api-url",
			&url,
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
		&[("TEST_CI_CUSTOM_OR_KEY", Some("custom-env-secret"))],
	)
	.unwrap();

	mock.assert();
	let report: CiDecideReport = serde_json::from_str(&output).unwrap();
	assert_eq!(report.provider, "openrouter");
	assert_eq!(report.model, "deepseek/deepseek-v4.1-flash");
	assert!(report.jobs[0].run);
	assert!(report.jobs[0].reason.starts_with(
		"default skip, rigor strict: model said run (ios bridge changed); graph: run ("
	));
}

#[test]
fn ci_check_validates_default_run_and_default_skip_workflow_expressions() {
	let repo = gatekeeper_fixture();

	support::init_git_repo_with_origin(repo.path(), "https://github.com/acme/check-defaults.git");
	run_git(repo.path(), &["add", "."]);

	fs::write(
		repo.path().join("monochange.toml"),
		r#"
[ci]
default = "run"

[ci.jobs.test-windows]
packages = ["leptoskit_windows"]

[ci.jobs.lint]
default = "skip"
always = true

[ci.jobs.ios]
default = "skip"
packages = ["facade"]
"#,
	)
	.unwrap();
	fs::create_dir_all(repo.path().join(".github/workflows")).unwrap();

	// Valid expressions for both defaults (`always = true` uses the D=run form even if default = skip).
	fs::write(
		repo.path().join(".github/workflows/valid.yml"),
		r"jobs:
  gate:
    outputs:
      decisions: ${{ steps.gate.outputs.decisions }}
      run-all: ${{ steps.gate.outputs.run-all }}
  test-windows:
    needs: gate
    if: !cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-windows'])
  lint:
    needs: gate
    if: !cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['lint'])
  ios:
    needs: gate
    if: !cancelled() && needs.gate.result == 'success' && fromJSON(needs.gate.outputs.decisions)['ios']
",
	)
	.unwrap();

	let ok = run_mc(
		repo.path(),
		&["ci", "check", "--workflow", ".github/workflows/valid.yml"],
	)
	.unwrap();
	assert!(ok.contains("ci configuration valid: 3 job(s) checked"));

	// Swapped / invalid expressions must be rejected and print the exact expected expressions.
	fs::write(
		repo.path().join(".github/workflows/invalid.yml"),
		r"jobs:
  gate:
    outputs:
      decisions: ${{ steps.gate.outputs.decisions }}
      run-all: ${{ steps.gate.outputs.run-all }}
  test-windows:
    needs: gate
    if: !cancelled() && needs.gate.result == 'success' && fromJSON(needs.gate.outputs.decisions)['test-windows']
  lint:
    needs: gate
    if: !cancelled() && needs.gate.result == 'success' && fromJSON(needs.gate.outputs.decisions)['lint']
  ios:
    needs: gate
    if: !cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['ios'])
",
	)
	.unwrap();

	let error = run_mc(
		repo.path(),
		&["ci", "check", "--workflow", ".github/workflows/invalid.yml"],
	)
	.unwrap_err()
	.to_string();

	assert!(
		error.contains(
			"!cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-windows'])"
		),
		"missing expected expression for D=run job: {error}"
	);
	assert!(
		error.contains(
			"!cancelled() && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['lint'])"
		),
		"missing expected expression for always=true job: {error}"
	);
	assert!(
		error.contains(
			"!cancelled() && needs.gate.result == 'success' && fromJSON(needs.gate.outputs.decisions)['ios']"
		),
		"missing expected expression for D=skip job: {error}"
	);
}

#[test]
fn would_run_matches_rules_two_to_six_under_every_run_everything_trigger() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(
		repo.path(),
		"https://github.com/acme/would-run-triggers.git",
	);
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
default = "run"
rigor = "balanced"
model = "off"

[ci.run_everything]
events = ["schedule", "workflow_dispatch"]
branches = ["main", "release/*", "refs/tags/v*"]
paths = ["Cargo.lock"]
after_skips_on_main = 1

[ci.jobs.always-job]
always = true

[ci.jobs.app-tests]
packages = ["app"]

[ci.jobs.ios]
default = "skip"
rigor = "balanced"
packages = ["app"]
"#,
	);

	let job_record = |report: &CiDecideReport, id: &str| {
		report
			.jobs
			.iter()
			.find(|record| record.job == id)
			.unwrap_or_else(|| panic!("missing job `{id}` in report"))
			.clone()
	};

	// Non-rule-1 run: `would_run` must equal `run` for every job.
	let normal: CiDecideReport = serde_json::from_str(
		&run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();

	for record in &normal.jobs {
		assert_eq!(record.would_run, record.run, "job `{}`", record.job);
	}
	assert!(job_record(&normal, "always-job").would_run);
	assert!(!job_record(&normal, "app-tests").would_run);
	assert!(!job_record(&normal, "ios").would_run);

	// Rule 1 triggers on an ignored docs-only change:
	// `always-job` has would_run=true (rule 2), `app-tests` and `ios` have would_run=false.
	let docs_triggers: &[(&str, &[&str])] = &[
		(
			"flag",
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs",
				"--unconditional",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		),
		(
			"event",
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs",
				"--event",
				"schedule",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		),
		(
			"branch",
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		),
		(
			"ref",
			&[
				"ci",
				"decide",
				"--ref",
				"refs/tags/v1.0.0",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		),
		(
			"commit-message",
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs",
				"--commit-message",
				"chore: [ci:full]",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		),
		(
			"label",
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs",
				"--label",
				"[ci:full]",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		),
	];

	for (name, args) in docs_triggers {
		let report: CiDecideReport =
			serde_json::from_str(&run_mc(repo.path(), args).unwrap()).unwrap();
		assert!(report.unconditional, "trigger `{name}` should be rule 1");

		let always_job = job_record(&report, "always-job");
		assert!(always_job.run, "{name}: always-job run");
		assert!(always_job.would_run, "{name}: always-job would_run");

		let app_tests = job_record(&report, "app-tests");
		assert!(app_tests.run, "{name}: app-tests run");
		assert!(!app_tests.would_run, "{name}: app-tests would_run");

		let ios = job_record(&report, "ios");
		assert!(ios.run, "{name}: ios run");
		assert!(!ios.would_run, "{name}: ios would_run");
	}

	// Rule 1 via `paths` (`Cargo.lock`):
	// - alone, `Cargo.lock` is handled by rule 1 so G=false for `app-tests` and `ios`.
	let paths_only: CiDecideReport = serde_json::from_str(
		&run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/lock",
				"--changed-files",
				"Cargo.lock",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(paths_only.unconditional);
	assert!(job_record(&paths_only, "always-job").would_run);
	assert!(job_record(&paths_only, "app-tests").run);
	assert!(!job_record(&paths_only, "app-tests").would_run);
	assert!(job_record(&paths_only, "ios").run);
	assert!(!job_record(&paths_only, "ios").would_run);

	// - alongside a real `app` change, M=none falls back to G=true for both `app-tests` and `ios`,
	//   so both have would_run=true and run=true.
	let paths_with_code: CiDecideReport = serde_json::from_str(
		&run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/lock",
				"--changed-files",
				"Cargo.lock,crates/app/src/lib.rs",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(paths_with_code.unconditional);
	assert!(job_record(&paths_with_code, "always-job").would_run);
	assert!(job_record(&paths_with_code, "app-tests").would_run);
	assert!(job_record(&paths_with_code, "ios").run);
	assert!(job_record(&paths_with_code, "ios").would_run);

	// GitHub outputs `decisions` must remain `run` (unchanged), not `would_run`.
	let gh_out = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"main",
			"--changed-files",
			"docs/readme.md",
			"--format",
			"github-outputs",
		],
	)
	.unwrap();
	assert!(
		gh_out.contains(r#"decisions={"always-job":true,"app-tests":true,"ios":true}"#),
		"expected `decisions` to reflect `run`, got: {gh_out}"
	);
	assert!(
		gh_out.contains("run-all=true"),
		"expected `run-all=true`, got: {gh_out}"
	);

	// Rule 1 via `after_skips_on_main`: use a workspace where `main` is not in
	// `[ci.run_everything].branches`, skip once on main, then trip on the second run.
	let skip_repo = tempdir().unwrap();
	init_git_repo_with_origin(skip_repo.path(), "https://github.com/acme/skip-limit.git");
	write_ci_workspace(
		skip_repo.path(),
		r#"
[ci]
model = "off"

[ci.run_everything]
branches = ["release/*"]
after_skips_on_main = 1

[ci.jobs.app-tests]
packages = ["app"]
"#,
	);

	let first_main: CiDecideReport = serde_json::from_str(
		&run_mc(
			skip_repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(!first_main.jobs[0].run);
	assert!(!first_main.jobs[0].would_run);

	let second_main: CiDecideReport = serde_json::from_str(
		&run_mc(
			skip_repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(second_main.unconditional);
	assert!(second_main.jobs[0].run);
	assert!(!second_main.jobs[0].would_run);
}

#[test]
fn would_run_consults_configured_model_under_rule_one_and_tolerates_model_failure() {
	let server = MockServer::start();
	let ok_mock = server.mock(|when, then| {
		// Under whole-run rule 1 on `main`, the prompt must send configured rigor
		// (`balanced`), NOT the `main`-branch floor (`strict`).
		when.method(POST)
			.path("/ok")
			.body_includes(r#"\"rigor\": String(\"balanced\")"#);
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"ios\":{\"run\":false,\"reason\":\"docs only\"},\"android\":{\"run\":true,\"reason\":\"needs check\"}}"
				}
			}]
		}));
	});
	let fail_mock = server.mock(|when, then| {
		when.method(POST).path("/fail");
		then.status(500).body("upstream error");
	});

	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/rule1-model.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
default = "run"
rigor = "balanced"

[ci.model]
provider = "openrouter"
name = "deepseek/deepseek-v4.1-flash"
api_key_env = "TEST_RULE1_MODEL_KEY"

[ci.run_everything]
branches = ["main"]

[ci.jobs.ios]
default = "skip"
packages = ["app"]

[ci.jobs.android]
default = "skip"
packages = ["app"]
"#,
	);

	let ok_url = server.url("/ok");
	let ok_output = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"main",
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
		&[
			("TEST_RULE1_MODEL_KEY", Some("secret")),
			("OPENROUTER_API_URL", Some(ok_url.as_str())),
		],
	)
	.unwrap();

	ok_mock.assert();
	let ok_report: CiDecideReport = serde_json::from_str(&ok_output).unwrap();
	let ios = ok_report.jobs.iter().find(|job| job.job == "ios").unwrap();
	let android = ok_report
		.jobs
		.iter()
		.find(|job| job.job == "android")
		.unwrap();

	assert!(ios.run);
	assert!(!ios.would_run);
	assert_eq!(ios.provider, "openrouter");
	assert!(ios.reason.contains("model said skip (docs only)"));

	assert!(android.run);
	assert!(android.would_run);
	assert_eq!(android.provider, "openrouter");
	assert!(android.reason.contains("model said run (needs check)"));

	// When the model fails under rule 1, M = none; the gate succeeds and `run` stays true.
	let fail_output = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"main",
			"--api-url",
			&server.url("/fail"),
			"--changed-files",
			"docs/guide.md",
			"--format",
			"json",
		],
		&[("TEST_RULE1_MODEL_KEY", Some("secret"))],
	)
	.unwrap();

	fail_mock.assert();
	let fail_report: CiDecideReport = serde_json::from_str(&fail_output).unwrap();
	for job in &fail_report.jobs {
		assert!(
			job.run,
			"rule 1 must keep `{}` running on model error",
			job.job
		);
		assert!(
			!job.would_run,
			"M=none and G=false must produce would_run=false for `{}`",
			job.job
		);
		assert!(
			job.reason.contains("provider failed"),
			"expected provider failure in reason: {}",
			job.reason
		);
	}
}

#[test]
fn verify_learns_from_main_branch_failure_when_would_run_was_false() {
	let server = MockServer::start();
	let model_skip_mock = server.mock(|when, then| {
		when.method(POST).path("/chat");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"unit-tests\":{\"run\":false,\"reason\":\"looks harmless\"},\"strict-tests\":{\"run\":false,\"reason\":\"looks harmless\"},\"ios\":{\"run\":false,\"reason\":\"not apple code\"}}"
				}
			}]
		}));
	});

	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/main-learning.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
default = "run"
rigor = "balanced"

[ci.model]
provider = "openrouter"
name = "deepseek/deepseek-v4.1-flash"
api_key_env = "TEST_MAIN_LEARN_KEY"

[ci.run_everything]
branches = ["main"]

[ci.jobs.unit-tests]
packages = ["app"]

[ci.jobs.strict-tests]
rigor = "strict"
packages = ["app"]

[ci.jobs.ios]
default = "skip"
rigor = "strict"
packages = ["app"]
"#,
	);
	run_mc(repo.path(), &["ci", "auth", "init"]).unwrap();
	let chat_url = server.url("/chat");

	// 1. Leptoskit docs-only push to `main`:
	//    run-everything forces run=true, while would_run=false.
	//    Verify using the real `monochange/actions/ci` argument shape (`--prior-decision y`).
	let docs_decision: CiDecideReport = serde_json::from_str(
		&run_mc_with_env(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--commit",
				"main-docs-1",
				"--api-url",
				&chat_url,
				"--changed-files",
				"docs/guide.md",
				"--format",
				"json",
			],
			&[("TEST_MAIN_LEARN_KEY", Some("k"))],
		)
		.unwrap(),
	)
	.unwrap();
	let unit_docs = docs_decision
		.jobs
		.iter()
		.find(|job| job.job == "unit-tests")
		.unwrap();
	assert!(unit_docs.run);
	assert!(!unit_docs.would_run);

	// Exact commit match with would_run=false + failure MUST override `--prior-decision y`.
	let docs_verify = verify_record(
		repo.path(),
		&[
			"--job",
			"unit-tests",
			"--conclusion",
			"failure",
			"--branch",
			"main",
			"--commit",
			"main-docs-1",
			"--prior-decision",
			"y",
			"--changed-files",
			"docs/guide.md",
		],
	);
	assert_eq!(docs_verify.prior_decision, "n");
	assert_eq!(
		docs_verify.classification,
		CiVerificationClassification::FalseNegative
	);
	assert!(docs_verify.learned_rule_added.is_some());

	// Different commit with `--prior-decision y` MUST NOT use the fallback record from
	// `main-docs-1` to override the explicit prior.
	let other_commit_verify = verify_record(
		repo.path(),
		&[
			"--job",
			"unit-tests",
			"--conclusion",
			"failure",
			"--branch",
			"main",
			"--commit",
			"unrelated-commit-999",
			"--prior-decision",
			"y",
			"--changed-files",
			"docs/guide.md",
		],
	);
	assert_eq!(other_commit_verify.prior_decision, "y");
	assert_eq!(
		other_commit_verify.classification,
		CiVerificationClassification::TruePositive
	);
	assert!(other_commit_verify.learned_rule_added.is_none());

	// 2. Push to main touching `crates/app/src/lib.rs`:
	//    - `unit-tests` (D=run, configured=balanced, main floor=strict, G=true, M=skip):
	//      strict WOULD run it, balanced skips it -> would_run=false, run=true!
	//    - `strict-tests` (D=run, configured=strict, G=true, M=skip):
	//      would_run=true, run=true.
	//    - `ios` (D=skip, configured=strict, G=true, M=skip):
	//      would_run=false, run=true.
	let code_decision: CiDecideReport = serde_json::from_str(
		&run_mc_with_env(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--commit",
				"main-code-2",
				"--api-url",
				&chat_url,
				"--changed-files",
				"crates/app/src/lib.rs",
				"--format",
				"json",
			],
			&[("TEST_MAIN_LEARN_KEY", Some("k"))],
		)
		.unwrap(),
	)
	.unwrap();
	let unit_code = code_decision
		.jobs
		.iter()
		.find(|job| job.job == "unit-tests")
		.unwrap();
	let strict_code = code_decision
		.jobs
		.iter()
		.find(|job| job.job == "strict-tests")
		.unwrap();
	let ios_code = code_decision
		.jobs
		.iter()
		.find(|job| job.job == "ios")
		.unwrap();
	assert!(unit_code.run && !unit_code.would_run);
	assert!(strict_code.run && strict_code.would_run);
	assert!(ios_code.run && !ios_code.would_run);

	// Failure on `unit-tests` (strict would run, balanced would skip -> would_run=false)
	// MUST become a learned rule even with `--prior-decision y`.
	let unit_code_verify = verify_record(
		repo.path(),
		&[
			"--job",
			"unit-tests",
			"--conclusion",
			"failure",
			"--branch",
			"main",
			"--commit",
			"main-code-2",
			"--prior-decision",
			"y",
		],
	);
	assert_eq!(unit_code_verify.prior_decision, "n");
	assert_eq!(
		unit_code_verify.classification,
		CiVerificationClassification::FalseNegative
	);
	assert!(unit_code_verify.learned_rule_added.is_some());

	// Failure on `ios` (would_run=false) MUST be a FalseNegative and create a learned rule.
	let ios_verify = verify_record(
		repo.path(),
		&[
			"--job",
			"ios",
			"--conclusion",
			"failure",
			"--branch",
			"main",
			"--commit",
			"main-code-2",
			"--prior-decision",
			"y",
		],
	);
	assert_eq!(ios_verify.prior_decision, "n");
	assert_eq!(
		ios_verify.classification,
		CiVerificationClassification::FalseNegative
	);
	assert!(ios_verify.learned_rule_added.is_some());

	// Failure on `strict-tests` (would_run=true) MUST be a TruePositive with no new rule.
	let strict_verify = verify_record(
		repo.path(),
		&[
			"--job",
			"strict-tests",
			"--conclusion",
			"failure",
			"--branch",
			"main",
			"--commit",
			"main-code-2",
			"--prior-decision",
			"y",
		],
	);
	assert_eq!(strict_verify.prior_decision, "y");
	assert_eq!(
		strict_verify.classification,
		CiVerificationClassification::TruePositive
	);
	assert!(strict_verify.learned_rule_added.is_none());

	// 3. A subsequent PR touching `crates/app/src/lib.rs` now runs `ios` via the learned rule
	//    (rule 3), even though the model would have skipped it.
	let pr_decision: CiDecideReport = serde_json::from_str(
		&run_mc_with_env(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/follow-up",
				"--job",
				"ios",
				"--api-url",
				&chat_url,
				"--changed-files",
				"crates/app/src/lib.rs",
				"--format",
				"json",
			],
			&[("TEST_MAIN_LEARN_KEY", Some("k"))],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(pr_decision.jobs[0].run);
	assert!(pr_decision.jobs[0].would_run);
	assert!(!pr_decision.jobs[0].matched_learned_rules.is_empty());
	assert_eq!(model_skip_mock.calls(), 2);
}

#[test]
fn after_skips_on_main_is_per_job_and_never_sets_run_all() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/per-job-skips.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
model = "off"

[ci.run_everything]
branches = ["release/*"]
after_skips_on_main = 2

[ci.jobs.job-a]
packages = ["app"]

[ci.jobs.job-b]
paths = ["only-b/**"]
"#,
	);

	// Main push 1 (docs only): both jobs skip (counters: job-a=1, job-b=1).
	let push1: CiDecideReport = serde_json::from_str(
		&run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--changed-files",
				"docs/readme.md",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(push1.jobs.iter().all(|job| !job.run && !job.would_run));

	// Main push 2 (only-b/file.txt): job-a skips (counter=2), job-b runs (counter=0).
	let push2: CiDecideReport = serde_json::from_str(
		&run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"main",
				"--changed-files",
				"only-b/file.txt",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	let first_job = push2.jobs.iter().find(|job| job.job == "job-a").unwrap();
	let second_job = push2.jobs.iter().find(|job| job.job == "job-b").unwrap();
	assert!(!first_job.run && first_job.consecutive_skips_on_main == 2);
	assert!(second_job.run && second_job.consecutive_skips_on_main == 0);

	// Main push 3 (docs only): ONLY job-a hits after_skips_on_main=2 and runs
	// (with would_run=false); job-b stays skipped; `run-all` MUST stay `false`.
	let gh_out = run_mc(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"main",
			"--changed-files",
			"docs/readme.md",
			"--format",
			"github-outputs",
		],
	)
	.unwrap();
	assert!(
		gh_out.contains(r#"decisions={"job-a":true,"job-b":false}"#),
		"only job-a should run, got: {gh_out}"
	);
	assert!(
		gh_out.contains("run-all=false"),
		"per-job after_skips_on_main must not set run-all=true, got: {gh_out}"
	);

	// Verify ledger recorded `would_run = false` for the forced job-a run and reset its counter.
	run_mc(repo.path(), &["ci", "auth", "init"]).unwrap();
	let history: CiHistoryReport =
		serde_json::from_str(&run_mc(repo.path(), &["ci", "history", "--format", "json"]).unwrap())
			.unwrap();
	let last_a = history
		.decisions
		.iter()
		.rev()
		.find(|record| record.job == "job-a")
		.unwrap();
	let last_b = history
		.decisions
		.iter()
		.rev()
		.find(|record| record.job == "job-b")
		.unwrap();
	assert!(last_a.run && !last_a.would_run && last_a.consecutive_skips_on_main == 0);
	assert!(!last_b.run && !last_b.would_run && last_b.consecutive_skips_on_main == 1);
}

#[test]
fn would_run_drops_pedantic_pr_label_and_uses_configured_rigor_for_rule_six() {
	let repo = tempdir().unwrap();

	init_git_repo_with_origin(repo.path(), "https://github.com/acme/pedantic-label.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
rigor = "balanced"
model = "off"

[ci.jobs.app-tests]
packages = ["app"]
"#,
	);

	// PR with `ci:rigor:pedantic` touching an ignored docs file:
	// - `run` uses effective rigor (`pedantic`) -> rule 6 bypasses ignore -> G=true -> run=true
	// - `would_run` uses configured rigor (`balanced`) -> ignore applies -> G_cfg=false -> would_run=false
	let report: CiDecideReport = serde_json::from_str(
		&run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/docs",
				"--label",
				"ci:rigor:pedantic",
				"--changed-files",
				"docs/guide.md",
				"--format",
				"json",
			],
		)
		.unwrap(),
	)
	.unwrap();
	assert!(report.jobs[0].run);
	assert!(!report.jobs[0].would_run);
}

#[test]
fn escape_github_workflow_command_escapes_percent_cr_and_lf() {
	assert_eq!(
		decide::escape_github_workflow_command("100% failed\r\nline 2\nwith %0A literal"),
		"100%25 failed%0D%0Aline 2%0Awith %250A literal"
	);
}

#[test]
fn legacy_ledger_without_would_run_deserializes_with_would_run_equal_to_run() {
	let repo = tempdir().unwrap();
	let repo_id = "https://github.com/acme/legacy-ledger.git";

	init_git_repo_with_origin(repo.path(), repo_id);
	write_ci_workspace(repo.path(), "[ci.jobs.unit-tests]\npackages = [\"app\"]\n");
	run_mc(repo.path(), &["ci", "auth", "init"]).unwrap();

	let legacy_store_json = json!({
		"schema_version": 1,
		"repo_id": repo_id,
		"repo_hash": compute_repo_hash(repo_id),
		"consecutive_skips_on_main": {},
		"learned_rules": [],
		"decisions": [
			{
				"id": "dec-1",
				"repo_id": repo_id,
				"job": "unit-tests",
				"decision": "y",
				"run": true,
				"unconditional": true,
				"provider": "graph",
				"model": "workspace-graph",
				"reason": "legacy forced run",
				"unconditional_reasons": ["explicit `--unconditional` flag"],
				"matched_learned_rules": [],
				"affected_packages": [],
				"changed_files": ["docs/guide.md"],
				"branch": "main",
				"commit": "legacy-run-1",
				"consecutive_skips_on_main": 0,
				"duration_red_flag": false,
				"threshold_minutes": 10,
				"speed_suggestions": [],
				"timestamp": "2026-01-01T00:00:00Z"
			},
			{
				"id": "dec-2",
				"repo_id": repo_id,
				"job": "unit-tests",
				"decision": "n",
				"run": false,
				"unconditional": false,
				"provider": "graph",
				"model": "workspace-graph",
				"reason": "legacy skip",
				"unconditional_reasons": [],
				"matched_learned_rules": [],
				"affected_packages": [],
				"changed_files": ["docs/guide.md"],
				"branch": "feat/docs",
				"commit": "legacy-skip-2",
				"consecutive_skips_on_main": 0,
				"duration_red_flag": false,
				"threshold_minutes": 10,
				"speed_suggestions": [],
				"timestamp": "2026-01-01T00:01:00Z"
			}
		],
		"verifications": []
	});

	let memory_path = repo.path().join(".monochange/ci-memory.json");
	fs::create_dir_all(memory_path.parent().unwrap()).unwrap();
	fs::write(
		&memory_path,
		serde_json::to_string_pretty(&legacy_store_json).unwrap(),
	)
	.unwrap();

	let history_output = run_mc(repo.path(), &["ci", "history", "--format", "json"]).unwrap();
	let history: CiHistoryReport = serde_json::from_str(&history_output).unwrap();

	assert_eq!(history.decisions.len(), 2);
	assert!(history.decisions[0].run);
	assert!(history.decisions[0].would_run);
	assert!(!history.decisions[1].run);
	assert!(!history.decisions[1].would_run);

	// Verify against legacy records: run=true -> would_run=true (TruePositive on failure),
	// run=false -> would_run=false (FalseNegative on failure).
	let verified_run = verify_record(
		repo.path(),
		&[
			"--job",
			"unit-tests",
			"--conclusion",
			"failure",
			"--commit",
			"legacy-run-1",
		],
	);
	assert_eq!(
		verified_run.classification,
		CiVerificationClassification::TruePositive
	);

	let verified_skip = verify_record(
		repo.path(),
		&[
			"--job",
			"unit-tests",
			"--conclusion",
			"failure",
			"--commit",
			"legacy-skip-2",
		],
	);
	assert_eq!(
		verified_skip.classification,
		CiVerificationClassification::FalseNegative
	);
}

/// Spawn a one-shot raw HTTP/1.1 responder on localhost, returning its URL and
/// a handle that yields the lowercased request header map once handled.
fn spawn_raw_http_once(
	raw_response: Vec<u8>,
) -> (
	String,
	std::thread::JoinHandle<std::collections::BTreeMap<String, String>>,
) {
	use std::collections::BTreeMap;
	use std::io::Read;
	use std::io::Write;
	use std::net::TcpListener;

	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let addr = listener.local_addr().unwrap();
	let handle = std::thread::spawn(move || {
		let (mut stream, _) = listener.accept().unwrap();
		stream
			.set_read_timeout(Some(std::time::Duration::from_secs(5)))
			.unwrap();

		let mut received = Vec::new();
		let mut chunk = [0_u8; 4096];
		let mut header_end = None;
		let mut content_length = 0_usize;

		loop {
			let read = stream.read(&mut chunk).unwrap_or(0);
			if read == 0 {
				break;
			}
			if let Some(slice) = chunk.get(..read) {
				received.extend_from_slice(slice);
			}

			if header_end.is_none()
				&& let Some(pos) = received.windows(4).position(|window| window == b"\r\n\r\n")
			{
				header_end = Some(pos + 4);
				if let Some(head_bytes) = received.get(..pos) {
					let head_text = String::from_utf8_lossy(head_bytes);
					for line in head_text.lines().skip(1) {
						if let Some((name, value)) = line.split_once(':')
							&& name.trim().eq_ignore_ascii_case("content-length")
						{
							content_length = value.trim().parse::<usize>().unwrap_or(0);
						}
					}
				}
			}

			if let Some(end) = header_end
				&& received.len() >= end + content_length
			{
				break;
			}
		}

		let _ = stream.write_all(&raw_response);
		let _ = stream.flush();

		let mut headers = BTreeMap::new();
		if let Some(end) = header_end
			&& let Some(head_bytes) = received.get(..end)
		{
			let head_text = String::from_utf8_lossy(head_bytes);
			for line in head_text.lines().skip(1) {
				if let Some((name, value)) = line.split_once(':') {
					headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
				}
			}
		}

		headers
	});

	(format!("http://{addr}/v1/chat/completions"), handle)
}

/// Build a valid HTTP/1.1 response from status line and raw body bytes.
fn raw_http_response(status_line: &str, body: &[u8]) -> Vec<u8> {
	let mut response = format!(
		"HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
		body.len()
	)
	.into_bytes();
	response.extend_from_slice(body);
	response
}

#[test]
fn opencode_go_sends_unique_uuid_v4_session_header_and_other_providers_do_not() {
	let ok_chat = br#"{"choices":[{"message":{"content":"{\"api-tests\":{\"run\":true,\"reason\":\"ok\"}}"}}]}"#;
	let ok_jev = br#"{"api-tests":{"run":true,"reason":"ok"}}"#;
	let ok_decision =
		br#"{"model":"gpt-6-luna-decision","answers":{"api-tests":{"type":"noul","noul":0.9}}}"#;
	let prompt_jobs = [provider::PromptJob {
		id: "api-tests",
		default: monochange_config::CiDefault::Run,
		rigor: monochange_config::CiRigor::Balanced,
		graph_run: true,
		graph_reason: "affected",
	}];
	let changed_files = vec!["crates/app/src/lib.rs".to_string()];
	let affected = vec!["app".to_string()];
	let history = Vec::new();
	let prompt = provider::DecisionPrompt {
		jobs: &prompt_jobs,
		changed_files: &changed_files,
		affected_packages: &affected,
		recent_history: &history,
	};
	let runtime = tokio::runtime::Runtime::new().unwrap();

	// 1. opencode-go with explicit `--api-url` override sends a valid UUID v4 header.
	let (url_one, handle_one) = spawn_raw_http_once(raw_http_response("200 OK", ok_chat));
	let overrides_one = provider::ProviderOverrides {
		model: None,
		api_url: Some(&url_one),
		api_key: Some("test-opencode-key"),
		api_key_env: None,
		account_id: None,
		thresholds: None,
	};
	let outcome_one = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpencodeGo,
			&overrides_one,
			&prompt,
		))
		.unwrap();
	assert_eq!(outcome_one.model_used, "deepseek-v4.1-flash");
	let headers_one = handle_one.join().unwrap();
	assert_ne!(
		headers_one.get("user-agent").map(String::as_str),
		Some("monochange-ci/1.0"),
		"chat provider must not inherit opencode-go-decision User-Agent"
	);
	let session_one = headers_one
		.get("x-opencode-session")
		.expect("opencode-go must send x-opencode-session header");
	let parsed_one = uuid::Uuid::parse_str(session_one)
		.unwrap_or_else(|error| panic!("invalid UUID `{session_one}`: {error}"));
	assert_eq!(parsed_one.get_version(), Some(uuid::Version::Random));

	// 2. opencode-go with OPENCODE_GO_API_URL env override sends a DIFFERENT UUID v4.
	let (url_two, handle_two) = spawn_raw_http_once(raw_http_response("200 OK", ok_chat));
	let overrides_two = provider::ProviderOverrides {
		model: None,
		api_url: None,
		api_key: Some("test-opencode-key"),
		api_key_env: None,
		account_id: None,
		thresholds: None,
	};
	temp_env::with_var("OPENCODE_GO_API_URL", Some(&url_two), || {
		runtime
			.block_on(provider::query_external_decision_provider(
				CiDecisionProvider::OpencodeGo,
				&overrides_two,
				&prompt,
			))
			.unwrap();
	});
	let headers_two = handle_two.join().unwrap();
	let session_two = headers_two
		.get("x-opencode-session")
		.expect("opencode-go with env URL override must send x-opencode-session header");
	let parsed_two = uuid::Uuid::parse_str(session_two)
		.unwrap_or_else(|error| panic!("invalid UUID `{session_two}`: {error}"));
	assert_eq!(parsed_two.get_version(), Some(uuid::Version::Random));
	assert_ne!(
		parsed_one, parsed_two,
		"x-opencode-session must be a fresh random UUID v4 per invocation"
	);

	// 3. Every other external provider must NOT send `x-opencode-session`.
	let other_providers: &[(CiDecisionProvider, &[u8])] = &[
		(CiDecisionProvider::OpencodeGoDecision, ok_decision),
		(CiDecisionProvider::Openrouter, ok_chat),
		(CiDecisionProvider::Cloudflare, ok_chat),
		(CiDecisionProvider::OpenaiCompatible, ok_chat),
		(CiDecisionProvider::Jev, ok_jev),
	];

	for &(other_provider, body) in other_providers {
		let (url, handle) = spawn_raw_http_once(raw_http_response("200 OK", body));
		let overrides = provider::ProviderOverrides {
			model: None,
			api_url: Some(&url),
			api_key: Some("other-provider-key"),
			api_key_env: None,
			account_id: Some("acct-1"),
			thresholds: None,
		};
		runtime
			.block_on(provider::query_external_decision_provider(
				other_provider,
				&overrides,
				&prompt,
			))
			.unwrap();
		let headers = handle.join().unwrap();
		assert!(
			!headers.contains_key("x-opencode-session"),
			"provider `{}` must not send x-opencode-session, got headers: {headers:?}",
			other_provider.as_str()
		);

		if other_provider == CiDecisionProvider::OpencodeGoDecision {
			assert_eq!(
				headers.get("user-agent").map(String::as_str),
				Some("monochange-ci/1.0"),
				"opencode-go-decision must send User-Agent: monochange-ci/1.0"
			);
		} else {
			assert_ne!(
				headers.get("user-agent").map(String::as_str),
				Some("monochange-ci/1.0"),
				"provider `{}` must not send opencode-go-decision User-Agent",
				other_provider.as_str()
			);
		}
	}
}

#[test]
fn provider_non_2xx_error_excerpts_redact_keys_neutralize_commands_and_handle_edge_cases() {
	let runtime = tokio::runtime::Runtime::new().unwrap();
	let prompt_jobs = [provider::PromptJob {
		id: "api-tests",
		default: monochange_config::CiDefault::Run,
		rigor: monochange_config::CiRigor::Balanced,
		graph_run: true,
		graph_reason: "affected",
	}];
	let changed_files = vec!["crates/app/src/lib.rs".to_string()];
	let affected = vec!["app".to_string()];
	let history = Vec::new();
	let prompt = provider::DecisionPrompt {
		jobs: &prompt_jobs,
		changed_files: &changed_files,
		affected_packages: &affected,
		recent_history: &history,
	};

	// 1. 400 MissingSessionID body produces status + excerpt.
	let missing_session_body =
		br#"{"error":{"code":"MissingSessionID","message":"missing x-opencode-session header"}}"#;
	let (url, handle) =
		spawn_raw_http_once(raw_http_response("400 Bad Request", missing_session_body));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpencodeGo,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some("sk-normal-key"),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(
		err.starts_with("opencode-go returned HTTP 400 Bad Request: "),
		"got: {err}"
	);
	assert!(err.contains("MissingSessionID"), "got: {err}");
	assert!(
		!err.contains("Bearer"),
		"must not leak request headers: {err}"
	);

	// 2. 401 body echoing raw key (trimmed) and JSON-escaped key (with quotes & backslash).
	let tricky_key = r#"  sk-secret"quote\slash-9999  "#;
	let trimmed_key = r#"sk-secret"quote\slash-9999"#;
	let json_escaped = r#"sk-secret\"quote\\slash-9999"#;
	let echo_body =
		format!(r#"{{"error":"unauthorized raw={trimmed_key} escaped={json_escaped}"}}"#);
	let (url, handle) =
		spawn_raw_http_once(raw_http_response("401 Unauthorized", echo_body.as_bytes()));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::Openrouter,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some(tricky_key),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(err.contains("HTTP 401 Unauthorized"), "got: {err}");
	assert!(err.contains("[REDACTED]"), "got: {err}");
	assert!(!err.contains("sk-secret"), "key fragment leaked: {err}");
	assert!(!err.contains("9999"), "key suffix leaked: {err}");

	// 3. Key straddling the 300-char truncation cut must be redacted BEFORE truncation.
	let cut_key = "sk-straddle300-secret-token-xyz";
	let body_300 = format!("{} {cut_key} trailing text", "a".repeat(290));
	let (url, handle) =
		spawn_raw_http_once(raw_http_response("401 Unauthorized", body_300.as_bytes()));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpencodeGo,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some(cut_key),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(
		!err.contains("sk-straddle"),
		"key prefix leaked across 300-char cut: {err}"
	);
	assert!(
		!err.contains("xyz"),
		"key suffix leaked across 300-char cut: {err}"
	);
	assert!(
		err.ends_with('…'),
		"expected ellipsis on truncated excerpt: {err}"
	);

	// 4. Key straddling the 8 KiB read cap (preceded by whitespace so byte 8180 lands in
	//    the visible excerpt after collapsing!) must leave ZERO key bytes.
	let cap_token = "test-straddle-eight-kib-token-000000";
	let mut body_8k = vec![b' '; 8180];
	body_8k.extend_from_slice(cap_token.as_bytes());
	body_8k.extend_from_slice(b" tail beyond 8kib");
	let (url, handle) = spawn_raw_http_once(raw_http_response("401 Unauthorized", &body_8k));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpencodeGo,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some(cap_token),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(
		err.contains("[REDACTED]"),
		"expected redaction at 8 KiB cut: {err}"
	);
	assert!(
		!err.contains("test-straddle"),
		"key prefix leaked at 8 KiB cut: {err}"
	);
	assert!(
		!err.contains("eight-kib"),
		"partial key leaked at 8 KiB cut: {err}"
	);

	// 5. JEV provider's key is also redacted on non-2xx.
	let jev_key = "jev-secret-bearer-token-42";
	let jev_body = format!("denied for token {jev_key}");
	let (url, handle) =
		spawn_raw_http_once(raw_http_response("401 Unauthorized", jev_body.as_bytes()));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::Jev,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some(jev_key),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(err.contains("jev webhook returned HTTP 401"), "got: {err}");
	assert!(err.contains("[REDACTED]"), "got: {err}");
	assert!(!err.contains("jev-secret"), "jev key leaked: {err}");

	// 6. Multi-line body with control chars, Unicode line separators, `::error::` and `##[error]`.
	let hostile = "line1\r\n\t\x1b[31m::error::pwn\u{0085}:::warn::x\u{2028}##[error]legacy\u{2029}###[debug]more";
	let (url, handle) = spawn_raw_http_once(raw_http_response(
		"500 Internal Server Error",
		hostile.as_bytes(),
	));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpenaiCompatible,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: None,
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(
		!err.contains("::"),
		"workflow command `::` must be neutralized: {err}"
	);
	assert!(
		!err.contains("##["),
		"legacy workflow command `##[` must be neutralized: {err}"
	);
	assert!(
		!err.chars()
			.any(|ch| ch.is_control() || matches!(ch, '\u{0085}' | '\u{2028}' | '\u{2029}')),
		"excerpt must be a single control-char-free line: {err:?}"
	);

	// 7. Multi-byte UTF-8 truncation on a char boundary with ellipsis.
	let multibyte = "🚀é".repeat(200);
	let excerpt = provider::sanitize_error_body_excerpt(multibyte.as_bytes(), false, None).unwrap();
	assert!(
		excerpt.chars().count() <= 300,
		"chars: {}",
		excerpt.chars().count()
	);
	assert!(excerpt.ends_with('…'), "expected ellipsis: {excerpt}");

	// 8. Empty body gives status only (no trailing colon/excerpt).
	let (url, handle) = spawn_raw_http_once(raw_http_response("503 Service Unavailable", b""));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpencodeGo,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some("k"),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert_eq!(err, "opencode-go returned HTTP 503 Service Unavailable");

	// 9. Invalid UTF-8 bytes decode lossily without failing.
	let (url, handle) = spawn_raw_http_once(raw_http_response(
		"500 Internal Server Error",
		b"bad \xff\xfe bytes",
	));
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpenaiCompatible,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: None,
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert!(err.contains("bad ") && err.contains("bytes"), "got: {err}");

	// 10. Failed body read (connection closes mid-body) still gives the status error.
	let truncated_http =
		b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 500\r\nConnection: close\r\n\r\npartial"
			.to_vec();
	let (url, handle) = spawn_raw_http_once(truncated_http);
	let err = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::OpencodeGo,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&url),
				api_key: Some("k"),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap_err();
	let _ = handle.join().unwrap();
	assert_eq!(err, "opencode-go returned HTTP 502 Bad Gateway");

	// 11. End-to-end sink check: provider error excerpt reaches JSON/ledger reason,
	//     never enters $GITHUB_OUTPUT, and never reaches a subsequent model prompt.
	let server = MockServer::start();
	let bad_mock = server.mock(|when, then| {
		when.method(POST).path("/bad");
		then.status(400)
			.body(r#"{"error":{"code":"MissingSessionID","detail":"SENTINEL_ERR_EXCERPT"}}"#);
	});
	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/sink-check.git");
	write_ci_workspace(
		repo.path(),
		"[ci.model]\nprovider = \"opencode-go\"\napi_key_env = \"TEST_SINK_KEY\"\n\n[ci.jobs.unit-tests]\npackages = [\"app\"]\n",
	);
	let gh_out_file = repo.path().join("gh_out.txt");
	let gh_stdout = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/sink",
			"--api-url",
			&server.url("/bad"),
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"github-outputs",
		],
		&[
			("TEST_SINK_KEY", Some("secret-sink-key")),
			("GITHUB_OUTPUT", Some(gh_out_file.to_str().unwrap())),
		],
	)
	.unwrap();
	bad_mock.assert();
	let gh_written = fs::read_to_string(&gh_out_file).unwrap();
	assert!(!gh_stdout.contains("SENTINEL_ERR_EXCERPT"));
	assert!(!gh_written.contains("SENTINEL_ERR_EXCERPT"));
	assert!(!gh_written.contains("MissingSessionID"));

	// Ledger stores the sanitized excerpt in `decisions[0].reason`.
	let ledger_raw = fs::read_to_string(repo.path().join(".monochange/ci-memory.json")).unwrap();
	assert!(ledger_raw.contains("MissingSessionID"));
	assert!(!ledger_raw.contains("secret-sink-key"));

	// Second decide call sends `recent_history` to the model; capture the raw wire
	// request body and confirm the prior provider error text NEVER reaches the prompt.
	let ok_chat = br#"{"choices":[{"message":{"content":"{\"unit-tests\":{\"run\":true,\"reason\":\"ok\"}}"}}]}"#;
	let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
	let inspect_addr = listener.local_addr().unwrap();
	let inspect_url = format!("http://{inspect_addr}/inspect");
	let inspect_handle = std::thread::spawn(move || {
		use std::io::Read;
		use std::io::Write;
		let (mut stream, _) = listener.accept().unwrap();
		stream
			.set_read_timeout(Some(std::time::Duration::from_secs(5)))
			.unwrap();
		let mut received = Vec::new();
		let mut chunk = [0_u8; 4096];
		let mut header_end = None;
		let mut content_length = 0_usize;
		loop {
			let read = stream.read(&mut chunk).unwrap_or(0);
			if read == 0 {
				break;
			}
			if let Some(slice) = chunk.get(..read) {
				received.extend_from_slice(slice);
			}
			if header_end.is_none()
				&& let Some(pos) = received.windows(4).position(|window| window == b"\r\n\r\n")
			{
				header_end = Some(pos + 4);
				if let Some(head_bytes) = received.get(..pos) {
					for line in String::from_utf8_lossy(head_bytes).lines().skip(1) {
						if let Some((name, value)) = line.split_once(':')
							&& name.trim().eq_ignore_ascii_case("content-length")
						{
							content_length = value.trim().parse::<usize>().unwrap_or(0);
						}
					}
				}
			}
			if let Some(end) = header_end
				&& received.len() >= end + content_length
			{
				break;
			}
		}
		let _ = stream.write_all(&raw_http_response("200 OK", ok_chat));
		let _ = stream.flush();
		String::from_utf8_lossy(&received).into_owned()
	});

	let second_json = run_mc_with_env(
		repo.path(),
		&[
			"ci",
			"decide",
			"--branch",
			"feat/sink-2",
			"--api-url",
			&inspect_url,
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		],
		&[("TEST_SINK_KEY", Some("secret-sink-key"))],
	)
	.unwrap();
	let raw_wire_request = inspect_handle.join().unwrap();
	assert!(
		raw_wire_request.contains("unit-tests=y"),
		"expected recent_history in prompt: {raw_wire_request}"
	);
	assert!(
		!raw_wire_request.contains("SENTINEL_ERR_EXCERPT"),
		"prior error excerpt leaked into model prompt: {raw_wire_request}"
	);
	assert!(
		!raw_wire_request.contains("MissingSessionID"),
		"prior error code leaked into model prompt: {raw_wire_request}"
	);
	let second_report: CiDecideReport = serde_json::from_str(&second_json).unwrap();
	assert!(second_report.jobs[0].run);
}

/// Spawn a TCP server that accepts one connection and never sends a response
/// until the returned release sender is triggered (or dropped).
fn spawn_hanging_tcp_once() -> (
	String,
	std::sync::mpsc::Receiver<()>,
	std::sync::mpsc::Sender<()>,
	std::thread::JoinHandle<()>,
) {
	let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
	let addr = listener.local_addr().unwrap();
	let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
	let (release_tx, release_rx) = std::sync::mpsc::channel();

	let handle = std::thread::spawn(move || {
		let (_stream, _) = listener.accept().unwrap();
		let _ = accepted_tx.send(());
		let _ = release_rx.recv();
	});

	(
		format!("http://{addr}/v1/chat/completions"),
		accepted_rx,
		release_tx,
		handle,
	)
}

#[test]
fn provider_timeout_returns_error_and_falls_back_gracefully_with_60s_production_limit() {
	// Production whole-request timeout must be 60 s (connect timeout stays 5 s).
	assert_eq!(
		provider::REQUEST_TIMEOUT,
		std::time::Duration::from_secs(60)
	);

	let runtime = tokio::runtime::Runtime::new().unwrap();
	let short_timeout = std::time::Duration::from_millis(150);
	let prompt_jobs = [provider::PromptJob {
		id: "unit-tests",
		default: monochange_config::CiDefault::Run,
		rigor: monochange_config::CiRigor::Balanced,
		graph_run: true,
		graph_reason: "affected",
	}];
	let changed_files = vec!["crates/app/src/lib.rs".to_string()];
	let affected = vec!["app".to_string()];
	let history = Vec::new();
	let prompt = provider::DecisionPrompt {
		jobs: &prompt_jobs,
		changed_files: &changed_files,
		affected_packages: &affected,
		recent_history: &history,
	};

	// 1. Direct provider query against a TCP peer that accepts and never responds
	//    must fail quickly with a provider timeout error.
	let (hang_url, accepted_rx, release_tx, hang_handle) = spawn_hanging_tcp_once();
	let started = std::time::Instant::now();
	let err = runtime
		.block_on(provider::query_external_decision_provider_with_timeout(
			CiDecisionProvider::OpencodeGo,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&hang_url),
				api_key: Some("test-timeout-token"),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
			short_timeout,
		))
		.unwrap_err();
	let elapsed = started.elapsed();
	assert!(
		accepted_rx
			.recv_timeout(std::time::Duration::from_secs(2))
			.is_ok(),
		"hanging test server must have accepted the TCP connection"
	);
	assert!(
		release_tx.send(()).is_ok(),
		"hanging test server must still be holding the socket open when the client times out"
	);
	hang_handle.join().unwrap();

	assert!(
		elapsed >= std::time::Duration::from_millis(100),
		"provider returned before the short timeout elapsed ({elapsed:?}): {err}"
	);
	assert!(
		elapsed < std::time::Duration::from_secs(5),
		"timeout test waited too long: {elapsed:?}"
	);
	assert!(
		err.contains("opencode-go request failed"),
		"unexpected timeout error: {err}"
	);

	// 2. Through `ci decide`, the same hanging provider falls back gracefully with
	//    `M = none`: every default and rigor falls back to `G` (affected jobs run, unaffected skip).
	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/timeout-fallback.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
rigor = "balanced"

[ci.model]
provider = "opencode-go"
api_key_env = "TEST_TIMEOUT_API_KEY"

[ci.jobs.unit-tests]
packages = ["app"]

[ci.jobs.deploy-preview]
default = "skip"
packages = ["app"]

[ci.jobs.unrelated-skip]
default = "skip"
paths = ["other/**"]
"#,
	);

	let (decide_url, decide_accepted_rx, decide_release_tx, decide_handle) =
		spawn_hanging_tcp_once();
	let cli_matches = build_ci_subcommand()
		.try_get_matches_from([
			"ci",
			"decide",
			"--branch",
			"feat/timeout-fallback",
			"--api-url",
			&decide_url,
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		])
		.unwrap();
	let decide_matches = cli_matches.subcommand_matches("decide").unwrap();

	let decide_started = std::time::Instant::now();
	let decide_json = without_github_actions_context(
		&[("TEST_TIMEOUT_API_KEY", Some("test-timeout-token"))],
		|| {
			runtime
				.block_on(decide::decide_pipeline_with_timeout(
					repo.path(),
					decide_matches,
					None,
					Some(short_timeout),
				))
				.unwrap()
		},
	);
	let decide_elapsed = decide_started.elapsed();
	assert!(
		decide_accepted_rx
			.recv_timeout(std::time::Duration::from_secs(2))
			.is_ok(),
		"hanging decide test server must have accepted the TCP connection"
	);
	assert!(
		decide_release_tx.send(()).is_ok(),
		"hanging decide test server must still be holding the socket open when decide times out"
	);
	decide_handle.join().unwrap();

	assert!(
		decide_elapsed >= std::time::Duration::from_millis(100),
		"decide returned before the short timeout elapsed ({decide_elapsed:?})"
	);
	assert!(
		decide_elapsed < std::time::Duration::from_secs(5),
		"decide timeout fallback waited too long: {decide_elapsed:?}"
	);

	let report: CiDecideReport = serde_json::from_str(&decide_json).unwrap();
	let unit_tests = report
		.jobs
		.iter()
		.find(|job| job.job == "unit-tests")
		.unwrap();
	let deploy_preview = report
		.jobs
		.iter()
		.find(|job| job.job == "deploy-preview")
		.unwrap();
	let unrelated_skip = report
		.jobs
		.iter()
		.find(|job| job.job == "unrelated-skip")
		.unwrap();

	assert!(
		unit_tests.run,
		"default-run affected job must fall back to G=true on provider timeout"
	);
	assert_eq!(unit_tests.provider, "graph");
	assert!(
		unit_tests.reason.contains("model: none (provider failed:")
			&& unit_tests.reason.contains("opencode-go request failed"),
		"unexpected unit-tests reason: {}",
		unit_tests.reason
	);

	assert!(
		deploy_preview.run,
		"default-skip affected job must fall back to G=true on provider timeout"
	);
	assert_eq!(deploy_preview.provider, "graph");
	assert!(
		deploy_preview
			.reason
			.contains("model: none (provider failed:")
			&& deploy_preview.reason.contains("opencode-go request failed"),
		"unexpected deploy-preview reason: {}",
		deploy_preview.reason
	);

	assert!(
		!unrelated_skip.run,
		"default-skip unaffected job must stay skipped (G=false) on provider timeout"
	);
	assert_eq!(unrelated_skip.provider, "graph");
}

#[test]
fn missing_model_verdict_falls_back_to_graph_at_every_rigor_for_every_none_kind() {
	let runtime = tokio::runtime::Runtime::new().unwrap();
	let server = MockServer::start();

	let http_500 = server.mock(|when, then| {
		when.method(POST).path("/http-500");
		then.status(500).body("upstream error");
	});
	let unreadable = server.mock(|when, then| {
		when.method(POST).path("/unreadable");
		then.status(HTTP_OK).body("not valid json {{{");
	});
	let omitted = server.mock(|when, then| {
		when.method(POST).path("/omitted");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"other-job\":{\"run\":false,\"reason\":\"unrelated\"}}"
				}
			}]
		}));
	});

	let rigors = ["lenient", "balanced", "strict", "pedantic"];

	// Helper building a workspace with both default=run and default=skip jobs
	// (each having one affected job on `app` and one unaffected job on `other/**`).
	let write_case = |repo_path: &Path, rigor: &str, model_block: &str| {
		write_ci_workspace(
			repo_path,
			&format!(
				r#"
[ci]
rigor = "{rigor}"
{model_block}

[ci.jobs.run-affected]
default = "run"
packages = ["app"]

[ci.jobs.run-unaffected]
default = "run"
paths = ["other/**"]

[ci.jobs.skip-affected]
default = "skip"
packages = ["app"]

[ci.jobs.skip-unaffected]
default = "skip"
paths = ["other/**"]
"#
			),
		);
	};

	let assert_graph_fallback =
		|report: &CiDecideReport, label: &str, expected_reason_part: &str| {
			let by_id = |id: &str| {
				report
					.jobs
					.iter()
					.find(|job| job.job == id)
					.unwrap_or_else(|| panic!("{label}: missing job `{id}`"))
			};

			assert!(
				by_id("run-affected").run,
				"{label}: default=run affected must fall back to G=true"
			);
			assert!(
				!by_id("run-unaffected").run,
				"{label}: default=run unaffected must fall back to G=false"
			);
			assert!(
				by_id("skip-affected").run,
				"{label}: default=skip affected must fall back to G=true"
			);
			assert!(
				!by_id("skip-unaffected").run,
				"{label}: default=skip unaffected must fall back to G=false"
			);

			for job in &report.jobs {
				assert!(
					job.reason.contains(expected_reason_part),
					"{label}: job `{}` reason missing `{expected_reason_part}`: {}",
					job.job,
					job.reason
				);
			}
		};

	// 1. model = "off" across every rigor.
	for rigor in rigors {
		let repo = tempdir().unwrap();
		init_git_repo_with_origin(repo.path(), "https://github.com/acme/none-off.git");
		write_case(repo.path(), rigor, "model = \"off\"");
		let out = run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/test",
				"--changed-files",
				"crates/app/src/lib.rs",
				"--format",
				"json",
			],
		)
		.unwrap();
		let report: CiDecideReport = serde_json::from_str(&out).unwrap();
		assert_graph_fallback(
			&report,
			&format!("off/{rigor}"),
			r#"model: none (model = "off")"#,
		);
	}

	// 2. model = "account" (unimplemented) across every rigor.
	for rigor in rigors {
		let repo = tempdir().unwrap();
		init_git_repo_with_origin(repo.path(), "https://github.com/acme/none-account.git");
		write_case(repo.path(), rigor, "model = \"account\"");
		let out = run_mc(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/test",
				"--changed-files",
				"crates/app/src/lib.rs",
				"--format",
				"json",
			],
		)
		.unwrap();
		let report: CiDecideReport = serde_json::from_str(&out).unwrap();
		assert_graph_fallback(
			&report,
			&format!("account/{rigor}"),
			decide::ACCOUNT_MODEL_UNAVAILABLE_REASON,
		);
	}

	// 3. Provider HTTP failure (500), 4. Unreadable reply, 5. Omitted jobs,
	//    across lenient & balanced (the rigors that previously skipped default=skip).
	let provider_block =
		"[ci.model]\nprovider = \"openrouter\"\napi_key_env = \"TEST_NONE_FALLBACK_KEY\"";
	let provider_cases = [
		("http-500", server.url("/http-500"), "provider failed:"),
		("unreadable", server.url("/unreadable"), "provider failed:"),
		(
			"omitted",
			server.url("/omitted"),
			"model: none (provider response omitted this job)",
		),
	];

	for (kind, url, expected_reason) in &provider_cases {
		for rigor in ["lenient", "balanced"] {
			let repo = tempdir().unwrap();
			init_git_repo_with_origin(repo.path(), "https://github.com/acme/none-provider.git");
			write_case(repo.path(), rigor, provider_block);
			let out = run_mc_with_env(
				repo.path(),
				&[
					"ci",
					"decide",
					"--branch",
					"feat/test",
					"--api-url",
					url,
					"--changed-files",
					"crates/app/src/lib.rs",
					"--format",
					"json",
				],
				&[("TEST_NONE_FALLBACK_KEY", Some("test-none-key"))],
			)
			.unwrap();
			let report: CiDecideReport = serde_json::from_str(&out).unwrap();
			assert_graph_fallback(&report, &format!("{kind}/{rigor}"), expected_reason);
		}
	}

	assert_eq!(http_500.calls(), 2);
	assert_eq!(unreadable.calls(), 2);
	assert_eq!(omitted.calls(), 2);

	// 6. Provider timeout at lenient rigor.
	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/none-timeout.git");
	write_case(repo.path(), "lenient", provider_block);
	let (hang_url, accepted_rx, release_tx, hang_handle) = spawn_hanging_tcp_once();
	let cli_matches = build_ci_subcommand()
		.try_get_matches_from([
			"ci",
			"decide",
			"--branch",
			"feat/test",
			"--api-url",
			&hang_url,
			"--changed-files",
			"crates/app/src/lib.rs",
			"--format",
			"json",
		])
		.unwrap();
	let decide_matches = cli_matches.subcommand_matches("decide").unwrap();
	let timeout_out = without_github_actions_context(
		&[("TEST_NONE_FALLBACK_KEY", Some("test-none-key"))],
		|| {
			runtime
				.block_on(decide::decide_pipeline_with_timeout(
					repo.path(),
					decide_matches,
					None,
					Some(std::time::Duration::from_millis(150)),
				))
				.unwrap()
		},
	);
	assert!(
		accepted_rx
			.recv_timeout(std::time::Duration::from_secs(2))
			.is_ok()
	);
	assert!(release_tx.send(()).is_ok());
	hang_handle.join().unwrap();
	let timeout_report: CiDecideReport = serde_json::from_str(&timeout_out).unwrap();
	assert_graph_fallback(&timeout_report, "timeout/lenient", "provider failed:");
}

#[test]
fn strict_and_pedantic_overrule_model_skip_on_unowned_files_even_with_dependency_match() {
	let server = MockServer::start();
	let skip_all = server.mock(|when, then| {
		when.method(POST).path("/skip-all");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"run-job\":{\"run\":false,\"reason\":\"model says skip\"},\"skip-job\":{\"run\":false,\"reason\":\"model says skip\"}}"
				}
			}]
		}));
	});

	let repo = gatekeeper_fixture();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/unowned-overrule.git");

	let run_case = |rigor: &str, changed_files: &str| -> CiDecideReport {
		fs::write(
			repo.path().join("monochange.toml"),
			format!(
				r#"
[ci]
rigor = "{rigor}"

[ci.model]
provider = "openrouter"
api_key_env = "TEST_UNOWNED_OVERRULE_KEY"

[ci.jobs.run-job]
default = "run"
packages = ["leptoskit_windows"]

[ci.jobs.skip-job]
default = "skip"
packages = ["leptoskit_windows"]
"#
			),
		)
		.unwrap();

		let out = run_mc_with_env(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/unowned-check",
				"--api-url",
				&server.url("/skip-all"),
				"--changed-files",
				changed_files,
				"--format",
				"json",
			],
			&[("TEST_UNOWNED_OVERRULE_KEY", Some("test-key"))],
		)
		.unwrap();

		serde_json::from_str(&out).unwrap()
	};

	let job = |report: &CiDecideReport, id: &str| {
		report
			.jobs
			.iter()
			.find(|entry| entry.job == id)
			.unwrap()
			.clone()
	};

	// 1. Dependency-only change (`crates/ws_support/src/lib.rs`, dep of `leptoskit_windows`):
	//    - lenient & balanced: model veto skips both run-job and skip-job.
	//    - strict & pedantic: run-job overrules skip (default=run follows graph); skip-job keeps model veto.
	for rigor in ["lenient", "balanced"] {
		let report = run_case(rigor, "crates/ws_support/src/lib.rs");
		assert!(!job(&report, "run-job").run, "{rigor} dep-only run-job");
		assert!(!job(&report, "skip-job").run, "{rigor} dep-only skip-job");
	}
	for rigor in ["strict", "pedantic"] {
		let report = run_case(rigor, "crates/ws_support/src/lib.rs");
		let run_j = job(&report, "run-job");
		let skip_j = job(&report, "skip-job");
		assert!(run_j.run, "{rigor} dep-only run-job must overrule skip");
		assert!(
			run_j.reason.contains(&format!(
				r#"model skip overruled at {rigor} rigor: default = "run" follows graph verdict"#
			)),
			"unexpected reason: {}",
			run_j.reason
		);
		assert!(
			!skip_j.run,
			"{rigor} dep-only skip-job must keep model veto"
		);
	}

	// 2. Unowned-only change (`scripts/release.sh`):
	//    - lenient & balanced: model veto skips both.
	//    - strict & pedantic: model skip is overruled for BOTH default=run and default=skip.
	for rigor in ["lenient", "balanced"] {
		let report = run_case(rigor, "scripts/release.sh");
		assert!(!job(&report, "run-job").run, "{rigor} unowned run-job");
		assert!(!job(&report, "skip-job").run, "{rigor} unowned skip-job");
	}
	for rigor in ["strict", "pedantic"] {
		let report = run_case(rigor, "scripts/release.sh");
		for id in ["run-job", "skip-job"] {
			let entry = job(&report, id);
			assert!(entry.run, "{rigor} unowned {id} must overrule skip");
			assert!(
				entry.reason.contains(&format!(
					"model skip overruled at {rigor} rigor: unowned changed file `scripts/release.sh` cannot be vetoed"
				)),
				"unexpected reason for {id}: {}",
				entry.reason
			);
		}
	}

	// 3. BOTH a dependency change AND an unowned file at once:
	//    Graph reports `RootDependency` first, NOT `UnownedChange`, yet strict & pedantic
	//    must still overrule the model's skip for BOTH default=run and default=skip!
	for rigor in ["lenient", "balanced"] {
		let report = run_case(rigor, "crates/ws_support/src/lib.rs,scripts/release.sh");
		assert!(!job(&report, "run-job").run, "{rigor} both run-job");
		assert!(!job(&report, "skip-job").run, "{rigor} both skip-job");
	}
	for rigor in ["strict", "pedantic"] {
		let report = run_case(rigor, "crates/ws_support/src/lib.rs,scripts/release.sh");
		for id in ["run-job", "skip-job"] {
			let entry = job(&report, id);
			assert!(entry.run, "{rigor} both {id} must overrule skip");
			assert!(
				entry
					.reason
					.contains("a dependency of root `leptoskit_windows`"),
				"expected dependency reason first in graph part: {}",
				entry.reason
			);
			assert!(
				entry.reason.contains(&format!(
					"model skip overruled at {rigor} rigor: unowned changed file `scripts/release.sh` cannot be vetoed"
				)),
				"expected unowned-file overrule reason for {id}: {}",
				entry.reason
			);
		}
	}

	// 4. Multiple unowned files name only the first file plus `and N more` (bounded).
	let plural = run_case("strict", "scripts/a.sh,scripts/b.sh");
	let skip_plural = job(&plural, "skip-job");
	assert!(skip_plural.run);
	assert_eq!(
		skip_plural.reason,
		"default skip, rigor strict: model said skip (model says skip); model skip overruled at strict rigor: unowned changed files `scripts/a.sh` and 1 more cannot be vetoed; graph: run (unowned changed file `scripts/a.sh` runs every job)"
	);

	assert!(skip_all.calls() >= 13);
}

#[test]
fn skip_overrule_reason_bounds_unowned_file_list_for_one_two_and_fifty_files() {
	let server = MockServer::start();
	let skip_mock = server.mock(|when, then| {
		when.method(POST).path("/bounded-overrule");
		then.status(HTTP_OK).json_body(json!({
			"choices": [{
				"message": {
					"content": "{\"ios\":{\"run\":false,\"reason\":\"not ios\"}}"
				}
			}]
		}));
	});

	let repo = tempdir().unwrap();
	init_git_repo_with_origin(repo.path(), "https://github.com/acme/bounded-overrule.git");
	write_ci_workspace(
		repo.path(),
		r#"
[ci]
rigor = "strict"

[ci.model]
provider = "openrouter"
api_key_env = "TEST_BOUNDED_OVERRULE_KEY"

[ci.jobs.ios]
default = "skip"
packages = ["app"]
"#,
	);

	let decide_reason = |changed_files: &str| -> String {
		let out = run_mc_with_env(
			repo.path(),
			&[
				"ci",
				"decide",
				"--branch",
				"feat/bounded-overrule",
				"--api-url",
				&server.url("/bounded-overrule"),
				"--changed-files",
				changed_files,
				"--format",
				"json",
			],
			&[("TEST_BOUNDED_OVERRULE_KEY", Some("test-key"))],
		)
		.unwrap();
		let report: CiDecideReport = serde_json::from_str(&out).unwrap();
		assert!(report.jobs[0].run);
		report.jobs[0].reason.clone()
	};

	// 1 unowned file: singular wording, no `and N more`.
	assert_eq!(
		decide_reason("scripts/file-01.sh"),
		"default skip, rigor strict: model said skip (not ios); model skip overruled at strict rigor: unowned changed file `scripts/file-01.sh` cannot be vetoed; graph: run (unowned changed file `scripts/file-01.sh` runs every job)"
	);

	// 2 unowned files: plural wording, first file + `and 1 more`.
	assert_eq!(
		decide_reason("scripts/file-01.sh,scripts/file-02.sh"),
		"default skip, rigor strict: model said skip (not ios); model skip overruled at strict rigor: unowned changed files `scripts/file-01.sh` and 1 more cannot be vetoed; graph: run (unowned changed file `scripts/file-01.sh` runs every job)"
	);

	// 50 unowned files: plural wording, first file + `and 49 more` (remaining 49 omitted).
	let fifty_files = (1..=50)
		.map(|index| format!("scripts/file-{index:02}.sh"))
		.collect::<Vec<_>>()
		.join(",");
	let fifty_reason = decide_reason(&fifty_files);
	assert_eq!(
		fifty_reason,
		"default skip, rigor strict: model said skip (not ios); model skip overruled at strict rigor: unowned changed files `scripts/file-01.sh` and 49 more cannot be vetoed; graph: run (unowned changed file `scripts/file-01.sh` runs every job)"
	);
	assert!(!fifty_reason.contains("scripts/file-02.sh"));
	assert!(!fifty_reason.contains("scripts/file-50.sh"));
	assert_eq!(skip_mock.calls(), 3);
}

/// Spawn a one-shot raw HTTP/1.1 responder that captures and returns the exact request body bytes.
fn spawn_raw_http_body_capture_once(
	raw_response: Vec<u8>,
) -> (String, std::thread::JoinHandle<Vec<u8>>) {
	use std::io::Read;
	use std::io::Write;
	use std::net::TcpListener;

	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let addr = listener.local_addr().unwrap();
	let handle = std::thread::spawn(move || {
		let (mut stream, _) = listener.accept().unwrap();
		stream
			.set_read_timeout(Some(std::time::Duration::from_secs(5)))
			.unwrap();

		let mut received = Vec::new();
		let mut chunk = [0_u8; 4096];
		let mut header_end = None;
		let mut content_length = 0_usize;

		loop {
			let read = stream.read(&mut chunk).unwrap_or(0);
			if read == 0 {
				break;
			}
			if let Some(slice) = chunk.get(..read) {
				received.extend_from_slice(slice);
			}

			if header_end.is_none()
				&& let Some(pos) = received.windows(4).position(|window| window == b"\r\n\r\n")
			{
				header_end = Some(pos + 4);
				if let Some(head_bytes) = received.get(..pos) {
					let head_text = String::from_utf8_lossy(head_bytes);
					for line in head_text.lines().skip(1) {
						if let Some((name, value)) = line.split_once(':')
							&& name.trim().eq_ignore_ascii_case("content-length")
						{
							content_length = value.trim().parse::<usize>().unwrap_or(0);
						}
					}
				}
			}

			if let Some(end) = header_end
				&& received.len() >= end + content_length
			{
				break;
			}
		}

		let _ = stream.write_all(&raw_response);
		let _ = stream.flush();

		header_end
			.and_then(|end| received.get(end..end + content_length))
			.map(ToOwned::to_owned)
			.unwrap_or_default()
	});

	(format!("http://{addr}/v1/chat/completions"), handle)
}

#[test]
fn openrouter_request_body_adds_throughput_and_low_reasoning_while_other_presets_stay_unchanged() {
	let runtime = tokio::runtime::Runtime::new().unwrap();
	let ok_chat = br#"{"choices":[{"message":{"content":"{\"api-tests\":{\"run\":true,\"reason\":\"ok\"}}"}}]}"#;
	let ok_jev = br#"{"api-tests":{"run":true,"reason":"ok"}}"#;
	let prompt_jobs = [provider::PromptJob {
		id: "api-tests",
		default: monochange_config::CiDefault::Run,
		rigor: monochange_config::CiRigor::Balanced,
		graph_run: true,
		graph_reason: "affected",
	}];
	let changed_files = vec!["crates/app/src/lib.rs".to_string()];
	let affected = vec!["app".to_string()];
	let history = vec!["api-tests=y".to_string()];
	let prompt = provider::DecisionPrompt {
		jobs: &prompt_jobs,
		changed_files: &changed_files,
		affected_packages: &affected,
		recent_history: &history,
	};

	let expected_jobs = vec![json!({
		"job": "api-tests",
		"default": "run",
		"rigor": "balanced",
		"graph": "y",
		"reason": "affected",
	})];
	let expected_user_content = format!(
		"Jobs with graph verdicts: {expected_jobs:?}. Changed files: {changed_files:?}. Affected workspace packages: {affected:?}. Recent history: {history:?}."
	);

	// 1. OpenRouter wire body defaults to literal `deepseek/deepseek-v4.1-flash` and
	//    includes exact `provider` and `reasoning` objects.
	let (or_url, or_handle) =
		spawn_raw_http_body_capture_once(raw_http_response("200 OK", ok_chat));
	let or_outcome = runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::Openrouter,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&or_url),
				api_key: Some("test-openrouter-key"),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap();
	assert_eq!(or_outcome.model_used, "deepseek/deepseek-v4.1-flash");
	let or_wire_bytes = or_handle.join().unwrap();
	let expected_openrouter_body = json!({
		"model": "deepseek/deepseek-v4.1-flash",
		"temperature": 0.0,
		"messages": [
			{
				"role": "system",
				"content": CI_DECIDE_SYSTEM_PROMPT,
			},
			{
				"role": "user",
				"content": expected_user_content,
			},
		],
		"provider": {
			"sort": "throughput",
		},
		"reasoning": {
			"effort": "low",
		},
	});
	assert_eq!(
		String::from_utf8(or_wire_bytes).unwrap(),
		serde_json::to_string(&expected_openrouter_body).unwrap(),
		"openrouter wire body must match the exact expected payload"
	);

	// 2. Every other chat preset sends the exact unchanged base payload byte-for-byte.
	let other_chat_presets = [
		(CiDecisionProvider::OpencodeGo, "deepseek-v4.1-flash"),
		(
			CiDecisionProvider::Cloudflare,
			"@cf/meta/llama-3.3-70b-instruct-fp8-fast",
		),
		(CiDecisionProvider::OpenaiCompatible, "deepseek-v4.1-flash"),
	];

	for (preset_provider, model_name) in other_chat_presets {
		let (url, handle) = spawn_raw_http_body_capture_once(raw_http_response("200 OK", ok_chat));
		runtime
			.block_on(provider::query_external_decision_provider(
				preset_provider,
				&provider::ProviderOverrides {
					model: Some(model_name),
					api_url: Some(&url),
					api_key: Some("test-other-key"),
					api_key_env: None,
					account_id: Some("acct-1"),
					thresholds: None,
				},
				&prompt,
			))
			.unwrap();
		let wire_bytes = handle.join().unwrap();
		let expected_base = json!({
			"model": model_name,
			"temperature": 0.0,
			"messages": [
				{
					"role": "system",
					"content": CI_DECIDE_SYSTEM_PROMPT,
				},
				{
					"role": "user",
					"content": expected_user_content,
				},
			],
		});
		let wire_text = String::from_utf8(wire_bytes).unwrap();
		assert_eq!(
			wire_text,
			serde_json::to_string(&expected_base).unwrap(),
			"preset `{}` wire body must remain byte-for-byte unchanged",
			preset_provider.as_str()
		);
		let parsed: serde_json::Value = serde_json::from_str(&wire_text).unwrap();
		assert!(parsed.get("provider").is_none());
		assert!(parsed.get("reasoning").is_none());
	}

	// 3. JEV webhook preset sends its exact unchanged payload byte-for-byte.
	let (jev_url, jev_handle) =
		spawn_raw_http_body_capture_once(raw_http_response("200 OK", ok_jev));
	runtime
		.block_on(provider::query_external_decision_provider(
			CiDecisionProvider::Jev,
			&provider::ProviderOverrides {
				model: None,
				api_url: Some(&jev_url),
				api_key: Some("test-jev-key"),
				api_key_env: None,
				account_id: None,
				thresholds: None,
			},
			&prompt,
		))
		.unwrap();
	let jev_wire_bytes = jev_handle.join().unwrap();
	let expected_jev = json!({
		"jobs": expected_jobs,
		"changed_files": changed_files,
		"affected_packages": affected,
		"recent_history": history,
	});
	assert_eq!(
		String::from_utf8(jev_wire_bytes).unwrap(),
		serde_json::to_string(&expected_jev).unwrap(),
		"jev webhook wire body must remain byte-for-byte unchanged"
	);
}
