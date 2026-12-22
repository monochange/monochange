//! Pre-renders the embedded Markdown book and its search index at compile time
//! for SSR builds so server startup avoids deserializing syntect grammars and
//! parsing 40+ Markdown chapters on every cold boot.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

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

struct RenderedChapter {
	html: String,
	headings: Vec<(u8, String, String)>,
	sections: Vec<(Option<String>, Option<String>, String)>,
}

const COMPILED_BOOK_STUB: &str = "\
pub(crate) const PRECOMPILED_BOOK_DEFLATE: &[u8] = &[];
pub(crate) const PRECOMPILED_BOOK_ASSETS_DEFLATE: &[u8] = &[];
";

const COMPILED_BOOK_INCLUDES: &str = "\
pub(crate) const PRECOMPILED_BOOK_DEFLATE: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/compiled_book.deflate\"));
pub(crate) const PRECOMPILED_BOOK_ASSETS_DEFLATE: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/compiled_book_assets.deflate\"));
";

fn write_u32(out: &mut Vec<u8>, value: usize) {
	let value = u32::try_from(value)
		.unwrap_or_else(|_| panic!("compiled book payload field exceeds u32: {value}"));
	out.extend_from_slice(&value.to_le_bytes());
}

fn write_str(out: &mut Vec<u8>, value: &str) {
	write_u32(out, value.len());
	out.extend_from_slice(value.as_bytes());
}

fn write_opt_str(out: &mut Vec<u8>, value: Option<&str>) {
	match value {
		Some(text) => {
			out.push(1);
			write_str(out, text);
		}
		None => out.push(0),
	}
}

fn write_bytes(out: &mut Vec<u8>, value: &[u8]) {
	write_u32(out, value.len());
	out.extend_from_slice(value);
}

fn compress_deflate(raw: &[u8]) -> Vec<u8> {
	let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
	std::io::Write::write_all(&mut encoder, raw)
		.unwrap_or_else(|error| panic!("failed to compress compiled book payload: {error}"));
	encoder
		.finish()
		.unwrap_or_else(|error| panic!("failed to finish compiled book compression: {error}"))
}

fn main() {
	let out_dir =
		PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_else(|| panic!("OUT_DIR must be set")));
	let out_file = out_dir.join("compiled_book.rs");

	if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
		if let Err(error) = fs::write(&out_file, COMPILED_BOOK_STUB) {
			panic!("failed to write empty compiled_book.rs stub: {error}");
		}
		return;
	}

	let manifest_dir = PathBuf::from(
		std::env::var_os("CARGO_MANIFEST_DIR")
			.unwrap_or_else(|| panic!("CARGO_MANIFEST_DIR must be set")),
	);
	let docs_root = manifest_dir.join("../../../docs/src");
	let toml_syntax_path = manifest_dir.join("src/syntaxes/toml.sublime-syntax");
	emit_rerun_directives(&docs_root);
	println!("cargo:rerun-if-changed={}", toml_syntax_path.display());

	let summary_path = docs_root.join("SUMMARY.md");
	let summary = fs::read_to_string(&summary_path)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", summary_path.display()));
	let toml_syntax = fs::read_to_string(&toml_syntax_path)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", toml_syntax_path.display()));

	let mut section = "Overview".to_owned();
	let mut list_depth = 0_u8;
	let mut raw_chapters: Vec<(String, String, String, u8, String)> = Vec::new();
	let mut events = Parser::new(&summary);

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
				let chapter_path = docs_root.join(&source);
				let markdown = fs::read_to_string(&chapter_path).unwrap_or_else(|error| {
					panic!("failed to read {}: {error}", chapter_path.display())
				});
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

	assert!(!raw_chapters.is_empty(), "book has no chapters");

	let syntax = book_syntaxes(&toml_syntax)
		.unwrap_or_else(|error| panic!("book syntax build failed: {error}"));
	let worker_count = std::thread::available_parallelism()
		.map_or(1, std::num::NonZeroUsize::get)
		.min(raw_chapters.len());

	let rendered_chapters: Vec<RenderedChapter> = if worker_count <= 1 {
		raw_chapters
			.iter()
			.map(|(_, source, _, _, markdown)| {
				render_markdown(markdown, source, &syntax)
					.unwrap_or_else(|error| panic!("book build failed: {error}"))
			})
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
									.unwrap_or_else(|error| panic!("book build failed: {error}"))
							})
							.collect::<Vec<_>>()
					})
				})
				.collect();
			let mut combined = Vec::with_capacity(raw_chapters.len());
			for handle in handles {
				combined.extend(
					handle
						.join()
						.unwrap_or_else(|_| panic!("book build worker panicked")),
				);
			}
			combined
		})
	};

	let mut book_raw = Vec::new();
	write_u32(&mut book_raw, raw_chapters.len());
	let mut sections: Vec<(usize, Option<String>, Option<String>, String)> = Vec::new();

	for (chapter_index, ((title, source, section, depth, _), rendered)) in
		raw_chapters.into_iter().zip(rendered_chapters).enumerate()
	{
		let href = chapter_href(&source);
		write_str(&mut book_raw, &title);
		write_str(&mut book_raw, &href);
		write_str(&mut book_raw, &rendered.html);
		write_str(&mut book_raw, &source);
		write_str(&mut book_raw, &section);
		book_raw.push(depth);
		write_u32(&mut book_raw, rendered.headings.len());
		for (level, text, id) in rendered.headings {
			book_raw.push(level);
			write_str(&mut book_raw, &text);
			write_str(&mut book_raw, &id);
		}
		for (heading, anchor, text) in rendered.sections {
			sections.push((chapter_index, heading, anchor, text));
		}
	}

	write_u32(&mut book_raw, sections.len());
	for (chapter_index, heading, anchor, text) in sections {
		write_u32(&mut book_raw, chapter_index);
		write_opt_str(&mut book_raw, heading.as_deref());
		write_opt_str(&mut book_raw, anchor.as_deref());
		write_str(&mut book_raw, &text);
	}

	let compressed_book = compress_deflate(&book_raw);
	if let Err(error) = fs::write(out_dir.join("compiled_book.deflate"), compressed_book) {
		panic!("failed to write compiled_book.deflate: {error}");
	}

	let mut assets = Vec::new();
	collect_book_assets(&docs_root, &docs_root, &mut assets);
	assets.sort_by(|left, right| left.0.cmp(&right.0));
	let mut assets_raw = Vec::new();
	write_u32(&mut assets_raw, assets.len());
	for (rel_path, mime, abs_path) in assets {
		let bytes = fs::read(&abs_path)
			.unwrap_or_else(|error| panic!("failed to read {}: {error}", abs_path.display()));
		let digest = <sha2::Sha256 as sha2::Digest>::digest(&bytes);
		let etag = format!("\"{}\"", hex::encode(&digest[..16]));
		write_str(&mut assets_raw, &rel_path);
		write_str(&mut assets_raw, mime);
		write_str(&mut assets_raw, &etag);
		write_bytes(&mut assets_raw, &bytes);
	}

	let compressed_assets = compress_deflate(&assets_raw);
	if let Err(error) = fs::write(
		out_dir.join("compiled_book_assets.deflate"),
		compressed_assets,
	) {
		panic!("failed to write compiled_book_assets.deflate: {error}");
	}

	if let Err(error) = fs::write(&out_file, COMPILED_BOOK_INCLUDES) {
		panic!("failed to write compiled_book.rs: {error}");
	}
}

