use monochange_shared::SessionUser;

use super::super::tests::document;
use super::*;

#[test]
fn the_page_leads_with_a_worked_release_plan() {
	let html = document(page(&Account::SignedOut), "/");

	for text in [
		"Change one package. See every release it touches.",
		"Three commands. One decision.",
		"Your tools stay. The plan is shared.",
		"One sign-in. Every surface.",
		"Hey, this is free.",
		".changeset/quiet-otters.md",
		"2 of 6 packages release · nothing published yet",
	] {
		assert!(html.contains(text), "{text}: {html}");
	}
}

#[test]
fn workspace_links_open_projects_or_sign_in_on_the_way() {
	let signed_out = document(page(&Account::SignedOut), "/");
	assert_eq!(
		signed_out
			.matches("href=\"/login?next=%2Fprojects\"")
			.count(),
		2
	);

	let user = SessionUser {
		github_id: 101,
		github_login: "octo-cat".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
	};
	let signed_in = document(page(&Account::SignedIn(user)), "/");
	assert_eq!(signed_in.matches("href=\"/projects\"").count(), 2);
	assert!(!signed_in.contains("/login?next"));
}

#[test]
fn the_console_keeps_every_status_within_a_narrow_table() {
	let html = plan::console().to_html_string();

	// acme-core is the changed package and acme-cli its only dependent: each
	// shows its status under the package name on narrow screens, and in the
	// status column otherwise.
	assert_eq!(html.matches("mt-1.5 hidden max-[1099px]:block").count(), 2);
	assert_eq!(html.matches("data-plan-desktop-tag").count(), 6);
	assert_eq!(
		html.matches("border border-signal text-signal\">minor</span>")
			.count(),
		2
	);
	assert_eq!(html.matches(">dependency</span>").count(), 2);
}
