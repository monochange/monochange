//! Setting repositories up: connecting them on GitHub, approving the app's
//! permissions, and switching busy ones to frozen release cuts.

use std::sync::Arc;

use axum::Form;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_projects::server_fns::Refusal;
use monochange_projects::site::Page;
use monochange_projects::site::Visit;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use monochange_shared::PermissionUpdate;
use monochange_shared::ReleaseCutSetupResult;
use monochange_shared::ReleaseCutSuggestion;
use serde::Deserialize;

use super::PATH;
use super::TITLE;
use super::signed_out;
use crate::server_fns::installation;
use crate::server_fns::installation::InstallationLink;
use crate::site::breadcrumbs;
use crate::site::link;
use crate::site::shell;

pub(super) const PERMISSIONS_PATH: &str = "/repositories/permissions";
pub(super) const RELEASE_CUTS_PATH: &str = "/repositories/release-cuts";

const PERMISSIONS: &str = "permission-updates";
const RELEASE_CUTS: &str = "release-cuts";

/// Where the dashboard shows the notices. The workspace script loads each from
/// its own page, which a visitor without the script opens instead.
pub(super) fn notices() -> [HtmlElement; 2] {
	[
		(
			PERMISSIONS,
			PERMISSIONS_PATH,
			"Check for GitHub permissions to approve",
		),
		(
			RELEASE_CUTS,
			RELEASE_CUTS_PATH,
			"Check for repositories that merge often enough for frozen release cuts",
		),
	]
	.map(|(id, path, text)| {
		html::div()
			.id(id)
			.attr("data-load", path)
			.child(html::noscript().child(html::p().child(link(path, "text-link", text))))
	})
}

/// The link that connects repositories. Each page load ties a new link to the
/// browser, so the workspace script renews the panel whenever it renews
/// anything else.
pub(super) fn connection(link_result: &Result<Option<InstallationLink>, Refusal>) -> HtmlElement {
	let panel = html::section()
		.class("connection-panel")
		.id("connection")
		.attr("data-fresh", "")
		.attr("aria-label", "Connect repositories on GitHub");

	match link_result {
		Ok(Some(installation)) => {
			panel
				.child(html::h2().text("Connect your repositories"))
				.child(html::p().text("Choose all repositories or selected repositories on GitHub, then return to your workspace. Organization repositories are visible to the installer while they remain an organization owner."))
				.child(
					link(
						&installation.url,
						"button button-brand",
						"Connect repositories on GitHub",
					)
					.attr("rel", "external"),
				)
		}
		Ok(None) => {
			panel.child(
				html::div()
					.class("availability-note")
					.child(html::h2().text("The monochange GitHub App isn't available yet"))
					.child(html::p().text("New repositories can't be connected until it is. The CLI works now, and repositories you already connected keep working."))
					.child(
						link("/install#github-app", "text-link", "About the GitHub App")
							.child(icons::arrow()),
					),
			)
		}
		Err(_) => {
			panel
				.child(html::h2().text("Repository setup couldn't be loaded"))
				.child(html::p().text("Please reload the page to try again."))
				.child(link(PATH, "text-link", "Try again"))
		}
	}
}

/// A notice on a page of its own.
fn page(title: &str, content: impl IntoIterator<Item = HtmlElement>) -> Page {
	let section = html::section()
		.class("site-width dashboard-section")
		.child(breadcrumbs(
			&[("/projects", "Projects"), (PATH, TITLE)],
			title,
		))
		.child(html::h1().text(title))
		.children(content);

	Page::new(format!("{title} — monochange"), section)
		.describe(crate::site::SITE_DESCRIPTION)
		.workspace()
}

/// `notice` in the element called `id`, or that element and `otherwise`.
fn loaded(id: &str, notice: Option<HtmlElement>, otherwise: &str) -> [HtmlElement; 2] {
	let found = notice.is_some();

	[
		html::div().id(id).child_opt(notice),
		html::p()
			.class("project-empty")
			.bool_attr("hidden", found)
			.text(otherwise),
	]
}

