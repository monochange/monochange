//! The maintainer console, as its forms and their answers reach a maintainer.

#![allow(clippy::disallowed_methods)]

use httpmock::Method::GET;
use httpmock::Method::POST;
use httpmock::MockServer;
use monochange_app_api::sessions::Principal;
use monochange_app_feedback::DiscussionMessage;
use monochange_app_feedback::FeedbackItem;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::FeedbackSubmission;
use monochange_app_feedback::MaintainerDecision;
use monochange_app_feedback::PageContext;
use monochange_app_feedback::ReproductionOutcome;
use monochange_app_feedback::SubmitterIdentity;
use monochange_app_feedback::TriageReport;
use monochange_app_feedback::VotingRules;
use rstest::rstest;

use super::*;
use crate::server_fns::feedback::ConsoleItem;
use crate::server_fns::feedback::console_actions;
use crate::site::tests::break_table;
use crate::site::tests::browser;
use crate::site::tests::change_feedback;
use crate::site::tests::document;
use crate::site::tests::open;
use crate::site::tests::project_state;
use crate::site::tests::receive;
use crate::site::tests::submit;

pub(crate) const PATH: &str = "/projects/alice/projects/pocketbook/feedback";

/// The console of a project of alice's with `items`.
pub(crate) fn console(visibility: RepositoryVisibility, items: Vec<ConsoleItem>) -> ConsoleView {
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

/// An accepted bug that triage couldn't reproduce, decided without an
/// override, still waiting for its issue.
pub(crate) fn accepted_bug() -> ConsoleItem {
	let mut item = FeedbackItem::new(
		"fb-1".to_owned(),
		FeedbackSubmission {
			kind: FeedbackKind::BugReport,
			description: "Totals are wrong".to_owned(),
			page: Some(PageContext {
				app: None,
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
		author: monochange_app_feedback::Actor::System,
		body: "Moved to accepted".to_owned(),
		attachments: Vec::new(),
		held: false,
	});

	at_stage(
		ConsoleItem {
			item,
			portal_title: Some("Invoice totals are wrong".to_owned()),
			redacted: Vec::new(),
			withheld: None,
			actions: Vec::new(),
			similar: Vec::new(),
			tasks: Vec::new(),
			shareable: false,
		},
		Stage::Accepted,
	)
}

/// `entry` once it reached `stage`, with the decisions the stage allows.
pub(crate) fn at_stage(mut entry: ConsoleItem, stage: Stage) -> ConsoleItem {
	entry.item.stage = stage;
	entry.actions = console_actions(&entry.item);

	entry
}

/// Stands in for GitHub: installation tokens, issues, and the head of
/// `alice/one`.
fn github_api(github: &MockServer) {
	github.mock(|when, then| {
		when.method(POST).path_includes("/access_tokens");
		then.status(201)
			.json_body(serde_json::json!({ "token": "t" }));
	});
	github.mock(|when, then| {
		when.method(POST).path("/repos/alice/one/issues");
		then.status(201).json_body(serde_json::json!({
			"number": 9,
			"html_url": "https://github.com/alice/one/issues/9",
		}));
	});
	github.mock(|when, then| {
		when.method(GET).path("/repos/alice/one");
		then.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	github.mock(|when, then| {
		when.method(GET).path("/repos/alice/one/git/ref/heads/main");
		then.json_body(serde_json::json!({
			"object": { "sha": "0123456789abcdef0123456789abcdef01234567" }
		}));
	});
}

#[tokio::test]
async fn only_maintainers_see_the_console() {
	let state = project_state(None).await;
	receive(&state, FeedbackKind::BugReport, "Totals are wrong").await;

	for who in [Principal::Anonymous, browser(2)] {
		let page = open(&state, PATH, who).await;

		assert_eq!(page.status, StatusCode::NOT_FOUND);
		assert!(!page.html.contains("Totals are wrong"), "{}", page.html);
	}

	let page = open(&state, PATH, browser(1)).await;
	assert_eq!(page.status, StatusCode::OK);

	for expected in [
		"<title>Feedback · Pocketbook — monochange</title>",
		"Every repository in this project is public",
		"Totals are wrong",
		"href=\"/p/alice/pocketbook\"",
		"id=\"feedback-settings\"",
		"id=\"shared-tasks\"",
	] {
		assert!(
			page.html.contains(expected),
			"missing {expected}: {}",
			page.html
		);
	}
}

#[tokio::test]
async fn an_unreadable_console_asks_to_try_again() {
	let state = project_state(None).await;
	break_table(&state, "projects").await;
	let page = open(&state, PATH, browser(1)).await;

	assert_eq!(page.status, StatusCode::SERVICE_UNAVAILABLE);
	assert!(
		page.html.contains("Feedback couldn't be loaded"),
		"{}",
		page.html
	);
}

#[rstest]
#[case::decide("items/fb-1/close", &[])]
#[case::reply("items/fb-1/reply", &[("body", "Hi")])]
#[case::share("items/fb-1/tasks", &[("title", "Round totals")])]
#[case::withdraw("items/fb-1/tasks/task-1/withdraw", &[])]
#[case::shared_tasks("shared-tasks", &[("enabled", "true")])]
#[case::settings("settings/register", &[("name", "Web")])]
#[tokio::test]
async fn every_form_asks_for_a_session_and_the_maintainer(
	#[case] form: &str,
	#[case] fields: &[(&str, &str)],
) {
	let state = project_state(None).await;
	receive(&state, FeedbackKind::BugReport, "Totals are wrong").await;
	let path = format!("{PATH}/{form}");

	let answer = submit(&state, &path, fields, Principal::Anonymous).await;
	assert_eq!(answer.status, StatusCode::SEE_OTHER);
	assert_eq!(
		answer.location(),
		"/login?next=%2Fprojects%2Falice%2Fprojects%2Fpocketbook%2Ffeedback"
	);

	let answer = submit(&state, &path, fields, browser(2)).await;
	assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.html);
}

#[tokio::test]
async fn a_decision_returns_to_its_card_with_what_it_did() {
	let state = project_state(None).await;
	let id = receive(&state, FeedbackKind::FeatureRequest, "Dark mode").await;
	let card = format!("id=\"item-{id}\"");

	let answer = submit(
		&state,
		&format!("{PATH}/items/{id}/open_voting"),
		&[],
		browser(1),
	)
	.await;
	assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.html);
	let next = answer.location();
	assert_eq!(next, format!("{PATH}?done=open_voting&item={id}#item-{id}"));

	let page = open(&state, next, browser(1)).await;
	let summary = page.part(&card, "</summary>");
	assert!(summary.contains(" open>"), "{summary}");
	assert!(summary.contains("<summary autofocus>"), "{summary}");
	assert!(summary.contains("Voting is open"), "{summary}");
	// Reloading the plain page says nothing about it.
	let page = open(&state, PATH, browser(1)).await;
	assert!(!page.html.contains("Voting is open"), "{}", page.html);

	let answer = submit(
		&state,
		&format!("{PATH}/items/{id}/reply"),
		&[("body", "Coming soon")],
		browser(1),
	)
	.await;
	let page = open(&state, answer.location(), browser(1)).await;
	assert!(page.html.contains("Reply posted"), "{}", page.html);
	assert!(
		page.html.contains("<b>@alice</b><p>Coming soon</p>"),
		"{}",
		page.html
	);
}

#[tokio::test]
async fn a_refused_decision_keeps_what_was_entered() {
	let state = project_state(None).await;
	let id = receive(&state, FeedbackKind::FeatureRequest, "Dark mode").await;
	let item = |action: &str| format!("{PATH}/items/{id}/{action}");
	let card = format!("id=\"item-{id}\"");

	let answer = submit(
		&state,
		&item("accept"),
		&[("rationale", "Most wanted")],
		browser(1),
	)
	.await;
	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		answer
			.part(&card, "</summary>")
			.contains("role=\"alert\">Vote threshold not reached"),
		"{}",
		answer.html
	);
	assert!(
		answer.html.contains("value=\"Most wanted\""),
		"{}",
		answer.html
	);

	let answer = submit(&state, &item("reply"), &[("body", "  ")], browser(1)).await;
	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	let reply = answer.part("class=\"console-reply\"", "</form>");
	assert!(reply.contains("class=\"form-error\""), "{reply}");
	// The reply says why itself, so the card's summary doesn't repeat it.
	assert!(
		!answer
			.part(&card, "</summary>")
			.contains("console-decision-error"),
		"{}",
		answer.html
	);
}

#[tokio::test]
async fn an_accepted_item_becomes_an_issue_and_then_a_shared_task() {
	let github = MockServer::start_async().await;
	github_api(&github);
	let state = project_state(Some(&github)).await;
	let id = receive(&state, FeedbackKind::BugReport, "Totals are wrong").await;
	let item = |action: &str| format!("{PATH}/items/{id}/{action}");
	let task = [
		("title", "Round totals to cents"),
		("acceptance", "Totals match\nA test covers it"),
		("paths", "src/totals/**"),
		("check", "cargo test totals"),
	];

	for (action, fields) in [
		("accept", ("override_rationale", "Money bug")),
		("create_issue", ("repository", "alice/one")),
	] {
		let answer = submit(&state, &item(action), &[fields], browser(1)).await;
		assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.html);
	}

	// Contributors only get tasks once the project shares them. Without the
	// form, the item's card says so.
	let refused = submit(&state, &item("tasks"), &task, browser(1)).await;
	assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		refused
			.part(&format!("id=\"item-{id}\""), "</summary>")
			.contains("console-decision-error"),
		"{}",
		refused.html
	);

	let answer = submit(
		&state,
		&format!("{PATH}/shared-tasks"),
		&[("enabled", "true")],
		browser(1),
	)
	.await;
	assert_eq!(answer.location(), format!("{PATH}#shared-tasks"));

	let answer = submit(&state, &item("tasks"), &task, browser(1)).await;
	assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.html);
	let page = open(&state, answer.location(), browser(1)).await;
	assert!(page.html.contains("Task added"), "{}", page.html);
	assert!(
		page.html.contains("<b>Round totals to cents</b>"),
		"{}",
		page.html
	);

	let withdraw = item("tasks/task-1/withdraw");
	assert!(
		page.html.contains(&format!("action=\"{withdraw}\"")),
		"{}",
		page.html
	);
	let answer = submit(&state, &withdraw, &[], browser(1)).await;
	let page = open(&state, answer.location(), browser(1)).await;
	assert!(page.html.contains("Task withdrawn"), "{}", page.html);

	// Withdrawing it again says why it can't, on the item's card.
	let answer = submit(&state, &withdraw, &[], browser(1)).await;
	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		answer
			.part(&format!("id=\"item-{id}\""), "</summary>")
			.contains("already withdrawn"),
		"{}",
		answer.html
	);
}

