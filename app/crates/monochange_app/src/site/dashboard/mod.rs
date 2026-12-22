//! `/dashboard`: the connected repositories, and which AI model key each uses.
//!
//! The page waits only for the repositories and the link that connects more.
//! The notices that need a GitHub lookup per account or repository have pages
//! of their own, which the workspace script loads into this one. Those pages
//! and the forms are under `/repositories/`, because addresses below
//! `/dashboard/` redirect to the projects that used to be there.

use std::sync::Arc;

use axum::Form;
use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_projects::server_fns::Refusal;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::icons;
use monochange_projects::site::repositories::Selection;
use monochange_shared::DashboardModelConfig;
use monochange_shared::OrganizationSummary;
use monochange_shared::SessionUser;
use serde::Deserialize;

use super::breadcrumbs;
use super::link;
use super::shell;
use super::sign_in_path;
use crate::links::BOOK_URL;
use crate::links::FIRST_PLAN_URL;
use crate::server_fns::installation;
use crate::server_fns::installation::InstallationLink;
use crate::server_fns::model_keys;
use crate::server_fns::model_keys::ModelKeyInput;
use crate::server_fns::organizations;
use crate::server_fns::repos;

mod accounts;
mod setup;

/// The address of the page.
const PATH: &str = "/dashboard";
const TITLE: &str = "Repositories and keys";

/// Names the repository whose key a redirect back to the page saved.
const SAVED: &str = "saved";
/// Names the repository that got a new key.
const ADDED: &str = "added";
/// Names the repository whose form for a new key is open.
const NEW_KEY: &str = "new-key";

/// What the form a visitor just submitted did, or which form they opened.
#[derive(Default)]
enum Answer {
	#[default]
	Nothing,
	/// The repository uses the key chosen for it.
	Saved(i32),
	/// The repository uses a key that was just added.
	Added(i32),
	/// Why the repository doesn't use the key chosen for it.
	NotSaved(i32, String),
	/// The open form that adds a key for a repository.
	NewKey {
		repository: i32,
		draft: ModelKeyInput,
		failure: Option<String>,
	},
}

impl Answer {
	/// What the address of the page reports.
	fn read(visit: &Visit) -> Self {
		let repository = |name: &str| visit.query(name)?.parse().ok();

		if let Some(repository) = repository(SAVED) {
			Self::Saved(repository)
		} else if let Some(repository) = repository(ADDED) {
			Self::Added(repository)
		} else if let Some(repository) = repository(NEW_KEY) {
			Self::NewKey {
				repository,
				draft: ModelKeyInput::default(),
				failure: None,
			}
		} else {
			Self::Nothing
		}
	}

	/// The repository it is about.
	fn repository(&self) -> Option<i32> {
		match self {
			Self::Nothing => None,
			Self::Saved(repository)
			| Self::Added(repository)
			| Self::NotSaved(repository, _)
			| Self::NewKey { repository, .. } => Some(*repository),
		}
	}
}

/// The page, the routes its forms post to, and the notices it loads.
pub fn router(state: &Arc<AppState>) -> Router<Arc<AppState>> {
	Router::new()
		.route(PATH, get(show))
		.route("/repositories/{repository}/key", post(choose_key))
		.route("/repositories/{repository}/keys", post(add_key))
		.route(setup::PERMISSIONS_PATH, get(setup::permissions))
		.route(
			setup::RELEASE_CUTS_PATH,
			get(setup::release_cuts).post(setup::open_release_cut),
		)
		.route_layer(from_fn_with_state(state.clone(), forms::same_origin))
}

async fn show(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let answer = Answer::read(&visit);

	respond(&state, &visit, &answer, StatusCode::OK).await
}

/// The key a repository should use; empty for none.
#[derive(Deserialize)]
struct KeyChoice {
	model_key_id: String,
}

async fn choose_key(
	State(state): State<Arc<AppState>>,
	Path(repository): Path<i32>,
	visit: Visit,
	Form(choice): Form<KeyChoice>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let saved =
		model_keys::set_repository_model_link(&state, user_id, repository, &choice.model_key_id)
			.await;

	match saved {
		Ok(()) => back_to_repository(&visit, SAVED, repository),
		Err(error) => {
			let answer = Answer::NotSaved(repository, error.to_string());

			respond(&state, &visit, &answer, StatusCode::UNPROCESSABLE_ENTITY).await
		}
	}
}

async fn add_key(
	State(state): State<Arc<AppState>>,
	Path(repository): Path<i32>,
	visit: Visit,
	Form(input): Form<ModelKeyInput>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let input = input.for_provider();
	let added =
		model_keys::create_and_link_user_model_key(&state, user_id, repository, &input).await;

	match added {
		Ok(_) => back_to_repository(&visit, ADDED, repository),
		Err(error) => {
			let answer = Answer::NewKey {
				repository,
				draft: input,
				failure: Some(error.to_string()),
			};

			respond(&state, &visit, &answer, StatusCode::UNPROCESSABLE_ENTITY).await
		}
	}
}

