//! The operations' router: which operations it serves, and the failure bodies
//! released clients decode.

// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use axum::body::Body;
use axum::http::Request;
use leptoskit_rpc::Operation;
use monochange_app_api::AppSecrets;
use serde_json::Value;
use tower::ServiceExt;

use super::*;
use crate::server_fns::client_handoff::ClientSessionToken;

async fn app_state() -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "operations-test-signing-key",
		"token_encryption_key": "operations-test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	Arc::new(AppState::new(db, secrets).unwrap())
}

async fn post(app: &Router, path: &str, content_type: &str, body: &str) -> (StatusCode, String) {
	let request = Request::post(path)
		.header(header::CONTENT_TYPE, content_type)
		.body(Body::from(body.to_owned()))
		.unwrap();
	let response = app.clone().oneshot(request).await.unwrap();
	let status = response.status();
	let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
	(status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn leptoskits_own_operations_are_not_served() {
	let app = router(&app_state().await);

	for name in ["rpc.inbox", "rpc.mark_read", "rpc.job_status"] {
		let (status, body) = post(&app, &format!("/api/{name}"), "application/json", "{}").await;
		assert_eq!(status, StatusCode::NOT_FOUND, "{name}: {body}");
	}
}

#[tokio::test]
async fn operations_are_served_only_under_the_configured_path() {
	let app = router(&app_state().await);
	let (served, _) = post(&app, "/api/client_session_token", "application/json", "{}").await;
	assert_eq!(served, StatusCode::BAD_REQUEST);

	let (elsewhere, _) = post(&app, "/rpc/client_session_token", "application/json", "{}").await;
	assert_eq!(elsewhere, StatusCode::NOT_FOUND);

	let settings = include_str!("../../../../../leptoskit.toml");
	assert!(settings.contains(&format!("[rpc]\npath = \"{RPC_PATH}\"\n")));
	assert!(serves(
		"/api/client_session_token",
		ClientSessionToken::NAME
	));
	assert!(!serves(
		"/apiclient_session_token",
		ClientSessionToken::NAME
	));
	assert!(!serves(
		"/rpc/client_session_token",
		ClientSessionToken::NAME
	));
}

#[tokio::test]
async fn arguments_that_do_not_decode_answer_the_callers_body() {
	let app = router(&app_state().await);

	for (content_type, body) in [
		("application/json", "[1]"),
		("application/json", "{\"request\": 7}"),
		("application/x-www-form-urlencoded", "request=7"),
	] {
		let (status, answer) = post(&app, "/api/client_session_token", content_type, body).await;
		assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {answer}");
		assert_eq!(
			serde_json::from_str::<Value>(&answer).unwrap(),
			json!({ "status": 400, "error": "invalid handoff request" })
		);
	}
}

#[test]
fn each_operation_has_the_body_its_callers_read() {
	for (path, body) in [
		("/api/hosted_release_commit", Some(FailureBody::Release)),
		("/api/hosted_release_request", Some(FailureBody::Release)),
		("/api/hosted_workflow_dispatch", Some(FailureBody::Release)),
		("/api/hosted_ci_decide", Some(FailureBody::CiDecide)),
		("/api/feedback_sdk_submit", Some(FailureBody::Feedback)),
		("/api/feedback_worker_claim", Some(FailureBody::Feedback)),
		("/api/feedback_iframe_session", Some(FailureBody::Feedback)),
		("/api/client_session_token", Some(FailureBody::SignIn)),
		("/api/client_session_revoke", Some(FailureBody::SignIn)),
		("/api/get_session", Some(FailureBody::Read)),
		("/api/search_book", Some(FailureBody::Read)),
		("/api/release-commits", None),
	] {
		assert_eq!(FailureBody::of(path), body, "{path}");
	}
}

/// What `body` answers for `error`, as leptoskit sends it.
async fn text(body: FailureBody, error: &rpc::Error) -> (u16, String) {
	let status = StatusCode::from_u16(error.status()).unwrap();
	let response = body.answer(status, &FnError::from_wire(&error.to_wire()));
	let status = response.status().as_u16();
	let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
	(status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The same as JSON, which repeats the status.
async fn answered(body: FailureBody, error: &rpc::Error) -> (u16, Value) {
	let (status, answer) = text(body, error).await;
	let answer: Value = serde_json::from_str(&answer).unwrap();
	assert_eq!(answer["status"], status);
	(status, answer)
}

#[tokio::test]
async fn an_operations_own_failure_keeps_its_status_code_and_message() {
	let conflict = refused(StatusCode::CONFLICT, "conflict", "the branch moved");
	let expected = [
		(
			FailureBody::Release,
			json!({ "status": 409, "message": "the branch moved" }),
		),
		(
			FailureBody::CiDecide,
			json!({ "status": 409, "error": "conflict", "message": "the branch moved" }),
		),
		(
			FailureBody::Feedback,
			json!({ "status": 409, "code": "conflict", "message": "the branch moved" }),
		),
		(
			FailureBody::SignIn,
			json!({ "status": 409, "error": "the branch moved" }),
		),
	];

	for (body, answer) in expected {
		assert_eq!(answered(body, &conflict).await, (409, answer));
	}

	assert_eq!(
		text(FailureBody::Read, &conflict).await,
		(409, "ServerError|the branch moved".to_owned())
	);
}

#[tokio::test]
async fn leptoskits_failures_map_to_the_documented_statuses_and_codes() {
	let too_large = refused(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE, "send less");
	let invalid = rpc::Error::invalid("missing field `request`");
	let broken = rpc::Error::server("boom");

	assert_eq!(answered(FailureBody::Release, &too_large).await.0, 413);
	assert_eq!(answered(FailureBody::Release, &invalid).await.0, 400);
	assert_eq!(answered(FailureBody::Release, &broken).await.0, 500);

	for (error, status, code) in [
		(&too_large, 413, "invalid_input"),
		(&invalid, 400, "invalid_input"),
		(&broken, 500, "unavailable"),
	] {
		let (answered_status, answer) = answered(FailureBody::Feedback, error).await;
		assert_eq!((answered_status, &answer["code"]), (status, &json!(code)));
	}

	assert_eq!(
		answered(FailureBody::SignIn, &broken).await.1["error"],
		"handoff unavailable"
	);
	assert_eq!(
		answered(FailureBody::SignIn, &too_large).await.1["error"],
		"invalid handoff request"
	);
}

#[tokio::test]
async fn ci_decide_answers_fixed_messages_without_echoing_input() {
	let cases = [
		(
			refused(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE, "SECRET_LIMIT"),
			413,
			"request_too_large",
		),
		// Untrusted serde text naming a limit isn't a body over the limit.
		(
			rpc::Error::invalid("unknown field `too_large SECRET_FIELD`"),
			422,
			"invalid_request",
		),
		(
			rpc::Error::server("SECRET_INTERNAL"),
			502,
			"provider_failed",
		),
	];

	for (error, status, code) in cases {
		let (answered_status, answer) = answered(FailureBody::CiDecide, &error).await;
		assert_eq!(answered_status, status);
		assert_eq!(answer["error"], code);
		assert!(!answer.to_string().contains("SECRET_"), "{answer}");
		assert!(!answer.to_string().contains("unknown field"), "{answer}");
	}
}

#[tokio::test]
async fn an_operation_needs_the_app_state_and_a_request() {
	let state = app_state().await;
	let revoke = crate::server_fns::client_handoff::ClientSessionRevoke {};
	let without_state = rpc::call(&state.db, revoke.clone()).await;
	assert!(matches!(without_state, Err(rpc::Error::Server(_))));

	let db = state
		.db
		.with_context(Context::new().with(Arc::clone(&state)));
	let without_request = rpc::call(&db, revoke).await;
	assert!(matches!(without_request, Err(rpc::Error::Server(_))));
}
