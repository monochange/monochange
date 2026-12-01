//! Unit tests for the AI model proxy, SSRF guard, and decision reply parser.

#![allow(clippy::disallowed_methods)]

use std::collections::HashSet;
use std::net::IpAddr;
use std::net::SocketAddr;

use httpmock::Method::POST;
use httpmock::MockServer;
use monochange_shared::ModelProvider;
use rstest::rstest;
use zeroize::Zeroizing;

use super::JobDecision;
use super::ModelProxyError;
use super::ModelProxyOverrides;
use super::OLLAMA_CHAT_URL;
use super::OPENCODE_GO_CHAT_URL;
use super::OPENROUTER_CHAT_URL;
use super::ProxyMessage;
use super::is_forbidden_ip;
use super::key_hint;
use super::parse_chat_completion_decisions;
use super::parse_decisions_content;
use super::probe_model_key;
use super::request_ci_decisions;
use super::validate_openai_compatible_base_url;
use super::validate_resolved_addrs;

#[test]
fn preset_urls_match_expected_endpoints() {
	assert_eq!(
		OPENROUTER_CHAT_URL,
		"https://openrouter.ai/api/v1/chat/completions"
	);
	assert_eq!(
		OPENCODE_GO_CHAT_URL,
		"https://opencode.ai/inference/go/openai/v1/chat/completions"
	);
	assert_eq!(OLLAMA_CHAT_URL, "https://ollama.com/v1/chat/completions");
}

#[test]
fn key_hint_extracts_trailing_four_characters() {
	assert_eq!(key_hint("sk-or-v1-abcdef1234"), "1234");
	assert_eq!(key_hint("  sk-9999  "), "9999");
	assert_eq!(key_hint("ab"), "ab");
}

#[rstest]
#[case::loopback_v4("127.0.0.1", true)]
#[case::loopback_v4_alt("127.255.255.254", true)]
#[case::unspecified_v4("0.0.0.0", true)]
#[case::this_net_v4("0.1.2.3", true)]
#[case::rfc1918_10("10.0.0.1", true)]
#[case::rfc1918_172("172.16.0.1", true)]
#[case::rfc1918_192("192.168.1.10", true)]
#[case::cgnat("100.64.0.1", true)]
#[case::alibaba_metadata("100.100.100.200", true)]
#[case::aws_gcp_metadata("169.254.169.254", true)]
#[case::azure_wireserver("168.63.129.16", true)]
#[case::link_local_v4("169.254.0.1", true)]
#[case::multicast_v4("224.0.0.1", true)]
#[case::broadcast_v4("255.255.255.255", true)]
#[case::reserved_v4("240.0.0.1", true)]
#[case::doc_v4("192.0.2.1", true)]
#[case::benchmark_v4("198.18.0.1", true)]
#[case::public_v4("93.184.216.34", false)]
#[case::cloudflare_v4("1.1.1.1", false)]
#[case::loopback_v6("::1", true)]
#[case::unspecified_v6("::", true)]
#[case::ula_v6("fc00::1", true)]
#[case::aws_metadata_v6("fd00:ec2::254", true)]
#[case::link_local_v6("fe80::1", true)]
#[case::multicast_v6("ff02::1", true)]
#[case::mapped_loopback("::ffff:127.0.0.1", true)]
#[case::mapped_metadata("::ffff:169.254.169.254", true)]
#[case::mapped_azure_wireserver("::ffff:168.63.129.16", true)]
#[case::mapped_public("::ffff:93.184.216.34", false)]
#[case::nat64_loopback("64:ff9b::7f00:1", true)]
#[case::doc_v6("2001:db8::1", true)]
#[case::teredo_v6("2001::1", true)]
#[case::six_to_four("2002:7f00:0001::1", true)]
#[case::public_v6("2606:2800:220:1:248:1893:25c8:1946", false)]
fn ssrf_ip_classification(#[case] raw: &str, #[case] forbidden: bool) {
	let ip: IpAddr = raw.parse().unwrap();
	assert_eq!(is_forbidden_ip(ip), forbidden, "ip={raw}");
}

