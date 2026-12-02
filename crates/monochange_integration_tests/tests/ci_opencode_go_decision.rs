//! End-to-end integration tests for `monochange ci decide` with the
//! `opencode-go-decision` (`OpenCode` Go System One) provider.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use httpmock::Method::POST;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

fn fixture_path(scenario: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/ci-opencode-go-decision")
		.join(scenario)
		.join("workspace")
}

fn setup_workspace(scenario: &str) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	copy_directory(&fixture_path(scenario), tempdir.path());
	git(tempdir.path(), &["init"]);
	git(
		tempdir.path(),
		&[
			"remote",
			"add",
			"origin",
			"https://github.com/acme/decision-fixture.git",
		],
	);
	tempdir
}

fn run_ci(root: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
	let mut cmd = Command::new(get_cargo_bin("monochange"));
	cmd.current_dir(root);
	cmd.env("NO_COLOR", "1");
	cmd.env("MONOCHANGE_NO_PROGRESS", "1");
	cmd.env_remove("RUST_LOG");
	cmd.env_remove("GITHUB_OUTPUT");
	cmd.env_remove("GITHUB_EVENT_NAME");
	cmd.env_remove("GITHUB_REF_NAME");
	cmd.env_remove("GITHUB_REF");
	cmd.env_remove("GITHUB_SHA");

	for name in [
		"OPENCODE_GO_API_KEY",
		"OPENCODE_API_KEY",
		"OPENCODE_GO_API_URL",
		"OPENCODE_GO_DECISION_API_URL",
		"OPENROUTER_API_KEY",
		"OPENROUTER_API_URL",
	] {
		cmd.env_remove(name);
	}

	for (key, value) in envs {
		cmd.env(key, value);
	}

	cmd.args(args);

	let output = cmd
		.output()
		.unwrap_or_else(|error| panic!("run monochange ci: {error}"));

	assert!(
		output.status.success(),
		"monochange ci failed\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);

	String::from_utf8_lossy(&output.stdout).to_string()
}

fn parse_json(stdout: &str) -> Value {
	serde_json::from_str(stdout)
		.unwrap_or_else(|error| panic!("invalid JSON stdout: {error}\n{stdout}"))
}

#[test]
fn decide_across_rigors_excludes_always_job_and_snapshots_json_and_text() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(POST)
			.path("/v1/systemone")
			.header("user-agent", "monochange-ci/1.0")
			.header("authorization", "Bearer test-opencode-go-key")
			.header_missing("x-opencode-session")
			.json_body_includes(
				json!({
					"model": "gpt-6-luna-decision",
					"questions": {
						"docs-check": {
							"type": "noul",
							"instructions": "Does this change affect what CI job `docs-check` builds or tests?",
						},
						"ios": {
							"type": "noul",
							"instructions": "Does this change affect what CI job `ios` builds or tests?",
						},
						"pedantic-audit": {
							"type": "noul",
							"instructions": "Does this change affect what CI job `pedantic-audit` builds or tests?",
						},
						"unit": {
							"type": "noul",
							"instructions": "Does this change affect what CI job `unit` builds or tests?",
						},
					}
				})
				.to_string(),
			)
			.is_true(|req| {
				let Ok(body) = serde_json::from_slice::<Value>(req.body_ref()) else {
					return false;
				};
				let Some(questions) = body.get("questions").and_then(Value::as_object) else {
					return false;
				};
				let Some(state) = body.get("state").and_then(Value::as_str) else {
					return false;
				};
				// Rule 2 `always` job `lint` must be excluded from both `questions` and `state`.
				!questions.contains_key("lint")
					&& questions.len() == 4
					&& !state.contains("- lint:")
			});
		then.status(200).json_body(json!({
			"model": "gpt-6-luna-decision",
			"answers": {
				"docs-check": { "type": "noul", "noul": 0.69 },
				"ios": { "type": "noul", "noul": 0.29 },
				"pedantic-audit": { "type": "noul", "noul": 0.05 },
				"unit": { "type": "noul", "noul": 0.50 },
				"extra-ignored": { "type": "noul", "noul": 0.99 },
			}
		}));
	});

	let workspace = setup_workspace("default-thresholds");
	let url = server.url("/v1/systemone");
	let envs = [
		("OPENCODE_GO_DECISION_API_URL", url.as_str()),
		("OPENCODE_GO_API_KEY", "test-opencode-go-key"),
	];

	let json_stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--event",
			"pull_request",
			"--branch",
			"feat/demo",
			"--format",
			"json",
		],
		&envs,
	);
	let report = parse_json(&json_stdout);

	assert_json_snapshot!("decide_across_rigors_json", report, {
		".repo_id" => "[repo_id]",
		".jobs[].id" => "[decision_id]",
		".jobs[].repo_id" => "[repo_id]",
		".jobs[].timestamp" => "[timestamp]",
	});

	let text_stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--event",
			"pull_request",
			"--branch",
			"feat/demo",
			"--format",
			"text",
		],
		&envs,
	);

	assert_snapshot!("decide_across_rigors_text", text_stdout);
	mock.assert_calls(2);
}

