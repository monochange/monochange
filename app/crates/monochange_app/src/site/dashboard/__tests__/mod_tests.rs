//! The dashboard: which repositories it shows, and how each gets its key.

#![allow(clippy::disallowed_methods)]

use httpmock::Method::GET;
use httpmock::MockServer;
use monochange_app_api::sessions::Principal;
use monochange_app_db::model_keys as stored_keys;
use rstest::rstest;

use super::*;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::connect;
use crate::site::tests::open;
use crate::site::tests::save_key;
use crate::site::tests::submit;
use crate::site::tests::workspace_state;

/// Makes alice an owner of the organization `login` on GitHub.
fn owns(github: &MockServer, login: &str, id: i64) {
	github.mock(|when, then| {
		when.method(GET)
			.path(format!("/user/memberships/orgs/{login}"));
		then.json_body(serde_json::json!({
			"state": "active",
			"role": "admin",
			"organization": {"id": id},
		}));
	});
}

/// Alice's own account and the organization acme, with two repositories each.
async fn two_accounts(github: &MockServer) -> (Arc<AppState>, [i32; 2], [i32; 2]) {
	owns(github, "acme", 22);
	let state = workspace_state(Some(github)).await;
	let personal = connect(&state, 11, "alice", "User").await;
	let organization = connect(&state, 22, "acme", "Organization").await;

	(state, personal, organization)
}

/// Uses the key `key` for the repository `repository` of alice's.
async fn use_key(state: &AppState, repository: i32, key: i32) {
	model_keys::set_repository_model_link(state, 1, repository, &key.to_string())
		.await
		.unwrap();
}

