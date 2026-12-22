use super::super::tests::user;
use super::super::tests::visit;
use super::*;

fn html(uri: &str, account: Account) -> String {
	header(&visit(uri, account)).to_html_string()
}

#[test]
fn the_home_header_sits_on_the_hero() {
	let home = html("/", Account::SignedOut);
	assert!(home.contains("bg-hero text-mist"), "{home}");
	assert!(home.contains("Skip to content"), "{home}");
	assert!(!home.contains("aria-current=\""), "{home}");

	let install = html("/install", Account::SignedOut);
	assert!(install.contains("border-rule bg-page"), "{install}");
	assert_eq!(
		install
			.matches("<a href=\"/install\" aria-current=\"page\">Install</a>")
			.count(),
		2,
		"{install}"
	);
}

#[test]
fn signing_in_is_offered_where_it_helps() {
	let sign_in = |uri: &str, account: Account| html(uri, account).matches(">Sign in</a>").count();

	assert_eq!(sign_in("/pricing", Account::SignedOut), 2);
	assert_eq!(sign_in("/login", Account::SignedOut), 0);
	// Only the mobile panel, which would otherwise be empty.
	assert_eq!(sign_in("/p/acme/web", Account::SignedOut), 1);
	assert_eq!(
		html("/login", Account::Unverified)
			.matches(">Sign in again</a>")
			.count(),
		2
	);
}

#[test]
fn a_portal_leaves_the_site_sections_out() {
	let portal = html("/p/acme/web", Account::SignedOut);
	assert!(!portal.contains("href=\"/pricing\""), "{portal}");
	assert!(html("/projects", Account::SignedOut).contains("href=\"/pricing\""));
}

#[test]
fn the_account_menu_works_without_a_script() {
	let html = html("/projects/acme", Account::SignedIn(user(None)));

	assert!(html.contains("<details class=\"group relative"), "{html}");
	assert!(
		html.contains("<span class=\"sr-only\">Account menu, </span>Signed in as</span>"),
		"{html}"
	);
	assert!(html.contains(">Account and devices</a>"), "{html}");
	assert!(
		html.contains("<form action=\"/api/logout\" method=\"post\"><button type=\"submit\""),
		"{html}"
	);
	// Without a GitHub avatar the toggle shows the login's initial.
	assert!(html.contains(">O</span>"), "{html}");
	assert!(
		html.contains("aria-current=\"true\">Projects</a>"),
		"{html}"
	);
}

#[test]
fn the_projects_link_leads_until_the_visitor_is_there() {
	let signed_in = || Account::SignedIn(user(Some("https://avatars.example/octo.png")));

	let home = html("/", signed_in());
	assert!(home.contains(BUTTON_BRAND), "{home}");
	assert!(
		home.contains("<img src=\"https://avatars.example/octo.png\" alt=\"\""),
		"{home}"
	);
	let projects = html("/projects", signed_in());
	assert!(
		projects.contains("aria-current=\"page\">Projects</a>"),
		"{projects}"
	);
	assert!(html("/p/acme/web", signed_in()).contains(BUTTON_CURRENT));
}
