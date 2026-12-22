use super::super::tests::document;
use super::*;

#[test]
fn the_page_links_to_the_shipped_github_app_chapter() {
	let chapter = crate::book::compiled_book()
		.ok()
		.and_then(|book| book.chapter("guide/github-app"));
	let html = document(page(), "/install");

	assert!(chapter.is_some_and(|chapter| {
		html.contains(&format!(
			"<a href=\"{}\" class=\"text-link\">Read the GitHub App setup guide<svg",
			chapter.href
		))
	}));
	assert!(
		html.contains("<code>npm install -g @monochange/cli\nmonochange --help</code>"),
		"{html}"
	);
}
