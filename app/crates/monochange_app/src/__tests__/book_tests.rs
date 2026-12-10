use super::*;

static FIXTURE: include_dir::Dir<'_> =
	include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../../fixtures/tests/website-book");

#[test]
fn compiled_book_renders_safe_chapters_with_working_navigation() {
	let book = Book::read(&FIXTURE).unwrap();
	let first = book.chapter("guide/first").unwrap();
	assert_eq!(first.title, "First release");
	assert_eq!(first.previous.as_ref().unwrap().href, "/book");
	assert_eq!(first.next.as_ref().unwrap().href, "/book/guide/next");
	assert!(first.html.contains("id=\"see-the-plan\""));
	assert!(first.html.contains("id=\"see-the-plan-1\""));
	assert!(first.html.contains("class=\""));

	assert!(first.html.contains("storage type function rust"));
	assert!(first.html.contains("href=\"/book/guide/next\""));
	assert!(first.html.contains("href=\"/book\""));
	assert!(first.html.contains("href=\"https://example.com/\""));
	assert!(
		first
			.html
			.contains("&lt;example&gt;safe &amp; visible&lt;/example&gt;")
	);
	let introduction = book.chapter("").unwrap();
	assert!(introduction.html.contains("/book-assets/branding/mark.svg"));
	assert!(!introduction.html.contains("<script"));
	assert!(!introduction.html.contains("javascript:"));
	assert!(!introduction.html.contains("onclick"));
	assert!(
		introduction
			.html
			.contains("src=\"/book-assets/branding/mark.svg\"")
	);
	assert!(introduction.html.contains("href=\"/book/guide/next\""));
	assert!(!introduction.html.contains("//[invalid"));
	assert!(book.chapter("missing").is_none());
	assert!(book.chapter("readme").is_none());
	assert!(book.chapter("index").is_none());
	assert!(book.chapter("guide/first.md").is_none());
}

#[test]
fn real_book_has_all_listed_chapters_and_working_internal_links() {
	let book = Book::read(&BOOK_FILES).unwrap();
	assert!(book.chapters.len() > 40);

	for chapter in &book.chapters {
		assert!(!chapter.html.contains("href=\"../"));
		assert!(!chapter.html.contains("href=\"./"));

		for link in chapter.html.split("href=\"").skip(1) {
			let destination = link.split('"').next().unwrap();
			let path = destination.split(['?', '#']).next().unwrap();

			if path == "/book" || path.starts_with("/book/") {
				assert!(
					book.chapters.iter().any(|target| target.href == path),
					"{} links to missing chapter {destination}",
					chapter.source
				);
			}
		}
	}

	assert!(
		book.chapter("")
			.unwrap()
			.html
			.contains("src=\"/book-assets/branding/logo-280.png\"")
	);
}

#[test]
fn compiled_book_matches_runtime_rendered_book() {
	let (runtime, runtime_index) = Book::read_indexed(&BOOK_FILES).unwrap();
	let precompiled = compiled_book().unwrap();
	let precompiled_index = compiled_index().unwrap();

	assert_eq!(precompiled.chapters.len(), runtime.chapters.len());
	assert_eq!(
		precompiled_index.navigation.len(),
		runtime_index.navigation.len()
	);
	for (left, right) in precompiled_index
		.navigation
		.iter()
		.zip(&runtime_index.navigation)
	{
		assert_eq!(left.title, right.title);
		assert_eq!(left.href, right.href);
		assert_eq!(left.section, right.section);
		assert_eq!(left.depth, right.depth);
	}
	for (left, right) in precompiled.chapters.iter().zip(&runtime.chapters) {
		assert_eq!(left.title, right.title);
		assert_eq!(left.href, right.href);
		assert_eq!(left.html, right.html);
		assert_eq!(left.headings, right.headings);
		assert_eq!(left.source, right.source);
		assert_eq!(left.section, right.section);
		assert_eq!(
			left.previous.as_ref().map(|link| &link.href),
			right.previous.as_ref().map(|link| &link.href)
		);
		assert_eq!(
			left.next.as_ref().map(|link| &link.href),
			right.next.as_ref().map(|link| &link.href)
		);
	}
	assert_eq!(
		precompiled_index.search("changeset", SEARCH_LIMIT),
		runtime_index.search("changeset", SEARCH_LIMIT),
	);
}

#[test]
fn invalid_books_fail_instead_of_serving_empty_content() {
	assert!(Book::read(FIXTURE.get_dir("branding").unwrap()).is_err());
	assert_eq!(
		Book::read(FIXTURE.get_dir("empty").unwrap()).err().unwrap(),
		"book has no chapters"
	);
	assert!(
		Book::read(FIXTURE.get_dir("missing").unwrap())
			.err()
			.unwrap()
			.contains("missing.md")
	);
}

