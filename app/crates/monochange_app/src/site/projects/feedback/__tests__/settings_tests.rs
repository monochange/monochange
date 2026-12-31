//! The settings of embedded feedback, and the plans waiting for a review.

use monochange_app_feedback::planning::PlanningBrief;
use monochange_app_feedback::planning::PlanningPolicy;
use monochange_app_feedback::planning::PlanningState;
use rstest::rstest;

use super::*;
use crate::site::projects::feedback::tests::PATH;

fn integration(revoked: bool) -> IntegrationView {
	IntegrationView {
		id: "web".to_owned(),
		name: "Customer app".to_owned(),
		namespace: "accounts".to_owned(),
		origins: vec![
			"https://example.com".to_owned(),
			"https://example.org".to_owned(),
		],
		revoked,
	}
}

fn worker(revoked: bool) -> WorkerView {
	WorkerView {
		id: "worker".to_owned(),
		name: "Local agent".to_owned(),
		repositories: vec!["alice/web".to_owned()],
		last_seen: "3 Nov 2026 12:00 UTC".to_owned(),
		revoked,
	}
}

/// The settings of a project with one repository, one request, and `jobs`.
fn settings(jobs: Vec<PlanningJob>) -> EmbeddedView {
	EmbeddedView {
		project_id: 1,
		integrations: Vec::new(),
		workers: Vec::new(),
		policy: PlanningPolicy::default(),
		jobs,
		repositories: vec!["alice/web".to_owned(), "alice/api".to_owned()],
		items: vec![("fb-1".to_owned(), "Export CSV".to_owned())],
		assistant_enabled: false,
	}
}

/// A job whose plan is ready for a review.
fn planned() -> PlanningJob {
	let mut planning = PlanningState::default();
	let repositories = ["alice/web".to_owned()];
	let id = planning
		.queue(
			PlanningBrief {
				item: "fb-1".to_owned(),
				version: "v1".to_owned(),
				repository: "alice/web".to_owned(),
				commit: "a".repeat(40),
				text: "CSV export".to_owned(),
			},
			false,
			100,
		)
		.unwrap();
	let plan = serde_json::from_str(include_str!(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/../../../fixtures/tests/feedback-widget/flow/plan.json"
	)))
	.unwrap();
	planning
		.claim("worker", "digest", &repositories, 101)
		.unwrap();
	planning
		.complete_plan(&id, "worker", "digest", plan, 102)
		.unwrap();

	planning.job(&id).unwrap().clone()
}

fn at_status(status: JobStatus) -> PlanningJob {
	PlanningJob {
		status,
		..planned()
	}
}

fn rendered(view: &EmbeddedView, answer: &Answer) -> String {
	section(PATH, Ok(view), answer).to_html_string()
}

fn refused(input: EmbeddedInput) -> Answer {
	Answer::NotChanged(input, "Try again.".to_owned())
}

/// The form in `html` that posts to the settings route `route`.
#[track_caller]
fn form<'a>(html: &'a str, route: &str) -> &'a str {
	let (_, rest) = html
		.split_once(&format!("action=\"{PATH}/settings/{route}\""))
		.expect(html);

	rest.split_once("</form>").expect(rest).0
}

