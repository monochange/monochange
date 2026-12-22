//! The workspace lists an account's projects, or says where to start.

#![allow(clippy::disallowed_methods)]

use monochange_app_api::sessions::Principal;
use rstest::rstest;

use super::*;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::open;
use crate::site::tests::project_state;
use crate::site::tests::workspace_state;

pub(crate) fn summary(slug: &str, repository_count: i64) -> ProjectSummary {
	ProjectSummary {
		slug: slug.to_owned(),
		name: slug.to_uppercase(),
		description: String::new(),
		repository_count,
		feedback_counts: None,
	}
}

fn acme(projects: Vec<ProjectSummary>) -> OrganizationSummary {
	OrganizationSummary {
		login: "acme".to_owned(),
		personal: false,
		avatar_url: None,
		supports_projects: true,
		repositories: Vec::new(),
		projects,
	}
}

#[tokio::test]
async fn an_empty_workspace_offers_the_next_step_for_each_visitor() {
	let state = workspace_state(None).await;

	let page = open(&state, PATH, Principal::Anonymous).await;
	assert_eq!(page.status, StatusCode::OK);
	assert!(
		page.html.contains(
			"<a href=\"/login?next=%2Fprojects\" class=\"button button-brand\">Continue with GitHub</a>"
		),
		"{}",
		page.html
	);
	assert!(!page.html.contains("Install the CLI"), "{}", page.html);

	let page = open(&state, PATH, browser(1)).await;
	assert!(page.html.contains("Install the CLI"), "{}", page.html);
	assert!(
		page.html.contains("href=\"/book/guide/github-app\""),
		"{}",
		page.html
	);
	assert!(!page.html.contains("Continue with GitHub"), "{}", page.html);
}

#[tokio::test]
async fn a_workspace_lists_projects_and_leads_to_new_ones() {
	let state = project_state(None).await;
	let page = open(&state, PATH, browser(1)).await;

	for expected in [
		"<h2><a href=\"/projects/alice\">alice</a></h2><p>1 project</p>",
		"<a href=\"/projects/alice/projects/pocketbook\" class=\"project-card\"><h3>Pocketbook</h3><p>Invoicing</p>",
		"<p class=\"project-card-meta\">2 repositories</p>",
		"Nothing waiting on you",
		"href=\"/projects/alice#new-project\"",
	] {
		assert!(
			page.html.contains(expected),
			"missing {expected}: {}",
			page.html
		);
	}
}

#[tokio::test]
async fn a_workspace_that_fails_to_load_says_how_to_recover() {
	let state = project_state(None).await;

	let page = open(&state, PATH, Principal::Invalid).await;
	assert_eq!(page.status, StatusCode::OK);
	assert!(
		page.html.contains(
			"role=\"alert\">Your session couldn't be loaded. <a href=\"/login?next=%2Fprojects\""
		),
		"{}",
		page.html
	);

	break_table(&state, "installations").await;
	let page = open(&state, PATH, browser(1)).await;
	assert_eq!(page.status, StatusCode::SERVICE_UNAVAILABLE);
	assert!(
		page.html
			.contains("role=\"alert\">Projects couldn't be loaded."),
		"{}",
		page.html
	);
	assert!(!page.html.contains("no such table"), "{}", page.html);
}

#[test]
fn an_account_without_projects_links_to_its_page() {
	let html = organization(&acme(Vec::new())).to_html_string();

	assert!(html.contains("<p>0 projects</p>"), "{html}");
	assert!(
		html.contains("<a href=\"/projects/acme\" class=\"text-link\">Manage acme's projects"),
		"{html}"
	);
	assert!(!html.contains("project-grid"), "{html}");
}

#[test]
fn a_card_escapes_what_its_maintainers_wrote() {
	let project = ProjectSummary {
		name: "<img src=x onerror=alert('name')>".to_owned(),
		description: "<script>alert('description')</script>".to_owned(),
		..summary("api\" onmouseover=\"alert(1)", 1)
	};
	let html = card("acme", &project).to_html_string();

	assert!(html.contains("&lt;img"), "{html}");
	assert!(html.contains("&lt;script&gt;"), "{html}");
	assert!(!html.contains("<script>"), "{html}");
	assert!(!html.contains("<img"), "{html}");
	assert!(!html.contains("\" onmouseover"), "{html}");
	assert!(html.contains(">1 repository<"), "{html}");
}

#[rstest]
#[case([0, 0, 0, 0], &["Nothing waiting on you"])]
#[case([2, 1, 1, 2], &["2 need triage", "1 open for votes", "1 waiting on reporter", "2 planned or in progress"])]
#[case([1, 0, 2, 0], &["1 needs triage", "2 waiting on reporters"])]
fn a_summary_leads_with_the_maintainers_turn(
	#[case] counts: [usize; 4],
	#[case] expected: &[&str],
) {
	let [
		needs_triage,
		open_for_votes,
		waiting_on_reporter,
		planned_or_in_progress,
	] = counts;
	let counts = FeedbackStageCounts {
		needs_triage,
		open_for_votes,
		waiting_on_reporter,
		planned_or_in_progress,
	};

	assert_eq!(waiting_parts(counts), expected);
}
