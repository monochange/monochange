//! Signing in with GitHub, and the session cookie.

#![cfg(not(target_arch = "wasm32"))]
// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::http::Request;
use axum::http::header::COOKIE;
use axum::http::header::SET_COOKIE;
use axum_extra::extract::cookie::Cookie;
use axum_extra::extract::cookie::CookieJar;
use httpmock::Method::GET;
use httpmock::Method::POST;
use httpmock::MockServer;
use leptos::prelude::*;
use leptos::reactive::computed::ScopedFuture;
use leptos_axum::ResponseOptions;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::oauth;
use monochange_app_db::sql;

use super::GitHubUserTokenResponse;
use super::Refusal;
use super::SignIn;
use super::begin_sign_in;
use super::claim_sign_in;
use super::get_session;
use super::github_user_access_token;
use super::logout;
use super::parse_token_response;

async fn state() -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "server-function-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "client-test-id",
		"github_client_secret": "client-test-secret",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	// Any accidental exchange must fail locally instead of contacting GitHub.
	state.http = reqwest::Client::builder()
		.proxy(reqwest::Proxy::all("http://127.0.0.1:9").unwrap())
		.build()
		.unwrap();
	Arc::new(state)
}

async fn state_with_server(server: &MockServer) -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "server-function-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "client-test-id",
		"github_client_secret": "client-test-secret",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_oauth_origin = server.base_url();
	state.github_api_origin = server.base_url();
	Arc::new(state)
}

async fn insert_expired_refreshable_user(state: &AppState) {
	let now = chrono::Utc::now().timestamp();
	sql::query(
		"INSERT INTO users (
			id, github_id, github_login, github_access_token, github_refresh_token,
			github_access_token_expires_at, github_refresh_token_expires_at
		 ) VALUES (1, 101, 'alice', 'old-access', 'old-refresh', ?1, ?2)",
	)
	.bind(now - 1)
	.bind(now + 3600)
	.execute(&state.db)
	.await
	.unwrap();
}

fn context(state: Arc<AppState>, cookie_header: Option<String>) -> (Owner, ResponseOptions) {
	let owner = Owner::new();
	let response = ResponseOptions::default();
	let mut request = Request::new(());

	if let Some(cookie) = cookie_header {
		request
			.headers_mut()
			.insert(COOKIE, cookie.parse().unwrap());
	}

	let (parts, ()) = request.into_parts();
	owner.with(|| {
		provide_context(state);
		provide_context(response.clone());
		provide_context(parts);
	});
	(owner, response)
}

/// Finishes the sign-in `pending` in a browser that holds `cookie`.
async fn finish(
	state: &AppState,
	cookie: &Cookie<'static>,
	pending: &str,
	code: &str,
) -> Result<SignIn, Refusal> {
	let jar = CookieJar::new().add(cookie.clone());

	claim_sign_in(state, &jar, pending)
		.await?
		.finish(code)
		.await
}

fn response_cookie(response: &ResponseOptions) -> Cookie<'static> {
	let value = response.0.read().unwrap().headers[SET_COOKIE]
		.to_str()
		.unwrap()
		.to_string();
	Cookie::parse_encoded(value).unwrap().into_owned()
}

#[test]
fn expiring_user_tokens_require_complete_refresh_credentials() {
	let incomplete = GitHubUserTokenResponse {
		access_token: Some("access".to_string()),
		expires_in: Some(28_800),
		..GitHubUserTokenResponse::default()
	};
	assert!(
		incomplete
			.into_token()
			.unwrap_err()
			.to_string()
			.contains("without refresh credentials")
	);

	let legacy = GitHubUserTokenResponse {
		access_token: Some("legacy-access".to_string()),
		expires_in: None,
		..GitHubUserTokenResponse::default()
	}
	.into_token()
	.unwrap();
	assert_eq!(legacy.access_token, "legacy-access");
	assert!(legacy.access_token_expires_at.is_none());
}

