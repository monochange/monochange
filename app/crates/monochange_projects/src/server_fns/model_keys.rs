//! Server functions for user and organization AI model keys and repository links.
//!
//! All endpoints require a browser session cookie (native/extension client
//! tokens are blocked both by `bearer_gate` and `require_browser`), and every
//! mutation or probe requires a same-origin `Origin` header.
//!
//! Secret API keys are write-only: they are sealed immediately under
//! `VaultPurpose::ModelKey` and never returned, logged, or echoed in errors.

#[cfg(test)]
#[path = "__tests__/model_keys_tests.rs"]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use leptos::prelude::*;
use leptos::server;
pub use monochange_shared::DashboardModelConfig;
pub use monochange_shared::ModelKeySummary;
pub use monochange_shared::ModelKeyTestResult;
pub use monochange_shared::ModelProvider;
pub use monochange_shared::RepositoryModelKeyScope;
pub use monochange_shared::RepositoryModelLinkStatus;
pub use monochange_shared::UserModelKeyLink;

#[cfg(not(target_arch = "wasm32"))]
const ORG_PERSONAL_KEY_ERROR: &str = "Personal model keys can't be used on organization repositories. Ask an organization owner to add an organization key.";
#[cfg(not(target_arch = "wasm32"))]
const UNKNOWN_OWNER_KEY_ERROR: &str = "This repository's GitHub account type couldn't be verified. Refresh Repositories and keys or reinstall the monochange GitHub App, then try again.";

#[cfg(not(target_arch = "wasm32"))]
const MAX_LABEL_CHARS: usize = 100;
#[cfg(not(target_arch = "wasm32"))]
const MAX_MODEL_CHARS: usize = 200;
#[cfg(not(target_arch = "wasm32"))]
const MIN_API_KEY_CHARS: usize = 12;
#[cfg(not(target_arch = "wasm32"))]
const MAX_API_KEY_BYTES: usize = 4096;

#[cfg(not(target_arch = "wasm32"))]
fn server_err(message: impl Into<String>) -> server_fn::ServerFnError {
	server_fn::ServerFnError::new(message.into())
}

#[cfg(not(target_arch = "wasm32"))]
fn db_err(error: impl std::error::Error) -> server_fn::ServerFnError {
	tracing::error!(error = %monochange_app_db::describe(&error), "model key database error");
	server_err("Model key storage is temporarily unavailable.")
}

#[cfg(not(target_arch = "wasm32"))]
async fn require_browser()
-> Result<monochange_app_api::sessions::BrowserPrincipal, server_fn::ServerFnError> {
	match super::principal().await? {
		monochange_app_api::sessions::Principal::Browser(user) => Ok(user),
		_ => Err(server_err("Authentication required")),
	}
}

