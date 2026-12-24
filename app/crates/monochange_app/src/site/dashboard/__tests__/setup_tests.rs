//! Connecting repositories, approving permissions, and frozen release cuts.

#![allow(clippy::disallowed_methods)]

use axum::http::header::SET_COOKIE;
use httpmock::Method::GET;
use httpmock::MockServer;
use monochange_app_api::oauth;
use monochange_app_api::sessions::Principal;
use monochange_app_db::sql;
use rstest::rstest;

use super::*;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::connect;
use crate::site::tests::open;
use crate::site::tests::submit;
use crate::site::tests::workspace_state;

/// Answers the lookup of the GitHub App with `status`.
fn app(github: &MockServer, status: u16) {
	github.mock(|when, then| {
		when.method(GET).path("/app");
		then.status(status).json_body(serde_json::json!({
			"slug": "test-app",
			"permissions": {"contents": "write"},
			"message": "test-only-sensitive-response",
		}));
	});
}

/// Records `count` pull requests merged into alice/one over the last hour.
async fn merge(state: &AppState, count: i64) {
	let repository: i64 =
		sql::query("SELECT github_repo_id FROM repositories WHERE github_full_name = 'alice/one'")
			.one(&state.db)
			.await
			.unwrap();
	let now = chrono::Utc::now().timestamp();

	for index in 0..count {
		monochange_app_db::velocity::record_merged_pull_request(
			&state.db,
			repository,
			index + 1,
			"main",
			now - (count - 1 - index) * 300,
		)
		.await
		.unwrap();
	}
}

#[tokio::test]
async fn the_dashboard_ties_the_installation_link_to_the_browser() {
	let github = MockServer::start_async().await;
	app(&github, 200);
	let state = workspace_state(Some(&github)).await;
	let page = open(&state, PATH, browser(1)).await;
	let panel = page.part("id=\"connection\"", "</section>");

	assert!(
		panel.contains("href=\"https://github.com/apps/test-app/installations/new?state="),
		"{panel}"
	);
	assert!(
		page.headers[SET_COOKIE]
			.to_str()
			.unwrap()
			.starts_with(oauth::OAUTH_COOKIE_NAME)
	);
}

#[tokio::test]
async fn a_failed_app_lookup_offers_to_try_again() {
	let github = MockServer::start_async().await;
	app(&github, 503);
	let state = workspace_state(Some(&github)).await;
	let page = open(&state, PATH, browser(1)).await;
	let panel = page.part("id=\"connection\"", "</section>");

	assert!(
		panel.contains("Repository setup couldn't be loaded"),
		"{panel}"
	);
	assert!(!page.headers.contains_key(SET_COOKIE));
	assert!(!page.html.contains("test-only-sensitive-response"));
}

#[tokio::test]
async fn the_dashboard_loads_the_notices_from_their_pages() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, PATH, browser(1)).await;

	for (id, path) in [
		(PERMISSIONS, PERMISSIONS_PATH),
		(RELEASE_CUTS, RELEASE_CUTS_PATH),
	] {
		let notice = page.part(&format!("id=\"{id}\" "), "</div>");
		assert!(
			notice.starts_with(&format!("data-load=\"{path}\"><noscript>")),
			"{notice}"
		);
		assert!(notice.contains(&format!("href=\"{path}\"")), "{notice}");
	}
}

#[tokio::test]
async fn an_installation_behind_on_permissions_links_to_its_review_page() {
	let github = MockServer::start_async().await;
	app(&github, 200);
	github.mock(|when, then| {
		when.method(GET).path("/app/installations/11");
		then.json_body(serde_json::json!({
			"id": 11,
			"account": {"id": 11, "login": "alice", "type": "User"},
			"permissions": {"contents": "read"},
		}));
	});
	let state = workspace_state(Some(&github)).await;
	connect(&state, 11, "alice", "User").await;
	let page = open(&state, PERMISSIONS_PATH, browser(1)).await;
	let notice = page.part("id=\"permission-updates\">", "</section>");

	assert!(notice.contains("Contents: write (now read)"), "{notice}");
	assert!(
		notice.contains("href=\"https://github.com/settings/installations/11\""),
		"{notice}"
	);
	assert!(
		page.html.contains("<p class=\"project-empty\" hidden"),
		"{}",
		page.html
	);
}

