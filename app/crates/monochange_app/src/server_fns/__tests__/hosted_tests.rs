//! Hosted release RPC operations authenticate workflows before reading the
//! body, keep the REST routes' statuses, and answer JSON through the
//! production router.

#![cfg(not(target_arch = "wasm32"))]
// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use std::io::Write;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::task::Context;
use std::task::Poll;

use axum::Router;
use axum::body::Body;
use axum::body::Bytes;
use axum::body::HttpBody;
use axum::body::to_bytes;
use axum::extract::ConnectInfo;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::header::CONTENT_TYPE;
use axum::http::header::COOKIE;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use httpmock::Method;
use httpmock::MockServer;
use jsonwebtoken::Algorithm;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use jsonwebtoken::encode;
use leptos::prelude::*;
use leptos::reactive::computed::ScopedFuture;
use leptoskit_rpc::spec::HttpInput;
use leptoskit_rpc::spec::HttpOutput;
use leptoskit_rpc::spec::SpecOptions;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::ci_decide;
use monochange_app_api::ci_decide::CI_DECIDE_MAX_BODY_BYTES;
use monochange_app_api::ci_decide::CI_DECIDE_PER_HOUR_LIMIT;
use monochange_app_api::ci_decide::CiDecideRateLimiter;
use monochange_app_api::ci_decide::CiDecideRequest;
use monochange_app_api::github_app::GitHubAppAuth;
use monochange_app_api::model_proxy::ModelProxyOverrides;
use monochange_app_api::oidc::CI_DECIDE_AUDIENCE;
use monochange_app_api::oidc::GITHUB_ACTIONS_ISSUER;
use monochange_app_api::oidc::OidcVerifier;
use monochange_app_api::release_api::Caller;
use monochange_app_api::token_vault::VaultPurpose;
use monochange_app_db::model_keys::NewModelKey;
use monochange_app_db::model_keys::create_user_key;
use monochange_app_db::model_keys::find_key_by_id;
use monochange_app_db::model_keys::set_organization_key;
use monochange_app_db::model_keys::set_repository_link;
use monochange_app_db::sql;
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs1::LineEnding;
use rsa::rand_core::OsRng;
use rsa::traits::PublicKeyParts;
use serde_json::Value;
use serde_json::json;
use server_fn::error::FromServerFnError;
use server_fn::error::ServerFnErrorErr;
use tower::ServiceExt;
use tracing::instrument::WithSubscriber;

use super::HostedCiDecideError;
use super::HostedRpcError;
use super::hosted_ci_decide;
use super::hosted_ci_decide_path;
use super::hosted_release_commit;
use super::is_machine_path;

const API_TOKEN: &str = "test-only-monochange-token";

fn test_private_key() -> &'static str {
	static TEST_KEY: OnceLock<String> = OnceLock::new();
	TEST_KEY.get_or_init(|| {
		RsaPrivateKey::new(&mut OsRng, 2048)
			.unwrap()
			.to_pkcs1_pem(LineEnding::LF)
			.unwrap()
			.to_string()
	})
}

/// `acme/actions` connected to installation 1001, the GitHub App pointed at
/// `github`, and [`API_TOKEN`] scoped to `acme/actions`.
async fn state(github: &MockServer) -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	for statement in [
		"INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'acme-admin', 'test-only-user-token')",
		"INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type) VALUES (1, 1, 1001, 'acme', 'Organization')",
		"INSERT INTO repositories (id, installation_id, github_repo_id, github_full_name, github_private) VALUES (1, 1, 11, 'acme/actions', 0)",
	] {
		sql::query(statement).execute(&db).await.unwrap();
	}
	let secrets: AppSecrets = serde_json::from_value(json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "hosted-rpc-test-signing-key",
		"token_encryption_key": "hosted-rpc-test-token-encryption-key",
		"github_client_id": "hosted-rpc-test-client",
		"github_client_secret": "hosted-rpc-test-client-secret",
		"monochange_token": API_TOKEN,
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_app = Some(GitHubAppAuth::new(
		"123",
		test_private_key(),
		"test-only-webhook-secret",
		&github.base_url(),
	));
	state.api_token_repositories = Some(std::iter::once("acme/actions".to_string()).collect());
	github.mock(|when, then| {
		when.method(Method::POST)
			.path("/app/installations/1001/access_tokens");
		then.status(201)
			.json_body(json!({ "token": "installation-token" }));
	});
	Arc::new(state)
}

fn production_router(state: &Arc<AppState>) -> Router {
	let options = leptos::config::LeptosOptions::builder()
		.output_name(monochange_shared::routing::WEBSITE_OUTPUT_NAME)
		.build();
	let rate_limit = crate::rate_limit::RateLimit::new(
		crate::rate_limit::RateLimitConfig::default(),
		state.jwt_secret.clone(),
		server_fn::axum::server_fn_paths().map(|(path, _)| path),
	);
	crate::router::build_router(state, options, rate_limit)
}

async fn post(
	app: &Router,
	path: &str,
	token: Option<&str>,
	body: impl Into<Body>,
) -> (StatusCode, Value) {
	let mut request = Request::post(path).header(CONTENT_TYPE, "application/json");
	if let Some(token) = token {
		request = request.header(AUTHORIZATION, format!("Bearer {token}"));
	}
	let response = app
		.clone()
		.oneshot(request.body(body.into()).unwrap())
		.await
		.unwrap();
	let status = response.status();
	let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
	(
		status,
		serde_json::from_slice(&bytes).unwrap_or(Value::Null),
	)
}

