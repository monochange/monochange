//! Compiled Markdown book, rendered within the website.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use pulldown_cmark::BlockQuoteKind;
use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::Event;
use pulldown_cmark::HeadingLevel;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;
use syntect::html::ClassStyle;
use syntect::html::ClassedHTMLGenerator;
use syntect::parsing::SyntaxDefinition;
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

pub use crate::server_fns::book::BookChapter;
pub use crate::server_fns::book::BookHeading;
pub use crate::server_fns::book::BookSearchHit;
pub use crate::server_fns::book::ChapterLink;

pub static BOOK_FILES: include_dir::Dir<'_> =
	include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../../docs/src");

/// Grammar for TOML code blocks, which syntect's default syntaxes lack.
const TOML_SYNTAX: &str = include_str!("syntaxes/toml.sublime-syntax");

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

/// Output of rendering one chapter's Markdown.
#[derive(Debug)]
struct RenderedChapter {
	html: String,
	headings: Vec<BookHeading>,
	sections: Vec<RenderedSection>,
}

#[derive(Debug)]
struct RenderedSection {
	heading: Option<String>,
	anchor: Option<String>,
	text: String,
}

impl Book {
	/// Validate and render every chapter named by the book's table of contents.
	pub fn read(files: &include_dir::Dir<'_>) -> Result<Self, String> {
		Self::read_indexed(files).map(|(book, _)| book)
	}

