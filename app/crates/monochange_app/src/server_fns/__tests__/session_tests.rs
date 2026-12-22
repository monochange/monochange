//! The devices signed in to an account, and what their tokens may call.

#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header;
use axum::http::header::COOKIE;
use axum_extra::extract::cookie::CookieJar;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::create_token;
use monochange_app_api::oauth;
use monochange_app_api::sessions::BrowserPrincipal;
use monochange_app_api::sessions::ClientPrincipal;
use monochange_app_api::sessions::Principal;
use monochange_app_db::client_sessions;
use monochange_app_db::sql;
use monochange_shared::ClientKind;
use tower::ServiceExt;

use super::bearer_gate;
use super::list_client_sessions;
use super::revoke_client_session;
use super::sign_out_everywhere;

async fn state() -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sql::query(
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES (1, 100, 'alice', 'test-only-token'), (2, 200, 'bob', 'test-only-token')",
	)
	.execute(&db)
	.await
	.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "session-management-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	Arc::new(AppState::new(db, secrets).unwrap())
}

fn cookie(state: &AppState, user_id: i32, github_id: i64) -> String {
	let token = create_token(&state.jwt_secret, user_id, github_id, "alice", 0).unwrap();
	format!("{}={token}", oauth::SESSION_COOKIE_NAME)
}

async fn client_session(state: &AppState, user_id: i32, token: &str) -> String {
	client_sessions::create_session(&state.db, user_id, "native", 0, token)
		.await
		.unwrap()
		.id
}

#[tokio::test]
async fn list_and_revoke_manage_only_the_accounts_own_sessions() {
	let state = state().await;
	let first = client_session(&state, 1, "mcd_first").await;
	let second = client_session(&state, 1, "mcd_second").await;
	let other = client_session(&state, 2, "mcd_other").await;
	let listed = list_client_sessions(&state, 1).await.unwrap();

	assert_eq!(
		listed
			.iter()
			.map(|session| session.id.as_str())
			.collect::<Vec<_>>(),
		vec![second.as_str(), first.as_str()]
	);
	assert_eq!(listed[0].client, ClientKind::Native);

	// Revoking another account's device answers alike, and changes nothing.
	revoke_client_session(&state, 1, &first).await.unwrap();
	revoke_client_session(&state, 1, &other).await.unwrap();

	for (token, survives) in [
		("mcd_first", false),
		("mcd_second", true),
		("mcd_other", true),
	] {
		let session = client_sessions::resolve_session(&state.db, token)
			.await
			.unwrap();
		assert_eq!(session.is_some(), survives, "{token}");
	}
}

#[tokio::test]
async fn sign_out_everywhere_revokes_every_credential() {
	let state = state().await;
	let browser = cookie(&state, 1, 100);
	client_session(&state, 1, "mcd_doomed").await;
	client_sessions::issue_grant(
		&state.db,
		1,
		"native",
		"dev.monochange.app:/auth/native/return",
		&monochange_shared::code_challenge("known-verifier-known-verifier-known-verifier-known"),
		0,
	)
	.await
	.unwrap();

	sign_out_everywhere(&state, 1).await.unwrap();

	let epoch: i64 = sql::query("SELECT session_epoch FROM users WHERE id = 1")
		.one(&state.db)
		.await
		.unwrap();
	assert_eq!(epoch, 1);
	assert!(
		client_sessions::resolve_session(&state.db, "mcd_doomed")
			.await
			.unwrap()
			.is_none()
	);
	let grants: i64 = sql::query("SELECT count(*) FROM client_grants")
		.one(&state.db)
		.await
		.unwrap();
	assert_eq!(grants, 0);

	// The old browser JWT no longer resolves through the one resolver.
	let mut headers = HeaderMap::new();
	headers.insert(COOKIE, browser.parse().unwrap());
	let old_principal =
		monochange_app_api::sessions::resolve_parts(&state, &headers, &CookieJar::new())
			.await
			.unwrap();
	assert_eq!(
		old_principal.user_id(),
		None,
		"the old cookie must not authorize"
	);
}

