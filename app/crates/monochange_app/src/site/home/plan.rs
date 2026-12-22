//! The plan console: one changeset, and the release plan it produces.
//!
//! The server renders the plan for the first choice. The page script holds the
//! same packages and rules, and rewrites this markup when a visitor picks
//! another package or bump, so the two change together.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_projects::site::icons;

const PANEL: &str = "min-w-0 rounded-2xl border border-[color-mix(in_srgb,var(--mc-hero-fg)_14%,transparent)] bg-[color-mix(in_srgb,var(--mc-hero-fg)_6%,transparent)] p-4";
const PILL: &str = "inline-flex min-h-11 items-center justify-center rounded-full border px-3.5 font-mono text-[0.8rem] transition-colors";
const PILL_IDLE: &str = "border-[color-mix(in_srgb,var(--mc-hero-fg)_15%,transparent)] text-hero-muted hover:bg-[color-mix(in_srgb,var(--mc-hero-fg)_10%,transparent)] hover:text-mist";

/// The changed packages a visitor can choose, starting with the shown one.
const CHOICES: [&str; 3] = ["acme-core", "@acme/sdk", "acme_mobile"];
/// Each bump, and how its button looks while pressed. The scale warms as the
/// change grows, so the level reads before its label.
const BUMPS: [(&str, &str); 3] = [
	("patch", "bg-mint text-hero"),
	("minor", "bg-signal text-hero"),
	("major", "bg-flare text-hero"),
];

/// One package in the illustrative workspace.
struct Package {
	id: &'static str,
	brand: &'static str,
	ecosystem: &'static str,
	version: &'static str,
	change: Change,
}

