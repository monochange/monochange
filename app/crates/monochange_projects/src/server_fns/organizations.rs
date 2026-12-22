//! Organisations and the projects created from them.
//!
//! Access always derives from the repositories a user can manage: an
//! organisation appears when at least one of its repositories is accessible,
//! and only those repositories can join its projects.

#[cfg(test)]
#[path = "__tests__/organizations_tests.rs"]
mod tests;

pub use monochange_shared::FeedbackStageCounts;
pub use monochange_shared::OrganizationSummary;
pub use monochange_shared::ProjectDetails;
pub use monochange_shared::ProjectRepositoryView;
pub use monochange_shared::ProjectSummary;
pub use monochange_shared::RepoInfo;
pub use monochange_shared::feedback_console_path;
pub use monochange_shared::organization_path;
pub use monochange_shared::project_path;

use super::Refusal;

/// An organisation the user may manage, with its accessible repositories.
struct OrganizationAccess {
	identity: OrganizationIdentity,
	login: String,
	personal: bool,
	record: Option<monochange_app_db::projects::OrganizationRecord>,
	repositories: Vec<super::repos::AccessibleRepository>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrganizationIdentity {
	Linked(i32),
	LegacyInstallation(i32),
}

type ServerResult<T> = Result<T, Refusal>;

fn database_error(error: impl std::error::Error) -> Refusal {
	tracing::error!(error = %monochange_app_db::describe(&error), "organization database error");
	Refusal::new(format!("DB: {error}"))
}

/// Every organisation `user_id` can manage, grouped from the repositories
/// they can reach.
async fn accessible_organizations(
	state: &monochange_app_api::AppState,
	user_id: i32,
) -> ServerResult<Vec<OrganizationAccess>> {
	let repositories = super::repos::accessible_repositories(state, user_id).await?;

	group_by_account(state, repositories).await
}

/// The organisations `repositories` belong to, with their projects.
///
/// # Errors
/// Refuses when the organisations or their projects can't be read.
pub async fn organization_summaries(
	state: &monochange_app_api::AppState,
	repositories: Vec<super::repos::AccessibleRepository>,
) -> ServerResult<Vec<OrganizationSummary>> {
	summarize_all(state, group_by_account(state, repositories).await?).await
}

async fn group_by_account(
	state: &monochange_app_api::AppState,
	repositories: Vec<super::repos::AccessibleRepository>,
) -> ServerResult<Vec<OrganizationAccess>> {
	let mut organization_ids: Vec<i32> = repositories
		.iter()
		.filter_map(|repository| repository.organization_id)
		.collect();
	organization_ids.sort_unstable();
	organization_ids.dedup();
	let records_by_id = monochange_app_db::projects::find_organizations_by_ids(
		&state.db,
		monochange_app_db::projects::GITHUB,
		&organization_ids,
	)
	.await
	.map_err(database_error)?;

	let mut organizations: Vec<OrganizationAccess> = Vec::new();

	for repository in repositories {
		let login = repository.info.installation_login.clone();

		let identity = match repository.organization_id {
			Some(id) => OrganizationIdentity::Linked(id),
			None => OrganizationIdentity::LegacyInstallation(repository.installation_id),
		};

		if let Some(organization) = organizations
			.iter_mut()
			.find(|organization| organization.identity == identity)
		{
			organization.repositories.push(repository);
			continue;
		}

		let record = repository
			.organization_id
			.and_then(|id| records_by_id.get(&id).cloned());

		organizations.push(OrganizationAccess {
			identity,
			personal: repository.account_type == "User",
			login,
			record,
			repositories: vec![repository],
		});
	}

	organizations.sort_by_key(|organization| organization.login.to_ascii_lowercase());
	Ok(organizations)
}

fn feedback_counts_from_stored(
	stored: monochange_app_db::feedback::StoredFeedbackStageCounts,
) -> FeedbackStageCounts {
	FeedbackStageCounts {
		needs_triage: stored.needs_triage,
		open_for_votes: stored.open_for_votes,
		waiting_on_reporter: stored.waiting_on_reporter,
		planned_or_in_progress: stored.planned_or_in_progress,
	}
}

async fn summarize_all(
	state: &monochange_app_api::AppState,
	organizations: Vec<OrganizationAccess>,
) -> ServerResult<Vec<OrganizationSummary>> {
	let organization_ids: Vec<i32> = organizations
		.iter()
		.filter_map(|organization| organization.record.as_ref().map(|record| record.id))
		.collect();
	let mut projects_by_org =
		monochange_app_db::projects::list_projects_for_organizations(&state.db, &organization_ids)
			.await
			.map_err(database_error)?;
	let project_ids: Vec<i32> = projects_by_org
		.values()
		.flatten()
		.map(|project| project.id)
		.collect();
	let counts_by_project =
		monochange_app_db::feedback::load_feedback_stage_counts(&state.db, &project_ids)
			.await
			.map_err(database_error)?;

	let summaries = organizations
		.into_iter()
		.map(|organization| {
			let projects = organization
				.record
				.as_ref()
				.and_then(|record| projects_by_org.remove(&record.id))
				.unwrap_or_default()
				.into_iter()
				.map(|record| {
					let counts = counts_by_project
						.get(&record.id)
						.copied()
						.unwrap_or_default();
					project_summary(record, Some(feedback_counts_from_stored(counts)))
				})
				.collect();
			OrganizationSummary {
				avatar_url: organization
					.record
					.as_ref()
					.and_then(|record| record.avatar_url.clone()),
				supports_projects: organization.record.is_some(),
				login: organization.login,
				personal: organization.personal,
				repositories: organization
					.repositories
					.into_iter()
					.map(|repository| repository.info)
					.collect(),
				projects,
			}
		})
		.collect();

	Ok(summaries)
}

async fn summarize(
	state: &monochange_app_api::AppState,
	organization: OrganizationAccess,
) -> ServerResult<OrganizationSummary> {
	let mut summaries = summarize_all(state, vec![organization]).await?;
	summaries.pop().ok_or_else(not_found)
}

fn project_summary(
	record: monochange_app_db::projects::ProjectRecord,
	feedback_counts: Option<FeedbackStageCounts>,
) -> ProjectSummary {
	ProjectSummary {
		slug: record.slug,
		name: record.name,
		description: record.description,
		repository_count: record.repository_count,
		feedback_counts,
	}
}

/// The organisation called `login`, if `user_id` can manage it.
async fn organization_access(
	state: &monochange_app_api::AppState,
	user_id: i32,
	login: &str,
) -> ServerResult<Option<OrganizationAccess>> {
	let mut matching = accessible_organizations(state, user_id)
		.await?
		.into_iter()
		.filter(|organization| organization.login.eq_ignore_ascii_case(login));
	let organization = matching.next();

	if matching.next().is_some() {
		return Err(not_found());
	}

	Ok(organization)
}

/// Turns validated full names into project repositories, refusing any the
/// user cannot manage in this organisation.
fn selected_repositories(
	organization: &OrganizationAccess,
	full_names: &[String],
) -> ServerResult<Vec<monochange_app_db::projects::ProjectRepositoryRecord>> {
	full_names
		.iter()
		.map(|full_name| {
			organization
				.repositories
				.iter()
				.find(|repository| {
					repository
						.info
						.github_full_name
						.eq_ignore_ascii_case(full_name)
				})
				.map(|repository| {
					monochange_app_db::projects::ProjectRepositoryRecord {
						provider: monochange_app_db::projects::GITHUB.to_owned(),
						external_id: repository.github_repo_id,
						full_name: repository.info.github_full_name.clone(),
					}
				})
				.ok_or_else(|| {
					Refusal::new(format!(
						"{full_name} isn't a repository you can add to this project."
					))
				})
		})
		.collect()
}

fn store_error(error: monochange_app_db::projects::ProjectStoreError) -> Refusal {
	match error {
		monochange_app_db::projects::ProjectStoreError::SlugTaken(slug) => {
			Refusal::new(format!(
				"A project at /{slug} already exists. Choose a different name."
			))
		}
		monochange_app_db::projects::ProjectStoreError::Database(error) => database_error(error),
	}
}

fn require_projects(
	organization: &OrganizationAccess,
) -> ServerResult<&monochange_app_db::projects::OrganizationRecord> {
	organization.record.as_ref().ok_or_else(|| {
		Refusal::new(
			"monochange is still confirming this account with GitHub. Reload the page and try again.",
		)
	})
}

fn not_found() -> Refusal {
	Refusal::new("That organization or project isn't available to you.")
}

/// The project `project` of the account `organization`, as the user `user_id`
/// asks for it.
#[derive(Debug, Clone, Copy)]
pub struct ProjectRef<'a> {
	pub user_id: i32,
	pub organization: &'a str,
	pub project: &'a str,
}