/// State-changing browser calls must come from the site's own origin.
#[cfg(not(target_arch = "wasm32"))]
async fn require_same_origin(
	state: &monochange_app_api::AppState,
) -> Result<(), server_fn::ServerFnError> {
	use leptos_axum::extract;

	let headers: axum::http::HeaderMap = extract().await?;
	let expected = state.site_origin();
	let same_origin = headers
		.get(axum::http::header::ORIGIN)
		.and_then(|value| value.to_str().ok())
		.zip(expected.as_deref())
		.is_some_and(|(origin, expected)| origin == expected);

	if !same_origin {
		return Err(server_err("Cross-origin request rejected"));
	}

	Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
struct ValidatedKeyInput {
	label: String,
	provider: ModelProvider,
	base_url: Option<String>,
	model: String,
	sealed_api_key: String,
	key_hint: String,
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_bounded_text(
	value: &str,
	max_chars: usize,
	field_label: &str,
) -> Result<String, server_fn::ServerFnError> {
	let trimmed = value.trim();

	if trimmed.is_empty() || trimmed.chars().count() > max_chars {
		return Err(server_err(format!(
			"{field_label} must be between 1 and {max_chars} characters."
		)));
	}

	Ok(trimmed.to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_base_url_for_provider(
	provider: ModelProvider,
	base_url: &str,
) -> Result<Option<String>, server_fn::ServerFnError> {
	let trimmed = base_url.trim();

	if provider.requires_base_url() {
		let validated =
			monochange_app_api::model_proxy::validate_openai_compatible_base_url(trimmed)
				.map_err(|error| server_err(error.to_string()))?;

		return Ok(Some(validated.as_str().trim_end_matches('/').to_owned()));
	}

	if !trimmed.is_empty() {
		return Err(server_err(
			"Base URL is only allowed for the openai-compatible provider.",
		));
	}

	Ok(None)
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_api_key(api_key: &str) -> Result<&str, server_fn::ServerFnError> {
	if api_key.is_empty() {
		return Err(server_err("API key must not be empty."));
	}

	if api_key
		.chars()
		.any(|ch| ch.is_whitespace() || ch.is_control())
	{
		return Err(server_err(
			"API key must not contain whitespace or control characters.",
		));
	}

	if api_key.chars().count() < MIN_API_KEY_CHARS {
		return Err(server_err(format!(
			"API key must be at least {MIN_API_KEY_CHARS} characters."
		)));
	}

	if api_key.len() > MAX_API_KEY_BYTES {
		return Err(server_err(format!(
			"API key must be at most {MAX_API_KEY_BYTES} bytes."
		)));
	}

	Ok(api_key)
}

/// Validate user-supplied model key fields and seal the secret under the
/// `ModelKey` vault purpose before persisting.
#[cfg(not(target_arch = "wasm32"))]
fn validate_and_seal_input(
	vault: &monochange_app_api::token_vault::TokenVault,
	label: &str,
	provider: &str,
	base_url: &str,
	model: &str,
	api_key: &str,
) -> Result<ValidatedKeyInput, server_fn::ServerFnError> {
	let label = validate_bounded_text(label, MAX_LABEL_CHARS, "Label")?;
	let provider = ModelProvider::parse(provider).ok_or_else(|| {
		server_err(
			"Unsupported provider. Choose openrouter, opencode-go, ollama, or openai-compatible.",
		)
	})?;
	let model = validate_bounded_text(model, MAX_MODEL_CHARS, "Model identifier")?;
	let normalized_base_url = validate_base_url_for_provider(provider, base_url)?;
	let validated_key = validate_api_key(api_key)?;

	let key_hint = monochange_app_api::model_proxy::key_hint(validated_key);
	let sealed_api_key = vault.seal_with_purpose(
		validated_key,
		monochange_app_api::token_vault::VaultPurpose::ModelKey,
	);

	Ok(ValidatedKeyInput {
		label,
		provider,
		base_url: normalized_base_url,
		model,
		sealed_api_key,
		key_hint,
	})
}

#[cfg(not(target_arch = "wasm32"))]
fn to_summary(
	record: monochange_app_db::model_keys::ModelKeyRecord,
) -> Result<ModelKeySummary, server_fn::ServerFnError> {
	let provider = ModelProvider::parse(&record.provider)
		.ok_or_else(|| server_err("Stored model key has an unsupported provider."))?;
	Ok(ModelKeySummary {
		id: record.id,
		label: record.label,
		provider,
		base_url: record.base_url,
		model: record.model,
		key_hint: record.key_hint,
		created_at: record.created_at,
		updated_at: record.updated_at,
		last_used_at: record.last_used_at,
	})
}

/// Verify that `user_id` currently administers GitHub organization `org_id`.
///
/// `organization_members` is not populated by production sync; instead
/// `monochange_app` verifies live active GitHub `admin` (owner) membership via
/// `GET /user/memberships/orgs/{login}` bound to the organization's stable
/// `github_id`.
#[cfg(not(target_arch = "wasm32"))]
async fn verify_organization_admin_by_id(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization_id: i32,
) -> Result<bool, server_fn::ServerFnError> {
	let Some(org) = monochange_app_db::projects::find_organization_by_id(
		&state.db,
		monochange_app_db::projects::GITHUB,
		organization_id,
	)
	.await
	.map_err(db_err)?
	else {
		return Ok(false);
	};

	if org.account_type != "Organization" {
		return Ok(false);
	}

	let token = super::auth::github_user_access_token(state, user_id).await?;
	super::repos::organization_owner(state, &token, &org.login, org.external_id).await
}

/// Resolve a GitHub organization by login and confirm `user_id` is an active
/// GitHub organization admin (owner).
#[cfg(not(target_arch = "wasm32"))]
async fn require_organization_admin(
	state: &monochange_app_api::AppState,
	user_id: i32,
	organization_login: &str,
) -> Result<monochange_app_db::projects::OrganizationRecord, server_fn::ServerFnError> {
	let forbidden =
		|| server_err("Only organization owners or admins can manage organization AI model keys.");
	let Some(org) = monochange_app_db::projects::find_organization(
		&state.db,
		monochange_app_db::projects::GITHUB,
		organization_login,
	)
	.await
	.map_err(|_| forbidden())?
	else {
		return Err(forbidden());
	};

	if org.account_type != "Organization" {
		return Err(server_err(
			"Organization AI model keys are only available for GitHub organizations.",
		));
	}

	let token = super::auth::github_user_access_token(state, user_id).await?;
	let is_admin =
		super::repos::organization_owner(state, &token, &org.login, org.external_id).await?;
	if !is_admin {
		return Err(forbidden());
	}

	Ok(org)
}

/// Confirm `user_id` holds verified repository authority over `repository_id`:
/// - For a verified personal (`User`) installation, they must be the installer.
/// - For a verified organization installation (`Organization`), they must
///   currently administer that organization.
/// - For an unverified (`Unknown`) installation, no user holds verified
///   repository authority (so an Unknown installer cannot clear another user's
///   link).
#[cfg(not(target_arch = "wasm32"))]
async fn require_verified_repository_authority(
	state: &monochange_app_api::AppState,
	user_id: i32,
	repository_id: i32,
) -> Result<monochange_app_db::model_keys::RepositoryOwnership, server_fn::ServerFnError> {
	let forbidden = || server_err("You do not have permission to configure this repository.");
	let Some(ownership) =
		monochange_app_db::model_keys::find_repository_ownership(&state.db, repository_id)
			.await
			.map_err(db_err)?
	else {
		return Err(forbidden());
	};

	match ownership.owner_kind {
		monochange_app_db::model_keys::RepositoryOwnerKind::User
			if ownership.installer_user_id == user_id =>
		{
			Ok(ownership)
		}
		monochange_app_db::model_keys::RepositoryOwnerKind::Organization => {
			let org_id = ownership.organization_id.ok_or_else(forbidden)?;
			let is_admin = verify_organization_admin_by_id(state, user_id, org_id).await?;

			if !is_admin {
				return Err(forbidden());
			}

			Ok(ownership)
		}
		_ => Err(forbidden()),
	}
}

/// Confirm `user_id` may attempt to link a personal key to `repository_id` and
/// return the repository's ownership metadata so [`set_repository_model_link`]
/// can return distinct scope errors for `Organization` and `Unknown` owners
/// without disclosing repository existence to unauthorized callers.
#[cfg(not(target_arch = "wasm32"))]
async fn require_repository_link_scope(
	state: &monochange_app_api::AppState,
	user_id: i32,
	repository_id: i32,
) -> Result<monochange_app_db::model_keys::RepositoryOwnership, server_fn::ServerFnError> {
	let forbidden = || server_err("You do not have permission to configure this repository.");
	let Some(ownership) =
		monochange_app_db::model_keys::find_repository_ownership(&state.db, repository_id)
			.await
			.map_err(db_err)?
	else {
		return Err(forbidden());
	};

	match ownership.owner_kind {
		monochange_app_db::model_keys::RepositoryOwnerKind::User
		| monochange_app_db::model_keys::RepositoryOwnerKind::Unknown
			if ownership.installer_user_id == user_id =>
		{
			Ok(ownership)
		}
		monochange_app_db::model_keys::RepositoryOwnerKind::Organization => {
			let org_id = ownership.organization_id.ok_or_else(forbidden)?;
			let is_admin = verify_organization_admin_by_id(state, user_id, org_id).await?;

			if !is_admin {
				return Err(forbidden());
			}

			Ok(ownership)
		}
		_ => Err(forbidden()),
	}
}

/// List all personal AI model keys owned by the signed-in browser user.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "list_user_model_keys")]
pub async fn list_user_model_keys() -> Result<Vec<ModelKeySummary>, server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	let records = monochange_app_db::model_keys::list_user_keys(&state.db, user.user_id)
		.await
		.map_err(db_err)?;
	records.into_iter().map(to_summary).collect()
}

/// Create a new personal AI model key for the signed-in browser user.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "create_user_model_key")]
pub async fn create_user_model_key(
	label: String,
	provider: String,
	#[server(default)] base_url: String,
	model: String,
	api_key: String,
) -> Result<ModelKeySummary, server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;

	let validated = validate_and_seal_input(
		&state.token_vault,
		&label,
		&provider,
		&base_url,
		&model,
		&api_key,
	)?;
	let record = monochange_app_db::model_keys::create_user_key(
		&state.db,
		user.user_id,
		&monochange_app_db::model_keys::NewModelKey {
			label: &validated.label,
			provider: validated.provider.as_str(),
			base_url: validated.base_url.as_deref(),
			model: &validated.model,
			sealed_api_key: &validated.sealed_api_key,
			key_hint: &validated.key_hint,
		},
	)
	.await
	.map_err(db_err)?;
	to_summary(record)
}

/// Create a personal AI model key and use it for one personal repository, so
/// a repository row can add its key in one step, with or without JavaScript.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "create_and_link_user_model_key")]
pub async fn create_and_link_user_model_key(
	repository_id: i32,
	label: String,
	provider: String,
	#[server(default)] base_url: String,
	model: String,
	api_key: String,
) -> Result<ModelKeySummary, server_fn::ServerFnError> {
	let key = create_user_model_key(label, provider, base_url, model, api_key).await?;
	set_repository_model_link(repository_id, key.id.to_string()).await?;
	Ok(key)
}

/// Delete one personal AI model key owned by the signed-in browser user.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "delete_user_model_key")]
pub async fn delete_user_model_key(key_id: i32) -> Result<(), server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;

	let deleted = monochange_app_db::model_keys::delete_user_key(&state.db, user.user_id, key_id)
		.await
		.map_err(db_err)?;
	if !deleted {
		return Err(server_err("Model key not found."));
	}

	Ok(())
}

/// Test a personal or organization AI model key through the server proxy.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "test_model_key")]
pub async fn test_model_key(key_id: i32) -> Result<ModelKeyTestResult, server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;

	let Some(record) = monochange_app_db::model_keys::find_key_by_id(&state.db, key_id)
		.await
		.map_err(db_err)?
	else {
		return Err(server_err("Model key not found."));
	};

	let authorized = match (record.user_id, record.organization_id) {
		(Some(owner_id), None) => owner_id == user.user_id,
		(None, Some(org_id)) => {
			verify_organization_admin_by_id(&state, user.user_id, org_id).await?
		}
		_ => false,
	};
	if !authorized {
		return Err(server_err("Model key not found."));
	}

	let provider = ModelProvider::parse(&record.provider)
		.ok_or_else(|| server_err("Stored model key has an unsupported provider."))?;
	let api_key = state
		.token_vault
		.open_with_purpose(
			&record.sealed_api_key,
			monochange_app_api::token_vault::VaultPurpose::ModelKey,
		)
		.map_err(|_| server_err("Stored model key could not be decrypted."))?;

	Ok(monochange_app_api::model_proxy::probe_model_key(
		provider,
		record.base_url.as_deref(),
		&record.model,
		api_key,
		&state.model_proxy_overrides,
	)
	.await)
}

/// Load the user's personal keys and per-repository link status for the dashboard.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "list_dashboard_model_config")]
pub async fn list_dashboard_model_config() -> Result<DashboardModelConfig, server_fn::ServerFnError>
{
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();

	let keys = monochange_app_db::model_keys::list_user_keys(&state.db, user.user_id)
		.await
		.map_err(db_err)?
		.into_iter()
		.map(to_summary)
		.collect::<Result<Vec<_>, _>>()?;
	let accessible = super::repos::accessible_repositories(&state, user.user_id).await?;
	let links = monochange_app_db::model_keys::list_user_repository_links(&state.db, user.user_id)
		.await
		.map_err(db_err)?;
	let installation_ids: Vec<i32> = accessible.iter().map(|repo| repo.installation_id).collect();
	let installation_kinds =
		monochange_app_db::model_keys::installation_owner_kinds(&state.db, &installation_ids)
			.await
			.map_err(db_err)?;
	let org_ids: Vec<i32> = accessible
		.iter()
		.filter(|repo| {
			installation_kinds.get(&repo.installation_id)
				== Some(&monochange_app_db::model_keys::RepositoryOwnerKind::Organization)
		})
		.filter_map(|repo| repo.organization_id)
		.collect();
	let orgs_with_keys =
		monochange_app_db::model_keys::organizations_with_active_keys(&state.db, &org_ids)
			.await
			.map_err(db_err)?;

	let repositories = accessible
		.into_iter()
		.map(|repo| {
			let owner_kind = installation_kinds
				.get(&repo.installation_id)
				.copied()
				.unwrap_or(monochange_app_db::model_keys::RepositoryOwnerKind::Unknown);
			match owner_kind {
				monochange_app_db::model_keys::RepositoryOwnerKind::User => {
					RepositoryModelLinkStatus {
						repository_id: repo.info.id,
						scope: RepositoryModelKeyScope::User,
						linked_model_key_id: links.get(&repo.info.id).copied(),
						using_organization_key: false,
					}
				}
				monochange_app_db::model_keys::RepositoryOwnerKind::Organization => {
					RepositoryModelLinkStatus {
						repository_id: repo.info.id,
						scope: RepositoryModelKeyScope::Organization,
						linked_model_key_id: None,
						using_organization_key: repo
							.organization_id
							.is_some_and(|org_id| orgs_with_keys.contains(&org_id)),
					}
				}
				monochange_app_db::model_keys::RepositoryOwnerKind::Unknown => {
					RepositoryModelLinkStatus {
						repository_id: repo.info.id,
						scope: RepositoryModelKeyScope::Unknown,
						linked_model_key_id: None,
						using_organization_key: false,
					}
				}
			}
		})
		.collect();

	Ok(DashboardModelConfig { keys, repositories })
}

/// Link or unlink one of the signed-in user's personal keys to a repository.
///
/// Personal keys can only be linked to repositories owned by a verified
/// personal (`User`) account. Pass an empty `model_key_id` string to remove an
/// existing link: the owner of the linked personal key can always remove their
/// own link, while removing any other link requires verified repository
/// authority (verified `User` installer or verified active `Organization`
/// admin).
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "set_repository_model_link")]
pub async fn set_repository_model_link(
	repository_id: i32,
	#[server(default)] model_key_id: String,
) -> Result<(), server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;

	let parsed_key_id = resolve_owned_personal_key_id(&state, user.user_id, &model_key_id).await?;
	let Some(key_id) = parsed_key_id else {
		// The key owner can always remove their own link regardless of current
		// repository or installation state.
		if monochange_app_db::model_keys::delete_user_key_link(
			&state.db,
			user.user_id,
			repository_id,
		)
		.await
		.map_err(db_err)?
		{
			return Ok(());
		}

		// Any other removal requires verified repository authority (never an
		// Unknown installer clearing someone else's link).
		let ownership =
			require_verified_repository_authority(&state, user.user_id, repository_id).await?;
		let outcome = monochange_app_db::model_keys::set_repository_link(
			&state.db,
			repository_id,
			ownership.installation_id,
			None,
		)
		.await
		.map_err(db_err)?;
		if outcome == monochange_app_db::model_keys::SetRepositoryLinkOutcome::InstallationChanged {
			return Err(server_err(
				"This repository's installation changed while saving the model key link. Refresh and try again.",
			));
		}
		return Ok(());
	};

	let ownership = require_repository_link_scope(&state, user.user_id, repository_id).await?;
	match ownership.owner_kind {
		monochange_app_db::model_keys::RepositoryOwnerKind::Organization => {
			return Err(server_err(ORG_PERSONAL_KEY_ERROR));
		}
		monochange_app_db::model_keys::RepositoryOwnerKind::Unknown => {
			return Err(server_err(UNKNOWN_OWNER_KEY_ERROR));
		}
		monochange_app_db::model_keys::RepositoryOwnerKind::User => {}
	}

	if ownership.suspended {
		return Err(server_err(
			"The GitHub App installation for this repository is suspended.",
		));
	}

	let outcome = monochange_app_db::model_keys::set_repository_link(
		&state.db,
		repository_id,
		ownership.installation_id,
		Some(key_id),
	)
	.await
	.map_err(db_err)?;
	if outcome == monochange_app_db::model_keys::SetRepositoryLinkOutcome::InstallationChanged {
		return Err(server_err(
			"This repository's installation changed while saving the model key link. Refresh and try again.",
		));
	}
	Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