/// What the plan does to a package, with the version it moves to.
#[derive(Clone, Copy)]
enum Change {
	/// The changeset names it, with a minor bump.
	Minor(&'static str),
	/// It depends on the changed package, so it takes a patch release.
	Dependent(&'static str),
	Unchanged,
}

/// The plan for a minor change to `acme-core`.
const PLAN: [Package; 6] = [
	Package {
		id: "acme-core",
		brand: "rust",
		ecosystem: "Cargo",
		version: "1.8.1",
		change: Change::Minor("1.9.0"),
	},
	Package {
		id: "acme-cli",
		brand: "rust",
		ecosystem: "Cargo",
		version: "2.0.4",
		change: Change::Dependent("2.0.5"),
	},
	Package {
		id: "@acme/sdk",
		brand: "npm",
		ecosystem: "npm",
		version: "3.2.0",
		change: Change::Unchanged,
	},
	Package {
		id: "@acme/ui",
		brand: "npm",
		ecosystem: "npm",
		version: "1.4.2",
		change: Change::Unchanged,
	},
	Package {
		id: "acme_mobile",
		brand: "dart",
		ecosystem: "Dart",
		version: "2.1.0",
		change: Change::Unchanged,
	},
	Package {
		id: "acme-py",
		brand: "python",
		ecosystem: "Python",
		version: "0.9.3",
		change: Change::Unchanged,
	},
];

/// The console, showing the plan for its first choice.
pub(super) fn console() -> HtmlElement {
	html::div()
		.class(PANEL)
		.attr("data-plan-console", "")
		.child(
			html::div()
				.class("flex items-center gap-2 font-mono text-[0.8rem] text-hero-muted")
				.child(
					html::span()
						.class("size-1.5 rounded-full bg-signal")
						.attr("aria-hidden", "true"),
				)
				.child(
					html::span()
						.attr("data-plan-file", "")
						.text(".changeset/quiet-otters.md"),
				),
		)
		.child(changeset())
		.child(
			html::div()
				.class("mt-3 grid gap-3 min-[481px]:flex min-[481px]:flex-wrap min-[481px]:gap-x-6 min-[481px]:gap-y-2")
				.child(choices("Changed package", "data-choice-pkg", CHOICES.map(|id| {
					(id, "bg-brand-300 text-brand-950", id == "acme-core")
				})))
				.child(choices("Bump", "data-choice-bump", BUMPS.map(|(label, pressed)| {
					(label, pressed, label == "minor")
				}))),
		)
		.child(
			html::p()
				.class("mt-6 border-t border-[color-mix(in_srgb,var(--mc-hero-fg)_10%,transparent)] pt-5 font-mono text-[0.8rem] text-hero-muted")
				.text("monochange preview"),
		)
		.child(html::div().class("mt-3 overflow-x-auto").child(table()))
		.child(
			html::p()
				.class("mt-4 font-mono text-[0.8rem] text-hero-muted")
				.attr("aria-live", "polite")
				.attr("data-plan-summary", "")
				.text("2 of 6 packages release · nothing published yet"),
		)
}

fn changeset() -> HtmlElement {
	html::pre()
		.class("mt-3 whitespace-pre-wrap break-words rounded-xl border border-[color-mix(in_srgb,var(--mc-hero-fg)_10%,transparent)] bg-black/25 p-3 font-mono text-[0.8rem] leading-[1.5] text-mist")
		.text("---\n")
		.child(
			html::span()
				.class("text-brand-300")
				.attr("data-plan-pkg", "")
				.text("acme-core"),
		)
		.text(": ")
		.child(
			html::span()
				.class("text-signal")
				.attr("data-plan-bump", "")
				.text("minor"),
		)
		.text("\n---\n\n# ")
		.child(
			html::span()
				.attr("data-plan-note", "")
				.text("Faster dependency resolution"),
		)
}

/// A row of buttons, one of them pressed: `(label, pressed classes, pressed)`.
fn choices(name: &str, attribute: &str, options: [(&str, &str, bool); 3]) -> HtmlElement {
	html::div()
		.class("flex flex-wrap items-center gap-1.5")
		.attr("role", "group")
		.attr("aria-label", name)
		.children(options.map(|(label, pressed_class, pressed)| {
			let button = html::button()
				.attr("type", "button")
				.attr(attribute, label)
				.attr("aria-pressed", pressed.to_string())
				.class(PILL);
			let button = if pressed {
				button.class("border-transparent").class(pressed_class)
			} else {
				button.class(PILL_IDLE)
			};

			button.text(label)
		}))
}

fn table() -> HtmlElement {
	let heading = |label: &str| html::th().attr("scope", "col").class("sr-only").text(label);

	html::table()
		.class("w-full min-w-[21rem] border-collapse text-left max-[1099px]:min-w-0")
		.child(
			HtmlElement::new("caption")
				.class("sr-only")
				.text("Illustrative release plan for an example workspace"),
		)
		.child(
			html::thead().child(
				html::tr()
					.child(heading("Package"))
					.child(heading("Current version"))
					.child(html::td().attr("aria-hidden", "true"))
					.child(heading("Next version"))
					.child(heading("Status")),
			),
		)
		.child(html::tbody().children(PLAN.iter().map(row)))
}

fn row(package: &Package) -> HtmlElement {
	let (row, leading, next) = match package.change {
		Change::Minor(_) => {
			(
				"bg-signal/10",
				"border-l-2 border-signal",
				"font-bold text-signal",
			)
		}
		Change::Dependent(_) => {
			(
				"bg-brand-400/5",
				"border-l-2 border-brand-500/60",
				"text-brand-300",
			)
		}
		Change::Unchanged => ("", "", "text-hero-muted"),
	};
	let name = html::span()
		.class("flex items-center gap-2.5")
		.child(icons::brand(package.brand))
		.child(
			html::strong()
				.class("whitespace-nowrap text-[0.92rem] font-bold text-mist")
				.text(package.id),
		)
		.child(
			html::span()
				.class("text-[0.8rem] text-hero-muted max-[1099px]:sr-only")
				.text(package.ecosystem),
		);
	// The status shows twice: in its own column, and under the package name
	// where the table has no room for that column. Each copy is hidden outside
	// its breakpoint, so assistive technology reads the status once.
	let tag = status_tag(package.change);
	let mobile_tag = html::span()
		.class(if tag.is_some() {
			"mt-1.5 hidden max-[1099px]:block"
		} else {
			"hidden"
		})
		.attr("data-plan-mobile-tag", "")
		.child_opt(tag.clone());

	html::tr()
		.attr("data-plan-row", package.id)
		.class(
			"border-b border-[color-mix(in_srgb,var(--mc-hero-fg)_10%,transparent)] last:border-0",
		)
		.class(row)
		.child(
			html::th()
				.attr("scope", "row")
				.class("py-2 pl-3 pr-3 text-left font-normal")
				.class(leading)
				.child(name)
				.child(mobile_tag),
		)
		.child(
			html::td()
				.class("whitespace-nowrap py-2 pr-2 font-mono text-[0.8rem] text-hero-muted")
				.text(package.version),
		)
		.child(
			html::td()
				.class("pr-2 text-hero-muted")
				.attr("aria-hidden", "true")
				.text("→"),
		)
		.child(
			html::td()
				.attr("data-plan-next", "")
				.class("whitespace-nowrap py-2 pr-3 font-mono text-[0.8rem]")
				.class(next)
				.child(next_version(package.change)),
		)
		.child(
			html::td()
				.class("py-2 pr-3 text-right max-[1099px]:hidden")
				.attr("data-plan-desktop-tag", "")
				.child_opt(tag),
		)
}

fn next_version(change: Change) -> HtmlElement {
	match change {
		Change::Minor(version) | Change::Dependent(version) => {
			html::span()
				.class("inline-block animate-[version-roll_0.45s_cubic-bezier(0.16,1,0.3,1)] motion-reduce:animate-none")
				.text(version)
		}
		Change::Unchanged => {
			html::span()
				.class("inline-block")
				.child(html::span().attr("aria-hidden", "true").text("—"))
				.child(html::span().class("sr-only").text("No release"))
		}
	}
}

/// The pill that names a row's status. Unchanged packages have none.
fn status_tag(change: Change) -> Option<HtmlNode> {
	let (label, class) = match change {
		Change::Minor(_) => ("minor", "border border-signal text-signal"),
		Change::Dependent(_) => ("dependency", "border border-brand-300/40 text-brand-300"),
		Change::Unchanged => return None,
	};

	Some(
		html::span()
			.class("inline-flex items-center rounded-full px-2 py-0.5 font-mono text-[0.8rem]")
			.class(class)
			.text(label)
			.into(),
	)
}
