//! The header every server-rendered page starts with: the site's sections in
//! the middle, and one primary action plus one account menu on the right.
//!
//! The account menus are disclosures, so they open and close without a script.
//! The page script adds the theme switch, the mobile panel, and Escape.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_shared::SessionUser;

use super::Account;
use super::Visit;
use super::icons;
use super::icons::svg;
use super::initial;
use crate::server_fns::portal::navigation_sign_in_path;

const SITE: &str = "mx-auto w-[min(80rem,calc(100%-6rem))] max-[1050px]:w-[calc(100%-4rem)] max-[760px]:w-[calc(100%-2.5rem)]";
const BOOK_URL: &str = "/book";
const BUTTON: &str = "inline-flex min-h-12 shrink-0 items-center justify-center whitespace-nowrap rounded-xl px-[1.35rem] py-[0.85rem] font-bold leading-snug no-underline transition-colors";
/// The header's one filled action: sign in, or open your projects.
const BUTTON_BRAND: &str = "bg-brand-700 text-white hover:bg-brand-800";
/// The projects action while the visitor is already in the workspace.
const BUTTON_CURRENT: &str = "bg-brand-100 text-brand-800 hover:bg-brand-200 dark:bg-brand-400/15 dark:text-brand-100 dark:hover:bg-brand-400/25";
/// One row in the account menu. Rows inherit the menu's text colour, so the
/// same hover tint works in the dropdown and on the homepage's mobile panel.
const MENU_ROW: &str = "flex min-h-11 w-full items-center rounded-[10px] px-3 text-left font-bold no-underline transition-colors hover:bg-current/10";
/// The account toggle: an avatar pill on wide screens, a full-width row naming
/// the account in the mobile panel. Only the wide pill draws the outside-click layer.
const ACCOUNT_TOGGLE: &str = "flex min-h-11 cursor-pointer list-none items-center gap-1.5 rounded-full border border-current/25 p-1 pr-2 transition-colors hover:border-brand-500 [&::-webkit-details-marker]:hidden min-[1024px]:group-open:before:fixed min-[1024px]:group-open:before:inset-0 min-[1024px]:group-open:before:cursor-default max-[1023px]:gap-3 max-[1023px]:rounded-[10px] max-[1023px]:border-0 max-[1023px]:px-3 max-[1023px]:py-1.5 max-[1023px]:font-bold max-[1023px]:hover:bg-current/10";
/// Buttons in the mobile panel span its width below the site sections.
const MOBILE_BUTTON: &str = "max-[1023px]:mt-4 max-[1023px]:w-full";

/// The site sections every page links to, in header order.
const SECTIONS: [(&str, &str); 4] = [
	("/install", "Install"),
	(BOOK_URL, "Docs"),
	("/changelog", "Changelog"),
	("/pricing", "Pricing"),
];

/// Account pages that live on the website entry, in menu order.
const ACCOUNT_LINKS: [(&str, &str); 2] = [
	("/dashboard", "Repositories and keys"),
	("/account", "Account and devices"),
];

/// Classes that differ between the homepage, whose header sits on its dark
/// hero, and every other page.
struct Tone {
	header: &'static str,
	control: &'static str,
	sections: &'static str,
	mobile_sections: &'static str,
}

const ON_HERO: Tone = Tone {
	header: "border-transparent bg-hero text-mist",
	control: "hover:bg-mist/10",
	sections: "[&_a]:text-mist [&_a:hover]:text-brand-400 [&_a[aria-current=page]]:text-brand-400",
	mobile_sections: "[&>a[aria-current=page]]:text-brand-400",
};
const ON_PAGE: Tone = Tone {
	header: "border-rule bg-page",
	control: "hover:bg-surface",
	sections: "[&_a:hover]:text-brand-600 [&_a[aria-current=page]]:text-brand-600 dark:[&_a:hover]:text-brand-400 dark:[&_a[aria-current=page]]:text-brand-400",
	mobile_sections: "[&>a[aria-current=page]]:text-brand-700 dark:[&>a[aria-current=page]]:text-brand-400",
};

