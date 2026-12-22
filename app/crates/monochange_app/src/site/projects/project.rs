//! `/projects/{organization}/projects/{project}`: the repositories a project
//! brings together, and its settings.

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
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_projects::projects::MAX_DESCRIPTION_CHARS;
use monochange_projects::projects::MAX_NAME_CHARS;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use monochange_projects::site::repositories::picker;
use monochange_shared::ProjectDetails;
use monochange_shared::ProjectRepositoryView;
use monochange_shared::RepoInfo;
use monochange_shared::feedback_console_path;
use monochange_shared::organization_path;
use monochange_shared::project_path;

use super::PATH;
use super::signed_out;
use super::unavailable;
use super::waiting;
use crate::links::FIRST_PLAN_URL;
use crate::server_fns::organizations;
use crate::server_fns::organizations::ProjectForm;
use crate::server_fns::portal::portal_path;
use crate::site::breadcrumbs;
use crate::site::link;
use crate::site::shell;

/// The id of the form that deletes the project, which its answer renews.
const DELETE: &str = "delete-project";
/// Says that a redirect back to the page saved the project's changes.
const SAVED: &str = "saved";

/// What the form a visitor just submitted did.
#[derive(Default)]
enum Answer {
	#[default]
	Nothing,
	Saved,
	/// The changes that weren't saved.
	NotSaved(ProjectForm, String),
	NotDeleted(String),
}

/// The organization and project in the address.
type Address = Path<(String, String)>;

/// The page and the routes its forms post to.
pub(super) fn router() -> Router<Arc<AppState>> {
	let path = "/projects/{organization}/projects/{project}";

	Router::new()
		.route(path, get(show).post(update))
		.route(&format!("{path}/delete"), post(delete))
}

async fn show(State(state): State<Arc<AppState>>, address: Address, visit: Visit) -> Response {
	let answer = match visit.query(SAVED) {
		Some(_) => Answer::Saved,
		None => Answer::Nothing,
	};

	respond(&state, &visit, &address, &answer, StatusCode::OK).await
}