#[rstest]
#[case(PERMISSIONS_PATH, "No account needs to approve anything right now.")]
#[case(RELEASE_CUTS_PATH, "No repository merges often enough")]
#[tokio::test]
async fn a_notice_without_news_says_so(#[case] path: &str, #[case] text: &str) {
	let github = MockServer::start_async().await;
	let page = open(&workspace_state(Some(&github)).await, path, browser(1)).await;

	assert_eq!(page.status, StatusCode::OK);
	assert!(
		page.html
			.contains(&format!("<p class=\"project-empty\">{text}")),
		"{}",
		page.html
	);
}

#[rstest]
#[case(PERMISSIONS_PATH, "The permissions couldn't be checked.")]
#[case(RELEASE_CUTS_PATH, "Your repositories couldn't be checked.")]
#[tokio::test]
async fn a_notice_that_cannot_be_checked_says_so(#[case] path: &str, #[case] text: &str) {
	let github = MockServer::start_async().await;
	let state = workspace_state(Some(&github)).await;
	break_table(&state, "repositories").await;
	let page = open(&state, path, browser(1)).await;

	assert!(page.html.contains(text), "{}", page.html);
}

#[rstest]
#[case(PERMISSIONS_PATH)]
#[case(RELEASE_CUTS_PATH)]
#[tokio::test]
async fn a_notice_needs_a_session(#[case] path: &str) {
	let page = open(&workspace_state(None).await, path, Principal::Anonymous).await;

	assert_eq!(page.location(), "/login?next=%2Fdashboard");
}

#[tokio::test]
async fn a_busy_repository_offers_frozen_release_cuts() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	merge(&state, 8).await;
	let page = open(&state, RELEASE_CUTS_PATH, browser(1)).await;
	let notice = page.part("id=\"release-cuts\">", "</section>");

	assert!(notice.contains("<h3>alice/one</h3>"), "{notice}");
	assert!(notice.contains("8 PRs merged in"), "{notice}");
	assert!(
		notice.contains("name=\"repository\" value=\"alice/one\""),
		"{notice}"
	);
	assert!(
		notice.contains("data-copy-from=\"release-cut-prompt-alice/one\""),
		"{notice}"
	);
	assert!(
		notice.contains("<code id=\"release-cut-prompt-alice/one\">"),
		"{notice}"
	);
}

#[rstest]
#[case("alice/one")]
#[case("other/<secret>")]
#[tokio::test]
async fn a_setup_that_cannot_open_points_to_the_prompt(#[case] repository: &str) {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let answer = submit(
		&state,
		RELEASE_CUTS_PATH,
		&[("repository", repository)],
		browser(1),
	)
	.await;

	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		answer
			.html
			.contains("Couldn't open the setup PR automatically ("),
		"{}",
		answer.html
	);
	assert!(!answer.html.contains("<secret>"), "{}", answer.html);
}

#[rstest]
#[case(true, true, "Opened setup PR on <code>monochange/cuts</code>: ")]
#[case(
	false,
	false,
	"Updated setup PR on <code>monochange/cuts</code> (workflow snippet included"
)]
fn an_opened_setup_links_to_its_pull_request(
	#[case] created: bool,
	#[case] workflow_committed: bool,
	#[case] text: &str,
) {
	let html = setup_opened(&ReleaseCutSetupResult {
		repository: "alice/one".to_owned(),
		pull_request_number: 42,
		pull_request_url: "https://github.com/alice/one/pull/42".to_owned(),
		branch: "monochange/cuts".to_owned(),
		created,
		workflow_committed,
		cohort: None,
	})
	.to_html_string();

	assert!(html.contains(text), "{html}");
	assert!(html.contains("role=\"status\""), "{html}");
	assert!(
		html.contains("href=\"https://github.com/alice/one/pull/42\""),
		"{html}"
	);
	assert!(html.contains(">View PR #42</a>"), "{html}");
}

