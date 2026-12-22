//! `/projects/{organization}`: an organization's projects, the form that
//! creates one, its repositories, and its AI model key.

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
use monochange_projects::repository_filter::RepositoryFilter;
use monochange_projects::repository_filter::repository_count;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Outcome;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use monochange_projects::site::repositories::RepositoryList;
use monochange_projects::site::repositories::Selection;
use monochange_projects::site::repositories::filters;
use monochange_projects::site::repositories::matching;
use monochange_projects::site::repositories::unfiltered;
use monochange_shared::OrganizationSummary;
use monochange_shared::organization_path;
use monochange_shared::project_path;

use super::PATH;
use super::avatar;
use super::card;
use super::organization_key;
use super::project;
use super::signed_out;
use super::unavailable;
use crate::server_fns::model_keys;
use crate::server_fns::model_keys::ModelKeyInput;
use crate::server_fns::organizations;
use crate::server_fns::organizations::ProjectForm;
use crate::site::breadcrumbs;
use crate::site::link;
use crate::site::shell;

/// The id of the form that creates a project.
pub(super) const NEW_PROJECT: &str = "new-project";

/// Says what a redirect back to the page did to the organization's key.
const KEY: &str = "key";
const SAVED: &str = "saved";
const REMOVED: &str = "removed";

/// What the form a visitor just submitted did.
#[derive(Default)]
pub(super) enum Answer {
	#[default]
	Nothing,
	/// Why a project wasn't created, and what the visitor entered.
	NotCreated(ProjectForm, String),
	KeySaved,
	KeyRemoved,
	/// Why the key wasn't saved, and what the visitor entered.
	KeyNotSaved(ModelKeyInput, String),
	KeyNotRemoved(String),
	KeyTested(Outcome),
}

impl Answer {
	/// What the address of the page reports, so that reloading the page never
	/// submits a form again.
	fn read(visit: &Visit) -> Self {
		match visit.query(KEY).as_deref() {
			Some(SAVED) => Self::KeySaved,
			Some(REMOVED) => Self::KeyRemoved,
			_ => Self::Nothing,
		}
	}
}

/// The page and the routes its forms post to.
pub(super) fn router() -> Router<Arc<AppState>> {
	Router::new()
		.route("/projects/{organization}", get(show))
		.route("/projects/{organization}/projects", post(create_project))
		.route("/projects/{organization}/key", post(save_key))
		.route("/projects/{organization}/key/test", post(test_key))
		.route("/projects/{organization}/key/delete", post(remove_key))
}

async fn show(
	State(state): State<Arc<AppState>>,
	Path(login): Path<String>,
	visit: Visit,
) -> Response {
	let answer = Answer::read(&visit);

	respond(&state, &visit, &login, &answer, StatusCode::OK).await
}

async fn create_project(
	State(state): State<Arc<AppState>>,
	Path(login): Path<String>,
	visit: Visit,
	Form(fields): Form<Vec<(String, String)>>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&organization_path(&login));
	};
	let form = project::read(fields);

	match organizations::create_project(&state, user_id, &login, &form).await {
		Ok(path) => Redirect::to(&path).into_response(),
		Err(error) => {
			let answer = Answer::NotCreated(form, error.to_string());

			refuse(&state, &visit, &login, &answer).await
		}
	}
}

async fn save_key(
	State(state): State<Arc<AppState>>,
	Path(login): Path<String>,
	visit: Visit,
	Form(input): Form<ModelKeyInput>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&organization_path(&login));
	};
	let input = input.for_provider();

	match model_keys::set_organization_model_key(&state, user_id, &login, &input).await {
		Ok(_) => back(&login, SAVED),
		Err(error) => {
			let answer = Answer::KeyNotSaved(input, error.to_string());

			refuse(&state, &visit, &login, &answer).await
		}
	}
}

async fn test_key(
	State(state): State<Arc<AppState>>,
	Path(login): Path<String>,
	visit: Visit,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&organization_path(&login));
	};
	let answer = Answer::KeyTested(organization_key::probe(&state, user_id, &login).await);

	respond(&state, &visit, &login, &answer, StatusCode::OK).await
}

async fn remove_key(
	State(state): State<Arc<AppState>>,
	Path(login): Path<String>,
	visit: Visit,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out(&organization_path(&login));
	};

	match model_keys::delete_organization_model_key(&state, user_id, &login).await {
		Ok(()) => back(&login, REMOVED),
		Err(error) => {
			let answer = Answer::KeyNotRemoved(error.to_string());

			refuse(&state, &visit, &login, &answer).await
		}
	}
}

/// Returns to the page, which reports what happened to the key.
fn back(login: &str, outcome: &str) -> Response {
	let page = organization_path(login);

	Redirect::to(&format!(
		"{page}?{KEY}={outcome}#{}",
		organization_key::SECTION
	))
	.into_response()
}

async fn refuse(state: &AppState, visit: &Visit, login: &str, answer: &Answer) -> Response {
	respond(
		state,
		visit,
		login,
		answer,
		StatusCode::UNPROCESSABLE_ENTITY,
	)
	.await
}

