//! The maintainer console for a project's feedback.

#[cfg(test)]
#[path = "__tests__/feedback_tests.rs"]
mod tests;

use monochange_app_feedback::FeedbackItem;
use monochange_app_feedback::RepositoryVisibility;
use monochange_app_feedback::SimilarItem;
use monochange_app_feedback::Stage;
use serde::Deserialize;
use serde::Serialize;

use super::Refusal;
use super::organizations::MaintainedProject;
use super::organizations::ProjectRef;

/// What a maintainer can do to an item right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConsoleAction {
	Resume,
	OpenVoting,
	Accept,
	Decline,
	Duplicate,
	EditSummary,
	CreateIssue,
	BuildWithAgent,
	Close,
}

impl ConsoleAction {
	pub const ALL: [ConsoleAction; 9] = [
		ConsoleAction::Resume,
		ConsoleAction::OpenVoting,
		ConsoleAction::Accept,
		ConsoleAction::Decline,
		ConsoleAction::Duplicate,
		ConsoleAction::EditSummary,
		ConsoleAction::CreateIssue,
		ConsoleAction::BuildWithAgent,
		ConsoleAction::Close,
	];

	pub fn parse(name: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|action| action.as_str() == name)
	}

	pub fn as_str(self) -> &'static str {
		match self {
			ConsoleAction::Resume => "resume",
			ConsoleAction::OpenVoting => "open_voting",
			ConsoleAction::Accept => "accept",
			ConsoleAction::Decline => "decline",
			ConsoleAction::Duplicate => "duplicate",
			ConsoleAction::EditSummary => "edit_summary",
			ConsoleAction::CreateIssue => "create_issue",
			ConsoleAction::BuildWithAgent => "build_with_agent",
			ConsoleAction::Close => "close",
		}
	}
}

