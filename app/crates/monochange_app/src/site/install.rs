//! `/install`: a working install path, and what the hosted GitHub App adds.

use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_projects::site::Page;
use monochange_projects::site::icons;

use super::link;
use crate::links::BOOK_URL;

/// The install page.
#[must_use]
pub fn page() -> Page {
	let intro = html::div()
		.class("page-intro")
		.child(
			html::h1()
				.text("Your first release plan")
				.child(html::br())
				.text("starts here."),
		)
		.child(html::p().text(
			"Install the CLI, point it at your workspace, and preview what comes next. It's free.",
		));
	let content = html::section()
		.class("site-width install-section")
		.child(intro)
		.child(
			html::div()
				.class("install-layout")
				.child(command())
				.child(next_steps()),
		)
		.child(github_app());

	Page::new("Install — monochange", content).describe(
		"Install the monochange CLI with npm, Cargo, or Nix, then preview your first release plan.",
	)
}

fn code_block(source: &str) -> HtmlElement {
	html::pre().child(html::code().text(source))
}

fn command() -> HtmlElement {
	html::div()
		.class("install-command")
		.child(html::h2().text("Install the CLI"))
		.child(html::p().text("The quickest route is the prebuilt npm package."))
		.child(code_block(
			"npm install -g @monochange/cli\nmonochange --help",
		))
		.child(
			html::details()
				.child(html::summary().text("Prefer Cargo or Nix?"))
				.child(code_block(
					"cargo install monochange\n\n# Or run with Nix\nnix run github:ifiokjr/nixpkgs#monochange",
				)),
		)
}

fn next_steps() -> HtmlElement {
	const COMMANDS: [(&str, &str); 3] = [
		("01 ", "monochange init"),
		("02 ", "monochange preview --diff"),
		("03 ", "monochange skill"),
	];
	let verify =
		html::div()
			.class("install-verify")
			.child(
				html::p()
					.class("install-verify-title")
					.text("Verify in three commands"),
			)
			.child(html::ol().children(COMMANDS.map(|(number, command)| {
				html::li().text(number).child(html::code().text(command))
			})));

	html::div()
		.class("install-next")
		.child(html::h2().text("Then make a plan."))
		.child(html::p().text("Generate a starter configuration, discover your packages, and walk through your first changeset in the book."))
		.child(verify)
		.child(
			link(
				&format!("{BOOK_URL}/guide/00-start-here"),
				"button button-brand",
				"Open the monochange book",
			)
			.child(icons::arrow()),
		)
		.child(
			html::p()
				.class("small-note")
				.text("The first walkthrough stays local. Nothing is published."),
		)
}

fn github_app() -> HtmlElement {
	let pitch = html::div()
		.child(
			html::h2()
				.text("A GitHub App,")
				.child(html::br())
				.text("when you want a bot."),
		)
		.child(html::p().text("The hosted workflow lets monochange create release commits and pull requests under its own bot identity."));
	let availability = html::div()
		.child(
			html::div()
				.class("availability-note")
				.child(html::p().text("The monochange GitHub App isn't available yet"))
				.child(html::p().text("The CLI works now, and repositories you already connected keep working.")),
		)
		.child(html::p().text("The docs explain repository access, GitHub Actions authentication, and the hosted release configuration for when the app is ready."))
		.child(
			link(
				&format!("{BOOK_URL}/guide/github-app"),
				"text-link",
				"Read the GitHub App setup guide",
			)
			.child(icons::arrow()),
		);

	html::section()
		.id("github-app")
		.class("github-app-section")
		.child(pitch)
		.child(availability)
}

#[cfg(test)]
#[path = "__tests__/install_tests.rs"]
mod tests;
