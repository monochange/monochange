//! The form for a bug or an idea, and what helps while writing it.

#![allow(clippy::disallowed_methods)]

use monochange_app_feedback::PublicStatus;
use monochange_app_feedback::StatusFeed;

use super::*;
use crate::server_fns::portal::PortalSnapshot;
use crate::site::portal::tests::carol;
use crate::site::portal::tests::snapshot;

fn rendered(snapshot: &PortalSnapshot, answer: &Answer) -> String {
	Portal {
		snapshot,
		visitor: Some(&carol()),
		answer,
	}
	.share()
	.to_html_string()
}

#[test]
fn the_form_works_without_its_script() {
	let html = rendered(&snapshot(StatusFeed::default()), &Answer::Nothing);

	for expected in [
		"method=\"post\" action=\"/p/alice/pocketbook/share\" data-parts=\"share yours roadmap\"",
		"name=\"kind\" value=\"bug_report\" checked",
		"<textarea name=\"description\"",
		"You'll see each step under <strong>Yours</strong>.",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	// The tabs and the toolbar only work with it.
	assert_eq!(html.matches("data-needs-script=\"\"").count(), 2, "{html}");
	assert_eq!(
		html.matches("data-format=\"").count(),
		MarkdownFormat::TOOLBAR.len()
	);
}

#[test]
fn a_refusal_keeps_the_choice_and_the_text() {
	let draft = Feedback {
		kind: "feature_request".to_owned(),
		description: "Half a thought".to_owned(),
	};
	let html = rendered(
		&snapshot(StatusFeed::default()),
		&Answer::NotShared(draft, "Try again.".to_owned()),
	);

	assert!(
		html.contains("name=\"kind\" value=\"feature_request\" checked"),
		"{html}"
	);
	assert!(!html.contains("value=\"bug_report\" checked"), "{html}");
	assert!(html.contains(">Half a thought</textarea>"), "{html}");
	assert!(html.contains("role=\"alert\">Try again.</p>"), "{html}");
}

#[test]
fn a_maintainer_is_told_where_their_feedback_goes() {
	let mut snapshot = snapshot(StatusFeed::default());
	snapshot.maintains = true;
	let html = rendered(&snapshot, &Answer::Nothing);

	assert!(
		html.contains("Anything you send here is filed as visitor feedback."),
		"{html}"
	);
}

#[test]
fn similar_requests_link_to_the_roadmap() {
	let item = |id: &str, votes| {
		SimilarItem {
			id: id.to_owned(),
			title: format!("Request {id}"),
			status: PublicStatus::UnderReview,
			votes,
			similarity_percent: 60,
		}
	};
	let html = similar(&[item("fb-1", 1), item("fb-2", 4)]).to_html_string();

	assert!(html.contains("Looks familiar"), "{html}");
	assert!(
		html.contains("<a href=\"#item-fb-1\">Request fb-1</a><span class=\"chip\">1 vote</span>"),
		"{html}"
	);
	assert!(
		html.contains("<span class=\"chip\">4 votes</span>"),
		"{html}"
	);
	assert_eq!(similar(&[]).to_html_string(), "");
}

#[test]
fn a_preview_says_when_there_is_nothing_to_show() {
	assert_eq!(
		preview("<p><strong>Hi</strong></p>").to_html_string(),
		"<div class=\"editor-preview book-prose\"><p><strong>Hi</strong></p></div>"
	);
	assert!(
		preview(" \n")
			.to_html_string()
			.contains("Nothing to preview yet.")
	);
}
