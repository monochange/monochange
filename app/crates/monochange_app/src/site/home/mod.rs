//! `/`: a working release plan instead of a product tour.
//!
//! The hero holds the plan console. Choosing a changed package and a bump
//! rewrites the changeset and the release plan beside it, including the
//! dependents that have to release with it. Everything else is static.
//!
//! Landing markup uses Tailwind utilities mapped to `@theme` / `--mc-*`
//! tokens. Do not add semantic CSS class stacks for these surfaces.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use monochange_projects::site::icons;

use super::link;
use crate::links::BOOK_URL;
use crate::links::SOURCE_URL;

mod plan;

const SITE: &str = "mx-auto w-[min(80rem,calc(100%-6rem))] max-[1050px]:w-[calc(100%-4rem)] max-[760px]:w-[calc(100%-2.5rem)]";
const BTN: &str = "inline-flex min-h-12 items-center justify-center gap-4 rounded-xl px-[1.35rem] py-[0.85rem] font-bold leading-snug no-underline transition-colors";
const BTN_BRAND: &str = "bg-brand-700 text-white hover:bg-brand-800";
const BTN_LIGHT: &str = "bg-brand-100 text-brand-700 hover:bg-brand-200";
const BTN_OUTLINE: &str = "border border-brand-300 text-mist hover:bg-brand-600/20";
const TEXT_LINK: &str = "inline-flex items-center gap-2 py-[0.65rem] font-bold text-brand-600 underline dark:text-brand-400";
const DISPLAY: &str = "font-display text-[clamp(2.4rem,3.2vw,3.4rem)] font-extrabold tracking-[-0.035em] leading-[1.06]";

/// The homepage. A signed-in visitor's workspace links open their projects;
/// everyone else signs in on the way there.
#[must_use]
pub fn page(account: &Account) -> Page {
	let workspace = if matches!(account, Account::SignedIn(_)) {
		"/projects"
	} else {
		"/login?next=%2Fprojects"
	};
	let content = HtmlNode::fragment([
		hero(workspace).into(),
		workflow().into(),
		ecosystems().into(),
		workspace_band(workspace).into(),
		closing().into(),
	]);

	Page::new("monochange — Release planning for monorepos", content)
		.describe(super::SITE_DESCRIPTION)
}

/// The promise on the left, the plan console on the right.
fn hero(workspace: &str) -> HtmlElement {
	let actions = html::div()
		.class("mt-8 flex flex-wrap items-center gap-3 max-[760px]:mt-6 max-[480px]:flex-col max-[480px]:items-stretch")
		.child(
			link("/install", BTN, "Install the CLI")
				.class(BTN_LIGHT)
				.child(icons::arrow()),
		)
		.child(link(workspace, BTN, "Open your projects").class(BTN_OUTLINE));
	let copy = html::div()
		.child(
			html::p()
				.class("text-[0.95rem] font-bold text-signal")
				.text("Release planning for monorepos"),
		)
		.child(
			html::h1()
				.class("mt-5 max-w-[13ch] font-display text-[clamp(3.1rem,4.6vw,4.75rem)] font-extrabold tracking-[-0.035em] leading-[1.06] max-[760px]:text-[clamp(2.4rem,9vw,3.6rem)]")
				.text("Change one package. See every release it touches."),
		)
		.child(
			html::p()
				.class("mt-6 max-w-[42ch] text-[1.2rem] text-hero-muted max-[760px]:mt-4 max-[760px]:text-[1.05rem]")
				.text("monochange turns a changeset into a release plan across Cargo, npm, Dart, Python, and Go\u{a0}— dependents, versions, and changelogs\u{a0}— before anything ships."),
		)
		.child(actions)
		.child(link(
			"/pricing",
			"mt-2 inline-block py-3 text-[0.9rem] text-hero-muted underline",
			"Free and open source.",
		));

	html::section()
		.class("relative overflow-hidden bg-hero hero-glow text-mist")
		.attr("aria-label", "monochange")
		.child(
			html::div()
				.class(SITE)
				.class("grid min-h-[min(100svh,60rem)] grid-cols-1 content-center items-center gap-12 py-[clamp(3rem,7vh,5rem)] min-[900px]:grid-cols-[minmax(0,1fr)_minmax(0,24rem)] min-[1050px]:grid-cols-[minmax(0,1fr)_minmax(0,32rem)] min-[900px]:gap-10 min-[1050px]:gap-12 max-[760px]:gap-8")
				.child(copy)
				.child(plan::console()),
		)
}

