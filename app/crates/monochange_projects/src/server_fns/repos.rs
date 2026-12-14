//! Repository management server functions.

#[cfg(test)]
#[path = "__tests__/repos_tests.rs"]
mod tests;

use leptos::server;
pub use monochange_shared::RepoInfo;
#[cfg(not(target_arch = "wasm32"))]
use serde::Deserialize;

/// Maximum number of legacy installations reconciled with GitHub in one
/// dashboard request.
#[cfg(not(target_arch = "wasm32"))]
const MAX_LEGACY_INSTALLATIONS_PER_RESYNC: usize = 20;

/// A repository the signed-in user may manage, with the identities projects
/// and organisations are keyed by.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct AccessibleRepository {
	pub info: RepoInfo,
	pub github_repo_id: i64,
	pub installation_id: i32,
	pub github_installation_id: i64,
	pub github_account_id: Option<i64>,
	pub account_type: String,
	pub organization_id: Option<i32>,
}

/// The signed-in user's id, or `None` without a session cookie.
///
/// # Errors
/// Returns `Invalid session` for a forged, expired, or orphaned token.
#[cfg(not(target_arch = "wasm32"))]
pub async fn signed_in_user_id() -> Result<Option<i32>, server_fn::ServerFnError> {
	let principal = super::principal().await?;

	match principal {
		monochange_app_api::sessions::Principal::Anonymous => Ok(None),
		// Both a rejected credential and a stale one refuse to authorize.
		monochange_app_api::sessions::Principal::Invalid
		| monochange_app_api::sessions::Principal::Stale => {
			Err(server_fn::ServerFnError::new("Invalid session"))
		}
		_ => Ok(principal.user_id()),
	}
}

/// Log a repository database failure internally and return a stable generic
/// storage error to browser callers without exposing `SQLx` or schema details.
#[cfg(not(target_arch = "wasm32"))]
fn storage_err(error: impl std::fmt::Display) -> server_fn::ServerFnError {
	tracing::error!(%error, "repository database error");
	server_fn::ServerFnError::new("Repository storage is temporarily unavailable.")
}

/// Every repository the user installed, minus organisation repositories they
/// no longer own.
#[cfg(not(target_arch = "wasm32"))]
pub async fn accessible_repositories(
	state: &monochange_app_api::AppState,
	user_id: i32,
) -> Result<Vec<AccessibleRepository>, server_fn::ServerFnError> {
	use std::collections::HashMap;

	use sqlx::Row;

	let rows = sqlx::query(
		"SELECT r.id, r.github_repo_id, r.github_full_name, r.github_private, r.plan_tier,
		        i.id AS installation_id, i.github_installation_id, i.github_account_id,
		        i.github_account_login, i.github_account_type, i.target_type, i.organization_id
		 FROM repositories r
		 JOIN installations i ON r.installation_id = i.id
		 WHERE i.user_id = $1 AND i.provider = $2 AND r.provider = $2
		 ORDER BY r.github_full_name COLLATE NOCASE",
	)
	.bind(user_id)
	.bind(monochange_app_db::projects::GITHUB)
	.fetch_all(&state.db)
	.await
	.map_err(storage_err)?;

	let mut candidates: Vec<_> = rows
		.into_iter()
		.map(|row| {
			AccessibleRepository {
				info: RepoInfo {
					id: row.get("id"),
					github_full_name: row.get("github_full_name"),
					github_private: row.get("github_private"),
					plan_tier: row.get("plan_tier"),
					installation_login: row.get("github_account_login"),
					installation_suspended: row.get::<String, _>("target_type") == "suspended",
				},
				github_repo_id: row.get("github_repo_id"),
				installation_id: row.get("installation_id"),
				github_installation_id: row.get("github_installation_id"),
				github_account_id: row.get("github_account_id"),
				account_type: row.get("github_account_type"),
				organization_id: row.get("organization_id"),
			}
		})
		.collect();
	link_legacy_installations(state, &mut candidates).await?;
	// Collect unique organization identities that need GitHub ownership verification.
	let mut org_ids: Vec<i32> = candidates
		.iter()
		.filter(|repository| repository.account_type == "Organization")
		.filter_map(|repository| repository.organization_id)
		.collect();
	org_ids.sort_unstable();
	org_ids.dedup();
	let org_records = monochange_app_db::projects::find_organizations_by_ids(
		&state.db,
		monochange_app_db::projects::GITHUB,
		&org_ids,
	)
	.await
	.map_err(storage_err)?;

	let mut unique_orgs: Vec<((i32, String), i64)> = Vec::new();
	let mut seen_orgs: std::collections::HashSet<(i32, String)> = std::collections::HashSet::new();
	for repository in &candidates {
		if repository.account_type != "Organization" {
			continue;
		}
		let Some(organization_id) = repository.organization_id else {
			continue;
		};
		let identity = (organization_id, repository.info.installation_login.clone());
		if !seen_orgs.insert(identity.clone()) {
			continue;
		}
		let Some(organization) = org_records.get(&organization_id) else {
			continue;
		};
		unique_orgs.push((identity, organization.external_id));
	}

	let mut organizations = HashMap::with_capacity(unique_orgs.len());
	if !unique_orgs.is_empty() {
		let token = super::auth::github_user_access_token(state, user_id).await?;
		if unique_orgs.len() == 1 {
			let Some((identity, external_id)) = unique_orgs.into_iter().next() else {
				return Ok(Vec::new());
			};
			let allowed = organization_owner(state, &token, &identity.1, external_id).await?;
			organizations.insert(identity, allowed);
		} else {
			let mut join_set = tokio::task::JoinSet::new();
			for (identity, external_id) in unique_orgs {
				let state_clone = state.clone();
				let token = token.clone();
				join_set.spawn(async move {
					let allowed =
						organization_owner(&state_clone, &token, &identity.1, external_id).await;
					(identity, allowed)
				});
			}
			while let Some(joined) = join_set.join_next().await {
				let (identity, allowed) = joined.map_err(|error| {
					server_fn::ServerFnError::new(format!(
						"organization verification failed: {error}"
					))
				})?;
				organizations.insert(identity, allowed?);
			}
		}
	}

	let mut repos = Vec::with_capacity(candidates.len());
	for repository in candidates {
		if repository.account_type == "User" {
			repos.push(repository);
			continue;
		}
		if repository.account_type != "Organization" {
			continue;
		}
		let Some(organization_id) = repository.organization_id else {
			continue;
		};
		let identity = (organization_id, repository.info.installation_login.clone());
		if organizations.get(&identity).copied().unwrap_or(false) {
			repos.push(repository);
		}
	}

	Ok(repos)
}