fn commit_request(provider: &str, dry_run: bool) -> Value {
	json!({
		"request": {
			"provider": provider,
			"owner": "acme",
			"repository": "actions",
			"branch": "monochange/release",
			"base_branch": "main",
			"base_commit": "base-sha",
			"subject": "chore(release): prepare release",
			"body": "",
			"files": [{ "path": "Cargo.toml", "content": "[package]\n" }],
			"dry_run": dry_run,
		}
	})
}

fn release_request(head_branch: &str) -> Value {
	json!({
		"request": {
			"request": {
				"provider": "github",
				"repository": "acme/actions",
				"owner": "acme",
				"repo": "actions",
				"base_branch": "main",
				"head_branch": head_branch,
				"title": "chore(release): prepare release",
				"body": "Release notes",
				"labels": ["release"],
				"auto_merge": false,
				"commit_message": { "subject": "chore(release): prepare release" },
			},
			"tracked_paths": ["Cargo.toml"],
			"dry_run": true,
		}
	})
}

fn dispatch_request(provider: &str) -> Value {
	json!({
		"request": {
			"provider": provider,
			"owner": "acme",
			"repository": "actions",
			"workflow": "release.yml",
			"ref": "main",
			"inputs": { "version": "1.2.3" },
			"dry_run": true,
		}
	})
}

