//! Icons shared by the server-rendered pages. All of them are decorative: the
//! text or label beside an icon names what it stands for.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::RawHtml;
use leptoskit_web::html;

/// Fixed SVG markup, written out as it is.
#[must_use]
pub fn svg(markup: &'static str) -> HtmlNode {
	HtmlNode::raw(RawHtml::trusted(markup))
}

/// The arrow that ends a link leading onwards.
#[must_use]
pub fn arrow() -> HtmlNode {
	svg(
		r#"<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 12h16m-6-6 6 6-6 6"></path></svg>"#,
	)
}

/// The locally served mark of an ecosystem or service, such as `rust`.
#[must_use]
pub fn brand(name: &str) -> HtmlElement {
	html::span()
		.class("brand-icon")
		.attr("aria-hidden", "true")
		.attr("style", format!("--brand-icon: url('/icons/{name}.svg');"))
}

/// The monochange mark, `size` pixels square.
#[must_use]
pub fn logo(size: u16, class: &str) -> HtmlElement {
	html::img()
		.attr("src", "/branding/mark.svg")
		.attr("width", size.to_string())
		.attr("height", size.to_string())
		.attr("alt", "")
		.class(class)
}

/// The chevron that turns as a section opens, or that marks a menu.
#[must_use]
pub fn chevron() -> HtmlNode {
	svg(
		r#"<svg class="chevron" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"></path></svg>"#,
	)
}

/// The magnifier in a search field.
#[must_use]
pub fn search() -> HtmlNode {
	svg(
		r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"></circle><path d="m20 20-3.5-3.5"></path></svg>"#,
	)
}

/// The plus on a control that creates something. The stylesheet turns it into
/// a close mark while the control's form is open.
#[must_use]
pub fn plus() -> HtmlNode {
	svg(
		r#"<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"></path></svg>"#,
	)
}

/// The arrow on a repository's link to GitHub.
#[must_use]
pub fn external() -> HtmlNode {
	svg(
		r#"<svg class="repository-link-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 17 17 7M8 7h9v9"></path></svg>"#,
	)
}