/// Three commands, from a recorded change to a published release.
fn workflow() -> HtmlElement {
	const STEPS: [(&str, &str, &str, &str); 3] = [
		(
			"01",
			"Describe the change",
			"Record which package changed, how much, and why.",
			"monochange create \\\n  --package acme-core \\\n  --bump minor",
		),
		(
			"02",
			"Preview the plan",
			"See versions, dependents, and changelog diffs without touching a file.",
			"monochange preview --diff",
		),
		(
			"03",
			"Prepare the release",
			"Write versions and changelogs, then open release PRs and publish from CI.",
			"monochange prepare",
		),
	];
	let intro = html::div()
		.class("grid max-w-4xl gap-4")
		.child(
			html::h2()
				.class(DISPLAY)
				.text("Three commands. One decision."),
		)
		.child(
			html::p()
				.class("max-w-[50ch] text-[1.15rem] text-mute")
				.text("Changesets live beside the code they describe. Nothing is written until you prepare, and nothing ships until you publish."),
		);
	let steps = STEPS.map(|(number, title, copy, command)| {
		html::li()
			.class("flex flex-col pt-8")
			.child(
				html::span()
					.class("font-mono text-[0.8rem] font-bold tracking-wider text-brand-600 dark:text-brand-400")
					.text(number),
			)
			.child(html::h3().class("mt-3 text-[1.35rem] font-bold").text(title))
			.child(
				html::p()
					.class("mt-2 max-w-[34ch] text-[0.98rem] text-pretty text-mute max-[1023px]:max-w-none min-[1024px]:mb-4")
					.text(copy),
			)
			.child(
				html::div()
					.class("mt-4 rounded-xl bg-hero px-4 py-3 text-hero-fg dark:border dark:border-rule flex items-center min-[1024px]:mt-auto min-[1024px]:min-h-[6.1rem]")
					.child(
						html::code()
							.class("block overflow-x-auto whitespace-pre font-mono text-[0.85rem] leading-relaxed")
							.text(command),
					),
			)
	});

	html::section()
		.class(SITE)
		.class("py-[6.5rem] max-[760px]:py-16")
		.child(intro)
		.child(
			html::ol()
				.class("mt-12 grid list-none grid-cols-3 gap-10 border-t border-rule max-[1050px]:gap-6 max-[1023px]:grid-cols-1 max-[760px]:gap-8")
				.children(steps),
		)
		.child(
			link(
				&format!("{BOOK_URL}/guide/00-start-here"),
				"mt-10",
				"Follow your first release plan",
			)
			.class(TEXT_LINK)
			.child(icons::arrow()),
		)
}

/// The ecosystems a workspace can span, as a ruled row rather than cards.
fn ecosystems() -> HtmlElement {
	const ECOSYSTEMS: [(&str, &str, &str); 5] = [
		("rust", "Cargo", "Rust crates"),
		("npm", "npm", "JS & TS packages"),
		("dart", "Dart", "Dart & Flutter"),
		("python", "Python", "Python packages"),
		("go", "Go", "Go modules"),
	];
	let marks = ECOSYSTEMS.map(|(brand, name, caption)| {
		html::li()
			.class(
				"border-l border-rule px-5 py-2 max-[1050px]:px-3 max-[760px]:px-4 max-[760px]:last:col-span-2",
			)
			.child(
				html::span()
					.class(
						"flex h-[1.7rem] items-center text-[1.7rem] text-brand-600 dark:text-brand-400",
					)
					.child(icons::brand(brand)),
			)
			.child(
				html::strong()
					.class("mt-3 block text-[1.05rem] font-bold")
					.text(name),
			)
			.child(
				html::span()
					.class("mt-1 block text-[0.82rem] text-mute")
					.text(caption),
			)
	});

	html::section()
		.class(SITE)
		.class("pb-[6.5rem] max-[760px]:pb-16")
		.child(
			html::div().class("grid max-w-4xl gap-4").child(
				html::h2()
					.class(DISPLAY)
					.text("Your tools stay. The plan is shared."),
			),
		)
		.child(
			html::ul()
				.class("mt-12 grid grid-cols-5 max-[760px]:grid-cols-2")
				.attr("aria-label", "Supported package ecosystems")
				.children(marks),
		)
		.child(
			html::p()
				.class("ecosystem-more mt-8 text-[0.95rem] text-mute text-pretty")
				.text("Also Swift, CocoaPods, Gradle, and GitHub Actions. ")
				.child(
					link(
						&format!("{BOOK_URL}/guide/ecosystems"),
						TEXT_LINK,
						"See every ecosystem",
					)
					.child(icons::arrow()),
				),
		)
}