#[tokio::test]
async fn hosted_operations_answer_json_for_a_scoped_api_token() {
	let github = MockServer::start();
	let app = production_router(&state(&github).await);

	let (status, commit) = post(
		&app,
		"/api/hosted_release_commit",
		Some(API_TOKEN),
		commit_request("github", true).to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{commit}");
	assert_eq!(commit, json!({ "verified": false, "status": "dry_run" }));

	let (status, release) = post(
		&app,
		"/api/hosted_release_request",
		Some(API_TOKEN),
		release_request("monochange/release").to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{release}");
	assert_eq!(
		release,
		json!({ "head_branch": "monochange/release", "message": "dry_run" })
	);

	let (status, dispatch) = post(
		&app,
		"/api/hosted_workflow_dispatch",
		Some(API_TOKEN),
		dispatch_request("github").to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{dispatch}");
	assert_eq!(
		dispatch,
		json!({ "status": "dry_run", "workflow": "release.yml", "ref": "main" })
	);
}

#[tokio::test]
async fn hosted_operations_keep_the_rest_statuses() {
	let github = MockServer::start();
	let app = production_router(&state(&github).await);

	let (status, error) = post(
		&app,
		"/api/hosted_release_commit",
		Some(API_TOKEN),
		commit_request("gitlab", false).to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	assert_eq!(error["status"], 400);
	assert!(
		error["message"]
			.as_str()
			.unwrap()
			.contains("provider `gitlab` is not supported"),
		"{error}"
	);

	let (status, error) = post(
		&app,
		"/api/hosted_release_request",
		Some(API_TOKEN),
		release_request("bad..branch").to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");

	let (status, error) = post(
		&app,
		"/api/hosted_workflow_dispatch",
		Some(API_TOKEN),
		dispatch_request("gitlab").to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");

	let (status, error) = post(
		&app,
		"/api/hosted_release_commit",
		Some(API_TOKEN),
		"{not json",
	)
	.await;
	assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
	assert_eq!(error["status"], 400);
}

#[tokio::test]
async fn workflows_without_valid_credentials_are_refused_before_the_body() {
	let github = MockServer::start();
	let app = production_router(&state(&github).await);

	for path in [
		"/api/hosted_release_commit",
		"/api/hosted_release_request",
		"/api/hosted_workflow_dispatch",
	] {
		let (status, error) = post(&app, path, None, "{}").await;
		assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
		assert_eq!(error["status"], 401);
		assert!(
			error["message"]
				.as_str()
				.unwrap()
				.contains("Authorization: Bearer"),
			"{error}"
		);
	}

	let (status, error) = post(
		&app,
		"/api/hosted_release_commit",
		Some("wrong-token"),
		"{}",
	)
	.await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(error["message"], "invalid MONOCHANGE_TOKEN");
}

#[tokio::test]
async fn release_commits_accept_bodies_up_to_their_own_limit() {
	let github = MockServer::start();
	let app = production_router(&state(&github).await);

	// Larger than axum's 2 MiB default, inside the 8 MiB release commit limit.
	let mut request = commit_request("gitlab", false);
	request["request"]["body"] = Value::String("x".repeat(3 * 1024 * 1024));
	let (status, error) = post(
		&app,
		"/api/hosted_release_commit",
		Some(API_TOKEN),
		request.to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");

	request["request"]["body"] = Value::String("x".repeat(9 * 1024 * 1024));
	let (status, error) = post(
		&app,
		"/api/hosted_release_commit",
		Some(API_TOKEN),
		request.to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
	assert_eq!(error["status"], 413);
}

#[tokio::test]
async fn an_operation_called_without_the_gate_is_unauthenticated() {
	let github = MockServer::start();
	let state = state(&github).await;
	let owner = Owner::new();
	let (parts, ()) = Request::new(()).into_parts();
	owner.with(|| {
		provide_context(state);
		provide_context(parts);
	});
	let request: monochange_core::HostedCommitRequest =
		serde_json::from_value(commit_request("github", true)["request"].clone()).unwrap();

	let error = owner
		.with(|| ScopedFuture::new(hosted_release_commit(request)))
		.await
		.unwrap_err();
	assert_eq!(error.status, 401);
}

#[test]
fn only_hosted_operations_are_machine_paths() {
	let legacy_decide = ["/api", "ci", "decide"].join("/");
	assert!(is_machine_path("/api/hosted_release_commit"));
	assert!(is_machine_path("/api/hosted_release_request"));
	assert!(is_machine_path("/api/hosted_workflow_dispatch"));
	assert!(is_machine_path("/api/hosted_ci_decide"));
	assert_eq!(hosted_ci_decide_path(), "/api/hosted_ci_decide");
	assert!(!is_machine_path(&legacy_decide));
	assert!(!is_machine_path("/api/release-commits"));
	assert!(!is_machine_path("/api/get_session"));
}

#[test]
fn framework_failures_map_to_statuses() {
	let status = |error: ServerFnErrorErr| HostedRpcError::from_server_fn_error(error).status;
	assert_eq!(status(ServerFnErrorErr::Args("bad".into())), 400);
	assert_eq!(status(ServerFnErrorErr::MissingArg("request".into())), 400);
	assert_eq!(
		status(ServerFnErrorErr::Deserialization("bad json".into())),
		400
	);
	assert_eq!(
		status(ServerFnErrorErr::Deserialization(
			"request body exceeds the size limit".into()
		)),
		413
	);
	assert_eq!(status(ServerFnErrorErr::ServerError("boom".into())), 500);

	let unknown = HostedRpcError {
		status: 1000,
		message: "unknown".into(),
	};
	assert_eq!(unknown.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
	assert_eq!(unknown.to_string(), "HTTP 1000: unknown");
}

// ---------------------------------------------------------------------------
// hosted_ci_decide RPC tests (full production router)
// ---------------------------------------------------------------------------

struct OidcTestKeys {
	pkcs1_der: Vec<u8>,
	jwks_json: String,
}

fn generate_oidc_keys(kid: &str) -> OidcTestKeys {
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
	OidcTestKeys {
		pkcs1_der,
		jwks_json,
	}
}

fn oidc_primary_keys() -> &'static OidcTestKeys {
	static KEYS: OnceLock<OidcTestKeys> = OnceLock::new();
	KEYS.get_or_init(|| generate_oidc_keys("hosted-ci-decide-key-1"))
}

fn oidc_rogue_keys() -> &'static OidcTestKeys {
	static KEYS: OnceLock<OidcTestKeys> = OnceLock::new();
	KEYS.get_or_init(|| generate_oidc_keys("hosted-ci-decide-key-1"))
}

fn sign_oidc_jwt(
	keys: &OidcTestKeys,
	iss: &str,
	aud: &str,
	exp: i64,
	nbf: i64,
	repository_id: &Value,
) -> String {
	let owner_id = if repository_id == &json!("90001") {
		"101"
	} else {
		"5001"
	};
	let claims = json!({
		"iss": iss,
		"aud": aud,
		"exp": exp,
		"nbf": nbf,
		"iat": nbf,
		"repository": "acme/actions",
		"repository_id": repository_id,
		"repository_owner": "acme",
		"repository_owner_id": owner_id,
	});
	encode(
		&Header {
			alg: Algorithm::RS256,
			kid: Some("hosted-ci-decide-key-1".to_owned()),
			..Default::default()
		},
		&claims,
		&EncodingKey::from_rsa_der(&keys.pkcs1_der),
	)
	.unwrap()
}

fn decide_oidc_token(repo_id: i64) -> String {
	let now = chrono::Utc::now().timestamp();
	sign_oidc_jwt(
		oidc_primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!(repo_id.to_string()),
	)
}

fn release_oidc_token(repo_id: i64) -> String {
	let now = chrono::Utc::now().timestamp();
	sign_oidc_jwt(
		oidc_primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		"monochange.dev",
		now + 600,
		now - 10,
		&json!(repo_id.to_string()),
	)
}

fn decide_rpc_payload() -> Value {
	json!({
		"request": {
			"version": 1,
			"jobs": ["lint", "ios"],
			"messages": [
				{ "role": "system", "content": "Decide which CI jobs run." },
				{ "role": "user", "content": "Changed files: ios/App.swift" }
			]
		}
	})
}

async fn decide_state(jwks: &MockServer, provider: &MockServer) -> Arc<AppState> {
	jwks.mock_async(|when, then| {
		when.method(Method::GET).path("/.well-known/jwks");
		then.status(200).body(oidc_primary_keys().jwks_json.clone());
	})
	.await;

	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	for statement in [
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES (1, 101, 'alice', 'tok')",
		"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
		 VALUES
		    (1, 'github', 101, 'alice', 'User'),
		    (10, 'github', 5001, 'acme', 'Organization')",
		"INSERT INTO installations (
			id, user_id, github_installation_id, github_account_id, github_account_login,
			github_account_type, organization_id
		 ) VALUES
		    (1, 1, 1001, 101, 'alice', 'User', 1),
		    (2, 1, 1002, 5001, 'acme', 'Organization', 10)",
		"INSERT INTO repositories (id, installation_id, github_repo_id, github_full_name)
		 VALUES
		    (100, 1, 90001, 'alice/app'),
		    (200, 2, 90002, 'acme/actions')",
	] {
		sql::query(statement).execute(&db).await.unwrap();
	}

	let secrets: AppSecrets = serde_json::from_value(json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "hosted-ci-decide-jwt-secret",
		"token_encryption_key": "hosted-ci-decide-vault-key",
		"github_client_id": "hosted-ci-decide-client",
		"github_client_secret": "hosted-ci-decide-client-secret",
		"monochange_token": API_TOKEN,
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.oidc =
		Arc::new(OidcVerifier::new("monochange.dev").with_jwks_url(&jwks.url("/.well-known/jwks")));
	state.api_token_repositories = Some(std::iter::once("acme/actions".to_string()).collect());
	state.model_proxy_overrides = ModelProxyOverrides {
		openrouter_url: Some(provider.url("/openrouter/chat/completions")),
		opencode_go_url: Some(provider.url("/opencode-go/chat/completions")),
		ollama_url: Some(provider.url("/ollama/chat/completions")),
	};
	Arc::new(state)
}

fn production_router_with_rate_limit(
	state: &Arc<AppState>,
	config: crate::rate_limit::RateLimitConfig,
) -> Router {
	let options = leptos::config::LeptosOptions::builder()
		.output_name(monochange_shared::routing::WEBSITE_OUTPUT_NAME)
		.build();
	let rate_limit = crate::rate_limit::RateLimit::new(
		config,
		state.jwt_secret.clone(),
		server_fn::axum::server_fn_paths().map(|(path, _)| path),
	);
	crate::router::build_router(state, options, rate_limit)
}

struct CountingBody {
	polls: Arc<AtomicUsize>,
	panic_on_poll: bool,
	data: Option<Bytes>,
}

impl CountingBody {
	fn never_read() -> (Self, Arc<AtomicUsize>) {
		let polls = Arc::new(AtomicUsize::new(0));
		(
			Self {
				polls: Arc::clone(&polls),
				panic_on_poll: true,
				data: None,
			},
			polls,
		)
	}
}

impl HttpBody for CountingBody {
	type Data = Bytes;
	type Error = std::io::Error;

	fn poll_frame(
		mut self: Pin<&mut Self>,
		_cx: &mut Context<'_>,
	) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
		self.polls.fetch_add(1, Ordering::SeqCst);
		assert!(
			!self.panic_on_poll,
			"request body must not be polled before auth, installation check, and rate limit"
		);
		Poll::Ready(
			self.data
				.take()
				.map(|bytes| Ok(http_body::Frame::data(bytes))),
		)
	}
}

#[test]
fn hosted_ci_decide_is_in_the_public_exported_rpc_spec() {
	let options = SpecOptions::new("monochange", env!("CARGO_PKG_VERSION"));
	let spec = leptoskit_rpc::spec::collect(&options).expect("RPC spec collection must succeed");
	let public_spec = spec.public();

	let function = public_spec
		.functions
		.iter()
		.find(|entry| entry.name == "hosted_ci_decide")
		.expect("hosted_ci_decide must be present in the public RPC spec");

	assert!(!function.internal, "hosted_ci_decide must not be internal");
	assert_eq!(function.path, "/api/hosted_ci_decide");
	assert_eq!(function.method, "POST");
	assert_eq!(function.input, HttpInput::Json);
	assert_eq!(function.output, HttpOutput::Json);
	assert_eq!(function.tags, vec!["hosted".to_owned()]);
	assert_eq!(function.params.len(), 1);
	assert_eq!(function.params[0].name, "request");
	assert!(function.params[0].required);
	assert!(!function.docs.is_empty());
	assert!(spec.schemas.contains_key("CiDecideRequest"));
	assert!(spec.schemas.contains_key("CiDecideResponse"));
}

#[test]
fn hosted_ci_decide_error_maps_framework_failures_without_echoing_input() {
	let cases = [
		(
			ServerFnErrorErr::Deserialization(
				"request body exceeds the size limit set by axum's `DefaultBodyLimit`".into(),
			),
			413,
			"request_too_large",
		),
		// Untrusted serde text mentioning "size limit" must NOT trigger 413.
		(
			ServerFnErrorErr::Deserialization(
				"unknown field `size limit`, expected `version`".into(),
			),
			422,
			"invalid_request",
		),
		(
			ServerFnErrorErr::Args("SECRET_ARG_VALUE".into()),
			422,
			"invalid_request",
		),
		(
			ServerFnErrorErr::MissingArg("SECRET_MISSING".into()),
			422,
			"invalid_request",
		),
		(
			ServerFnErrorErr::Request("SECRET_REQ".into()),
			422,
			"invalid_request",
		),
		(
			ServerFnErrorErr::ServerError("SECRET_INTERNAL".into()),
			502,
			"provider_failed",
		),
	];

	for (err, expected_status, expected_code) in cases {
		let mapped = HostedCiDecideError::from_server_fn_error(err);
		assert_eq!(mapped.status, expected_status);
		assert_eq!(mapped.error, expected_code);
		assert!(!mapped.message.contains("SECRET_"), "{mapped:?}");
		assert!(!mapped.message.contains("unknown field"), "{mapped:?}");
		assert!(!mapped.message.contains("DefaultBodyLimit"), "{mapped:?}");
	}

	let fallback = HostedCiDecideError {
		status: 9999,
		error: "provider_failed".into(),
		message: "provider request failed".into(),
	};
	assert_eq!(fallback.status_code(), StatusCode::BAD_GATEWAY);
	assert_eq!(
		fallback.to_string(),
		"HTTP 9999 provider_failed: provider request failed"
	);
}

#[tokio::test]
async fn legacy_decide_path_returns_404_on_production_router() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = decide_state(&jwks, &provider).await;
	let app = production_router(&state);

	let legacy_path = ["/api", "ci", "decide"].join("/");
	let response = app
		.oneshot(
			Request::post(&legacy_path)
				.header(CONTENT_TYPE, "application/json")
				.header(
					AUTHORIZATION,
					format!("Bearer {}", decide_oidc_token(90001)),
				)
				.body(Body::from(decide_rpc_payload().to_string()))
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn decide_gate_refuses_bad_auth_uninstalled_and_rate_limited_before_reading_body() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let mut state = (*decide_state(&jwks, &provider).await).clone();
	state.ci_decide_rate_limiter = CiDecideRateLimiter::new(1);
	let state = Arc::new(state);
	let app = production_router(&state);
	let now = chrono::Utc::now().timestamp();

	let bad_sig = sign_oidc_jwt(
		oidc_rogue_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!("90001"),
	);
	let expired = sign_oidc_jwt(
		oidc_primary_keys(),
		GITHUB_ACTIONS_ISSUER,
		CI_DECIDE_AUDIENCE,
		now - 120,
		now - 300,
		&json!("90001"),
	);
	let wrong_iss = sign_oidc_jwt(
		oidc_primary_keys(),
		"https://evil.example.com",
		CI_DECIDE_AUDIENCE,
		now + 600,
		now - 10,
		&json!("90001"),
	);
	let release_aud = release_oidc_token(90001);

	// Every 401 case must return 401 invalid_token with zero body polls.
	for (label, token) in [
		("missing", None),
		("monochange_token", Some(API_TOKEN)),
		("release_audience", Some(release_aud.as_str())),
		("bad_sig", Some(bad_sig.as_str())),
		("expired", Some(expired.as_str())),
		("wrong_iss", Some(wrong_iss.as_str())),
	] {
		let (body, polls) = CountingBody::never_read();
		let (status, payload) = post(&app, "/api/hosted_ci_decide", token, Body::new(body)).await;
		assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}: {payload}");
		assert_eq!(payload["status"], 401, "{label}");
		assert_eq!(payload["error"], "invalid_token", "{label}");
		assert_eq!(polls.load(Ordering::SeqCst), 0, "{label} polled body");
	}

	// Uninstalled repo -> 403 repository_not_installed with zero body polls.
	let unknown_token = decide_oidc_token(777_777);
	let (body, polls) = CountingBody::never_read();
	let (status, payload) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&unknown_token),
		Body::new(body),
	)
	.await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{payload}");
	assert_eq!(payload["status"], 403);
	assert_eq!(payload["error"], "repository_not_installed");
	assert_eq!(polls.load(Ordering::SeqCst), 0);

	// Suspended installation -> 403 repository_not_installed with zero body polls.
	sql::query("UPDATE installations SET target_type = 'suspended' WHERE id = 2")
		.execute(&state.db)
		.await
		.unwrap();
	let suspended_token = decide_oidc_token(90002);
	let (body, polls) = CountingBody::never_read();
	let (status, payload) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&suspended_token),
		Body::new(body),
	)
	.await;
	assert_eq!(status, StatusCode::FORBIDDEN, "{payload}");
	assert_eq!(payload["status"], 403);
	assert_eq!(payload["error"], "repository_not_installed");
	assert_eq!(polls.load(Ordering::SeqCst), 0);

	// Consume repo 90001's 1-request quota with an invalid body, then prove the
	// next request returns 429 rate_limited with zero body polls.
	let valid = decide_oidc_token(90001);
	let (status, payload) = post(&app, "/api/hosted_ci_decide", Some(&valid), "{bad").await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{payload}");
	assert_eq!(payload["error"], "invalid_request");

	let (body, polls) = CountingBody::never_read();
	let (status, payload) =
		post(&app, "/api/hosted_ci_decide", Some(&valid), Body::new(body)).await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{payload}");
	assert_eq!(payload["status"], 429);
	assert_eq!(payload["error"], "rate_limited");
	assert_eq!(polls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn decide_audience_token_is_refused_by_release_operations_and_callers_cannot_cross() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = decide_state(&jwks, &provider).await;
	let app = production_router(&state);

	let decide_token = decide_oidc_token(90002);
	for (path, payload) in [
		("/api/hosted_release_commit", commit_request("github", true)),
		(
			"/api/hosted_release_request",
			release_request("monochange/release"),
		),
		("/api/hosted_workflow_dispatch", dispatch_request("github")),
	] {
		let (status, error) = post(&app, path, Some(&decide_token), payload.to_string()).await;
		assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {error}");
		assert_eq!(error["status"], 401, "{path}");
	}

	// Direct invocation of hosted_ci_decide without CiDecideCaller (even with a
	// hosted release `Caller` present in extensions) must return 401 invalid_token.
	let owner = Owner::new();
	let mut req = Request::new(());
	req.extensions_mut().insert(Caller::ApiToken);
	let (parts, ()) = req.into_parts();
	owner.with(|| {
		provide_context(Arc::clone(&state));
		provide_context(parts);
	});
	let decide_req: CiDecideRequest =
		serde_json::from_value(decide_rpc_payload()["request"].clone()).unwrap();
	let err = owner
		.with(|| ScopedFuture::new(hosted_ci_decide(decide_req)))
		.await
		.unwrap_err();
	assert_eq!(err.status, 401);
	assert_eq!(err.error, "invalid_token");

	// Direct invocation of hosted_release_commit with a CiDecideCaller (and no
	// release `Caller`) must return 401.
	let mut headers = HeaderMap::new();
	headers.insert(
		AUTHORIZATION,
		HeaderValue::from_str(&format!("Bearer {}", decide_oidc_token(90001))).unwrap(),
	);
	let ci_caller = ci_decide::authenticate(&state, &headers).await.unwrap();
	let owner2 = Owner::new();
	let mut req2 = Request::new(());
	req2.extensions_mut().insert(ci_caller);
	let (parts2, ()) = req2.into_parts();
	owner2.with(|| {
		provide_context(Arc::clone(&state));
		provide_context(parts2);
	});
	let release_req: monochange_core::HostedCommitRequest =
		serde_json::from_value(commit_request("github", true)["request"].clone()).unwrap();
	let err2 = owner2
		.with(|| ScopedFuture::new(hosted_release_commit(release_req)))
		.await
		.unwrap_err();
	assert_eq!(err2.status, 401);
}

#[tokio::test]
async fn decide_unknown_fields_oversize_undecodable_and_stream_errors_never_echo_content() {
	struct SecretFailingBody;

	impl HttpBody for SecretFailingBody {
		type Data = Bytes;
		type Error = std::io::Error;

		fn poll_frame(
			self: Pin<&mut Self>,
			_cx: &mut Context<'_>,
		) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
			Poll::Ready(Some(Err(std::io::Error::other(
				"SECRET_STREAM_ERROR_SHOULD_NOT_ECHO",
			))))
		}
	}

	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = decide_state(&jwks, &provider).await;
	let app = production_router(&state);
	let token = decide_oidc_token(90001);

	let bad_cases = [
		(
			"unknown_request_field",
			json!({
				"request": {
					"version": 1,
					"jobs": ["lint"],
					"messages": [{"role": "user", "content": "hi"}],
					"extra_secret_key": "SECRET_EXTRA_VAL",
				}
			})
			.to_string(),
			"SECRET_EXTRA_VAL",
		),
		(
			"unknown_message_field",
			json!({
				"request": {
					"version": 1,
					"jobs": ["lint"],
					"messages": [{"role": "user", "content": "hi", "extra_msg": "SECRET_MSG_VAL"}],
				}
			})
			.to_string(),
			"SECRET_MSG_VAL",
		),
		(
			"undecodable_json",
			"{not json SECRET_BAD_JSON".to_owned(),
			"SECRET_BAD_JSON",
		),
		(
			"missing_request_wrapper",
			json!({"other": "SECRET_MISSING_WRAPPER"}).to_string(),
			"SECRET_MISSING_WRAPPER",
		),
		(
			"bad_job_id",
			json!({
				"request": {
					"version": 1,
					"jobs": ["lint", "SECRET_BAD_JOB_ID with spaces"],
					"messages": [{"role": "user", "content": "hi"}],
				}
			})
			.to_string(),
			"SECRET_BAD_JOB_ID",
		),
		(
			"bad_role",
			json!({
				"request": {
					"version": 1,
					"jobs": ["lint"],
					"messages": [{"role": "SECRET_BAD_ROLE", "content": "hi"}],
				}
			})
			.to_string(),
			"SECRET_BAD_ROLE",
		),
	];

	for (label, raw, secret_needle) in bad_cases {
		let (status, body) = post(&app, "/api/hosted_ci_decide", Some(&token), raw).await;
		let body_text = body.to_string();
		assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{label}: {body}");
		assert_eq!(body["status"], 422, "{label}");
		assert_eq!(body["error"], "invalid_request", "{label}");
		assert!(
			!body_text.contains(secret_needle),
			"{label} echoed {secret_needle}: {body_text}"
		);
		assert!(
			!body_text.contains("unknown field"),
			"{label} leaked serde diagnostics: {body_text}"
		);
	}

	// Stream read error -> 422 invalid_request (not 413), no echo of stream error text.
	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token),
		Body::new(SecretFailingBody),
	)
	.await;
	let body_text = body.to_string();
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
	assert_eq!(body["status"], 422);
	assert_eq!(body["error"], "invalid_request");
	assert!(!body_text.contains("SECRET_STREAM_ERROR"), "{body_text}");

	// Oversize body (> 256 KiB) -> 413 request_too_large, no echo of body content.
	let mut oversize = "SECRET_OVERSIZE_PAYLOAD_".to_owned();
	oversize.push_str(&"x".repeat(CI_DECIDE_MAX_BODY_BYTES + 64));
	let (status, body) = post(&app, "/api/hosted_ci_decide", Some(&token), oversize).await;
	let body_text = body.to_string();
	assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
	assert_eq!(body["status"], 413);
	assert_eq!(body["error"], "request_too_large");
	assert!(
		!body_text.contains("SECRET_OVERSIZE_PAYLOAD"),
		"{body_text}"
	);
}

