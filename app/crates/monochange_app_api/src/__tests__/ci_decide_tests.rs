//! Unit tests for the `hosted_ci_decide` core (`authenticate` and `decide`).

#![allow(clippy::disallowed_methods)]

use std::sync::Arc;
use std::sync::OnceLock;

use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use httpmock::Method::GET;
use httpmock::Method::POST;
use httpmock::MockServer;
use jsonwebtoken::Algorithm;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use jsonwebtoken::encode;
use monochange_app_db::model_keys::NewModelKey;
use monochange_app_db::model_keys::create_user_key;
use monochange_app_db::model_keys::find_key_by_id;
use monochange_app_db::model_keys::set_organization_key;
use monochange_app_db::model_keys::set_repository_link;
use monochange_app_db::sql;
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::rand_core::OsRng;
use rsa::traits::PublicKeyParts;
use serde_json::json;

use super::CI_DECIDE_PER_HOUR_LIMIT;
use super::CiDecideError;
use super::CiDecideRateLimiter;
use super::CiDecideRequest;
use super::authenticate;
use super::decide;
use crate::AppSecrets;
use crate::AppState;
use crate::model_proxy::ModelProxyOverrides;
use crate::oidc::CI_DECIDE_AUDIENCE;
use crate::oidc::GITHUB_ACTIONS_ISSUER;
use crate::oidc::OidcVerifier;
use crate::token_vault::VaultPurpose;

struct TestRsaKeys {
	pkcs1_der: Vec<u8>,
	jwks_json: String,
}

fn generate_rsa_keys(kid: &str) -> TestRsaKeys {
	let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
	let pkcs1_der = private.to_pkcs1_der().unwrap().as_bytes().to_vec();
	let n = URL_SAFE_NO_PAD.encode(private.n().to_bytes_be());
	let e = URL_SAFE_NO_PAD.encode(private.e().to_bytes_be());
	let jwks_json = json!({
		"keys": [{
			"kty": "RSA",
			"kid": kid,
			"use": "sig",
			"alg": "RS256",
			"n": n,
			"e": e,
		}]
	})
	.to_string();
	TestRsaKeys {
		pkcs1_der,
		jwks_json,
	}
}

fn primary_keys() -> &'static TestRsaKeys {
	static KEYS: OnceLock<TestRsaKeys> = OnceLock::new();
	KEYS.get_or_init(|| generate_rsa_keys("ci-decide-key-1"))
}

fn rogue_keys() -> &'static TestRsaKeys {
	static KEYS: OnceLock<TestRsaKeys> = OnceLock::new();
	KEYS.get_or_init(|| generate_rsa_keys("ci-decide-key-1"))
}

fn sign_oidc_with_owner(
	keys: &TestRsaKeys,
	iss: &str,
	aud: &str,
	exp: i64,
	nbf: i64,
	repository_id: &serde_json::Value,
	repository_owner_id: &serde_json::Value,
) -> String {
	let claims = json!({
		"iss": iss,
		"aud": aud,
		"exp": exp,
		"nbf": nbf,
		"iat": nbf,
		"repository": "acme/service",
		"repository_id": repository_id,
		"repository_owner": "acme",
		"repository_owner_id": repository_owner_id,
	});
	encode(
		&Header {
			alg: Algorithm::RS256,
			kid: Some("ci-decide-key-1".to_owned()),
			..Default::default()
		},
		&claims,
		&EncodingKey::from_rsa_der(&keys.pkcs1_der),
	)
	.unwrap()
}

fn sign_oidc(
	keys: &TestRsaKeys,
	iss: &str,
	aud: &str,
	exp: i64,
	nbf: i64,
	repository_id: &serde_json::Value,
) -> String {
	let owner_id = if repository_id == &json!("90001") {
		json!("101")
	} else {
		json!("5001")
	};
	sign_oidc_with_owner(keys, iss, aud, exp, nbf, repository_id, &owner_id)
}

fn valid_token(repo_id: i64) -> String {
	let now = chrono::Utc::now().timestamp();
	sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!(repo_id.to_string()),
	)
}

fn valid_token_for_owner(repo_id: i64, owner_id: i64) -> String {
	let now = chrono::Utc::now().timestamp();
	sign_oidc_with_owner(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!(repo_id.to_string()),
		&json!(owner_id.to_string()),
	)
}