/// What a signed-in workspace adds; a dark band so it reads as a different
/// room.
fn workspace_band(workspace: &str) -> HtmlElement {
	const SURFACES: [(&str, &str, &str); 4] = [
		(
			"01",
			"Projects",
			"Group repositories under one release identity.",
		),
		(
			"02",
			"Releases",
			"Preview versions and notes before you publish.",
		),
		(
			"03",
			"Feedback",
			"A feedback portal for your users and a console for maintainers.",
		),
		(
			"04",
			"Organizations",
			"Connected organizations, installations, and permissions.",
		),
	];
	let pitch = html::div()
		.child(html::h2().class(DISPLAY).text("One sign-in. Every surface."))
		.child(
			html::p()
				.class("mt-5 max-w-[42ch] text-[1.1rem] text-hero-muted")
				.text("Sign in once with GitHub and the site, your projects, and your connected repositories all know it's you."),
		)
		.child(
			link(workspace, "mt-8", "Open your projects")
				.class(BTN)
				.class(BTN_LIGHT)
				.child(icons::arrow()),
		);
	let surfaces = SURFACES.map(|(number, title, copy)| {
		html::li()
			.class(
				"grid grid-cols-[2.5rem_minmax(0,1fr)] gap-4 border-b border-mist/15 py-4 first:pt-0",
			)
			.child(
				html::span()
					.class("font-mono text-[0.8rem] text-brand-400")
					.text(number),
			)
			.child(
				html::span()
					.child(
						html::strong()
							.class("block text-[1.1rem] font-bold")
							.text(title),
					)
					.child(
						html::span()
							.class("mt-1 block text-[0.95rem] text-hero-muted")
							.text(copy),
					),
			)
	});

	html::section()
		.class("bg-hero py-[6.5rem] text-mist max-[760px]:py-16")
		.child(
			html::div()
				.class(SITE)
				.class("grid grid-cols-2 items-start gap-16 max-[1050px]:gap-10 max-[760px]:grid-cols-1 max-[760px]:gap-8")
				.child(pitch)
				.child(html::ul().class("list-none").children(surfaces)),
		)
}

/// Closing offer: free, open source, and one command away.
fn closing() -> HtmlElement {
	html::section()
		.class(SITE)
		.class("py-24 text-center max-[760px]:py-16")
		.child(icons::logo(64, "mx-auto size-16"))
		.child(
			html::h2()
				.class("mt-8")
				.class(DISPLAY)
				.text("Hey, this is free."),
		)
		.child(
			html::p()
				.class("mx-auto mt-5 max-w-[46ch] text-[1.1rem] text-balance text-mute")
				.text("No tiers, no seats. Install the CLI and plan your next release."),
		)
		.child(
			html::div()
				.class("mt-8 flex flex-wrap items-center justify-center gap-4")
				.child(
					link("/install", BTN, "Install the CLI")
						.class(BTN_BRAND)
						.child(icons::arrow()),
				),
		)
		.child(
			html::div()
				.class("mt-6 flex flex-wrap items-center justify-center gap-x-8")
				.child(link(BOOK_URL, TEXT_LINK, "Read the docs"))
				.child(link(SOURCE_URL, TEXT_LINK, "Explore the source")),
		)
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