/// The accounts whose installation waits for an owner to approve the app's
/// new permissions.
pub(super) async fn permissions(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let updates = installation::permission_updates(&state, user_id).await;
	let otherwise = if updates.is_ok() {
		"No account needs to approve anything right now."
	} else {
		"The permissions couldn't be checked. Reload the page to try again."
	};
	let notice = updates
		.ok()
		.filter(|updates| !updates.is_empty())
		.map(|updates| permission_notice(&updates));

	page("GitHub permissions", loaded(PERMISSIONS, notice, otherwise)).respond(&shell(), &visit)
}

fn permission_notice(updates: &[PermissionUpdate]) -> HtmlElement {
	let accounts = updates.iter().map(|update| {
		html::li()
			.child(
				html::div()
					.child(html::h3().text(&*update.account))
					.child(html::p().text(&*update.missing)),
			)
			.child(external(
				&update.review_url,
				"button button-quiet",
				"Review on GitHub",
			))
	});

	html::section()
		.class("permission-update")
		.attr("aria-labelledby", "permission-update-title")
		.child(
			html::h2()
				.id("permission-update-title")
				.text("Approve monochange's new GitHub permissions"),
		)
		.child(html::p().text("monochange now asks GitHub for more access. Until an owner of each account below approves the request, monochange keeps the access it has today. You don't need to sign in again."))
		.child(html::ul().children(accounts))
}

/// A link that opens GitHub in a tab of its own.
fn external(href: &str, class: &str, text: &str) -> HtmlElement {
	link(href, class, text)
		.attr("target", "_blank")
		.attr("rel", "external noopener noreferrer")
}

/// The repositories that merge so often that frozen release cuts would help.
pub(super) async fn release_cuts(State(state): State<Arc<AppState>>, visit: Visit) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let suggestions = installation::release_cut_suggestions(&state, user_id).await;
	let otherwise = if suggestions.is_ok() {
		"No repository merges often enough to need frozen release cuts right now."
	} else {
		"Your repositories couldn't be checked. Reload the page to try again."
	};
	let notice = suggestions
		.ok()
		.filter(|suggestions| !suggestions.is_empty())
		.map(|suggestions| release_cut_notice(&suggestions));

	page(
		"Frozen release cuts",
		loaded(RELEASE_CUTS, notice, otherwise),
	)
	.respond(&shell(), &visit)
}

fn release_cut_notice(suggestions: &[ReleaseCutSuggestion]) -> HtmlElement {
	html::section()
		.class("release-cut-suggestion")
		.attr("aria-labelledby", "release-cut-suggestion-title")
		.child(
			html::h2()
				.id("release-cut-suggestion-title")
				.text("Switch high-velocity repositories to frozen release cuts"),
		)
		.child(html::p().text("These repositories merged more than 1 pull request every 10 minutes for at least an hour in the last 24 hours. Under rolling release PRs, fast merges overwrite the release branch and restart CI before it can finish. Frozen release cuts let main keep moving while release CI finishes uninterrupted."))
		.child(html::ul().children(suggestions.iter().map(release_cut_suggestion)))
}

/// The id of the element that says how setting `repository` up went.
fn outcome_id(repository: &str) -> String {
	format!("release-cut-{repository}")
}