#[test]
fn custom_thresholds_override_flips_verdicts() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(POST)
			.path("/v1/systemone")
			.header("user-agent", "monochange-ci/1.0")
			.header_missing("x-opencode-session")
			.json_body_includes(json!({ "model": "gemini-decision-1" }).to_string());
		then.status(200).json_body(json!({
			"model": "gemini-decision-1",
			"answers": {
				// 0.55 runs at default balanced (0.50), but skips at custom balanced (0.65).
				"unit": { "type": "noul", "noul": 0.55 },
				// 0.35 runs at default strict (0.30), but skips at custom strict (0.45).
				"ios": { "type": "noul", "noul": 0.35 },
			}
		}));
	});

	let workspace = setup_workspace("custom-thresholds");
	let url = server.url("/v1/systemone");
	let stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--event",
			"pull_request",
			"--branch",
			"feat/custom-thresholds",
			"--format",
			"json",
		],
		&[
			("OPENCODE_GO_DECISION_API_URL", url.as_str()),
			("OPENCODE_GO_API_KEY", "test-custom-key"),
		],
	);
	let report = parse_json(&stdout);

	mock.assert_calls(1);
	assert_json_snapshot!("custom_thresholds_flip_json", report, {
		".repo_id" => "[repo_id]",
		".jobs[].id" => "[decision_id]",
		".jobs[].repo_id" => "[repo_id]",
		".jobs[].timestamp" => "[timestamp]",
	});
}

#[test]
fn invalid_noul_triggers_per_job_graph_fallback_without_failing_valid_siblings() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(POST).path("/v1/systemone");
		then.status(200).json_body(json!({
			"model": "gpt-6-luna-decision",
			"answers": {
				"docs-check": { "type": "noul", "noul": 0.10 },
				"unit": { "type": "noul", "noul": "not-a-number" },
				"ios": { "type": "noul", "noul": 1.50 },
				// `pedantic-audit` intentionally omitted.
			}
		}));
	});

	let workspace = setup_workspace("default-thresholds");
	let url = server.url("/v1/systemone");
	let stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--event",
			"pull_request",
			"--branch",
			"feat/invalid-noul",
			"--format",
			"json",
		],
		&[
			("OPENCODE_GO_DECISION_API_URL", url.as_str()),
			("OPENCODE_GO_API_KEY", "test-fallback-key"),
		],
	);
	let report = parse_json(&stdout);

	mock.assert_calls(1);
	assert_json_snapshot!("invalid_noul_graph_fallback_json", report, {
		".repo_id" => "[repo_id]",
		".jobs[].id" => "[decision_id]",
		".jobs[].repo_id" => "[repo_id]",
		".jobs[].timestamp" => "[timestamp]",
	});
}