/// A project and the user who maintains it, resolved for feedback.
pub(crate) struct MaintainedProject {
	pub organization: String,
	pub project: ProjectSummary,
	pub maintainer: String,
	pub scope: monochange_app_api::feedback::ProjectScope,
}

/// Resolves the project at `at` for its maintainer, or `None` when it isn't
/// theirs. Only connected repositories join the scope: feedback can't act on a
/// repository monochange can no longer reach.
pub(crate) async fn maintained_project(
	state: &monochange_app_api::AppState,
	at: ProjectRef<'_>,
) -> ServerResult<Option<MaintainedProject>> {
	let Some(access) = organization_access(state, at.user_id, at.organization).await? else {
		return Ok(None);
	};
	let Some(record) = access.record.as_ref() else {
		return Ok(None);
	};
	let Some(found) = monochange_app_db::projects::find_project(&state.db, record.id, at.project)
		.await
		.map_err(database_error)?
	else {
		return Ok(None);
	};
	let linked = monochange_app_db::projects::project_repositories(&state.db, found.id)
		.await
		.map_err(database_error)?;
	let repositories: Vec<_> = access
		.repositories
		.iter()
		.filter(|repository| {
			linked
				.iter()
				.any(|linked| linked.external_id == repository.github_repo_id)
		})
		.map(|repository| {
			monochange_app_api::feedback::ProjectRepository {
				full_name: repository.info.github_full_name.clone(),
				private: repository.info.github_private,
				github_installation_id: repository.github_installation_id,
			}
		})
		.collect();
	let maintainer: String =
		monochange_app_db::sql::query("SELECT github_login FROM users WHERE id = ?1")
			.bind(at.user_id)
			.one(&state.db)
			.await
			.map_err(database_error)?;
	Ok(Some(MaintainedProject {
		organization: access.login.clone(),
		scope: monochange_app_api::feedback::ProjectScope {
			project_id: found.id,
			disconnected: linked.len().saturating_sub(repositories.len()),
			repositories,
		},
		project: project_summary(found, None),
		maintainer,
	}))
}

