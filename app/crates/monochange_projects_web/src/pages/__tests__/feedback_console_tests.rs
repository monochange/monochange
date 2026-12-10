//! The console explains every item state a maintainer can meet.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use monochange_app_feedback::DiscussionMessage;
use monochange_app_feedback::FeedbackSubmission;
use monochange_app_feedback::MaintainerDecision;
use monochange_app_feedback::PageContext;
use monochange_app_feedback::RepositoryVisibility;
use monochange_app_feedback::SubmitterIdentity;
use monochange_app_feedback::TriageReport;
use monochange_app_feedback::VotingRules;
use monochange_projects::server_fns::feedback::console_actions;

use super::*;
use crate::tests::render;

fn console(visibility: RepositoryVisibility, items: Vec<ConsoleItem>) -> ConsoleView {
	ConsoleView {
		organization: "alice".to_owned(),
		project_name: "Pocketbook".to_owned(),
		project_slug: "pocketbook".to_owned(),
		visibility,
		acceptance_threshold: 3,
		shared_compute: false,
		repositories: vec!["alice/web".to_owned(), "alice/api".to_owned()],
		items,
	}
}

async fn render_console(view: ConsoleView) -> String {
	Box::pin(render(move || {
		view! { <ConsoleContent view=view.clone() act=ServerAction::new() reply=ServerAction::new() tasks=TaskActions::new() /> }
	}))
	.await
}

/// An accepted bug that triage couldn't reproduce, decided without an
/// override, still waiting for its issue.
fn accepted_bug() -> ConsoleItem {
	let mut item = FeedbackItem::new(
		"fb-1".to_owned(),
		FeedbackSubmission {
			kind: FeedbackKind::BugReport,
			description: "Totals are wrong".to_owned(),
			page: Some(PageContext {
				route: "/invoices".to_owned(),
				app_version: None,
				locale: None,
				element: None,
			}),
			attachments: Vec::new(),
			submitter: SubmitterIdentity {
				anonymous_id: "v-1".to_owned(),
				email: None,
			},
			app_slug: "portal".to_owned(),
		},
		VotingRules::default(),
	);
	item.stage = Stage::Accepted;
	item.triage = Some(TriageReport {
		classification: FeedbackKind::BugReport,
		reproduction: ReproductionOutcome::NotReproduced {
			reasons: vec!["Totals matched".to_owned()],
		},
		questions: Vec::new(),
		findings: Vec::new(),
		product_summary: "Invoice totals are wrong".to_owned(),
	});
	item.decision = Some(MaintainerDecision {
		maintainer: "alice".to_owned(),
		rationale: "Confirmed by support".to_owned(),
		override_vote_threshold: None,
	});
	item.discussion.push(DiscussionMessage {
		author: Actor::System,
		body: "Moved to accepted".to_owned(),
		attachments: Vec::new(),
		held: false,
	});
	let actions = console_actions(&item);
	ConsoleItem {
		item,
		portal_title: Some("Invoice totals are wrong".to_owned()),
		redacted: Vec::new(),
		withheld: None,
		actions,
		similar: Vec::new(),
		tasks: Vec::new(),
		shareable: false,
	}
}

#[test]
fn every_stage_has_a_label() {
	let labels = [
		Stage::Received,
		Stage::Quarantined,
		Stage::Triaging,
		Stage::Discussing,
		Stage::Voting,
		Stage::Accepted,
		Stage::Declined,
		Stage::Building,
		Stage::InReview,
		Stage::Merged,
		Stage::Shipped,
		Stage::Closed,
	]
	.map(stage_label);
	assert_eq!(
		labels,
		[
			"received",
			"quarantined",
			"triaging",
			"discussing",
			"voting",
			"accepted",
			"declined",
			"building",
			"in review",
			"merged",
			"shipped",
			"closed",
		]
	);
}

#[tokio::test]
async fn an_empty_public_project_explains_what_users_see() {
	let html = render_console(console(RepositoryVisibility::Public, Vec::new())).await;
	assert!(
		html.contains("Every repository in this project is public"),
		"{html}"
	);
	assert!(html.contains("No feedback yet."), "{html}");
}

#[tokio::test]
async fn accepted_items_offer_an_issue_in_any_connected_repository() {
	let entry = accepted_bug();
	assert!(entry.actions.contains(&ConsoleAction::CreateIssue));
	let html = render_console(console(RepositoryVisibility::Private, vec![entry])).await;
	for expected in [
		"Create GitHub issue",
		"<option value=\"alice/web\">",
		"<option value=\"alice/api\">",
		"Not reproduced: ",
		"Totals matched",
		"Route /invoices",
		"Decided by @alice: Confirmed by support",
		"System",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}
	assert!(!html.contains("threshold overridden"));
}

