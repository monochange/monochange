//! `/projects`: a visitor's workspace, its organizations, and their projects.

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::icons;
use monochange_shared::FeedbackStageCounts;
use monochange_shared::OrganizationSummary;
use monochange_shared::ProjectSummary;
use monochange_shared::project_path;

use super::avatar;
use super::link;
use super::shell;
use super::sign_in_path;
use crate::links::BOOK_URL;
use crate::server_fns::organizations;

mod feedback;
mod organization;
mod organization_key;
mod project;

/// The address of the workspace.
const PATH: &str = "/projects";

/// The workspace, its organizations and projects, and the routes their forms
/// post to.
pub fn router(state: &Arc<AppState>) -> Router<Arc<AppState>> {
	Router::new()
		.route(PATH, get(workspace))
		.merge(organization::router())
		.merge(project::router())
		.merge(feedback::router())
		.route_layer(from_fn_with_state(state.clone(), forms::same_origin))
}

async fn workspace(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let mut status = StatusCode::OK;
	let content = match (&visit.account, visit.user_id) {
		(Account::SignedIn(_), Some(user_id)) => {
			match organizations::list_organizations(&state, user_id).await {
				Ok(organizations) if organizations.is_empty() => welcome(true),
				Ok(organizations) => html::ul().children(organizations.iter().map(organization)),
				Err(error) => {
					tracing::warn!(%error, "projects could not be loaded");
					status = StatusCode::SERVICE_UNAVAILABLE;

					failure("Projects couldn't be loaded. Please reload to try again.")
				}
			}
		}
		(Account::Unverified, _) => {
			failure("Your session couldn't be loaded. ").child(link(
				&sign_in_path(PATH),
				"text-link-inline",
				"Sign in again",
			))
		}
		_ => welcome(false),
	};
	let section = html::section()
		.class("site-width dashboard-section projects-home")
		.child(html::h1().text("Your projects"))
		.child(
			html::p()
				.class("projects-intro")
				.text("One place for the products you ship."),
		)
		.child(content);

	Page::new("Your projects — monochange", section)
		.describe(super::SITE_DESCRIPTION)
		.status(status)
		.respond(&shell(), &visit)
}

fn failure(message: &str) -> HtmlElement {
	html::p()
		.class("project-empty")
		.attr("role", "alert")
		.text(message)
}

/// Where to start without any project. Without repositories, the CLI is the
/// quickest start; the GitHub App guide explains how they get connected.
fn welcome(signed_in: bool) -> HtmlElement {
	let start = if signed_in {
		link("/install", "button button-brand", "Install the CLI")
	} else {
		link(
			&sign_in_path(PATH),
			"button button-brand",
			"Continue with GitHub",
		)
	};
	let about = signed_in.then(|| {
		link(
			"/book/guide/github-app",
			"text-link",
			"About the GitHub App",
		)
	});

	html::div()
		.class("projects-empty")
		.child(
			html::div()
				.class("projects-empty-mark")
				.child(icons::logo(48, "")),
		)
		.child(
			html::div()
				.child(html::h2().text("Your next project starts here"))
				.child(html::p().text(
					"Bring your repositories together in a workspace for the products you ship.",
				))
				.child(
					html::div()
						.class("actions")
						.child(start)
						.child_opt(about)
						.child(link(BOOK_URL, "text-link", "Read the docs")),
				),
		)
}

/// One connected account: its heading, then its projects as cards.
fn organization(organization: &OrganizationSummary) -> HtmlElement {
	let path = organization.path();
	let login = &*organization.login;
	let count = match organization.projects.len() {
		1 => "1 project".to_owned(),
		count => format!("{count} projects"),
	};
	let heading = html::div()
		.class("workspace-organization-heading")
		.child(avatar(login, organization.avatar_url.as_deref()))
		.child(
			html::div()
				.child(html::h2().child(html::a().attr("href", &*path).text(login)))
				.child(html::p().text(count)),
		);
	let projects = if organization.projects.is_empty() {
		html::p()
			.class("project-empty")
			.text("No projects yet. ")
			.child(
				link(&path, "text-link", &format!("Manage {login}'s projects"))
					.child(icons::arrow()),
			)
	} else {
		let new = html::a()
			.class("project-new-toggle")
			.attr("href", format!("{path}#{}", organization::NEW_PROJECT))
			.child(icons::plus())
			.text("New project")
			.child(html::span().class("sr-only").text(format!(" in {login}")));

		html::ul()
			.class("project-grid")
			.children(
				organization
					.projects
					.iter()
					.map(|project| card(login, project)),
			)
			.child(html::li().child(new))
	};

	html::li()
		.class("workspace-organization")
		.child(heading)
		.child(projects)
}

/// One project of the account `login` as a card that links to its page, with
/// what is waiting in its feedback console.
fn card(login: &str, project: &ProjectSummary) -> HtmlElement {
	let count = match project.repository_count {
		1 => "1 repository".to_owned(),
		count => format!("{count} repositories"),
	};
	let description =
		(!project.description.is_empty()).then(|| html::p().text(&*project.description));

	html::li().child(
		html::a()
			.attr("href", project_path(login, &project.slug))
			.class("project-card")
			.child(html::h3().text(&*project.name))
			.child_opt(description)
			.child(html::p().class("project-card-meta").text(count))
			.child_opt(project.feedback_counts.map(waiting))
			.child(html::span().text("Open project ").child(icons::arrow())),
	)
}

/// What is waiting in a project's feedback console, as one line.
fn waiting(counts: FeedbackStageCounts) -> HtmlElement {
	html::p()
		.class("project-feedback-summary meta-row")
		.children(
			waiting_parts(counts)
				.into_iter()
				.map(|part| html::span().text(part)),
		)
}

/// How many feedback items need what next, leading with the maintainer's turn.
fn waiting_parts(counts: FeedbackStageCounts) -> Vec<String> {
	let parts: Vec<String> = [
		(counts.needs_triage, "needs triage", "need triage"),
		(counts.open_for_votes, "open for votes", "open for votes"),
		(
			counts.waiting_on_reporter,
			"waiting on reporter",
			"waiting on reporters",
		),
		(
			counts.planned_or_in_progress,
			"planned or in progress",
			"planned or in progress",
		),
	]
	.into_iter()
	.filter(|(count, ..)| *count > 0)
	.map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
	.collect();

	if parts.is_empty() {
		vec!["Nothing waiting on you".to_owned()]
	} else {
		parts
	}
}

/// A page that stands in for one a visitor can't see, with a way back.
pub(super) fn unavailable(status: StatusCode, title: &str, message: &str) -> Page {
	let content = html::section().class("site-width dashboard-section").child(
		html::div().class("status-page").child(
			html::div()
				.child(html::h1().text(title))
				.child(html::p().text(message))
				.child(html::div().class("actions").child(link(
					PATH,
					"button button-brand",
					"Back to your workspace",
				))),
		),
	);

	Page::new(format!("{title} — monochange"), content)
		.describe(super::SITE_DESCRIPTION)
		.status(status)
}

/// A form can only come from someone whose session ended while the page at
/// `path` was open.
fn signed_out(path: &str) -> Response {
	Redirect::to(&sign_in_path(path)).into_response()
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
