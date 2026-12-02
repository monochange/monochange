//! Unit tests for the `opencode-go-decision` (`OpenCode` Go System One) provider.

use std::collections::BTreeMap;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use monochange_config::CiDefault;
use monochange_config::CiModelThresholds;
use monochange_config::CiRigor;
use monochange_config::DEFAULT_DECISION_THRESHOLDS;
use serde_json::Value;
use serde_json::json;

use super::*;
use crate::ci::DEFAULT_OPENCODE_GO_DECISION_API_URL;
use crate::ci::DEFAULT_OPENCODE_GO_DECISION_MODEL;
use crate::ci::provider::query_external_decision_provider;
use crate::ci::provider::query_external_decision_provider_with_timeout;

/// Captured HTTP request line, lowercased headers, and raw body from a raw `TcpListener`.
struct CapturedHttpRequest {
	headers: BTreeMap<String, String>,
	body: Vec<u8>,
}

/// Format a minimal HTTP/1.1 response with an explicit `Content-Length`.
fn raw_http_response(status_line: &str, body: &[u8]) -> Vec<u8> {
	let mut response = format!(
		"HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
		body.len()
	)
	.into_bytes();
	response.extend_from_slice(body);
	response
}

/// Spawn a one-shot local HTTP server that captures headers + body and replies with `response`.
fn spawn_raw_http_capture(response: Vec<u8>) -> (String, thread::JoinHandle<CapturedHttpRequest>) {
	let listener = TcpListener::bind("127.0.0.1:0")
		.unwrap_or_else(|error| panic!("bind local listener: {error}"));
	let addr = listener
		.local_addr()
		.unwrap_or_else(|error| panic!("listener addr: {error}"));

	let handle = thread::spawn(move || {
		let (mut stream, _) = listener
			.accept()
			.unwrap_or_else(|error| panic!("accept request: {error}"));
		let mut reader = BufReader::new(
			stream
				.try_clone()
				.unwrap_or_else(|error| panic!("clone stream: {error}")),
		);
		let mut request_line = String::new();
		reader
			.read_line(&mut request_line)
			.unwrap_or_else(|error| panic!("read req line: {error}"));

		let mut headers = BTreeMap::new();
		let mut content_length = 0_usize;

		loop {
			let mut line = String::new();
			reader
				.read_line(&mut line)
				.unwrap_or_else(|error| panic!("read header line: {error}"));
			let trimmed = line.trim_end_matches(['\r', '\n']);

			if trimmed.is_empty() {
				break;
			}

			if let Some((name, value)) = trimmed.split_once(':') {
				let key = name.trim().to_ascii_lowercase();
				let val = value.trim().to_string();

				if key == "content-length" {
					content_length = val.parse().unwrap_or(0);
				}

				headers.insert(key, val);
			}
		}

		let mut body = vec![0_u8; content_length];
		reader
			.read_exact(&mut body)
			.unwrap_or_else(|error| panic!("read request body: {error}"));
		let _ = stream.write_all(&response);
		let _ = stream.flush();

		CapturedHttpRequest { headers, body }
	});

	(format!("http://{addr}/v1/systemone"), handle)
}

#[test]
fn build_decision_request_body_is_names_only_with_self_contained_questions() {
	let jobs = [
		PromptJob {
			id: "unit",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "changed files affect `core`, a dependency of root `app`",
		},
		PromptJob {
			id: "ios",
			default: CiDefault::Skip,
			rigor: CiRigor::Strict,
			graph_run: false,
			graph_reason: "changed files affect `core` but `ios` covers roots [ios_host] and paths [apple/**]",
		},
	];
	let changed_files = vec!["crates/core/src/lib.rs".to_string()];
	let affected_packages = vec!["core".to_string()];
	let recent_history = vec!["unit=y".to_string()];
	let prompt = DecisionPrompt {
		jobs: &jobs,
		changed_files: &changed_files,
		affected_packages: &affected_packages,
		recent_history: &recent_history,
	};

	let body = build_decision_request_body(DEFAULT_OPENCODE_GO_DECISION_MODEL, &prompt);

	assert_eq!(body["model"], json!("gpt-6-luna-decision"));

	let state = body["state"].as_str().expect("state string");
	assert_eq!(
		state,
		concat!(
			"Changed files: [\"crates/core/src/lib.rs\"]\n",
			"Affected workspace packages: [\"core\"]\n",
			"Recent history: [\"unit=y\"]\n",
			"Jobs with graph verdicts:\n",
			"- unit: graph=run (changed files affect `core`, a dependency of root `app`)\n",
			"- ios: graph=skip (changed files affect `core` but `ios` covers roots [ios_host] and paths [apple/**])"
		)
	);
	assert!(
		!state.contains("balanced") && !state.contains("strict"),
		"rigor must not appear in state: {state}"
	);

	assert_eq!(
		body["questions"],
		json!({
			"unit": {
				"type": "noul",
				"instructions": "Does this change affect what CI job `unit` builds or tests?",
			},
			"ios": {
				"type": "noul",
				"instructions": "Does this change affect what CI job `ios` builds or tests?",
			},
		})
	);
}

