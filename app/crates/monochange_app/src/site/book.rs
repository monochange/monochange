//! `/book`: the documentation, inside the site's own shell.
//!
//! The page script opens the chapter drawer and the search dialog, runs the
//! search, and copies code blocks. It finds them by the class names and ids
//! written here.

use axum::http::StatusCode;
use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::RawHtml;
use leptoskit_web::html;
use monochange_projects::site::Page;
use monochange_projects::site::icons::svg;
use monochange_projects::site::status::status_page;
use monochange_shared::BookChapter;
use monochange_shared::BookHeading;
use monochange_shared::ChapterLink;

use super::link;

const QUICK_JUMPS: [(&str, &str); 7] = [
	("Start here", "/book/guide/00-start-here"),
	("Workspace setup", "/book/guide/02-setup"),
	("Configuration", "/book/guide/04-configuration"),
	("Ecosystems", "/book/guide/ecosystems"),
	("AI assistant & MCP", "/book/guide/09-assistant-setup"),
	("CI gatekeeper", "/book/guide/17-ci-gatekeeper"),
	("Frozen release cuts", "/book/guide/16-frozen-release-cuts"),
];

const CHEVRON: &str = r#"<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="m9 6 6 6-6 6"></path></svg>"#;
const SEARCH: &str = r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"></circle><path d="m20 20-3.5-3.5"></path></svg>"#;

/// The page for the chapter at `slug`, or an error page for a chapter that
/// doesn't exist.
#[must_use]
pub fn page(slug: &str) -> Page {
	let (book, index) = match (crate::book::compiled_book(), crate::book::compiled_index()) {
		(Ok(book), Ok(index)) => (book, index),
		(Err(error), _) | (_, Err(error)) => {
			tracing::error!(%error, "the book could not be read");

			return status_page(
				StatusCode::INTERNAL_SERVER_ERROR,
				Some("The docs are unavailable right now. Please try again."),
			);
		}
	};

	match book.chapter(slug) {
		Some(chapter) => chapter_page(chapter, &index.navigation),
		None => status_page(StatusCode::NOT_FOUND, Some("Chapter not found")),
	}
}

fn chapter_page(chapter: &BookChapter, navigation: &[ChapterLink]) -> Page {
	let toc = outline(&chapter.headings);
	let layout = html::div()
		.class("book-layout")
		.child(mobile_bar(chapter))
		.child(html::div().class("book-backdrop"))
		.child(sidebar(chapter, navigation))
		.child(article(chapter, &toc))
		.child_opt((!toc.is_empty()).then(|| side_outline(&toc)));
	let content = html::div()
		.class("book-shell")
		.child(layout)
		.child(search_dialog());

	Page::new(format!("{} — monochange docs", chapter.title), content)
		.describe(chapter_description(&chapter.html))
}

fn mobile_bar(chapter: &BookChapter) -> HtmlElement {
	let menu = html::button()
		.attr("type", "button")
		.class("book-menu-button")
		.attr("aria-expanded", "false")
		.attr("aria-controls", "book-sidebar")
		.child(svg(
			r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h10"></path></svg>"#,
		))
		.child(html::span().text("Menu"));

	html::div()
		.class("book-mobilebar")
		.child(menu)
		.child(
			html::p()
				.class("book-mobilebar-crumb")
				.child(html::span().text(&chapter.section))
				.child(svg(CHEVRON))
				.child(html::span().class("is-current").text(&chapter.title)),
		)
		.child(
			html::button()
				.attr("type", "button")
				.class("book-mobilebar-search")
				.attr("aria-label", "Search the docs")
				.child(svg(SEARCH)),
		)
}