async fn test_state(jwks_server: &MockServer, provider_server: &MockServer) -> AppState {
	jwks_server
		.mock_async(|when, then| {
			when.method(GET).path("/.well-known/jwks");
			then.status(200).body(primary_keys().jwks_json.clone());
		})
		.await;

	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sql::query(
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES (1, 101, 'alice', 'tok')",
	)
	.execute(&db)
	.await
	.unwrap();
	sql::query(
		"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
		 VALUES
		    (1, 'github', 101, 'alice', 'User'),
		    (10, 'github', 5001, 'acme', 'Organization')",
	)
	.execute(&db)
	.await
	.unwrap();
	sql::query(
		"INSERT INTO installations (
			id, user_id, github_installation_id, github_account_id, github_account_login,
			github_account_type, organization_id
		 ) VALUES
		    (1, 1, 1001, 101, 'alice', 'User', 1),
		    (2, 1, 1002, 5001, 'acme', 'Organization', 10)",
	)
	.execute(&db)
	.await
	.unwrap();
	sql::query(
		"INSERT INTO repositories (id, installation_id, github_repo_id, github_full_name)
		 VALUES
		    (100, 1, 90001, 'alice/app'),
		    (200, 2, 90002, 'acme/service')",
	)
	.execute(&db)
	.await
	.unwrap();

	let secrets: AppSecrets = serde_json::from_value(json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "ci-decide-test-jwt-secret",
		"token_encryption_key": "ci-decide-test-vault-key",
		"github_client_id": "",
		"github_client_secret": "",
		"monochange_token": "static-api-token-must-not-work",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.oidc = Arc::new(
		OidcVerifier::new("monochange.dev").with_jwks_url(&jwks_server.url("/.well-known/jwks")),
	);
	state.model_proxy_overrides = ModelProxyOverrides {
		openrouter_url: Some(provider_server.url("/openrouter/chat/completions")),
		opencode_go_url: Some(provider_server.url("/opencode-go/chat/completions")),
		ollama_url: Some(provider_server.url("/ollama/chat/completions")),
	};
	state
}

fn valid_payload() -> serde_json::Value {
	json!({
		"version": 1,
		"jobs": ["lint", "ios"],
		"messages": [
			{"role": "system", "content": "Decide which CI jobs run."},
			{"role": "user", "content": "Changed files: ios/App.swift"}
		]
	})
}

fn bearer_headers(bearer: Option<&str>) -> HeaderMap {
	let mut headers = HeaderMap::new();
	if let Some(token) = bearer {
		headers.insert(
			AUTHORIZATION,
			HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
		);
	}
	headers
}

async fn post_decide(
	state: &AppState,
	bearer: Option<&str>,
	raw_body: Vec<u8>,
) -> (StatusCode, serde_json::Value) {
	let headers = bearer_headers(bearer);
	let caller = match authenticate(state, &headers).await {
		Ok(caller) => caller,
		Err(error) => {
			return (error.status_code(), serde_json::to_value(error).unwrap());
		}
	};

	let Ok(request) = serde_json::from_slice::<CiDecideRequest>(&raw_body) else {
		let error = CiDecideError::new(
			StatusCode::UNPROCESSABLE_ENTITY,
			"invalid_request",
			"request body is not valid JSON matching the decide schema",
		);
		return (error.status_code(), serde_json::to_value(error).unwrap());
	};

	match decide(state, &caller, request).await {
		Ok(response) => (StatusCode::OK, serde_json::to_value(response).unwrap()),
		Err(error) => (error.status_code(), serde_json::to_value(error).unwrap()),
	}
}