#[rstest]
#[case::empty("")]
#[case::not_a_url("not a url")]
#[case::http_scheme("http://api.example.com/v1")]
#[case::ftp_scheme("ftp://api.example.com/v1")]
#[case::userinfo("https://user:pass@api.example.com/v1")]
#[case::query("https://api.example.com/v1?key=1")]
#[case::fragment("https://api.example.com/v1#section")]
#[case::localhost("https://localhost/v1")]
#[case::sub_localhost("https://api.localhost/v1")]
#[case::gcp_metadata_host("https://metadata.google.internal/computeMetadata/v1")]
#[case::loopback_ip("https://127.0.0.1/v1")]
#[case::loopback_v6("https://[::1]/v1")]
#[case::private_ip("https://10.0.0.5/v1")]
#[case::metadata_ip("https://169.254.169.254/latest/meta-data")]
#[case::azure_wireserver_ip("https://168.63.129.16/machine")]
#[case::ula_v6("https://[fd00:ec2::254]/latest")]
#[case::mapped_v6("https://[::ffff:127.0.0.1]/v1")]
fn ssrf_guard_rejects_disallowed_base_urls(#[case] url: &str) {
	assert!(
		validate_openai_compatible_base_url(url).is_err(),
		"expected rejection for {url}"
	);
}

#[rstest]
#[case("https://api.example.com/v1")]
#[case("https://api.example.com:8443/v1/")]
#[case("https://93.184.216.34/v1")]
#[case("https://[2606:2800:220:1:248:1893:25c8:1946]/v1")]
fn ssrf_guard_accepts_public_https_base_urls(#[case] url: &str) {
	assert!(
		validate_openai_compatible_base_url(url).is_ok(),
		"expected acceptance for {url}"
	);
}

#[test]
fn ssrf_guard_rejects_private_or_empty_resolved_dns_addresses() {
	assert!(matches!(
		validate_resolved_addrs(&[]),
		Err(ModelProxyError::DnsResolution)
	));

	let private: SocketAddr = "10.0.0.1:443".parse().unwrap();
	let metadata: SocketAddr = "169.254.169.254:443".parse().unwrap();
	let azure: SocketAddr = "168.63.129.16:443".parse().unwrap();
	let public: SocketAddr = "93.184.216.34:443".parse().unwrap();

	assert!(matches!(
		validate_resolved_addrs(&[private]),
		Err(ModelProxyError::DisallowedIp)
	));
	assert!(matches!(
		validate_resolved_addrs(&[public, metadata]),
		Err(ModelProxyError::DisallowedIp)
	));
	assert!(matches!(
		validate_resolved_addrs(&[public, azure]),
		Err(ModelProxyError::DisallowedIp)
	));
	assert!(validate_resolved_addrs(&[public]).is_ok());
}