fn sidebar(chapter: &BookChapter, navigation: &[ChapterLink]) -> HtmlElement {
	let search = html::button()
		.attr("type", "button")
		.class("book-search-trigger")
		.child(svg(SEARCH))
		.child(html::span().text("Search the docs"))
		.child(
			html::kbd()
				.class("book-search-kbd")
				.child(html::span().class("book-kbd-mac").text("⌘"))
				.child(html::span().class("book-kbd-other").text("Ctrl "))
				.text("K"),
		);

	html::aside()
		.id("book-sidebar")
		.class("book-sidebar")
		.child(html::div().class("book-sidebar-top").child(search))
		.child(
			html::nav()
				.class("book-nav")
				.attr("aria-label", "Book chapters")
				.children(
					navigation
						.chunk_by(|left, right| left.section == right.section)
						.map(|links| section(links, &chapter.href)),
				),
		)
		.child(
			html::a()
				.class("book-home")
				.attr("href", "/")
				.child(svg(
					r#"<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M19 12H5m6-6-6 6 6 6"></path></svg>"#,
				))
				.text("Back to monochange.dev"),
		)
}

/// One section of the table of contents. `links` are its chapters in reading
/// order, each followed by the chapters nested under it.
fn section(links: &[ChapterLink], current: &str) -> HtmlElement {
	let name = links.first().map_or("", |link| link.section.as_str());
	let heading_id = (name != "Overview")
		.then(|| format!("book-nav-{}", name.to_ascii_lowercase().replace(' ', "-")));
	let heading = heading_id
		.as_ref()
		.map(|id| html::p().class("book-nav-heading").id(id).text(name));

	html::div()
		.class("book-nav-group")
		.child_opt(heading)
		.child(
			html::ul().attr_opt("aria-labelledby", heading_id).children(
				links
					.chunk_by(|_, next| next.depth > 0)
					.map(|branch| nav_branch(branch, current)),
			),
		)
}

/// A chapter, and the chapters nested under it in a disclosure that starts
/// open when it holds the current page.
fn nav_branch(branch: &[ChapterLink], current: &str) -> HtmlElement {
	let nav_link = |chapter: &ChapterLink| {
		link(&chapter.href, "book-nav-link", &chapter.title)
			.attr("data-depth", chapter.depth.to_string())
			.attr_opt("aria-current", (chapter.href == current).then_some("page"))
	};
	let Some((chapter, children)) = branch.split_first() else {
		return html::li();
	};

	if children.is_empty() {
		return html::li().child(nav_link(chapter));
	}

	let summary = html::summary()
		.class("book-nav-branch-head")
		.child(nav_link(chapter))
		.child(
			html::span()
				.class("book-nav-caret")
				.attr("aria-hidden", "true")
				.child(svg(CHEVRON)),
		);

	html::li().child(
		html::details()
			.class("book-nav-branch")
			.bool_attr("open", branch.iter().any(|link| link.href == current))
			.child(summary)
			.child(
				html::ul().class("book-nav-children").children(
					children
						.iter()
						.map(|child| html::li().child(nav_link(child))),
				),
			),
	)
}

fn article(chapter: &BookChapter, toc: &[&BookHeading]) -> HtmlElement {
	let separator = || html::span().attr("aria-hidden", "true").text("/");
	let section = (chapter.section != "Overview").then(|| {
		HtmlNode::fragment([
			html::span().text(&chapter.section).into(),
			separator().into(),
		])
	});
	let breadcrumbs = html::nav()
		.class("book-breadcrumbs")
		.attr("aria-label", "Breadcrumb")
		.child(link("/book", "", "Docs"))
		.child(separator())
		.child_opt(section)
		.child(
			html::span()
				.attr("aria-current", "page")
				.text(&chapter.title),
		);
	let source = format!(
		"https://github.com/monochange/monochange/blob/main/docs/src/{}",
		chapter.source
	);
	let edit = html::a()
		.class("book-edit")
		.attr("href", source)
		.child(svg(
			r#"<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"></path><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"></path></svg>"#,
		))
		.text("Edit this chapter on GitHub");

	html::article()
		.class("book-article")
		.child(breadcrumbs)
		.child_opt((!toc.is_empty()).then(|| mobile_outline(toc)))
		// The build renders and sanitizes every chapter.
		.child(
			html::div()
				.class("book-prose")
				.raw_html(RawHtml::trusted(&chapter.html)),
		)
		.child(
			html::p()
				.id("book-copy-status")
				.class("sr-only")
				.attr("role", "status"),
		)
		.child(html::footer().class("book-article-footer").child(edit))
		.child(pagination(chapter))
}