#[tokio::test]
async fn oidc_auth_rejects_bad_tokens_and_unknown_repositories() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;
	let body = serde_json::to_vec(&valid_payload()).unwrap();
	let now = chrono::Utc::now().timestamp();

	// Missing Authorization header.
	let (status, json) = post_decide(&state, None, body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Static MONOCHANGE_TOKEN must not work (OIDC only).
	let (status, json) =
		post_decide(&state, Some("static-api-token-must-not-work"), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Bad signature (signed with rogue RSA key).
	let bad_sig = sign_oidc(
		rogue_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!("90001"),
	);
	let (status, json) = post_decide(&state, Some(&bad_sig), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Wrong audience (old "monochange.dev" audience without https://).
	let wrong_aud = sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		"monochange.dev",
		now + 600,
		now - 10,
		&json!("90001"),
	);
	let (status, json) = post_decide(&state, Some(&wrong_aud), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Wrong issuer.
	let wrong_iss = sign_oidc(
		primary_keys(),
		"https://evil.example.com",
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!("90001"),
	);
	let (status, json) = post_decide(&state, Some(&wrong_iss), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Expired beyond leeway.
	let expired = sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now - 120,
		now - 300,
		&json!("90001"),
	);
	let (status, json) = post_decide(&state, Some(&expired), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Future nbf beyond leeway (use a fresh timestamp and wide offset so slow
	// debug RSA keygen in `rogue_keys()` above never eats into the 60s leeway).
	let future_now = chrono::Utc::now().timestamp();
	let not_yet_valid = sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		future_now + 7200,
		future_now + 3600,
		&json!("90001"),
	);
	let (status, json) = post_decide(&state, Some(&not_yet_valid), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Non-numeric repository_id claim.
	let bad_repo_id = sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!("not-a-number"),
	);
	let (status, json) = post_decide(&state, Some(&bad_repo_id), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Non-string (integer) repository_id claim -> rejected as invalid_token.
	let int_repo_id = sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!(90001),
	);
	let (status, json) = post_decide(&state, Some(&int_repo_id), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Missing repository_id claim -> rejected as invalid_token.
	let missing_repo_id = encode(
		&Header {
			alg: Algorithm::RS256,
			kid: Some("ci-decide-key-1".to_owned()),
			..Default::default()
		},
		&json!({
			"iss": GITHUB_ACTIONS_ISSUER,
			"aud": CI_DECIDE_AUDIENCE,
			"exp": now + 600,
			"nbf": now - 10,
			"repository": "acme/service",
			"repository_owner": "acme",
			"repository_owner_id": "5001",
		}),
		&EncodingKey::from_rsa_der(&primary_keys().pkcs1_der),
	)
	.unwrap();
	let (status, json) = post_decide(&state, Some(&missing_repo_id), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Missing repository_owner_id claim -> rejected as invalid_token.
	let missing_owner_id = encode(
		&Header {
			alg: Algorithm::RS256,
			kid: Some("ci-decide-key-1".to_owned()),
			..Default::default()
		},
		&json!({
			"iss": GITHUB_ACTIONS_ISSUER,
			"aud": CI_DECIDE_AUDIENCE,
			"exp": now + 600,
			"nbf": now - 10,
			"repository": "acme/service",
			"repository_id": "90001",
			"repository_owner": "alice",
		}),
		&EncodingKey::from_rsa_der(&primary_keys().pkcs1_der),
	)
	.unwrap();
	let (status, json) = post_decide(&state, Some(&missing_owner_id), body.clone()).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(json["error"], "invalid_token");

	// Non-numeric / zero / integer repository_owner_id claim -> rejected as invalid_token.
	for bad_owner in [json!("not-a-number"), json!("0"), json!("-7"), json!(101)] {
		let bad_owner_token = sign_oidc_with_owner(
			primary_keys(),
			GITHUB_ACTIONS_ISSUER,
			CI_DECIDE_AUDIENCE,
			now + 600,
			now - 10,
			&json!("90001"),
			&bad_owner,
		);
		let (status, json) = post_decide(&state, Some(&bad_owner_token), body.clone()).await;
		assert_eq!(status, StatusCode::UNAUTHORIZED);
		assert_eq!(json["error"], "invalid_token");
	}

	// Valid OIDC token for an unknown repository -> 403 repository_not_installed.
	let unknown_repo = valid_token(777_777);
	let (status, json) = post_decide(&state, Some(&unknown_repo), body).await;
	assert_eq!(status, StatusCode::FORBIDDEN);
	assert_eq!(json["error"], "repository_not_installed");
}

#[tokio::test]
async fn owner_id_mismatch_and_null_installation_account_id_fail_closed_with_zero_provider_calls() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-alice-owner-check-1111", VaultPurpose::ModelKey),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(key.id))
		.await
		.unwrap();

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let body = serde_json::to_vec(&valid_payload()).unwrap();

	// Mismatched repository_owner_id (Bob 202 claiming Alice's repo 90001) fails closed.
	let mismatched = valid_token_for_owner(90001, 202);
	let (status, response) = post_decide(&state, Some(&mismatched), body.clone()).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(0).await;

	// Matching repository_owner_id (Alice 101) succeeds.
	let matching = valid_token_for_owner(90001, 101);
	let (status, response) = post_decide(&state, Some(&matching), body.clone()).await;
	assert_eq!(status, StatusCode::OK, "{response}");
	provider_mock.assert_calls_async(1).await;

	// Legacy row with NULL github_account_id fails closed with 0 additional provider calls.
	sql::query("UPDATE installations SET github_account_id = NULL WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let (status, response) = post_decide(&state, Some(&matching), body).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(1).await;
}

#[tokio::test]
async fn request_limits_and_validation_return_documented_error_codes() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;
	let token = valid_token(90001);

	// Unknown fields in request or message are rejected by serde(deny_unknown_fields).
	for unknown_field_payload in [
		json!({"version": 1, "jobs": ["lint"], "messages": [{"role": "user", "content": "hi"}], "extra": true}),
		json!({"version": 1, "jobs": ["lint"], "messages": [{"role": "user", "content": "hi", "extra": 1}]}),
	] {
		let (status, json) = post_decide(
			&state,
			Some(&token),
			serde_json::to_vec(&unknown_field_payload).unwrap(),
		)
		.await;
		assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
		assert_eq!(json["error"], "invalid_request");
	}

	// Wrong version, empty jobs, >200 jobs, invalid job id, empty messages, disallowed role.
	let too_many_jobs: Vec<String> = (0..201).map(|index| format!("job_{index}")).collect();
	let too_long_job = "a".repeat(101);
	for payload in [
		json!({"version": 2, "jobs": ["lint"], "messages": [{"role": "user", "content": "hi"}]}),
		json!({"version": 1, "jobs": [], "messages": [{"role": "user", "content": "hi"}]}),
		json!({"version": 1, "jobs": too_many_jobs, "messages": [{"role": "user", "content": "hi"}]}),
		json!({"version": 1, "jobs": ["bad job"], "messages": [{"role": "user", "content": "hi"}]}),
		json!({"version": 1, "jobs": [too_long_job], "messages": [{"role": "user", "content": "hi"}]}),
		json!({"version": 1, "jobs": ["lint"], "messages": []}),
		json!({"version": 1, "jobs": ["lint"], "messages": [{"role": "assistant", "content": "nope"}]}),
	] {
		let (status, json) =
			post_decide(&state, Some(&token), serde_json::to_vec(&payload).unwrap()).await;
		assert_eq!(
			status,
			StatusCode::UNPROCESSABLE_ENTITY,
			"payload={payload}"
		);
		assert_eq!(json["error"], "invalid_request");
	}

	// Valid request with no configured model -> 404 no_model_configured.
	let (status, json) = post_decide(
		&state,
		Some(&token),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(json["error"], "no_model_configured");
}

#[tokio::test]
async fn rate_limiter_enforces_60_requests_per_hour_per_repository() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let mut state = test_state(&jwks, &provider).await;
	state.ci_decide_rate_limiter = CiDecideRateLimiter::new(CI_DECIDE_PER_HOUR_LIMIT);

	let token_repo_1 = valid_token(90001);
	let token_repo_2 = valid_token(90002);
	let body = serde_json::to_vec(&valid_payload()).unwrap();

	// 60 requests pass the rate limit (returning 404 since no key is linked).
	for attempt in 0..CI_DECIDE_PER_HOUR_LIMIT {
		let (status, json) = post_decide(&state, Some(&token_repo_1), body.clone()).await;
		assert_eq!(status, StatusCode::NOT_FOUND, "attempt {attempt}: {json}");
	}

	// 61st request for repo 1 is rate limited.
	let (status, json) = post_decide(&state, Some(&token_repo_1), body.clone()).await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(json["error"], "rate_limited");

	// Repo 2 has its own independent bucket.
	let (status, json) = post_decide(&state, Some(&token_repo_2), body).await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{json}");
}

#[tokio::test]
async fn happy_path_uses_mock_provider_respects_account_key_scope_and_updates_last_used() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let user_api_key = "sk-user-secret-key-1111";
	let org_api_key = "sk-org-secret-key-9999";

	let user_key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Alice OpenRouter",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose(user_api_key, VaultPurpose::ModelKey),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(user_key.id))
		.await
		.unwrap();

	let openrouter_mock = provider
		.mock_async(|when, then| {
			when.method(POST)
				.path("/openrouter/chat/completions")
				.header("authorization", format!("Bearer {user_api_key}"))
				.json_body_includes(
					json!({
						"model": "deepseek/deepseek-v4.1-flash",
						"temperature": 0,
						"response_format": { "type": "json_object" }
					})
					.to_string(),
				);
			then.status(200).json_body(json!({
				"choices": [{
					"message": {
						"content": "{\"ios\":{\"run\":true,\"reason\":\"swift files changed\"},\"extra\":{\"run\":false,\"reason\":\"ignored\"}}"
					}
				}]
			}));
		})
		.await;

	// String numeric repository_id claim within clock leeway works on a personal repo.
	let now = chrono::Utc::now().timestamp();
	let token = sign_oidc(
		primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now - 10, // slightly expired, within 60s leeway
		now + 10, // slightly future nbf, within 60s leeway
		&json!("90001"),
	);

	let (status, response) = post_decide(
		&state,
		Some(&token),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{response}");
	assert_eq!(
		response,
		json!({
			"provider": "openrouter",
			"model": "deepseek/deepseek-v4.1-flash",
			"decisions": {
				"ios": {
					"run": true,
					"reason": "swift files changed"
				}
			}
		})
	);
	assert!(!response.to_string().contains(user_api_key));
	openrouter_mock.assert_calls_async(1).await;

	let updated_user_key = find_key_by_id(&state.db, user_key.id)
		.await
		.unwrap()
		.unwrap();
	assert!(updated_user_key.last_used_at.is_some());

	// Now set an org key: the organization repo uses the organization key.
	let org_key = set_organization_key(
		&state.db,
		10,
		&NewModelKey {
			label: "Acme OpenCode Go",
			provider: "opencode-go",
			base_url: None,
			model: "deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose(org_api_key, VaultPurpose::ModelKey),
			key_hint: "9999",
		},
	)
	.await
	.unwrap();

	let opencode_mock = provider
		.mock_async(|when, then| {
			when.method(POST)
				.path("/opencode-go/chat/completions")
				.header("authorization", format!("Bearer {org_api_key}"))
				.json_body_includes(json!({"model": "deepseek-v4.1-flash"}).to_string());
			then.status(200).json_body(json!({
				"choices": [{
					"message": {
						"content": "{\"lint\":{\"run\":false,\"reason\":\"no rust changes\"},\"ios\":{\"run\":true,\"reason\":\"ios changed\"}}"
					}
				}]
			}));
		})
		.await;

	let (status, response) = post_decide(
		&state,
		Some(&valid_token(90002)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{response}");
	assert_eq!(response["provider"], "opencode-go");
	assert_eq!(response["model"], "deepseek-v4.1-flash");
	assert_eq!(response["decisions"]["lint"]["run"], false);
	assert_eq!(response["decisions"]["ios"]["run"], true);
	assert!(!response.to_string().contains(org_api_key));
	opencode_mock.assert_calls_async(1).await;
	openrouter_mock.assert_calls_async(1).await;

	let updated_org_key = find_key_by_id(&state.db, org_key.id)
		.await
		.unwrap()
		.unwrap();
	assert!(updated_org_key.last_used_at.is_some());
}

#[tokio::test]
async fn org_repo_with_legacy_personal_link_and_unknown_owner_make_zero_provider_calls() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let personal_key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-alice-never-used-on-org-1111", VaultPurpose::ModelKey),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();

	// Seed a legacy personal link directly on the org repo (200 / 90002) with no org key.
	sql::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (200, 2, 'acme/service', ?1)",
	)
	.bind(personal_key.id)
	.execute(&state.db)
	.await
	.unwrap();

	let personal_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let body = serde_json::to_vec(&valid_payload()).unwrap();

	// Org repo with only a legacy personal link -> 404 no_model_configured, 0 provider calls.
	let (status, response) = post_decide(&state, Some(&valid_token(90002)), body.clone()).await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
	assert_eq!(response["error"], "no_model_configured");
	personal_mock.assert_calls_async(0).await;

	// Unknown owner (unlinked installation with NULL organization_id) -> 0 provider calls.
	sql::query("UPDATE installations SET organization_id = NULL WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	sql::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (100, 1, 'alice/app', ?1)",
	)
	.bind(personal_key.id)
	.execute(&state.db)
	.await
	.unwrap();
	let (status, response) = post_decide(&state, Some(&valid_token(90001)), body.clone()).await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
	assert_eq!(response["error"], "no_model_configured");
	personal_mock.assert_calls_async(0).await;

	// Unknown owner (unexpected account_type = 'Bot') -> 0 provider calls.
	sql::query("UPDATE organizations SET account_type = 'Bot' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	sql::query("UPDATE installations SET organization_id = 1 WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let (status, response) = post_decide(&state, Some(&valid_token(90001)), body).await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
	assert_eq!(response["error"], "no_model_configured");
	personal_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn provider_failure_never_echoes_body_or_key_and_rejects_wrong_aad_ciphertext() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let secret = "sk-never-leak-this-key-7777";
	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Failing key",
			provider: "ollama",
			base_url: None,
			model: "deepseek-v3.1:671b-cloud",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose(secret, VaultPurpose::ModelKey),
			key_hint: "7777",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(key.id))
		.await
		.unwrap();

	let failing_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/ollama/chat/completions");
			then.status(503)
				.body("INTERNAL_PROVIDER_TRACEBACK_DO_NOT_ECHO");
		})
		.await;

	let (status, body) = post_decide(
		&state,
		Some(&valid_token(90001)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_GATEWAY);
	assert_eq!(body["error"], "provider_failed");
	assert!(body["message"].as_str().unwrap().contains("503"));
	assert!(!body.to_string().contains("INTERNAL_PROVIDER_TRACEBACK"));
	assert!(!body.to_string().contains(secret));
	failing_mock.assert_calls_async(1).await;

	// Ciphertext sealed under GitHubToken AAD cannot be unsealed as a model key.
	let wrong_aad_sealed = state.token_vault.seal(secret);
	sql::query("UPDATE model_keys SET sealed_api_key = ?1 WHERE id = ?2")
		.bind(&wrong_aad_sealed)
		.bind(key.id)
		.execute(&state.db)
		.await
		.unwrap();
	let (status, body) = post_decide(
		&state,
		Some(&valid_token(90001)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_GATEWAY);
	assert_eq!(body["error"], "provider_failed");
	assert!(!body.to_string().contains(secret));
}

#[tokio::test]
async fn suspended_installation_returns_403_repository_not_installed() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Suspended test key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-suspended-test-1234", VaultPurpose::ModelKey),
			key_hint: "1234",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(key.id))
		.await
		.unwrap();
	sql::query("UPDATE installations SET target_type = 'suspended' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();

	let (status, body) = post_decide(
		&state,
		Some(&valid_token(90001)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::FORBIDDEN);
	assert_eq!(body["error"], "repository_not_installed");
}

#[tokio::test]
async fn invalid_bodies_spend_repository_rate_limit_and_limiter_prunes_idle_keys() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let mut state = test_state(&jwks, &provider).await;
	state.ci_decide_rate_limiter = CiDecideRateLimiter::new(2);
	let token = valid_token(90001);

	// Two invalid bodies consume the 2-request bucket before body parsing.
	let (status, body) = post_decide(&state, Some(&token), b"{broken".to_vec()).await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(body["error"], "invalid_request");

	let (status, body) = post_decide(&state, Some(&token), b"{still-broken".to_vec()).await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(body["error"], "invalid_request");

	// Third request is rejected as 429 during authenticate before any body is parsed.
	let (status, body) = post_decide(&state, Some(&token), b"{ignored".to_vec()).await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(body["status"], 429);
	assert_eq!(body["error"], "rate_limited");

	// Bounded keyed store prunes expired entries via cleanup task.
	let short_quota = governor::Quota::with_period(std::time::Duration::from_millis(5))
		.unwrap()
		.allow_burst(std::num::NonZeroU32::new(1).unwrap());
	let pruning_limiter = CiDecideRateLimiter::with_quota(short_quota);
	assert!(pruning_limiter.check(1001));
	assert!(pruning_limiter.check(1002));
	assert_eq!(pruning_limiter.tracked_keys(), 2);

	let cleanup = pruning_limiter.spawn_cleanup(std::time::Duration::from_millis(5));
	tokio::time::sleep(std::time::Duration::from_millis(40)).await;
	cleanup.abort();
	assert_eq!(pruning_limiter.tracked_keys(), 0);
}

#[tokio::test]
async fn validation_errors_name_index_without_echoing_invalid_job_id_or_role() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;
	let token = valid_token(90001);

	let bad_job = format!("SENSITIVE_BAD_JOB_{}", "x".repeat(400));
	let job_payload = json!({
		"version": 1,
		"jobs": ["lint", bad_job],
		"messages": [{"role": "user", "content": "hi"}],
	});
	let (status, body) = post_decide(
		&state,
		Some(&token),
		serde_json::to_vec(&job_payload).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(body["error"], "invalid_request");
	let job_msg = body["message"].as_str().unwrap();
	assert!(job_msg.contains("index 1"), "{job_msg}");
	assert!(!job_msg.contains("SENSITIVE_BAD_JOB"), "{job_msg}");

	let bad_role = "SENSITIVE_BAD_ROLE_VALUE";
	let role_payload = json!({
		"version": 1,
		"jobs": ["lint"],
		"messages": [
			{"role": "system", "content": "ok"},
			{"role": bad_role, "content": "nope"}
		],
	});
	let (status, body) = post_decide(
		&state,
		Some(&token),
		serde_json::to_vec(&role_payload).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(body["error"], "invalid_request");
	let role_msg = body["message"].as_str().unwrap();
	assert!(role_msg.contains("index 1"), "{role_msg}");
	assert!(!role_msg.contains(bad_role), "{role_msg}");
}

#[tokio::test]
async fn caller_debug_redacts_key_material_and_error_status_falls_back_to_502() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Debug check",
			provider: "openrouter",
			base_url: None,
			model: "test-model",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-must-not-appear-in-caller-debug", VaultPurpose::ModelKey),
			key_hint: "ebug",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(key.id))
		.await
		.unwrap();

	let caller = authenticate(&state, &bearer_headers(Some(&valid_token(90001))))
		.await
		.unwrap();
	let debug_str = format!("{caller:?}");
	assert!(
		debug_str.contains("has_configured_key: true"),
		"{debug_str}"
	);
	assert!(!debug_str.contains("sk-must-not-appear"), "{debug_str}");

	let invalid_status = CiDecideError {
		status: 9999,
		error: "provider_failed".to_owned(),
		message: "provider request failed".to_owned(),
	};
	assert_eq!(invalid_status.status_code(), StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn removing_user_key_link_causes_ci_decide_to_resolve_no_model() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Removable key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-removable-key-1234", VaultPurpose::ModelKey),
			key_hint: "1234",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(key.id))
		.await
		.unwrap();
	assert!(
		monochange_app_db::model_keys::delete_user_key_link(&state.db, 1, 100)
			.await
			.unwrap()
	);

	let (status, body) = post_decide(
		&state,
		Some(&valid_token(90001)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(body["error"], "no_model_configured");
}

#[tokio::test]
async fn provider_failed_maps_upstream_statuses_and_transport_to_fixed_messages() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let mut state = test_state(&jwks, &provider).await;

	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Status map key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-status-map-test-1234", VaultPurpose::ModelKey),
			key_hint: "1234",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(key.id))
		.await
		.unwrap();

	for (upstream_status, expected_message) in [
		(
			401_u16,
			"AI provider returned HTTP 401: the provider rejected the key",
		),
		(
			402_u16,
			"AI provider returned HTTP 402: the provider reports no balance",
		),
		(
			403_u16,
			"AI provider returned HTTP 403: the provider rejected the key",
		),
		(
			429_u16,
			"AI provider returned HTTP 429: the provider rate-limited the request",
		),
		(
			400_u16,
			"AI provider returned HTTP 400: provider request failed",
		),
		(
			503_u16,
			"AI provider returned HTTP 503: provider request failed",
		),
	] {
		let mock = provider
			.mock_async(|when, then| {
				when.method(POST).path("/openrouter/chat/completions");
				then.status(upstream_status).body("RAW_UPSTREAM_ERROR_BODY");
			})
			.await;

		let (status, body) = post_decide(
			&state,
			Some(&valid_token(90001)),
			serde_json::to_vec(&valid_payload()).unwrap(),
		)
		.await;
		mock.assert_calls_async(1).await;
		mock.delete_async().await;

		assert_eq!(status, StatusCode::BAD_GATEWAY, "status {upstream_status}");
		assert_eq!(body["error"], "provider_failed");
		assert_eq!(body["message"], expected_message);
	}

	// Transport failure (connect refused on closed loopback port) -> fixed message without status.
	let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let closed_addr = closed_listener.local_addr().unwrap();
	drop(closed_listener);
	state.model_proxy_overrides.openrouter_url =
		Some(format!("http://{closed_addr}/chat/completions"));

	let (status, body) = post_decide(
		&state,
		Some(&valid_token(90001)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_GATEWAY);
	assert_eq!(body["error"], "provider_failed");
	assert_eq!(body["message"], "provider request failed");
}

#[tokio::test]
async fn provider_errors_and_unparseable_200_never_leak_key_or_marker_to_body_headers_or_logs() {
	use std::io::Write;
	use std::sync::Mutex;

	use tracing::instrument::WithSubscriber;

	#[derive(Clone, Default)]
	struct LogBuffer(Arc<Mutex<Vec<u8>>>);

	struct BufWriter(Arc<Mutex<Vec<u8>>>);

	impl Write for BufWriter {
		fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
			self.0.lock().unwrap().extend_from_slice(buf);
			Ok(buf.len())
		}

		fn flush(&mut self) -> std::io::Result<()> {
			Ok(())
		}
	}

	impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuffer {
		type Writer = BufWriter;

		fn make_writer(&'a self) -> Self::Writer {
			BufWriter(Arc::clone(&self.0))
		}
	}

	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let fake_key = "sk-fake-secret-do-not-leak-8888";
	let marker = "UPSTREAM_MARKER_DO_NOT_LEAK_9999";

	for (provider_name, path) in [
		("opencode-go", "/opencode-go/chat/completions"),
		("openrouter", "/openrouter/chat/completions"),
		("ollama", "/ollama/chat/completions"),
	] {
		let key = create_user_key(
			&state.db,
			1,
			&NewModelKey {
				label: provider_name,
				provider: provider_name,
				base_url: None,
				model: "test-model",
				sealed_api_key: &state
					.token_vault
					.seal_with_purpose(fake_key, VaultPurpose::ModelKey),
				key_hint: "8888",
			},
		)
		.await
		.unwrap();
		set_repository_link(&state.db, 100, 1, Some(key.id))
			.await
			.unwrap();

		// Upstream error carrying both fake_key and marker in body and response headers.
		let err_mock = provider
			.mock_async(|when, then| {
				when.method(POST).path(path);
				then.status(402)
					.header("x-upstream-debug", format!("{marker} {fake_key}"))
					.body(format!("upstream error: {marker} key={fake_key}"));
			})
			.await;

		let log_buf = LogBuffer::default();
		let subscriber = tracing_subscriber::fmt()
			.with_max_level(tracing::Level::TRACE)
			.with_ansi(false)
			.with_writer(log_buf.clone())
			.finish();

		let (status, body_json) = post_decide(
			&state,
			Some(&valid_token(90001)),
			serde_json::to_vec(&valid_payload()).unwrap(),
		)
		.with_subscriber(subscriber)
		.await;
		err_mock.assert_calls_async(1).await;
		err_mock.delete_async().await;

		assert_eq!(status, StatusCode::BAD_GATEWAY);
		let body_text = serde_json::to_string(&body_json).unwrap();
		let logs = String::from_utf8_lossy(&log_buf.0.lock().unwrap()).into_owned();

		assert_eq!(body_json["status"], 502);
		assert_eq!(body_json["error"], "provider_failed");
		assert_eq!(
			body_json["message"],
			"AI provider returned HTTP 402: the provider reports no balance"
		);
		for needle in [fake_key, marker] {
			assert!(
				!body_text.contains(needle),
				"{provider_name} leaked {needle} in body: {body_text}"
			);
			assert!(
				!logs.contains(needle),
				"{provider_name} leaked {needle} in logs: {logs}"
			);
		}
	}

	// Unparseable 200 OK body carrying fake_key and marker in body and response headers.
	let unparseable_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/ollama/chat/completions");
			then.status(200)
				.header("x-upstream-debug", format!("{marker} {fake_key}"))
				.body(format!("not-json {marker} {fake_key}"));
		})
		.await;

	let log_buf = LogBuffer::default();
	let subscriber = tracing_subscriber::fmt()
		.with_max_level(tracing::Level::TRACE)
		.with_ansi(false)
		.with_writer(log_buf.clone())
		.finish();

	let (status, body_json) = post_decide(
		&state,
		Some(&valid_token(90001)),
		serde_json::to_vec(&valid_payload()).unwrap(),
	)
	.with_subscriber(subscriber)
	.await;
	unparseable_mock.assert_calls_async(1).await;

	assert_eq!(status, StatusCode::BAD_GATEWAY);
	let body_text = serde_json::to_string(&body_json).unwrap();
	let logs = String::from_utf8_lossy(&log_buf.0.lock().unwrap()).into_owned();

	assert_eq!(body_json["status"], 502);
	assert_eq!(body_json["error"], "provider_failed");
	assert_eq!(body_json["message"], "provider request failed");
	for needle in [fake_key, marker] {
		assert!(!body_text.contains(needle), "leaked {needle} in body");
		assert!(!logs.contains(needle), "leaked {needle} in logs: {logs}");
	}
}

#[tokio::test]
async fn legacy_null_installation_accepts_matching_owner_after_resync_and_rejects_mismatch() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-alice-resync-backfill-1111", VaultPurpose::ModelKey),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	// Simulate an unlinked pre-#927 installation with NULL github_account_id
	// that already has a pre-existing personal model key link.
	sql::query(
		"UPDATE installations SET github_account_id = NULL, organization_id = NULL WHERE id = 1",
	)
	.execute(&state.db)
	.await
	.unwrap();
	sql::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id, created_at, updated_at
		 ) VALUES (100, 1, 'alice/repo', ?1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
	)
	.bind(key.id)
	.execute(&state.db)
	.await
	.unwrap();

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let body = serde_json::to_vec(&valid_payload()).unwrap();
	let matching = valid_token_for_owner(90001, 101);
	let mismatched = valid_token_for_owner(90001, 202);

	// Before resync, NULL github_account_id fails closed with 0 provider calls.
	let (status, response) = post_decide(&state, Some(&matching), body.clone()).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(0).await;

	// Resync fills organization_id and github_account_id from the GitHub account identity.
	let connection = state.db.begin().await.unwrap();
	let outcome = monochange_app_db::projects::link_installation_organization(
		&connection,
		1,
		&monochange_app_db::projects::AccountIdentity {
			provider: monochange_app_db::projects::GITHUB.to_owned(),
			external_id: 101,
			login: "alice".to_owned(),
			account_type: "User".to_owned(),
			avatar_url: None,
		},
	)
	.await
	.unwrap();
	assert!(matches!(
		outcome,
		monochange_app_db::projects::LinkInstallationOutcome::Linked(_)
	));
	connection.commit().await.unwrap();

	// Mismatched owner id is still rejected with 0 provider calls.
	let (status, response) = post_decide(&state, Some(&mismatched), body.clone()).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(0).await;

	// Matching owner id now succeeds.
	let (status, response) = post_decide(&state, Some(&matching), body).await;
	assert_eq!(status, StatusCode::OK, "{response}");
	provider_mock.assert_calls_async(1).await;
}