#[test]
fn reply_parsing_handles_well_formed_extra_missing_fenced_and_malformed_payloads() {
	let allowed = HashSet::from(["lint", "ios"]);

	// Well-formed with an extra key that must be ignored.
	let parsed = parse_decisions_content(
		r#"{"lint":{"run":false,"reason":"docs only"},"ios":{"run":true,"reason":"swift changed"},"extra":{"run":true,"reason":"ignore me"}}"#,
		&allowed,
	)
	.unwrap();
	assert_eq!(parsed.len(), 2);
	assert_eq!(
		parsed["lint"],
		JobDecision {
			run: false,
			reason: "docs only".to_owned(),
		}
	);
	assert_eq!(
		parsed["ios"],
		JobDecision {
			run: true,
			reason: "swift changed".to_owned(),
		}
	);
	assert!(!parsed.contains_key("extra"));

	// Missing job id is omitted rather than failing.
	let partial = parse_decisions_content(
		"```json\n{\"ios\":{\"run\":true,\"reason\":\"ios files modified\"}}\n```",
		&allowed,
	)
	.unwrap();
	assert_eq!(partial.len(), 1);
	assert!(partial.contains_key("ios"));
	assert!(!partial.contains_key("lint"));

	// Non-JSON rejected.
	assert!(matches!(
		parse_decisions_content("not json at all", &allowed),
		Err(ModelProxyError::InvalidResponse)
	));

	// Non-object JSON rejected.
	assert!(matches!(
		parse_decisions_content("[1, 2, 3]", &allowed),
		Err(ModelProxyError::InvalidResponse)
	));

	// Malformed job entries rejected.
	for malformed in [
		r#"{"ios":{"run":"yes","reason":"string bool"}}"#,
		r#"{"ios":{"reason":"missing run"}}"#,
		r#"{"ios":{"run":true}}"#,
		r#"{"ios":{"run":true,"reason":123}}"#,
		r#"{"ios":"not-an-object"}"#,
	] {
		assert!(
			matches!(
				parse_decisions_content(malformed, &allowed),
				Err(ModelProxyError::InvalidResponse)
			),
			"expected malformed rejection for {malformed}"
		);
	}

	// Missing choices envelope rejected.
	assert!(matches!(
		parse_chat_completion_decisions(br#"{"choices":[]}"#, &allowed),
		Err(ModelProxyError::InvalidResponse)
	));
}

#[tokio::test]
async fn proxy_never_follows_redirects_and_never_echoes_upstream_body_or_key() {
	let redirect_target = MockServer::start_async().await;
	let target_mock = redirect_target
		.mock_async(|when, then| {
			when.any_request();
			then.status(200);
		})
		.await;

	let server = MockServer::start_async().await;
	server
		.mock_async(|when, then| {
			when.method(POST).path("/redirect");
			then.status(302)
				.header("location", redirect_target.url("/stolen"));
		})
		.await;
	server
		.mock_async(|when, then| {
			when.method(POST).path("/fail");
			then.status(500).body("SENSITIVE_UPSTREAM_BODY_DO_NOT_ECHO");
		})
		.await;
	server
		.mock_async(|when, then| {
			when.method(POST).path("/ok");
			then.status(200).json_body(serde_json::json!({
				"choices": [{
					"message": {
						"content": "{\"ok\":true}"
					}
				}]
			}));
		})
		.await;

	let secret_key = "sk-super-secret-do-not-leak-9999";

	// Redirect must not be followed.
	let redirect_err = request_ci_decisions(
		ModelProvider::OpenRouter,
		None,
		"deepseek/deepseek-v4.1-flash",
		Zeroizing::new(secret_key.to_owned()),
		&["lint".to_owned()],
		&[ProxyMessage {
			role: "user".to_owned(),
			content: "hi".to_owned(),
		}],
		&ModelProxyOverrides {
			openrouter_url: Some(server.url("/redirect")),
			..Default::default()
		},
	)
	.await
	.unwrap_err();
	assert!(matches!(
		redirect_err,
		ModelProxyError::UpstreamStatus(status) if status.as_u16() == 302
	));
	target_mock.assert_calls_async(0).await;

	// Probe failure echoes status only, never upstream body or key.
	let probe_err = probe_model_key(
		ModelProvider::OpenRouter,
		None,
		"deepseek/deepseek-v4.1-flash",
		Zeroizing::new(secret_key.to_owned()),
		&ModelProxyOverrides {
			openrouter_url: Some(server.url("/fail")),
			..Default::default()
		},
	)
	.await;
	assert!(!probe_err.ok);
	assert_eq!(probe_err.status_code, Some(500));
	assert_eq!(probe_err.error_code.as_deref(), Some("provider_failed"));
	assert!(!probe_err.message.contains("SENSITIVE_UPSTREAM_BODY"));
	assert!(!probe_err.message.contains(secret_key));

	// Probe happy path.
	let probe_ok = probe_model_key(
		ModelProvider::OpenRouter,
		None,
		"deepseek/deepseek-v4.1-flash",
		Zeroizing::new(secret_key.to_owned()),
		&ModelProxyOverrides {
			openrouter_url: Some(server.url("/ok")),
			..Default::default()
		},
	)
	.await;
	assert!(probe_ok.ok);
	assert_eq!(probe_ok.status_code, Some(200));

	// Probe with SSRF-blocked openai-compatible base URL.
	let probe_ssrf = probe_model_key(
		ModelProvider::OpenAiCompatible,
		Some("https://169.254.169.254/v1"),
		"deepseek-v4.1-flash",
		Zeroizing::new(secret_key.to_owned()),
		&ModelProxyOverrides::default(),
	)
	.await;
	assert!(!probe_ssrf.ok);
	assert_eq!(probe_ssrf.error_code.as_deref(), Some("invalid_base_url"));
	assert!(!probe_ssrf.message.contains(secret_key));
}

#[tokio::test]
async fn probe_accepts_reasoning_null_content_and_rejects_empty_choices() {
	let server = MockServer::start_async().await;
	let reasoning_mock = server
		.mock_async(|when, then| {
			when.method(POST)
				.path("/reasoning")
				.json_body_includes(serde_json::json!({"max_tokens": 256}).to_string());
			then.status(200).json_body(serde_json::json!({
				"choices": [{
					"message": {
						"role": "assistant",
						"content": null,
						"reasoning": "thinking..."
					}
				}]
			}));
		})
		.await;
	let empty_choices_mock = server
		.mock_async(|when, then| {
			when.method(POST).path("/empty");
			then.status(200).json_body(serde_json::json!({
				"choices": []
			}));
		})
		.await;

	let secret = "sk-reasoning-model-key-1234";
	let reasoning_result = probe_model_key(
		ModelProvider::OpenRouter,
		None,
		"deepseek/deepseek-r1",
		Zeroizing::new(secret.to_owned()),
		&ModelProxyOverrides {
			openrouter_url: Some(server.url("/reasoning")),
			..Default::default()
		},
	)
	.await;
	assert!(reasoning_result.ok, "{reasoning_result:?}");
	assert_eq!(reasoning_result.status_code, Some(200));
	reasoning_mock.assert_calls_async(1).await;

	let empty_result = probe_model_key(
		ModelProvider::OpenRouter,
		None,
		"deepseek/deepseek-r1",
		Zeroizing::new(secret.to_owned()),
		&ModelProxyOverrides {
			openrouter_url: Some(server.url("/empty")),
			..Default::default()
		},
	)
	.await;
	assert!(!empty_result.ok);
	assert_eq!(empty_result.error_code.as_deref(), Some("provider_failed"));
	empty_choices_mock.assert_calls_async(1).await;
}

#[tokio::test]
async fn openai_compatible_client_pins_resolved_addresses_without_proxy() {
	let target = MockServer::start_async().await;
	let pinned_mock = target
		.mock_async(|when, then| {
			when.method(POST).path("/v1/chat/completions");
			then.status(200).body("{}");
		})
		.await;

	let addr = *target.address();
	let client = super::build_openai_compatible_client(Some("pinned.invalid"), &[addr]).unwrap();
	let response = client
		.post(format!(
			"http://pinned.invalid:{}/v1/chat/completions",
			addr.port()
		))
		.body("{}")
		.send()
		.await
		.unwrap();
	assert_eq!(response.status().as_u16(), 200);
	pinned_mock.assert_calls_async(1).await;
}

#[tokio::test]
async fn opencode_go_sends_unique_uuid_v4_session_header_only_for_opencode_go() {
	use std::sync::Arc;
	use std::sync::Mutex;

	use axum::Json;
	use axum::Router;
	use axum::http::HeaderMap;
	use axum::routing::post;

	let seen_headers: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
	let sink = Arc::clone(&seen_headers);
	let app = Router::new().route(
		"/v1/chat/completions",
		post(move |headers: HeaderMap| {
			let sink = Arc::clone(&sink);
			async move {
				let value = headers
					.get(super::OPENCODE_SESSION_HEADER)
					.and_then(|raw| raw.to_str().ok())
					.map(str::to_owned);
				sink.lock().unwrap().push(value);
				Json(serde_json::json!({
					"choices": [{
						"message": {
							"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"
						}
					}]
				}))
			}
		}),
	);

	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let addr = listener.local_addr().unwrap();
	let server = tokio::spawn(async move {
		axum::serve(listener, app).await.unwrap();
	});
	let url = format!("http://{addr}/v1/chat/completions");
	let overrides = ModelProxyOverrides {
		openrouter_url: Some(url.clone()),
		opencode_go_url: Some(url.clone()),
		ollama_url: Some(url.clone()),
	};
	let messages = [ProxyMessage {
		role: "user".to_owned(),
		content: "decide".to_owned(),
	}];

	// Two OpenCode Go decide calls -> two distinct valid UUID v4 headers.
	for _ in 0..2 {
		let decisions = request_ci_decisions(
			ModelProvider::OpencodeGo,
			None,
			"deepseek-v4.1-flash",
			Zeroizing::new("sk-opencode-test-123456".to_owned()),
			&["lint".to_owned()],
			&messages,
			&overrides,
		)
		.await
		.unwrap();
		assert!(decisions["lint"].run);
	}

	// Two OpenCode Go probe calls -> two distinct valid UUID v4 headers.
	for _ in 0..2 {
		let probe = probe_model_key(
			ModelProvider::OpencodeGo,
			None,
			"deepseek-v4.1-flash",
			Zeroizing::new("sk-opencode-test-123456".to_owned()),
			&overrides,
		)
		.await;
		assert!(probe.ok, "{probe:?}");
	}

	// OpenRouter & Ollama decide and probe -> header must be absent.
	for provider in [ModelProvider::OpenRouter, ModelProvider::Ollama] {
		let decisions = request_ci_decisions(
			provider,
			None,
			"test-model",
			Zeroizing::new("sk-other-provider-123456".to_owned()),
			&["lint".to_owned()],
			&messages,
			&overrides,
		)
		.await
		.unwrap();
		assert!(decisions["lint"].run);

		let probe = probe_model_key(
			provider,
			None,
			"test-model",
			Zeroizing::new("sk-other-provider-123456".to_owned()),
			&overrides,
		)
		.await;
		assert!(probe.ok, "{probe:?}");
	}

	// OpenAI-compatible client path -> header must be absent.
	let client = super::build_openai_compatible_client(Some("pinned.invalid"), &[addr]).unwrap();
	let custom_req = super::attach_provider_headers(
		client
			.post(format!(
				"http://pinned.invalid:{}/v1/chat/completions",
				addr.port()
			))
			.body("{}"),
		ModelProvider::OpenAiCompatible,
	);
	assert_eq!(custom_req.send().await.unwrap().status().as_u16(), 200);

	server.abort();

	let recorded = seen_headers.lock().unwrap().clone();
	assert_eq!(recorded.len(), 9);

	// First 4 calls are OpenCode Go (2 decide + 2 probe): all valid UUID v4 and all distinct.
	let opencode_ids: Vec<uuid::Uuid> = recorded[..4]
		.iter()
		.map(|entry| {
			let raw = entry
				.as_deref()
				.expect("opencode-go call must send x-opencode-session");
			let parsed = uuid::Uuid::parse_str(raw).expect("x-opencode-session must be a UUID");
			assert_eq!(
				parsed.get_version(),
				Some(uuid::Version::Random),
				"x-opencode-session must be UUID v4: {raw}"
			);
			parsed
		})
		.collect();
	let unique_ids: HashSet<uuid::Uuid> = opencode_ids.iter().copied().collect();
	assert_eq!(
		unique_ids.len(),
		4,
		"each opencode-go call must use a fresh random UUID v4"
	);

	// Remaining 5 calls (OpenRouter decide/probe, Ollama decide/probe, OpenAI-compatible): absent.
	assert!(
		recorded[4..].iter().all(Option::is_none),
		"non-opencode-go providers must not send x-opencode-session: {:?}",
		&recorded[4..]
	);
}