#[tokio::test]
async fn issued_items_can_be_built_by_the_repository_agent() {
	let mut entry = accepted_bug();
	entry.item.issue = Some(monochange_app_feedback::IssueRef {
		repository: Some("alice/web".to_owned()),
		number: 9,
		url: None,
	});
	entry.actions = console_actions(&entry.item);
	let html = render_console(console(RepositoryVisibility::Private, vec![entry.clone()])).await;
	for expected in [
		"Build with an agent",
		"value=\"build_with_agent\"",
		"Runs the agent workflow in <code>alice/web</code>",
		"never merges on its own",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	entry.item.stage = Stage::Building;
	entry.actions = console_actions(&entry.item);
	let html = render_console(console(RepositoryVisibility::Private, vec![entry])).await;
	assert!(
		html.contains("An agent is building this; its pull request moves it to review"),
		"{html}"
	);
	assert!(!html.contains("Build with an agent"), "{html}");
}

#[tokio::test]
async fn only_public_projects_can_turn_on_shared_compute() {
	let html = render_console(console(RepositoryVisibility::Private, Vec::new())).await;
	assert!(
		html.contains("Shared tasks need every repository in this project to be public"),
		"{html}"
	);
	assert!(!html.contains("Turn on"), "{html}");

	let html = render_console(console(RepositoryVisibility::Public, Vec::new())).await;
	assert!(html.contains("Experimental"), "{html}");
	assert!(html.contains("Turn on"), "{html}");
	assert!(html.contains("name=\"enabled\" value=\"true\""), "{html}");

	let mut enabled = console(RepositoryVisibility::Public, Vec::new());
	enabled.shared_compute = true;
	let html = render_console(enabled).await;
	assert!(html.contains("Turn off"), "{html}");
	assert!(html.contains("name=\"enabled\" value=\"false\""), "{html}");
	// A project that turned private can still turn it off.
	let mut private = console(RepositoryVisibility::Private, Vec::new());
	private.shared_compute = true;
	assert!(render_console(private).await.contains("Turn off"));
}

fn shared(id: &str, state: &str, reasons: &[&str], withdrawable: bool) -> ConsoleTask {
	ConsoleTask {
		id: id.to_owned(),
		title: format!("Round totals {id}"),
		check: "cargo test totals".to_owned(),
		state: state.to_owned(),
		reasons: reasons.iter().map(|reason| (*reason).to_owned()).collect(),
		withdrawable,
	}
}

#[tokio::test]
async fn shared_tasks_show_their_state_and_screening_reasons() {
	let mut entry = accepted_bug();
	entry.shareable = true;
	entry.tasks = vec![
		shared(
			"task-4",
			"Rejected by screening",
			&["the check command can't be empty"],
			true,
		),
		shared("task-3", "Withdrawn", &[], false),
		shared("task-2", "No longer listed", &[], true),
		shared("task-1", "Listed until 2 November 2026", &[], true),
	];
	let html = render_console(console(RepositoryVisibility::Public, vec![entry])).await;
	for expected in [
		"Contributor tasks",
		"task-4 · Rejected by screening · cargo test totals",
		"the check command can't be empty",
		"task-3 · Withdrawn",
		"task-2 · No longer listed",
		"task-1 · Listed until 2 November 2026",
		"Share with contributors",
		"name=\"acceptance\"",
		"value=\"Invoice totals are wrong\"",
		"name=\"task\" value=\"task-1\"",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}
	// A withdrawn task can't be withdrawn again.
	assert!(!html.contains("name=\"task\" value=\"task-3\""), "{html}");
}

#[tokio::test]
async fn items_without_tasks_or_a_share_form_show_no_task_block() {
	let html = render_console(console(RepositoryVisibility::Public, vec![accepted_bug()])).await;
	assert!(!html.contains("Contributor tasks"), "{html}");

	let mut entry = accepted_bug();
	entry.tasks = vec![shared("task-1", "Withdrawn", &[], false)];
	let html = render_console(console(RepositoryVisibility::Public, vec![entry])).await;
	assert!(html.contains("Contributor tasks"), "{html}");
	assert!(!html.contains("Share with contributors"), "{html}");
}

#[tokio::test]
async fn reproduced_outcomes_list_each_reproduction_step() {
	let html = render(move || {
		view! {
			<ReproductionView outcome=ReproductionOutcome::Reproduced {
				steps: vec!["Open invoices".to_owned(), "Compare totals".to_owned()],
			} />
		}
	})
	.await;
	assert!(html.contains("Reproduced"), "{html}");
	assert!(html.contains("<li>Open invoices</li>"), "{html}");
	assert!(html.contains("<li>Compare totals</li>"), "{html}");
}

#[test]
fn each_decision_confirms_itself_in_a_few_words() {
	for (action, message) in [
		("accept", "Accepted · now planned"),
		("decline", "Declined · the reporter sees why"),
		("duplicate", "Folded in as a duplicate"),
		("edit_summary", "Public title saved"),
		("open_voting", "Voting is open"),
		("create_issue", "GitHub issue created"),
		("build_with_agent", "Agent build started"),
		("resume", "Triage is running again"),
		("close", "Closed"),
		("something_else", "Saved"),
	] {
		assert_eq!(decision_message(action), message);
	}
}
