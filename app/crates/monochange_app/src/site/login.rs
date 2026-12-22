//! `/login`: sign in with GitHub, from the site or from a feedback portal.

use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_projects::site::Page;
use monochange_projects::site::icons;

use super::link;
use crate::links::BOOK_URL;

/// The sign-in page. `authorize_url` is GitHub's authorization page, or `None`
/// while sign-in is unavailable. A visitor who came from a feedback portal is
/// there for that project, not for a workspace.
#[must_use]
pub fn page(authorize_url: Option<&str>, from_portal: bool) -> Page {
	let panel = html::div()
		.class("login-panel")
		.child(
			html::div().class("login-mark").child(
				html::img()
					.attr("src", "/branding/mark.svg")
					.attr("alt", "monochange")
					.class("size-12"),
			),
		)
		.child(html::h2().text("Sign in to monochange"))
		.child(
			html::p()
				.class("login-description")
				.text("Use your GitHub account to continue."),
		)
		.child(html::div().class("mt-10").child(action(authorize_url)))
		.child(
			html::p()
				.class("login-notice")
				.text("GitHub will show the account access requested before you continue."),
		);
	let content = html::section()
		.class("login-section site-width")
		.child(copy(from_portal))
		.child(panel);

	Page::new("Sign in — monochange", content).describe(super::SITE_DESCRIPTION)
}

fn copy(from_portal: bool) -> HtmlElement {
	let heading = |first: &str, second: &str| html::h1().text(first).child(html::br()).text(second);
	let copy = html::div().class("login-copy");

	if from_portal {
		return copy
			.child(heading("Your voice,", "counted once."))
			.child(html::p().text("Sign in to share feedback, vote, and follow it until it ships. Your GitHub name isn't shown on the project's page."));
	}

	copy.child(heading("Your workspace,", "all together."))
		.child(html::p().text(
			"Sign in to see your connected repositories and manage your monochange workspace.",
		))
		.child(link(
			BOOK_URL,
			"text-link",
			"Just looking for the CLI? Read the docs.",
		))
}

fn action(authorize_url: Option<&str>) -> HtmlElement {
	let Some(url) = authorize_url else {
		return html::div()
			.class("login-error")
			.attr("role", "alert")
			.child(
				html::p().text("GitHub sign-in is unavailable right now. Please try again later."),
			);
	};

	link(url, "button button-brand", "")
		.child(icons::svg(
			r#"<svg class="size-5" fill="currentColor" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"></path></svg>"#,
		))
		.text("Continue with GitHub")
		.child(icons::svg(
			r#"<svg class="size-4" fill="none" aria-hidden="true" viewBox="0 0 24 24" stroke-width="2" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" d="M13.5 4.5L21 12m0 0l-7.5 7.5M21 12H3"></path></svg>"#,
		))
}

#[cfg(test)]
#[path = "__tests__/login_tests.rs"]
mod tests;
