// Tokio's test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use super::super::tests::document;
use super::*;
use crate::server_fns::releases::load_releases;

fn release(version: &str) -> WebsiteRelease {
	WebsiteRelease {
		version: version.to_owned(),
		summary: vec!["A summary.".to_owned()],
		sections: vec![monochange_shared::WebsiteSection {
			title: "Fixed".to_owned(),
			entries: vec![WebsiteEntry {
				summary: format!("Change in {version}"),
				details_html: "<p>Details</p>".to_owned(),
			}],
		}],
	}
}

#[tokio::test]
async fn generated_history_renders_links_and_safe_formatted_notes() {
	let directory = tempfile::tempdir().unwrap();
	let fixture = std::fs::read_to_string(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/../../../fixtures/tests/website-releases/0.2.0.json"
	))
	.unwrap();
	std::fs::write(
		directory.path().join("0.2.0.json"),
		fixture.replace("Read website updates", "<script>unsafe summary</script>"),
	)
	.unwrap();
	let releases = load_releases(directory.path()).await.unwrap();
	let html = history(Ok(&releases))
		.iter()
		.map(HtmlElement::to_html_string)
		.collect::<String>();

	assert!(html.contains("v0.2.0"));
	assert!(html.contains("href=\"/releases/0.2.0.json\""));
	assert!(html.contains("&lt;script&gt;unsafe summary&lt;/script&gt;"));
	assert!(html.contains("<strong>your website</strong>"));
	assert!(!html.contains("<script"));
	assert!(!html.contains("javascript:"));
	assert!(!html.contains("onerror"));
}

#[test]
fn older_releases_collapse_their_entries_behind_their_summaries() {
	let releases = ["0.3.0", "0.2.0", "0.1.0"].map(release);
	let html = document(page(Ok(&releases)), "/changelog");

	assert!(html.contains("<h4>Change in 0.3.0</h4>"), "{html}");
	assert!(html.contains("<h4>Change in 0.2.0</h4>"), "{html}");
	assert!(
		html.contains("<h4 class=\"sr-only\">Change in 0.1.0</h4><details"),
		"{html}"
	);
	// Once in the row of chips, once in the side card.
	assert_eq!(html.matches("<a href=\"#v0.1.0\">v0.1.0</a>").count(), 2);
}

#[test]
fn empty_history_and_unavailable_history_have_distinct_visible_states() {
	let empty = document(page(Ok(&[])), "/changelog");
	assert!(empty.contains("Our first versioned release is on its way."));
	assert!(!empty.contains("role=\"alert\""));

	let unavailable = document(
		page(Err("Release notes are unavailable right now.")),
		"/changelog",
	);
	assert!(unavailable.contains("<p role=\"alert\">Release notes are unavailable right now.</p>"));
	assert!(!unavailable.contains("Our first versioned release"));
	assert!(!unavailable.contains("aria-label=\"Versions\""));
}
