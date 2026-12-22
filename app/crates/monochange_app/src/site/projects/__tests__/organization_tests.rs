//! An organization's page creates projects and searches repositories.

#![allow(clippy::disallowed_methods)]

use httpmock::MockServer;
use monochange_app_api::sessions::Principal;
use monochange_shared::RepoInfo;

use super::*;
use crate::site::projects::tests::summary;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::connect;
use crate::site::tests::open;
use crate::site::tests::owns;
use crate::site::tests::project_state;
use crate::site::tests::submit;
use crate::site::tests::submit_from;
use crate::site::tests::workspace_state;

const ALICE: &str = "/projects/alice";

fn alice(count: i32, supports_projects: bool) -> OrganizationSummary {
	OrganizationSummary {
		login: "alice".to_owned(),
		personal: true,
		avatar_url: None,
		supports_projects,
		repositories: (1..=count)
			.map(|number| {
				RepoInfo {
					id: number,
					github_full_name: format!("alice/repo-{number:03}"),
					github_private: false,
					plan_tier: "free".to_owned(),
					installation_login: "alice".to_owned(),
					installation_suspended: false,
				}
			})
			.collect(),
		projects: Vec::new(),
	}
}

fn selection(query: &str) -> Selection {
	Selection::of(&Visit {
		uri: format!("{ALICE}?{query}").parse().unwrap(),
		account: monochange_projects::site::Account::SignedOut,
		user_id: None,
		asset_root: monochange_projects::site::AssetRoot::default(),
	})
}

#[test]
fn repositories_are_paged_and_searches_count_their_matches() {
	let organization = alice(30, true);
	let html = repositories(&organization, &selection("")).to_html_string();
	assert!(html.contains("30 repositories connected"), "{html}");
	assert!(html.contains("action=\"/projects/alice\""), "{html}");
	assert!(html.contains("class=\"pager\""), "{html}");
	// One account needs no filter for accounts, and no headings between them.
	assert!(!html.contains("name=\"org\""), "{html}");
	assert!(
		html.contains("<h3 title=\"alice/repo-001\">repo-001</h3>"),
		"{html}"
	);

	let html = repositories(&organization, &selection("q=repo-01")).to_html_string();
	assert!(
		html.contains("<span data-total=\"\">10</span> of 30"),
		"{html}"
	);

	let html = repositories(&alice(1, true), &selection("")).to_html_string();
	assert!(html.contains("1 repository connected"), "{html}");
}

#[test]
fn a_new_project_picks_from_every_repository() {
	let mut organization = alice(30, true);
	let html = projects(&organization, &Answer::Nothing).to_html_string();
	assert_eq!(html.matches("type=\"checkbox\"").count(), 30, "{html}");
	assert!(html.contains("No projects yet."), "{html}");
	assert!(
		html.contains("a project named Invoices lives at /projects/alice/projects/invoices"),
		"{html}"
	);

	organization.projects = vec![summary("api", 2)];
	let html = projects(&organization, &Answer::Nothing).to_html_string();
	let grid = html.split_once("<ul class=\"project-grid\">").unwrap().1;
	let card = grid.find("href=\"/projects/alice/projects/api\"").unwrap();
	let new = grid.find("<li class=\"project-new\">").unwrap();
	assert!(card < new, "{html}");
	assert!(!html.contains("No projects yet."), "{html}");
}

#[test]
fn an_unconfirmed_account_lists_projects_but_creates_none() {
	let mut organization = alice(1, false);
	let html = projects(&organization, &Answer::Nothing).to_html_string();
	assert!(!html.contains("project-grid"), "{html}");
	assert!(html.contains("still confirming this account"), "{html}");

	organization.projects = vec![summary("api", 2)];
	let html = projects(&organization, &Answer::Nothing).to_html_string();
	assert!(html.contains("project-grid"), "{html}");
	assert!(!html.contains("project-new"), "{html}");
}

#[tokio::test]
async fn creating_a_project_opens_it() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let created = submit(
		&state,
		&format!("{ALICE}/projects"),
		&[
			("name", "Invoices & Billing"),
			("description", "Money"),
			("repositories", "alice/one"),
			("repositories", "alice/two"),
		],
		browser(1),
	)
	.await;

	assert_eq!(created.status, StatusCode::SEE_OTHER);
	assert_eq!(
		created.location(),
		"/projects/alice/projects/invoices-billing"
	);
	let page = open(&state, created.location(), browser(1)).await;
	assert!(page.html.contains("2 in this project"), "{}", page.html);
}

