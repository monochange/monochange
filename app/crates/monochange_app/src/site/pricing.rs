//! `/pricing`: monochange is free, and the page says so plainly.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_projects::site::Page;
use monochange_projects::site::icons;

use super::link;
use crate::links::BOOK_URL;
use crate::links::SOURCE_URL;

const INCLUDED: [(&str, &str); 4] = [
	(
		"Every package ecosystem",
		"Cargo, npm, Dart, Python, and Go, plus Swift, CocoaPods, Gradle, and GitHub Actions.",
	),
	(
		"Agent-ready CLI & MCP",
		"Built-in MCP server and offline skill modules so coding agents work accurately.",
	),
	(
		"Release automation",
		"Release PRs, frozen release cuts, multi-stream changelogs, and trusted publishing.",
	),
	(
		"Workspace & feedback",
		"GitHub org workspaces, release previews, and a contributor feedback portal.",
	),
];

/// The pricing page.
#[must_use]
pub fn page() -> Page {
	Page::new(
		"It's free — monochange",
		HtmlNode::fragment([offer().into(), details().into()]),
	)
	.describe("monochange is free and open source. No tiers, no seats, no checkout.")
}

fn offer() -> HtmlElement {
	let copy = html::div()
		.child(
			html::h1()
				.text("Hey,")
				.child(html::br())
				.text("this is free."),
		)
		.child(html::p().text(
			"Use monochange for your release planning. No paid plan to choose. No checkout to get through.",
		))
		.child(
			html::div()
				.class("actions")
				.child(
					link("/install", "button button-light", "Install the CLI ")
						.child(icons::arrow()),
				)
				.child(link(BOOK_URL, "button button-outline", "Read the docs")),
		);

	html::section().class("free-section").child(
		html::div()
			.class("site-width free-layout")
			.child(copy)
			.child(icons::logo(256, "free-mark")),
	)
}

fn details() -> HtmlElement {
	html::section()
		.class("site-width free-details")
		.child(html::h2().text("Everything is included."))
		.child(html::p().text("Read the code, report an issue, or contribute an improvement. The CLI, MCP server, agent skill, and web application live in the same open-source repository."))
		.child(
			html::ul()
				.class("free-included")
				.children(INCLUDED.map(|(title, copy)| {
					html::li()
						.child(html::strong().text(title))
						.child(html::span().text(copy))
				})),
		)
		.child(link(SOURCE_URL, "text-link", "Visit monochange on GitHub").child(icons::arrow()))
}