/// The organisations `user_id` can manage, with their repositories and
/// projects.
///
/// # Errors
/// Refuses when the repositories or projects can't be read.
pub async fn list_organizations(
	state: &monochange_app_api::AppState,
	user_id: i32,
) -> ServerResult<Vec<OrganizationSummary>> {
	summarize_all(state, accessible_organizations(state, user_id).await?).await
}

/// One organisation, or `None` when it isn't `user_id`'s to manage.
///
/// # Errors
/// Refuses when the organisation can't be read.
pub async fn organization_overview(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization: &str,
) -> ServerResult<Option<OrganizationSummary>> {
	match organization_access(state, user_id, organization).await? {
		Some(access) => summarize(state, access).await.map(Some),
		None => Ok(None),
	}
}

/// What someone entered to create or change a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectForm {
	pub name: String,
	pub description: String,
	/// The full names of the repositories it brings together.
	pub repositories: Vec<String>,
}

/// Turns `input` into a project of `organization`, refusing repositories that
/// don't belong to it.
fn project_draft(
	organization: &OrganizationAccess,
	input: crate::projects::ProjectInput,
) -> ServerResult<monochange_app_db::projects::ProjectDraft> {
	Ok(monochange_app_db::projects::ProjectDraft {
		repositories: selected_repositories(organization, &input.repositories)?,
		slug: input.slug,
		name: input.name,
		description: input.description,
	})
}

fn validated(form: &ProjectForm) -> ServerResult<crate::projects::ProjectInput> {
	crate::projects::validate_project(&form.name, &form.description, form.repositories.clone())
		.map_err(|error| Refusal::new(error.to_string()))
}

