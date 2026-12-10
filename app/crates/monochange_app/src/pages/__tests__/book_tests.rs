#![allow(clippy::disallowed_methods)]

use super::*;

fn page(slug: &str) -> BookPage {
	let book = crate::book::compiled_book().unwrap();
	let index = crate::book::compiled_index().unwrap();
	BookPage {
		chapter: book.chapter(slug).unwrap().clone(),
		navigation: index.navigation.clone(),
	}
}

#[tokio::test]
async fn book_route_view_renders_the_shell_and_search_dialog() {
	// Rendered inside a router, as production book pages are: the not-found
	// branch renders the shared error page, which reads the location.
	let html = crate::tests::render_at("/book", || {
		let chapter = Resource::new_blocking(|| (), |()| async { Ok::<_, ServerFnError>(None) });
		book_route_view(chapter)
	})
	.await;
	assert!(html.contains("book-shell"), "{html}");
	assert!(html.contains("role=\"dialog\""), "{html}");
	assert!(html.contains("Search the docs"), "{html}");
	assert!(html.contains("Search every chapter"), "{html}");
	assert!(html.contains("book-search-results"), "{html}");
	assert!(
		html.contains("Chapter not found") || html.contains("Loading the docs"),
		"{html}"
	);
}

#[tokio::test]
async fn chapter_errors_distinguish_not_found_and_unavailable() {
	// The not-found branch renders the shared error template inside a router.
	let missing = crate::tests::render_at("/book", || {
		view! { <BookPageView result=Ok(None) /> }
	})
	.await;
	assert!(missing.contains("Chapter not found"), "{missing}");
	let unavailable = Owner::new().with(|| {
		view! { <BookPageView result=Err(server_fn::ServerFnError::new("transport error")) /> }
			.to_html()
	});
	assert!(unavailable.contains("role=\"alert\""));
	assert!(unavailable.contains("unavailable right now"));
}

#[test]
fn rendered_chapter_keeps_site_navigation_and_source_links() {
	let page = page("guide/02-setup");
	let html = Owner::new().with(|| view! { <BookPageView result=Ok(Some(page)) /> }.to_html());
	assert!(html.contains("Back to monochange.dev"));
	assert!(html.contains("aria-current=\"page\""));
	assert!(
		html.contains(
			"https://github.com/monochange/monochange/blob/main/docs/src/guide/02-setup.md"
		)
	);
	assert!(html.contains("Previous"));
	assert!(html.contains("rel=\"prev\""));
	assert!(html.contains("Next"));
	assert!(html.contains("rel=\"next\""));
}

#[test]
fn rendered_chapter_groups_the_sidebar_and_outlines_the_page() {
	let page = page("guide/04-configuration");
	let html = Owner::new().with(|| view! { <BookPageView result=Ok(Some(page)) /> }.to_html());
	assert!(html.contains("class=\"book-nav-heading\""), "{html}");
	assert!(html.contains("data-depth=\"1\""), "{html}");
	assert!(html.contains("On this page"), "{html}");
	assert!(html.contains("data-level=\"2\""), "{html}");
	assert!(html.contains("book-search-trigger"), "{html}");
	assert!(html.contains("book-breadcrumbs"), "{html}");
	assert!(html.contains("aria-controls=\"book-sidebar\""), "{html}");
	assert!(
		!html.contains("<p class=\"book-nav-heading\">Overview</p>"),
		"the lone introduction needs no group label"
	);
}

#[test]
fn chapters_without_subheadings_skip_the_outline() {
	let mut page = page("guide/02-setup");
	page.chapter.headings.retain(|heading| heading.level == 1);
	let html = Owner::new().with(|| view! { <BookPageView result=Ok(Some(page)) /> }.to_html());
	assert!(!html.contains("On this page"), "{html}");
}

#[test]
fn search_shortcuts_respect_text_fields() {
	assert!(is_search_shortcut("k", true, false));
	assert!(is_search_shortcut("K", true, true));
	assert!(is_search_shortcut("/", false, false));
	assert!(!is_search_shortcut("/", false, true));
	assert!(!is_search_shortcut("k", false, false));
	assert!(!is_search_shortcut("j", true, false));
}

#[test]
fn navigation_groups_follow_table_of_contents_sections() {
	let link = |title: &str, section: &str| {
		ChapterLink {
			title: title.to_owned(),
			href: format!("/book/{title}"),
			section: section.to_owned(),
			depth: 0,
		}
	};
	let groups = group_navigation(vec![
		link("intro", "Overview"),
		link("a", "Guide"),
		link("b", "Guide"),
		link("c", "Reference"),
	]);
	let shape = groups
		.iter()
		.map(|(section, links)| (section.as_str(), links.len()))
		.collect::<Vec<_>>();
	assert_eq!(shape, vec![("Overview", 1), ("Guide", 2), ("Reference", 1)]);
}