#[tokio::test]
async fn a_busy_repository_with_cohorts_asks_which_one_to_switch() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	merge(&state, 8).await;
	let page = open(&state, RELEASE_CUTS_PATH, browser(1)).await;
	assert!(!page.html.contains("name=\"cohort\""), "{}", page.html);

	let html = release_cut_suggestion(&ReleaseCutSuggestion {
		repository: "alice/one".to_owned(),
		peak_prs_in_hour: 8,
		merged_prs_24h: 8,
		burst_summary: "8 PRs merged in 1 hour".to_owned(),
		guide_url: "/guide".to_owned(),
		agent_prompt: "prompt".to_owned(),
		cohorts: vec!["default".to_owned(), "backend".to_owned()],
	})
	.to_html_string();

	assert!(html.contains("Release cohort"), "{html}");
	assert!(html.contains("name=\"cohort\" required"), "{html}");
	assert!(
		html.contains("<option value=\"\">Choose a cohort</option>"),
		"{html}"
	);
	assert!(
		html.contains("<option value=\"backend\">backend</option>"),
		"{html}"
	);
	assert!(
		html.contains("can't tell which cohort they belong to"),
		"{html}"
	);
}

#[test]
fn an_opened_cohort_setup_points_to_the_remaining_workflow_changes() {
	let html = setup_opened(&ReleaseCutSetupResult {
		repository: "alice/one".to_owned(),
		pull_request_number: 42,
		pull_request_url: "https://github.com/alice/one/pull/42".to_owned(),
		branch: "monochange/cuts-backend".to_owned(),
		created: true,
		workflow_committed: false,
		cohort: Some("backend".to_owned()),
	})
	.to_html_string();

	assert!(
		html.contains("The PR body lists the workflow changes"),
		"{html}"
	);
	assert!(!html.contains("workflows: write"), "{html}");
}

#[rstest]
#[case(&[], "choose the one to switch: `default`, `backend`")]
#[case(&[("cohort", "")], "choose the one to switch: `default`, `backend`")]
#[case(&[("cohort", "web")], "no release cohort `web`")]
#[tokio::test]
async fn a_setup_without_a_valid_cohort_lists_them(
	#[case] cohort: &[(&str, &str)],
	#[case] text: &str,
) {
	let github = MockServer::start_async().await;
	github.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/app/installations/11/access_tokens");
		then.status(201).json_body(serde_json::json!({
			"token": "test-only-token",
			"expires_at": "2099-01-01T00:00:00Z",
		}));
	});
	github.mock(|when, then| {
		when.method(GET).path("/repos/alice/one");
		then.json_body(serde_json::json!({"default_branch": "main"}));
	});
	github.mock(|when, then| {
		when.method(GET).path("/repos/alice/one/git/ref/heads/main");
		then.json_body(serde_json::json!({"object": {"sha": "base"}}));
	});
	github.mock(|when, then| {
		when.method(GET)
			.path("/repos/alice/one/contents/monochange.toml");
		then.body("[source]\nowner = \"alice\"\n[cohort.backend]\nmembers = [\"server\"]\n");
	});
	let state = workspace_state(Some(&github)).await;
	connect(&state, 11, "alice", "User").await;
	let fields = [&[("repository", "alice/one")], cohort].concat();
	let answer = submit(&state, RELEASE_CUTS_PATH, &fields, browser(1)).await;

	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(answer.html.contains(text), "{}", answer.html);
}
