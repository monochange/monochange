//! Compiled Markdown book, rendered at build time and served within the website.

use std::collections::HashMap;
use std::sync::OnceLock;

pub use crate::server_fns::book::BookChapter;
pub use crate::server_fns::book::BookHeading;
pub use crate::server_fns::book::BookSearchHit;
pub use crate::server_fns::book::ChapterLink;

/// Most search results returned for one query.
pub const SEARCH_LIMIT: usize = 20;
/// Most results returned from a single chapter, so one long page cannot crowd out the rest.
const SEARCH_PER_CHAPTER: usize = 4;
/// Longest query accepted; longer input is truncated.
const SEARCH_QUERY_MAX: usize = 100;
/// Most distinct terms considered from one query.
const SEARCH_TERMS_MAX: usize = 8;
/// Approximate excerpt length, in bytes, around the first match.
const SNIPPET_LENGTH: usize = 160;

/// The canonical table of contents and its rendered chapters.
pub struct Book {
	pub chapters: Vec<BookChapter>,
	chapters_by_href: HashMap<String, usize>,
}

/// Navigation and full-text search built alongside a [`Book`].
pub struct BookIndex {
	/// The table of contents in reading order, with nesting depth. Entry `i`
	/// describes `Book::chapters[i]`.
	pub navigation: Vec<ChapterLink>,
	/// ASCII-lowercased chapter titles parallel to [`Self::navigation`].
	chapter_titles_lower: Vec<String>,
	/// Searchable text, one entry per heading section of every chapter.
	sections: Vec<SearchSection>,
}

/// Plain text under one heading, kept in memory for full-text search.
struct SearchSection {
	/// Index into [`BookIndex::navigation`] and [`Book::chapters`].
	chapter: usize,
	heading: Option<String>,
	/// Heading anchor, or `None` for text before the first subheading.
	anchor: Option<String>,
	text: String,
	heading_lower: String,
	text_lower: String,
}

impl Book {
	/// Resolve only chapters listed in the table of contents.
	pub fn chapter(&self, slug: &str) -> Option<&BookChapter> {
		let href = chapter_slug_href(slug);

		self.chapters_by_href
			.get(href.as_str())
			.and_then(|&index| self.chapters.get(index))
	}
}

impl BookIndex {
	/// Rank heading sections that contain every term of `query`.
	///
	/// Matching is ASCII case-insensitive. Headings and chapter titles outrank
	/// body text, and an exact phrase outranks scattered terms.
	pub fn search(&self, query: &str, limit: usize) -> Vec<BookSearchHit> {
		let query = truncate_at_boundary(query.trim(), SEARCH_QUERY_MAX).to_ascii_lowercase();
		let terms = search_terms(&query);

		if query.len() < 2 || terms.is_empty() {
			return Vec::new();
		}

		let mut scored = self
			.sections
			.iter()
			.enumerate()
			.filter_map(|(order, section)| {
				let title = self.chapter_titles_lower.get(section.chapter)?.as_str();
				let mut score = 0_u32;

				for term in &terms {
					let in_title = title.contains(term.as_str());
					let in_heading = section.heading_lower.contains(term.as_str());
					let in_text = section.text_lower.matches(term.as_str()).take(4).count() as u32;

					if !in_title && !in_heading && in_text == 0 {
						return None;
					}

					if in_title && section.anchor.is_none() {
						score += 8;
					} else if in_title {
						score += 1;
					}
					if in_heading {
						score += 6;
					}
					score += in_text;
				}

				if terms.len() > 1 {
					if section.anchor.is_none() && title.contains(query.as_str()) {
						// The whole chapter is about this phrase.
						score += 24;
					} else if section.heading_lower.contains(query.as_str()) {
						score += 12;
					} else if section.text_lower.contains(query.as_str()) {
						score += 4;
					}
				}

				if section.heading_lower == query || (section.anchor.is_none() && title == query) {
					score += 10;
				}

				Some((score, order, section))
			})
			.collect::<Vec<_>>();

		scored.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));

		let mut per_chapter = HashMap::<usize, usize>::new();
		scored
			.into_iter()
			.filter(|(_, _, section)| {
				let count = per_chapter.entry(section.chapter).or_default();
				*count += 1;
				*count <= SEARCH_PER_CHAPTER
			})
			.take(limit)
			.filter_map(|(_, _, section)| {
				let chapter = self.navigation.get(section.chapter)?;
				let href = match &section.anchor {
					Some(anchor) => format!("{}#{anchor}", chapter.href),
					None => chapter.href.clone(),
				};
				Some(BookSearchHit {
					chapter: chapter.title.clone(),
					section: chapter.section.clone(),
					heading: section.heading.clone(),
					href,
					snippet: snippet(&section.text, &section.text_lower, &query, &terms),
				})
			})
			.collect()
	}
}

include!(concat!(env!("OUT_DIR"), "/compiled_book.rs"));

/// Look up a precompiled static book asset (`.svg`, `.png`, or `.json`) by its
/// relative path under `docs/src`, returning `(mime_type, quoted_etag, bytes)`.
pub(crate) fn book_asset_entry(path: &str) -> Option<(&'static str, &'static str, &'static [u8])> {
	PRECOMPILED_BOOK_ASSETS
		.binary_search_by_key(&path, |&(asset_path, ..)| asset_path)
		.ok()
		.map(|index| {
			let (_, mime, etag, bytes) = PRECOMPILED_BOOK_ASSETS[index];
			(mime, etag, bytes)
		})
}