#[tokio::test]
async fn accounts_start_folded_with_their_counts() {
	let github = MockServer::start_async().await;
	let (state, ..) = two_accounts(&github).await;
	let page = open(&state, PATH, browser(1)).await;

	assert_eq!(page.status, StatusCode::OK);
	assert!(page.html.contains("Signed in as alice."), "{}", page.html);
	assert!(
		page.html
			.contains("<span data-when=\"all\">4 repositories connected</span>"),
		"{}",
		page.html
	);
	let acme = page.part("data-account=\"acme\"", "<summary");
	assert!(acme.contains("<span>Organization</span>"), "{acme}");
	assert!(
		acme.contains("<span data-when=\"all\">2 repositories</span>"),
		"{acme}"
	);
	assert!(
		acme.contains("<span data-when=\"all\">0 projects</span>"),
		"{acme}"
	);
	assert!(!acme.contains(" open"), "{acme}");
	let alice = page.part("data-account=\"alice\"", "<summary");
	assert!(alice.contains("<span>Personal account</span>"), "{alice}");
	assert!(!alice.contains(" open"), "{alice}");
	assert!(
		page.html.contains("Manage acme's projects"),
		"{}",
		page.html
	);
	assert!(
		page.html
			.contains("<div class=\"repository-empty\" data-no-matches=\"\" hidden"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn a_single_account_starts_open() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, browser(1)).await;

	assert!(
		page.part("id=\"account-alice\"", ">").contains("open"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("name=\"org\""), "{}", page.html);
}

#[tokio::test]
async fn a_search_opens_the_accounts_that_match() {
	let github = MockServer::start_async().await;
	let (state, ..) = two_accounts(&github).await;
	let page = open(&state, "/dashboard?q=two", browser(1)).await;

	assert!(
		page.html.contains(
			"<span data-when=\"filtered\"><span data-total=\"\">2</span> of 4 repositories match</span>"
		),
		"{}",
		page.html
	);
	for account in ["id=\"account-alice\"", "id=\"account-acme\""] {
		assert!(page.part(account, ">").contains("open"), "{account}");
	}
}

#[tokio::test]
async fn the_account_filter_hides_the_other_accounts() {
	let github = MockServer::start_async().await;
	let (state, ..) = two_accounts(&github).await;
	let page = open(&state, "/dashboard?org=acme", browser(1)).await;

	assert!(page.part("data-account=\"alice\"", ">").contains("hidden"));
	assert!(!page.part("data-account=\"acme\"", ">").contains("hidden"));
	assert!(
		page.html
			.contains("<span data-count=\"\">0</span> of 2 repositories match"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn a_search_without_matches_offers_to_clear_the_filters() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, "/dashboard?q=missing", browser(1)).await;

	assert!(!page.part("data-no-matches=\"\"", ">").contains("hidden"));
	assert!(
		page.html
			.contains("<a href=\"/dashboard\" class=\"button button-quiet\">Clear filters</a>"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn an_empty_workspace_points_to_setup() {
	let page = open(&workspace_state(None).await, PATH, browser(1)).await;

	assert!(
		page.html.contains("No repositories connected yet"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("role=\"search\""), "{}", page.html);
	assert!(!page.html.contains("data-load=\"/"), "{}", page.html);
	assert!(
		page.html
			.contains("The monochange GitHub App isn't available yet"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn an_organization_repository_shows_whether_it_has_a_key() {
	let github = MockServer::start_async().await;
	let (state, ..) = two_accounts(&github).await;
	let page = open(&state, PATH, browser(1)).await;
	let row = page.part("AI model key for acme/one: ", "</p>");
	assert!(row.ends_with("No organization key"), "{row}");

	let organization = monochange_app_db::projects::find_organization(
		&state.db,
		monochange_app_db::projects::GITHUB,
		"acme",
	)
	.await
	.unwrap()
	.unwrap();
	stored_keys::set_organization_key(
		&state.db,
		organization.id,
		&stored_keys::NewModelKey {
			label: "Team",
			provider: "openrouter",
			base_url: None,
			model: "vendor/model",
			sealed_api_key: "sealed",
			key_hint: "1234",
		},
	)
	.await
	.unwrap();
	let page = open(&state, PATH, browser(1)).await;
	let row = page.part("AI model key for acme/one: ", "</p>");
	assert!(row.ends_with("Using organization key"), "{row}");
}

#[tokio::test]
async fn a_personal_repository_chooses_among_the_visitors_keys() {
	let state = workspace_state(None).await;
	let [one, two] = connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, browser(1)).await;
	assert!(page.html.contains("Add AI model key"), "{}", page.html);
	assert!(
		!page.html.contains("name=\"model_key_id\""),
		"{}",
		page.html
	);

	let key = save_key(&state, "Release notes").await;
	use_key(&state, one, key).await;
	let page = open(&state, PATH, browser(1)).await;
	let chosen = page.part(&format!("id=\"repo-model-key-{one}\""), "</select>");
	assert!(
		chosen.contains(&format!("<option value=\"{key}\" selected")),
		"{chosen}"
	);
	assert!(
		chosen.contains("Release notes (OpenRouter, ends 1234)"),
		"{chosen}"
	);
	let other = page.part(&format!("id=\"repo-model-key-{two}\""), "</select>");
	assert!(other.contains("<option value=\"\" selected"), "{other}");
	assert!(page.html.contains("Add another key"), "{}", page.html);
}

#[tokio::test]
async fn saving_a_choice_returns_to_the_repository() {
	let state = workspace_state(None).await;
	let [one, _] = connect(&state, 11, "alice", "User").await;
	let key = save_key(&state, "Release notes").await.to_string();
	let path = format!("/repositories/{one}/key?q=one&org=alice");
	let answer = submit(&state, &path, &[("model_key_id", &key)], browser(1)).await;

	assert_eq!(answer.status, StatusCode::SEE_OTHER);
	assert_eq!(
		answer.location(),
		format!("/dashboard?q=one&org=alice&saved={one}#repository-{one}")
	);
	let page = open(&state, answer.location(), browser(1)).await;
	let row = page.part(&format!("id=\"repo-model-key-{one}\""), "data-new-key");
	assert!(row.contains(">Saved</"), "{row}");
	assert!(
		row.contains(&format!("<option value=\"{key}\" selected")),
		"{row}"
	);

	let answer = submit(&state, &path, &[("model_key_id", "")], browser(1)).await;
	assert_eq!(answer.status, StatusCode::SEE_OTHER);
	let links = stored_keys::list_user_repository_links(&state.db, 1)
		.await
		.unwrap();
	assert!(links.is_empty(), "the choice of no key removes the link");
}

#[tokio::test]
async fn a_refused_choice_explains_itself_at_the_repository() {
	let state = workspace_state(None).await;
	let [one, _] = connect(&state, 11, "alice", "User").await;
	save_key(&state, "Release notes").await;
	let path = format!("/repositories/{one}/key");
	let answer = submit(&state, &path, &[("model_key_id", "999")], browser(1)).await;

	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	let row = answer.part(&format!("id=\"repo-model-key-{one}\""), "data-new-key");
	assert!(row.contains("role=\"alert\""), "{row}");
	assert!(!row.contains(">Saved</"), "{row}");
	assert!(answer.part("id=\"account-alice\"", ">").contains("open"));
}

/// The fields of a form that adds a key.
fn new_key<'a>(provider: &'a str, api_key: &'a str) -> [(&'a str, &'a str); 5] {
	[
		("label", "Fresh <key>"),
		("provider", provider),
		("base_url", "https://left.example/v1"),
		("model", "vendor/model"),
		("api_key", api_key),
	]
}

#[tokio::test]
async fn a_new_key_is_saved_and_used_for_the_repository() {
	let state = workspace_state(None).await;
	let [one, _] = connect(&state, 11, "alice", "User").await;
	let path = format!("/repositories/{one}/keys");
	let fields = new_key("openrouter", "test-only-key-1234");
	let answer = submit(&state, &path, &fields, browser(1)).await;

	assert_eq!(answer.status, StatusCode::SEE_OTHER);
	assert_eq!(
		answer.location(),
		format!("/dashboard?added={one}#repository-{one}")
	);
	let page = open(&state, answer.location(), browser(1)).await;
	assert!(
		page.part("id=\"dashboard-status\"", "</p>")
			.ends_with("Saved Fresh &lt;key&gt; and using it for alice/one."),
		"{}",
		page.html
	);
	assert!(
		page.part(&format!("id=\"repo-model-key-{one}\""), ">")
			.contains("autofocus"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn a_refused_new_key_keeps_the_form_without_the_secret() {
	let state = workspace_state(None).await;
	let [one, two] = connect(&state, 11, "alice", "User").await;
	let path = format!("/repositories/{one}/keys");
	let fields = new_key("openrouter", "too-short");
	let answer = submit(&state, &path, &fields, browser(1)).await;

	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	let form = answer.part(&format!("data-new-key=\"{one}\""), "</details>");
	assert!(form.contains("value=\"Fresh &lt;key&gt;\""), "{form}");
	assert!(form.contains("at least 12 characters"), "{form}");
	assert!(!answer.html.contains("too-short"), "{}", answer.html);
	let other = answer.part(&format!("data-new-key=\"{two}\""), "</details>");
	assert!(!other.contains("<form"), "{other}");
}

#[tokio::test]
async fn the_form_for_a_new_key_opens_without_the_script() {
	let state = workspace_state(None).await;
	let [one, two] = connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, browser(1)).await;
	let row = page.part(&format!("data-new-key=\"{one}\""), "</details>");
	let link = format!("href=\"/dashboard?new-key={one}#repository-{one}\"");
	assert!(row.contains(&link), "{row}");
	assert!(!row.contains("<form"), "{row}");

	let page = open(&state, &format!("/dashboard?new-key={one}"), browser(1)).await;
	let row = page.part(&format!("data-new-key=\"{one}\""), "</details>");
	assert!(
		row.contains(&format!("action=\"/repositories/{one}/keys\"")),
		"{row}"
	);
	let other = page.part(&format!("data-new-key=\"{two}\""), "</details>");
	assert!(!other.contains("<form"), "{other}");
}

#[tokio::test]
async fn the_page_carries_the_form_that_the_script_copies() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, browser(1)).await;
	let template = page.part("<template id=\"new-key-form\">", "</template>");

	assert!(
		template.contains("action=\"/repositories/{id}/keys\""),
		"{template}"
	);
	assert!(template.contains("New key for {name}"), "{template}");
}

#[tokio::test]
async fn repositories_show_when_the_keys_cannot_be_loaded() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	break_table(&state, "model_keys").await;
	let page = open(&state, PATH, browser(1)).await;

	assert_eq!(page.status, StatusCode::OK);
	assert!(
		page.html.contains("2 repositories connected"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("Add AI model key"), "{}", page.html);
}

#[tokio::test]
async fn the_page_says_when_repositories_cannot_be_loaded() {
	let state = workspace_state(None).await;
	break_table(&state, "repositories").await;
	let page = open(&state, PATH, browser(1)).await;

	assert!(
		page.html.contains("Repositories couldn't be loaded"),
		"{}",
		page.html
	);
	assert!(!page.html.contains("no such table"), "{}", page.html);
}

#[rstest]
#[case(Principal::Anonymous, "Your workspace starts here.")]
#[case(Principal::Stale, "Your workspace starts here.")]
#[case(Principal::Invalid, "Your session couldn't be loaded")]
#[tokio::test]
async fn a_visitor_without_a_session_sees_no_repositories(
	#[case] who: Principal,
	#[case] title: &str,
) {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, who).await;

	assert!(page.html.contains(title), "{}", page.html);
	assert!(page.html.contains("Continue with GitHub"), "{}", page.html);
	assert!(!page.html.contains("alice/one"), "{}", page.html);
}

#[tokio::test]
async fn an_account_without_an_avatar_shows_its_initial() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, browser(1)).await;

	assert!(
		page.html.contains(
			"<span class=\"organization-avatar\" title=\"alice\" aria-hidden=\"true\">A</span>"
		),
		"{}",
		page.html
	);

	monochange_app_db::sql::query(
		"UPDATE organizations SET github_avatar_url = 'https://avatars.example/a'",
	)
	.execute(&state.db)
	.await
	.unwrap();
	let page = open(&state, PATH, browser(1)).await;
	assert!(
		page.html
			.contains("class=\"organization-avatar\" src=\"https://avatars.example/a\""),
		"{}",
		page.html
	);
}
