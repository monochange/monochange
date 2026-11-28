//! Book chapters delivered to the website shell.

use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChapterLink {
	pub title: String,
	pub href: String,
	pub section: String,
	/// Nesting depth in the table of contents; top-level chapters are `0`.
	#[serde(default)]
	pub depth: u8,
}

/// A heading inside a chapter, used for the "On this page" outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BookHeading {
	/// Heading level, `1` for `#` through `6` for `######`.
	pub level: u8,
	pub text: String,
	/// The unique anchor id rendered on the heading element.
	pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BookChapter {
	pub title: String,
	pub href: String,
	pub source: String,
	pub section: String,
	/// Generated and sanitized on the server.
	pub html: String,
	/// Headings in document order.
	#[serde(default)]
	pub headings: Vec<BookHeading>,
	pub previous: Option<ChapterLink>,
	pub next: Option<ChapterLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BookPage {
	pub chapter: BookChapter,
	pub navigation: Vec<ChapterLink>,
}

/// One full-text search match inside the book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BookSearchHit {
	/// Title of the chapter that contains the match.
	pub chapter: String,
	/// Table of contents section of that chapter.
	pub section: String,
	/// The heading the match sits under, when it is not the chapter title.
	pub heading: Option<String>,
	/// Chapter link including the heading anchor.
	pub href: String,
	/// A short plain-text excerpt around the first match.
	pub snippet: String,
}