#[tokio::test]
async fn a_credential_shows_once_and_never_in_an_address() {
	let state = project_state(None).await;
	let fields = [
		("name", "Customer app"),
		("namespace", "accounts"),
		("surfaces", "web"),
		("origins", "https://example.com"),
	];

	let created = submit(
		&state,
		&format!("{PATH}/settings/register"),
		&fields,
		browser(1),
	)
	.await;
	assert_eq!(created.status, StatusCode::OK, "{}", created.html);
	let credential = created.part("<pre class=\"command-block\"><code>", "</code>");
	assert!(!credential.is_empty());

	let page = open(&state, PATH, browser(1)).await;
	assert!(page.html.contains("Customer app"), "{}", page.html);
	assert!(!page.html.contains(credential), "{}", page.html);

	let id = page.part("settings/revoke_integration/", "\"").to_owned();
	let revoked = submit(
		&state,
		&format!("{PATH}/settings/revoke_integration/{id}"),
		&[],
		browser(1),
	)
	.await;
	assert_eq!(
		revoked.location(),
		format!("{PATH}?done=settings#feedback-settings")
	);
	let page = open(&state, revoked.location(), browser(1)).await;
	assert!(
		page.html.contains("Feedback settings updated."),
		"{}",
		page.html
	);
	assert!(page.html.contains("accounts · Revoked"), "{}", page.html);
}

