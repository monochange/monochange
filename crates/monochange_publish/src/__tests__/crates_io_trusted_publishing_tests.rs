#![allow(clippy::disallowed_methods)]

use super::*;

fn dummy_env(token: Option<&str>) -> BTreeMap<String, String> {
	token.map_or_else(BTreeMap::new, |token| {
		BTreeMap::from([(CARGO_REGISTRY_TOKEN_ENV.to_string(), token.to_string())])
	})
}

fn test_client(
	server: &httpmock::MockServer,
	env: &BTreeMap<String, String>,
) -> CratesIoTrustedPublishingClient {
	CratesIoTrustedPublishingClient::with_transport(
		crates_io_trusted_publishing_client()
			.unwrap_or_else(|error| panic!("trusted publishing client: {error}")),
		server.url("/api/v1"),
		env,
	)
	.with_min_interval(Duration::ZERO)
}

fn github_config_record(
	crate_name: &str,
	repository_owner: &str,
	repository_name: &str,
	workflow_filename: &str,
	environment: Option<&str>,
) -> serde_json::Value {
	serde_json::json!({
		"crate": crate_name,
		"created_at": "2026-01-01T00:00:00Z",
		"environment": environment,
		"id": 1,
		"repository_name": repository_name,
		"repository_owner": repository_owner,
		"repository_owner_id": 42,
		"workflow_filename": workflow_filename,
	})
}