/// The actions that make sense for `item`.
pub fn console_actions(item: &FeedbackItem) -> Vec<ConsoleAction> {
	match item.stage {
		Stage::Quarantined => {
			vec![
				ConsoleAction::Resume,
				ConsoleAction::Decline,
				ConsoleAction::Close,
			]
		}
		Stage::Discussing => {
			vec![
				ConsoleAction::OpenVoting,
				ConsoleAction::Accept,
				ConsoleAction::Decline,
				ConsoleAction::Duplicate,
				ConsoleAction::EditSummary,
				ConsoleAction::Close,
			]
		}
		Stage::Voting => {
			vec![
				ConsoleAction::Accept,
				ConsoleAction::Decline,
				ConsoleAction::Duplicate,
				ConsoleAction::EditSummary,
				ConsoleAction::Close,
			]
		}

		Stage::Accepted if item.issue.is_none() => {
			vec![
				ConsoleAction::CreateIssue,
				ConsoleAction::EditSummary,
				ConsoleAction::Close,
			]
		}

		// An issue linked before projects spanned repositories can't say
		// where to build.
		Stage::Accepted
			if item
				.issue
				.as_ref()
				.is_some_and(|issue| issue.repository.is_some()) =>
		{
			vec![
				ConsoleAction::BuildWithAgent,
				ConsoleAction::EditSummary,
				ConsoleAction::Close,
			]
		}

		Stage::Accepted | Stage::Building | Stage::InReview => {
			vec![ConsoleAction::EditSummary, ConsoleAction::Close]
		}
		_ => Vec::new(),
	}
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleItem {
	pub item: FeedbackItem,
	/// The title users see, or `None` while the item isn't listed.
	pub portal_title: Option<String>,
	/// What the portal redaction removed from that title.
	pub redacted: Vec<String>,
	/// Why the gate refused to publish this item, when it did.
	pub withheld: Option<String>,
	pub actions: Vec<ConsoleAction>,
	/// Listed items that look like the same request.
	pub similar: Vec<SimilarItem>,
	/// Tasks shared from this item, newest first.
	pub tasks: Vec<ConsoleTask>,
	/// Whether a new task can be shared from it now.
	pub shareable: bool,
}

/// A shared task as its maintainer sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleTask {
	pub id: String,
	pub title: String,
	pub check: String,
	/// Where it stands, such as "Listed until 2 November 2026".
	pub state: String,
	/// Why screening refused it; empty unless it was rejected.
	pub reasons: Vec<String>,
	pub withdrawable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleView {
	pub organization: String,
	pub project_name: String,
	pub project_slug: String,
	pub visibility: RepositoryVisibility,
	pub acceptance_threshold: u32,
	/// Whether the project opted into the shared compute experiment.
	pub shared_compute: bool,
	/// Connected repositories an issue can be opened in.
	pub repositories: Vec<String>,
	/// Newest first.
	pub items: Vec<ConsoleItem>,
}

/// Turns a feedback failure into a message for the person who caused it.
/// Storage and `GitHub` failures are logged and summarised; the rest are
/// already user-facing.
pub(crate) fn feedback_error(error: monochange_app_api::feedback::FeedbackError) -> Refusal {
	use monochange_app_api::feedback::FeedbackError;

	match error {
		FeedbackError::Store(_) | FeedbackError::Corrupt(_) | FeedbackError::GitHub(_) => {
			tracing::warn!(error = %monochange_app_db::describe(&error), "feedback operation failed");
			Refusal::new(match error {
				FeedbackError::GitHub(_) => {
					"GitHub didn't accept the request. Check that the GitHub App can write issues and contents in that repository, then try again."
				}
				_ => "Feedback couldn't be saved. Please try again.",
			})
		}
		FeedbackError::Busy => {
			Refusal::new("Feedback is changing quickly right now. Please try again.")
		}
		FeedbackError::GitHubAppMissing => {
			Refusal::new(
				"The monochange GitHub App isn't available yet, so monochange can't open issues on GitHub. The CLI works now.",
			)
		}
		FeedbackError::UnknownRepository(repository) => {
			Refusal::new(format!("{repository} isn't connected to this project."))
		}
		FeedbackError::AgentWorkflowMissing(repository) => {
			Refusal::new(format!(
				"{repository} has no agent workflow yet. Add {} there, then try again.",
				monochange_app_api::feedback::AGENT_WORKFLOW
			))
		}
		FeedbackError::Service(error) => Refusal::new(sentence(&error.to_string())),
	}
}

/// Capitalizes a library error message so it reads as a sentence.
fn sentence(message: &str) -> String {
	let mut characters = message.chars();

	match characters.next() {
		Some(first) => {
			format!(
				"{}{}.",
				first.to_uppercase(),
				characters.as_str().trim_end_matches('.')
			)
		}
		None => String::new(),
	}
}

fn not_found() -> Refusal {
	Refusal::new("That project isn't available to you.")
}

fn optional(value: Option<&str>) -> Option<String> {
	value
		.map(|value| value.trim().to_owned())
		.filter(|value| !value.is_empty())
}

/// What a shared task's maintainer needs to know about it at a glance.
fn console_task(task: &monochange_app_feedback::ContributorTask, open: bool) -> ConsoleTask {
	use monochange_app_feedback::TaskStatus;

	let state = match &task.status {
		TaskStatus::Listed if open => {
			let expires = chrono::DateTime::from_timestamp(task.expires_at, 0)
				.map(|expires| expires.format("%-d %B %Y").to_string())
				.unwrap_or_default();
			format!("Listed until {expires}")
		}
		TaskStatus::Listed => "No longer listed".to_owned(),
		TaskStatus::Rejected { .. } => "Rejected by screening".to_owned(),
		TaskStatus::Withdrawn => "Withdrawn".to_owned(),
	};
	let reasons = match &task.status {
		TaskStatus::Rejected { reasons } => reasons.iter().map(ToString::to_string).collect(),
		TaskStatus::Listed | TaskStatus::Withdrawn => Vec::new(),
	};
	ConsoleTask {
		id: task.id.clone(),
		title: task.draft.title.clone(),
		check: task.draft.check.clone(),
		state,
		reasons,
		withdrawable: task.status != TaskStatus::Withdrawn,
	}
}

fn console_view(
	maintained: &MaintainedProject,
	service: &monochange_app_feedback::FeedbackService<monochange_app_feedback::RuleBasedTriage>,
) -> ConsoleView {
	use std::collections::HashMap;
	use std::collections::HashSet;

	use monochange_app_feedback::Surface;
	use monochange_app_feedback::disclosure::redact;
	use monochange_app_feedback::roadmap;

	let visibility = service.policy().visibility;
	let feed = service.status_feed();
	let withheld_by_item: HashMap<&str, &str> = feed
		.withheld
		.iter()
		.map(|withheld| (withheld.id.as_str(), withheld.reason.as_str()))
		.collect();
	let now = chrono::Utc::now().timestamp();
	let open_ids: HashSet<String> = service
		.open_tasks(now)
		.into_iter()
		.map(|listed| listed.id)
		.collect();
	let mut tasks_by_item: HashMap<&str, Vec<ConsoleTask>> = HashMap::new();
	for task in service.tasks().iter().rev() {
		let is_open = open_ids.contains(task.id.as_str());
		tasks_by_item
			.entry(task.item.as_str())
			.or_default()
			.push(console_task(task, is_open));
	}
	let mut similar_by_item = service.similar_for_all_items(4);

	let items = service
		.items()
		.iter()
		.rev()
		.map(|item| {
			let withheld = withheld_by_item
				.get(item.id.as_str())
				.map(|reason| (*reason).to_owned());
			let redaction = roadmap::public_title(item)
				.filter(|_| roadmap::is_listed(item))
				.map(|title| redact(&title, Surface::Portal, visibility));
			let similar = similar_by_item
				.remove(&item.id)
				.unwrap_or_default()
				.into_iter()
				.filter(|similar| similar.id != item.id)
				.collect();
			let tasks = tasks_by_item.remove(item.id.as_str()).unwrap_or_default();
			ConsoleItem {
				portal_title: redaction
					.as_ref()
					.filter(|_| withheld.is_none())
					.map(|redaction| redaction.text.clone()),
				redacted: redaction.map_or_else(Vec::new, |redaction| {
					redaction
						.removed
						.into_iter()
						.map(|removed| removed.label().to_owned())
						.collect()
				}),
				withheld,
				actions: console_actions(item),
				similar,
				tasks,
				shareable: service.task_repository(&item.id).is_ok(),
				item: item.clone(),
			}
		})
		.collect();
	ConsoleView {
		organization: maintained.organization.clone(),
		project_name: maintained.project.name.clone(),
		project_slug: maintained.project.slug.clone(),
		visibility,
		acceptance_threshold: service.acceptance_threshold(),
		shared_compute: service.shared_compute(),
		repositories: maintained
			.scope
			.repositories
			.iter()
			.map(|repository| repository.full_name.clone())
			.collect(),
		items,
	}
}

/// The project's feedback for its maintainer, or `None` when it isn't theirs.
///
/// # Errors
/// Refuses when the project or its feedback can't be read.
pub async fn feedback_console(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
) -> Result<Option<ConsoleView>, Refusal> {
	let Some(maintained) = super::organizations::maintained_project(state, at).await? else {
		return Ok(None);
	};
	let feedback = monochange_app_api::feedback::load(state, &maintained.scope)
		.await
		.map_err(feedback_error)?;

	Ok(Some(console_view(&maintained, &feedback.service)))
}

/// The project at `at`, which must be its maintainer's.
async fn require_maintained(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
) -> Result<MaintainedProject, Refusal> {
	super::organizations::maintained_project(state, at)
		.await?
		.ok_or_else(not_found)
}

/// What a maintainer entered with a [`ConsoleAction`]. An action ignores the
/// fields it doesn't use; a blank field counts as missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Decision {
	pub rationale: Option<String>,
	/// Why the item is accepted with fewer votes than it needs.
	pub override_rationale: Option<String>,
	pub duplicate_of: Option<String>,
	pub summary: Option<String>,
	pub repository: Option<String>,
}