async fn respond(
	state: &AppState,
	visit: &Visit,
	login: &str,
	answer: &Answer,
	status: StatusCode,
) -> Response {
	let (organization, key) = match visit.user_id {
		Some(user_id) => {
			tokio::join!(
				organizations::organization_overview(state, user_id, login),
				model_keys::organization_model_key(state, user_id, login),
			)
		}
		None => (Ok(None), Ok(None)),
	};
	let organization = match organization {
		Ok(Some(organization)) => organization,
		Ok(None) => {
			return unavailable(
				StatusCode::NOT_FOUND,
				"Organization not found",
				"It isn't connected, or you're not one of its owners.",
			)
			.respond(&shell(), visit);
		}
		Err(error) => {
			tracing::warn!(%error, "an organization could not be loaded");

			return unavailable(
				StatusCode::SERVICE_UNAVAILABLE,
				"This organization couldn't be loaded",
				"Please reload the page to try again.",
			)
			.respond(&shell(), visit);
		}
	};
	let selection = Selection {
		filter: RepositoryFilter {
			organization: None,
			..Selection::of(visit).filter
		},
		..Selection::of(visit)
	};
	let login = &*organization.login;
	let has_key = organization.supports_projects && !organization.personal;
	let content = html::section()
		.class("site-width dashboard-section")
		.child(breadcrumbs(&[(PATH, "Projects")], login))
		.child(heading(&organization))
		.child(projects(&organization, answer))
		.child(repositories(&organization, &selection))
		.child_opt(has_key.then(|| organization_key::section(login, &key, answer)));

	Page::new(format!("{login} — monochange"), content)
		.describe(crate::site::SITE_DESCRIPTION)
		.workspace()
		.status(status)
		.respond(&shell(), visit)
}

fn heading(organization: &OrganizationSummary) -> HtmlElement {
	let kind = if organization.personal {
		"Personal account"
	} else {
		"GitHub organization"
	};
	let connected = format!(
		"{} connected",
		repository_count(organization.repositories.len())
	);

	html::div()
		.class("workspace-heading")
		.child(avatar(
			&organization.login,
			organization.avatar_url.as_deref(),
		))
		.child(
			html::div()
				.child(html::h1().text(&*organization.login))
				.child(
					html::p()
						.class("meta-row")
						.child(html::span().text(kind))
						.child(html::span().text(connected)),
				),
		)
}

fn projects(organization: &OrganizationSummary, answer: &Answer) -> HtmlElement {
	let login = &*organization.login;
	let none = organization.projects.is_empty();
	let empty = none.then(|| {
		html::p().class("project-empty").text("No projects yet. A project brings several of this organization's repositories together under one name.")
	});
	// "New project" closes the grid as one more card, so creating a project
	// starts where the projects are.
	let new = organization.supports_projects.then(|| {
		html::li()
			.class("project-new")
			.child(new(organization, answer))
	});
	let grid = (new.is_some() || !none).then(|| {
		html::ul()
			.class("project-grid")
			.children(
				organization
					.projects
					.iter()
					.map(|project| card(login, project)),
			)
			.child_opt(new)
	});
	let unconfirmed = (!organization.supports_projects).then(|| {
		html::p().class("form-note").text("monochange is still confirming this account with GitHub. Reload the page in a moment to create projects.")
	});

	html::section()
		.class("repository-section")
		.attr("aria-labelledby", "projects-title")
		.child(
			html::div()
				.class("repository-heading")
				.child(html::h2().id("projects-title").text("Projects"))
				.child(html::p().text("Group repositories that ship one product.")),
		)
		.child_opt(empty)
		.child_opt(grid)
		.child_opt(unconfirmed)
}

/// The form that creates a project.
fn new(organization: &OrganizationSummary, answer: &Answer) -> HtmlElement {
	let nothing = ProjectForm::default();
	let (draft, failure) = match answer {
		Answer::NotCreated(draft, reason) => (draft, Some(&**reason)),
		_ => (&nothing, None),
	};
	let hint = format!(
		"Its address comes from the name: a project named Invoices lives at {}",
		project_path(&organization.login, "invoices")
	);
	let form = forms::post(format!("{}/projects", organization.path()), NEW_PROJECT)
		.class("project-form")
		.child(project::fields(
			draft,
			Some(&hint),
			&organization.repositories,
		))
		.child(forms::failure(failure))
		.child(forms::submit(Submit {
			class: "button button-brand",
			label: "Create project",
			pending: "Creating…",
			subject: "",
		}));

	html::details()
		.id(NEW_PROJECT)
		.bool_attr("open", failure.is_some())
		.child(
			html::summary()
				.class("project-new-toggle")
				.child(icons::plus())
				.text("New project"),
		)
		.child(form)
}

fn repositories(organization: &OrganizationSummary, selection: &Selection) -> HtmlElement {
	let login = &*organization.login;
	let path = organization.path();
	let filter = &selection.filter;
	let total = organization.repositories.len();
	let matches = selection.matches(login, &organization.repositories);
	let count = html::p()
		.attr("aria-live", "polite")
		.child(unfiltered(
			format!("{} connected", repository_count(total)),
			filter.is_active(),
		))
		.child(matching("data-total", matches, total, filter.is_active()));
	let list = RepositoryList {
		path: &path,
		login,
		alone: true,
		repositories: &organization.repositories,
		selection,
	};

	html::section()
		.class("repository-section")
		.id("repositories")
		.attr("aria-labelledby", "repositories-title")
		.child(
			html::div()
				.class("repository-heading")
				.child(html::h2().id("repositories-title").text("Repositories"))
				.child(count),
		)
		.child(
			html::p().class("repository-keys-link").child(
				link(
					"/dashboard",
					"text-link",
					"Choose AI model keys in Repositories and keys ",
				)
				.child(icons::arrow()),
			),
		)
		.child(filters(&path, filter, &[]))
		.child(list.render(|_| HtmlNode::fragment([])))
}

#[cfg(test)]
#[path = "__tests__/organization_tests.rs"]
mod tests;