fn github_configs_response(
	records: impl IntoIterator<Item = serde_json::Value>,
) -> serde_json::Value {
	let records = records.into_iter().collect::<Vec<_>>();
	let total = records.len();
	serde_json::json!({
		"github_configs": records,
		"meta": {"total": total, "next_page": null}
	})
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_github_configs_from_injected_transport_with_bearer_token() {
	let server = httpmock::MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "acme-core")
			.header("authorization", "Bearer dummy-read-token");
		then.status(200).json_body(github_configs_response(vec![
			github_config_record(
				"acme-core",
				"acme",
				"widgets",
				"publish.yml",
				Some("release"),
			),
			github_config_record("acme-core", "other", "repo", "other.yml", None),
		]));
	});
	let env = dummy_env(Some("dummy-read-token"));
	let mut client = test_client(&server, &env);

	let configs = client
		.github_configs("acme-core")
		.await
		.unwrap_or_else(|error| panic!("github configs: {error}"));

	mock.assert();
	assert_eq!(
		configs,
		vec![
			CratesIoGitHubTrustedPublisher {
				repository_owner: "acme".to_string(),
				repository_name: "widgets".to_string(),
				workflow_filename: "publish.yml".to_string(),
				environment: Some("release".to_string()),
			},
			CratesIoGitHubTrustedPublisher {
				repository_owner: "other".to_string(),
				repository_name: "repo".to_string(),
				workflow_filename: "other.yml".to_string(),
				environment: None,
			},
		]
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn fails_closed_for_mismatched_or_missing_crate_field() {
	let server = httpmock::MockServer::start();
	let mismatched = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "acme-core");
		then.status(200)
			.json_body(github_configs_response(vec![github_config_record(
				"acme-core-extra",
				"acme",
				"widgets",
				"publish.yml",
				Some("release"),
			)]));
	});
	let env = dummy_env(Some("dummy-read-token"));
	let mut client = test_client(&server, &env);
	let error = client
		.github_configs("acme-core")
		.await
		.expect_err("mismatched crate must fail closed")
		.render();
	mismatched.assert();
	assert!(
		error.contains("for crate `acme-core-extra` instead of `acme-core`"),
		"{error}"
	);

	let missing_server = httpmock::MockServer::start();
	let missing = missing_server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "acme-core");
		then.status(200).json_body(serde_json::json!({
			"github_configs": [{
				"created_at": "2026-01-01T00:00:00Z",
				"environment": "release",
				"id": 1,
				"repository_name": "widgets",
				"repository_owner": "acme",
				"repository_owner_id": 42,
				"workflow_filename": "publish.yml"
			}],
			"meta": {"total": 1, "next_page": null}
		}));
	});
	let mut missing_client = test_client(&missing_server, &env);
	let error = missing_client
		.github_configs("acme-core")
		.await
		.expect_err("missing crate field must fail closed")
		.render();
	missing.assert();
	assert!(error.contains("unreadable response"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_and_invalid_tokens_fail_closed_without_leaking_values() {
	let server = httpmock::MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs");
		then.status(200)
			.json_body(github_configs_response(Vec::new()));
	});

	let mut missing = test_client(&server, &dummy_env(None));
	let missing_error = missing
		.github_configs("acme-core")
		.await
		.expect_err("missing token must fail")
		.render();
	assert!(
		missing_error.contains("CARGO_REGISTRY_TOKEN"),
		"{missing_error}"
	);
	assert!(missing_error.contains("acme-core"), "{missing_error}");

	let mut blank = test_client(&server, &dummy_env(Some("   ")));
	let blank_error = blank
		.github_configs("acme-core")
		.await
		.expect_err("blank token must fail")
		.render();
	assert!(
		blank_error.contains("CARGO_REGISTRY_TOKEN"),
		"{blank_error}"
	);

	let secret = "bad\nsecret-token-value";
	let mut invalid = test_client(&server, &dummy_env(Some(secret)));
	let invalid_error = invalid
		.github_configs("acme-core")
		.await
		.expect_err("invalid header value must fail")
		.render();
	assert!(
		invalid_error.contains("not a valid HTTP header value"),
		"{invalid_error}"
	);
	assert!(
		!invalid_error.contains("secret-token-value"),
		"{invalid_error}"
	);
	assert_eq!(mock.calls(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn api_read_errors_do_not_disclose_response_bodies_or_tokens() {
	let server = httpmock::MockServer::start();
	let secret_body = "secret-response-body-that-must-not-leak";
	let token = "dummy-token-that-must-not-leak";
	let env = dummy_env(Some(token));

	let cases = [
		(401, secret_body, "HTTP status 401"),
		(403, secret_body, "HTTP status 403"),
		(500, secret_body, "HTTP status 500"),
		(200, secret_body, "unreadable response"),
		(
			200,
			r#"{"other": ["secret-response-body-that-must-not-leak"]}"#,
			"unreadable response",
		),
	];

	for (status, body, expected) in cases {
		let mut mock = server.mock(|when, then| {
			when.method(httpmock::Method::GET)
				.path("/api/v1/trusted_publishing/github_configs")
				.query_param("crate", "acme-core");
			then.status(status).body(body);
		});
		let mut client = test_client(&server, &env);
		let error = client
			.github_configs("acme-core")
			.await
			.expect_err("API error must fail")
			.render();

		mock.assert();
		assert!(error.contains(expected), "{status}: {error}");
		assert!(!error.contains(secret_body), "{status}: {error}");
		assert!(!error.contains(token), "{status}: {error}");
		mock.delete();
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_and_network_failures_fail_closed() {
	let server = httpmock::MockServer::start();
	let redirect = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs");
		then.status(302)
			.header("location", server.url("/redirected"));
	});
	let redirected = server.mock(|when, then| {
		when.method(httpmock::Method::GET).path("/redirected");
		then.status(200)
			.json_body(github_configs_response(Vec::new()));
	});
	let env = dummy_env(Some("dummy-read-token"));
	let mut client = test_client(&server, &env);
	let redirect_error = client
		.github_configs("acme-core")
		.await
		.expect_err("redirect must fail")
		.render();
	redirect.assert();
	assert_eq!(redirected.calls(), 0);
	assert!(
		redirect_error.contains("redirect status 302"),
		"{redirect_error}"
	);
	assert!(
		!redirect_error.contains("dummy-read-token"),
		"{redirect_error}"
	);

	let listener = std::net::TcpListener::bind("127.0.0.1:0")
		.unwrap_or_else(|error| panic!("bind unused port: {error}"));
	let address = listener
		.local_addr()
		.unwrap_or_else(|error| panic!("unused port address: {error}"));
	drop(listener);
	let mut unreachable = CratesIoTrustedPublishingClient::with_transport(
		crates_io_trusted_publishing_client().unwrap(),
		format!("http://{address}/api/v1"),
		&env,
	)
	.with_min_interval(Duration::ZERO);
	let network_error = unreachable
		.github_configs("acme-core")
		.await
		.expect_err("network failure must fail")
		.render();
	assert!(network_error.contains("request failed"), "{network_error}");
	assert!(
		!network_error.contains("dummy-read-token"),
		"{network_error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn github_configs_paces_requests_to_the_configured_interval() {
	let server = httpmock::MockServer::start();
	for package_name in ["first-crate", "second-crate"] {
		let package_name = package_name.to_string();
		server.mock(|when, then| {
			when.method(httpmock::Method::GET)
				.path("/api/v1/trusted_publishing/github_configs")
				.query_param("crate", package_name);
			then.status(200)
				.json_body(github_configs_response(Vec::new()));
		});
	}
	let env = dummy_env(Some("dummy-read-token"));
	let mut client = CratesIoTrustedPublishingClient::with_transport(
		crates_io_trusted_publishing_client().unwrap(),
		server.url("/api/v1"),
		&env,
	)
	.with_min_interval(Duration::from_millis(60));

	let started = Instant::now();
	client
		.github_configs("first-crate")
		.await
		.unwrap_or_else(|error| panic!("first lookup: {error}"));
	assert!(
		started.elapsed() < Duration::from_millis(50),
		"the first request must not wait"
	);

	let second_started = Instant::now();
	client
		.github_configs("second-crate")
		.await
		.unwrap_or_else(|error| panic!("second lookup: {error}"));
	assert!(
		second_started.elapsed() >= Duration::from_millis(50),
		"the second request must honor the pacing interval"
	);
}

#[test]
fn pacer_spaces_hundreds_of_requests_at_one_per_second() {
	let mut pacer = CratesIoRequestPacer::new(CRATES_IO_TRUSTED_PUBLISHING_MIN_INTERVAL);
	let start = Instant::now();
	let mut now = start;
	let mut request_starts = Vec::new();

	for _ in 0..250 {
		let delay = pacer.delay(now);
		now += delay;
		pacer.record_request(now);
		request_starts.push(now);
	}

	for pair in request_starts.windows(2) {
		assert!(
			pair[1].duration_since(pair[0]) >= Duration::from_secs(1),
			"requests at {:?} and {:?} are too close",
			pair[0],
			pair[1]
		);
	}
	assert_eq!(request_starts.len(), 250);
	assert!(
		request_starts
			.last()
			.unwrap_or_else(|| panic!("request starts"))
			.duration_since(start)
			>= Duration::from_secs(249)
	);
}

#[test]
fn first_party_uses_the_fixed_endpoint_and_redacts_the_token() {
	let client = CratesIoTrustedPublishingClient::first_party(&dummy_env(Some("secret-token")))
		.unwrap_or_else(|error| panic!("first-party client: {error}"));

	assert_eq!(client.base_url, CRATES_IO_TRUSTED_PUBLISHING_API_BASE);
	assert_eq!(client.pacer.min_interval, Duration::from_secs(1));
	let debug = format!("{client:?}");
	assert!(debug.contains("<redacted>"), "{debug}");
	assert!(!debug.contains("secret-token"), "{debug}");
}