#[tokio::test]
async fn a_storage_outage_is_reported_without_its_details() {
	let state = state().await;
	state
		.db
		.run_script(
			"ALTER TABLE client_sessions RENAME TO client_sessions_unavailable;
			 ALTER TABLE users RENAME TO users_unavailable;",
		)
		.await
		.unwrap();
	let refusals = [
		list_client_sessions(&state, 1).await.unwrap_err(),
		revoke_client_session(&state, 1, "any").await.unwrap_err(),
		sign_out_everywhere(&state, 1).await.unwrap_err(),
	];

	assert_eq!(
		refusals.map(|refusal| refusal.to_string()),
		[
			"Your devices couldn't be loaded.",
			"The device couldn't be revoked. Try again.",
			"Sign out failed. Please try again.",
		]
	);
}

fn gate_router() -> Router {
	use axum::routing::get;
	use axum::routing::post;

	Router::new()
		.route("/api/get_session", post(|| async { "session" }))
		.route(
			"/api/feedback_iframe_session",
			post(|| async { "browser-only" }),
		)
		.route("/api/client-sessions/token", post(|| async { "handoff" }))
		.route(
			"/api/client-sessions/revoke",
			post(|| async { StatusCode::NO_CONTENT }),
		)
		.route("/health", get(|| async { "public" }))
		.layer(axum::middleware::from_fn(bearer_gate))
}

fn client_principal() -> Principal {
	Principal::Client(ClientPrincipal {
		session_id: "mcs_gate".to_owned(),
		user_id: 1,
		github_id: 100,
		github_login: "alice".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		client: ClientKind::Native,
		epoch: 0,
	})
}

async fn send_to_gate(
	path: &'static str,
	principal: Option<Principal>,
) -> axum::response::Response {
	let mut request = Request::builder()
		.method("POST")
		.uri(path)
		.body(Body::empty())
		.unwrap();
	if let Some(principal) = principal {
		request.extensions_mut().insert(principal);
	}
	gate_router().oneshot(request).await.unwrap()
}

async fn send_method_to_gate(
	method: &'static str,
	path: &'static str,
	principal: Option<Principal>,
) -> axum::response::Response {
	let mut request = Request::builder()
		.method(method)
		.uri(path)
		.body(Body::empty())
		.unwrap();
	if let Some(principal) = principal {
		request.extensions_mut().insert(principal);
	}
	gate_router().oneshot(request).await.unwrap()
}

