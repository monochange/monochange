use super::super::Account;
use super::super::tests::visit;
use super::*;

#[test]
fn the_footer_links_the_site_and_its_release() {
	let html = footer(&visit("/install", Account::SignedOut), "1.2.3").to_html_string();

	assert!(html.contains("aria-label=\"Footer navigation\""), "{html}");
	assert!(html.contains(">Website v1.2.3</a>"), "{html}");
	assert!(html.contains("Release planning for monorepos."), "{html}");
	assert!(html.contains("/icons/github.svg"), "{html}");
}

#[test]
fn a_portal_ends_with_one_credit() {
	let html = footer(&visit("/p/acme/web", Account::SignedOut), "1.2.3").to_html_string();

	assert!(html.contains("Feedback powered by <a href=\"/\""), "{html}");
	assert!(!html.contains("Website v"), "{html}");
}
