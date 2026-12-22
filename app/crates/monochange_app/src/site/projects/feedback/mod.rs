//! `/projects/{organization}/projects/{project}/feedback`: the maintainer
//! console. Every feedback item with its triage, what users see, the
//! discussion, and the decisions the pipeline allows, then the settings of
//! embedded feedback, planning, and shared tasks.

use std::sync::Arc;

use axum::Form;
use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_app_feedback::RepositoryVisibility;
use monochange_app_feedback::Stage;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use monochange_shared::feedback_console_path;
use monochange_shared::organization_path;
use monochange_shared::project_path;
use serde::Deserialize;

use super::PATH;
use super::project::not_found;
use super::signed_out;
use super::unavailable;
use crate::server_fns::embedded;
use crate::server_fns::embedded::EmbeddedInput;
use crate::server_fns::embedded::EmbeddedReceipt;
use crate::server_fns::feedback;
use crate::server_fns::feedback::ConsoleAction;
use crate::server_fns::feedback::ConsoleView;
use crate::server_fns::feedback::Decision;
use crate::server_fns::feedback::TaskForm;
use crate::server_fns::organizations::ProjectRef;
use crate::server_fns::portal::portal_path;
use crate::site::breadcrumbs;
use crate::site::link;
use crate::site::shell;

mod item;
mod settings;

/// The ids of the page's parts, which its forms renew.
const ITEMS: &str = "feedback-items";
const SETTINGS: &str = "feedback-settings";
const SHARED_TASKS: &str = "shared-tasks";

/// Names what a redirect back to the page did, and the item it was done to.
const DONE: &str = "done";
const ITEM: &str = "item";
/// What [`DONE`] says besides the maintainer's decisions.
const REPLIED: &str = "reply";
const SHARED: &str = "share";
const WITHDRAWN: &str = "withdraw";
/// The embedded feedback settings changed.
const CHANGED: &str = "settings";

/// What the form a maintainer just submitted did.
#[derive(Default)]
enum Answer {
	#[default]
	Nothing,
	/// The item, and what its card says about it now.
	Done(String, &'static str),
	/// The item, what the maintainer entered, and why it wasn't done.
	NotDone(String, Attempt, String),
	/// The settings changed. A credential that came with the change shows only
	/// now, so it never reaches an address or a history.
	Changed(EmbeddedReceipt),
	NotChanged(EmbeddedInput, String),
	/// Why the shared tasks stayed on or off.
	NotSwitched(String),
}

/// What a maintainer entered on an item's card.
enum Attempt {
	Decide(ConsoleAction, Decision),
	Reply(String),
	Share(TaskForm),
	Withdraw,
}

impl Answer {
	/// What the address of the page reports, so that reloading the page never
	/// submits a form again.
	fn read(visit: &Visit) -> Self {
		let done = visit.query(DONE).unwrap_or_default();

		if done == CHANGED {
			return Self::Changed(EmbeddedReceipt {
				message: "Feedback settings updated.".to_owned(),
				credential: None,
			});
		}

		match (visit.query(ITEM), done_message(&done)) {
			(Some(item), Some(message)) => Self::Done(item, message),
			_ => Self::Nothing,
		}
	}
}

/// What an item's card says after `done`.
fn done_message(done: &str) -> Option<&'static str> {
	let decided = |action| {
		match action {
			ConsoleAction::Accept => "Accepted · now planned",
			ConsoleAction::Decline => "Declined · the reporter sees why",
			ConsoleAction::Duplicate => "Folded in as a duplicate",
			ConsoleAction::EditSummary => "Public title saved",
			ConsoleAction::OpenVoting => "Voting is open",
			ConsoleAction::CreateIssue => "GitHub issue created",
			ConsoleAction::BuildWithAgent => "Agent build started",
			ConsoleAction::Resume => "Triage is running again",
			ConsoleAction::Close => "Closed",
		}
	};

	match done {
		REPLIED => Some("Reply posted"),
		SHARED => Some("Task added"),
		WITHDRAWN => Some("Task withdrawn"),
		_ => ConsoleAction::parse(done).map(decided),
	}
}

/// The project in an address.
#[derive(Clone, Deserialize)]
struct Address {
	organization: String,
	project: String,
}

impl Address {
	/// The address of the page.
	fn path(&self) -> String {
		feedback_console_path(&self.organization, &self.project)
	}