#[test]
fn rule_one_computes_would_run_and_excludes_rule_two_and_rule_three_jobs() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(POST).path("/v1/systemone").is_true(|req| {
			let Ok(body) = serde_json::from_slice::<Value>(req.body_ref()) else {
				return false;
			};
			let Some(questions) = body.get("questions").and_then(Value::as_object) else {
				return false;
			};
			// Both Rule 2 (`lint`) and Rule 3 (`ios` via learned rule) must be excluded.
			!questions.contains_key("lint")
				&& !questions.contains_key("ios")
				&& questions.contains_key("docs-check")
				&& questions.contains_key("pedantic-audit")
				&& questions.contains_key("unit")
				&& questions.len() == 3
		});
		then.status(200).json_body(json!({
			"model": "gpt-6-luna-decision",
			"answers": {
				"docs-check": { "type": "noul", "noul": 0.80 },
				"pedantic-audit": { "type": "noul", "noul": 0.01 },
				"unit": { "type": "noul", "noul": 0.20 },
			}
		}));
	});

	let workspace = setup_workspace("default-thresholds");

	// Seed a Rule 3 learned rule for `ios` matching `crates/core/src/lib.rs`.
	let _ = run_ci(
		workspace.path(),
		&[
			"ci",
			"verify",
			"--job",
			"ios",
			"--conclusion",
			"failure",
			"--prior-decision",
			"n",
			"--changed-files",
			"crates/core/src/lib.rs",
			"--format",
			"json",
		],
		&[],
	);

	let url = server.url("/v1/systemone");
	let stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"Cargo.lock,crates/core/src/lib.rs",
			"--event",
			"push",
			"--branch",
			"main",
			"--format",
			"json",
		],
		&[
			("OPENCODE_GO_DECISION_API_URL", url.as_str()),
			("OPENCODE_GO_API_KEY", "test-rule1-key"),
		],
	);
	let report = parse_json(&stdout);

	mock.assert_calls(1);
	insta::with_settings!({
		filters => vec![(r"rule-\d+-\d+", "[learned_rule_id]")],
	}, {
		assert_json_snapshot!("rule_one_would_run_and_rule_three_excluded_json", report, {
			".repo_id" => "[repo_id]",
			".jobs[].id" => "[decision_id]",
			".jobs[].repo_id" => "[repo_id]",
			".jobs[].timestamp" => "[timestamp]",
			".jobs[].matched_learned_rules[]" => "[learned_rule_id]",
		});
	});
}

#[test]
fn strict_and_pedantic_unowned_file_overrules_low_noul_skip() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(POST).path("/v1/systemone");
		then.status(200).json_body(json!({
			"model": "gpt-6-luna-decision",
			"answers": {
				"docs-check": { "type": "noul", "noul": 0.0 },
				"ios": { "type": "noul", "noul": 0.0 },
				"pedantic-audit": { "type": "noul", "noul": 0.0 },
				"unit": { "type": "noul", "noul": 0.0 },
			}
		}));
	});

	let workspace = setup_workspace("default-thresholds");
	let url = server.url("/v1/systemone");
	let envs = [
		("OPENCODE_GO_DECISION_API_URL", url.as_str()),
		("OPENCODE_GO_API_KEY", "test-overrule-key"),
	];

	// 1. Unowned file outside ignore paths (`rustfmt.toml`): strict & pedantic overrule skip.
	let unowned_stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"rustfmt.toml",
			"--event",
			"pull_request",
			"--branch",
			"feat/unowned",
			"--format",
			"json",
		],
		&envs,
	);
	let unowned_report = parse_json(&unowned_stdout);

	assert_json_snapshot!("strict_and_pedantic_unowned_overrule_json", unowned_report, {
		".repo_id" => "[repo_id]",
		".jobs[].id" => "[decision_id]",
		".jobs[].repo_id" => "[repo_id]",
		".jobs[].timestamp" => "[timestamp]",
	});

	// 2. Ignored root file (`README.md`): only `pedantic` bypasses ignore paths and overrules skip.
	let readme_stdout = run_ci(
		workspace.path(),
		&[
			"ci",
			"decide",
			"--changed-files",
			"README.md",
			"--event",
			"pull_request",
			"--branch",
			"feat/readme",
			"--format",
			"json",
		],
		&envs,
	);
	let readme_report = parse_json(&readme_stdout);

	assert_json_snapshot!("pedantic_ignored_file_overrule_json", readme_report, {
		".repo_id" => "[repo_id]",
		".jobs[].id" => "[decision_id]",
		".jobs[].repo_id" => "[repo_id]",
		".jobs[].timestamp" => "[timestamp]",
	});

	mock.assert_calls(2);
}
