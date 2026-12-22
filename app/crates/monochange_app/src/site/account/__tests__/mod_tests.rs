//! The account page and its forms, as a signed-in browser uses them.

#![allow(clippy::disallowed_methods)]

use axum::http::header::SET_COOKIE;
use monochange_app_api::sessions::ClientPrincipal;
use monochange_app_api::sessions::Principal;
use monochange_app_db::client_sessions;
use monochange_shared::ClientKind;
use rstest::rstest;

use super::*;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::connect;
use crate::site::tests::open;
use crate::site::tests::save_key;
use crate::site::tests::submit;
use crate::site::tests::workspace_state;

const NEW_KEY: [(&str, &str); 5] = [
	("label", "Laptop"),
	("provider", "openrouter"),
	("base_url", ""),
	("model", "vendor/model"),
	("api_key", "test-only-key-5678"),
];

fn client() -> Principal {
	Principal::Client(ClientPrincipal {
		session_id: "mcs_test".to_owned(),
		user_id: 1,
		github_id: 101,
		github_login: "alice".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		client: ClientKind::Native,
		epoch: 0,
	})
}

#[tokio::test]
async fn a_new_account_explains_what_will_appear() {
	let page = open(&workspace_state(None).await, "/account", browser(1)).await;

	assert_eq!(page.status, StatusCode::OK);
	for text in [
		"<title>Account and devices — monochange</title>",
		"No keys saved yet.",
		"No repositories use your keys yet.",
		"No devices are connected.",
		"href=\"/oauth/connections\"",
		"Sign out everywhere",
	] {
		assert!(page.html.contains(text), "{text}: {}", page.html);
	}
	assert!(!page.html.contains("role=\"alert\""), "{}", page.html);
}

#[rstest]
#[case::signed_out(Principal::Anonymous)]
#[case::stale(Principal::Stale)]
#[case::client_token(client())]
#[tokio::test]
async fn only_a_browser_session_sees_its_keys_and_devices(#[case] who: Principal) {
	let state = workspace_state(None).await;
	save_key(&state, "CI key").await;
	let page = open(&state, "/account", who).await;

	assert_eq!(page.status, StatusCode::OK);
	for text in [
		"Your AI model keys couldn&#39;t be loaded.",
		"Your linked repositories couldn&#39;t be loaded.",
		"Your devices couldn&#39;t be loaded.",
	] {
		let text = [text.to_owned(), text.replace("&#39;", "'")];

		assert!(
			text.iter().any(|text| page.html.contains(text)),
			"{text:?}: {}",
			page.html
		);
	}
	assert!(
		page.html.contains("href=\"/login?next=%2Faccount\""),
		"{}",
		page.html
	);
	assert!(!page.html.contains("CI key"), "{}", page.html);
}