/// The skip link and the header for `visit`.
#[must_use]
pub fn header(visit: &Visit) -> HtmlNode {
	let tone = if visit.path() == "/" {
		ON_HERO
	} else {
		ON_PAGE
	};
	let skip = html::a()
		.attr("href", "#main-content")
		.class("fixed left-4 top-2 z-[100] -translate-y-[150%] rounded-[10px] bg-surface px-4 py-3 font-bold text-ink focus:translate-y-0")
		.text("Skip to content");
	let navigation = html::nav()
		.attr("aria-label", "Main navigation")
		.class(SITE)
		.class("relative flex min-h-[88px] items-center justify-between gap-8 min-[1024px]:grid min-[1024px]:grid-cols-[1fr_auto_1fr] max-[1023px]:min-h-[76px] max-[1023px]:flex-wrap max-[1023px]:gap-x-4 max-[1023px]:gap-y-0")
		.child(brand())
		.child(
			html::div()
				.class("hidden items-center gap-8 min-[1024px]:flex [&_a]:py-[0.65rem] [&_a]:font-bold [&_a[aria-current=page]]:underline [&_a[aria-current=page]]:decoration-2 [&_a[aria-current=page]]:underline-offset-8")
				.class(tone.sections)
				.children(section_links(visit)),
		)
		.child(
			html::div()
				.class("flex items-center gap-3 justify-self-end max-[1023px]:gap-1")
				.child(theme_switch(&tone))
				.child(
					html::div()
						.class("session-slot hidden items-center gap-3 min-[1024px]:flex")
						.child(session_controls(visit, false)),
				)
				.child(mobile_toggle(&tone)),
		)
		.child(
			html::div()
				.id("mobile-navigation")
				.class("flex w-full flex-col border-t border-current/15 pb-5 pt-3 min-[1024px]:hidden")
				.bool_attr("hidden", true)
				.child(
					html::div()
						.class("flex flex-col gap-0.5 [&>a]:flex [&>a]:min-h-11 [&>a]:items-center [&>a]:rounded-[10px] [&>a]:px-3 [&>a]:font-bold [&>a:hover]:bg-current/10")
						.class(tone.mobile_sections)
						.children(section_links(visit)),
				)
				.child(session_controls(visit, true)),
		);

	HtmlNode::fragment([
		skip.into(),
		html::header()
			.class("sticky top-0 z-40 border-b")
			.class(tone.header)
			.child(navigation)
			.into(),
	])
}

fn brand() -> HtmlElement {
	html::a()
		.attr("href", "/")
		.attr("aria-label", "monochange home")
		.class("inline-flex items-center gap-3 text-2xl font-bold tracking-[-0.035em] no-underline max-[1023px]:gap-2.5 max-[1023px]:text-[1.3rem]")
		.child(icons::logo(36, "shrink-0"))
		.child(
			html::span()
				.class("brand-wordmark w-[154px] max-[1023px]:w-[138px]")
				.attr("aria-hidden", "true"),
		)
}

fn control(tone: &Tone) -> HtmlElement {
	html::button()
		.attr("type", "button")
		.class("grid min-h-11 min-w-11 place-items-center rounded-[10px]")
		.class(tone.control)
}

/// The server can't know the saved theme, so the button starts out as on a
/// light page and the page script corrects it.
fn theme_switch(tone: &Tone) -> HtmlElement {
	control(tone)
		.attr("aria-label", "Use dark theme")
		.child(svg(
			r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" width="20" height="20" aria-hidden="true"><path d="M20.5 14.3A9 9 0 0 1 9.7 3.5 9 9 0 1 0 20.5 14.3Z"></path></svg>"#,
		))
		.child(svg(
			r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" width="20" height="20" aria-hidden="true" class="hidden"><circle cx="12" cy="12" r="4"></circle><path d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5M17.5 17.5L19 19M5 19l1.5-1.5M17.5 6.5L19 5"></path></svg>"#,
		))
}

fn mobile_toggle(tone: &Tone) -> HtmlElement {
	control(tone)
		.class("min-[1024px]:hidden")
		.attr("aria-label", "Toggle navigation menu")
		.attr("aria-expanded", "false")
		.attr("aria-controls", "mobile-navigation")
		.child(svg(
			r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" width="22" height="22" aria-hidden="true"><path d="M4 6h16M4 12h16M4 18h16"></path></svg>"#,
		))
}

/// The site's sections, marking the current one. A project's public portal
/// belongs to that project's users, so its header leaves them out.
fn section_links(visit: &Visit) -> Vec<HtmlElement> {
	if visit.is_portal() {
		return Vec::new();
	}

	SECTIONS
		.iter()
		.map(|(href, label)| {
			html::a()
				.attr("href", *href)
				.attr_opt(
					"aria-current",
					section_is_current(visit.path(), href).then_some("page"),
				)
				.text(*label)
		})
		.collect()
}

/// The end of the header that depends on who is visiting. The wide header and
/// the mobile panel each hold one copy, shown on its own side of the
/// breakpoint.
fn session_controls(visit: &Visit, mobile: bool) -> HtmlNode {
	let sign_in = |label: &str| {
		html::a()
			.attr("href", navigation_sign_in_path(visit.path()))
			.class(BUTTON)
			.class(BUTTON_BRAND)
			.class(MOBILE_BUTTON)
			.text(label)
			.into()
	};

	match &visit.account {
		Account::SignedIn(user) => {
			HtmlNode::fragment([projects_link(visit).into(), account_menu(user).into()])
		}
		Account::Unverified => sign_in("Sign in again"),
		// The sign-in page is already the sign-in action, and a public portal
		// carries its own prompts. The mobile panel keeps the portal's, so it
		// is never empty.
		Account::SignedOut if visit.path() == "/login" || (visit.is_portal() && !mobile) => {
			HtmlNode::fragment([])
		}
		Account::SignedOut => sign_in("Sign in"),
	}
}