/// Reconciles legacy installations missing an organisation link or
/// `github_account_id` before their provider identity authorizes access.
/// Failed lookups or conflicting accounts leave the row unchanged so access
/// fails closed.
#[cfg(not(target_arch = "wasm32"))]
async fn link_legacy_installations(
	state: &monochange_app_api::AppState,
	repositories: &mut [AccessibleRepository],
) -> Result<(), server_fn::ServerFnError> {
	let Some(app) = state.github_app.as_ref() else {
		return Ok(());
	};
	let mut pending: Vec<(i32, i64)> = repositories
		.iter()
		.filter(|repository| {
			repository.organization_id.is_none() || repository.github_account_id.is_none()
		})
		.map(|repository| {
			(
				repository.installation_id,
				repository.github_installation_id,
			)
		})
		.collect();
	pending.sort_unstable();
	pending.dedup();
	pending.truncate(MAX_LEGACY_INSTALLATIONS_PER_RESYNC);

	for (installation_id, github_installation_id) in pending {
		let Ok(account) = app
			.installation_account(&state.http, github_installation_id)
			.await
		else {
			tracing::warn!(
				installation_id,
				"installation account lookup failed; leaving installation unchanged"
			);
			continue;
		};
		let mut transaction = state
			.db
			.begin_with("BEGIN IMMEDIATE")
			.await
			.map_err(storage_err)?;
		let outcome = monochange_app_db::projects::link_installation_organization(
			&mut transaction,
			installation_id,
			&account,
		)
		.await
		.map_err(storage_err)?;
		let organization_id = match outcome {
			monochange_app_db::projects::LinkInstallationOutcome::Linked(organization_id) => {
				transaction.commit().await.map_err(storage_err)?;
				organization_id
			}
			monochange_app_db::projects::LinkInstallationOutcome::AccountConflict
			| monochange_app_db::projects::LinkInstallationOutcome::InstallationUnavailable
			| monochange_app_db::projects::LinkInstallationOutcome::InvalidAccount => {
				transaction.rollback().await.map_err(storage_err)?;
				continue;
			}
		};

		for repository in repositories
			.iter_mut()
			.filter(|repository| repository.installation_id == installation_id)
		{
			repository.organization_id = Some(organization_id);
			repository.account_type.clone_from(&account.account_type);
			repository
				.info
				.installation_login
				.clone_from(&account.login);
			if repository.github_account_id.is_none()
				&& account.provider == monochange_app_db::projects::GITHUB
				&& account.external_id > 0
			{
				repository.github_account_id = Some(account.external_id);
			}
		}
	}

	Ok(())
}

