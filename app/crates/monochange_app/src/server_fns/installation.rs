//! Repository setup for the dashboard: connecting repositories through the
//! GitHub App, approving its permissions, and switching to frozen release cuts.

#[cfg(test)]
#[path = "__tests__/installation_tests.rs"]
mod tests;

use axum_extra::extract::cookie::Cookie;
use monochange_app_api::AppState;
use monochange_app_api::github_app::GitHubAppError;
use monochange_app_api::oauth;
use monochange_app_api::release_cut_setup;
use monochange_app_api::release_cut_setup::ReleaseCutCandidate;
use monochange_projects::server_fns::Refusal;
pub use monochange_shared::PermissionUpdate;
pub use monochange_shared::ReleaseCutSetupResult;
pub use monochange_shared::ReleaseCutSuggestion;

use super::repos::accessible_repositories;

/// Where a visitor connects repositories on GitHub.
#[derive(Debug)]
pub struct InstallationLink {
	/// GitHub's page to choose an account and its repositories.
	pub url: String,
	/// Ties GitHub's answer to this browser. A page that shows `url` sets it.
	pub cookie: Cookie<'static>,
}

/// The link that connects repositories, or `None` while this deployment has no
/// GitHub App.
///
/// # Errors
/// Refuses when GitHub doesn't confirm the app.
pub async fn installation_link(state: &AppState) -> Result<Option<InstallationLink>, Refusal> {
	let Some(app) = state.github_app.as_ref() else {
		return Ok(None);
	};
	let address = app.installation_url(&state.http).await.map_err(|error| {
		match error {
			GitHubAppError::Status(_, status, _) => {
				Refusal::new(format!(
					"GitHub repository setup failed with status {status}"
				))
			}
			_ => Refusal::new("GitHub repository setup could not be loaded"),
		}
	})?;
	let pending = oauth::installation_state(&state.jwt_secret)
		.map_err(|error| Refusal::new(format!("OAuth state: {error}")))?;
	let mut address = url::Url::parse(&address)
		.map_err(|error| Refusal::new(format!("Installation URL: {error}")))?;

	address
		.query_pairs_mut()
		.append_pair("state", &pending.state);

	Ok(Some(InstallationLink {
		url: address.into(),
		cookie: pending.cookie,
	}))
}

/// Connected accounts whose installation still runs on older permissions.
///
/// GitHub keeps every installation on the permissions it accepted until an
/// owner of the account approves the app's new request. Signed-in users don't
/// need to sign in again: their access follows the installation once it is
/// approved. A failed GitHub lookup leaves the account out instead of failing
/// the dashboard.
///
/// # Errors
/// Refuses when an organisation can't be verified.
pub async fn permission_updates(
	state: &AppState,
	user_id: i32,
) -> Result<Vec<PermissionUpdate>, Refusal> {
	let Some(app) = state.github_app.as_ref() else {
		return Ok(vec![]);
	};
	let mut installations: Vec<(i64, String, bool)> = accessible_repositories(state, user_id)
		.await?
		.into_iter()
		.map(|repository| {
			(
				repository.github_installation_id,
				repository.info.installation_login,
				repository.account_type == "User",
			)
		})
		.collect();
	installations.sort();
	installations.dedup();

	if installations.is_empty() {
		return Ok(vec![]);
	}

	let requested = match app.requested_permissions(&state.http).await {
		Ok(requested) => requested,
		Err(error) => {
			tracing::warn!(%error, "app permission lookup failed");
			return Ok(vec![]);
		}
	};
	let mut join_set = tokio::task::JoinSet::new();
	for (index, (installation_id, account, personal)) in installations.into_iter().enumerate() {
		let app = app.clone();
		let http = state.http.clone();
		join_set.spawn(async move {
			let result = app.installation_permissions(&http, installation_id).await;
			(index, installation_id, account, personal, result)
		});
	}

	let mut ordered_updates: Vec<(usize, PermissionUpdate)> = Vec::new();
	while let Some(joined) = join_set.join_next().await {
		let Ok((index, installation_id, account, personal, result)) = joined else {
			continue;
		};
		let granted = match result {
			Ok(granted) => granted,
			Err(error) => {
				tracing::warn!(%error, installation = installation_id, "installation permission lookup failed");
				continue;
			}
		};
		let missing: Vec<String> =
			monochange_app_api::github_app::pending_permissions(&requested, &granted)
				.iter()
				.filter(|pending| !personal || !is_organization_permission(&pending.name))
				.map(permission_label)
				.collect();

		if missing.is_empty() {
			continue;
		}

		ordered_updates.push((
			index,
			PermissionUpdate {
				review_url: installation_settings_url(&account, personal, installation_id),
				account,
				missing: missing.join(", "),
			},
		));
	}

	ordered_updates.sort_by_key(|(index, _)| *index);
	Ok(ordered_updates
		.into_iter()
		.map(|(_, update)| update)
		.collect())
}

