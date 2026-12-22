// Tokio's test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use rstest::rstest;
use tower::ServiceExt;

use super::*;

const SAVE: Submit<'_> = Submit {
	class: "button",
	label: "Save",
	pending: "Saving…",
	subject: "",
};

#[test]
fn a_form_names_the_parts_its_answer_renews() {
	let html = post("/account/keys", "keys status")
		.child(hidden("next", "/a?b=\"c\""))
		.child(submit(SAVE))
		.to_html_string();

	assert_eq!(
		html,
		"<form method=\"post\" action=\"/account/keys\" data-parts=\"keys status\">\
		 <input type=\"hidden\" name=\"next\" value=\"/a?b=&quot;c&quot;\">\
		 <button type=\"submit\" class=\"button\" data-pending=\"Saving…\"><span>Save</span></button>\
		 </form>"
	);
}

#[test]
fn buttons_that_share_a_label_have_their_own_names() {
	let named = submit(Submit {
		subject: "Key <one>",
		..SAVE
	})
	.to_html_string();
	assert!(
		named.contains("Save<span class=\"sr-only\"> Key &lt;one&gt;</span>"),
		"{named}"
	);

	let confirm = confirm("Delete", "Key two", post("/delete", "")).to_html_string();
	assert!(
		confirm.starts_with("<details class=\"danger-zone confirm-action\"><summary"),
		"{confirm}"
	);
	assert!(
		confirm.contains("Delete<span class=\"sr-only\"> Key two</span>"),
		"{confirm}"
	);
	assert!(confirm.contains("action=\"/delete\""), "{confirm}");
}

#[test]
fn outcomes_are_announced() {
	// The region is there before its message, so that readers announce it.
	assert_eq!(notice(None).to_html_string(), "<div role=\"status\"></div>");
	assert!(
		notice(Some("Key saved."))
			.to_html_string()
			.contains("Key saved.")
	);
	assert_eq!(failure(None).to_html_string(), "");
	assert_eq!(
		failure(Some("It's <broken>.")).to_html_string(),
		"<p class=\"form-error\" role=\"alert\">It's &lt;broken&gt;.</p>"
	);
}

async fn state(callback: &str) -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	let secrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "forms-test-signing-key",
		"token_encryption_key": "forms-test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_callback_url = callback.to_owned();

	Arc::new(state)
}

#[rstest]
#[case("GET", None, StatusCode::OK)]
#[case("POST", Some("https://monochange.example"), StatusCode::OK)]
#[case("POST", Some("https://evil.example"), StatusCode::FORBIDDEN)]
#[case(
	"POST",
	Some("https://monochange.example.evil.example"),
	StatusCode::FORBIDDEN
)]
#[case("POST", Some("null"), StatusCode::FORBIDDEN)]
#[case("POST", None, StatusCode::FORBIDDEN)]
#[tokio::test]
async fn only_the_sites_own_forms_change_anything(
	#[case] method: &str,
	#[case] origin: Option<&str>,
	#[case] expected: StatusCode,
) {
	let state = state("https://monochange.example/auth/callback").await;
	let router = Router::new()
		.route("/", get(|| async {}).post(|| async {}))
		.layer(from_fn_with_state(state, same_origin));
	let mut request = Request::builder().method(method).uri("/");

	if let Some(origin) = origin {
		request = request.header(ORIGIN, origin);
	}

	let response = router
		.oneshot(request.body(Body::empty()).unwrap())
		.await
		.unwrap();
	assert_eq!(response.status(), expected);
}

#[tokio::test]
async fn a_deployment_without_an_origin_accepts_no_forms() {
	let router = Router::new()
		.route("/", axum::routing::post(|| async {}))
		.layer(from_fn_with_state(
			state("not an address").await,
			same_origin,
		));
	let request = Request::builder()
		.method("POST")
		.uri("/")
		.body(Body::empty())
		.unwrap();

	assert_eq!(
		router.oneshot(request).await.unwrap().status(),
		StatusCode::FORBIDDEN
	);
}