/// Takes one maintainer decision on an item.
///
/// # Errors
/// Refuses a decision that lacks what it needs, or that the item's stage
/// doesn't allow, and anyone but the project's maintainer.
pub async fn feedback_action(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
	item: &str,
	action: ConsoleAction,
	input: &Decision,
) -> Result<(), Refusal> {
	use monochange_app_feedback::MaintainerDecision;

	let project = require_maintained(state, at).await?;
	let maintainer = &*project.maintainer;
	let scope = &project.scope;
	let decision = MaintainerDecision {
		maintainer: maintainer.to_owned(),
		rationale: optional(input.rationale.as_deref())
			.unwrap_or_else(|| "Decided by a maintainer".to_owned()),
		override_vote_threshold: optional(input.override_rationale.as_deref()),
	};
	let required = |value: &Option<String>, message: &str| {
		optional(value.as_deref()).ok_or_else(|| Refusal::new(message))
	};

	match action {
		ConsoleAction::CreateIssue => {
			let repository = required(
				&input.repository,
				"Choose the repository the issue belongs in.",
			)?;

			monochange_app_api::feedback::create_issue(state, scope, item, &repository)
				.await
				.map(|_| ())
		}
		ConsoleAction::BuildWithAgent => {
			monochange_app_api::feedback::start_agent_build(state, scope, item)
				.await
				.map(|_| ())
		}
		ConsoleAction::Duplicate => {
			let canonical = required(
				&input.duplicate_of,
				"Choose the request this one duplicates.",
			)?;

			monochange_app_api::feedback::update(state, scope, |service| {
				service
					.mark_duplicate(item, &canonical, maintainer)
					.map(|_| ())
			})
			.await
		}
		ConsoleAction::EditSummary => {
			let summary = required(&input.summary, "Write the title users should see.")?;

			monochange_app_api::feedback::update(state, scope, |service| {
				service.edit_summary(item, maintainer, &summary).map(|_| ())
			})
			.await
		}
		decision_action => {
			monochange_app_api::feedback::update(state, scope, |service| {
				match decision_action {
					ConsoleAction::Resume => service.resume_triage(item, maintainer),
					ConsoleAction::OpenVoting => service.open_voting(item, maintainer),
					ConsoleAction::Accept => service.accept(item, decision.clone()),
					ConsoleAction::Decline => service.decline(item, decision.clone()),
					_ => service.close(item, maintainer),
				}
				.map(|_| ())
			})
			.await
		}
	}
	.map_err(feedback_error)
}