/// Load the build-time pre-rendered book and search index once per server process.
fn compiled() -> Result<&'static (Book, BookIndex), String> {
	static BOOK: OnceLock<Result<(Book, BookIndex), String>> = OnceLock::new();
	BOOK.get_or_init(|| {
		if PRECOMPILED_CHAPTERS.is_empty() {
			return Err("book has no precompiled chapters".to_owned());
		}

		let mut chapters = Vec::with_capacity(PRECOMPILED_CHAPTERS.len());
		let mut navigation = Vec::with_capacity(PRECOMPILED_CHAPTERS.len());
		let mut chapters_by_href = HashMap::with_capacity(PRECOMPILED_CHAPTERS.len());

		for (index, &(title, href, html, source, section, depth, headings)) in
			PRECOMPILED_CHAPTERS.iter().enumerate()
		{
			chapters_by_href.entry(href.to_owned()).or_insert(index);
			navigation.push(ChapterLink {
				title: title.to_owned(),
				href: href.to_owned(),
				section: section.to_owned(),
				depth,
			});
			chapters.push(BookChapter {
				title: title.to_owned(),
				href: href.to_owned(),
				html: html.to_owned(),
				headings: headings
					.iter()
					.map(|&(level, text, id)| {
						BookHeading {
							level,
							text: text.to_owned(),
							id: id.to_owned(),
						}
					})
					.collect(),
				source: source.to_owned(),
				section: section.to_owned(),
				previous: None,
				next: None,
			});
		}

		for (index, chapter) in chapters.iter_mut().enumerate() {
			chapter.previous = index
				.checked_sub(1)
				.and_then(|previous| navigation.get(previous))
				.cloned();
			chapter.next = navigation.get(index + 1).cloned();
		}

		let sections = PRECOMPILED_SECTIONS
			.iter()
			.map(|&(chapter, heading, anchor, text)| {
				SearchSection {
					chapter,
					heading_lower: heading.unwrap_or_default().to_ascii_lowercase(),
					text_lower: text.to_ascii_lowercase(),
					heading: heading.map(str::to_owned),
					anchor: anchor.map(str::to_owned),
					text: text.to_owned(),
				}
			})
			.collect();

		let chapter_titles_lower = navigation
			.iter()
			.map(|chapter| chapter.title.to_ascii_lowercase())
			.collect();

		Ok((
			Book {
				chapters,
				chapters_by_href,
			},
			BookIndex {
				navigation,
				chapter_titles_lower,
				sections,
			},
		))
	})
	.as_ref()
	.map_err(Clone::clone)
}

/// The book, rendered once per server process.
pub fn compiled_book() -> Result<&'static Book, String> {
	compiled().map(|(book, _)| book)
}

/// The book's navigation and search index, built with [`compiled_book`].
pub fn compiled_index() -> Result<&'static BookIndex, String> {
	compiled().map(|(_, index)| index)
}

pub(crate) fn chapter_href(source: &str) -> String {
	let path = std::path::Path::new(source).with_extension("");
	let slug = path.to_string_lossy();

	if slug == "readme" || slug == "index" {
		crate::typed_routes::book_root()
	} else {
		chapter_slug_href(&slug)
	}
}

fn chapter_slug_href(slug: &str) -> String {
	if slug.is_empty() {
		return crate::typed_routes::book_root();
	}

	let chapter = slug.split('/').map(str::to_owned).collect::<Vec<_>>();
	crate::typed_routes::book(&chapter)
}

/// Distinct lower-cased query terms, longest first so snippets favour specific words.
fn search_terms(query: &str) -> Vec<String> {
	let mut terms = Vec::<String>::new();
	for term in query.split_whitespace() {
		if !terms.iter().any(|existing| existing == term) {
			terms.push(term.to_owned());
		}
	}
	terms.truncate(SEARCH_TERMS_MAX);
	terms.sort_by_key(|term| std::cmp::Reverse(term.len()));
	terms
}

fn truncate_at_boundary(text: &str, max: usize) -> &str {
	if text.len() <= max {
		return text;
	}
	let mut end = max;
	while !text.is_char_boundary(end) {
		end -= 1;
	}
	&text[..end]
}

/// A plain-text excerpt around the first match of the phrase or of any term.
///
/// `lower` is the ASCII-lowercased `text`, so byte offsets are shared.
fn snippet(text: &str, lower: &str, query: &str, terms: &[String]) -> String {
	let position = lower.find(query).or_else(|| {
		terms
			.iter()
			.filter_map(|term| lower.find(term.as_str()))
			.min()
	});

	let mut start = position.map_or(0, |position| position.saturating_sub(SNIPPET_LENGTH / 3));
	while !text.is_char_boundary(start) {
		start -= 1;
	}
	// Begin on a word boundary instead of mid-word.
	if start > 0
		&& let Some(space) = text[start..].find(' ')
		&& position.is_none_or(|position| start + space < position)
	{
		start += space + 1;
	}

	let mut end = (start + SNIPPET_LENGTH).min(text.len());
	while !text.is_char_boundary(end) {
		end += 1;
	}
	if end < text.len()
		&& let Some(space) = text[start..end].rfind(' ')
		&& space > SNIPPET_LENGTH / 2
	{
		end = start + space;
	}

	let mut excerpt = String::new();
	if start > 0 {
		excerpt.push('…');
	}
	excerpt.push_str(text[start..end].trim());
	if end < text.len() {
		excerpt.push('…');
	}
	excerpt
}

#[cfg(test)]
#[path = "__tests__/book_tests.rs"]
mod tests;