#[tokio::test]
async fn signing_in_starts_with_the_cookie_that_validates_githubs_answer() {
	let state = state().await;
	let (login_url, cookie) = begin_sign_in(&state, None).unwrap();
	let login_url = url::Url::parse(&login_url).unwrap();
	let nonce = login_url
		.query_pairs()
		.find(|(name, _)| name == "state")
		.unwrap()
		.1
		.into_owned();
	assert!(
		login_url
			.query_pairs()
			.any(|(name, value)| name == "client_id" && value == "client-test-id")
	);
	assert!(login_url.query_pairs().any(|(name, value)| {
		name == "redirect_uri" && value == "https://monochange.dev/auth/callback"
	}));
	assert!(
		login_url
			.query_pairs()
			.any(|(name, value)| { name == "code_challenge_method" && value == "S256" })
	);

	assert!(
		login_url
			.query_pairs()
			.any(|(name, value)| name == "code_challenge" && !value.is_empty())
	);
	assert!(!login_url.query_pairs().any(|(name, _)| name == "scope"));
	let cookie = Cookie::parse_encoded(cookie).unwrap();
	assert_eq!(cookie.name(), oauth::OAUTH_COOKIE_NAME);
	assert_eq!(cookie.secure(), Some(true));
	let verified =
		oauth::verify_login_state(&state.jwt_secret, &CookieJar::new().add(cookie), &nonce)
			.unwrap();
	assert_eq!(verified.intent, oauth::OAuthIntent::Login);
	assert!(verified.code_verifier.is_some());
	assert_eq!(verified.return_to, None);
}

#[tokio::test]
async fn signing_in_remembers_where_it_started() {
	let state = state().await;
	let (login_url, cookie) = begin_sign_in(&state, Some("/p/acme/web?q=1")).unwrap();
	let nonce = url::Url::parse(&login_url)
		.unwrap()
		.query_pairs()
		.find(|(name, _)| name == "state")
		.unwrap()
		.1
		.into_owned();
	let jar = CookieJar::new().add(Cookie::parse_encoded(cookie).unwrap());
	let verified = oauth::verify_login_state(&state.jwt_secret, &jar, &nonce).unwrap();

	assert_eq!(verified.return_to.as_deref(), Some("/p/acme/web?q=1"));
}

#[tokio::test]
async fn a_missing_or_mismatched_state_is_rejected_before_contacting_github() {
	let state = state().await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();

	for jar in [CookieJar::new(), CookieJar::new().add(pending.cookie)] {
		let error = claim_sign_in(&state, &jar, "wrong-state")
			.await
			.err()
			.unwrap();
		assert_eq!(error.to_string(), "Invalid or expired OAuth state");
	}
}

#[tokio::test]
async fn valid_state_is_consumed_even_when_the_code_exchange_fails() {
	let state = state().await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	let result = finish(&state, &pending.cookie, &pending.state, "invalid-test-code").await;
	assert!(result.unwrap_err().to_string().contains("Token:"));
}

#[tokio::test]
async fn replayed_state_is_rejected_before_a_second_provider_exchange() {
	let server = MockServer::start_async().await;
	let exchange = server
		.mock_async(|when, then| {
			when.method(POST).path("/login/oauth/access_token");
			then.json_body(serde_json::json!({"error": "bad_verification_code"}));
		})
		.await;
	let state = state_with_server(&server).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	let first = finish(
		&state,
		&pending.cookie,
		&pending.state,
		"invalid-first-code",
	)
	.await;
	assert!(first.is_err());
	exchange.assert_calls_async(1).await;

	// A new AppState has no process-local history of the first exchange.
	let secrets =
		serde_json::from_value(serde_json::to_value(state.secrets.as_ref()).unwrap()).unwrap();
	let mut restarted = AppState::new(state.db.clone(), secrets).unwrap();
	restarted.github_oauth_origin = server.base_url();
	let replay = finish(
		&restarted,
		&pending.cookie,
		&pending.state,
		"invalid-second-code",
	)
	.await;

	exchange.assert_calls_async(1).await;
	assert_eq!(
		replay.unwrap_err().to_string(),
		"Invalid or expired OAuth state"
	);
}