#[test]
fn links_preserve_anchors_queries_and_external_destinations() {
	let book = Book::read(&FIXTURE).unwrap();
	let first = book.chapter("guide/first").unwrap();
	assert!(first.html.contains("href=\"#see-the-plan\""));
	assert!(
		first
			.html
			.contains("href=\"/book/guide/next?from=first#next-steps\"")
	);
	assert!(first.html.contains("href=\"https://example.com/guide\""));
	assert!(first.html.contains("id=\"under_score-and-punctuation\""));
	assert!(book.chapter("guide/next").unwrap().html.contains(
		"https://github.com/monochange/monochange/blob/main/crates/monochange/src/cli.rs"
	));
}

#[test]
fn highlighting_errors_identify_the_chapter_instead_of_hiding_the_failure() {
	let grammar = syntect::parsing::SyntaxDefinition::load_from_str(
		read_file(&FIXTURE, "broken.sublime-syntax").unwrap(),
		true,
		None,
	)
	.unwrap();
	let mut syntax = syntect::parsing::SyntaxSetBuilder::new();
	syntax.add(grammar);
	let error = render_markdown(
		read_file(&FIXTURE, "highlighting-error.md").unwrap(),
		"highlighting-error.md",
		&syntax.build(),
	)
	.unwrap_err();
	assert!(error.contains("book code highlighting failed in highlighting-error.md"));
}

#[test]
fn chapters_expose_an_outline_with_unique_anchor_ids() {
	let book = Book::read(&FIXTURE).unwrap();
	let first = book.chapter("guide/first").unwrap();
	let outline = first
		.headings
		.iter()
		.map(|heading| (heading.level, heading.text.as_str(), heading.id.as_str()))
		.collect::<Vec<_>>();
	assert_eq!(
		outline,
		vec![
			(1, "First release", "first-release"),
			(2, "See the plan", "see-the-plan"),
			(2, "See the plan", "see-the-plan-1"),
			(
				2,
				"Under_score! and punctuation?",
				"under_score-and-punctuation"
			),
			(1, "A linked heading", "a-linked-heading"),
		]
	);
	assert!(first.html.contains("class=\"heading-anchor\""));
	assert!(first.html.contains("href=\"#see-the-plan-1\""));
	assert!(first.html.contains("aria-label=\"Link to section: "));
	assert!(
		!first.html.contains("href=\"#first-release\""),
		"chapter titles do not get anchors"
	);
}

#[test]
fn navigation_records_sections_and_nesting_depth() {
	let (book, index) = Book::read_indexed(&FIXTURE).unwrap();
	let navigation = index
		.navigation
		.iter()
		.map(|link| (link.title.as_str(), link.section.as_str(), link.depth))
		.collect::<Vec<_>>();
	assert_eq!(
		navigation,
		vec![
			("Introduction", "Overview", 0),
			("First release", "Learn", 0),
			("Next steps", "Learn", 0),
			("Configure packages", "Learn", 1),
		]
	);
	assert_eq!(index.navigation.len(), book.chapters.len());
	let next = book.chapter("guide/next").unwrap();
	assert_eq!(next.next.as_ref().unwrap().depth, 1);
}

#[test]
fn code_blocks_and_tables_get_reader_affordances() {
	let book = Book::read(&FIXTURE).unwrap();
	let nested = book.chapter("guide/nested").unwrap();
	assert!(nested.html.contains("<div class=\"code-block\">"));
	assert!(
		nested
			.html
			.contains("<span class=\"code-block-language\">toml</span>")
	);
	assert!(
		nested
			.html
			.contains("<button type=\"button\" class=\"code-copy\"")
	);
	assert!(nested.html.contains("entity name section toml"));
	assert!(nested.html.contains("variable other key toml"));
	assert!(nested.html.contains("constant numeric toml"));
	assert!(nested.html.contains("comment line number-sign toml"));

	let first = book.chapter("guide/first").unwrap();
	assert!(
		!first.html.contains("code-block-language\"></span>"),
		"indented code has no language label"
	);

	let next = book.chapter("guide/next").unwrap();
	assert!(
		next.html
			.contains("<div class=\"table-wrap\" tabindex=\"0\" role=\"region\" aria-label=\"")
	);
	let after_table = next.html.split_once("</table>").unwrap().1;
	assert!(after_table.trim_start().starts_with("</div>"));
}

#[test]
fn book_syntaxes_include_toml() {
	let syntax = book_syntaxes().unwrap();
	assert_eq!(syntax.find_syntax_by_token("toml").unwrap().name, "TOML");
}

#[test]
fn search_ranks_headings_and_titles_and_links_to_anchors() {
	let (_, index) = Book::read_indexed(&FIXTURE).unwrap();

	let plan = index.search("see the plan", SEARCH_LIMIT);
	let mut top = plan[..2]
		.iter()
		.map(|hit| hit.href.as_str())
		.collect::<Vec<_>>();
	top.sort_unstable();
	assert_eq!(
		top,
		vec![
			"/book/guide/first#see-the-plan",
			"/book/guide/first#see-the-plan-1"
		]
	);
	assert_eq!(plan[0].heading.as_deref(), Some("See the plan"));
	assert_eq!(plan[0].chapter, "First release");
	assert_eq!(plan[0].section, "Learn");

	let propagation = index.search("Propagation", SEARCH_LIMIT);
	assert_eq!(propagation[0].href, "/book/guide/nested#bump-propagation");
	assert!(propagation[0].snippet.contains("propagation rule"));

	let title = index.search("configure packages", SEARCH_LIMIT);
	assert_eq!(title[0].href, "/book/guide/nested");
	assert_eq!(title[0].heading, None);

	let toml_key = index.search("retries", SEARCH_LIMIT);
	assert_eq!(toml_key[0].href, "/book/guide/nested#package-table");
}