#[test]
fn outline_keeps_second_and_third_level_headings() {
	let heading = |level: u8| {
		BookHeading {
			level,
			text: format!("h{level}"),
			id: format!("h{level}"),
		}
	};
	let kept = outline(&[heading(1), heading(2), heading(3), heading(4)])
		.into_iter()
		.map(|heading| heading.level)
		.collect::<Vec<_>>();
	assert_eq!(kept, vec![2, 3]);
}

#[test]
fn highlight_marks_every_term_case_insensitively() {
	assert_eq!(
		highlight("Run Monochange preview", "monochange PREVIEW"),
		vec![
			("Run ".to_owned(), false),
			("Monochange".to_owned(), true),
			(" ".to_owned(), false),
			("preview".to_owned(), true),
		]
	);
	assert_eq!(highlight("café", "zz"), vec![("café".to_owned(), false)]);
	assert_eq!(
		highlight("aaa", "aa"),
		vec![("aa".to_owned(), true), ("a".to_owned(), false)]
	);
	assert!(highlight("", "x").is_empty());
}

#[test]
fn search_state_starts_idle() {
	assert_eq!(SearchState::Idle, SearchState::Idle);
	assert_ne!(SearchState::Loading, SearchState::Failed);
	assert_ne!(SearchState::Done(Vec::new()), SearchState::Idle);
}

#[test]
fn chapter_descriptions_come_from_the_introduction() {
	// Short fragments are skipped for the first paragraph that stands alone.
	assert_eq!(
		chapter_description(
			"<h1>Title</h1><p>See below.</p><p>Plan &amp; preview a release from one changeset.</p>"
		),
		"Plan & preview a release from one changeset."
	);
	// A single-sentence lead-in into a list ends in a full stop.
	assert_eq!(
		chapter_description(
			"<p>monochange ships two <code>assistant</code> surfaces:</p><ul><li>one</li></ul>"
		),
		"monochange ships two assistant surfaces."
	);
	// With earlier sentences, the lead-in itself is dropped.
	assert_eq!(
		chapter_description("<p>Releases follow your changesets closely. Run these steps:</p>"),
		"Releases follow your changesets closely."
	);
	// Text after the first section heading never describes the chapter.
	assert!(
		chapter_description(
			"<p>Hi.</p><h2 id=\"x\">Later</h2><p>This paragraph belongs to a later section.</p>"
		)
		.starts_with("The monochange docs")
	);
	// Long text is cut at a word, never inside an unclosed parenthesis.
	let long = format!(
		"<p>{} steps (Config, Validate, Discover, AffectedPackages, and every other built-in step you can run)</p>",
		"The CLI runs many configurable built-in ".repeat(3)
	);
	let description = chapter_description(&long);
	assert!(description.ends_with('…'), "{description}");
	assert!(!description.contains('('), "{description}");
	assert!(description.chars().count() <= 156, "{description}");
}

#[test]
fn nest_navigation_attaches_child_chapters_to_parent_branch() {
	let make = |title: &str, depth: u8| {
		ChapterLink {
			title: title.to_owned(),
			href: format!("/book/{title}"),
			section: "Reference".to_owned(),
			depth,
		}
	};
	let branches = nest_navigation(vec![
		make("cli-steps", 0),
		make("step-validate", 1),
		make("step-prepare", 1),
		make("versions", 0),
	]);
	assert_eq!(branches.len(), 2);
	assert_eq!(branches[0].item.title, "cli-steps");
	assert_eq!(branches[0].children.len(), 2);
	assert_eq!(branches[1].item.title, "versions");
	assert!(branches[1].children.is_empty());
}

#[test]
fn group_search_hits_keeps_chapter_rank_and_groups_duplicates() {
	let hit = |chapter: &str, href: &str| {
		BookSearchHit {
			chapter: chapter.to_owned(),
			section: "Guide".to_owned(),
			heading: Some(href.to_owned()),
			href: href.to_owned(),
			snippet: String::new(),
		}
	};
	let grouped = group_search_hits(vec![
		hit("Config", "/a#1"),
		hit("Setup", "/b#1"),
		hit("Config", "/a#2"),
		hit("Setup", "/b#2"),
	]);
	let hrefs = grouped
		.iter()
		.map(|item| item.href.as_str())
		.collect::<Vec<_>>();
	assert_eq!(hrefs, vec!["/a#1", "/a#2", "/b#1", "/b#2"]);
}

#[test]
fn rendered_book_includes_mobile_toc_and_collapsible_nested_branches() {
	let page = page("reference/cli-steps/01-validate");
	let html = Owner::new().with(|| view! { <BookPageView result=Ok(Some(page)) /> }.to_html());
	assert!(html.contains("class=\"book-mobile-toc\""), "{html}");
	assert!(html.contains("class=\"book-nav-branch\""), "{html}");
}