#[test]
fn evaluate_noul_verdict_handles_exact_ties_at_every_default_and_custom_thresholds() {
	// Exact ties at every built-in default must run; values just below must skip.
	let default_cases = [
		(CiRigor::Lenient, 0.70, 0.6999, "0.70"),
		(CiRigor::Balanced, 0.50, 0.4999, "0.50"),
		(CiRigor::Strict, 0.30, 0.2999, "0.30"),
		(CiRigor::Pedantic, 0.05, 0.0499, "0.05"),
	];

	for (rigor, tie, below, label) in default_cases {
		let tie_verdict = evaluate_noul_verdict(tie, rigor, DEFAULT_DECISION_THRESHOLDS)
			.expect("valid tie verdict");
		assert!(tie_verdict.run, "exact tie at {rigor} ({tie}) must run");
		assert_eq!(
			tie_verdict.reason,
			format!("noul={tie:.4} >= {rigor} threshold {label}")
		);

		let below_verdict = evaluate_noul_verdict(below, rigor, DEFAULT_DECISION_THRESHOLDS)
			.expect("valid below verdict");
		assert!(
			!below_verdict.run,
			"value below {rigor} ({below}) must skip"
		);
		assert_eq!(
			below_verdict.reason,
			format!("noul={below:.4} < {rigor} threshold {label}")
		);
	}

	// Custom thresholds and `-0.0` normalization.
	let custom = CiModelThresholds {
		lenient_bps: 8_000,
		balanced_bps: 6_000,
		strict_bps: 2_550,
		pedantic_bps: 0,
	};
	let neg_zero = evaluate_noul_verdict(-0.0, CiRigor::Pedantic, custom).expect("valid -0.0");
	assert!(neg_zero.run);
	assert_eq!(neg_zero.reason, "noul=0.0000 >= pedantic threshold 0.00");

	let custom_tie = evaluate_noul_verdict(0.255, CiRigor::Strict, custom).expect("valid 0.255");
	assert!(custom_tie.run);
	assert_eq!(custom_tie.reason, "noul=0.2550 >= strict threshold 0.255");

	// Non-finite and out-of-range probabilities return None.
	for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.0001, 1.0001] {
		assert!(
			evaluate_noul_verdict(invalid, CiRigor::Balanced, DEFAULT_DECISION_THRESHOLDS)
				.is_none(),
			"expected None for invalid noul `{invalid}`"
		);
	}
}

