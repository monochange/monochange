//! What the organization's key section says in each state.

#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::http::StatusCode;
use httpmock::Method::POST;
use httpmock::MockServer;
use monochange_app_api::model_proxy::ModelProxyOverrides;
use monochange_shared::ModelProvider;

use super::*;
use crate::site::tests::browser;
use crate::site::tests::connect;
use crate::site::tests::owns;
use crate::site::tests::submit;
use crate::site::tests::workspace_state;

fn key() -> ModelKeySummary {
	ModelKeySummary {
		id: 7,
		label: "CI".to_owned(),
		provider: ModelProvider::OpenRouter,
		base_url: None,
		model: "vendor/model".to_owned(),
		key_hint: "1234".to_owned(),
		created_at: "2026-10-20T00:00:00Z".to_owned(),
		updated_at: "2026-10-20T00:00:00Z".to_owned(),
		last_used_at: None,
	}
}

fn rendered(current: &Current, answer: &Answer) -> String {
	section("acme", current, answer).to_html_string()
}

#[test]
fn replacing_a_key_warns_that_the_old_one_is_deleted() {
	let html = rendered(&Ok(None), &Answer::Nothing);
	assert!(html.contains("No organization key."), "{html}");
	assert!(html.contains("Save organization key"), "{html}");
	assert!(!html.contains("model-key-warning"), "{html}");
	assert!(html.contains("type=\"password\""), "{html}");

	let html = rendered(&Ok(Some(key())), &Answer::Nothing);
	assert!(html.contains("<h3>CI</h3>"), "{html}");
	assert!(
		html.contains("The current key is deleted as soon as you save"),
		"{html}"
	);
	assert!(html.contains("action=\"/projects/acme/key/delete\""));

	let unreadable = Err(Refusal::new("Keys couldn't be loaded."));
	let html = rendered(&unreadable, &Answer::Nothing);
	assert!(
		html.contains("role=\"alert\">Keys couldn't be loaded.</p>"),
		"{html}"
	);
	assert!(html.contains("If a key is already saved"), "{html}");
}

#[test]
fn an_outcome_is_announced_and_takes_the_focus() {
	for (current, answer, expected) in [
		(Ok(Some(key())), Answer::KeySaved, "Saved CI."),
		(Ok(None), Answer::KeyRemoved, "Organization key removed."),
	] {
		let html = rendered(&current, &answer);
		assert!(html.contains(expected), "missing {expected}: {html}");
		assert!(html.contains("tabindex=\"-1\" autofocus"), "{html}");
	}

	// The address claims a key that isn't there.
	let html = rendered(&Ok(None), &Answer::KeySaved);
	assert!(!html.contains("model-key-notice"), "{html}");
	assert!(!html.contains("autofocus"), "{html}");

	let html = rendered(
		&Ok(Some(key())),
		&Answer::KeyNotRemoved("Try again.".to_owned()),
	);
	assert!(html.contains("role=\"alert\">Try again.</p>"), "{html}");
}

#[tokio::test]
async fn testing_the_key_asks_its_provider() {
	let github = MockServer::start_async().await;
	owns(&github, "acme", 22);
	let provider = MockServer::start_async().await;
	let asked = provider.mock(|when, then| {
		when.method(POST)
			.header("authorization", "Bearer test-only-key-1234");
		then.status(200)
			.json_body(serde_json::json!({ "choices": [{}] }));
	});
	let mut state = (*workspace_state(Some(&github)).await).clone();
	state.model_proxy_overrides = ModelProxyOverrides {
		openrouter_url: Some(provider.url("/chat/completions")),
		..ModelProxyOverrides::default()
	};
	let state = Arc::new(state);
	connect(&state, 22, "acme", "Organization").await;
	let path = "/projects/acme/key/test";

	let untested = submit(&state, path, &[], browser(1)).await;
	assert_eq!(untested.status, StatusCode::OK);
	assert!(
		!untested.html.contains("id=\"organization-key\""),
		"{}",
		untested.html
	);

	model_keys::set_organization_model_key(
		&state,
		1,
		"acme",
		&ModelKeyInput {
			label: "CI".to_owned(),
			provider: "openrouter".to_owned(),
			base_url: String::new(),
			model: "vendor/model".to_owned(),
			api_key: "test-only-key-1234".to_owned(),
		},
	)
	.await
	.unwrap();
	let tested = submit(&state, path, &[], browser(1)).await;
	assert!(
		tested
			.part("id=\"organization-key\"", "</li>")
			.contains("This key works. The provider answered."),
		"{}",
		tested.html
	);
	asked.assert();
}
