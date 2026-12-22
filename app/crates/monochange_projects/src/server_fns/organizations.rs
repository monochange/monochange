//! Organisations and the projects created from them.
//!
//! Access always derives from the repositories a user can manage: an
//! organisation appears when at least one of its repositories is accessible,
//! and only those repositories can join its projects.

#[cfg(test)]
#[path = "__tests__/organizations_tests.rs"]
mod tests;

use leptos::server;
pub use monochange_shared::FeedbackStageCounts;
pub use monochange_shared::OrganizationSummary;
pub use monochange_shared::ProjectDetails;
pub use monochange_shared::ProjectRepositoryView;
pub use monochange_shared::ProjectSummary;
pub use monochange_shared::RepoInfo;
pub use monochange_shared::feedback_console_path;
pub use monochange_shared::organization_path;
pub use monochange_shared::project_path;

#[cfg(not(target_arch = "wasm32"))]
use super::Refusal;

/// An organisation the user may manage, with its accessible repositories.
#[cfg(not(target_arch = "wasm32"))]
struct OrganizationAccess {
	identity: OrganizationIdentity,
	login: String,
	personal: bool,
	record: Option<monochange_app_db::projects::OrganizationRecord>,
	repositories: Vec<super::repos::AccessibleRepository>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrganizationIdentity {
	Linked(i32),
	LegacyInstallation(i32),
}

#[cfg(not(target_arch = "wasm32"))]
type ServerResult<T> = Result<T, Refusal>;

#[cfg(not(target_arch = "wasm32"))]
fn database_error(error: impl std::error::Error) -> Refusal {
	tracing::error!(error = %monochange_app_db::describe(&error), "organization database error");
	Refusal::new(format!("DB: {error}"))
}

/// Every organisation the signed-in user can manage, grouped from their
/// accessible repositories. Empty when signed out.
#[cfg(not(target_arch = "wasm32"))]
async fn accessible_organizations(
	state: &monochange_app_api::AppState,
) -> ServerResult<Option<(i32, Vec<OrganizationAccess>)>> {
	let Some(user_id) = super::repos::signed_in_user_id().await? else {
		return Ok(None);
	};
	let repositories = super::repos::accessible_repositories(state, user_id).await?;

	Ok(Some((
		user_id,
		group_by_account(state, repositories).await?,
	)))
}

/// The organisations `repositories` belong to, with their projects.
///
/// # Errors
/// Refuses when the organisations or their projects can't be read.
#[cfg(not(target_arch = "wasm32"))]
pub async fn organization_summaries(
	state: &monochange_app_api::AppState,
	repositories: Vec<super::repos::AccessibleRepository>,
) -> ServerResult<Vec<OrganizationSummary>> {
	summarize_all(state, group_by_account(state, repositories).await?).await
}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
async fn summarize(
	state: &monochange_app_api::AppState,
	organization: OrganizationAccess,
) -> ServerResult<OrganizationSummary> {
	let mut summaries = summarize_all(state, vec![organization]).await?;
	summaries.pop().ok_or_else(not_found)
}

#[cfg(not(target_arch = "wasm32"))]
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

/// The organisation called `login`, if the user can manage it.
#[cfg(not(target_arch = "wasm32"))]
async fn organization_access(
	state: &monochange_app_api::AppState,
	login: &str,
) -> ServerResult<Option<(i32, OrganizationAccess)>> {
	let Some((user_id, organizations)) = accessible_organizations(state).await? else {
		return Ok(None);
	};
	let mut matching = organizations
		.into_iter()
		.filter(|organization| organization.login.eq_ignore_ascii_case(login));
	let organization = matching.next();

	if matching.next().is_some() {
		return Err(not_found());
	}

	Ok(organization.map(|organization| (user_id, organization)))
}

/// Turns validated full names into project repositories, refusing any the
/// user cannot manage in this organisation.
#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
fn require_projects(
	organization: &OrganizationAccess,
) -> ServerResult<&monochange_app_db::projects::OrganizationRecord> {
	organization.record.as_ref().ok_or_else(|| {
		Refusal::new(
			"monochange is still confirming this account with GitHub. Reload the page and try again.",
		)
	})
}

#[cfg(not(target_arch = "wasm32"))]
fn not_found() -> Refusal {
	Refusal::new("That organization or project isn't available to you.")
}

/// A project the signed-in user maintains, resolved for feedback.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct MaintainedProject {
	pub organization: String,
	pub project: ProjectSummary,
	pub maintainer: String,
	pub scope: monochange_app_api::feedback::ProjectScope,
}

