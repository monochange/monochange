//! Anyone reads a portal; GitHub accounts share, vote, answer, and follow
//! their feedback.

#![allow(clippy::disallowed_methods)]

use monochange_app_api::AppState;
use monochange_app_db::sql;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::RepositoryVisibility;
use monochange_app_feedback::Stage;
use monochange_shared::SessionUser;

use super::Member;
use super::PortalSnapshot;
use super::navigation_sign_in_path;
use super::portal_path;
use super::portal_reply;
use super::portal_sign_in_path;
use super::portal_view;
use super::portal_vote;
use super::preview_markdown;
use super::share_feedback;
use super::similar_requests;
use crate::server_fns::feedback::ConsoleAction;
use crate::server_fns::feedback::Decision;
use crate::server_fns::feedback::feedback_action;
use crate::tests::feedback::account;
use crate::tests::feedback::project;
use crate::tests::feedback::state;
use crate::tests::feedback::submit;

/// One of the fixture's accounts, on Alice's portal.
struct Visitor {
	id: i32,
	account: SessionUser,
}

impl Visitor {
	fn new(id: i32) -> Self {
		Self {
			id,
			account: account(id),
		}
	}

	fn member(&self) -> Member<'_> {
		Member {
			user_id: self.id,
			account: &self.account,
		}
	}

	async fn view(&self, state: &AppState) -> PortalSnapshot {
		portal_view(state, Some(self.member()), "alice", "pocketbook")
			.await
			.unwrap()
			.unwrap()
	}

	async fn share(&self, state: &AppState, kind: &str, text: &str) -> Result<String, String> {
		share_feedback(state, self.member(), "alice", "pocketbook", kind, text)
			.await
			.map_err(|refusal| refusal.to_string())
	}

	async fn vote(&self, state: &AppState, item: &str, on: bool) -> Result<(), String> {
		portal_vote(state, self.member(), "alice", "pocketbook", item, on)
			.await
			.map_err(|refusal| refusal.to_string())
	}
}

