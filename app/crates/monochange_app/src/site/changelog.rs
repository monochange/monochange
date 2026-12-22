//! `/changelog`: the website's own release history, from its generated notes.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::RawHtml;
use leptoskit_web::html;
use monochange_projects::site::Page;
use monochange_projects::site::icons;
use monochange_shared::WebsiteEntry;
use monochange_shared::WebsiteRelease;

use super::link;

/// How many of the newest releases show every entry's details.
const OPEN_RELEASES: usize = 2;

/// The changelog page for `releases`, newest first. The error is the message a
/// visitor sees when the notes can't be read.
#[must_use]
pub fn page(releases: Result<&[WebsiteRelease], &str>) -> Page {
	let content = HtmlNode::fragment([
		intro(releases.ok()).into(),
		html::section()
			.class("site-width release-layout")
			.attr("aria-label", "Website release history")
			.child(
				html::div()
					.class("release-history")
					.children(history(releases)),
			)
			.child(example(releases.ok()))
			.into(),
	]);

	Page::new("What's new — monochange", content).describe(
		"What's new on monochange.dev, version by version. The CLI has its own release notes.",
	)
}

fn intro(releases: Option<&[WebsiteRelease]>) -> HtmlElement {
	html::section()
		.class("site-width release-intro")
		.child(
			html::p()
				.class("eyebrow")
				.text("The website, version by version"),
		)
		.child(html::h1().text("What's new."))
		.child(
			html::p()
				.text("Updates that make monochange.dev better for you. The CLI has its own ")
				.child(link(
					"https://github.com/monochange/monochange/releases",
					"release-intro-link",
					"release notes",
				))
				.text("."),
		)
		.child_opt(releases.map(|releases| {
			html::nav()
				.class("release-index release-index-inline")
				.id("versions")
				.attr("aria-label", "Versions")
				.child(version_links(releases))
		}))
}

fn example(releases: Option<&[WebsiteRelease]>) -> HtmlElement {
	html::aside()
		.class("release-example")
		.child(icons::logo(64, ""))
		.child(html::h2().text("Your notes. Your layout."))
		.child(html::p().text("This page uses monochange's generated JSON. Use the same release notes in your own website, app, or update feed."))
		.child(link(
			"/book/guide/website-release-notes",
			"text-link",
			"Build your own changelog",
		))
		.child_opt(releases.map(|releases| {
			html::nav()
				.class("release-index")
				.attr("aria-label", "All versions")
				.child(html::h3().text("Versions"))
				.child(version_links(releases))
		}))
}

/// Links to each release on the page: a chip row on narrow screens, a list in
/// the side card on wide ones.
fn version_links(releases: &[WebsiteRelease]) -> HtmlElement {
	html::ul().children(releases.iter().map(|release| {
		html::li().child(link(
			&format!("#v{}", release.version),
			"",
			&format!("v{}", release.version),
		))
	}))
}

fn history(releases: Result<&[WebsiteRelease], &str>) -> Vec<HtmlElement> {
	match releases {
		Err(message) => vec![html::p().attr("role", "alert").text(message)],
		Ok([]) => {
			vec![
				html::div()
					.class("release-empty")
					.child(html::h2().text("Our first versioned release is on its way."))
					.child(
						html::p()
							.text("This page fills with published website updates as they ship."),
					),
			]
		}
		// The newest releases read in full; older ones list their changes,
		// each opening to its details.
		Ok(releases) => {
			releases
				.iter()
				.enumerate()
				.map(|(index, release)| release_card(release, index >= OPEN_RELEASES))
				.collect()
		}
	}
}

fn release_card(release: &WebsiteRelease, collapsed: bool) -> HtmlElement {
	let version = &release.version;
	let heading = html::div()
		.class("release-heading")
		.child(html::p().class("eyebrow").text("Website release"))
		.child(html::h2().text(format!("v{version}")))
		.child(
			link(
				&format!("/releases/{version}.json"),
				"text-link",
				"View JSON",
			)
			.child(
				html::span()
					.class("sr-only")
					.text(format!(" for v{version}")),
			),
		);

	html::article()
		.class("release-card")
		.id(format!("v{version}"))
		.child(heading)
		.children(release.summary.iter().map(|text| html::p().text(text)))
		.children(release.sections.iter().map(|section| {
			html::section()
				.class("release-section")
				.child(html::h3().text(&section.title))
				.child(
					html::ul().children(
						section
							.entries
							.iter()
							.map(|entry| html::li().children(release_entry(entry, collapsed))),
					),
				)
		}))
		.child(
			link("#versions", "release-top", "Back to versions").child(
				html::span()
					.class("sr-only")
					.text(format!(" from v{version}")),
			),
		)
}

fn release_entry(entry: &WebsiteEntry, collapsed: bool) -> [HtmlElement; 2] {
	// The release loader sanitizes this HTML before anything renders it.
	let details = html::div()
		.class("release-details")
		.raw_html(RawHtml::trusted(&entry.details_html));

	if !collapsed {
		return [html::h4().text(&entry.summary), details];
	}

	// Headings inside a summary are flattened by some screen readers, so the
	// heading sits just before the disclosure.
	[
		html::h4().class("sr-only").text(&entry.summary),
		html::details()
			.class("release-entry-more")
			.child(
				html::summary()
					.child(
						html::span()
							.class("release-entry-title")
							.text(&entry.summary),
					)
					.child(icons::svg(
						r#"<svg class="chevron" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"></path></svg>"#,
					)),
			)
			.child(details),
	]
}

#[cfg(test)]
#[path = "__tests__/changelog_tests.rs"]
mod tests;
