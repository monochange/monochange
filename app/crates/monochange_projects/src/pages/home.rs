use leptos::either::Either;
use leptos::prelude::*;
use monochange_shared::OrganizationSummary;
use monochange_shared::ProjectSummary;

use crate::components::arrow::ArrowIcon;

#[cfg(test)]
#[path = "__tests__/home_tests.rs"]
mod tests;

/// The account's avatar, or its initial when GitHub hasn't sent one.
#[component]
pub fn OrganizationAvatar(
	login: String,
	#[prop(optional_no_strip)] avatar_url: Option<String>,
) -> impl IntoView {
	if let Some(url) = avatar_url {
		return Either::Left(
			view! { <img class="organization-avatar" src=url alt="" width="48" height="48" /> },
		);
	}

	let initial = login
		.chars()
		.next()
		.map_or('?', |character| character.to_ascii_uppercase());
	Either::Right(view! {
		<span class="organization-avatar" title=login aria-hidden="true">
			{initial.to_string()}
		</span>
	})
}

/// One project as a card linking to its page at `href`: the workspace landing
/// and the organisation page show projects the same way. When the server
/// includes `project.feedback_counts`, the card also says what is waiting in
/// the project's feedback console without firing an extra RPC per card.
#[component]
pub fn ProjectCard(
	href: String,
	project: ProjectSummary,
	#[prop(optional, into)] organization: Option<String>,
) -> AnyView {
	let count = match project.repository_count {
		1 => "1 repository".to_owned(),
		count => format!("{count} repositories"),
	};
	let signal = organization
		.and(project.feedback_counts)
		.map(|counts| view! { <ProjectFeedbackSummary counts=counts /> });
	view! {
		<li><a href=href class="project-card">
			<h3>{project.name}</h3>
			{(!project.description.is_empty()).then(|| view! { <p>{project.description}</p> })}
			<p class="project-card-meta">{count}</p>
			{signal}
			<span>"Open project" <ArrowIcon /></span>
		</a></li>
	}
	.into_any()
}

/// What is waiting in a project's feedback console, as one line.
#[component]
pub fn ProjectFeedbackSummary(counts: monochange_shared::FeedbackStageCounts) -> impl IntoView {
	let parts = feedback_summary_from_counts(counts);
	view! {
		<p class="project-feedback-summary meta-row">
			{parts.into_iter().map(|part| view! { <span>{part}</span> }).collect::<Vec<_>>()}
		</p>
	}
}

/// Format precomputed feedback stage counts into human-readable summary parts,
/// leading with the maintainer's turn.
pub fn feedback_summary_from_counts(counts: monochange_shared::FeedbackStageCounts) -> Vec<String> {
	let parts = [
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

/// Counts of feedback items by what they need next, leading with the
/// maintainer's turn.
pub fn feedback_summary(
	stages: impl Iterator<Item = monochange_app_feedback::Stage>,
) -> Vec<String> {
	use monochange_app_feedback::Stage;
	let mut counts = monochange_shared::FeedbackStageCounts::default();
	for stage in stages {
		match stage {
			Stage::Received | Stage::Triaging | Stage::Quarantined => counts.needs_triage += 1,
			Stage::Discussing => counts.waiting_on_reporter += 1,
			Stage::Voting => counts.open_for_votes += 1,
			Stage::Accepted | Stage::Building | Stage::InReview | Stage::Merged => {
				counts.planned_or_in_progress += 1;
			}
			Stage::Shipped | Stage::Declined | Stage::Closed => {}
		}
	}
	feedback_summary_from_counts(counts)
}

/// Organization and project entry point, using the website's session authority.
#[component]
pub fn ProjectsHome() -> impl IntoView {
	let workspace = Resource::new_blocking(
		|| (),
		|()| {
			async {
				let user = crate::server_fns::auth::get_session().await?;
				let organizations = if user.is_some() {
					crate::server_fns::organizations::list_organizations().await?
				} else {
					Vec::new()
				};
				Ok::<_, server_fn::ServerFnError>((user, organizations))
			}
		},
	);
	view! {
		<leptos_meta::Title text="Your projects — monochange" />
		<section class="site-width dashboard-section projects-home">
			<h1>"Your projects"</h1>
			<p class="projects-intro">"One place for the products you ship."</p>
			<Suspense fallback=|| view! { <p class="project-empty" role="status">"Loading projects…"</p> }>
				{move || workspace.map(|result| match result {
					Ok((None, _)) => view! { <WorkspaceEmpty signed_in=false /> }.into_any(),
					Ok((Some(_), organizations)) if organizations.is_empty() => view! { <WorkspaceEmpty signed_in=true /> }.into_any(),
					Ok((Some(_), organizations)) => view! { <ul>{organizations.iter().cloned().map(|organization| view! { <WorkspaceOrganization organization=organization /> }.into_inner()).collect::<Vec<_>>()}</ul> }.into_any(),
					Err(_) => view! { <p class="project-empty" role="alert">"Projects couldn't be loaded. Please reload to try again."</p> }.into_any(),
				})}

			</Suspense>
		</section>
	}
}

/// One connected account on the workspace landing: its heading, then its
/// projects as cards.
#[component]
fn WorkspaceOrganization(organization: OrganizationSummary) -> AnyView {
	let path = organization.path();
	let login = organization.login.clone();
	let count = match organization.projects.len() {
		1 => "1 project".to_owned(),
		count => format!("{count} projects"),
	};

	view! {
		<li class="workspace-organization">
			<div class="workspace-organization-heading">
				<OrganizationAvatar login=login.clone() avatar_url=organization.avatar_url />
				<div><h2><a href=path.clone()>{login.clone()}</a></h2><p>{count}</p></div>
			</div>
			{if organization.projects.is_empty() {
				view! { <p class="project-empty">"No projects yet. " <a href=path class="text-link">"Manage " {login} "'s projects" <ArrowIcon /></a></p> }.into_any()
			} else {
				let new_project = format!("{path}#new-project");
				view! { <ul class="project-grid">{organization.projects.into_iter().map(|project| view! { <ProjectCard href=monochange_shared::project_path(&login, &project.slug) organization=login.clone() project=project /> }.into_inner()).collect::<Vec<_>>()}<li><a class="project-new-toggle" href=new_project><svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>"New project"<span class="sr-only">{format!(" in {login}")}</span></a></li></ul> }.into_any()
			}}
		</li>
	}
	.into_any()
}

#[component]
fn WorkspaceEmpty(signed_in: bool) -> impl IntoView {
	// Signed in without repositories, the CLI is the quickest start; the
	// GitHub App guide explains how repositories get connected.
	let (href, label) = if signed_in {
		("/install", "Install the CLI")
	} else {
		("/login?next=%2Fprojects", "Continue with GitHub")
	};
	view! {
		<div class="projects-empty">
			<div class="projects-empty-mark"><img src="/branding/mark.svg" width="48" height="48" alt="" /></div>
			<div>
				<h2>"Your next project starts here"</h2>
				<p>"Bring your repositories together in a workspace for the products you ship."</p>
				<div class="actions">
					<a class="button button-brand" href=href target="_self">{label}</a>
					{signed_in.then(|| view! { <a class="text-link" href="/book/guide/github-app" target="_self">"About the GitHub App"</a> })}
					<a class="text-link" href="/book" target="_self">"Read the docs"</a>
				</div>
			</div>
		</div>
	}
}
