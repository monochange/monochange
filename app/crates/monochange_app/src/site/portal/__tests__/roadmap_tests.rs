//! Every state an item on the roadmap can be in.

#![allow(clippy::disallowed_methods)]

use rstest::rstest;

use super::*;
use crate::server_fns::portal::PortalSnapshot;
use crate::site::portal::tests::carol;
use crate::site::portal::tests::entry;
use crate::site::portal::tests::snapshot;

fn feed(roadmap: Vec<RoadmapEntry>) -> StatusFeed {
	StatusFeed {
		roadmap,
		shipped: Vec::new(),
	}
}

fn rendered(snapshot: &PortalSnapshot, signed_in: bool) -> String {
	let carol = carol();

	Portal {
		snapshot,
		visitor: signed_in.then_some(&carol),
		answer: &Answer::Nothing,
	}
	.roadmap()
	.to_html_string()
}

#[rstest]
#[case::released(
	ShipWindow::Released { version: "1.2.0".to_owned() },
	"Shipped in v1.2.0"
)]
#[case::labelled(
	ShipWindow::NextRelease { label: Some("v2.4 · around 21 October".to_owned()) },
	"Ships v2.4 · around 21 October"
)]
#[case::next(ShipWindow::NextRelease { label: None }, "Ships in the next release")]
#[case::planned(ShipWindow::Planned, "Planned · no date yet")]
fn a_card_says_when_the_item_ships(#[case] window: ShipWindow, #[case] expected: &str) {
	let html = rendered(
		&snapshot(feed(vec![entry("fb-1", PublicStatus::Planned, window)])),
		true,
	);

	assert!(
		html.contains(&format!(
			"<span class=\"portal-ship\" data-tone=\"committed\">{expected}</span>"
		)),
		"{html}"
	);
}

#[test]
fn a_card_under_review_says_who_it_waits_for() {
	let under_review = |id: &str, line: &str| {
		RoadmapEntry {
			status_line: line.to_owned(),
			..entry(id, PublicStatus::UnderReview, ShipWindow::Unscheduled)
		}
	};
	let question = "We have a follow-up question";
	let mut snapshot = snapshot(feed(vec![
		under_review("fb-1", "Open for votes"),
		under_review("fb-2", question),
		under_review("fb-3", question),
		entry("fb-4", PublicStatus::InProgress, ShipWindow::Unscheduled),
	]));
	snapshot.own = vec![crate::server_fns::portal::OwnItem {
		id: "fb-2".to_owned(),
		stage: monochange_app_feedback::Stage::Discussing,
		update: monochange_app_feedback::OutboundUpdate {
			title: "Mine".to_owned(),
			body: question.to_owned(),
			links: Vec::new(),
			technical_detail: None,
		},
		question: Some("Which browser?".to_owned()),
	}];
	let chips = |html: &str| {
		html.split("<span class=\"portal-ship\"")
			.skip(1)
			.map(|chip| {
				let (_, label) = chip.split_once('>').unwrap();
				label.split_once('<').unwrap().0.to_owned()
			})
			.collect::<Vec<_>>()
	};

	assert_eq!(
		chips(&rendered(&snapshot, true)),
		[
			"Open for votes",
			"Needs your answer",
			"Waiting for an answer"
		]
	);

	// A line that only repeats the chip is left out.
	let html = rendered(&snapshot, true);
	assert!(
		!html.contains("<p class=\"portal-card-status\">Open for votes</p>"),
		"{html}"
	);
	assert_eq!(html.matches(question).count(), 2, "{html}");

	snapshot.own.clear();
	snapshot.maintains = true;
	assert_eq!(
		chips(&rendered(&snapshot, true)),
		[
			"Open for votes",
			"Waiting on reporter",
			"Waiting on reporter"
		]
	);
}

#[test]
fn a_card_links_to_the_work_behind_it() {
	let mut linked = entry("fb-1", PublicStatus::InProgress, ShipWindow::Unscheduled);
	linked.kind = FeedbackKind::BugReport;
	linked.title = "Export of [redacted]".to_owned();
	linked.links = vec![
		PublicLink::Issue("https://github.com/alice/web/issues/1".to_owned()),
		PublicLink::PullRequest("https://github.com/alice/web/pull/2".to_owned()),
		PublicLink::ReleaseNotes("https://example.com/notes".to_owned()),
	];
	let html = rendered(&snapshot(feed(vec![linked])), true);

	for (url, label) in [
		("https://github.com/alice/web/issues/1", "Issue"),
		("https://github.com/alice/web/pull/2", "Pull request"),
		("https://example.com/notes", "Release notes"),
	] {
		assert!(
			html.contains(&format!(
				"<a href=\"{url}\" rel=\"noopener noreferrer\">{label}</a>"
			)),
			"{html}"
		);
	}

	assert!(
		html.contains("<span class=\"portal-kind-word\">Bug</span>"),
		"{html}"
	);
	assert!(
		html.contains("<h4>Export of <span class=\"redaction\""),
		"{html}"
	);
}

