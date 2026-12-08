//! One project: the repositories it brings together, and its settings.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::LazyRoute;
use leptos_router::hooks::use_params_map;
use leptos_router::lazy_route;
use monochange_projects::components::repository_list::RepositoryPicker;
use monochange_projects::error::action_error;
use monochange_projects::projects::MAX_DESCRIPTION_CHARS;
use monochange_projects::projects::MAX_NAME_CHARS;
use monochange_projects::server_fns::organizations::DeleteProject;
use monochange_projects::server_fns::organizations::ProjectDetails;
use monochange_projects::server_fns::organizations::UpdateProject;
use monochange_projects::server_fns::organizations::feedback_console_path;
use monochange_projects::server_fns::organizations::organization_path;
use monochange_projects::server_fns::organizations::project_overview;

use crate::pages::organization::Unavailable;

/// One-project page data, split into its own WASM chunk.
#[derive(Clone)]
pub struct ProjectRoute {
	details: Resource<
		Result<Option<ProjectDetails>, server_fn::ServerFnError>,
		crate::resource_codec::JsonSliceCodec,
	>,
}

/// One project: the repositories it brings together, and its settings.
#[lazy_route]
impl LazyRoute for ProjectRoute {
	fn data() -> Self {
		let params = use_params_map();
		let key = move || {
			let params = params.read();
			(
				params.get("organization").unwrap_or_default(),
				params.get("project").unwrap_or_default(),
			)
		};
		let details = Resource::new_with_options(
			key,
			|(organization, project)| project_overview(organization, project),
			true,
		);
		Self { details }
	}

	fn view(this: Self) -> AnyView {
		let ProjectRoute { details } = this;
		view! {
			<Suspense fallback=|| view! { <p class="site-width dashboard-section" role="status">"Loading project…"</p> }>
				{move || details.get().map(|result| match result {
					Ok(Some(details)) => view! { <ProjectContent details=details /> }.into_any(),
					Ok(None) => view! { <section class="site-width"><Unavailable title="Project not found" message="It may have been renamed or deleted, or it belongs to an organization you don't own." /></section> }.into_any(),
					Err(_) => view! { <section class="site-width"><Unavailable title="This project couldn't be loaded" message="Please reload the page to try again." /></section> }.into_any(),
				})}

			</Suspense>
		}
		.into_any()
	}
}

#[component]
fn ProjectContent(details: ProjectDetails) -> impl IntoView {
	let organization = details.organization.clone();
	let project = details.project.clone();
	let disconnected = details
		.repositories
		.iter()
		.filter(|repository| repository.private.is_none())
		.count();

	view! {
		<Title text=format!("{} — monochange", project.name) />
		<section class="site-width dashboard-section">
			<nav class="breadcrumbs" aria-label="Breadcrumb">
				<a href="/projects">"Projects"</a><span aria-hidden="true">"/"</span>
				<a href=organization_path(&organization)>{organization.clone()}</a><span aria-hidden="true">"/"</span>
				<span aria-current="page">{project.name.clone()}</span>
			</nav>
			<div class="project-heading">
				<h1>{project.name.clone()}</h1>
				{(!project.description.is_empty()).then(|| view! { <p>{project.description.clone()}</p> })}
			</div>
			<section class="repository-section" aria-labelledby="project-feedback-title">
				<div class="repository-heading"><h2 id="project-feedback-title">"Feedback"</h2></div>
				<p class="form-note">"Bugs and ideas from this project's users, with triage, votes, and the decisions that turn them into issues."</p>
				<FeedbackSummary organization=organization.clone() project=project.slug.clone() />
				<div class="actions">
					<a class="button button-brand" href=feedback_console_path(&organization, &project.slug)>"Open the feedback console"</a>
					<a class="text-link" href=monochange_projects::server_fns::portal::portal_path(&organization, &project.slug)>"View the public portal"</a>
				</div>
			</section>
			<section class="repository-section" aria-labelledby="project-repositories-title">
				<div class="repository-heading"><h2 id="project-repositories-title">"Repositories"</h2><p>{details.repositories.len()} " in this project"</p></div>
				{(disconnected > 0).then(|| view! {
					<p class="form-note">"Disconnected repositories stay in the project and come back when the GitHub App is installed on them again."</p>
				})}
				{if details.repositories.is_empty() {
					view! { <p class="project-empty">"No repositories in this project yet. Choose them under Edit project in Settings."</p> }.into_any()
				} else {
					view! {
						<ul class="repository-list">
							{details.repositories.iter().map(|repository| {
								let state = match repository.private {
									Some(true) => "Private",
									Some(false) => "Public",
									None => "Disconnected",
								};

								view! { <li><h3><a class="repository-link" href=format!("https://github.com/{}", repository.full_name) rel="external noopener noreferrer">{repository.full_name.rsplit('/').next().unwrap_or(&repository.full_name).to_owned()}</a></h3><span class="chip">{state}</span></li> }
							}).collect::<Vec<_>>()}
						</ul>
					}.into_any()
				}}
			</section>
			<section class="repository-section" aria-labelledby="project-releases-title">
				<div class="repository-heading"><h2 id="project-releases-title">"Releases"</h2></div>
				<p class="form-note">"monochange plans each release from the changesets in these repositories. Preview what ships next from your terminal or CI, before anything is published."</p>
				<pre class="command-block project-command"><code>"monochange preview --diff"</code></pre>
				<div class="actions">
					<a class="text-link" href="/book/guide/02-setup" target="_self">"Plan your first release" <monochange_projects::components::arrow::ArrowIcon /></a>
				</div>
			</section>
			<section class="repository-section" aria-labelledby="project-settings-title">
				<div class="repository-heading"><h2 id="project-settings-title">"Settings"</h2></div>
				<div class="project-settings-actions">
					<EditProjectForm details=details.clone() />
					<DeleteProjectForm organization=organization project=project.slug.clone() />
				</div>
			</section>
		</section>
	}
}

