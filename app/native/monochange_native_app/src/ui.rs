//! Shared native controls styled with Release floor tokens.

use leptoskit::prelude::*;

use crate::theme;

#[component]
pub fn Title(text: impl Into<String>) -> Element {
	Heading(1, text.into()).class(format!("text-2xl font-bold {}", theme::INK))
}

#[component]
pub fn Section(text: impl Into<String>) -> Element {
	Heading(2, text.into()).class(format!("text-lg font-bold {}", theme::INK))
}

#[component]
pub fn Panel(children: Children) -> Element {
	View().class(theme::SURFACE).children(children)
}

#[component]
pub fn Primary(label: &str, enabled: bool, on_press: impl Fn() + Send + Sync + 'static) -> Element {
	Button(label)
		.enabled(enabled)
		.class(theme::BUTTON_PRIMARY)
		.class(if enabled { "" } else { "opacity-50" })
		.on_press(on_press)
}

#[component]
pub fn Secondary(label: &str, on_press: impl Fn() + Send + Sync + 'static) -> Element {
	Button(label)
		.class(theme::BUTTON_SECONDARY)
		.on_press(on_press)
}

#[component]
pub fn Quiet(text: impl Into<String>) -> Element {
	Text(text.into()).class(theme::MUTED)
}

#[component]
pub fn Problem(message: &str) -> Element {
	Alert(message)
		.class("rounded-[12px] bg-red-100 px-3 py-2 text-red-900 dark:bg-red-950 dark:text-red-100")
}

#[component]
pub fn Loading(what: &str) -> Element {
	Status(format!("Loading {what}…")).class(theme::MUTED)
}