#[tokio::test]
async fn a_saved_key_is_listed_without_its_secret() {
	let state = workspace_state(None).await;
	let saved = submit(&state, "/account/keys", &NEW_KEY, browser(1)).await;

	assert_eq!(saved.status, StatusCode::SEE_OTHER);
	assert_eq!(saved.location(), "/account?done=key-saved");

	let page = open(&state, saved.location(), browser(1)).await;
	assert!(page.html.contains(">Key saved.</p>"), "{}", page.html);
	assert!(
		page.html
			.contains("id=\"saved-keys-title\" tabindex=\"-1\" autofocus"),
		"{}",
		page.html
	);
	assert!(page.html.contains("<h4>Laptop</h4>"), "{}", page.html);
	assert!(
		page.html.contains("<code>vendor/model</code>"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("test-only-key"), "{}", page.html);
	assert!(
		!page
			.html
			.contains("<details class=\"project-form-panel\" open")
	);

	// Another account sees none of it.
	let other = open(&state, "/account", browser(2)).await;
	assert!(!other.html.contains("Laptop"), "{}", other.html);
}

#[tokio::test]
async fn a_refused_key_keeps_the_form_apart_from_the_key() {
	let mut fields = NEW_KEY;
	fields[4].1 = "short secret";
	let page = submit(
		&workspace_state(None).await,
		"/account/keys",
		&fields,
		browser(1),
	)
	.await;

	assert_eq!(page.status, StatusCode::UNPROCESSABLE_ENTITY);
	let form = page.part("<details class=\"project-form-panel\" open", "</details>");
	assert!(form.contains("value=\"Laptop\""), "{form}");
	assert!(form.contains("value=\"vendor/model\""), "{form}");
	assert!(
		form.contains("class=\"form-error\" role=\"alert\""),
		"{form}"
	);
	assert!(!page.html.contains("short secret"), "{}", page.html);
}

#[tokio::test]
async fn a_provider_without_an_address_ignores_a_leftover_one() {
	let state = workspace_state(None).await;
	let mut fields = NEW_KEY;
	fields[2].1 = "https://left-over.example/v1";
	let saved = submit(&state, "/account/keys", &fields, browser(1)).await;

	assert_eq!(saved.location(), "/account?done=key-saved");
	let page = open(&state, "/account", browser(1)).await;
	assert!(!page.html.contains("left-over"), "{}", page.html);
}

#[tokio::test]
async fn testing_a_key_reports_beside_that_key() {
	let state = workspace_state(None).await;
	let [first, second] = [
		save_key(&state, "First").await,
		save_key(&state, "Second").await,
	];
	// The stored secret no longer opens, so no provider is asked.
	monochange_app_db::sql::query("UPDATE model_keys SET sealed_api_key = 'x' WHERE id = ?1")
		.bind(first)
		.execute(&state.db)
		.await
		.unwrap();
	let page = submit(
		&state,
		&format!("/account/keys/{first}/test"),
		&[],
		browser(1),
	)
	.await;

	assert_eq!(page.status, StatusCode::OK);
	let row = |key: i32| page.part(&format!("<li id=\"model-key-{key}\">"), "</li>");
	assert!(
		row(first).contains("could not be decrypted"),
		"{}",
		row(first)
	);
	assert!(
		!row(second).contains("could not be decrypted"),
		"{}",
		row(second)
	);

	// Somebody else's key doesn't exist for this account.
	let other = submit(
		&state,
		&format!("/account/keys/{second}/test"),
		&[],
		browser(2),
	)
	.await;
	assert!(!other.html.contains("Second"), "{}", other.html);
}

#[tokio::test]
async fn a_key_and_its_links_can_be_removed() {
	let state = workspace_state(None).await;
	let [one, two] = connect(&state, 11, "alice", "User").await;
	let key = save_key(&state, "CI key").await;
	for repository in [one, two] {
		model_keys::set_repository_model_link(&state, 1, repository, &key.to_string())
			.await
			.unwrap();
	}

	let page = open(&state, "/account", browser(1)).await;
	assert!(
		page.html.contains("CI in alice/one stops using CI key."),
		"{}",
		page.html
	);

	let link = format!("/account/links/{one}/delete");
	let removed = submit(&state, &link, &[], browser(1)).await;
	assert_eq!(removed.location(), "/account?done=link-removed");
	let page = open(&state, removed.location(), browser(1)).await;
	assert!(page.html.contains(">Link removed.</p>"), "{}", page.html);
	assert!(!page.html.contains("alice/one"), "{}", page.html);
	assert!(page.html.contains("alice/two"), "{}", page.html);

	let again = submit(&state, &link, &[], browser(1)).await;
	assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		again.html.contains("Repository link not found."),
		"{}",
		again.html
	);

	let delete = format!("/account/keys/{key}/delete");
	let refused = submit(&state, &delete, &[], browser(2)).await;
	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		refused.html.contains("Model key not found."),
		"{}",
		refused.html
	);
	let deleted = submit(&state, &delete, &[], browser(1)).await;
	assert_eq!(deleted.location(), "/account?done=key-deleted");
	let page = open(&state, deleted.location(), browser(1)).await;
	assert!(page.html.contains(">Key deleted.</p>"), "{}", page.html);
	assert!(!page.html.contains("CI key"), "{}", page.html);
}