#[tokio::test]
async fn decide_end_to_end_happy_path_resolution_order_and_rate_limits_through_router() {
	let jwks = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = decide_state(&jwks, &provider).await;

	// Use a generous IP burst so the 60/hr per-repo test exercises the repo limiter.
	let ip_cfg = crate::rate_limit::RateLimitConfig {
		anonymous: crate::rate_limit::RateLimitTier {
			per_minute: NonZeroU32::new(600).unwrap(),
			burst: NonZeroU32::new(200).unwrap(),
		},
		authenticated: crate::rate_limit::RateLimitTier {
			per_minute: NonZeroU32::new(600).unwrap(),
			burst: NonZeroU32::new(200).unwrap(),
		},
	};
	let app = production_router_with_rate_limit(&state, ip_cfg);

	let token_user_repo = decide_oidc_token(90001);
	let token_org_repo = decide_oidc_token(90002);

	// 1. No key configured -> 404 no_model_configured.
	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token_user_repo),
		decide_rpc_payload().to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
	assert_eq!(body["status"], 404);
	assert_eq!(body["error"], "no_model_configured");

	// 2. Link a personal key -> 200 OK and updates last_used_at.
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
				.seal_with_purpose("sk-user-router-key-1111", VaultPurpose::ModelKey),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(user_key.id))
		.await
		.unwrap();
	// Seed a legacy personal link on org repo 200 to prove it is never used.
	sql::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (200, 2, 'acme/actions', ?1)",
	)
	.bind(user_key.id)
	.execute(&state.db)
	.await
	.unwrap();

	let user_mock = provider
		.mock_async(|when, then| {
			when.method(Method::POST)
				.path("/openrouter/chat/completions")
				.header("authorization", "Bearer sk-user-router-key-1111");
			then.status(200).json_body(json!({
				"choices": [{
					"message": {
						"content": "{\"lint\":{\"run\":false,\"reason\":\"no rust\"},\"ios\":{\"run\":true,\"reason\":\"swift changed\"}}"
					}
				}]
			}));
		})
		.await;

	// Org repo with only a legacy personal link returns 404 and makes 0 provider calls.
	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token_org_repo),
		decide_rpc_payload().to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
	assert_eq!(body["error"], "no_model_configured");
	user_mock.assert_calls_async(0).await;

	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token_user_repo),
		decide_rpc_payload().to_string(),
	)
	.await;
	user_mock.assert_calls_async(1).await;
	user_mock.delete_async().await;
	assert_eq!(status, StatusCode::OK, "{body}");
	assert_eq!(body["provider"], "openrouter");
	assert_eq!(body["model"], "deepseek/deepseek-v4.1-flash");
	assert_eq!(body["decisions"]["lint"]["run"], false);
	assert_eq!(body["decisions"]["ios"]["run"], true);
	let updated_user_key = find_key_by_id(&state.db, user_key.id)
		.await
		.unwrap()
		.unwrap();
	assert!(updated_user_key.last_used_at.is_some());

	// 3. Organization repo uses the organization key once configured.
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
				.seal_with_purpose("sk-org-router-key-9999", VaultPurpose::ModelKey),
			key_hint: "9999",
		},
	)
	.await
	.unwrap();
	let org_mock = provider
		.mock_async(|when, then| {
			when.method(Method::POST)
				.path("/opencode-go/chat/completions")
				.header("authorization", "Bearer sk-org-router-key-9999")
				.header_exists("x-opencode-session");
			then.status(200).json_body(json!({
				"choices": [{
					"message": {
						"content": "{\"lint\":{\"run\":true,\"reason\":\"org\"},\"ios\":{\"run\":false,\"reason\":\"org\"}}"
					}
				}]
			}));
		})
		.await;

	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token_org_repo),
		decide_rpc_payload().to_string(),
	)
	.await;
	org_mock.assert_calls_async(1).await;
	org_mock.delete_async().await;
	assert_eq!(status, StatusCode::OK, "{body}");
	assert_eq!(body["provider"], "opencode-go");
	assert_eq!(body["model"], "deepseek-v4.1-flash");
	let updated_org_key = find_key_by_id(&state.db, org_key.id)
		.await
		.unwrap()
		.unwrap();
	assert!(updated_org_key.last_used_at.is_some());

	// 4. Removing the user key link returns 404 no_model_configured.
	set_repository_link(&state.db, 100, 1, None).await.unwrap();
	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token_user_repo),
		decide_rpc_payload().to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
	assert_eq!(body["error"], "no_model_configured");

	// 5. Remaining 57 requests on repo 90001 pass the 60/hr repo limit; 61st gets 429.
	for attempt in 3..CI_DECIDE_PER_HOUR_LIMIT {
		let (status, body) = post(
			&app,
			"/api/hosted_ci_decide",
			Some(&token_user_repo),
			decide_rpc_payload().to_string(),
		)
		.await;
		assert_eq!(status, StatusCode::NOT_FOUND, "attempt {attempt}: {body}");
	}
	let (status, body) = post(
		&app,
		"/api/hosted_ci_decide",
		Some(&token_user_repo),
		decide_rpc_payload().to_string(),
	)
	.await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
	assert_eq!(body["status"], 429);
	assert_eq!(body["error"], "rate_limited");

	// 6. Per-IP anonymous limit on production_router rejects with matching
	// {"status":429,"error":"rate_limited","message":...} shape and never polls body,
	// even when carrying a valid browser session cookie.
	let tight_ip_cfg = crate::rate_limit::RateLimitConfig {
		anonymous: crate::rate_limit::RateLimitTier {
			per_minute: NonZeroU32::new(1).unwrap(),
			burst: NonZeroU32::new(1).unwrap(),
		},
		authenticated: crate::rate_limit::RateLimitTier {
			per_minute: NonZeroU32::new(600).unwrap(),
			burst: NonZeroU32::new(600).unwrap(),
		},
	};
	let tight_app = production_router_with_rate_limit(&state, tight_ip_cfg);
	let session_cookie = format!(
		"{}={}",
		monochange_app_api::oauth::SESSION_COOKIE_NAME,
		monochange_app_api::create_token(&state.jwt_secret, 1, 101, "alice", 0).unwrap()
	);
	let peer: SocketAddr = "198.51.100.77:55555".parse().unwrap();

	let mut req1 = Request::post("/api/hosted_ci_decide")
		.header(CONTENT_TYPE, "application/json")
		.header(COOKIE, &session_cookie)
		.body(Body::empty())
		.unwrap();
	req1.extensions_mut().insert(ConnectInfo(peer));
	let resp1 = tight_app.clone().oneshot(req1).await.unwrap();
	assert_eq!(resp1.status(), StatusCode::UNAUTHORIZED);
	assert_eq!(
		resp1.headers().get("ratelimit").unwrap().to_str().unwrap(),
		"\"anonymous\";r=0"
	);

	let (body2, polls2) = CountingBody::never_read();
	let mut req2 = Request::post("/api/hosted_ci_decide")
		.header(CONTENT_TYPE, "application/json")
		.header(COOKIE, &session_cookie)
		.body(Body::new(body2))
		.unwrap();
	req2.extensions_mut().insert(ConnectInfo(peer));
	let resp2 = tight_app.clone().oneshot(req2).await.unwrap();
	assert_eq!(resp2.status(), StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(polls2.load(Ordering::SeqCst), 0);
	assert_eq!(
		resp2.headers().get(CONTENT_TYPE).unwrap().to_str().unwrap(),
		"application/json"
	);
	let ip_bytes = to_bytes(resp2.into_body(), 65_536).await.unwrap();
	let ip_json: Value = serde_json::from_slice(&ip_bytes).unwrap();
	assert_eq!(ip_json["status"], 429);
	assert_eq!(ip_json["error"], "rate_limited");
	assert!(
		ip_json["message"]
			.as_str()
			.is_some_and(|message| message.contains("Too many requests")),
		"{ip_json}"
	);
}