fn collect_book_assets(root: &Path, dir: &Path, out: &mut Vec<(String, &'static str, PathBuf)>) {
	let Ok(entries) = fs::read_dir(dir) else {
		return;
	};
	for entry in entries.flatten() {
		let path = entry.path();
		if path.is_dir() {
			collect_book_assets(root, &path, out);
			continue;
		}
		let mime = match path.extension().and_then(|ext| ext.to_str()) {
			Some("svg") => "image/svg+xml",
			Some("png") => "image/png",
			Some("json") => "application/json",
			_ => continue,
		};
		let Ok(rel) = path.strip_prefix(root) else {
			continue;
		};
		let rel_str = rel.to_string_lossy().replace('\\', "/");
		let canonical = fs::canonicalize(&path).unwrap_or(path);
		out.push((rel_str, mime, canonical));
	}
}

fn book_syntaxes(toml_syntax: &str) -> Result<SyntaxSet, String> {
	let mut builder = SyntaxSet::load_defaults_newlines().into_builder();
	let toml = SyntaxDefinition::load_from_str(toml_syntax, true, None)
		.map_err(|error| format!("book TOML grammar is invalid: {error}"))?;
	builder.add(toml);
	Ok(builder.build())
}

fn emit_rerun_directives(dir: &Path) {
	println!("cargo:rerun-if-changed={}", dir.display());
	let Ok(entries) = fs::read_dir(dir) else {
		return;
	};
	for entry in entries.flatten() {
		let path = entry.path();
		if path.is_dir() {
			emit_rerun_directives(&path);
		} else {
			println!("cargo:rerun-if-changed={}", path.display());
		}
	}
}

fn chapter_href(source: &str) -> String {
	let path = Path::new(source).with_extension("");
	let slug = path.to_string_lossy();
	if slug == "readme" || slug == "index" {
		"/book".to_owned()
	} else {
		format!("/book/{slug}")
	}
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
	let mut sections = vec![(None::<String>, None::<String>, String::new())];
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
					sections.push((Some(text.clone()), Some(id.clone()), String::new()));
				}
				let anchor_label = text.clone();
				table_label.clone_from(&text);
				outline.push((number, text, id.clone()));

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
				if let Some((_, _, section_text)) = sections.last_mut() {
					push_search_text(section_text, &code);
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
				if let Some((_, _, section_text)) = sections.last_mut() {
					push_search_text(section_text, text);
				}
				rendered.push(Event::InlineHtml(inline_code_html(text).into()));
			}
			Event::Text(ref text) | Event::Code(ref text) => {
				if in_table_head && let Some(header) = table_headers.last_mut() {
					header.push_str(text);
				}
				if let Some((_, _, section_text)) = sections.last_mut() {
					push_search_text(section_text, text);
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
		// Browsers download an eager image even inside a hidden element, and
		// the introduction hides both theme logos.
		.set_tag_attribute_value("img", "loading", "lazy")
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
			.filter(|(heading, _, text)| heading.is_some() || !text.is_empty())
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
		let is_chapter = Path::new(path)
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
