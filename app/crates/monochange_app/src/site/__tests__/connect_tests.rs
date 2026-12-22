//! Approving a client: which requests the page offers to approve, and to whom.

#![allow(clippy::disallowed_methods)]

use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use monochange_app_api::sessions::Principal;
use rstest::rstest;

use super::*;
use crate::site::tests::browser;
use crate::site::tests::open;
use crate::site::tests::submit;
use crate::site::tests::workspace_state;

const REDIRECT: &str = "dev.monochange.app:/auth/native/return";

/// The address that a client opens, with `changed` in place of its own value.
fn request(changed: Option<(&str, &str)>) -> String {
	let challenge =
		monochange_shared::code_challenge("known-verifier-known-verifier-known-verifier-known");
	let mut query = url::form_urlencoded::Serializer::new(String::new());

	for (name, value) in [
		("client", "native"),
		("redirect_uri", REDIRECT),
		("code_challenge", &*challenge),
		("code_challenge_method", "S256"),
		("state", "state-1234567890"),
	] {
		match changed {
			Some((other, value)) if other == name => query.append_pair(name, value),
			_ => query.append_pair(name, value),
		};
	}

	format!("/connect?{}", query.finish())
}

#[tokio::test]
async fn a_valid_request_can_be_approved_or_denied() {
	let state = workspace_state(None).await;
	let page = open(&state, &request(None), browser(1)).await;

	assert_eq!(page.status, StatusCode::OK);
	assert!(
		page.html.contains("<h2>Continue as alice</h2>"),
		"{}",
		page.html
	);
	assert!(
		page.html.contains("Allow the native client to read"),
		"{}",
		page.html
	);
	let approve = page.part("action=\"/connect/approve\">", "</form>");
	for field in [
		"name=\"client\" value=\"native\"",
		"name=\"redirect_uri\" value=\"dev.monochange.app:/auth/native/return\"",
		"name=\"code_challenge\" value=\"",
		"name=\"state\" value=\"state-1234567890\"",
	] {
		assert!(approve.contains(field), "{field}: {approve}");
	}
	assert!(
		page.html.contains(&format!(
			"href=\"{REDIRECT}?error=access_denied&amp;state=state-1234567890\""
		)),
		"{}",
		page.html
	);
}

#[rstest]
#[case("client", "web")]
#[case("redirect_uri", "https://attacker.example/callback")]
#[case("code_challenge", "short")]
#[case("code_challenge_method", "plain")]
#[case("state", "short")]
#[tokio::test]
async fn an_invalid_request_cannot_be_approved(#[case] name: &str, #[case] value: &str) {
	let state = workspace_state(None).await;
	let page = open(&state, &request(Some((name, value))), browser(1)).await;

	assert!(
		page.html.contains("This connection link isn"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("/connect/approve"), "{}", page.html);
	assert!(
		!page.html.contains("attacker.example/callback?"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn a_signed_out_visitor_returns_to_the_request() {
	let state = workspace_state(None).await;
	let page = open(&state, &request(None), Principal::Anonymous).await;

	assert!(
		page.html.contains("Sign in to review this request"),
		"{}",
		page.html
	);
	assert!(
		page.html
			.contains("href=\"/login?next=%2Fconnect%3Fclient%3Dnative%26redirect_uri%3D"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("/connect/approve"), "{}", page.html);
}

#[tokio::test]
async fn switching_accounts_signs_out_and_returns_to_the_request() {
	let state = workspace_state(None).await;
	let next = request(None);
	let answer = submit(&state, SWITCH_ACCOUNT_PATH, &[("next", &next)], browser(1)).await;

	assert_eq!(answer.status, StatusCode::SEE_OTHER);
	assert_eq!(answer.location(), next);
	let cookie = answer.headers[SET_COOKIE].to_str().unwrap();
	assert!(cookie.starts_with(oauth::SESSION_COOKIE_NAME), "{cookie}");
	assert!(cookie.contains("Max-Age=0"), "{cookie}");
}

#[rstest]
#[case("https://other.example/connect")]
#[case("//other.example")]
#[case("/dashboard")]
#[case("/connect?x=bad\n")]
#[tokio::test]
async fn switching_accounts_returns_nowhere_else(#[case] next: &str) {
	let state = workspace_state(None).await;
	let answer = submit(&state, SWITCH_ACCOUNT_PATH, &[("next", next)], browser(1)).await;

	assert_eq!(answer.status, StatusCode::BAD_REQUEST);
	assert!(!answer.headers.contains_key(SET_COOKIE));
	assert!(
		answer.html.contains("isn't a connection request")
			|| answer.html.contains("isn&#39;t a connection request"),
		"{}",
		answer.html
	);
}

#[tokio::test]
async fn switching_accounts_needs_a_session() {
	let state = workspace_state(None).await;
	let next = request(None);
	let answer = submit(
		&state,
		SWITCH_ACCOUNT_PATH,
		&[("next", &next)],
		Principal::Anonymous,
	)
	.await;

	assert_eq!(answer.location(), "/login?next=%2Faccount");
	assert!(!answer.headers.contains_key(SET_COOKIE));
}