#[tokio::test]
async fn conflicting_installation_organization_link_fails_closed_for_both_owners_with_zero_provider_calls()
 {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	// Account B (github_id = 6001) owns an active organization model key.
	sql::query(
		"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
		 VALUES (20, 'github', 6001, 'other-org', 'Organization')",
	)
	.execute(&state.db)
	.await
	.unwrap();
	set_organization_key(
		&state.db,
		20,
		&NewModelKey {
			label: "Account B org key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-account-b-secret-6001", VaultPurpose::ModelKey),
			key_hint: "6001",
		},
	)
	.await
	.unwrap();

	// Installation 2 stores account A's github_account_id (5001), while its
	// organization_id points at account B's organisation (20, github_id = 6001).
	sql::query(
		"UPDATE installations SET github_account_id = 5001, organization_id = 20 WHERE id = 2",
	)
	.execute(&state.db)
	.await
	.unwrap();

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let body = serde_json::to_vec(&valid_payload()).unwrap();

	// OIDC token for account A (5001) must fail closed with 0 provider calls.
	let owner_a = valid_token_for_owner(90002, 5001);
	let (status, response) = post_decide(&state, Some(&owner_a), body.clone()).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(0).await;

	// OIDC token for account B (6001) must also fail closed with 0 provider calls.
	let owner_b = valid_token_for_owner(90002, 6001);
	let (status, response) = post_decide(&state, Some(&owner_b), body).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn legacy_linked_installation_with_null_github_account_id_stays_null_and_fails_closed() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	set_organization_key(
		&state.db,
		10,
		&NewModelKey {
			label: "Acme org key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-acme-legacy-null-5001", VaultPurpose::ModelKey),
			key_hint: "5001",
		},
	)
	.await
	.unwrap();

	// Installation 2 is linked to organization 10 (github_id = 5001) with NULL github_account_id.
	sql::query("UPDATE installations SET github_account_id = NULL WHERE id = 2")
		.execute(&state.db)
		.await
		.unwrap();

	// Running migrations must not backfill github_account_id from organizations.
	monochange_app_db::run_migrations(&state.db).await.unwrap();
	let stored_account_id: Option<i64> =
		sql::query("SELECT github_account_id FROM installations WHERE id = 2")
			.one(&state.db)
			.await
			.unwrap();
	assert_eq!(stored_account_id, None);

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let body = serde_json::to_vec(&valid_payload()).unwrap();
	let matching = valid_token_for_owner(90002, 5001);
	let (status, response) = post_decide(&state, Some(&matching), body).await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
	assert_eq!(response["error"], "repository_not_installed");
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn same_installation_relink_to_different_account_org_gives_no_key_and_zero_provider_calls() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&jwks, &provider).await;

	let alice_key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "Alice personal key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose("sk-alice-relink-1111", VaultPurpose::ModelKey),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(alice_key.id))
		.await
		.unwrap();

	// Add another user account B (github_id = 202) in organizations and relink
	// Alice's installation 1 (github_account_id = 101) to account B's org row.
	sql::query(
		"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
		 VALUES (2, 'github', 202, 'bob', 'User')",
	)
	.execute(&state.db)
	.await
	.unwrap();
	sql::query("UPDATE installations SET organization_id = 2 WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();

	// The owner-change trigger cleared Alice's link; also insert a link row directly
	// to prove the resolver STILL fails closed with 0 provider calls even if a row exists.
	sql::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (100, 1, 'alice/app', ?1)",
	)
	.bind(alice_key.id)
	.execute(&state.db)
	.await
	.unwrap();

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let body = serde_json::to_vec(&valid_payload()).unwrap();
	for owner_id in [101, 202] {
		let token = valid_token_for_owner(90001, owner_id);
		let (status, response) = post_decide(&state, Some(&token), body.clone()).await;
		assert_eq!(status, StatusCode::FORBIDDEN, "owner={owner_id} {response}");
		assert_eq!(response["error"], "repository_not_installed");
	}
	provider_mock.assert_calls_async(0).await;
}