#[tokio::test]
async fn anyone_reads_a_portal_without_an_account() {
	let state = state().await;
	submit(
		&state,
		"v-1",
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;
	let snapshot = portal_view(&state, None, "alice", "pocketbook")
		.await
		.unwrap()
		.unwrap();
	assert_eq!(snapshot.project_name, "Pocketbook");
	assert_eq!(snapshot.description, "Invoicing");
	assert_eq!(snapshot.visibility, RepositoryVisibility::Private);
	assert!(snapshot.voted.is_empty() && snapshot.own.is_empty() && snapshot.updates.is_empty());

	assert!(
		portal_view(&state, None, "alice", "missing")
			.await
			.unwrap()
			.is_none()
	);
	assert_eq!(portal_path("alice", "pocketbook"), "/p/alice/pocketbook");
	assert_eq!(
		portal_sign_in_path("alice", "pocketbook", "roadmap"),
		"/login?next=%2Fp%2Falice%2Fpocketbook%23roadmap"
	);
	assert_eq!(
		navigation_sign_in_path("/p/alice/pocketbook"),
		"/login?next=%2Fp%2Falice%2Fpocketbook"
	);
	assert_eq!(navigation_sign_in_path("/install"), "/login");
	assert_eq!(navigation_sign_in_path("/"), "/login");
}

#[tokio::test]
async fn an_unknown_project_takes_no_feedback() {
	let state = state().await;
	let carol = Visitor::new(3);
	let missing = "That project doesn't exist.";

	let shared = share_feedback(
		&state,
		carol.member(),
		"alice",
		"missing",
		"bug_report",
		"Hi",
	)
	.await;
	assert_eq!(shared.unwrap_err().to_string(), missing);
	let voted = portal_vote(&state, carol.member(), "alice", "missing", "fb-1", true).await;
	assert_eq!(voted.unwrap_err().to_string(), missing);
	let replied = portal_reply(&state, carol.member(), "alice", "missing", "fb-1", "Hi").await;
	assert_eq!(replied.unwrap_err().to_string(), missing);
}

#[tokio::test]
async fn one_account_is_one_pseudonymous_voter_per_project() {
	let state = state().await;
	let id = submit(
		&state,
		"v-1",
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;
	let public = monochange_app_api::feedback::public_project(&state, "alice", "pocketbook")
		.await
		.unwrap()
		.unwrap();
	let voter = monochange_app_api::feedback::account_viewer_id(
		&state.jwt_secret,
		"github",
		303,
		public.project.id,
	);

	// Carol votes twice; the second vote is the same account's.
	let carol = Visitor::new(3);
	carol.vote(&state, &id, true).await.unwrap();
	assert!(carol.vote(&state, &id, true).await.is_err());

	let feedback = monochange_app_api::feedback::load(&state, &public.scope)
		.await
		.unwrap();
	let item = &feedback.service.items()[0];
	assert_eq!(item.votes.total(), 1);
	assert!(item.votes.has_voted(&voter));
	assert!(!voter.contains("303") && !voter.contains("carol"));

	let snapshot = carol.view(&state).await;
	assert_eq!(snapshot.voted, [id]);
}

#[tokio::test]
async fn sharing_files_an_item_the_visitor_can_follow() {
	let state = state().await;
	let carol = Visitor::new(3);
	let shared = carol
		.share(&state, "feature_request", "**Dark** mode for invoices")
		.await;
	assert_eq!(shared.as_deref(), Ok("fb-1"));
	assert_eq!(
		carol.share(&state, "praise", "Nice").await,
		Err("Choose a bug or an idea.".to_owned())
	);
	assert_eq!(
		carol.share(&state, "bug_report", "  ").await,
		Err("The description is empty.".to_owned())
	);

	let snapshot = carol.view(&state).await;
	assert_eq!(snapshot.own.len(), 1);
	let own = &snapshot.own[0];
	assert_eq!(own.id, "fb-1");
	assert_eq!(own.stage, Stage::Discussing);
	assert_eq!(own.update.title, "Dark mode for invoices");
	assert!(own.question.as_deref().unwrap().contains("What outcome"));

	assert!(snapshot.threads.contains_key("fb-1"));

	// Someone else sees the request on the roadmap but not as theirs.
	let theirs = Visitor::new(4).view(&state).await;
	assert!(theirs.own.is_empty());
	assert_eq!(theirs.feed.roadmap.len(), 1);
}

#[tokio::test]
async fn answering_the_question_opens_voting_and_updates_follow() {
	let state = state().await;
	let carol = Visitor::new(3);
	carol
		.share(&state, "feature_request", "Dark mode for invoices")
		.await
		.unwrap();
	portal_reply(
		&state,
		carol.member(),
		"alice",
		"pocketbook",
		"fb-1",
		"Follow the system theme",
	)
	.await
	.unwrap();

	// Another visitor votes, then changes their mind, then votes again.
	let dave = Visitor::new(4);

	for on in [true, false, true] {
		dave.vote(&state, "fb-1", on).await.unwrap();
	}

	assert!(
		dave.vote(&state, "fb-1", true)
			.await
			.unwrap_err()
			.ends_with("has already voted.")
	);

	// The maintainer accepts; both subscribers hear about it.
	let popular = Decision {
		override_rationale: Some("Popular".to_owned()),
		..Decision::default()
	};
	feedback_action(&state, project(1), "fb-1", ConsoleAction::Accept, &popular)
		.await
		.unwrap();

	for visitor in [&carol, &dave] {
		let snapshot = visitor.view(&state).await;
		assert_eq!(snapshot.updates[0].update.body, "Accepted and planned");
	}

	assert_eq!(dave.view(&state).await.voted, ["fb-1"]);
}

#[tokio::test]
async fn similar_requests_are_offered_before_filing() {
	let state = state().await;
	submit(
		&state,
		"v-1",
		FeedbackKind::FeatureRequest,
		"Dark mode for invoices",
	)
	.await;
	let matches = similar_requests(&state, "alice", "pocketbook", "dark mode invoices")
		.await
		.unwrap();
	assert_eq!(matches[0].id, "fb-1");
	assert!(
		similar_requests(&state, "alice", "missing", "dark")
			.await
			.unwrap()
			.is_empty()
	);
}

#[test]
fn previews_render_markdown_within_the_size_limit() {
	let html = preview_markdown("**Hi**").unwrap();
	assert_eq!(html.trim(), "<p><strong>Hi</strong></p>");
	let long = "x".repeat(monochange_app_feedback::submission::MAX_DESCRIPTION_CHARS + 1);
	assert_eq!(
		preview_markdown(&long).unwrap_err().to_string(),
		"That's longer than feedback can be."
	);
}

#[tokio::test]
async fn storage_failures_are_reported_politely() {
	let state = state().await;
	sql::query("DROP TABLE project_feedback")
		.execute(&state.db)
		.await
		.unwrap();
	let error = portal_view(&state, None, "alice", "pocketbook")
		.await
		.unwrap_err();
	assert_eq!(
		error.to_string(),
		"Feedback couldn't be saved. Please try again."
	);
}