#[test]
fn a_new_project_can_register_apps_and_connect_agents() {
	let html = rendered(&settings(Vec::new()), &Answer::Nothing);

	for expected in [
		"<code class=\"project-id\">1</code>",
		"<summary>Register an app</summary>",
		"<summary>Connect a local or self-hosted agent</summary>",
		"found by basic text matching",
		"<option value=\"fb-1\">fb-1 · Export CSV</option>",
		"<option value=\"\" disabled selected>Choose a request…</option>",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	assert!(form(&html, "register").contains("<option value=\"both\" selected>"));
	assert!(!html.contains(" open"), "{html}");
	assert!(!html.contains("role=\"alert\""), "{html}");

	let mut view = settings(Vec::new());
	view.assistant_enabled = true;
	assert!(!rendered(&view, &Answer::Nothing).contains("basic text matching"));
}

#[test]
fn connected_apps_and_agents_can_be_revoked_once() {
	let mut view = settings(Vec::new());
	view.integrations = vec![integration(false)];
	view.workers = vec![worker(false)];
	let html = rendered(&view, &Answer::Nothing);

	for expected in [
		"<h3>Customer app</h3><p>Account namespace: accounts · Active</p>",
		"https://example.com, https://example.org",
		"<h3>Local agent</h3><p>alice/web</p>",
		"Connected worker · Last contact 3 Nov 2026 12:00 UTC",
		"/settings/rotate/web\"",
		"/settings/revoke_integration/web\"",
		"/settings/revoke_worker/worker\"",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	view.integrations = vec![integration(true)];
	view.workers = vec![worker(true)];
	let html = rendered(&view, &Answer::Nothing);
	assert!(html.contains("accounts · Revoked"), "{html}");
	assert!(html.contains("Revoked · Last contact"), "{html}");
	assert!(!html.contains("/settings/rotate/"), "{html}");
	assert!(!html.contains("/settings/revoke_"), "{html}");
}

#[test]
fn a_change_reports_itself_and_shows_a_new_credential() {
	let view = settings(Vec::new());
	let receipt = |credential: Option<&str>| {
		Answer::Changed(EmbeddedReceipt {
			message: "Copy this credential now".to_owned(),
			credential: credential.map(str::to_owned),
		})
	};

	let html = rendered(&view, &receipt(Some("test-only-one-time-code")));
	assert!(
		html.contains("<div role=\"status\" tabindex=\"-1\" autofocus><p>Copy this credential now</p><pre class=\"command-block\"><code>test-only-one-time-code</code></pre></div>"),
		"{html}"
	);
	assert!(!rendered(&view, &receipt(None)).contains("command-block"));
}

#[test]
fn settings_that_cannot_be_read_say_so() {
	let html = section(
		PATH,
		Err(&Refusal::new("Please try again.")),
		&Answer::Nothing,
	)
	.to_html_string();

	assert!(
		html.contains("<p role=\"alert\">Please try again.</p>"),
		"{html}"
	);
	assert!(html.contains("id=\"feedback-settings\""), "{html}");
}

#[test]
fn a_refused_form_opens_again_with_what_was_entered() {
	let view = settings(Vec::new());

	let html = rendered(
		&view,
		&refused(EmbeddedInput {
			action: "register".to_owned(),
			name: Some("Customer app".to_owned()),
			namespace: Some("accounts".to_owned()),
			origins: Some("https://example.com".to_owned()),
			surfaces: Some("desktop".to_owned()),
			..EmbeddedInput::default()
		}),
	);
	let register = form(&html, "register");
	for expected in [
		"value=\"Customer app\"",
		"value=\"accounts\"",
		">https://example.com</textarea>",
		"<option value=\"desktop\" selected>",
		"<option value=\"all\">Web, mobile, and desktop</option>",
		"role=\"alert\">Try again.</p>",
	] {
		assert!(
			register.contains(expected),
			"missing {expected}: {register}"
		);
	}
	assert!(
		html.contains("<details class=\"console-tool\" open><summary>Register an app"),
		"{html}"
	);
	assert_eq!(html.matches("Try again.").count(), 1, "{html}");

	let html = rendered(
		&view,
		&refused(EmbeddedInput {
			action: "pair_worker".to_owned(),
			name: Some("Local agent".to_owned()),
			repository: Some("alice/api".to_owned()),
			..EmbeddedInput::default()
		}),
	);
	let pair = form(&html, "pair_worker");
	assert!(pair.contains("value=\"Local agent\""), "{pair}");
	assert!(
		pair.contains("<option value=\"alice/api\" selected>"),
		"{pair}"
	);

	let html = rendered(
		&view,
		&refused(EmbeddedInput {
			action: "plan".to_owned(),
			id: Some("fb-1".to_owned()),
			repository: Some("alice/api".to_owned()),
			..EmbeddedInput::default()
		}),
	);
	let plan = form(&html, "plan");
	assert!(plan.contains("<option value=\"fb-1\" selected>"), "{plan}");
	assert!(
		plan.contains("<option value=\"alice/api\" selected>"),
		"{plan}"
	);
	assert!(plan.contains("Try again."), "{plan}");
}

#[test]
fn automatic_planning_explains_the_approval_requirement() {
	let mut view = settings(Vec::new());
	let html = rendered(&view, &Answer::Nothing);
	let policy = form(&html, "policy");
	assert!(html.contains("data-state=\"off\">Off</span>"), "{html}");
	assert!(
		policy.contains("name=\"automatic\" value=\"true\""),
		"{policy}"
	);
	assert!(policy.contains("Turn on automatic planning"), "{policy}");

	view.policy.automatic_features = true;
	view.policy.repository = "alice/api".to_owned();
	let html = rendered(&view, &Answer::Nothing);
	let policy = form(&html, "policy");
	assert!(html.contains("data-state=\"on\">On</span>"), "{html}");
	assert!(
		html.contains("Every implementation still needs your approval."),
		"{html}"
	);
	assert!(
		policy.contains("name=\"automatic\" value=\"false\""),
		"{policy}"
	);
	assert!(
		policy.contains("<option value=\"alice/api\" selected>"),
		"{policy}"
	);
}

#[test]
fn a_complete_plan_can_be_approved_changed_or_rejected() {
	let job = planned();
	let id = job.id.clone();
	let html = rendered(&settings(vec![job]), &Answer::Nothing);

	for expected in [
		&*format!("<h3>fb-1 · {id} · Awaiting approval</h3>"),
		"<h4>Export selected invoices</h4>",
		"<li>The CSV contains only selected invoices</li>",
		"<li>Add an export action and CSV serializer</li>",
		"<li><code>src/**</code></li>",
		"<li>Run invoice export tests</li>",
		"<li>Bound the number of invoices in one export</li>",
		"Approval applies to this exact plan revision.",
	] {
		assert!(html.contains(expected), "missing {expected}: {html}");
	}

	form(&html, &format!("approve/{id}"));
	assert!(form(&html, &format!("changes/{id}")).contains("name=\"rationale\""));
	assert!(form(&html, &format!("reject/{id}")).contains("name=\"rationale\""));
	assert!(!html.contains("Worker disconnected?"), "{html}");

	// Only the form that was refused keeps its text.
	let html = rendered(
		&settings(vec![planned()]),
		&refused(EmbeddedInput {
			action: "changes".to_owned(),
			id: Some(id.clone()),
			rationale: Some("Add totals".to_owned()),
			..EmbeddedInput::default()
		}),
	);
	let changes = form(&html, &format!("changes/{id}"));
	assert!(changes.contains(">Add totals</textarea>"), "{changes}");
	let reject = form(&html, &format!("reject/{id}"));
	assert!(!reject.contains("Add totals"), "{reject}");
	assert_eq!(html.matches("Try again.").count(), 1, "{html}");
}

#[rstest]
#[case(JobStatus::Queued, "Queued", &["cancel"])]
#[case(JobStatus::Running, "Running", &["cancel", "confirm_stopped"])]
#[case(JobStatus::Publishing, "Publishing", &[])]
#[case(JobStatus::AwaitingApproval, "Awaiting approval", &["approve", "changes", "reject"])]
#[case(JobStatus::Approved, "Approved", &[])]
#[case(JobStatus::ChangesRequested, "Changes requested", &[])]
#[case(JobStatus::Rejected, "Rejected", &[])]
#[case(JobStatus::CancelRequested, "Cancel requested", &["cancel", "confirm_stopped"])]
#[case(JobStatus::Cancelled, "Cancelled", &["retry"])]
#[case(JobStatus::Failed, "Failed", &["retry"])]
#[case(JobStatus::Completed, "Completed", &[])]
#[case(JobStatus::Superseded, "Superseded", &[])]
fn a_job_offers_what_its_status_allows(
	#[case] status: JobStatus,
	#[case] label: &str,
	#[case] allowed: &[&str],
) {
	let job = at_status(status);
	let id = job.id.clone();
	let html = rendered(&settings(vec![job]), &Answer::Nothing);

	assert!(html.contains(&format!(" · {label}</h3>")), "{html}");

	for action in [
		"approve",
		"changes",
		"reject",
		"cancel",
		"retry",
		"confirm_stopped",
	] {
		assert_eq!(
			html.contains(&format!("/settings/{action}/{id}\"")),
			allowed.contains(&action),
			"{action}: {html}"
		);
	}
}

#[test]
fn a_stopped_job_says_why_and_a_finished_one_links_its_pull_request() {
	let mut stopped = at_status(JobStatus::Failed);
	stopped.reason = Some("The tests failed".to_owned());
	let mut finished = at_status(JobStatus::Completed);
	finished.pull_request = Some("https://github.com/alice/web/pull/3".to_owned());
	let html = rendered(&settings(vec![finished, stopped]), &Answer::Nothing);

	assert!(html.contains("<p>The tests failed</p>"), "{html}");
	assert!(
		html.contains(
			"<a href=\"https://github.com/alice/web/pull/3\" class=\"text-link\">Review draft pull request</a>"
		),
		"{html}"
	);

	let running = at_status(JobStatus::Running);
	let refused = refused(EmbeddedInput {
		action: "confirm_stopped".to_owned(),
		id: Some(running.id.clone()),
		rationale: Some("I pulled the plug".to_owned()),
		..EmbeddedInput::default()
	});
	let html = rendered(&settings(vec![running]), &refused);
	assert!(
		html.contains("<details open><summary>Worker disconnected?"),
		"{html}"
	);
	assert!(html.contains(">I pulled the plug</textarea>"), "{html}");
}

#[rstest]
#[case::app("rotate", "web")]
#[case::agent("revoke_worker", "worker")]
#[case::plan("cancel", "plan")]
fn a_card_says_why_it_was_not_changed_even_without_its_form(
	#[case] action: &str,
	#[case] id: &str,
) {
	let mut view = settings(vec![PlanningJob {
		id: "plan".to_owned(),
		..at_status(JobStatus::Completed)
	}]);
	view.integrations = vec![integration(true)];
	view.workers = vec![worker(true)];
	let html = rendered(
		&view,
		&refused(EmbeddedInput {
			action: action.to_owned(),
			id: Some(id.to_owned()),
			..EmbeddedInput::default()
		}),
	);

	assert!(
		!html.contains(&format!("/settings/{action}/{id}")),
		"{html}"
	);
	assert_eq!(
		html.matches("role=\"alert\">Try again.</p>").count(),
		1,
		"{html}"
	);
}