#[test]
fn search_snippets_centre_on_the_match() {
	let (_, index) = Book::read_indexed(&FIXTURE).unwrap();
	let hits = index.search("registries credentials", SEARCH_LIMIT);
	assert_eq!(hits.len(), 1);
	let snippet = &hits[0].snippet;
	assert!(snippet.starts_with('…'), "{snippet}");
	assert!(snippet.contains("registries need credentials"), "{snippet}");
	assert!(snippet.len() <= SNIPPET_LENGTH + 8, "{snippet}");

	let start = index.search("declared once", SEARCH_LIMIT);
	assert!(
		start[0].snippet.starts_with("Every package"),
		"{}",
		start[0].snippet
	);
	assert!(start[0].snippet.ends_with('…'), "{}", start[0].snippet);
}

#[test]
fn search_ignores_short_empty_and_unknown_queries_and_respects_limits() {
	let (_, index) = Book::read_indexed(&FIXTURE).unwrap();
	assert!(index.search("", SEARCH_LIMIT).is_empty());
	assert!(index.search("   ", SEARCH_LIMIT).is_empty());
	assert!(index.search("a", SEARCH_LIMIT).is_empty());
	assert!(index.search("zzzz-no-match", SEARCH_LIMIT).is_empty());
	assert!(index.search(&"é".repeat(80), SEARCH_LIMIT).is_empty());
	assert_eq!(index.search("preview", 1).len(), 1);

	let preview = index.search("preview preview", SEARCH_LIMIT);
	let first_chapter = preview
		.iter()
		.filter(|hit| hit.chapter == "First release")
		.count();
	assert!(first_chapter <= SEARCH_PER_CHAPTER);
	assert!(preview.iter().any(|hit| hit.chapter == "Next steps"));
}

#[test]
fn search_helpers_handle_boundaries() {
	assert_eq!(truncate_at_boundary("héllo", 2), "h");
	assert_eq!(truncate_at_boundary("hello", 10), "hello");
	assert_eq!(search_terms("a bb a ccc"), vec!["ccc", "bb", "a"]);
	assert_eq!(
		snippet(
			"Heading only text",
			"heading only text",
			"zzz",
			&["zzz".to_owned()]
		),
		"Heading only text"
	);
	let mut text = String::new();
	push_search_text(&mut text, "  one\n two ");
	push_search_text(&mut text, "three");
	assert_eq!(text, "one two three");
	assert_eq!(
		escape_html("<a href=\"x\">&</a>"),
		"&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;"
	);
}

#[test]
fn real_book_search_finds_guides() {
	let index = compiled_index().unwrap();
	let hits = index.search("trusted publishing", SEARCH_LIMIT);
	assert!(!hits.is_empty());
	assert!(hits.len() <= SEARCH_LIMIT);
	assert!(
		hits.iter()
			.any(|hit| hit.chapter.to_lowercase().contains("trusted publishing")),
		"{hits:?}"
	);
	assert_eq!(
		hits[0].href, "/book/guide/07-trusted-publishing",
		"the chapter about the phrase comes first: {hits:?}"
	);
}

#[test]
fn render_markdown_supports_gfm_callouts_tasklists_and_language_aliases() {
	let syntax = book_syntaxes().unwrap();
	let markdown = "\
> [!NOTE]
> Heads up on `monochange.toml`.

> [!TIP]
> Run `monochange preview --diff`.

> [!IMPORTANT]
> Keep `.monochange/releases/` committed.

> [!WARNING]
> Check publish order before tagging.

> [!CAUTION]
> Never ignore `.monochange/` wholesale.

- [x] Done step
- [ ] Open step

```ts
const release = \"ready\";
```

```nu
echo \"ok\"
```

```yml
name: release
```
";
	let rendered = render_markdown(markdown, "guide/test.md", &syntax).unwrap();
	assert!(rendered.html.contains("class=\"book-callout is-note\""));
	assert!(rendered.html.contains("class=\"book-callout is-tip\""));
	assert!(
		rendered
			.html
			.contains("class=\"book-callout is-important\"")
	);
	assert!(rendered.html.contains("class=\"book-callout is-warning\""));
	assert!(rendered.html.contains("class=\"book-callout is-caution\""));
	assert!(rendered.html.contains("class=\"book-task is-done\""));
	assert!(rendered.html.contains("class=\"book-task\""));
	assert!(
		rendered
			.html
			.contains("<span class=\"code-block-language\">ts</span>")
	);
	assert!(
		rendered
			.html
			.contains("<span class=\"code-block-language\">nu</span>")
	);
	assert!(
		rendered
			.html
			.contains("<span class=\"code-block-language\">yml</span>")
	);
	assert!(rendered.html.contains("storage type js"));
}