#[tokio::test]
async fn an_inactive_link_says_why() {
	let state = workspace_state(None).await;
	let [one, _] = connect(&state, 11, "alice", "User").await;
	let key = save_key(&state, "CI key").await;
	model_keys::set_repository_model_link(&state, 1, one, &key.to_string())
		.await
		.unwrap();
	monochange_app_db::sql::query("UPDATE installations SET github_account_type = 'Organization'")
		.execute(&state.db)
		.await
		.unwrap();
	monochange_app_db::sql::query("UPDATE organizations SET account_type = 'Organization'")
		.execute(&state.db)
		.await
		.unwrap();
	let page = open(&state, "/account", browser(1)).await;

	assert!(
		page.html
			.contains("Removes this inactive link for alice/one."),
		"{}",
		page.html
	);
	assert!(
		page.html.contains("class=\"model-key-inactive\""),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn revoking_a_device_signs_only_that_device_out() {
	let state = workspace_state(None).await;
	let device = client_sessions::create_session(&state.db, 1, "native", 0, "mcd_first")
		.await
		.unwrap()
		.id;
	client_sessions::create_session(&state.db, 1, "extension", 0, "mcd_second")
		.await
		.unwrap();

	let page = open(&state, "/account", browser(1)).await;
	assert_eq!(page.html.matches(">Revoke<").count(), 2, "{}", page.html);

	// Another account's device stays signed in, and nothing says it exists.
	let revoke = format!("/account/devices/{device}/revoke");
	submit(&state, &revoke, &[], browser(2)).await;
	assert!(
		client_sessions::resolve_session(&state.db, "mcd_first")
			.await
			.unwrap()
			.is_some()
	);

	let revoked = submit(&state, &revoke, &[], browser(1)).await;
	assert_eq!(revoked.location(), "/account?done=device-revoked");
	assert!(
		client_sessions::resolve_session(&state.db, "mcd_first")
			.await
			.unwrap()
			.is_none()
	);
	assert!(
		client_sessions::resolve_session(&state.db, "mcd_second")
			.await
			.unwrap()
			.is_some()
	);
	let page = open(&state, revoked.location(), browser(1)).await;
	assert!(page.html.contains(">Device revoked.</p>"), "{}", page.html);
}

#[tokio::test]
async fn signing_out_everywhere_ends_this_session_too() {
	let state = workspace_state(None).await;
	client_sessions::create_session(&state.db, 1, "native", 0, "mcd_doomed")
		.await
		.unwrap();
	let out = submit(&state, "/account/sign-out-everywhere", &[], browser(1)).await;

	assert_eq!(out.status, StatusCode::SEE_OTHER);
	assert_eq!(out.location(), "/login");
	let cookie = out.headers[SET_COOKIE].to_str().unwrap();
	assert!(cookie.starts_with(oauth::SESSION_COOKIE_NAME), "{cookie}");
	assert!(cookie.contains("Max-Age=0"), "{cookie}");
	assert!(
		client_sessions::resolve_session(&state.db, "mcd_doomed")
			.await
			.unwrap()
			.is_none()
	);
}

#[rstest]
#[case("/account/devices/any/revoke", "The device couldn")]
#[case("/account/sign-out-everywhere", "Sign out failed.")]
#[tokio::test]
async fn a_change_that_cannot_be_saved_says_so(#[case] path: &str, #[case] message: &str) {
	let state = workspace_state(None).await;
	break_table(&state, "client_sessions").await;
	let page = submit(&state, path, &[], browser(1)).await;

	assert_eq!(page.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(page.html.contains(message), "{}", page.html);
	assert!(!page.headers.contains_key(SET_COOKIE));
}

#[tokio::test]
async fn an_unknown_outcome_in_the_address_is_ignored() {
	let page = open(
		&workspace_state(None).await,
		"/account?done=%3Cscript%3E",
		browser(1),
	)
	.await;

	assert!(
		!page.html.contains("class=\"model-key-notice\""),
		"{}",
		page.html
	);
	assert!(!page.html.contains("<script>\""), "{}", page.html);
}