#[tokio::test]
async fn decide_502_fixed_messages_and_no_provider_leak_through_production_router() {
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
	let state = decide_state(&jwks, &provider).await;
	let app = production_router(&state);
	let token = decide_oidc_token(90001);

	let fake_key = "sk-router-fake-secret-do-not-leak-7777";
	let marker = "ROUTER_UPSTREAM_MARKER_DO_NOT_LEAK_8888";

	// Fixed status-to-message mapping through the real router.
	let status_key = create_user_key(
		&state.db,
		1,
		&NewModelKey {
			label: "OpenRouter status",
			provider: "openrouter",
			base_url: None,
			model: "test-model",
			sealed_api_key: &state
				.token_vault
				.seal_with_purpose(fake_key, VaultPurpose::ModelKey),
			key_hint: "7777",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, 100, 1, Some(status_key.id))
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
				when.method(Method::POST)
					.path("/openrouter/chat/completions");
				then.status(upstream_status)
					.header("x-upstream-debug", format!("{marker} {fake_key}"))
					.body(format!("RAW_UPSTREAM {marker} {fake_key}"));
			})
			.await;
		let (status, body) = post(
			&app,
			"/api/hosted_ci_decide",
			Some(&token),
			decide_rpc_payload().to_string(),
		)
		.await;
		mock.assert_calls_async(1).await;
		mock.delete_async().await;

		assert_eq!(status, StatusCode::BAD_GATEWAY, "status {upstream_status}");
		assert_eq!(body["status"], 502);
		assert_eq!(body["error"], "provider_failed");
		assert_eq!(body["message"], expected_message);
		assert!(!body.to_string().contains(marker));
		assert!(!body.to_string().contains(fake_key));
	}

	// Verify no-leak into body, response headers, or tracing logs across all 3 preset providers.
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
				key_hint: "7777",
			},
		)
		.await
		.unwrap();
		set_repository_link(&state.db, 100, 1, Some(key.id))
			.await
			.unwrap();

		let mock = provider
			.mock_async(|when, then| {
				when.method(Method::POST).path(path);
				then.status(402)
					.header("x-upstream-debug", format!("{marker} {fake_key}"))
					.body(format!("upstream error {marker} {fake_key}"));
			})
			.await;

		let log_buf = LogBuffer::default();
		let subscriber = tracing_subscriber::fmt()
			.with_max_level(tracing::Level::TRACE)
			.with_ansi(false)
			.with_writer(log_buf.clone())
			.finish();

		let req = Request::post("/api/hosted_ci_decide")
			.header(CONTENT_TYPE, "application/json")
			.header(AUTHORIZATION, format!("Bearer {token}"))
			.body(Body::from(decide_rpc_payload().to_string()))
			.unwrap();
		let resp = app
			.clone()
			.oneshot(req)
			.with_subscriber(subscriber)
			.await
			.unwrap();
		mock.assert_calls_async(1).await;
		mock.delete_async().await;

		assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
		let headers_text = format!("{:?}", resp.headers());
		let body_bytes = to_bytes(resp.into_body(), 65_536).await.unwrap();
		let body_text = String::from_utf8(body_bytes.to_vec()).unwrap();
		let logs = String::from_utf8_lossy(&log_buf.0.lock().unwrap()).into_owned();
		for needle in [fake_key, marker] {
			assert!(
				!body_text.contains(needle),
				"{provider_name} leaked in body"
			);
			assert!(
				!headers_text.contains(needle),
				"{provider_name} leaked in headers"
			);
			assert!(!logs.contains(needle), "{provider_name} leaked in logs");
		}
	}

	// Unparseable 200 OK body carrying marker & fake key -> 502 provider_failed, no leak.
	let unparseable_mock = provider
		.mock_async(|when, then| {
			when.method(Method::POST).path("/ollama/chat/completions");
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
	let req = Request::post("/api/hosted_ci_decide")
		.header(CONTENT_TYPE, "application/json")
		.header(AUTHORIZATION, format!("Bearer {token}"))
		.body(Body::from(decide_rpc_payload().to_string()))
		.unwrap();
	let resp = app
		.clone()
		.oneshot(req)
		.with_subscriber(subscriber)
		.await
		.unwrap();
	unparseable_mock.assert_calls_async(1).await;
	assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
	let headers_text = format!("{:?}", resp.headers());
	let body_bytes = to_bytes(resp.into_body(), 65_536).await.unwrap();
	let body_text = String::from_utf8(body_bytes.to_vec()).unwrap();
	let body_json: Value = serde_json::from_str(&body_text).unwrap();
	let logs = String::from_utf8_lossy(&log_buf.0.lock().unwrap()).into_owned();
	assert_eq!(body_json["status"], 502);
	assert_eq!(body_json["error"], "provider_failed");
	assert_eq!(body_json["message"], "provider request failed");
	for needle in [fake_key, marker] {
		assert!(!body_text.contains(needle));
		assert!(!headers_text.contains(needle));
		assert!(!logs.contains(needle));
	}
}
