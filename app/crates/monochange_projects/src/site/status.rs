//! The page a visitor sees when an address or a request fails.

use axum::http::StatusCode;
use leptoskit_web::html;

use super::Page;
use super::icons;

/// The page for `status`. `message` replaces the general advice when the page
/// knows more than the status says.
#[must_use]
pub fn status_page(status: StatusCode, message: Option<&str>) -> Page {
	let (title, advice) = match status {
		StatusCode::NOT_FOUND => {
			(
				"Page not found",
				"That address doesn't exist or has moved. The docs and the install guide are good places to start.",
			)
		}
		StatusCode::UNAUTHORIZED => ("Not authorized", "Sign in with GitHub to see this page."),
		_ => {
			(
				"Server error",
				"Something went wrong on our side. Try again in a moment.",
			)
		}
	};
	let link =
		|href: &str, class: &str, text: &str| html::a().attr("href", href).class(class).text(text);
	let content = html::div().class("site-width status-page").child(
		html::div()
			.class("text-center")
			.child(icons::logo(64, "mx-auto"))
			.child(
				html::p()
					.class("status-code")
					.text(format!("Error {}", status.as_u16())),
			)
			.child(html::h1().text(title))
			.child(html::p().text(message.unwrap_or(advice)))
			.child(
				html::div()
					.class("actions")
					.child(link("/", "button button-brand", "Go home"))
					.child(link("/book", "button button-quiet", "Read the docs")),
			)
			.child(
				html::p()
					.class("status-links")
					.child(link("/install", "text-link", "Install the CLI"))
					.child(link("/projects", "text-link", "Open your projects")),
			),
	);

	Page::new(format!("{title} — monochange"), content).status(status)
}

#[cfg(test)]
#[path = "__tests__/status_tests.rs"]
mod tests;