fn pagination(chapter: &BookChapter) -> HtmlElement {
	let card = |target: &ChapterLink, rel: &str, class: &str, label: &str| {
		link(&target.href, "book-page-card", "")
			.class(class)
			.attr("rel", rel)
			.child(html::span().class("book-page-card-label").text(label))
			.child(
				html::span()
					.class("book-page-card-title")
					.text(&target.title),
			)
	};

	html::nav()
		.class("book-pagination")
		.attr("aria-label", "Adjacent chapters")
		.child_opt(
			chapter
				.previous
				.as_ref()
				.map(|target| card(target, "prev", "is-previous", "← Previous")),
		)
		.child_opt(
			chapter
				.next
				.as_ref()
				.map(|target| card(target, "next", "is-next", "Next →")),
		)
}

/// The second- and third-level headings shown in "On this page".
fn outline(headings: &[BookHeading]) -> Vec<&BookHeading> {
	headings
		.iter()
		.filter(|heading| (2..=3).contains(&heading.level))
		.collect()
}

fn outline_links(toc: &[&BookHeading]) -> HtmlElement {
	html::ul().children(toc.iter().map(|heading| {
		html::li().child(
			link(&format!("#{}", heading.id), "", &heading.text)
				.attr("data-level", heading.level.to_string()),
		)
	}))
}

fn mobile_outline(toc: &[&BookHeading]) -> HtmlElement {
	html::details()
		.class("book-mobile-toc")
		.child(
			html::summary()
				.child(html::span().text("On this page"))
				.child(svg(CHEVRON)),
		)
		.child(outline_links(toc))
}

fn side_outline(toc: &[&BookHeading]) -> HtmlElement {
	html::aside().class("book-toc").child(
		html::nav()
			.attr("aria-labelledby", "book-toc-title")
			.child(
				html::p()
					.id("book-toc-title")
					.class("book-toc-title")
					.text("On this page"),
			)
			.child(outline_links(toc)),
	)
}

/// The search dialog, closed and empty until the page script opens it.
fn search_dialog() -> HtmlElement {
	let input = html::input()
		.attr("type", "search")
		.attr("placeholder", "Search the docs")
		.attr("aria-label", "Search the docs")
		.attr("autocomplete", "off")
		.attr("spellcheck", "false")
		.attr("role", "combobox")
		.attr("aria-expanded", "false")
		.attr("aria-controls", "book-search-results")
		.attr("aria-autocomplete", "list");
	let clear = html::button()
		.attr("type", "button")
		.class("book-search-clear")
		.attr("aria-label", "Clear search")
		.bool_attr("hidden", true)
		.text("×");
	let close = html::button()
		.attr("type", "button")
		.class("book-search-close")
		.child(html::kbd().text("Esc"))
		.child(html::span().class("sr-only").text("Close search"));
	let field = html::div()
		.class("book-search-field")
		.child(svg(SEARCH))
		.child(input)
		.child(clear)
		.child(close);
	let hint = |keys: &[&str], text: &str| {
		html::span()
			.children(keys.iter().map(|key| html::kbd().text(*key)))
			.text(text)
	};
	let dialog = html::div()
		.class("book-search-dialog")
		.attr("role", "dialog")
		.attr("aria-modal", "true")
		.attr("aria-label", "Search the docs")
		.child(field)
		.child(
			html::div()
				.class("book-search-body")
				.child(popular_chapters())
				.child(
					html::ul()
						.id("book-search-results")
						.class("book-search-results")
						.attr("role", "listbox")
						.attr("aria-label", "Search results"),
				),
		)
		.child(
			html::div()
				.class("book-search-footer")
				.attr("aria-hidden", "true")
				.child(hint(&["↑", "↓"], " to navigate"))
				.child(hint(&["↵"], " to open"))
				.child(hint(&["Esc"], " to close")),
		);

	html::div()
		.class("book-search")
		.bool_attr("hidden", true)
		.child(html::div().class("book-search-backdrop"))
		.child(dialog)
}