async fn resolve_owned_personal_key_id(
	state: &monochange_app_api::AppState,
	user_id: i32,
	raw_key_id: &str,
) -> Result<Option<i32>, server_fn::ServerFnError> {
	let trimmed = raw_key_id.trim();

	if trimmed.is_empty() {
		return Ok(None);
	}

	let key_id: i32 = trimmed
		.parse()
		.map_err(|_| server_err("Invalid model key selection."))?;
	let Some(key) = monochange_app_db::model_keys::find_key_by_id(&state.db, key_id)
		.await
		.map_err(db_err)?
	else {
		return Err(server_err("Model key not found."));
	};

	if key.user_id != Some(user_id) || key.organization_id.is_some() {
		return Err(server_err("Model key not found."));
	}

	Ok(Some(key_id))
}

/// List every repository link currently pointing to any of the signed-in
/// user's personal AI model keys, including repositories the user can no longer
/// view on the dashboard (lost organization access or suspended installation).
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "list_user_model_key_links")]
pub async fn list_user_model_key_links() -> Result<Vec<UserModelKeyLink>, server_fn::ServerFnError>
{
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	let records = monochange_app_db::model_keys::list_user_key_links(&state.db, user.user_id)
		.await
		.map_err(db_err)?;
	Ok(records
		.into_iter()
		.map(|record| {
			UserModelKeyLink {
				repository_id: record.repository_id,
				repository_full_name: record.repository_full_name,
				model_key_id: record.model_key_id,
				model_key_label: record.model_key_label,
				model_key_hint: record.model_key_hint,
				inactive: record.inactive,
			}
		})
		.collect())
}