/// Returns to the repository in the list the visitor was looking at, so that
/// reloading the page never submits a form again.
fn back_to_repository(visit: &Visit, outcome: &str, repository: i32) -> Response {
	let id = repository.to_string();
	let page = Selection::of(visit).href(PATH, &[(outcome, &id)]);

	Redirect::to(&format!("{page}#repository-{id}")).into_response()
}

/// A form can only come from someone whose session ended while the page was
/// open.
fn signed_out() -> Response {
	Redirect::to(&sign_in_path(PATH)).into_response()
}

/// Everything the page shows about the visitor's repositories.
struct Workspace {
	accounts: Vec<OrganizationSummary>,
	/// The keys to choose from, unless they couldn't be loaded. The
	/// repositories still show without them.
	keys: Option<DashboardModelConfig>,
}

async fn load(state: &AppState, user_id: i32) -> Result<Workspace, Refusal> {
	let repositories = repos::accessible_repositories(state, user_id).await?;
	let keys = model_keys::dashboard_model_config(state, user_id, &repositories)
		.await
		.inspect_err(|error| tracing::warn!(%error, "AI model keys could not be loaded"))
		.ok();
	let accounts = organizations::organization_summaries(state, repositories).await?;

	Ok(Workspace { accounts, keys })
}

async fn respond(state: &AppState, visit: &Visit, answer: &Answer, status: StatusCode) -> Response {
	let (user, user_id) = match (&visit.account, visit.user_id) {
		(Account::SignedIn(user), Some(user_id)) => (user, user_id),
		(Account::Unverified, _) => {
			return page(notice(
				"Your session couldn't be loaded",
				"Please sign in again to continue.",
			))
			.respond(&shell(), visit);
		}
		_ => {
			return page(notice(
				"Your workspace starts here.",
				"Sign in with GitHub to see your connected repositories.",
			))
			.respond(&shell(), visit);
		}
	};
	let (workspace, connection) =
		tokio::join!(load(state, user_id), installation::installation_link(state));
	let workspace = match workspace {
		Ok(workspace) => workspace,
		Err(error) => {
			tracing::warn!(%error, "repositories could not be loaded");

			return page(notice(
				"Repositories couldn't be loaded",
				"Please reload the page to try again.",
			))
			.respond(&shell(), visit);
		}
	};
	let content = content(user, &workspace, &connection, &Selection::of(visit), answer);
	let mut response = page(content).status(status).respond(&shell(), visit);

	if let Ok(Some(link)) = &connection
		&& let Ok(cookie) = HeaderValue::from_str(&link.cookie.encoded().to_string())
	{
		response.headers_mut().append(SET_COOKIE, cookie);
	}

	response
}

fn page(content: HtmlElement) -> Page {
	let section = html::section()
		.class("site-width dashboard-section")
		.child(content);

	Page::new(format!("{TITLE} — monochange"), section)
		.describe(super::SITE_DESCRIPTION)
		.workspace()
}

fn notice(title: &str, message: &str) -> HtmlElement {
	html::div().class("status-page").child(
		html::div()
			.child(icons::logo(64, "mx-auto"))
			.child(html::h1().text(title))
			.child(html::p().text(message))
			.child(
				html::div()
					.class("actions")
					.child(link(
						"/login",
						"button button-brand",
						"Continue with GitHub",
					))
					.child(link(BOOK_URL, "text-link", "Read the docs")),
			),
	)
}

fn content(
	user: &SessionUser,
	workspace: &Workspace,
	connection: &Result<Option<InstallationLink>, Refusal>,
	selection: &Selection,
	answer: &Answer,
) -> HtmlElement {
	let avatar = user.github_avatar_url.as_deref().map(|url| {
		html::img()
			.attr("src", url)
			.attr("alt", "")
			.attr("width", "56")
			.attr("height", "56")
	});
	let heading = html::div()
		.class("workspace-heading")
		.child_opt(avatar)
		.child(html::div().child(html::h1().text(TITLE)).child(
			html::p().class("workspace-lede").text(format!(
				"Signed in as {}. Choose which AI model key each repository uses.",
				user.github_login
			)),
		));
	let guide = html::div()
		.class("workspace-guide")
		.child(html::h2().text("Plan a release from your CLI"))
		.child(html::p().text("Use the CLI locally or in your existing CI workflow to configure and review each repository's release plan."))
		.child(link(FIRST_PLAN_URL, "text-link", "Plan your first release").child(icons::arrow()));
	let notices = (!workspace.accounts.is_empty()).then(setup::notices);

	html::div()
		.child(breadcrumbs(&[("/projects", "Projects")], TITLE))
		.child(heading)
		.children(notices.into_iter().flatten())
		.child(setup::connection(connection))
		.child(accounts::section(workspace, selection, answer))
		.child(guide)
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