/// The organisation `login` and its project `slug`, which `user_id` manages.
async fn managed_project(
	state: &monochange_app_api::AppState,
	user_id: i32,
	login: &str,
	slug: &str,
) -> ServerResult<(
	OrganizationAccess,
	monochange_app_db::projects::ProjectRecord,
)> {
	let access = organization_access(state, user_id, login)
		.await?
		.ok_or_else(not_found)?;
	let record = require_projects(&access)?;
	let project = monochange_app_db::projects::find_project(&state.db, record.id, slug)
		.await
		.map_err(database_error)?
		.ok_or_else(not_found)?;

	Ok((access, project))
}

/// Creates a project from some of an organisation's repositories. Returns the
/// address of its page.
///
/// # Errors
/// Refuses invalid input, repositories `user_id` can't manage, and a name that
/// another project of the organisation uses.
pub async fn create_project(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization: &str,
	form: &ProjectForm,
) -> ServerResult<String> {
	let input = validated(form)?;
	let access = organization_access(state, user_id, organization)
		.await?
		.ok_or_else(not_found)?;
	let record = require_projects(&access)?;
	let draft = project_draft(&access, input)?;

	monochange_app_db::projects::create_project(&state.db, record.id, user_id, &draft)
		.await
		.map_err(store_error)?;

	Ok(project_path(&access.login, &draft.slug))
}

/// A project with its repositories, or `None` when it isn't `user_id`'s.
///
/// # Errors
/// Refuses when the project can't be read.
pub async fn project_overview(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization: &str,
	project: &str,
) -> ServerResult<Option<ProjectDetails>> {
	let Some(access) = organization_access(state, user_id, organization).await? else {
		return Ok(None);
	};
	let Some(record) = access.record.as_ref() else {
		return Ok(None);
	};
	let Some(found) = monochange_app_db::projects::find_project(&state.db, record.id, project)
		.await
		.map_err(database_error)?
	else {
		return Ok(None);
	};
	let repositories = monochange_app_db::projects::project_repositories(&state.db, found.id)
		.await
		.map_err(database_error)?
		.into_iter()
		.map(|repository| {
			let connected = access
				.repositories
				.iter()
				.find(|accessible| accessible.github_repo_id == repository.external_id);

			ProjectRepositoryView {
				full_name: connected.map_or(repository.full_name, |accessible| {
					accessible.info.github_full_name.clone()
				}),
				private: connected.map(|accessible| accessible.info.github_private),
			}
		})
		.collect();
	let feedback_counts =
		monochange_app_db::feedback::load_feedback_stage_counts(&state.db, &[found.id])
			.await
			.map_err(database_error)?
			.remove(&found.id)
			.unwrap_or_default();

	Ok(Some(ProjectDetails {
		organization: access.login.clone(),
		personal: access.personal,
		project: project_summary(found, Some(feedback_counts_from_stored(feedback_counts))),
		repositories,
		available: access
			.repositories
			.into_iter()
			.map(|repository| repository.info)
			.collect(),
	}))
}

/// Renames a project or changes its repositories. Returns the address of its
/// page, which follows its name.
///
/// # Errors
/// Refuses invalid input, a project or repositories that `user_id` can't
/// manage, and a name that another project of the organisation uses.
pub async fn update_project(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization: &str,
	project: &str,
	form: &ProjectForm,
) -> ServerResult<String> {
	let input = validated(form)?;
	let (access, existing) = managed_project(state, user_id, organization, project).await?;
	let draft = project_draft(&access, input)?;

	monochange_app_db::projects::update_project(&state.db, existing.id, &draft)
		.await
		.map_err(store_error)?;

	Ok(project_path(&access.login, &draft.slug))
}

/// Deletes a project. Its repositories stay connected to monochange. Returns
/// the address of its organisation's page.
///
/// # Errors
/// Refuses a project that `user_id` can't manage.
pub async fn delete_project(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization: &str,
	project: &str,
) -> ServerResult<String> {
	let (access, existing) = managed_project(state, user_id, organization, project).await?;

	monochange_app_db::projects::delete_project(&state.db, existing.id)
		.await
		.map_err(database_error)?;

	Ok(organization_path(&access.login))
}
