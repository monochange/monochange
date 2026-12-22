//! A visitor reads the portal, shares, votes, answers, and follows what
//! happens, with or without the page's script.

#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;

use monochange_app_api::sessions::Principal;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::Notification;
use monochange_app_feedback::OutboundUpdate;
use monochange_app_feedback::RepositoryVisibility;
use monochange_app_feedback::RoadmapEntry;
use monochange_app_feedback::ShipWindow;
use monochange_app_feedback::StatusFeed;
use rstest::rstest;

use super::*;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::open;
use crate::site::tests::project_state;
use crate::site::tests::receive;
use crate::site::tests::submit;
use crate::site::tests::submit_from;

const PORTAL: &str = "/p/alice/pocketbook";

pub(crate) fn entry(id: &str, status: PublicStatus, ship_window: ShipWindow) -> RoadmapEntry {
	RoadmapEntry {
		id: id.to_owned(),
		kind: FeedbackKind::FeatureRequest,
		title: format!("Request {id}"),
		status,
		status_line: "Status".to_owned(),
		votes: 5,
		ship_window,
		links: Vec::new(),
	}
}

fn update(title: &str) -> OutboundUpdate {
	OutboundUpdate {
		title: title.to_owned(),
		body: "Accepted and planned".to_owned(),
		links: Vec::new(),
		technical_detail: None,
	}
}

fn own(id: &str, stage: Stage, question: Option<&str>) -> OwnItem {
	OwnItem {
		id: id.to_owned(),
		stage,
		update: update(&format!("Mine {id}")),
		question: question.map(str::to_owned),
	}
}

fn followed(id: &str, body: &str) -> Notification {
	Notification {
		recipient: "v-1".to_owned(),
		item_id: id.to_owned(),
		status: PublicStatus::UnderReview,
		update: OutboundUpdate {
			body: body.to_owned(),
			..update(&format!("Followed [redacted] {id}"))
		},
	}
}

pub(crate) fn snapshot(feed: StatusFeed) -> PortalSnapshot {
	PortalSnapshot {
		organization: "alice".to_owned(),
		project_slug: "pocketbook".to_owned(),
		project_name: "Pocketbook".to_owned(),
		description: String::new(),
		visibility: RepositoryVisibility::Private,
		feed,
		voted: Vec::new(),
		threads: BTreeMap::new(),
		own: Vec::new(),
		updates: Vec::new(),
		maintains: false,
	}
}

/// Carol, who signed in with GitHub.
pub(crate) fn carol() -> SessionUser {
	SessionUser {
		github_id: 303,
		github_login: "carol".to_owned(),
		github_avatar_url: Some("https://avatars.example/carol".to_owned()),
		plan_tier: "free".to_owned(),
	}
}

/// The sections of `snapshot`'s page as `visitor` sees them.
fn rendered(snapshot: &PortalSnapshot, visitor: Option<&SessionUser>) -> String {
	let page = Portal {
		snapshot,
		visitor,
		answer: &Answer::Nothing,
	}
	.page();

	crate::site::tests::document(page, PORTAL)
}

/// Where in `html` each of `parts` starts.
fn order<const N: usize>(html: &str, parts: [&str; N]) -> [usize; N] {
	parts.map(|part| html.find(part).expect(part))
}