#[tokio::test]
async fn client_tokens_cannot_reach_browser_only_endpoints() {
	let response = send_to_gate("/api/feedback_iframe_session", Some(client_principal())).await;
	assert_eq!(response.status(), StatusCode::FORBIDDEN);

	let response = send_to_gate("/api/client-sessions/token", Some(client_principal())).await;
	assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn client_tokens_keep_the_read_only_surface_and_self_revocation() {
	let response = send_to_gate("/api/get_session", Some(client_principal())).await;
	assert_eq!(response.status(), StatusCode::OK);
	let response = send_to_gate("/api/client-sessions/revoke", Some(client_principal())).await;
	assert_eq!(response.status(), StatusCode::NO_CONTENT);

	// Other paths never gate, and an invalid principal passes through
	// so the endpoint itself reports the credential problem.
	let response = send_method_to_gate("GET", "/health", Some(client_principal())).await;
	assert_eq!(response.status(), StatusCode::OK);
	let response = send_to_gate("/api/get_session", Some(Principal::Invalid)).await;
	assert_eq!(response.status(), StatusCode::OK);
}

/// The resolver and the gate in the order `router` mounts them.
fn chain_router(state: Arc<AppState>) -> Router {
	use axum::middleware::from_fn;
	use axum::middleware::from_fn_with_state;
	use axum::routing::get;
	use axum::routing::post;

	Router::new()
		.route("/dashboard", get(|| async { "page" }))
		.route("/api/get_session", post(|| async { "session" }))
		.route(
			"/api/feedback_iframe_session",
			post(|| async { "browser-only" }),
		)
		.layer(from_fn(bearer_gate))
		.layer(from_fn_with_state(
			state,
			monochange_app_api::sessions::principal_middleware,
		))
}

async fn send_through_chain(
	router: &Router,
	method: &str,
	path: &str,
	credentials: &[(header::HeaderName, String)],
) -> (StatusCode, String) {
	let mut request = Request::builder().method(method).uri(path);

	for (name, value) in credentials {
		request = request.header(name, value);
	}

	let response = router
		.clone()
		.oneshot(request.body(Body::empty()).unwrap())
		.await
		.unwrap();
	let status = response.status();
	let body = axum::body::to_bytes(response.into_body(), 4096)
		.await
		.unwrap();
	(status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn a_rejected_bearer_is_refused_and_never_falls_back_to_a_cookie() {
	let state = state().await;
	let router = chain_router(state.clone());
	client_session(&state, 1, "mcd_expired").await;
	client_sessions::revoke_session(&state.db, "mcd_expired")
		.await
		.unwrap();

	for authorization in ["Bearer mcd_expired", "Bearer mcd_wrong", "Basic nonsense"] {
		let (status, body) = send_through_chain(
			&router,
			"POST",
			"/api/get_session",
			&[
				(COOKIE, cookie(&state, 1, 100)),
				(header::AUTHORIZATION, authorization.to_owned()),
			],
		)
		.await;
		assert_eq!(status, StatusCode::UNAUTHORIZED, "{authorization}");
		assert_eq!(body, "ServerError|invalid or expired credentials");
	}

	// The gate leaves pages alone, and an operation reports a forged cookie
	// itself.
	let forged = format!("{}=forged", oauth::SESSION_COOKIE_NAME);

	for (method, path, credentials) in [
		(
			"GET",
			"/dashboard",
			(header::AUTHORIZATION, "Bearer mcd_wrong".to_owned()),
		),
		("POST", "/api/get_session", (COOKIE, forged)),
	] {
		let (status, _) = send_through_chain(&router, method, path, &[credentials]).await;
		assert_eq!(status, StatusCode::OK, "{path}");
	}
}

#[tokio::test]
async fn a_device_token_reads_but_cannot_call_browser_only_operations() {
	let state = state().await;
	let router = chain_router(state.clone());
	client_session(&state, 1, "mcd_live").await;

	for (path, expected) in [
		("/api/get_session", StatusCode::OK),
		("/api/feedback_iframe_session", StatusCode::FORBIDDEN),
	] {
		let (status, body) = send_through_chain(
			&router,
			"POST",
			path,
			&[(header::AUTHORIZATION, "Bearer mcd_live".to_owned())],
		)
		.await;
		assert_eq!(status, expected, "{path}: {body}");
	}
}

#[tokio::test]
async fn an_outage_while_resolving_a_read_answers_503_as_text() {
	let state = state().await;
	let router = chain_router(state.clone());
	state
		.db
		.run_script("ALTER TABLE users RENAME TO users_unavailable")
		.await
		.unwrap();

	let (status, body) = send_through_chain(
		&router,
		"POST",
		"/api/get_session",
		&[(COOKIE, cookie(&state, 1, 100))],
	)
	.await;
	assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
	assert!(body.starts_with("ServerError|"), "{body}");
	assert!(!body.contains("no such table"), "{body}");
}

#[tokio::test]
async fn browser_and_anonymous_principals_pass_the_gate() {
	let browser = Principal::Browser(BrowserPrincipal {
		user_id: 1,
		github_id: 100,
		github_login: "alice".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		epoch: 0,
	});
	let response = send_to_gate("/api/feedback_iframe_session", Some(browser)).await;
	assert_eq!(response.status(), StatusCode::OK);
	let response = send_to_gate("/api/feedback_iframe_session", Some(Principal::Anonymous)).await;
	assert_eq!(response.status(), StatusCode::OK);

	// An operation without any resolved principal is a wiring error.
	let response = send_to_gate("/api/feedback_iframe_session", None).await;
	assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
	let response = send_method_to_gate("GET", "/health", None).await;
	assert_eq!(response.status(), StatusCode::OK);
}