#[tokio::test]
async fn concurrent_callbacks_consume_the_state_once() {
	let server = MockServer::start_async().await;
	let exchange = server
		.mock_async(|when, then| {
			when.method(POST).path("/login/oauth/access_token");
			then.delay(std::time::Duration::from_millis(50))
				.json_body(serde_json::json!({"error": "bad_verification_code"}));
		})
		.await;
	let state = state_with_server(&server).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	let first = finish(&state, &pending.cookie, &pending.state, "first-code");
	let second = finish(&state, &pending.cookie, &pending.state, "second-code");
	let (first, second) = tokio::join!(first, second);
	let errors = [
		first.unwrap_err().to_string(),
		second.unwrap_err().to_string(),
	];

	exchange.assert_calls_async(1).await;
	assert_eq!(
		errors
			.iter()
			.filter(|error| { error.as_str() == "Invalid or expired OAuth state" })
			.count(),
		1
	);
}

#[tokio::test]
async fn exchange_capacity_is_bounded_without_consuming_waiting_state() {
	let server = MockServer::start_async().await;
	let exchange = server
		.mock_async(|when, then| {
			when.method(POST).path("/login/oauth/access_token");
			then.json_body(serde_json::json!({"error": "bad_verification_code"}));
		})
		.await;
	let state = state_with_server(&server).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	let slot = state.oauth_exchange_slots.acquire_many(16).await.unwrap();
	let result = finish(&state, &pending.cookie, &pending.state, "busy-code").await;

	assert_eq!(
		result.unwrap_err().to_string(),
		"Sign-in is busy. Try again shortly."
	);
	exchange.assert_calls_async(0).await;
	drop(slot);

	assert!(
		finish(&state, &pending.cookie, &pending.state, "retry-code")
			.await
			.is_err()
	);
	exchange.assert_calls_async(1).await;
	assert_eq!(state.oauth_exchange_slots.available_permits(), 16);
}

#[tokio::test]
async fn replay_storage_failure_prevents_provider_exchange() {
	let server = MockServer::start_async().await;
	let outbound = server
		.mock_async(|when, then| {
			when.any_request();
			then.status(500);
		})
		.await;
	let state = state_with_server(&server).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	state
		.db
		.run_script("ALTER TABLE oauth_state_uses RENAME TO oauth_state_uses_unavailable")
		.await
		.unwrap();
	let result = finish(&state, &pending.cookie, &pending.state, "unused-code").await;

	assert_eq!(
		result.unwrap_err().to_string(),
		"Sign-in is temporarily unavailable. Try again shortly."
	);
	outbound.assert_calls_async(0).await;
	assert_eq!(state.oauth_exchange_slots.available_permits(), 16);
}

#[tokio::test]
async fn expired_state_never_reaches_the_provider() {
	let server = MockServer::start_async().await;
	let outbound = server
		.mock_async(|when, then| {
			when.any_request();
			then.status(500);
		})
		.await;
	let state = state_with_server(&server).await;
	let expired = jsonwebtoken::encode(
		&jsonwebtoken::Header::default(),
		&serde_json::json!({
			"nonce": "expired-state",
			"intent": "Login",
			"code_verifier": null,
			"exp": chrono::Utc::now().timestamp() - 1,
		}),
		&jsonwebtoken::EncodingKey::from_secret(state.jwt_secret.as_bytes()),
	)
	.unwrap();
	let cookie = Cookie::new(oauth::OAUTH_COOKIE_NAME, expired);
	let error = finish(&state, &cookie, "expired-state", "unused")
		.await
		.unwrap_err();

	assert_eq!(error.to_string(), "Invalid or expired OAuth state");
	outbound.assert_calls_async(0).await;
}

#[tokio::test]
async fn provider_timeout_releases_capacity_and_keeps_state_consumed() {
	let server = MockServer::start_async().await;
	let exchange = server
		.mock_async(|when, then| {
			when.method(POST).path("/login/oauth/access_token");
			then.delay(std::time::Duration::from_secs(60))
				.json_body(serde_json::json!({"error": "bad_verification_code"}));
		})
		.await;
	let state = state_with_server(&server).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	let error = tokio::time::timeout(
		std::time::Duration::from_secs(20),
		finish(&state, &pending.cookie, &pending.state, "slow-code"),
	)
	.await
	.unwrap()
	.unwrap_err();

	assert!(error.to_string().contains("Token:"));
	assert_eq!(state.oauth_exchange_slots.available_permits(), 16);

	let replay = finish(&state, &pending.cookie, &pending.state, "replayed-code")
		.await
		.unwrap_err();
	assert_eq!(replay.to_string(), "Invalid or expired OAuth state");
	exchange.assert_calls_async(1).await;
}