	/// The project, as the visitor `user_id` asks for it.
	fn at(&self, user_id: i32) -> ProjectRef<'_> {
		ProjectRef {
			user_id,
			organization: &self.organization,
			project: &self.project,
		}
	}
}

/// The page and the routes its forms post to.
pub(super) fn router() -> Router<Arc<AppState>> {
	let path = "/projects/{organization}/projects/{project}/feedback";

	Router::new()
		.route(path, get(show))
		.route(&format!("{path}/items/{{item}}/{{action}}"), post(decide))
		.route(&format!("{path}/items/{{item}}/reply"), post(reply))
		.route(&format!("{path}/items/{{item}}/tasks"), post(share))
		.route(
			&format!("{path}/items/{{item}}/tasks/{{task}}/withdraw"),
			post(withdraw),
		)
		.route(&format!("{path}/shared-tasks"), post(switch_shared_tasks))
		.route(&format!("{path}/settings/{{action}}"), post(change))
		.route(&format!("{path}/settings/{{action}}/{{id}}"), post(change))
}

async fn show(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	visit: Visit,
) -> Response {
	let answer = Answer::read(&visit);

	respond(&state, &visit, &address, &answer, StatusCode::OK).await
}

/// An item in an address.
#[derive(Deserialize)]
struct Item {
	item: String,
}

/// A decision in an address.
#[derive(Deserialize)]
struct Action {
	action: ConsoleAction,
}