/// Posts a maintainer reply to an item's discussion.
///
/// # Errors
/// Refuses an empty reply, and anyone but the project's maintainer.
pub async fn maintainer_reply(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
	item: &str,
	body: &str,
) -> Result<(), Refusal> {
	use monochange_app_feedback::Actor;

	let maintained = require_maintained(state, at).await?;
	let author = Actor::Maintainer(maintained.maintainer);

	monochange_app_api::feedback::update(state, &maintained.scope, |service| {
		service.reply(item, &author, body, Vec::new()).map(|_| ())
	})
	.await
	.map_err(feedback_error)
}

/// Opts the project into, or out of, the shared compute experiment.
///
/// # Errors
/// Refuses anyone but the project's maintainer.
pub async fn set_shared_compute(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
	enabled: bool,
) -> Result<(), Refusal> {
	let maintained = require_maintained(state, at).await?;

	monochange_app_api::feedback::update(state, &maintained.scope, |service| {
		service.set_shared_compute(enabled);
		Ok(())
	})
	.await
	.map_err(feedback_error)
}

/// What a maintainer entered to share a task. The lists have one entry a line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TaskForm {
	pub title: String,
	pub acceptance: String,
	pub paths: String,
	pub check: String,
}

/// Splits a textarea into lines. Blank ones drop out when the draft is
/// normalized.
fn lines(text: &str) -> Vec<String> {
	text.lines().map(str::to_owned).collect()
}

/// Shares an accepted item with contributors as a task. A task that fails
/// screening is kept, with its reasons, and never lists.
///
/// # Errors
/// Refuses an incomplete task, an item that can't be shared, and anyone but
/// the project's maintainer.
pub async fn share_task(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
	item: &str,
	form: &TaskForm,
) -> Result<(), Refusal> {
	use monochange_app_feedback::TaskDraft;

	let maintained = require_maintained(state, at).await?;
	let draft = TaskDraft {
		title: form.title.clone(),
		acceptance: lines(&form.acceptance),
		paths: lines(&form.paths),
		check: form.check.clone(),
	};

	monochange_app_api::feedback::share_task(
		state,
		&maintained.scope,
		item,
		&draft,
		&maintained.maintainer,
	)
	.await
	.map(|_| ())
	.map_err(feedback_error)
}

/// Takes a shared task down.
///
/// # Errors
/// Refuses an unknown task, and anyone but the project's maintainer.
pub async fn withdraw_task(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
	task: &str,
) -> Result<(), Refusal> {
	let maintained = require_maintained(state, at).await?;

	monochange_app_api::feedback::update(state, &maintained.scope, |service| {
		service.withdraw_task(task)
	})
	.await
	.map_err(feedback_error)
}