/// Resolves `organization/project` for its maintainer, or `None` when it
/// isn't theirs. Only connected repositories join the scope: feedback can't
/// act on a repository monochange can no longer reach.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn maintained_project(
	state: &monochange_app_api::AppState,
	organization: &str,
	project: &str,
) -> ServerResult<Option<MaintainedProject>> {
	let Some((user_id, access)) = organization_access(state, organization).await? else {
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
			.bind(user_id)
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

/// The signed-in user's organisations with their repositories and projects.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "organizations")
)]
#[server(endpoint = "list_organizations")]
pub async fn list_organizations() -> Result<Vec<OrganizationSummary>, server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();
	let Some((_, organizations)) = accessible_organizations(&state).await? else {
		return Ok(Vec::new());
	};

	Ok(summarize_all(&state, organizations).await?)
}

/// One organisation, or `None` when it isn't the user's to manage.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "organizations")
)]
#[server(endpoint = "organization_overview")]
pub async fn organization_overview(
	organization: String,
) -> Result<Option<OrganizationSummary>, server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();

	match organization_access(&state, &organization).await? {
		Some((_, access)) => Ok(Some(summarize(&state, access).await?)),
		None => Ok(None),
	}
}

/// Creates a project from some of an organisation's repositories, then
/// opens it.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "organizations")
)]
#[server(endpoint = "create_project")]
pub async fn create_project(
	organization: String,
	name: String,
	description: String,
	#[server(default)] repositories: Vec<String>,
) -> Result<(), server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();
	let input = crate::projects::validate_project(&name, &description, repositories)
		.map_err(|error| server_fn::ServerFnError::new(error.to_string()))?;
	let (user_id, access) = organization_access(&state, &organization)
		.await?
		.ok_or_else(not_found)?;
	let record = require_projects(&access)?;
	let draft = monochange_app_db::projects::ProjectDraft {
		repositories: selected_repositories(&access, &input.repositories)?,
		slug: input.slug,
		name: input.name,
		description: input.description,
	};
	monochange_app_db::projects::create_project(&state.db, record.id, user_id, &draft)
		.await
		.map_err(store_error)?;
	leptos_axum::redirect(&project_path(&access.login, &draft.slug), false);
	Ok(())
}

/// A project with its repositories, or `None` when it isn't the user's.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "organizations")
)]
#[server(endpoint = "project_overview")]
pub async fn project_overview(
	organization: String,
	project: String,
) -> Result<Option<ProjectDetails>, server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();
	let Some((_, access)) = organization_access(&state, &organization).await? else {
		return Ok(None);
	};
	let Some(record) = access.record.as_ref() else {
		return Ok(None);
	};
	let Some(found) = monochange_app_db::projects::find_project(&state.db, record.id, &project)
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

/// Renames a project or changes its repositories.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "organizations")
)]
#[server(endpoint = "update_project")]
pub async fn update_project(
	organization: String,
	project: String,
	name: String,
	description: String,
	#[server(default)] repositories: Vec<String>,
) -> Result<(), server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();
	let input = crate::projects::validate_project(&name, &description, repositories)
		.map_err(|error| server_fn::ServerFnError::new(error.to_string()))?;
	let (_, access) = organization_access(&state, &organization)
		.await?
		.ok_or_else(not_found)?;
	let record = require_projects(&access)?;
	let existing = monochange_app_db::projects::find_project(&state.db, record.id, &project)
		.await
		.map_err(database_error)?
		.ok_or_else(not_found)?;
	let draft = monochange_app_db::projects::ProjectDraft {
		repositories: selected_repositories(&access, &input.repositories)?,
		slug: input.slug,
		name: input.name,
		description: input.description,
	};
	monochange_app_db::projects::update_project(&state.db, existing.id, &draft)
		.await
		.map_err(store_error)?;
	leptos_axum::redirect(&project_path(&access.login, &draft.slug), false);
	Ok(())
}

/// Deletes a project. Its repositories stay connected to monochange.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "organizations")
)]
#[server(endpoint = "delete_project")]
pub async fn delete_project(
	organization: String,
	project: String,
) -> Result<(), server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();
	let (_, access) = organization_access(&state, &organization)
		.await?
		.ok_or_else(not_found)?;
	let record = require_projects(&access)?;
	let existing = monochange_app_db::projects::find_project(&state.db, record.id, &project)
		.await
		.map_err(database_error)?
		.ok_or_else(not_found)?;
	monochange_app_db::projects::delete_project(&state.db, existing.id)
		.await
		.map_err(database_error)?;
	leptos_axum::redirect(&organization_path(&access.login), false);
	Ok(())
}