#[test]
fn github_token_errors_explain_why_sign_in_failed() {
	let described = parse_token_response(
		200,
		"application/json; charset=utf-8",
		r#"{"error":"bad_verification_code","error_description":"The code passed is incorrect or expired.","error_uri":"https://docs.github.com"}"#,
	)
	.unwrap_err();
	assert_eq!(
		described.to_string(),
		"GitHub rejected the sign-in: The code passed is \
		 incorrect or expired. (bad_verification_code)"
	);

	let bare = parse_token_response(
		200,
		"application/json",
		r#"{"error":"incorrect_client_credentials"}"#,
	)
	.unwrap_err();
	assert_eq!(
		bare.to_string(),
		"GitHub rejected the sign-in: incorrect_client_credentials"
	);

	let missing = parse_token_response(200, "application/json", "{}").unwrap_err();
	assert!(
		missing
			.to_string()
			.contains("GitHub did not return an access token")
	);
}

#[test]
fn form_encoded_token_replies_are_accepted() {
	let token = parse_token_response(
		200,
		"application/x-www-form-urlencoded; charset=utf-8",
		"access_token=form-access&expires_in=28800&refresh_token=form-refresh&refresh_token_expires_in=15897600&scope=&token_type=bearer",
	)
	.unwrap();
	assert_eq!(token.access_token, "form-access");
	assert_eq!(token.refresh_token.as_deref(), Some("form-refresh"));
	assert!(token.refresh_token_expires_at > token.access_token_expires_at);

	let rejected = parse_token_response(
		200,
		"application/x-www-form-urlencoded",
		"error=bad_verification_code&error_description=The+code+passed+is+incorrect+or+expired.",
	)
	.unwrap_err();
	assert!(
		rejected
			.to_string()
			.ends_with("The code passed is incorrect or expired. (bad_verification_code)")
	);

	let malformed_lifetime = parse_token_response(
		200,
		"application/x-www-form-urlencoded",
		"access_token=form-access&expires_in=soon",
	)
	.unwrap_err();
	assert!(
		malformed_lifetime
			.to_string()
			.contains("unreadable token response (HTTP 200, application/x-www-form-urlencoded)")
	);
}

#[test]
fn null_token_lifetimes_mean_the_token_does_not_expire() {
	let token = parse_token_response(
		200,
		"application/json",
		r#"{"access_token":"legacy","expires_in":null,"refresh_token_expires_in":null}"#,
	)
	.unwrap();
	assert_eq!(token.access_token, "legacy");
	assert!(token.access_token_expires_at.is_none());
	assert!(token.refresh_token_expires_at.is_none());
}

#[test]
fn unreadable_token_replies_report_what_github_sent() {
	let html = parse_token_response(
		503,
		"text/html; charset=utf-8",
		"<!DOCTYPE html><html><head><title>Unicorn! &middot;\n  GitHub</title></head><body>No server is currently available.</body></html>",
	)
	.unwrap_err();
	assert_eq!(
		html.to_string(),
		"GitHub returned an unreadable token response (HTTP 503, \
		 text/html; charset=utf-8): Unicorn! &middot; GitHub"
	);

	let empty = parse_token_response(502, "", "  \n").unwrap_err();
	assert!(
		empty
			.to_string()
			.ends_with("(HTTP 502, no content type): empty body")
	);

	let long = parse_token_response(500, "text/plain", &"x".repeat(300)).unwrap_err();
	assert!(
		long.to_string()
			.ends_with(&format!(": {}…", "x".repeat(200)))
	);
}

#[tokio::test]
async fn sign_in_shows_github_html_errors_instead_of_a_decoding_failure() {
	let server = MockServer::start();
	let exchange = server.mock(|when, then| {
		when.method(POST).path("/login/oauth/access_token");
		then.status(429)
			.header("content-type", "text/html")
			.body("<html><head><title>Too Many Requests</title></head></html>");
	});
	let state = state_with_server(&server).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();

	let error = finish(&state, &pending.cookie, &pending.state, "rate-limited")
		.await
		.unwrap_err();

	assert_eq!(
		error.to_string(),
		"GitHub returned an unreadable token response (HTTP 429, \
		 text/html): Too Many Requests"
	);
	exchange.assert_calls(1);
}

