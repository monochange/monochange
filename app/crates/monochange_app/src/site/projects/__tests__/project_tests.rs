//! A project's page, and the forms that change or delete it.

#![allow(clippy::disallowed_methods)]

use monochange_app_api::sessions::Principal;

use super::*;
use crate::site::projects::tests::summary;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::open;
use crate::site::tests::project_state;
use crate::site::tests::submit;
use crate::site::tests::submit_from;

const PROJECT: &str = "/projects/alice/projects/pocketbook";

fn details(repositories: &[(&str, Option<bool>)], available: &[&str]) -> ProjectDetails {
	ProjectDetails {
		organization: "acme".to_owned(),
		personal: false,
		project: summary("invoices", 1),
		repositories: repositories
			.iter()
			.map(|(full_name, private)| {
				ProjectRepositoryView {
					full_name: (*full_name).to_owned(),
					private: *private,
				}
			})
			.collect(),
		available: available
			.iter()
			.map(|full_name| {
				RepoInfo {
					id: 1,
					github_full_name: (*full_name).to_owned(),
					github_private: true,
					plan_tier: "free".to_owned(),
					installation_login: "acme".to_owned(),
					installation_suspended: false,
				}
			})
			.collect(),
	}
}

#[test]
fn the_edit_form_keeps_the_projects_selection() {
	let details = details(&[("Acme/Web", Some(true))], &["acme/api", "acme/web"]);
	let html = edit(&details, &Answer::Nothing).to_html_string();

	assert!(html.contains("value=\"acme/web\" checked"), "{html}");
	assert!(!html.contains("value=\"acme/api\" checked"), "{html}");
	assert!(html.contains("value=\"INVOICES\""), "{html}");
}

#[test]
fn repositories_say_whether_they_are_still_connected() {
	let details = details(
		&[
			("acme/api", Some(true)),
			("acme/web", Some(false)),
			("acme/gone", None),
		],
		&[],
	);
	let html = repositories(&details.repositories).to_html_string();

	assert!(html.contains("3 in this project"), "{html}");
	assert!(
		html.contains("href=\"https://github.com/acme/api\""),
		"{html}"
	);
	for state in ["Private", "Public", "Disconnected"] {
		assert!(
			html.contains(&format!("<span class=\"chip\">{state}</span>")),
			"{html}"
		);
	}
	assert!(
		html.contains("Disconnected repositories stay in the project"),
		"{html}"
	);
}

#[test]
fn a_project_without_repositories_says_where_to_add_them() {
	let html = repositories(&[]).to_html_string();

	assert!(
		html.contains("No repositories in this project yet."),
		"{html}"
	);
	assert!(!html.contains("repository-list"), "{html}");
	assert!(!html.contains("Disconnected"), "{html}");
}

#[tokio::test]
async fn a_project_links_to_its_feedback() {
	let state = project_state(None).await;
	let page = open(&state, PROJECT, browser(1)).await;

	assert_eq!(page.status, StatusCode::OK);
	for expected in [
		"<title>Pocketbook — monochange</title>",
		"<h1>Pocketbook</h1><p>Invoicing</p>",
		"href=\"/projects/alice/projects/pocketbook/feedback\" class=\"button button-brand\"",
		"href=\"/p/alice/pocketbook\"",
		"2 in this project",
		"monochange preview --diff",
	] {
		assert!(
			page.html.contains(expected),
			"missing {expected}: {}",
			page.html
		);
	}
	assert!(!page.html.contains("Changes saved."), "{}", page.html);
}

#[tokio::test]
async fn saving_changes_follows_the_projects_new_address() {
	let state = project_state(None).await;
	let saved = submit(
		&state,
		PROJECT,
		&[
			("name", "Invoices"),
			("description", ""),
			("repositories", "alice/two"),
			("unknown", "ignored"),
		],
		browser(1),
	)
	.await;
	assert_eq!(saved.status, StatusCode::SEE_OTHER);

	let page = open(&state, saved.location(), browser(1)).await;
	assert_eq!(page.status, StatusCode::OK, "{}", saved.location());
	assert!(page.html.contains("Changes saved."), "{}", page.html);
	assert!(page.html.contains("<h1>Invoices</h1>"), "{}", page.html);
	assert!(page.html.contains("1 in this project"), "{}", page.html);

	let address = saved.location().split('?').next().unwrap().to_owned();
	let refused = submit(
		&state,
		&address,
		&[("name", ""), ("description", "Kept")],
		browser(1),
	)
	.await;
	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		refused.html.contains(">Kept</textarea>"),
		"{}",
		refused.html
	);
	assert!(
		refused.html.contains("class=\"form-error\""),
		"{}",
		refused.html
	);
	assert!(!refused.html.contains("Changes saved."));
}

#[tokio::test]
async fn deleting_a_project_returns_to_its_organization() {
	let state = project_state(None).await;
	let path = format!("{PROJECT}/delete");

	let deleted = submit(&state, &path, &[], browser(1)).await;
	assert_eq!(deleted.status, StatusCode::SEE_OTHER);
	assert_eq!(deleted.location(), "/projects/alice");

	let page = open(&state, PROJECT, browser(1)).await;
	assert_eq!(page.status, StatusCode::NOT_FOUND);
	assert!(page.html.contains("Project not found"), "{}", page.html);

	// It's gone, so a second click finds nothing to delete.
	let again = submit(&state, &path, &[], browser(1)).await;
	assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_project_that_was_not_deleted_says_why() {
	let state = project_state(None).await;
	state
		.db
		.run_script(
			"CREATE TRIGGER keep_projects BEFORE DELETE ON projects
			 BEGIN SELECT RAISE(ABORT, 'kept for the test'); END",
		)
		.await
		.unwrap();
	let refused = submit(&state, &format!("{PROJECT}/delete"), &[], browser(1)).await;

	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	let form = refused.part("id=\"delete-project\"", "</details>");
	assert!(form.contains(" open"), "{form}");
	assert!(form.contains("class=\"form-error\""), "{form}");
	assert!(!refused.html.contains("kept for the test"));
}

#[tokio::test]
async fn only_a_maintainer_on_the_site_can_change_a_project() {
	let state = project_state(None).await;
	let fields = [("name", "Taken over")];

	for path in [PROJECT.to_owned(), format!("{PROJECT}/delete")] {
		let signed_out = submit(&state, &path, &fields, Principal::Anonymous).await;
		assert_eq!(signed_out.status, StatusCode::SEE_OTHER, "{path}");
		assert_eq!(
			signed_out.location(),
			"/login?next=%2Fprojects%2Falice%2Fprojects%2Fpocketbook"
		);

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

	let page = open(&state, PROJECT, browser(1)).await;
	assert!(page.html.contains("<h1>Pocketbook</h1>"), "{}", page.html);
}

#[tokio::test]
async fn an_unreadable_project_asks_to_reload() {
	let state = project_state(None).await;
	break_table(&state, "projects").await;
	let page = open(&state, PROJECT, browser(1)).await;

	assert_eq!(page.status, StatusCode::SERVICE_UNAVAILABLE);
	assert!(
		page.html.contains("This project couldn't be loaded"),
		"{}",
		page.html
	);
}