#[test]
fn the_hero_counts_every_status() {
	let mut snapshot = snapshot(StatusFeed {
		roadmap: vec![
			entry("fb-1", PublicStatus::UnderReview, ShipWindow::Planned),
			entry("fb-2", PublicStatus::InProgress, ShipWindow::Unscheduled),
			entry("fb-3", PublicStatus::Declined, ShipWindow::Unscheduled),
		],
		shipped: Vec::new(),
	});
	snapshot.description = "Invoicing".to_owned();
	let html = rendered(&snapshot, None);

	for expected in [
		"<title>Pocketbook feedback — monochange</title>",
		"<p class=\"portal-lede\">Invoicing</p>",
		"<dt>Under review</dt><dd>1</dd>",
		"<dt>Planned</dt><dd>0</dd>",
		"<dt>In progress</dt><dd>1</dd>",
		"<dt>Shipped</dt><dd>0</dd>",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	assert!(!html.contains("portal-hero-banner"), "{html}");
	assert!(!html.contains("portal-maintainer-bar"), "{html}");
}

#[test]
fn a_signed_out_visitor_is_invited_to_sign_in_where_they_would_act() {
	let html = rendered(
		&snapshot(StatusFeed {
			roadmap: vec![entry(
				"fb-1",
				PublicStatus::UnderReview,
				ShipWindow::Planned,
			)],
			shipped: Vec::new(),
		}),
		None,
	);

	for anchor in ["share", "yours", "item-fb-1"] {
		let link = format!("href=\"/login?next=%2Fp%2Falice%2Fpocketbook%23{anchor}\"");
		assert!(html.contains(&link), "missing {link}: {html}");
	}

	assert!(html.contains("Sign in to follow what you share"), "{html}");
	assert!(!html.contains("<form"), "{html}");
	assert!(!html.contains(crate::scripts::minified_editor()), "{html}");
}

#[test]
fn only_the_visitor_sees_their_name() {
	let snapshot = snapshot(StatusFeed::default());
	let html = rendered(&snapshot, Some(&carol()));

	assert!(html.contains("<b>@carol</b>"), "{html}");
	assert!(html.contains("Your name stays private here"), "{html}");
	assert!(
		html.contains("<img src=\"https://avatars.example/carol\" alt=\"\""),
		"{html}"
	);
	assert!(html.contains("What you share appears here"), "{html}");
	assert!(html.contains(crate::scripts::minified_editor()), "{html}");

	let without_picture = SessionUser {
		github_avatar_url: None,
		..carol()
	};
	let html = rendered(&snapshot, Some(&without_picture));
	assert!(
		html.contains("<span class=\"portal-viewer-initial\" aria-hidden=\"true\">C</span>"),
		"{html}"
	);
}

#[test]
fn a_question_moves_the_visitors_items_first() {
	let mut snapshot = snapshot(StatusFeed::default());
	snapshot.own = vec![
		own("fb-7", Stage::Voting, None),
		own("fb-6", Stage::Discussing, Some("What about [redacted]?")),
	];
	let html = rendered(&snapshot, Some(&carol()));

	for expected in [
		"The team asked you a question about your feedback.",
		"href=\"#yours-fb-6\"",
		"<span class=\"sr-only\">, needs your answer</span>",
		"We have a question",
		"<p>What about <span class=\"redaction\" title=\"Hidden from public view\">redacted</span>?</p>",
		"action=\"/p/alice/pocketbook/items/fb-6/answer\" data-parts=\"yours item-fb-6\"",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	assert!(order(&html, ["id=\"yours\"", "id=\"share\"", "id=\"roadmap\""]).is_sorted());
	assert!(order(&html, ["id=\"yours-fb-6\"", "id=\"yours-fb-7\""]).is_sorted());

	snapshot
		.own
		.push(own("fb-8", Stage::Discussing, Some("Which browser?")));
	let html = rendered(&snapshot, Some(&carol()));
	assert!(
		html.contains("The team asked you 2 questions about your feedback."),
		"{html}"
	);
	assert!(html.contains(", need your answer"), "{html}");

	// Without a question the visitor's items come last.
	snapshot.own.truncate(1);
	let html = rendered(&snapshot, Some(&carol()));
	assert!(order(&html, ["id=\"share\"", "id=\"roadmap\"", "id=\"yours\""]).is_sorted());
}

#[test]
fn each_followed_item_shows_its_newest_update_once() {
	let mut snapshot = snapshot(StatusFeed::default());
	snapshot.own = vec![own("fb-7", Stage::Accepted, None)];
	snapshot.updates = vec![
		// The visitor's own card already says so.
		followed("fb-7", "Accepted and planned"),
		followed("fb-4", "In development"),
		followed("fb-4", "Open for votes"),
		followed("fb-5", "We have a follow-up question"),
	];
	let html = rendered(&snapshot, Some(&carol()));

	assert!(html.contains("Updates on items you follow"), "{html}");
	assert_eq!(html.matches("class=\"portal-update-title\"").count(), 2);
	assert!(html.contains("<span>Now in progress</span>"), "{html}");
	assert!(
		html.contains("<span>We have a follow-up question</span>"),
		"{html}"
	);
	assert!(
		html.contains("href=\"#item-fb-4\">Followed <span"),
		"{html}"
	);
}

#[rstest]
#[case(Stage::Received, Some(0))]
#[case(Stage::Quarantined, Some(0))]
#[case(Stage::Triaging, Some(0))]
#[case(Stage::Discussing, Some(1))]
#[case(Stage::Voting, Some(1))]
#[case(Stage::Accepted, Some(2))]
#[case(Stage::Building, Some(3))]
#[case(Stage::InReview, Some(3))]
#[case(Stage::Merged, Some(3))]
#[case(Stage::Shipped, Some(4))]
#[case(Stage::Declined, None)]
#[case(Stage::Closed, None)]
fn the_tracker_follows_an_item_until_it_ships_or_stops(
	#[case] stage: Stage,
	#[case] step: Option<usize>,
) {
	assert_eq!(tracker_step(stage), step);
	let html = tracker(stage).to_html_string();

	let Some(step) = step else {
		assert!(html.starts_with("<p class=\"portal-closed\">"), "{html}");
		return;
	};

	assert_eq!(html.matches("data-state=\"done\"").count(), step);
	assert_eq!(html.matches("data-state=\"next\"").count(), 4 - step);
	assert!(
		html.contains(&format!(
			"data-state=\"current\" aria-current=\"step\"><span>{} · {} of 5</span>",
			TRACKER_STEPS[step],
			step + 1
		)),
		"{html}"
	);
}

#[test]
fn shared_portal_links_describe_the_project_then_invite() {
	let invitation =
		"Share bugs and ideas with the Pocketbook team and follow them until they ship.";

	for (text, expected) in [
		("  ", invitation.to_owned()),
		("Invoicing", format!("Pocketbook — Invoicing. {invitation}")),
		(
			"Invoicing for teams!",
			format!("Pocketbook — Invoicing for teams! {invitation}"),
		),
	] {
		assert_eq!(description("Pocketbook", text), expected);
	}
}

#[tokio::test]
async fn anyone_reads_a_portal_and_its_maintainer_sees_the_console() {
	let state = project_state(None).await;
	receive(
		&state,
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;

	let page = open(&state, PORTAL, Principal::Anonymous).await;
	assert_eq!(page.status, StatusCode::OK);
	assert!(page.html.contains("Dark mode for invoices"));
	assert!(!page.html.contains("Open the feedback console"));

	let page = open(&state, PORTAL, browser(1)).await;
	assert!(
		page.html.contains(
			"<a href=\"/projects/alice/projects/pocketbook/feedback\">Open the feedback console</a>"
		),
		"{}",
		page.html
	);
	assert!(page.html.contains("portal-viewer-role\">Maintainer<"));
}

#[tokio::test]
async fn sharing_shows_where_to_follow_it() {
	let state = project_state(None).await;
	let shared = submit(
		&state,
		&format!("{PORTAL}/share"),
		&[
			("kind", "feature_request"),
			("description", "**Dark** mode for invoices"),
		],
		browser(2),
	)
	.await;

	assert_eq!(shared.status, StatusCode::SEE_OTHER);
	assert_eq!(shared.location(), format!("{PORTAL}?shared=fb-1#yours"));

	let page = open(&state, shared.location(), browser(2)).await;
	assert!(
		page.html
			.contains("Thanks! It's filed as fb-1. Follow it under <strong>Yours</strong>."),
		"{}",
		page.html
	);
	assert!(page.html.contains("id=\"yours-fb-1\""), "{}", page.html);

	// The address alone doesn't make someone else's item theirs.
	for item in ["fb-9", "nothing%20yet"] {
		let page = open(&state, &format!("{PORTAL}?shared={item}"), browser(2)).await;
		assert!(!page.html.contains("It's filed as"), "{item}");
	}
}

#[tokio::test]
async fn refused_feedback_keeps_what_the_visitor_wrote() {
	let state = project_state(None).await;
	let empty = submit(
		&state,
		&format!("{PORTAL}/share"),
		&[("kind", "feature_request"), ("description", "  ")],
		browser(2),
	)
	.await;
	assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		empty
			.html
			.contains("<p class=\"form-error\" role=\"alert\">The description is empty.</p>"),
		"{}",
		empty.html
	);

	let unknown = submit(
		&state,
		&format!("{PORTAL}/share"),
		&[("description", "Nice <work>")],
		browser(2),
	)
	.await;
	assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(unknown.html.contains("Choose a bug or an idea."));
	assert!(
		unknown.html.contains(">Nice &lt;work&gt;</textarea>"),
		"{}",
		unknown.html
	);
}

#[tokio::test]
async fn a_vote_can_be_given_once_and_taken_back() {
	let state = project_state(None).await;
	let item = receive(
		&state,
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;
	let path = format!("{PORTAL}/items/{item}/vote");

	let voted = submit(&state, &path, &[("on", "true")], browser(2)).await;
	assert_eq!(voted.status, StatusCode::SEE_OTHER);
	assert_eq!(voted.location(), format!("{PORTAL}#item-{item}"));
	let page = open(&state, PORTAL, browser(2)).await;
	assert!(
		page.html.contains(
			"aria-pressed=\"true\" aria-label=\"Vote for Dark mode for invoices (1 vote)\""
		),
		"{}",
		page.html
	);

	let again = submit(&state, &path, &[("on", "true")], browser(2)).await;
	assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		again
			.html
			.contains("<div id=\"vote-failure\"><p class=\"form-error\""),
		"{}",
		again.html
	);

	let retracted = submit(&state, &path, &[("on", "false")], browser(2)).await;
	assert_eq!(retracted.status, StatusCode::SEE_OTHER);
	let page = open(&state, PORTAL, browser(2)).await;
	assert!(page.html.contains("(0 votes)"), "{}", page.html);
}

#[tokio::test]
async fn a_comment_joins_the_items_discussion() {
	let state = project_state(None).await;
	let item = receive(
		&state,
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;
	let path = format!("{PORTAL}/items/{item}/comment");
	let commented = submit(&state, &path, &[("body", "Yes please")], browser(2)).await;

	assert_eq!(commented.status, StatusCode::SEE_OTHER);
	assert_eq!(
		commented.location(),
		format!("{PORTAL}?commented={item}#item-{item}")
	);
	let page = open(&state, commented.location(), browser(2)).await;
	assert!(
		page.html.contains("<b>Someone else</b><p>Yes please</p>"),
		"{}",
		page.html
	);
	assert!(page.html.contains("Comment posted."), "{}", page.html);
	assert!(
		page.part(&format!("id=\"thread-{item}\""), ">")
			.contains("open")
	);

	let empty = submit(&state, &path, &[("body", " ")], browser(2)).await;
	assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(empty.html.contains("role=\"alert\""), "{}", empty.html);
	assert!(!empty.html.contains("Comment posted."), "{}", empty.html);
}

#[tokio::test]
async fn an_answer_reaches_the_team() {
	let state = project_state(None).await;
	submit(
		&state,
		&format!("{PORTAL}/share"),
		&[
			("kind", "feature_request"),
			("description", "Dark mode for invoices"),
		],
		browser(2),
	)
	.await;
	let path = format!("{PORTAL}/items/fb-1/answer");

	let empty = submit(&state, &path, &[("body", "")], browser(2)).await;
	assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		empty
			.part("id=\"yours-fb-1\"", "<form")
			.contains("role=\"alert\""),
		"{}",
		empty.html
	);

	let answered = submit(&state, &path, &[("body", "Reading at night")], browser(2)).await;
	assert_eq!(answered.location(), format!("{PORTAL}?answered=fb-1#yours"));
	let page = open(&state, answered.location(), browser(2)).await;
	assert!(
		page.html.contains("Sent. The team sees it now"),
		"{}",
		page.html
	);
	assert!(page.html.contains("Reading at night"), "{}", page.html);
}

#[tokio::test]
async fn only_a_signed_in_visitor_on_the_site_can_change_anything() {
	let state = project_state(None).await;
	let item = receive(
		&state,
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;

	for (form, fields, anchor) in [
		(
			"share".to_owned(),
			&[("kind", "bug_report"), ("description", "Broken")][..],
			"share".to_owned(),
		),
		(
			format!("items/{item}/vote"),
			&[("on", "true")],
			format!("item-{item}"),
		),
		(
			format!("items/{item}/comment"),
			&[("body", "Hi")],
			format!("item-{item}"),
		),
		(
			format!("items/{item}/answer"),
			&[("body", "Hi")],
			"yours".to_owned(),
		),
	] {
		let path = format!("{PORTAL}/{form}");
		let signed_out = submit(&state, &path, fields, Principal::Anonymous).await;
		assert_eq!(signed_out.status, StatusCode::SEE_OTHER, "{form}");
		assert_eq!(
			signed_out.location(),
			format!("/login?next=%2Fp%2Falice%2Fpocketbook%23{anchor}")
		);

		let elsewhere = submit_from(
			&state,
			Some("https://evil.example"),
			&path,
			fields,
			browser(2),
		)
		.await;
		assert_eq!(elsewhere.status, StatusCode::FORBIDDEN, "{form}");
	}

	let page = open(&state, PORTAL, Principal::Anonymous).await;
	assert!(page.html.contains("(0 votes)"), "{}", page.html);
	assert!(!page.html.contains("Broken"), "{}", page.html);
}

#[tokio::test]
async fn a_draft_finds_similar_requests_and_previews_as_markdown() {
	let state = project_state(None).await;
	let item = receive(
		&state,
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;
	let similar = submit(
		&state,
		&format!("{PORTAL}/similar"),
		&[("text", "dark mode invoices")],
		browser(2),
	)
	.await;
	assert_eq!(similar.status, StatusCode::OK);
	assert!(
		similar.html.contains(&format!(
			"<a href=\"#item-{item}\">Dark mode for invoices</a>"
		)),
		"{}",
		similar.html
	);

	let preview = |text: String| {
		let state = state.clone();
		async move {
			submit(
				&state,
				&format!("{PORTAL}/preview"),
				&[("text", &text)],
				browser(2),
			)
			.await
		}
	};
	let shown = preview("**Hi**".to_owned()).await;
	assert_eq!(shown.status, StatusCode::OK);
	assert!(shown.html.contains("<strong>Hi</strong>"), "{}", shown.html);

	let too_long = "a".repeat(monochange_app_feedback::submission::MAX_DESCRIPTION_CHARS + 1);
	let refused = preview(too_long).await;
	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(refused.html, "That's longer than feedback can be.");
}

#[tokio::test]
async fn an_unknown_or_unreadable_portal_says_so() {
	let state = project_state(None).await;
	let missing = open(&state, "/p/alice/missing", Principal::Anonymous).await;
	assert_eq!(missing.status, StatusCode::NOT_FOUND);
	assert!(
		missing.html.contains("This feedback portal doesn't exist."),
		"{}",
		missing.html
	);

	break_table(&state, "projects").await;
	let broken = open(&state, PORTAL, Principal::Anonymous).await;
	assert_eq!(broken.status, StatusCode::SERVICE_UNAVAILABLE);
	assert!(
		broken.html.contains("Please reload the page to try again."),
		"{}",
		broken.html
	);
	assert!(!broken.html.contains("no such table"), "{}", broken.html);

	let similar = submit(
		&state,
		&format!("{PORTAL}/similar"),
		&[("text", "dark mode invoices")],
		browser(2),
	)
	.await;
	assert_eq!(similar.status, StatusCode::SERVICE_UNAVAILABLE);
}