#[tokio::test]
async fn interrupted_token_replies_report_the_read_failure() {
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let github = tokio::spawn(async move {
		use tokio::io::AsyncReadExt;
		use tokio::io::AsyncWriteExt;

		let (mut socket, _) = listener.accept().await.unwrap();
		let mut request = [0_u8; 4096];
		let _ = socket.read(&mut request).await.unwrap();
		socket
			.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 64\r\n\r\n{\"access")
			.await
			.unwrap();
	});
	let server = MockServer::start();
	let state = state_with_server(&server).await;
	let mut state = (*state).clone();
	state.github_oauth_origin = format!("http://{address}");
	let pending = oauth::login_state(&state.jwt_secret).unwrap();

	let error = finish(&state, &pending.cookie, &pending.state, "interrupted")
		.await
		.unwrap_err();

	assert!(error.to_string().contains("Token response:"));
	github.await.unwrap();
}

#[tokio::test]
async fn installation_authorization_exchanges_without_pkce_and_creates_a_session() {
	let server = MockServer::start();
	let exchange = server.mock(|when, then| {
		when.method(POST)
			.path("/login/oauth/access_token")
			.body_includes("code=installation-code")
			.body_includes("redirect_uri=")
			.body_excludes("code_verifier=");
		then.json_body(serde_json::json!({
			"access_token": "installation-access",
			"expires_in": 28800,
			"refresh_token": "installation-refresh",
			"refresh_token_expires_in": 15_897_600,
		}));
	});
	let user = server.mock(|when, then| {
		when.method(GET)
			.path("/user")
			.header("authorization", "Bearer installation-access");
		then.json_body(serde_json::json!({
			"id": 101,
			"login": "alice",
			"avatar_url": null,
		}));
	});
	let state = state_with_server(&server).await;
	let pending = oauth::installation_state(&state.jwt_secret).unwrap();

	let session = finish(&state, &pending.cookie, &pending.state, "installation-code")
		.await
		.unwrap();

	assert_eq!(session.user.github_id, 101);
	assert_eq!(session.user.github_login, "alice");
	assert_eq!(session.return_to, "/dashboard");
	let claims = monochange_app_api::verify_token(&state.jwt_secret, &session.token).unwrap();
	assert_eq!(claims.github_id, 101);
	exchange.assert_calls(1);
	user.assert_calls(1);
	let stored: (String, String, i64, i64) = sql::query(
		"SELECT github_access_token, github_refresh_token,
		        github_access_token_expires_at, github_refresh_token_expires_at
		 FROM users WHERE github_id = 101",
	)
	.one(&state.db)
	.await
	.unwrap();

	assert!(monochange_app_api::token_vault::TokenVault::is_sealed(
		&stored.0
	));
	assert!(monochange_app_api::token_vault::TokenVault::is_sealed(
		&stored.1
	));
	assert_eq!(
		state.token_vault.open(&stored.0).unwrap(),
		"installation-access"
	);
	assert_eq!(
		state.token_vault.open(&stored.1).unwrap(),
		"installation-refresh"
	);
	assert!(stored.2 > chrono::Utc::now().timestamp());
	assert!(stored.3 > stored.2);
}

#[tokio::test]
async fn logout_expires_the_host_only_session_cookie() {
	let (owner, response) = context(state().await, None);
	owner.with(|| ScopedFuture::new(logout())).await.unwrap();
	let cookie = response_cookie(&response);
	assert_eq!(cookie.name(), oauth::SESSION_COOKIE_NAME);
	assert_eq!(cookie.max_age(), Some(time::Duration::ZERO));
	assert_eq!(cookie.secure(), Some(true));
	assert_eq!(cookie.http_only(), Some(true));
	assert_eq!(cookie.path(), Some("/"));

	assert_eq!(cookie.domain(), None);
}

#[tokio::test]
async fn session_reads_the_host_only_cookie_and_ignores_the_old_name() {
	let state = state().await;
	let (owner, _) = context(
		state.clone(),
		Some("monochange_session=old-cookie".to_string()),
	);
	assert!(
		owner
			.with(|| ScopedFuture::new(get_session()))
			.await
			.unwrap()
			.is_none()
	);
	let (owner, _) = context(
		state,
		Some(format!("{}=invalid-token", oauth::SESSION_COOKIE_NAME)),
	);
	assert!(
		owner
			.with(|| ScopedFuture::new(get_session()))
			.await
			.unwrap_err()
			.to_string()
			.contains("Invalid session")
	);
}