#[test]
fn votes_are_open_until_an_item_is_merged_or_declined() {
	let mut snapshot = snapshot(feed(vec![
		entry("fb-1", PublicStatus::UnderReview, ShipWindow::Unscheduled),
		entry(
			"fb-2",
			PublicStatus::InProgress,
			ShipWindow::NextRelease { label: None },
		),
		entry("fb-3", PublicStatus::Declined, ShipWindow::Unscheduled),
	]));
	snapshot.voted = vec!["fb-1".to_owned()];
	let html = rendered(&snapshot, true);

	for expected in [
		"action=\"/p/alice/pocketbook/items/fb-1/vote\" data-parts=\"item-fb-1 vote-failure\"",
		"<input type=\"hidden\" name=\"on\" value=\"false\">",
		"aria-pressed=\"true\" aria-label=\"Vote for Request fb-1 (5 votes)\"",
		"disabled aria-label=\"Voting closed: Request fb-2 (5 votes)\"",
		"disabled aria-label=\"Voting closed: Request fb-3 (5 votes)\"",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	// Signed out, an open vote leads to signing in instead.
	let html = rendered(&snapshot, false);
	assert_eq!(html.matches("aria-label=\"Sign in to vote for").count(), 1);
	assert_eq!(html.matches("aria-label=\"Voting closed: ").count(), 2);

	// Maintainers read the counts.
	snapshot.maintains = true;
	let html = rendered(&snapshot, true);
	assert!(!html.contains("/vote\""), "{html}");
	assert!(
		html.contains("title=\"Maintainers don&#x27;t vote\"><span aria-hidden=\"true\">5</span><span class=\"sr-only\">5 votes</span>"),
		"{html}"
	);
	assert!(html.contains("so your counts are read-only"), "{html}");
}

#[test]
fn a_discussion_names_each_voice_by_its_part() {
	let mut snapshot = snapshot(feed(vec![
		entry("fb-1", PublicStatus::UnderReview, ShipWindow::Unscheduled),
		entry("fb-2", PublicStatus::UnderReview, ShipWindow::Unscheduled),
		entry("fb-3", PublicStatus::UnderReview, ShipWindow::Unscheduled),
		entry("fb-4", PublicStatus::Declined, ShipWindow::Unscheduled),
		entry("fb-5", PublicStatus::Declined, ShipWindow::Unscheduled),
	]));
	let say = |author, body: &str| {
		PublicMessage {
			author,
			body: body.to_owned(),
			attachments: 0,
		}
	};
	snapshot.threads.insert(
		"fb-1".to_owned(),
		vec![
			say(PublicAuthor::Submitter, "First"),
			say(PublicAuthor::Community, "Second"),
			say(PublicAuthor::Maintainer, "Third"),
			say(PublicAuthor::Assistant, "Fourth"),
		],
	);
	for id in ["fb-2", "fb-4"] {
		snapshot
			.threads
			.insert(id.to_owned(), vec![say(PublicAuthor::Submitter, "Alone")]);
	}
	let html = rendered(&snapshot, true);

	for expected in [
		"data-author=\"submitter\"><b>Reporter</b><p>First</p>",
		"data-author=\"community\"><b>Someone else</b><p>Second</p>",
		"data-author=\"team\"><b>Team</b><p>Third</p>",
		"data-author=\"assistant\"><b>Team · automated</b><p>Fourth</p>",
		"4<span class=\"portal-thread-word\"> comments</span>",
		"1<span class=\"portal-thread-word\"> comment</span>",
		"Start the discussion",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	// A declined item keeps its discussion, which nobody can add to.
	assert_eq!(html.matches("/comment\"").count(), 3, "{html}");
	assert!(html.contains("id=\"thread-fb-4\""), "{html}");
	assert!(!html.contains("id=\"thread-fb-5\""), "{html}");

	let html = rendered(&snapshot, false);
	assert_eq!(
		html.matches("Continue with GitHub to join the discussion")
			.count(),
		3
	);
}

#[test]
fn groups_count_their_items_and_say_when_they_are_empty() {
	let mut full = snapshot(feed(vec![
		entry("fb-1", PublicStatus::UnderReview, ShipWindow::Unscheduled),
		entry("fb-2", PublicStatus::Declined, ShipWindow::Unscheduled),
	]));
	full.feed.shipped = vec![ShippedEntry {
		id: "fb-0".to_owned(),
		title: "Export to CSV".to_owned(),
		version: "1.1.0".to_owned(),
		notes_url: "https://example.com/1.1.0".to_owned(),
	}];
	let html = rendered(&full, true);

	for expected in [
		"data-status=\"under-review\"",
		"<span class=\"sr-only\">, 1 item</span>",
		"<span class=\"sr-only\">, 0 items</span>",
		"Nothing is planned yet.",
		"Nothing is in progress yet.",
		"id=\"declined\" data-status=\"declined\"",
		"Recently shipped",
		"<span class=\"portal-version\">v1.1.0</span><div><h4>Export to CSV</h4><a href=\"https://example.com/1.1.0\"",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	let html = rendered(&snapshot(StatusFeed::default()), true);
	assert!(
		html.contains("Nothing on the roadmap yet. Be the first to share an idea."),
		"{html}"
	);
	assert!(html.contains("Nothing has shipped yet."), "{html}");
	assert!(!html.contains("Recently shipped"), "{html}");
	assert!(!html.contains("id=\"declined\""), "{html}");
}

#[test]
fn every_group_has_a_colour_of_its_own() {
	let names = [
		PublicStatus::InProgress,
		PublicStatus::Planned,
		PublicStatus::UnderReview,
		PublicStatus::Shipped,
		PublicStatus::Declined,
	]
	.map(status_name);

	assert_eq!(
		names,
		[
			"in-progress",
			"planned",
			"under-review",
			"shipped",
			"declined"
		]
	);
}
