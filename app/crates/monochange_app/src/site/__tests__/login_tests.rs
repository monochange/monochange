use super::super::tests::document;
use super::*;

#[test]
fn the_page_addresses_portal_visitors_and_workspace_owners_differently() {
	let workspace = document(page(Some("https://github.test/a?b=1&c=2"), false), "/login");
	assert!(workspace.contains("Your workspace,<br>all together."));
	assert!(workspace.contains("Just looking for the CLI? Read the docs."));
	assert!(
		workspace.contains(
			"<a href=\"https://github.test/a?b=1&amp;c=2\" class=\"button button-brand\">"
		)
	);

	let portal = document(page(Some("https://github.test"), true), "/login");
	assert!(portal.contains("Your voice,<br>counted once."));
	assert!(!portal.contains("Just looking for the CLI?"));
}

#[test]
fn an_unavailable_sign_in_replaces_the_button() {
	let html = document(page(None, false), "/login");
	assert!(html.contains("class=\"login-error\" role=\"alert\""));
	assert!(!html.contains("Continue with GitHub"));
}