#[tokio::test]
async fn expired_github_app_token_is_refreshed_once_for_concurrent_requests() {
	let server = MockServer::start();
	let refresh = server.mock(|when, then| {
		when.method(POST)
			.path("/login/oauth/access_token")
			.body_includes("grant_type=refresh_token")
			.body_includes("refresh_token=old-refresh");
		then.json_body(serde_json::json!({
			"access_token": "new-access",
			"expires_in": 28800,
			"refresh_token": "new-refresh",
			"refresh_token_expires_in": 15_897_600,
		}));
	});
	let state = state_with_server(&server).await;
	let now = chrono::Utc::now().timestamp();
	sql::query(
		"INSERT INTO users (
			id, github_id, github_login, github_access_token, github_refresh_token,
			github_access_token_expires_at, github_refresh_token_expires_at
		 ) VALUES (1, 101, 'alice', 'old-access', 'old-refresh', ?1, ?2)",
	)
	.bind(now - 1)
	.bind(now + 3600)
	.execute(&state.db)
	.await
	.unwrap();

	let (first, second) = tokio::join!(
		github_user_access_token(&state, 1),
		github_user_access_token(&state, 1),
	);
	assert_eq!(first.unwrap(), "new-access");
	assert_eq!(second.unwrap(), "new-access");
	refresh.assert_calls(1);
	let stored: (String, String, i64, i64) = sql::query(
		"SELECT github_access_token, github_refresh_token,
		        github_access_token_expires_at, github_refresh_token_expires_at
		 FROM users WHERE id = 1",
	)
	.one(&state.db)
	.await
	.unwrap();
	assert!(monochange_app_api::token_vault::TokenVault::is_sealed(
		&stored.0
	));
	assert!(monochange_app_api::token_vault::TokenVault::is_sealed(
		&stored.1
	));
	assert_eq!(state.token_vault.open(&stored.0).unwrap(), "new-access");
	assert_eq!(state.token_vault.open(&stored.1).unwrap(), "new-refresh");
	assert!(stored.2 > now);

	assert!(stored.3 > stored.2);
}

#[tokio::test]
async fn missing_user_cannot_receive_a_github_access_token() {
	let server = MockServer::start();
	let state = state_with_server(&server).await;
	let error = github_user_access_token(&state, 404)
		.await
		.unwrap_err()
		.to_string();
	assert!(error.contains("Invalid session"));
}

#[tokio::test]
async fn failed_token_refresh_requires_a_new_sign_in() {
	let server = MockServer::start();
	let state = state_with_server(&server).await;
	insert_expired_refreshable_user(&state).await;
	let mut state = (*state).clone();
	state.github_oauth_origin = "http://127.0.0.1:9".to_string();

	let error = github_user_access_token(&state, 1)
		.await
		.unwrap_err()
		.to_string();
	assert!(error.contains("please sign in again"));
}

#[tokio::test]
async fn malformed_token_refresh_response_requires_a_new_sign_in() {
	let server = MockServer::start();
	let refresh = server.mock(|when, then| {
		when.method(POST).path("/login/oauth/access_token");
		then.header("content-type", "application/json")
			.body("not-json");
	});
	let state = state_with_server(&server).await;
	insert_expired_refreshable_user(&state).await;

	let error = github_user_access_token(&state, 1)
		.await
		.unwrap_err()
		.to_string();
	assert!(error.contains("please sign in again"));
	refresh.assert_calls(1);
}

#[tokio::test]
async fn incomplete_token_refresh_response_requires_a_new_sign_in() {
	let server = MockServer::start();
	let refresh = server.mock(|when, then| {
		when.method(POST).path("/login/oauth/access_token");
		then.json_body(serde_json::json!({
			"access_token": "new-access",
			"expires_in": 28_800,
		}));
	});
	let state = state_with_server(&server).await;
	insert_expired_refreshable_user(&state).await;

	let error = github_user_access_token(&state, 1)
		.await
		.unwrap_err()
		.to_string();
	assert!(error.contains("please sign in again"));
	refresh.assert_calls(1);
}