#[tokio::test]
async fn a_refused_setting_keeps_what_was_entered() {
	let state = project_state(None).await;
	let answer = submit(
		&state,
		&format!("{PATH}/settings/policy"),
		&[
			("automatic", "true"),
			("repository", "alice/two"),
			("daily_limit", "500"),
		],
		browser(1),
	)
	.await;

	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	let form = answer.part(
		"action=\"/projects/alice/projects/pocketbook/feedback/settings/policy\"",
		"</form>",
	);
	assert!(
		form.contains("Choose a daily planning limit between 1 and 100."),
		"{form}"
	);
	assert!(form.contains("value=\"500\""), "{form}");
	assert!(
		form.contains("<option value=\"alice/two\" selected>"),
		"{form}"
	);
}

#[test]
fn an_empty_project_explains_where_feedback_comes_from() {
	let html = |visibility| {
		let view = console(visibility, Vec::new());

		document(page(&view, PATH, html::section(), &Answer::Nothing), PATH)
	};

	let public = html(RepositoryVisibility::Public);
	assert!(
		public.contains("Every repository in this project is public"),
		"{public}"
	);
	assert!(public.contains("No feedback yet."), "{public}");
	assert!(
		html(RepositoryVisibility::Private).contains("This project includes a private repository")
	);
}

