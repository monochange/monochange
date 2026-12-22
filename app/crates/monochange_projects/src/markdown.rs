//! Markdown for feedback.
//!
//! Feedback is written as Markdown so it maps one-to-one onto provider
//! issues. The portal's editor script formats the text; this module names its
//! tools and renders what was written.

/// A toolbar action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownFormat {
	Bold,
	Italic,
	Code,
	Link,
	Quote,
	BulletList,
	NumberedList,
}

impl MarkdownFormat {
	pub const TOOLBAR: [MarkdownFormat; 7] = [
		MarkdownFormat::Bold,
		MarkdownFormat::Italic,
		MarkdownFormat::Code,
		MarkdownFormat::Link,
		MarkdownFormat::Quote,
		MarkdownFormat::BulletList,
		MarkdownFormat::NumberedList,
	];

	/// The button's accessible name.
	pub fn label(self) -> &'static str {
		match self {
			MarkdownFormat::Bold => "Bold",
			MarkdownFormat::Italic => "Italic",
			MarkdownFormat::Code => "Code",
			MarkdownFormat::Link => "Link",
			MarkdownFormat::Quote => "Quote",
			MarkdownFormat::BulletList => "Bulleted list",
			MarkdownFormat::NumberedList => "Numbered list",
		}
	}

	/// What the editor script calls it.
	pub fn name(self) -> &'static str {
		match self {
			MarkdownFormat::Bold => "bold",
			MarkdownFormat::Italic => "italic",
			MarkdownFormat::Code => "code",
			MarkdownFormat::Link => "link",
			MarkdownFormat::Quote => "quote",
			MarkdownFormat::BulletList => "bullet-list",
			MarkdownFormat::NumberedList => "numbered-list",
		}
	}

	/// The button's icon (Lucide shapes).
	pub fn icon(self) -> &'static str {
		match self {
			MarkdownFormat::Bold => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"></path></svg>"#
			}
			MarkdownFormat::Italic => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19 4h-9M14 20H5M15 4 9 20"></path></svg>"#
			}
			MarkdownFormat::Code => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m16 18 6-6-6-6M8 6l-6 6 6 6"></path></svg>"#
			}
			MarkdownFormat::Link => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"></path></svg>"#
			}
			MarkdownFormat::Quote => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M17 6H3M21 12H8M21 18H8M3 12v6"></path></svg>"#
			}
			MarkdownFormat::BulletList => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 12h.01M3 18h.01M3 6h.01M8 12h13M8 18h13M8 6h13"></path></svg>"#
			}
			MarkdownFormat::NumberedList => {
				r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 12h11M10 18h11M10 6h11M4 10h2M4 6h1v4M6 18H4c0-1 2-2 2-3s-1-1.5-2-1"></path></svg>"#
			}
		}
	}
}

/// Renders Markdown to sanitized HTML for previews and portal threads.
pub fn render(text: &str) -> String {
	use pulldown_cmark::Options;
	use pulldown_cmark::Parser;

	let mut html = String::new();
	pulldown_cmark::html::push_html(
		&mut html,
		Parser::new_ext(
			text,
			Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
		),
	);
	ammonia::Builder::default()
		.link_rel(Some("nofollow noopener noreferrer"))
		.clean(&html)
		.to_string()
}

#[cfg(test)]
#[path = "__tests__/markdown_tests.rs"]
mod tests;