fn release_cut_suggestion(suggestion: &ReleaseCutSuggestion) -> HtmlElement {
	let repository = &*suggestion.repository;
	let prompt = format!("release-cut-prompt-{repository}");
	let about = html::p()
		.text(format!("{} · ", suggestion.burst_summary))
		.child(link(
			&suggestion.guide_url,
			"text-link",
			"How frozen cuts work",
		));
	let attribution = (!suggestion.cohorts.is_empty()).then(|| {
		html::p().text("These merges are counted for the whole repository. monochange.dev can't tell which cohort they belong to, so choose the busy one. The other cohorts keep their strategy.")
	});
	let setup = forms::post(RELEASE_CUTS_PATH, &outcome_id(repository))
		.child(forms::hidden("repository", repository))
		.child_opt(cohort_choice(&suggestion.cohorts))
		.child(forms::submit(Submit {
			class: "button button-brand",
			label: "Open setup PR",
			pending: "Opening setup PR…",
			subject: &format!("for {repository}"),
		}));
	// Copying needs the workspace script, which shows the button.
	let copy = html::button()
		.attr("type", "button")
		.class("button button-quiet")
		.bool_attr("hidden", true)
		.attr("data-copy-from", &*prompt)
		.attr("data-copied", "Copied prompt for agent")
		.text("Copy prompt for agent");

	html::li()
		.class("release-cut-suggestion-item")
		.child(
			html::div()
				.class("suggestion-header")
				.child(
					html::div()
						.class("suggestion-meta")
						.child(html::h3().text(repository))
						.child(about)
						.child_opt(attribution),
				)
				.child(
					html::div()
						.class("suggestion-actions")
						.child(setup)
						.child(copy),
				),
		)
		.child(outcome(repository))
		.child(
			html::details()
				.class("agent-prompt-details")
				.child(html::summary().text("Preview prompt for your coding agent"))
				.child(html::pre().child(html::code().id(prompt).text(&*suggestion.agent_prompt))),
		)
}

/// Asks which release cohort to switch, in a repository that has any.
fn cohort_choice(cohorts: &[String]) -> Option<HtmlElement> {
	if cohorts.is_empty() {
		return None;
	}

	let choices = cohorts
		.iter()
		.map(|cohort| html::option().attr("value", &**cohort).text(&**cohort));
	let choice = html::select()
		.attr("name", "cohort")
		.bool_attr("required", true)
		.child(html::option().attr("value", "").text("Choose a cohort"))
		.children(choices);

	Some(
		html::label()
			.class("field")
			.child(html::span().text("Release cohort"))
			.child(choice),
	)
}

fn outcome(repository: &str) -> HtmlElement {
	html::div()
		.class("suggestion-status")
		.id(outcome_id(repository))
}

/// The repository to set up, and the release cohort to switch if it has any.
#[derive(Deserialize)]
pub(super) struct ReleaseCutSetup {
	repository: String,
	cohort: Option<String>,
}

/// Opens the pull request that sets frozen release cuts up. Opening it again
/// updates the same pull request, so the answer needs no redirect.
pub(super) async fn open_release_cut(
	State(state): State<Arc<AppState>>,
	visit: Visit,
	Form(form): Form<ReleaseCutSetup>,
) -> Response {
	let Some(user_id) = visit.user_id else {
		return signed_out();
	};
	let cohort = form.cohort.as_deref().filter(|cohort| !cohort.is_empty());
	let opened =
		installation::open_release_cut_setup_pr(&state, user_id, &form.repository, cohort).await;
	let status = if opened.is_ok() {
		StatusCode::OK
	} else {
		StatusCode::UNPROCESSABLE_ENTITY
	};
	let result = match &opened {
		Ok(opened) => setup_opened(opened),
		Err(error) => {
			html::p()
				.class("suggestion-error")
				.attr("role", "alert")
				.text(format!(
					"Couldn't open the setup PR automatically ({error}). Copy the agent prompt below instead."
				))
		}
	};
	let back = html::p().child(link(
		RELEASE_CUTS_PATH,
		"text-link",
		"Back to the suggestions",
	));

	page(
		"Frozen release cuts",
		[outcome(&form.repository).child(result), back],
	)
	.status(status)
	.respond(&shell(), &visit)
}

fn setup_opened(opened: &ReleaseCutSetupResult) -> HtmlElement {
	let verb = if opened.created { "Opened" } else { "Updated" };
	let workflow = if opened.workflow_committed {
		""
	} else if opened.cohort.is_some() {
		". The PR body lists the workflow changes that the cohort still needs"
	} else {
		" (workflow snippet included in the PR body because `workflows: write` is not yet approved)"
	};

	html::p()
		.class("suggestion-success")
		.attr("role", "status")
		.text(format!("{verb} setup PR on "))
		.child(html::code().text(&*opened.branch))
		.text(format!("{workflow}: "))
		.child(external(
			&opened.pull_request_url,
			"text-link",
			&format!("View PR #{}", opened.pull_request_number),
		))
}

#[cfg(test)]
#[path = "__tests__/setup_tests.rs"]
mod tests;