	/// [`Book::read`], plus the navigation and search index built from the same
	/// pass over the sources.
	pub fn read_indexed(files: &include_dir::Dir<'_>) -> Result<(Self, BookIndex), String> {
		let summary = read_file(files, "SUMMARY.md")?;
		let mut section = "Overview".to_owned();
		let mut list_depth = 0_u8;
		let mut raw_chapters: Vec<(String, String, String, u8, &str)> = Vec::new();
		let mut events = Parser::new(summary);

		while let Some(event) = events.next() {
			match event {
				Event::Start(Tag::Heading { .. }) => {
					let title = plain_text(
						events
							.by_ref()
							.take_while(|event| !matches!(event, Event::End(TagEnd::Heading(_)))),
					);
					if title != "Summary" {
						section = title;
					}
				}
				Event::Start(Tag::List(_)) => list_depth = list_depth.saturating_add(1),
				Event::End(TagEnd::List(_)) => list_depth = list_depth.saturating_sub(1),
				Event::Start(Tag::Link { dest_url, .. }) => {
					let title = plain_text(
						events
							.by_ref()
							.take_while(|event| !matches!(event, Event::End(TagEnd::Link))),
					);
					let source = dest_url.trim_start_matches("./").to_owned();
					let markdown = read_file(files, &source)?;
					raw_chapters.push((
						title,
						source,
						section.clone(),
						list_depth.saturating_sub(1),
						markdown,
					));
				}
				_ => {}
			}
		}

		if raw_chapters.is_empty() {
			return Err("book has no chapters".to_owned());
		}

		let syntax = book_syntaxes()?;
		let worker_count = std::thread::available_parallelism()
			.map_or(1, std::num::NonZeroUsize::get)
			.min(raw_chapters.len());

		let mut rendered_chapters: Vec<Result<RenderedChapter, String>> = if worker_count <= 1 {
			raw_chapters
				.iter()
				.map(|(_, source, _, _, markdown)| render_markdown(markdown, source, &syntax))
				.collect()
		} else {
			let chunk_size = raw_chapters.len().div_ceil(worker_count);
			std::thread::scope(|scope| {
				let handles: Vec<_> = raw_chapters
					.chunks(chunk_size)
					.map(|chunk| {
						let syntax = &syntax;
						scope.spawn(move || {
							chunk
								.iter()
								.map(|(_, source, _, _, markdown)| {
									render_markdown(markdown, source, syntax)
								})
								.collect::<Vec<_>>()
						})
					})
					.collect();

				let mut combined = Vec::with_capacity(raw_chapters.len());
				for handle in handles {
					let chunk_results = handle
						.join()
						.unwrap_or_else(|_| vec![Err("book render worker panicked".to_owned())]);
					combined.extend(chunk_results);
				}
				combined
			})
		};

		let mut chapters = Vec::with_capacity(raw_chapters.len());
		let mut navigation = Vec::with_capacity(raw_chapters.len());
		let mut sections = Vec::new();
		let mut chapters_by_href = HashMap::with_capacity(raw_chapters.len());

		for ((title, source, section, depth, _), rendered_result) in
			raw_chapters.into_iter().zip(rendered_chapters.drain(..))
		{
			let rendered = rendered_result?;
			let index = chapters.len();
			sections.extend(rendered.sections.into_iter().map(|rendered| {
				SearchSection {
					chapter: index,
					heading_lower: rendered
						.heading
						.as_deref()
						.unwrap_or_default()
						.to_ascii_lowercase(),
					text_lower: rendered.text.to_ascii_lowercase(),
					heading: rendered.heading,
					anchor: rendered.anchor,
					text: rendered.text,
				}
			}));
			let href = chapter_href(&source);
			chapters_by_href.entry(href.clone()).or_insert(index);
			navigation.push(ChapterLink {
				title: title.clone(),
				href: href.clone(),
				section: section.clone(),
				depth,
			});
			chapters.push(BookChapter {
				title,
				href,
				html: rendered.html,
				headings: rendered.headings,
				source,
				section,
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

		Ok((
			Self {
				chapters,
				chapters_by_href,
			},
			BookIndex {
				navigation,
				sections,
			},
		))
	}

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
				let chapter = self.navigation.get(section.chapter)?;
				let title = chapter.title.to_ascii_lowercase();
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

/// Load the build-time pre-rendered book and search index once per server process.
fn compiled() -> Result<&'static (Book, BookIndex), String> {
	static BOOK: OnceLock<Result<(Book, BookIndex), String>> = OnceLock::new();
	BOOK.get_or_init(|| {
		if PRECOMPILED_CHAPTERS.is_empty() {
			return Book::read_indexed(&BOOK_FILES);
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

		Ok((
			Book {
				chapters,
				chapters_by_href,
			},
			BookIndex {
				navigation,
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

/// syntect's default syntaxes plus the book's TOML grammar.
fn book_syntaxes() -> Result<SyntaxSet, String> {
	let mut builder = SyntaxSet::load_defaults_newlines().into_builder();
	let toml = SyntaxDefinition::load_from_str(TOML_SYNTAX, true, None)
		.map_err(|error| format!("book TOML grammar is invalid: {error}"))?;
	builder.add(toml);
	Ok(builder.build())
}

fn read_file<'a>(files: &'a include_dir::Dir<'_>, path: &str) -> Result<&'a str, String> {
	files
		.get_file(files.path().join(path))
		.and_then(include_dir::File::contents_utf8)
		.ok_or_else(|| format!("book file is missing or is not UTF-8: {path}"))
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

fn plain_text<'a>(events: impl Iterator<Item = Event<'a>>) -> String {
	events
		.filter_map(|event| {
			match event {
				Event::Text(text) | Event::Code(text) => Some(text.into_string()),
				_ => None,
			}
		})
		.collect()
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

/// Append text to a search section, collapsing whitespace.
fn push_search_text(target: &mut String, text: &str) {
	for word in text.split_whitespace() {
		if !target.is_empty() {
			target.push(' ');
		}
		target.push_str(word);
	}
}

fn heading_level_number(level: HeadingLevel) -> u8 {
	match level {
		HeadingLevel::H1 => 1,
		HeadingLevel::H2 => 2,
		HeadingLevel::H3 => 3,
		HeadingLevel::H4 => 4,
		HeadingLevel::H5 => 5,
		HeadingLevel::H6 => 6,
	}
}

/// Inline code as HTML that wraps only where a reader expects: short code
/// never breaks, `--flag value` pairs stay together, and hyphenated names
/// never split.
fn inline_code_html(text: &str) -> String {
	if text.chars().count() <= 32 {
		return format!("<code class=\"code-token\">{}</code>", escape_html(text));
	}
	let tokens: Vec<&str> = text.split(' ').collect();
	let mut parts = Vec::new();
	let mut index = 0;
	while index < tokens.len() {
		let token = tokens[index];
		let value = tokens
			.get(index + 1)
			.filter(|next| token.starts_with("--") && !next.is_empty() && !next.starts_with('-'));
		if let Some(value) = value {
			parts.push(format!(
				"<span class=\"code-token\">{} {}</span>",
				escape_html(token),
				escape_html(value)
			));
			index += 2;
		} else if token.contains('-') {
			parts.push(format!(
				"<span class=\"code-token\">{}</span>",
				escape_html(token)
			));
			index += 1;
		} else {
			parts.push(escape_html(token));
			index += 1;
		}
	}
	format!("<code>{}</code>", parts.join(" "))
}

fn escape_html(text: &str) -> String {
	text.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
		.replace('"', "&quot;")
}

fn callout_metadata(kind: BlockQuoteKind) -> (&'static str, &'static str) {
	match kind {
		BlockQuoteKind::Note => ("is-note", "Note"),
		BlockQuoteKind::Tip => ("is-tip", "Tip"),
		BlockQuoteKind::Important => ("is-important", "Important"),
		BlockQuoteKind::Warning => ("is-warning", "Warning"),
		BlockQuoteKind::Caution => ("is-caution", "Caution"),
	}
}

fn render_markdown(
	markdown: &str,
	source: &str,
	syntax: &SyntaxSet,
) -> Result<RenderedChapter, String> {
	let mut rendered = Vec::new();
	let mut headings = HashMap::<String, usize>::new();
	let mut outline = Vec::new();
	let mut sections = vec![RenderedSection {
		heading: None,
		anchor: None,
		text: String::new(),
	}];
	// Column headings of the current table, repeated on each body cell as
	// `data-label` so stacked rows on phones still name their columns.
	let mut table_headers: Vec<String> = Vec::new();
	let mut code_blocks = 0;
	// Tables are named after the heading above them.
	let mut table_label = String::from("Chapter");
	let mut in_table_head = false;
	let mut table_column = 0;
	let mut events = Parser::new_ext(
		markdown,
		Options::ENABLE_TABLES
			| Options::ENABLE_STRIKETHROUGH
			| Options::ENABLE_TASKLISTS
			| Options::ENABLE_GFM,
	);

	while let Some(event) = events.next() {
		match event {
			Event::Start(Tag::Heading { level, .. }) => {
				let contents = events
					.by_ref()
					.take_while(|event| !matches!(event, Event::End(TagEnd::Heading(_))))
					.collect::<Vec<_>>();
				let text = plain_text(contents.iter().cloned());
				let slug = text
					.to_lowercase()
					.chars()
					.filter_map(|character| {
						if character.is_alphanumeric() || character == '_' || character == '-' {
							Some(character)
						} else if character.is_whitespace() {
							Some('-')
						} else {
							None
						}
					})
					.collect::<String>();
				let count = headings.entry(slug.clone()).or_default();
				let id = if *count == 0 {
					slug.clone()
				} else {
					format!("{slug}-{count}")
				};
				*count += 1;
				let number = heading_level_number(level);

				if number > 1 {
					sections.push(RenderedSection {
						heading: Some(text.clone()),
						anchor: Some(id.clone()),
						text: String::new(),
					});
				}
				let anchor_label = text.clone();
				table_label.clone_from(&text);
				outline.push(BookHeading {
					level: number,
					text,
					id: id.clone(),
				});

				rendered.push(Event::Start(Tag::Heading {
					level,
					id: Some(id.clone().into()),
					classes: Vec::new(),
					attrs: Vec::new(),
				}));
				rendered.extend(contents);
				if number > 1 {
					rendered.push(Event::InlineHtml(
						format!(
							"<a class=\"heading-anchor\" href=\"#{}\" aria-label=\"Link to section: \
							 {}\">#</a>",
							escape_html(&id),
							escape_html(&anchor_label)
						)
						.into(),
					));
				}
				rendered.push(Event::End(TagEnd::Heading(level)));
			}
			Event::Start(Tag::BlockQuote(Some(kind))) => {
				let (class, label) = callout_metadata(kind);
				rendered.push(Event::Html(
					format!(
						"<aside class=\"book-callout {class}\"><p class=\"book-callout-title\">{label}</p>"
					)
					.into(),
				));
			}
			Event::End(TagEnd::BlockQuote(Some(_))) => {
				rendered.push(Event::Html("</aside>".into()));
			}
			Event::TaskListMarker(checked) => {
				let marker = if checked {
					"<span class=\"book-task is-done\" aria-hidden=\"true\">✓</span>"
				} else {
					"<span class=\"book-task\" aria-hidden=\"true\"></span>"
				};
				rendered.push(Event::InlineHtml(marker.into()));
			}
			Event::Start(Tag::CodeBlock(kind)) => {
				let language = match kind {
					CodeBlockKind::Fenced(language) => language.into_string(),
					CodeBlockKind::Indented => String::new(),
				};

				let code = plain_text(
					events
						.by_ref()
						.take_while(|event| !matches!(event, Event::End(TagEnd::CodeBlock))),
				);
				if let Some(section) = sections.last_mut() {
					push_search_text(&mut section.text, &code);
				}
				let language = language.split(',').next().unwrap_or_default().trim();
				let token = match language {
					"bash" | "shell" | "console" | "nu" | "dotenv" | "env" => "sh",
					"ts" | "tsx" | "typescript" | "mjs" | "cjs" => "js",
					"yml" => "yaml",
					language => language,
				};

				let grammar = syntax
					.find_syntax_by_token(token)
					.unwrap_or_else(|| syntax.find_syntax_plain_text());
				let mut generator =
					ClassedHTMLGenerator::new_with_class_style(grammar, syntax, ClassStyle::Spaced);
				for line in LinesWithEndings::from(&code) {
					generator
						.parse_html_for_line_which_includes_newline(line)
						.map_err(|error| {
							format!("book code highlighting failed in {source}: {error}")
						})?;
				}

				code_blocks += 1;
				let mut block =
					String::from("<div class=\"code-block\"><div class=\"code-block-bar\">");
				if !language.is_empty() && language != "text" {
					let _ = write!(
						block,
						"<span class=\"code-block-language\">{}</span>",
						escape_html(language)
					);
				}
				// Each block is named after its section, so copy buttons and
				// scroll regions are told apart by more than a number.
				let block_name = format!(
					"{}, {} example {}",
					escape_html(&table_label),
					if language.is_empty() || language == "text" {
						"code".to_owned()
					} else {
						escape_html(language)
					},
					code_blocks
				);
				let _ = write!(
					block,
					"<button type=\"button\" class=\"code-copy\" aria-label=\"Copy {block_name}\">Copy</button></div><pre id=\"code-block-{code_blocks}\" tabindex=\"0\" role=\"region\" aria-label=\"{block_name}\"><code>{}</code></pre></div>",
					generator.finalize()
				);
				rendered.push(Event::Html(block.into()));
			}
			Event::Start(Tag::Table(alignment)) => {
				rendered.push(Event::Html(
					format!(
						"<div class=\"table-wrap\" tabindex=\"0\" role=\"region\" aria-label=\"{} table\">",
						escape_html(&table_label)
					)
					.into(),
				));
				rendered.push(Event::Start(Tag::Table(alignment)));
			}
			Event::End(TagEnd::Table) => {
				rendered.push(Event::End(TagEnd::Table));
				rendered.push(Event::Html("</div>".into()));
			}
			Event::Start(Tag::TableHead) => {
				table_headers.clear();
				in_table_head = true;
				rendered.push(event);
			}
			Event::End(TagEnd::TableHead) => {
				in_table_head = false;
				rendered.push(event);
			}
			Event::Start(Tag::TableRow) => {
				table_column = 0;
				rendered.push(event);
			}
			Event::Start(Tag::TableCell) if in_table_head => {
				table_headers.push(String::new());
				rendered.push(event);
			}
			Event::Start(Tag::TableCell) => {
				let label = table_headers.get(table_column).map_or("", String::as_str);
				table_column += 1;
				rendered.push(Event::Html(
					format!("<td data-label=\"{}\">", escape_html(label)).into(),
				));
			}
			// Inline code wraps only at sensible points; see `inline_code_html`.
			Event::Code(ref text) if !in_table_head => {
				if let Some(section) = sections.last_mut() {
					push_search_text(&mut section.text, text);
				}
				rendered.push(Event::InlineHtml(inline_code_html(text).into()));
			}
			Event::Text(ref text) | Event::Code(ref text) => {
				if in_table_head && let Some(header) = table_headers.last_mut() {
					header.push_str(text);
				}
				if let Some(section) = sections.last_mut() {
					push_search_text(&mut section.text, text);
				}
				rendered.push(event);
			}
			event => rendered.push(event),
		}
	}

	let mut html = String::new();
	pulldown_cmark::html::push_html(&mut html, rendered.into_iter());
	let html = ammonia::Builder::default()
		.add_tags(&["button", "span", "aside", "kbd"])
		.add_tag_attributes("button", &["type"])
		.add_generic_attributes(&[
			"id",
			"class",
			"aria-label",
			"aria-hidden",
			"tabindex",
			"role",
		])
		.add_tag_attributes("td", &["data-label"])
		// Rewrite both Markdown URLs and URLs in embedded HTML. Invalid URLs are removed.
		.url_relative(ammonia::UrlRelative::Custom(Box::new(BookLinks {
			base: url::Url::parse(&format!(
				"https://github.com/monochange/monochange/blob/main/docs/src/{source}"
			))
			.unwrap_or_else(|error| panic!("book source has an invalid HTTPS URL: {error}")),
		})))
		.clean(&html)
		.to_string();

	Ok(RenderedChapter {
		html,
		headings: outline,
		sections: sections
			.into_iter()
			.filter(|section| section.heading.is_some() || !section.text.is_empty())
			.collect(),
	})
}

struct BookLinks {
	base: url::Url,
}

impl ammonia::UrlRelativeEvaluate<'_> for BookLinks {
	fn evaluate<'url>(&self, destination: &'url str) -> Option<Cow<'url, str>> {
		if destination.starts_with('#') {
			return Some(Cow::Borrowed(destination));
		}

		let target = self.base.join(destination).ok()?;

		if target.origin() != self.base.origin() {
			return Some(Cow::Owned(target.to_string()));
		}

		let Some(path) = target
			.path()
			.strip_prefix("/monochange/monochange/blob/main/docs/src/")
		else {
			return Some(Cow::Owned(target.to_string()));
		};
		let is_chapter = std::path::Path::new(path)
			.extension()
			.and_then(|extension| extension.to_str())
			.is_some_and(|extension| {
				extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("html")
			});
		let mut href = if is_chapter {
			chapter_href(path)
		} else {
			format!("/book-assets/{path}")
		};

		if let Some(query) = target.query() {
			href.push('?');
			href.push_str(query);
		}

		if let Some(fragment) = target.fragment() {
			href.push('#');
			href.push_str(fragment);
		}

		Some(Cow::Owned(href))
	}
}

#[cfg(test)]
#[path = "__tests__/book_tests.rs"]
mod tests;