async fn decide(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	Path(Action { action }): Path<Action>,
	visit: Visit,
	Form(decision): Form<Decision>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&address.path());
	};

	match feedback::feedback_action(&state, address.at(user_id), &item, action, &decision).await {
		Ok(()) => done(&address, &item, action.as_str()),
		Err(error) => {
			let attempt = Attempt::Decide(action, decision);
			let answer = Answer::NotDone(item, attempt, error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

/// A message for an item's discussion.
#[derive(Deserialize)]
struct Reply {
	body: String,
}

async fn reply(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	visit: Visit,
	Form(Reply { body }): Form<Reply>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&address.path());
	};

	match feedback::maintainer_reply(&state, address.at(user_id), &item, &body).await {
		Ok(()) => done(&address, &item, REPLIED),
		Err(error) => {
			let answer = Answer::NotDone(item, Attempt::Reply(body), error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

async fn share(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	visit: Visit,
	Form(task): Form<TaskForm>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&address.path());
	};

	match feedback::share_task(&state, address.at(user_id), &item, &task).await {
		Ok(()) => done(&address, &item, SHARED),
		Err(error) => {
			let answer = Answer::NotDone(item, Attempt::Share(task), error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

/// A shared task in an address.
#[derive(Deserialize)]
struct Task {
	task: String,
}

async fn withdraw(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(Item { item }): Path<Item>,
	Path(Task { task }): Path<Task>,
	visit: Visit,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&address.path());
	};

	match feedback::withdraw_task(&state, address.at(user_id), &task).await {
		Ok(()) => done(&address, &item, WITHDRAWN),
		Err(error) => {
			let answer = Answer::NotDone(item, Attempt::Withdraw, error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

/// Whether the project shares tasks with contributors.
#[derive(Deserialize)]
struct Switch {
	enabled: bool,
}

async fn switch_shared_tasks(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	visit: Visit,
	Form(Switch { enabled }): Form<Switch>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&address.path());
	};

	match feedback::set_shared_compute(&state, address.at(user_id), enabled).await {
		Ok(()) => Redirect::to(&format!("{}#{SHARED_TASKS}", address.path())).into_response(),
		Err(error) => {
			let answer = Answer::NotSwitched(error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

/// A change to the settings in an address, and what it changes.
#[derive(Deserialize)]
struct Change {
	action: String,
	id: Option<String>,
}

async fn change(
	State(state): State<Arc<AppState>>,
	Path(address): Path<Address>,
	Path(change): Path<Change>,
	visit: Visit,
	Form(form): Form<EmbeddedInput>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&address.path());
	};
	let input = EmbeddedInput {
		action: change.action,
		id: change.id.or(form.id),
		..form
	};

	match embedded::embedded_action(&state, address.at(user_id), &input).await {
		Ok(receipt) if receipt.credential.is_some() => {
			let answer = Answer::Changed(receipt);

			respond(&state, &visit, &address, &answer, StatusCode::OK).await
		}
		Ok(_) => {
			Redirect::to(&format!("{}?{DONE}={CHANGED}#{SETTINGS}", address.path())).into_response()
		}
		Err(error) => {
			let answer = Answer::NotChanged(input, error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

/// Returns to the item's card, which says what was done.
fn done(address: &Address, item: &str, what: &str) -> Response {
	Redirect::to(&format!(
		"{}?{DONE}={what}&{ITEM}={item}#{}",
		address.path(),
		item::anchor(item)
	))
	.into_response()
}

async fn refuse(state: &AppState, visit: &Visit, address: &Address, answer: &Answer) -> Response {
	respond(
		state,
		visit,
		address,
		answer,
		StatusCode::UNPROCESSABLE_ENTITY,
	)
	.await
}

async fn respond(
	state: &AppState,
	visit: &Visit,
	address: &Address,
	answer: &Answer,
	status: StatusCode,
) -> Response {
	let view = match visit.user_id {
		Some(user_id) => feedback::feedback_console(state, address.at(user_id)).await,
		None => Ok(None),
	};

	match (view, visit.user_id) {
		(Ok(Some(view)), Some(user_id)) => {
			let settings = embedded::embedded_console(state, address.at(user_id)).await;
			let path = address.path();
			let settings = settings::section(&path, settings.as_ref(), answer);

			page(&view, &path, settings, answer).status(status)
		}
		(Ok(_), _) => not_found(),
		(Err(error), _) => {
			tracing::warn!(%error, "a feedback console could not be loaded");

			unavailable(
				StatusCode::SERVICE_UNAVAILABLE,
				"Feedback couldn't be loaded",
				"Please reload the page to try again.",
			)
		}
	}
	.respond(&shell(), visit)
}

fn page(view: &ConsoleView, path: &str, settings: HtmlElement, answer: &Answer) -> Page {
	let organization = &*view.organization;
	let project = &*view.project_slug;
	let name = &*view.project_name;
	let shown = match view.visibility {
		RepositoryVisibility::Private => {
			"This project includes a private repository, so visitors see titles with internal paths, addresses, secrets, and personal details redacted."
		}
		RepositoryVisibility::Public => {
			"Every repository in this project is public, so visitors see code paths; internal addresses, secrets, and personal details are still redacted."
		}
	};
	let above = [
		(PATH, "Projects"),
		(&*organization_path(organization), organization),
		(&*project_path(organization, project), name),
	];
	let heading = html::div()
		.class("project-heading")
		.child(html::h1().text("Feedback"))
		.child(html::p().text(format!(
			"Triage the bugs and ideas visitors share about {name}, then decide what ships next."
		)))
		.child(
			html::p()
				.class("form-note console-visibility-note")
				.text(shown),
		)
		.child(
			html::div()
				.class("actions")
				.child(link(
					&portal_path(organization, project),
					"text-link",
					"Open the public portal",
				))
				.child(link(
					&format!("#{SETTINGS}"),
					"text-link",
					"Feedback settings",
				)),
		);
	let content = html::section()
		.class("site-width dashboard-section")
		.child(breadcrumbs(&above, "Feedback"))
		.child(heading)
		.child(items(view, path, answer))
		.child(settings)
		.child(shared_tasks(view, path, answer));

	Page::new(format!("Feedback · {name} — monochange"), content)
		.describe(crate::site::SITE_DESCRIPTION)
		.workspace()
}

/// Console groups, ordered by what needs the maintainer first.
const GROUPS: [(&str, &str, &[Stage]); 5] = [
	(
		"Needs triage",
		"New reports waiting for a first look.",
		&[Stage::Received, Stage::Triaging, Stage::Quarantined],
	),
	(
		"Open for votes",
		"Visitors vote on these. Accept one when it's ready to plan.",
		&[Stage::Voting],
	),
	(
		"Waiting on reporter",
		"The reporter was asked a question; the portal asks them to answer it.",
		&[Stage::Discussing],
	),
	(
		"Planned and in progress",
		"Accepted work on its way to a release.",
		&[
			Stage::Accepted,
			Stage::Building,
			Stage::InReview,
			Stage::Merged,
		],
	),
	(
		"Closed",
		"Shipped, declined, or closed without a decision.",
		&[Stage::Shipped, Stage::Declined, Stage::Closed],
	),
];

fn plural(count: usize, word: &str) -> String {
	match count {
		1 => format!("1 {word}"),
		_ => format!("{count} {word}s"),
	}
}

fn items(view: &ConsoleView, path: &str, answer: &Answer) -> HtmlElement {
	let section = html::section()
		.class("repository-section")
		.id(ITEMS)
		.attr("aria-labelledby", "feedback-items-title")
		.child(
			html::div()
				.class("repository-heading")
				.child(html::h2().id("feedback-items-title").text("Items"))
				.child(html::p().text(plural(view.items.len(), "item"))),
		);

	if view.items.is_empty() {
		return section.child(html::p().class("project-empty").text(
			"No feedback yet. Share the public portal link; what visitors send appears here for triage.",
		));
	}

	section.children(GROUPS.iter().filter_map(|(title, note, stages)| {
		let mut entries: Vec<_> = view
			.items
			.iter()
			.filter(|entry| stages.contains(&entry.item.stage))
			.collect();
		// Items that reached the vote threshold lead their group: they are
		// ready to accept.
		entries.sort_by_key(|entry| {
			!(entry.item.stage == Stage::Voting
				&& entry.item.votes.total() >= view.acceptance_threshold)
		});

		if entries.is_empty() {
			return None;
		}

		let count = entries.len();
		let heading = html::h3()
			.text(*title)
			.child(
				html::span()
					.class("portal-count")
					.attr("aria-hidden", "true")
					.text(count.to_string()),
			)
			.child(
				html::span()
					.class("sr-only")
					.text(format!(", {}", plural(count, "item"))),
			);
		let cards = entries.into_iter().map(|entry| {
			item::Card {
				path,
				view,
				entry,
				answer,
			}
			.render()
		});

		Some(
			html::section()
				.class("console-group")
				.attr("aria-label", *title)
				.child(heading)
				.child(html::p().text(*note))
				.child(html::div().class("console-list").children(cards)),
		)
	}))
}

/// The shared compute opt-in. Only public projects can turn it on, since every
/// shared task is public.
fn shared_tasks(view: &ConsoleView, path: &str, answer: &Answer) -> HtmlElement {
	let public = view.visibility == RepositoryVisibility::Public;
	let enabled = view.shared_compute;
	let about = if !public {
		"Shared tasks need every repository in this project to be public, because anyone can see them."
	} else if enabled {
		"On. Accepted items with a GitHub issue can be shared as tasks that contributors run with their own agents. Every task is screened before it lists, and nothing merges without you."
	} else {
		"Share accepted work as tasks that contributors run with their own agents, in a sandbox on their machine. Tasks are public, screened before they list, and come back as pull requests you review."
	};
	let failure = match answer {
		Answer::NotSwitched(reason) => Some(&**reason),
		_ => None,
	};
	let switch = (public || enabled).then(|| {
		let parts = format!("{SHARED_TASKS} {ITEMS}");

		forms::post(format!("{path}/shared-tasks"), &parts)
			.class("console-action")
			.child(forms::hidden("enabled", (!enabled).to_string()))
			.child(forms::failure(failure))
			.child(forms::submit(if enabled {
				Submit {
					class: "button button-quiet",
					label: "Turn off",
					pending: "Turning off…",
					subject: "shared tasks",
				}
			} else {
				Submit {
					class: "button button-brand",
					label: "Turn on",
					pending: "Turning on…",
					subject: "shared tasks",
				}
			}))
	});
	let heading = html::h2()
		.id("shared-compute-title")
		.text("Shared tasks ")
		.child(html::span().class("sr-only").text(", "))
		.child(html::small().class("status-chip").text("Experimental"));
	let guide = link(
		"/book/guide/feedback-shared-tasks",
		"text-link",
		"How shared tasks work",
	)
	.child(icons::arrow());

	html::section()
		.class("repository-section console-shared-compute")
		.id(SHARED_TASKS)
		.attr("aria-labelledby", "shared-compute-title")
		.child(html::div().class("repository-heading").child(heading))
		.child(
			html::div()
				.class("availability-note")
				.child(html::p().text(about))
				.child(guide),
		)
		.child_opt(switch)
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