/// What needs the maintainer in the feedback console, as one line.
#[component]
fn FeedbackSummary(organization: String, project: String) -> impl IntoView {
	let console: Resource<
		Result<
			Option<monochange_projects::server_fns::feedback::ConsoleView>,
			server_fn::ServerFnError,
		>,
		crate::resource_codec::JsonSliceCodec,
	> = Resource::new_with_options(
		move || (organization.clone(), project.clone()),
		|(organization, project)| {
			monochange_projects::server_fns::feedback::feedback_console(organization, project)
		},
		true,
	);

	view! {
		<Suspense fallback=|| ()>
			{move || console.get().and_then(Result::ok).flatten().map(|view| {
				let parts = feedback_summary(view.items.iter().map(|entry| entry.item.stage));
				view! { <p class="project-feedback-summary meta-row">{parts.into_iter().map(|part| view! { <span>{part}</span> }).collect::<Vec<_>>()}</p> }
			})}
		</Suspense>
	}
}

/// Counts of items by what they need next, leading with the maintainer's turn.
pub(crate) fn feedback_summary(
	stages: impl Iterator<Item = monochange_app_feedback::Stage>,
) -> Vec<String> {
	use monochange_app_feedback::Stage;
	let (mut triage, mut waiting, mut voting, mut planned) = (0, 0, 0, 0);
	for stage in stages {
		match stage {
			Stage::Received | Stage::Triaging | Stage::Quarantined => triage += 1,
			Stage::Discussing => waiting += 1,
			Stage::Voting => voting += 1,
			Stage::Accepted | Stage::Building | Stage::InReview | Stage::Merged => planned += 1,
			Stage::Shipped | Stage::Declined | Stage::Closed => {}
		}
	}
	let parts = [
		(triage, "needs triage", "need triage"),
		(waiting, "waiting on the reporter", "waiting on reporters"),
		(voting, "open for votes", "open for votes"),
		(planned, "planned or in progress", "planned or in progress"),
	];
	let summary: Vec<String> = parts
		.into_iter()
		.filter(|(count, ..)| *count > 0)
		.map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
		.collect();
	if summary.is_empty() {
		vec!["Nothing waiting on you".to_owned()]
	} else {
		summary
	}
}

#[component]
fn EditProjectForm(details: ProjectDetails) -> impl IntoView {
	let update = ServerAction::<UpdateProject>::new();
	let selected: Vec<String> = details
		.repositories
		.iter()
		.map(|repository| repository.full_name.to_ascii_lowercase())
		.collect();

	view! {
		<details class="project-form-panel">
			<summary class="button button-quiet">"Edit project"</summary>
			<ActionForm action=update attr:class="project-form">
				<input type="hidden" name="organization" value=details.organization.clone() />
				<input type="hidden" name="project" value=details.project.slug.clone() />
				<label class="field"><span>"Name"</span><input name="name" required maxlength=MAX_NAME_CHARS value=details.project.name.clone() autocomplete="off" /></label>
				<label class="field"><span>"Description " <small>"(optional)"</small></span><textarea name="description" rows="2" maxlength=MAX_DESCRIPTION_CHARS>{details.project.description.clone()}</textarea></label>
				<RepositoryPicker repositories=details.available selected=selected />
				{move || update.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}
				<button type="submit" class="button button-brand" disabled=move || update.pending().get()>"Save changes"</button>
			</ActionForm>
		</details>
	}
}

#[component]
fn DeleteProjectForm(organization: String, project: String) -> impl IntoView {
	let delete = ServerAction::<DeleteProject>::new();
	view! {
		<details class="project-form-panel danger-zone">
			<summary class="button button-quiet button-danger-quiet">"Delete project"</summary>
			<ActionForm action=delete attr:class="project-form">
				<input type="hidden" name="organization" value=organization />
				<input type="hidden" name="project" value=project />
				<p>"Deleting a project removes it from monochange. Its repositories stay connected and nothing changes on GitHub."</p>
				{move || delete.value().get().and_then(Result::err).map(|error| view! { <p class="form-error" role="alert">{action_error(&error)}</p> })}
				<button type="submit" class="button button-danger" disabled=move || delete.pending().get()>"Delete this project"</button>
			</ActionForm>
		</details>
	}
}

#[cfg(test)]
#[path = "__tests__/project_tests.rs"]
mod tests;