#[tokio::test]
async fn expired_refresh_credentials_require_a_new_sign_in_without_contacting_github() {
	let server = MockServer::start();
	let outbound = server.mock(|when, then| {
		when.any_request();
		then.status(500);
	});
	let state = state_with_server(&server).await;
	let now = chrono::Utc::now().timestamp();
	sql::query(
		"INSERT INTO users (
			id, github_id, github_login, github_access_token, github_refresh_token,
			github_access_token_expires_at, github_refresh_token_expires_at
		 ) VALUES (1, 101, 'alice', 'old-access', 'old-refresh', ?1, ?2)",
	)
	.bind(now - 1)
	.bind(now - 1)
	.execute(&state.db)
	.await
	.unwrap();

	let error = github_user_access_token(&state, 1)
		.await
		.unwrap_err()
		.to_string();
	assert!(error.contains("please sign in again"));
	outbound.assert_calls(0);
}

/// Signs in through an installation, and returns the session token.
async fn session_token(state: &AppState) -> String {
	let pending = oauth::installation_state(&state.jwt_secret).unwrap();

	finish(state, &pending.cookie, &pending.state, "revival-code")
		.await
		.unwrap()
		.token
}

#[tokio::test]
async fn signing_in_after_a_global_revocation_mints_the_current_epoch() {
	let server = MockServer::start();
	let exchange = server.mock(|when, then| {
		when.method(POST).path("/login/oauth/access_token");
		then.json_body(serde_json::json!({
			"access_token": "revival-access",
			"expires_in": 28800,
			"refresh_token": "revival-refresh",
			"refresh_token_expires_in": 15_897_600,
		}));
	});
	let user = server.mock(|when, then| {
		when.method(GET)
			.path("/user")
			.header("authorization", "Bearer revival-access");
		then.json_body(serde_json::json!({
			"id": 101,
			"login": "alice",
			"avatar_url": null,
		}));
	});
	let state = state_with_server(&server).await;

	let first = session_token(&state).await;
	let epoch = monochange_app_api::verify_token(&state.jwt_secret, &first)
		.unwrap()
		.epoch;
	assert_eq!(epoch, 0);

	// Sign out everywhere bumps the epoch and the old cookie stops resolving.
	let user_id: i32 = sql::query("SELECT id FROM users WHERE github_id = 101")
		.one(&state.db)
		.await
		.unwrap();
	monochange_app_db::client_sessions::revoke_all_for_user(&state.db, user_id)
		.await
		.unwrap();
	let mut headers = axum::http::HeaderMap::new();
	headers.insert(
		axum::http::header::COOKIE,
		format!("{}={first}", oauth::SESSION_COOKIE_NAME)
			.parse()
			.unwrap(),
	);
	assert!(
		!matches!(
			monochange_app_api::sessions::resolve_parts(&state, &headers, &CookieJar::new())
				.await
				.unwrap(),
			monochange_app_api::sessions::Principal::Browser(_)
		),
		"the pre-revocation cookie must stop authorizing"
	);

	// A new sign-in mints a token at the user's current epoch.
	let second = session_token(&state).await;
	let second_claims = monochange_app_api::verify_token(&state.jwt_secret, &second).unwrap();
	assert_eq!(second_claims.epoch, 1);
	assert_ne!(first, second);
	exchange.assert_calls(2);
	user.assert_calls(2);
}

#[tokio::test]
async fn a_client_token_reads_the_session_of_its_own_account() {
	let state = state().await;
	sql::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', 'test-only-token')")
		.execute(&state.db)
		.await
		.unwrap();
	monochange_app_db::client_sessions::create_session(&state.db, 1, "native", 0, "mcd_reader")
		.await
		.unwrap();

	let owner = Owner::new();
	let mut request = Request::new(());
	request.headers_mut().insert(
		axum::http::header::AUTHORIZATION,
		"Bearer mcd_reader".parse().unwrap(),
	);
	let (parts, ()) = request.into_parts();
	owner.with(|| {
		provide_context(state.clone());
		provide_context(parts);
	});

	let user = owner
		.with(|| ScopedFuture::new(get_session()))
		.await
		.unwrap()
		.unwrap();
	assert_eq!(user.github_id, 101);
	assert_eq!(user.github_login, "alice");
}