#[tokio::test]
async fn a_project_that_was_not_created_keeps_the_form_filled() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let refused = submit(
		&state,
		&format!("{ALICE}/projects"),
		&[
			("name", "  "),
			("description", "Half <done>"),
			("repositories", "alice/two"),
		],
		browser(1),
	)
	.await;

	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		refused
			.part("<details id=\"new-project\"", ">")
			.contains("open")
	);
	assert!(
		refused.html.contains(">Half &lt;done&gt;</textarea>"),
		"{}",
		refused.html
	);
	assert!(
		refused.html.contains("value=\"alice/two\" checked"),
		"{}",
		refused.html
	);
	assert!(
		!refused.html.contains("value=\"alice/one\" checked"),
		"{}",
		refused.html
	);
	assert!(
		refused.html.contains("class=\"form-error\""),
		"{}",
		refused.html
	);
}

#[tokio::test]
async fn an_organization_keeps_one_key_for_its_repositories() {
	let github = MockServer::start_async().await;
	owns(&github, "acme", 22);
	let state = workspace_state(Some(&github)).await;
	connect(&state, 22, "acme", "Organization").await;
	let path = "/projects/acme/key";

	let page = open(&state, "/projects/acme", browser(1)).await;
	assert!(page.html.contains("GitHub organization"), "{}", page.html);
	assert!(page.html.contains("Add organization key"), "{}", page.html);

	let key = [
		("label", "CI"),
		("provider", "openrouter"),
		("base_url", ""),
		("model", "vendor/model"),
		("api_key", "test-only-key-1234"),
	];
	let saved = submit(&state, path, &key, browser(1)).await;
	assert_eq!(saved.status, StatusCode::SEE_OTHER);
	assert_eq!(saved.location(), "/projects/acme?key=saved#ai-model");
	let page = open(&state, saved.location(), browser(1)).await;
	assert!(page.html.contains("Saved CI."), "{}", page.html);
	assert!(page.html.contains("Replace key"), "{}", page.html);
	assert!(!page.html.contains("test-only-key-1234"), "{}", page.html);

	let mut unusable = key;
	unusable[3].1 = "";
	let refused = submit(&state, path, &unusable, browser(1)).await;
	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		refused.html.contains("class=\"form-error\""),
		"{}",
		refused.html
	);
	assert!(
		!refused.html.contains("test-only-key-1234"),
		"{}",
		refused.html
	);

	let removed = submit(&state, &format!("{path}/delete"), &[], browser(1)).await;
	assert_eq!(removed.location(), "/projects/acme?key=removed#ai-model");
	let page = open(&state, removed.location(), browser(1)).await;
	assert!(
		page.html.contains("Organization key removed."),
		"{}",
		page.html
	);

	let tested = submit(&state, &format!("{path}/test"), &[], browser(1)).await;
	assert_eq!(tested.status, StatusCode::OK);
	let removed = submit(&state, &format!("{path}/delete"), &[], browser(1)).await;
	assert_eq!(removed.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn only_an_owner_on_the_site_can_change_anything() {
	let state = project_state(None).await;

	for path in ["projects", "key", "key/test", "key/delete"] {
		let path = format!("{ALICE}/{path}");
		let fields = [
			("name", "Mine"),
			("label", "CI"),
			("provider", "openrouter"),
			("base_url", ""),
			("model", "vendor/model"),
			("api_key", "test-only-key-1234"),
		];
		let signed_out = submit(&state, &path, &fields, Principal::Anonymous).await;
		assert_eq!(signed_out.status, StatusCode::SEE_OTHER, "{path}");
		assert_eq!(signed_out.location(), "/login?next=%2Fprojects%2Falice");

		let elsewhere = submit_from(
			&state,
			Some("https://evil.example"),
			&path,
			&fields,
			browser(1),
		)
		.await;
		assert_eq!(elsewhere.status, StatusCode::FORBIDDEN, "{path}");

		let someone_else = submit(&state, &path, &fields, browser(2)).await;
		assert_eq!(someone_else.status, StatusCode::NOT_FOUND, "{path}");
	}
}

#[tokio::test]
async fn an_unknown_or_unreadable_organization_says_so() {
	let state = project_state(None).await;

	for who in [Principal::Anonymous, browser(2)] {
		let page = open(&state, ALICE, who).await;
		assert_eq!(page.status, StatusCode::NOT_FOUND);
		assert!(
			page.html.contains("Organization not found"),
			"{}",
			page.html
		);
	}

	break_table(&state, "installations").await;
	let page = open(&state, ALICE, browser(1)).await;
	assert_eq!(page.status, StatusCode::SERVICE_UNAVAILABLE);
	assert!(
		page.html.contains("This organization couldn't be loaded"),
		"{}",
		page.html
	);
}
