//! The footer every server-rendered page ends with.

use leptoskit_web::HtmlElement;
use leptoskit_web::html;

use super::Visit;
use super::icons;

/// Source repository and contribution guide.
pub const SOURCE_URL: &str = "https://github.com/monochange/monochange";

/// Site destinations in footer order.
const LINKS: [(&str, &str); 4] = [
	("/install", "Install"),
	("/book", "Docs"),
	("/changelog", "Changelog"),
	("/pricing", "Pricing"),
];

const LINK: &str = "hover:text-brand-600 dark:hover:text-brand-400";
const INLINE_LINK: &str = "footer-link underline";

/// The site's footer. A project's public portal belongs to that project, so it
/// ends with one quiet credit instead.
#[must_use]
pub fn footer(visit: &Visit, website_version: &str) -> HtmlElement {
	if visit.is_portal() {
		return portal_footer();
	}

	html::footer().class("border-t border-rule py-12").child(
		html::div()
			.class("mx-auto grid w-[min(80rem,calc(100%-6rem))] grid-cols-[1fr_auto_1fr] items-start gap-12 max-[1050px]:w-[calc(100%-4rem)] max-[760px]:w-[calc(100%-2.5rem)] max-[760px]:grid-cols-1 max-[760px]:gap-8")
			.child(
				html::div()
					.child(brand())
					.child(
						html::p()
							.class("mt-2.5 text-[0.95rem] text-mute")
							.text("Release planning for monorepos."),
					),
			)
			.child(navigation())
			.child(credits(website_version)),
	)
}

fn portal_footer() -> HtmlElement {
	html::footer()
		.class("portal-footer border-t border-rule py-8")
		.child(
			html::p()
				.class("mx-auto w-[min(80rem,calc(100%-6rem))] text-[0.9rem] text-mute max-[1050px]:w-[calc(100%-4rem)] max-[760px]:w-[calc(100%-2.5rem)]")
				.text("Feedback powered by ")
				.child(
					html::a()
						.attr("href", "/")
						.class("footer-link font-bold underline")
						.text("monochange"),
				),
		)
}

fn brand() -> HtmlElement {
	html::a()
		.attr("href", "/")
		.attr("aria-label", "monochange home")
		.class("inline-flex items-center gap-3 text-2xl font-bold tracking-[-0.035em] no-underline")
		.child(icons::logo(36, "shrink-0"))
		.child(
			html::span()
				.class("brand-wordmark w-[154px]")
				.attr("aria-hidden", "true"),
		)
}

fn navigation() -> HtmlElement {
	html::nav()
		.attr("aria-label", "Footer navigation")
		.class("grid grid-cols-2 gap-x-8")
		.children(LINKS.map(|(href, label)| html::a().attr("href", href).class(LINK).text(label)))
		.child(
			html::a()
				.attr("href", SOURCE_URL)
				.class("inline-flex items-center gap-2.5")
				.class(LINK)
				.child(icons::brand("github"))
				.text("GitHub"),
		)
}

fn credits(website_version: &str) -> HtmlElement {
	html::p()
		.class("text-right text-mute max-[760px]:text-left")
		.text("Free and open source.")
		.child(html::br())
		.text("Made by ")
		.child(
			html::a()
				.attr("href", "https://github.com/ifiokjr")
				.class(INLINE_LINK)
				.text("Ifiok Jr."),
		)
		.child(html::br())
		.child(
			html::a()
				.attr("href", "/changelog")
				.class(INLINE_LINK)
				.text(format!("Website v{website_version}")),
		)
}

#[cfg(test)]
#[path = "__tests__/footer_tests.rs"]
mod tests;