#[test]
fn parse_decision_response_omits_only_invalid_jobs_ignores_extras_and_rejects_malformed_top_level()
{
	let jobs = [
		PromptJob {
			id: "valid-run",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: false,
			graph_reason: "skip",
		},
		PromptJob {
			id: "missing-job",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "run",
		},
		PromptJob {
			id: "non-object",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "run",
		},
		PromptJob {
			id: "wrong-type",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "run",
		},
		PromptJob {
			id: "string-noul",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "run",
		},
		PromptJob {
			id: "negative-noul",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "run",
		},
		PromptJob {
			id: "above-one-noul",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "run",
		},
	];

	let payload = json!({
		"model": "gpt-6-luna-decision",
		"answers": {
			"valid-run": { "type": "noul", "noul": 0.50 },
			"non-object": 0.9,
			"wrong-type": { "type": "binary", "noul": 0.9 },
			"string-noul": { "type": "noul", "noul": "NaN" },
			"negative-noul": { "type": "noul", "noul": -0.05 },
			"above-one-noul": { "type": "noul", "noul": 1.05 },
			"extra-unknown-job": { "type": "noul", "noul": 0.95 },
		}
	})
	.to_string();

	let decisions = parse_decision_response(&payload, &jobs, DEFAULT_DECISION_THRESHOLDS)
		.unwrap_or_else(|error| panic!("valid payload: {error}"));

	assert_eq!(decisions.len(), 1);
	assert_eq!(
		decisions.get("valid-run"),
		Some(&ProviderDecision {
			run: true,
			reason: "noul=0.5000 >= balanced threshold 0.50".to_string(),
		})
	);
	assert!(!decisions.contains_key("extra-unknown-job"));

	// Malformed top-level payloads fail the provider phase.
	for (bad_payload, expected_fragment) in [
		("not json", "invalid JSON response"),
		("[]", "was not a JSON object"),
		(
			r#"{"model":"gpt-6-luna-decision"}"#,
			"did not include an `answers` object",
		),
		(r#"{"answers":[]}"#, "did not include an `answers` object"),
	] {
		let err =
			parse_decision_response(bad_payload, &jobs, DEFAULT_DECISION_THRESHOLDS).unwrap_err();
		assert!(
			err.contains(expected_fragment),
			"expected `{expected_fragment}` for `{bad_payload}`, got: {err}"
		);
	}
}

#[test]
fn decision_endpoint_resolution_uses_dedicated_url_env_and_opencode_go_api_key_only() {
	temp_env::with_vars(
		[
			("OPENCODE_GO_DECISION_API_URL", None),
			("OPENCODE_GO_API_URL", Some("https://chat.example.test/v1")),
			("OPENCODE_GO_API_KEY", None),
			("OPENCODE_API_KEY", Some("should-not-be-used")),
		],
		|| {
			let with_key = ProviderOverrides {
				api_key: Some("go-key"),
				..ProviderOverrides::default()
			};
			let resolved =
				resolve_chat_endpoint(CiDecisionProvider::OpencodeGoDecision, &with_key).unwrap();
			assert_eq!(resolved.url, DEFAULT_OPENCODE_GO_DECISION_API_URL);
			assert_eq!(
				resolved.url,
				"https://opencode.ai/inference/go/systemone/v1/systemone"
			);
			assert_eq!(resolved.default_model, DEFAULT_OPENCODE_GO_DECISION_MODEL);
			assert_eq!(resolved.default_model, "gpt-6-luna-decision");

			// `OPENCODE_API_KEY` must NOT be used as a fallback without explicit `api_key_env`.
			let missing_key = resolve_chat_endpoint(
				CiDecisionProvider::OpencodeGoDecision,
				&ProviderOverrides::default(),
			)
			.unwrap_err();
			assert!(
				missing_key.contains("missing OPENCODE_GO_API_KEY or --api-key"),
				"got: {missing_key}"
			);

			// Explicit `[ci.model].api_key_env` can still opt into `OPENCODE_API_KEY`.
			let explicit_env = ProviderOverrides {
				api_key_env: Some("OPENCODE_API_KEY"),
				..ProviderOverrides::default()
			};
			let with_explicit_env =
				resolve_chat_endpoint(CiDecisionProvider::OpencodeGoDecision, &explicit_env)
					.unwrap();
			assert_eq!(with_explicit_env.api_key, "should-not-be-used");
		},
	);

	// `OPENCODE_GO_DECISION_API_URL` and `OPENCODE_GO_API_KEY` resolve cleanly.
	temp_env::with_vars(
		[
			(
				"OPENCODE_GO_DECISION_API_URL",
				Some("http://127.0.0.1:9999/v1/systemone"),
			),
			("OPENCODE_GO_API_KEY", Some("env-go-key")),
		],
		|| {
			let resolved = resolve_chat_endpoint(
				CiDecisionProvider::OpencodeGoDecision,
				&ProviderOverrides::default(),
			)
			.unwrap();
			assert_eq!(resolved.url, "http://127.0.0.1:9999/v1/systemone");
			assert_eq!(resolved.api_key, "env-go-key");
		},
	);
}

#[test]
fn decision_http_request_sets_user_agent_omits_session_header_redacts_errors_and_handles_timeout() {
	let runtime = tokio::runtime::Runtime::new().unwrap();
	let jobs = [
		PromptJob {
			id: "unit",
			default: CiDefault::Run,
			rigor: CiRigor::Balanced,
			graph_run: true,
			graph_reason: "affected",
		},
		PromptJob {
			id: "ios",
			default: CiDefault::Skip,
			rigor: CiRigor::Strict,
			graph_run: false,
			graph_reason: "not affected",
		},
	];
	let changed_files = vec!["crates/core/src/lib.rs".to_string()];
	let affected = vec!["core".to_string()];
	let history = Vec::new();
	let prompt = DecisionPrompt {
		jobs: &jobs,
		changed_files: &changed_files,
		affected_packages: &affected,
		recent_history: &history,
	};

	// 1. Success path: verify exact headers (`User-Agent: monochange-ci/1.0`, no `x-opencode-session`,
	//    `Authorization: Bearer ...`, `Content-Type: application/json`) and request JSON body.
	let ok_body = json!({
		"model": "gpt-6-luna-decision",
		"answers": {
			"unit": { "type": "noul", "noul": 0.92 },
			"ios": { "type": "noul", "noul": 0.25 },
		}
	})
	.to_string();
	let (url, handle) = spawn_raw_http_capture(raw_http_response("200 OK", ok_body.as_bytes()));
	let overrides = ProviderOverrides {
		api_url: Some(&url),
		api_key: Some("test-decision-key"),
		..ProviderOverrides::default()
	};
	let outcome = runtime
		.block_on(query_external_decision_provider(
			CiDecisionProvider::OpencodeGoDecision,
			&overrides,
			&prompt,
		))
		.unwrap_or_else(|error| panic!("successful decision request: {error}"));
	let captured = handle
		.join()
		.unwrap_or_else(|error| panic!("join capture: {error:?}"));

	assert_eq!(outcome.provider_used, "opencode-go-decision");
	assert_eq!(outcome.model_used, "gpt-6-luna-decision");
	let unit_decision = outcome.decisions.get("unit").expect("unit decision");
	assert!(unit_decision.run);
	assert_eq!(
		unit_decision.reason,
		"noul=0.9200 >= balanced threshold 0.50"
	);
	let ios_decision = outcome.decisions.get("ios").expect("ios decision");
	assert!(!ios_decision.run);
	assert_eq!(ios_decision.reason, "noul=0.2500 < strict threshold 0.30");

	assert_eq!(
		captured.headers.get("user-agent").map(String::as_str),
		Some("monochange-ci/1.0")
	);
	assert_eq!(
		captured.headers.get("authorization").map(String::as_str),
		Some("Bearer test-decision-key")
	);
	assert_eq!(
		captured.headers.get("content-type").map(String::as_str),
		Some("application/json")
	);
	assert!(
		!captured.headers.contains_key("x-opencode-session"),
		"opencode-go-decision must not send x-opencode-session, got: {:?}",
		captured.headers
	);

	let sent_json: Value = serde_json::from_slice(&captured.body)
		.unwrap_or_else(|error| panic!("valid JSON body: {error}"));
	assert_eq!(sent_json["model"], json!("gpt-6-luna-decision"));
	assert!(sent_json["questions"]["unit"]["instructions"].is_string());
	assert!(sent_json["questions"]["ios"]["instructions"].is_string());

	// 2. Non-2xx response redacts the API key and neutralizes workflow commands.
	let fake_token = "test-decision-token-0000";
	let err_body = format!(r#"{{"error":"::error::invalid key {fake_token}\nretry"}}"#);
	let (err_url, err_handle) =
		spawn_raw_http_capture(raw_http_response("401 Unauthorized", err_body.as_bytes()));
	let err = runtime
		.block_on(query_external_decision_provider(
			CiDecisionProvider::OpencodeGoDecision,
			&ProviderOverrides {
				api_url: Some(&err_url),
				api_key: Some(fake_token),
				..ProviderOverrides::default()
			},
			&prompt,
		))
		.unwrap_err();
	let _ = err_handle
		.join()
		.unwrap_or_else(|error| panic!("join err server: {error:?}"));
	assert!(
		err.starts_with("opencode-go-decision returned HTTP 401 Unauthorized: "),
		"got: {err}"
	);
	assert!(!err.contains(fake_token), "key leaked in error: {err}");
	assert!(err.contains("[REDACTED]"), "missing redaction in: {err}");
	assert!(
		!err.contains("::"),
		"workflow command not neutralized: {err}"
	);

	// 3. Timeout returns a provider request error so the gate falls back to the graph.
	let slow_listener = TcpListener::bind("127.0.0.1:0")
		.unwrap_or_else(|error| panic!("bind slow listener: {error}"));
	let slow_addr = slow_listener
		.local_addr()
		.unwrap_or_else(|error| panic!("slow addr: {error}"));
	let slow_handle = thread::spawn(move || {
		if let Ok((_stream, _)) = slow_listener.accept() {
			thread::sleep(Duration::from_millis(250));
		}
	});
	let slow_url = format!("http://{slow_addr}/v1/systemone");
	let timeout_err = runtime
		.block_on(query_external_decision_provider_with_timeout(
			CiDecisionProvider::OpencodeGoDecision,
			&ProviderOverrides {
				api_url: Some(&slow_url),
				api_key: Some("test-key"),
				..ProviderOverrides::default()
			},
			&prompt,
			Duration::from_millis(50),
		))
		.unwrap_err();
	let _ = slow_handle.join();
	assert!(
		timeout_err.contains("opencode-go-decision request failed"),
		"expected timeout error, got: {timeout_err}"
	);
}