/// The workspace link: the header's primary action, tinted as the current page
/// while the visitor is already in the workspace. On a public portal the
/// page's own call to action leads, so the link stays quiet there too.
fn projects_link(visit: &Visit) -> HtmlElement {
	let path = visit.path();
	let state = if in_workspace(path) || visit.is_portal() {
		BUTTON_CURRENT
	} else {
		BUTTON_BRAND
	};
	let current = if path.trim_end_matches('/') == "/projects" {
		Some("page")
	} else {
		path.starts_with("/projects/").then_some("true")
	};

	html::a()
		.attr("href", "/projects")
		.class(BUTTON)
		.class(state)
		.class(MOBILE_BUTTON)
		.class("max-[1023px]:order-last")
		.attr_opt("aria-current", current)
		.text("Projects")
}

/// The signed-in visitor's GitHub avatar, or their initial without one.
fn avatar(user: &SessionUser) -> HtmlElement {
	if let Some(url) = &user.github_avatar_url {
		return html::img()
			.attr("src", url)
			.attr("alt", "")
			.attr("width", "32")
			.attr("height", "32")
			.class("size-8 shrink-0 rounded-full bg-page object-cover");
	}

	html::span()
		.class("grid size-8 shrink-0 place-items-center rounded-full bg-brand-100 font-display text-[0.95rem] font-extrabold text-brand-800 dark:bg-brand-400/20 dark:text-brand-100")
		.attr("aria-hidden", "true")
		.text(initial(&user.github_login))
}

/// The account menu. On wide screens the toggle is an avatar pill and the menu
/// drops down; the open menu draws a transparent layer over the page from its
/// toggle, so a click anywhere outside closes it. In the mobile panel the
/// toggle is a row naming the account, and the menu opens in place.
fn account_menu(user: &SessionUser) -> HtmlElement {
	let login = user.github_login.as_str();
	let toggle = html::summary()
		.class(ACCOUNT_TOGGLE)
		.child(avatar(user))
		.child(
			html::span()
				.class("min-w-0 text-left min-[1024px]:sr-only")
				.child(
					html::span()
						.class("block text-[0.85rem] font-normal opacity-75")
						.child(html::span().class("sr-only").text("Account menu, "))
						.text("Signed in as"),
				)
				.child(html::span().class("block truncate").text(login)),
		)
		.child(svg(
			r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="16" height="16" aria-hidden="true" class="ml-auto shrink-0 transition-transform group-open:rotate-180"><path d="m6 9 6 6 6-6"></path></svg>"#,
		));
	let menu = html::div()
		.class("min-[1024px]:absolute min-[1024px]:right-0 min-[1024px]:top-[calc(100%+0.6rem)] min-[1024px]:z-10 min-[1024px]:w-72 min-[1024px]:rounded-2xl min-[1024px]:border min-[1024px]:border-rule min-[1024px]:bg-surface min-[1024px]:p-2 min-[1024px]:text-ink min-[1024px]:shadow-[0_24px_48px_-20px_rgb(25_21_46/0.35)] max-[1023px]:pl-11")
		.child(
			html::p()
				.class("mb-1 border-b border-rule px-3 pb-3 pt-2 text-[0.85rem] text-mute max-[1023px]:hidden")
				.text("Signed in as ")
				.child(
					html::span()
						.class("block truncate text-base font-bold text-ink")
						.text(login),
				),
		)
		.children(ACCOUNT_LINKS.map(|(href, label)| {
			html::a().attr("href", href).class(MENU_ROW).text(label)
		}))
		.child(
			html::form()
				.attr("action", "/api/logout")
				.attr("method", "post")
				.child(
					html::button()
						.attr("type", "submit")
						.class(MENU_ROW)
						.text("Sign out"),
				),
		);

	html::details()
		.class("group relative max-[1023px]:mt-3 max-[1023px]:border-t max-[1023px]:border-current/15 max-[1023px]:pt-3")
		.child(toggle)
		.child(menu)
}

/// Whether `pathname` is part of the signed-in workspace.
fn in_workspace(pathname: &str) -> bool {
	["/projects", "/account", "/dashboard", "/connect"]
		.iter()
		.any(|page| pathname == *page || pathname.starts_with(&format!("{page}/")))
}

/// Whether `pathname` is inside the site section that `href` links to.
fn section_is_current(pathname: &str, href: &str) -> bool {
	if href == BOOK_URL {
		pathname.starts_with(BOOK_URL)
	} else {
		pathname == href
	}
}

#[cfg(test)]
#[path = "__tests__/header_tests.rs"]
mod tests;