/// Remove a repository link pointing to one of the signed-in user's personal
/// AI model keys. Authorized solely by key ownership (no repository,
/// installation, or organization check).
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "remove_user_model_key_link")]
pub async fn remove_user_model_key_link(
	repository_id: i32,
) -> Result<(), server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;

	let deleted =
		monochange_app_db::model_keys::delete_user_key_link(&state.db, user.user_id, repository_id)
			.await
			.map_err(db_err)?;

	if !deleted {
		return Err(server_err("Repository link not found."));
	}

	Ok(())
}

/// Read the active AI model key metadata for a GitHub organization.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "get_organization_model_key")]
pub async fn get_organization_model_key(
	organization: String,
) -> Result<Option<ModelKeySummary>, server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	let org = require_organization_admin(&state, user.user_id, &organization).await?;

	monochange_app_db::model_keys::get_organization_key(&state.db, org.id)
		.await
		.map_err(db_err)?
		.map(to_summary)
		.transpose()
}

/// Set or replace the single active AI model key for a GitHub organization.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "set_organization_model_key")]
pub async fn set_organization_model_key(
	organization: String,
	label: String,
	provider: String,
	#[server(default)] base_url: String,
	model: String,
	api_key: String,
) -> Result<ModelKeySummary, server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;
	let org = require_organization_admin(&state, user.user_id, &organization).await?;

	let validated = validate_and_seal_input(
		&state.token_vault,
		&label,
		&provider,
		&base_url,
		&model,
		&api_key,
	)?;
	let record = monochange_app_db::model_keys::set_organization_key(
		&state.db,
		org.id,
		&monochange_app_db::model_keys::NewModelKey {
			label: &validated.label,
			provider: validated.provider.as_str(),
			base_url: validated.base_url.as_deref(),
			model: &validated.model,
			sealed_api_key: &validated.sealed_api_key,
			key_hint: &validated.key_hint,
		},
	)
	.await
	.map_err(db_err)?;
	to_summary(record)
}

/// Remove the active AI model key for a GitHub organization.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "model_keys")
)]
#[server(endpoint = "delete_organization_model_key")]
pub async fn delete_organization_model_key(
	organization: String,
) -> Result<(), server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state = expect_context::<Arc<monochange_app_api::AppState>>();
	require_same_origin(&state).await?;
	let org = require_organization_admin(&state, user.user_id, &organization).await?;

	let deleted = monochange_app_db::model_keys::delete_organization_key(&state.db, org.id)
		.await
		.map_err(db_err)?;

	if !deleted {
		return Err(server_err("Organization has no active AI model key."));
	}

	Ok(())
}