/// What the dialog shows before anything is typed.
fn popular_chapters() -> HtmlElement {
	let jumps = QUICK_JUMPS.map(|(title, href)| {
		html::li().child(
			link(href, "book-search-hit", "")
				.child(html::span().class("book-search-hit-title").text(title))
				.child(html::span().class("book-search-hit-snippet").text("Guide")),
		)
	});

	html::div()
		.class("book-search-idle")
		.child(
			html::p()
				.class("book-search-empty")
				.text("Search every chapter: commands, configuration keys, and guides."),
		)
		.child(
			html::p()
				.class("book-search-quick-title")
				.text("Popular chapters"),
		)
		.child(html::ul().class("book-search-quick").children(jumps))
}

/// The description a shared chapter link shows: the first paragraph that
/// stands on its own, as plain text cut at a word near 155 characters. A
/// paragraph that only introduces a list or example (ending in a colon)
/// keeps its earlier sentences, or is skipped when it has none.
fn chapter_description(html: &str) -> String {
	const FALLBACK: &str = "The monochange docs: plan releases across Cargo, npm, Dart, Python, Go, and more, from changesets to published packages.";
	const LIMIT: usize = 155;
	// Only the chapter's introduction describes the whole chapter.
	let introduction = html.split("<h2").next().unwrap_or(html);
	let text = introduction.split("<p>").skip(1).find_map(|rest| {
		let paragraph = rest.split("</p>").next().unwrap_or(rest);
		standalone_text(&plain_text(paragraph))
	});
	let Some(text) = text else {
		return FALLBACK.to_owned();
	};
	if text.chars().count() <= LIMIT {
		return text;
	}
	let cut: String = text.chars().take(LIMIT).collect();
	let mut cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
	// Never end inside a parenthesis the reader can't see closed.
	if cut.matches('(').count() > cut.matches(')').count() {
		cut = cut.rsplit_once(" (").map_or(cut, |(head, _)| head);
	}
	format!("{}…", cut.trim_end_matches([',', ';', ':', '.']))
}

/// `html` without tags, entities decoded and whitespace collapsed.
fn plain_text(html: &str) -> String {
	let mut text = String::with_capacity(html.len());
	let mut in_tag = false;
	for character in html.chars() {
		match character {
			'<' => in_tag = true,
			'>' => in_tag = false,
			_ if !in_tag => text.push(character),
			_ => {}
		}
	}
	let text = text
		.replace("&amp;", "&")
		.replace("&quot;", "\"")
		.replace("&#39;", "'")
		.replace("&lt;", "<")
		.replace("&gt;", ">");
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of a paragraph that reads on its own, or `None` for a lead-in
/// or a fragment too short to describe a page.
fn standalone_text(text: &str) -> Option<String> {
	// A lead-in into a list reads as a sentence once it ends in a full stop;
	// with earlier sentences, those stand on their own instead.
	let text = if let Some(lead) = text.strip_suffix(':') {
		match lead.rsplit_once(". ") {
			Some((head, _)) => format!("{head}."),
			None => format!("{lead}."),
		}
	} else {
		text.to_owned()
	};
	(text.split_whitespace().count() >= 4).then_some(text)
}

#[cfg(test)]
#[path = "__tests__/book_tests.rs"]
mod tests;