async fn update(
	State(state): State<Arc<AppState>>,
	address: Address,
	visit: Visit,
	Form(fields): Form<Vec<(String, String)>>,
) -> Response {
	let Path((organization, project)) = &address;
	let Some(user_id) = visit.user_id else {
		return signed_out(&project_path(organization, project));
	};
	let form = read(fields);

	match organizations::update_project(&state, user_id, organization, project, &form).await {
		Ok(path) => Redirect::to(&format!("{path}?{SAVED}=1")).into_response(),
		Err(error) => {
			let answer = Answer::NotSaved(form, error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
}

async fn delete(State(state): State<Arc<AppState>>, address: Address, visit: Visit) -> Response {
	let Path((organization, project)) = &address;
	let Some(user_id) = visit.user_id else {
		return signed_out(&project_path(organization, project));
	};

	match organizations::delete_project(&state, user_id, organization, project).await {
		Ok(path) => Redirect::to(&path).into_response(),
		Err(error) => {
			let answer = Answer::NotDeleted(error.to_string());

			refuse(&state, &visit, &address, &answer).await
		}
	}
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
	Path((organization, project)): &Address,
	answer: &Answer,
	status: StatusCode,
) -> Response {
	let details = match visit.user_id {
		Some(user_id) => {
			organizations::project_overview(state, user_id, organization, project).await
		}
		None => Ok(None),
	};

	match details {
		Ok(Some(details)) => page(&details, answer).status(status),
		Ok(None) => not_found(),
		Err(error) => {
			tracing::warn!(%error, "a project could not be loaded");

			unavailable(
				StatusCode::SERVICE_UNAVAILABLE,
				"This project couldn't be loaded",
				"Please reload the page to try again.",
			)
		}
	}
	.respond(&shell(), visit)
}

pub(super) fn not_found() -> Page {
	unavailable(
		StatusCode::NOT_FOUND,
		"Project not found",
		"It may have been renamed or deleted, or it belongs to an organization you don't own.",
	)
}

/// What a project's form sent. Every chosen repository is a field of its own.
pub(super) fn read(fields: Vec<(String, String)>) -> ProjectForm {
	let mut form = ProjectForm::default();

	for (name, value) in fields {
		match &*name {
			"name" => form.name = value,
			"description" => form.description = value,
			"repositories" => form.repositories.push(value),
			_ => {}
		}
	}

	form
}

/// The fields of a project's form, filled in with `form`. `repositories` are
/// the ones to choose from.
pub(super) fn fields(
	form: &ProjectForm,
	name_hint: Option<&str>,
	repositories: &[RepoInfo],
) -> HtmlNode {
	let hint = "project-address-hint";
	let name = html::label()
		.class("field")
		.child(html::span().text("Name"))
		.child(
			html::input()
				.attr("name", "name")
				.bool_attr("required", true)
				.attr("maxlength", MAX_NAME_CHARS.to_string())
				.attr("autocomplete", "off")
				.attr_opt("aria-describedby", name_hint.map(|_| hint))
				.attr("value", &*form.name),
		);
	let name_hint = name_hint.map(|text| html::p().class("field-hint").id(hint).text(text));
	let description = html::label()
		.class("field")
		.child(
			html::span()
				.text("Description ")
				.child(html::small().text("(optional)")),
		)
		.child(
			html::textarea()
				.attr("name", "description")
				.attr("rows", "2")
				.attr("maxlength", MAX_DESCRIPTION_CHARS.to_string())
				.text(&*form.description),
		);

	HtmlNode::fragment(
		[Some(name), name_hint, Some(description)]
			.into_iter()
			.flatten()
			.chain([picker(repositories, &form.repositories)])
			.map(HtmlNode::from),
	)
}

fn page(details: &ProjectDetails, answer: &Answer) -> Page {
	let organization = &*details.organization;
	let project = &details.project;
	let description =
		(!project.description.is_empty()).then(|| html::p().text(&*project.description));
	let above = [
		(PATH, "Projects"),
		(&organization_path(organization), organization),
	];
	let content = html::section()
		.class("site-width dashboard-section")
		.child(breadcrumbs(&above, &project.name))
		.child(
			html::div()
				.class("project-heading")
				.child(html::h1().text(&*project.name))
				.child_opt(description),
		)
		.child(feedback(details))
		.child(repositories(&details.repositories))
		.child(releases())
		.child(settings(details, answer));

	Page::new(format!("{} — monochange", project.name), content)
		.describe(crate::site::SITE_DESCRIPTION)
		.workspace()
}

/// A section named `title`, whose heading may say more in `count`.
fn section(id: &str, title: &str, count: Option<String>) -> HtmlElement {
	html::section()
		.class("repository-section")
		.attr("aria-labelledby", id)
		.child(
			html::div()
				.class("repository-heading")
				.child(html::h2().id(id).text(title))
				.child_opt(count.map(|count| html::p().text(count))),
		)
}

fn feedback(details: &ProjectDetails) -> HtmlElement {
	let organization = &*details.organization;
	let project = &details.project;

	section("project-feedback-title", "Feedback", None)
		.child(html::p().class("section-lede").text("Bugs and ideas visitors share about this project, with triage, votes, and the decisions that turn them into issues."))
		.child_opt(project.feedback_counts.map(waiting))
		.child(
			html::div()
				.class("actions")
				.child(link(
					&feedback_console_path(organization, &project.slug),
					"button button-brand",
					"Open the feedback console",
				))
				.child(link(
					&portal_path(organization, &project.slug),
					"text-link",
					"Open the public portal",
				)),
		)
}

fn repositories(repositories: &[ProjectRepositoryView]) -> HtmlElement {
	let disconnected = repositories
		.iter()
		.any(|repository| repository.private.is_none())
		.then(|| {
			html::p().class("form-note").text("Disconnected repositories stay in the project and come back when the GitHub App is installed on them again.")
		});
	let list = if repositories.is_empty() {
		html::p().class("project-empty").text(
			"No repositories in this project yet. Choose them under Edit project in Settings.",
		)
	} else {
		html::ul()
			.class("repository-list")
			.children(repositories.iter().map(repository))
	};

	section(
		"project-repositories-title",
		"Repositories",
		Some(format!("{} in this project", repositories.len())),
	)
	.child_opt(disconnected)
	.child(list)
}

fn repository(repository: &ProjectRepositoryView) -> HtmlElement {
	let full_name = &*repository.full_name;
	let name = full_name.rsplit('/').next().unwrap_or(full_name);
	let state = match repository.private {
		Some(true) => "Private",
		Some(false) => "Public",
		None => "Disconnected",
	};
	let link = link(
		&format!("https://github.com/{full_name}"),
		"repository-link",
		name,
	)
	.attr("rel", "external noopener noreferrer")
	.child(html::span().class("sr-only").text(" on GitHub"))
	.child(icons::external());

	html::li()
		.child(html::h3().child(link))
		.child(html::span().class("chip").text(state))
}

fn releases() -> HtmlElement {
	section("project-releases-title", "Releases", None)
		.child(html::p().class("section-lede").text("monochange plans each release from the changesets in these repositories. Preview what ships next from your terminal or CI, before anything is published."))
		.child(
			html::pre()
				.class("command-block project-command")
				.child(html::code().text("monochange preview --diff")),
		)
		.child(
			html::div().class("actions").child(
				link(FIRST_PLAN_URL, "text-link", "Plan your first release ").child(icons::arrow()),
			),
		)
}

fn settings(details: &ProjectDetails, answer: &Answer) -> HtmlElement {
	let saved = matches!(answer, Answer::Saved).then_some("Changes saved.");

	section("project-settings-title", "Settings", None)
		.child(forms::notice(saved))
		.child(
			html::div()
				.class("project-settings-actions")
				.child(edit(details, answer))
				.child(delete_form(details, answer)),
		)
}

fn edit(details: &ProjectDetails, answer: &Answer) -> HtmlElement {
	let saved = ProjectForm {
		name: details.project.name.clone(),
		description: details.project.description.clone(),
		repositories: details
			.repositories
			.iter()
			.map(|repository| repository.full_name.clone())
			.collect(),
	};
	let (form, failure) = match answer {
		Answer::NotSaved(form, reason) => (form, Some(&**reason)),
		_ => (&saved, None),
	};
	// The name and the repositories are all over the page.
	let form = forms::post(path(details), "main-content")
		.class("project-form")
		.child(fields(form, None, &details.available))
		.child(forms::failure(failure))
		.child(forms::submit(Submit {
			class: "button button-brand",
			label: "Save changes",
			pending: "Saving…",
			subject: "",
		}));

	html::details()
		.class("project-form-panel")
		.bool_attr("open", failure.is_some())
		.child(
			html::summary()
				.class("button button-quiet")
				.text("Edit project"),
		)
		.child(form)
}

fn delete_form(details: &ProjectDetails, answer: &Answer) -> HtmlElement {
	let failure = match answer {
		Answer::NotDeleted(reason) => Some(&**reason),
		_ => None,
	};
	let form = forms::post(format!("{}/delete", path(details)), DELETE)
		.class("project-form")
		.child(html::p().text("Deleting a project removes it from monochange. Its repositories stay connected and nothing changes on GitHub."))
		.child(forms::failure(failure))
		.child(forms::submit(Submit {
			class: "button button-danger",
			label: "Delete this project",
			pending: "Deleting…",
			subject: "",
		}));

	html::details()
		.class("project-form-panel danger-zone")
		.id(DELETE)
		.bool_attr("open", failure.is_some())
		.child(
			html::summary()
				.class("button button-quiet button-danger-quiet")
				.text("Delete project"),
		)
		.child(form)
}

fn path(details: &ProjectDetails) -> String {
	project_path(&details.organization, &details.project.slug)
}

#[cfg(test)]
#[path = "__tests__/project_tests.rs"]
mod tests;
