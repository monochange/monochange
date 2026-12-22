use super::super::tests::document;
use super::*;

fn chapter(slug: &str) -> &'static BookChapter {
	crate::book::compiled_book()
		.ok()
		.and_then(|book| book.chapter(slug))
		.unwrap()
}

#[test]
fn a_chapter_carries_the_search_dialog_and_its_own_description() {
	let html = document(page(""), "/book");

	assert!(html.contains("class=\"book-shell\""), "{html}");
	assert!(html.contains("role=\"dialog\""), "{html}");
	assert!(html.contains("Search every chapter"), "{html}");
	assert!(html.contains("id=\"book-search-results\""), "{html}");
	assert!(html.contains(&format!(
		"<title>{} — monochange docs</title>",
		chapter("").title
	)));
	assert!(
		!html.contains("<p class=\"book-nav-heading\">Overview</p>"),
		"the lone introduction needs no group label"
	);
}

#[test]
fn a_chapter_keeps_site_navigation_and_source_links() {
	let html = document(page("guide/02-setup"), "/book/guide/02-setup");

	assert!(html.contains("Back to monochange.dev"));
	assert!(html.contains("class=\"book-nav-link\" data-depth=\"0\" aria-current=\"page\""));
	assert!(
		html.contains(
			"https://github.com/monochange/monochange/blob/main/docs/src/guide/02-setup.md"
		)
	);
	assert!(html.contains("rel=\"prev\""));
	assert!(html.contains("rel=\"next\""));
}

#[test]
fn a_chapter_groups_the_sidebar_and_outlines_the_page() {
	let html = document(
		page("guide/04-configuration"),
		"/book/guide/04-configuration",
	);

	assert!(html.contains("class=\"book-nav-heading\""), "{html}");
	assert!(html.contains("data-depth=\"1\""), "{html}");
	assert_eq!(html.matches("On this page").count(), 2, "{html}");
	assert!(html.contains("class=\"book-mobile-toc\""), "{html}");
	assert!(html.contains("data-level=\"2\""), "{html}");
	assert!(html.contains("class=\"book-breadcrumbs\""), "{html}");
	assert!(html.contains("aria-controls=\"book-sidebar\""), "{html}");
}

#[test]
fn a_chapter_without_subheadings_skips_the_outline() {
	let mut chapter = chapter("guide/02-setup").clone();
	chapter.headings.retain(|heading| heading.level == 1);
	let html = document(chapter_page(&chapter, &[]), "/book/guide/02-setup");

	assert!(!html.contains("On this page"), "{html}");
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
	let headings = [heading(1), heading(2), heading(3), heading(4)];
	let kept = outline(&headings)
		.into_iter()
		.map(|heading| heading.level)
		.collect::<Vec<_>>();
	assert_eq!(kept, vec![2, 3]);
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
fn nested_chapters_open_only_around_the_current_page() {
	let link = |title: &str, depth: u8| {
		ChapterLink {
			title: title.to_owned(),
			href: format!("/book/{title}"),
			section: "Reference".to_owned(),
			depth,
		}
	};
	let links = [
		link("cli-steps", 0),
		link("step-validate", 1),
		link("step-prepare", 1),
		link("versions", 0),
	];

	let outside = section(&links, "/book/versions").to_html_string();
	assert_eq!(outside.matches("<details").count(), 1, "{outside}");
	assert!(
		outside.contains("<details class=\"book-nav-branch\"><summary"),
		"{outside}"
	);
	assert!(
		outside.contains("aria-labelledby=\"book-nav-reference\""),
		"{outside}"
	);

	let inside = section(&links, "/book/step-prepare").to_html_string();
	assert!(
		inside.contains("<details class=\"book-nav-branch\" open"),
		"{inside}"
	);
	assert_eq!(
		inside.matches("aria-current=\"page\"").count(),
		1,
		"{inside}"
	);
}