/// Connected repositories whose merge velocity crossed the high-frequency
/// threshold (>1 merged PR every 10 minutes over at least an hour within the
/// last 24 hours) and have not yet enabled `strategy = "cut"`.
///
/// # Errors
/// Refuses when an organisation can't be verified.
pub async fn release_cut_suggestions(
	state: &AppState,
	user_id: i32,
) -> Result<Vec<ReleaseCutSuggestion>, Refusal> {
	let candidates: Vec<ReleaseCutCandidate> = accessible_repositories(state, user_id)
		.await?
		.into_iter()
		.filter(|repository| !repository.info.installation_suspended)
		.map(|repository| {
			ReleaseCutCandidate {
				github_repo_id: repository.github_repo_id,
				github_installation_id: repository.github_installation_id,
				full_name: repository.info.github_full_name,
			}
		})
		.collect();
	let mut suggestions = release_cut_setup::detect_repositories_release_cut_suggestions(
		state,
		&candidates,
		chrono::Utc::now().timestamp(),
	)
	.await;

	suggestions.sort_by(|left, right| {
		right
			.peak_prs_in_hour
			.cmp(&left.peak_prs_in_hour)
			.then_with(|| left.repository.cmp(&right.repository))
	});

	Ok(suggestions)
}

/// Open, or update, a pull request that configures frozen release cuts
/// (`strategy = "cut"`) on a connected repository that `user_id` manages. A
/// repository with release cohorts switches only `cohort`.
///
/// # Errors
/// Refuses when the repository isn't accessible to the user, when it has
/// release cohorts and `cohort` isn't one of them, or when the GitHub App
/// can't open the pull request.
pub async fn open_release_cut_setup_pr(
	state: &AppState,
	user_id: i32,
	repository: &str,
	cohort: Option<&str>,
) -> Result<ReleaseCutSetupResult, Refusal> {
	let target = accessible_repositories(state, user_id)
		.await?
		.into_iter()
		.find(|candidate| {
			candidate
				.info
				.github_full_name
				.eq_ignore_ascii_case(repository)
		})
		.ok_or_else(|| Refusal::new(format!("Repository `{repository}` is not accessible.")))?;

	if target.info.installation_suspended {
		return Err(Refusal::new(
			"The GitHub App installation for this repository is suspended.",
		));
	}

	release_cut_setup::open_release_cut_setup_pull_request(
		state,
		target.github_installation_id,
		&target.info.github_full_name,
		cohort,
	)
	.await
	.map_err(|error| Refusal::new(error.to_string()))
}

/// The GitHub page where an account owner reviews an installation's
/// permission request.
fn installation_settings_url(account: &str, personal: bool, installation_id: i64) -> String {
	if personal {
		format!("https://github.com/settings/installations/{installation_id}")
	} else {
		format!(
			"https://github.com/organizations/{}/settings/installations/{installation_id}",
			urlencoding::encode(account)
		)
	}
}

/// Organization permissions such as `members` only apply to installations on
/// organizations; GitHub never grants them to a personal account, so a
/// personal installation can't be behind on them.
fn is_organization_permission(name: &str) -> bool {
	name == "members" || name.starts_with("organization_")
}

/// A short label such as `Pull requests: write (now read)`. Built on the
/// server so the dashboard's browser code only renders text.
fn permission_label(permission: &monochange_app_api::github_app::PendingPermission) -> String {
	let mut name = permission.name.replace('_', " ");
	if let Some(first) = name.get_mut(..1) {
		first.make_ascii_uppercase();
	}

	format!(
		"{name}: {} (now {})",
		permission.requested,
		permission.granted.as_deref().unwrap_or("none")
	)
}