#[test]
fn groups_lead_with_what_needs_the_maintainer() {
	let entry = |id: &str, stage, votes: u32| {
		let mut entry = at_stage(accepted_bug(), stage);
		entry.item.id = id.to_owned();

		for voter in 0..votes {
			entry.item.votes.record(&format!("voter-{voter}"));
		}

		entry
	};
	let view = console(
		RepositoryVisibility::Public,
		vec![
			entry("fb-4", Stage::Shipped, 0),
			entry("fb-3", Stage::Voting, 1),
			entry("fb-2", Stage::Voting, 3),
			entry("fb-1", Stage::Received, 0),
		],
	);
	let html = items(&view, PATH, &Answer::Nothing).to_html_string();
	let at = |text: &str| {
		html.find(text)
			.unwrap_or_else(|| panic!("no {text}: {html}"))
	};

	assert!(html.contains("<p>4 items</p>"), "{html}");
	assert!(at("Needs triage") < at("id=\"item-fb-1\""));
	// The item with enough votes comes first.
	assert!(at("Open for votes") < at("id=\"item-fb-2\""));
	assert!(at("id=\"item-fb-2\"") < at("id=\"item-fb-3\""));
	assert!(at("id=\"item-fb-3\"") < at("id=\"item-fb-4\""));
	assert!(!html.contains("Waiting on reporter"), "{html}");
}

#[test]
fn only_public_projects_can_turn_on_shared_tasks() {
	let section = |visibility, enabled, answer: &Answer| {
		let mut view = console(visibility, Vec::new());
		view.shared_compute = enabled;

		shared_tasks(&view, PATH, answer).to_html_string()
	};
	let (public, private) = (RepositoryVisibility::Public, RepositoryVisibility::Private);

	let html = section(private, false, &Answer::Nothing);
	assert!(
		html.contains("Shared tasks need every repository in this project to be public"),
		"{html}"
	);
	assert!(!html.contains("<form"), "{html}");

	let html = section(public, false, &Answer::Nothing);
	assert!(html.contains("Experimental"), "{html}");
	assert!(html.contains("Turn on"), "{html}");
	assert!(html.contains("name=\"enabled\" value=\"true\""), "{html}");

	let html = section(public, true, &Answer::Nothing);
	assert!(html.contains("Turn off"), "{html}");
	assert!(html.contains("name=\"enabled\" value=\"false\""), "{html}");
	// A project that turned private can still turn it off.
	assert!(section(private, true, &Answer::Nothing).contains("Turn off"));

	let html = section(public, false, &Answer::NotSwitched("Try again.".to_owned()));
	assert!(html.contains("role=\"alert\">Try again.</p>"), "{html}");
}

#[rstest]
#[case("accept", "Accepted · now planned")]
#[case("decline", "Declined · the reporter sees why")]
#[case("duplicate", "Folded in as a duplicate")]
#[case("edit_summary", "Public title saved")]
#[case("open_voting", "Voting is open")]
#[case("create_issue", "GitHub issue created")]
#[case("build_with_agent", "Agent build started")]
#[case("resume", "Triage is running again")]
#[case("close", "Closed")]
#[case(REPLIED, "Reply posted")]
#[case(SHARED, "Task added")]
#[case(WITHDRAWN, "Task withdrawn")]
fn each_change_confirms_itself_in_a_few_words(#[case] done: &str, #[case] message: &str) {
	assert_eq!(done_message(done), Some(message));
}

#[tokio::test]
async fn an_address_only_reports_what_can_have_happened() {
	assert_eq!(done_message("something-else"), None);

	let state = project_state(None).await;
	let id = receive(&state, FeedbackKind::BugReport, "Totals are wrong").await;

	for query in [
		format!("done=something-else&item={id}"),
		"done=accept".to_owned(),
		"done=accept&item=fb-404".to_owned(),
	] {
		let page = open(&state, &format!("{PATH}?{query}"), browser(1)).await;

		assert_eq!(page.status, StatusCode::OK);
		assert!(!page.html.contains("now planned"), "{query}: {}", page.html);
		assert!(
			!page.html.contains("<summary autofocus>"),
			"{query}: {}",
			page.html
		);
	}
}

#[tokio::test]
async fn an_item_that_moved_on_says_so_on_its_card() {
	let state = project_state(None).await;
	let id = receive(&state, FeedbackKind::BugReport, "Totals are wrong").await;
	change_feedback(&state, |service| service.close(&id, "alice").map(|_| ())).await;

	let answer = submit(
		&state,
		&format!("{PATH}/items/{id}/open_voting"),
		&[],
		browser(1),
	)
	.await;
	assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
	assert!(
		answer
			.part(&format!("id=\"item-{id}\""), "</summary>")
			.contains("console-decision-error"),
		"{}",
		answer.html
	);
}