#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "repos")
)]
#[server(endpoint = "list_repos")]
pub async fn list_repos() -> Result<Vec<RepoInfo>, server_fn::ServerFnError> {
	use std::sync::Arc;

	let state: Arc<monochange_app_api::AppState> = leptos::prelude::expect_context();
	let Some(user_id) = signed_in_user_id().await? else {
		return Ok(vec![]);
	};
	Ok(accessible_repositories(&state, user_id)
		.await?
		.into_iter()
		.map(|repository| repository.info)
		.collect())
}

// An installer can leave an organization while its app remains installed.
// Verify their current owner role rather than treating that old link as access.
// Bind the returned account ID too, because GitHub logins can be reused.
// Concurrent requests for the exact same `(organization, expected_id, token)`
// coalesce onto one live GitHub check and remove the entry as soon as it
// completes, keeping zero cross-request staleness.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn organization_owner(
	state: &monochange_app_api::AppState,
	access_token: &str,
	organization: &str,
	expected_id: i64,
) -> Result<bool, server_fn::ServerFnError> {
	use monochange_app_api::OrgOwnerKey;
	use monochange_app_api::OrgOwnerLookupResult;
	use monochange_app_api::OrgOwnerRegistration;

	if access_token.trim().is_empty() {
		return Err(server_fn::ServerFnError::new(
			"please sign in again to verify organization access",
		));
	}

	let key = OrgOwnerKey {
		organization_lower: organization.to_ascii_lowercase(),
		expected_id,
		token_fingerprint: monochange_app_api::embedded_api::fingerprint(access_token),
	};

	match state.org_owner_coalescer.join_or_lead(key) {
		OrgOwnerRegistration::Leader(flight) => {
			let outcome =
				fetch_organization_owner(state, access_token, organization, expected_id).await;
			let shared = match &outcome {
				Ok(allowed) => OrgOwnerLookupResult::Allowed(*allowed),
				Err(error) => OrgOwnerLookupResult::Error(error.to_string()),
			};
			flight.finish(shared);
			outcome
		}
		OrgOwnerRegistration::Follower(mut watch) => {
			loop {
				if let Some(result) = watch.borrow().clone() {
					return match result {
						OrgOwnerLookupResult::Allowed(allowed) => Ok(allowed),
						OrgOwnerLookupResult::Error(message) => {
							Err(server_fn::ServerFnError::new(message))
						}
					};
				}
				if watch.changed().await.is_err() {
					return fetch_organization_owner(
						state,
						access_token,
						organization,
						expected_id,
					)
					.await;
				}
			}
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
async fn fetch_organization_owner(
	state: &monochange_app_api::AppState,
	access_token: &str,
	organization: &str,
	expected_id: i64,
) -> Result<bool, server_fn::ServerFnError> {
	#[derive(Deserialize)]
	struct Membership {
		state: String,
		role: String,
		organization: MembershipOrganization,
	}

	#[derive(Deserialize)]
	struct MembershipOrganization {
		id: i64,
	}

	let response = state
		.http
		.get(format!(
			"{}/user/memberships/orgs/{}",
			state.github_api_origin.trim_end_matches('/'),
			urlencoding::encode(organization),
		))
		.bearer_auth(access_token)
		.header("Accept", "application/vnd.github+json")
		.header("User-Agent", "monochange-app")
		.send()
		.await
		.map_err(|error| {
			tracing::warn!(%error, "organization membership request failed");
			server_fn::ServerFnError::new("organization access could not be verified")
		})?;

	if response.status() == reqwest::StatusCode::NOT_FOUND {
		return Ok(false);
	}

	if response.status() == reqwest::StatusCode::UNAUTHORIZED {
		return Err(server_fn::ServerFnError::new(
			"please sign in again to verify organization access",
		));
	}

	if !response.status().is_success() {
		tracing::warn!(status = %response.status(), "organization membership request rejected");
		return Err(server_fn::ServerFnError::new(
			"organization access could not be verified",
		));
	}

	let membership: Membership = response.json().await.map_err(|error| {
		tracing::warn!(%error, "organization membership response was invalid");
		server_fn::ServerFnError::new("organization access could not be verified")
	})?;

	Ok(membership.state == "active"
		&& membership.role == "admin"
		&& membership.organization.id == expected_id)
}

#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "repos")
)]
#[server(endpoint = "get_repo")]
pub async fn get_repo(full_name: String) -> Result<Option<RepoInfo>, server_fn::ServerFnError> {
	Ok(list_repos()
		.await?
		.into_iter()
		.find(|repository| repository.github_full_name == full_name))
}
