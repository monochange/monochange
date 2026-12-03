//! Persistence and resolution for user- and organization-owned AI model keys.
//!
//! API keys are always stored sealed under the `ModelKey` vault purpose and
//! redacted in `Debug` output. Key resolution is strictly scoped by the
//! verified owner account type (`organizations.account_type`):
//! - Organization repositories use only the organization's active key (or none);
//!   personal repository links are ignored.
//! - Personal user repositories use their linked personal key (or none).
//! - Repositories whose owner account type is missing or unrecognized resolve
//!   no key.

use std::collections::HashMap;
use std::collections::HashSet;

use sqlx::Row;

use crate::DbPool;

/// Full database row for one stored model key.
///
/// Server-only: callers must convert to `ModelKeySummary` before crossing any
/// API or UI boundary.
#[derive(Clone, PartialEq, Eq)]
pub struct ModelKeyRecord {
	pub id: i32,
	pub user_id: Option<i32>,
	pub organization_id: Option<i32>,
	pub label: String,
	pub provider: String,
	pub base_url: Option<String>,
	pub model: String,
	pub sealed_api_key: String,
	pub key_hint: String,
	pub created_at: String,
	pub updated_at: String,
	pub last_used_at: Option<String>,
}

impl std::fmt::Debug for ModelKeyRecord {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("ModelKeyRecord")
			.field("id", &self.id)
			.field("user_id", &self.user_id)
			.field("organization_id", &self.organization_id)
			.field("label", &self.label)
			.field("provider", &self.provider)
			.field("base_url", &self.base_url)
			.field("model", &self.model)
			.field("sealed_api_key", &"[redacted]")
			.field("key_hint", &self.key_hint)
			.field("created_at", &self.created_at)
			.field("updated_at", &self.updated_at)
			.field("last_used_at", &self.last_used_at)
			.finish()
	}
}

/// Values needed to insert or replace a sealed model key.
#[derive(Clone)]
pub struct NewModelKey<'a> {
	pub label: &'a str,
	pub provider: &'a str,
	pub base_url: Option<&'a str>,
	pub model: &'a str,
	pub sealed_api_key: &'a str,
	pub key_hint: &'a str,
}

/// Result of looking up a GitHub repository and its effective CI model key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryModelLookup {
	/// No connected repository matches the numeric GitHub repository id.
	NotInstalled,
	/// The repository row exists, but its installation's stored
	/// `github_account_id` is missing (`None`) or does not match the OIDC
	/// token's `repository_owner_id`, or its linked organisation row does not
	/// match `('github', repository_owner_id)`. Callers must fail closed as not
	/// installed.
	OwnerMismatch {
		repository_id: i32,
		installation_id: i32,
		stored_account_id: Option<i64>,
	},
	/// The repository is installed under the expected owner, with an optional
	/// resolved model key.
	Installed {
		repository_id: i32,
		key: Option<Box<ModelKeyRecord>>,
	},
}

/// Classification of the GitHub account that owns a repository installation.
///
/// Derived from `organizations.account_type` (via `installations.organization_id`),
/// which is refreshed on every installation webhook and dashboard resync.
/// Anything other than the exact strings `"User"` or `"Organization"`, including
/// an unlinked installation (`organization_id IS NULL`), classifies as
/// [`Self::Unknown`] and fails closed for model-key scoping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryOwnerKind {
	User,
	Organization,
	Unknown,
}

impl RepositoryOwnerKind {
	/// Classify an optional stored `organizations.account_type` value.
	#[must_use]
	pub fn from_account_type(account_type: Option<&str>) -> Self {
		match account_type {
			Some("User") => Self::User,
			Some("Organization") => Self::Organization,
			_ => Self::Unknown,
		}
	}
}

/// Minimal record describing one repository linked to a user's personal key.
///
/// Used on `/account` so key owners can always review and remove links even
/// after losing org access or when an installation is suspended, without
/// exposing any live repository metadata (including later renames of private
/// repositories) beyond the full name snapshotted when the link was created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserModelKeyLinkRecord {
	pub repository_id: i32,
	pub repository_full_name: String,
	pub model_key_id: i32,
	pub model_key_label: String,
	pub model_key_hint: String,
	pub inactive: bool,
}

/// Repository metadata used when authorizing repository-level model links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryOwnership {
	pub repository_id: i32,
	pub installation_id: i32,
	pub github_installation_id: i64,
	pub installer_user_id: i32,
	pub owner_kind: RepositoryOwnerKind,
	pub organization_id: Option<i32>,
	pub suspended: bool,
}

fn now_rfc3339() -> String {
	chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Single source of truth for joining a GitHub `installations` row (`i`) to its
/// verified `organizations` row (`o`).
///
/// An installation's owner is verified only when all of these hold:
/// - `i.provider = 'github'`
/// - `i.github_account_id IS NOT NULL`
/// - `o.id = i.organization_id`
/// - `o.provider = 'github'`
/// - `o.github_id = i.github_account_id`
///
/// Every key-resolution, link-write, ownership-lookup, account-link-status, and
/// dashboard-classification path must join through this predicate.
const VERIFIED_OWNER_PREDICATE: &str = "i.provider = 'github' \
	 AND i.github_account_id IS NOT NULL \
	 AND o.id = i.organization_id \
	 AND o.provider = 'github' \
	 AND o.github_id = i.github_account_id";

const MODEL_KEY_COLUMNS: &str = "id, user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint, created_at, updated_at, last_used_at";

fn record_from_row(row: &sqlx::sqlite::SqliteRow) -> ModelKeyRecord {
	ModelKeyRecord {
		id: row.get("id"),
		user_id: row.get("user_id"),
		organization_id: row.get("organization_id"),
		label: row.get("label"),
		provider: row.get("provider"),
		base_url: row.get("base_url"),
		model: row.get("model"),
		sealed_api_key: row.get("sealed_api_key"),
		key_hint: row.get("key_hint"),
		created_at: row.get("created_at"),
		updated_at: row.get("updated_at"),
		last_used_at: row.get("last_used_at"),
	}
}

/// List every model key owned by `user_id`, newest first.
pub async fn list_user_keys(
	pool: &DbPool,
	user_id: i32,
) -> Result<Vec<ModelKeyRecord>, sqlx::Error> {
	let rows = sqlx::query(&format!(
		"SELECT {MODEL_KEY_COLUMNS}
		 FROM model_keys
		 WHERE user_id = $1 AND organization_id IS NULL
		 ORDER BY id DESC"
	))
	.bind(user_id)
	.fetch_all(pool)
	.await?;
	Ok(rows.iter().map(record_from_row).collect())
}

/// Fetch the single active model key for `organization_id`, if any.
pub async fn get_organization_key(
	pool: &DbPool,
	organization_id: i32,
) -> Result<Option<ModelKeyRecord>, sqlx::Error> {
	let row = sqlx::query(&format!(
		"SELECT {MODEL_KEY_COLUMNS}
		 FROM model_keys
		 WHERE organization_id = $1 AND user_id IS NULL"
	))
	.bind(organization_id)
	.fetch_optional(pool)
	.await?;
	Ok(row.as_ref().map(record_from_row))
}

/// Fetch one model key by id.
pub async fn find_key_by_id(
	pool: &DbPool,
	key_id: i32,
) -> Result<Option<ModelKeyRecord>, sqlx::Error> {
	let row = sqlx::query(&format!(
		"SELECT {MODEL_KEY_COLUMNS}
		 FROM model_keys
		 WHERE id = $1"
	))
	.bind(key_id)
	.fetch_optional(pool)
	.await?;
	Ok(row.as_ref().map(record_from_row))
}

/// Create a new personal model key owned by `user_id`.
pub async fn create_user_key(
	pool: &DbPool,
	user_id: i32,
	new_key: &NewModelKey<'_>,
) -> Result<ModelKeyRecord, sqlx::Error> {
	let now = now_rfc3339();
	let row = sqlx::query(&format!(
		"INSERT INTO model_keys (
			user_id, organization_id, label, provider, base_url, model,
			sealed_api_key, key_hint, created_at, updated_at
		 ) VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, $8, $8)
		 RETURNING {MODEL_KEY_COLUMNS}"
	))
	.bind(user_id)
	.bind(new_key.label)
	.bind(new_key.provider)
	.bind(new_key.base_url)
	.bind(new_key.model)
	.bind(new_key.sealed_api_key)
	.bind(new_key.key_hint)
	.bind(&now)
	.fetch_one(pool)
	.await?;
	Ok(record_from_row(&row))
}

/// Set or replace the single active model key for `organization_id`.
///
/// Replaces any existing key for that organization atomically inside one
/// transaction so the uniqueness invariant holds throughout.
pub async fn set_organization_key(
	pool: &DbPool,
	organization_id: i32,
	new_key: &NewModelKey<'_>,
) -> Result<ModelKeyRecord, sqlx::Error> {
	let now = now_rfc3339();
	let mut transaction = pool.begin().await?;
	sqlx::query("DELETE FROM model_keys WHERE organization_id = $1")
		.bind(organization_id)
		.execute(&mut *transaction)
		.await?;
	let row = sqlx::query(&format!(
		"INSERT INTO model_keys (
			user_id, organization_id, label, provider, base_url, model,
			sealed_api_key, key_hint, created_at, updated_at
		 ) VALUES (NULL, $1, $2, $3, $4, $5, $6, $7, $8, $8)
		 RETURNING {MODEL_KEY_COLUMNS}"
	))
	.bind(organization_id)
	.bind(new_key.label)
	.bind(new_key.provider)
	.bind(new_key.base_url)
	.bind(new_key.model)
	.bind(new_key.sealed_api_key)
	.bind(new_key.key_hint)
	.bind(&now)
	.fetch_one(&mut *transaction)
	.await?;
	transaction.commit().await?;
	Ok(record_from_row(&row))
}

/// Delete a personal model key owned by `user_id`. Returns `true` if a row was
/// deleted, or `false` if the key does not exist or belongs to someone else.
pub async fn delete_user_key(
	pool: &DbPool,
	user_id: i32,
	key_id: i32,
) -> Result<bool, sqlx::Error> {
	let result = sqlx::query(
		"DELETE FROM model_keys WHERE id = $1 AND user_id = $2 AND organization_id IS NULL",
	)
	.bind(key_id)
	.bind(user_id)
	.execute(pool)
	.await?;
	Ok(result.rows_affected() > 0)
}

/// Delete the active model key for `organization_id`. Returns `true` if one
/// existed and was deleted.
pub async fn delete_organization_key(
	pool: &DbPool,
	organization_id: i32,
) -> Result<bool, sqlx::Error> {
	let result =
		sqlx::query("DELETE FROM model_keys WHERE organization_id = $1 AND user_id IS NULL")
			.bind(organization_id)
			.execute(pool)
			.await?;
	Ok(result.rows_affected() > 0)
}

/// Result of writing or clearing a repository's linked model key while
/// requiring that the repository still belongs to the authorized installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetRepositoryLinkOutcome {
	/// The link was created, updated, or cleared for the expected installation.
	Updated,
	/// The repository no longer exists or moved to a different installation
	/// between authorization and write.
	InstallationChanged,
}

/// Link a user-owned model key to `repository_id`, or clear the link when
/// `model_key_id` is `None`, only if `repositories.installation_id` still
/// equals `expected_installation_id`.
pub async fn set_repository_link(
	pool: &DbPool,
	repository_id: i32,
	expected_installation_id: i32,
	model_key_id: Option<i32>,
) -> Result<SetRepositoryLinkOutcome, sqlx::Error> {
	let Some(model_key_id) = model_key_id else {
		let mut transaction = pool.begin().await?;
		let deleted = sqlx::query(
			"DELETE FROM repository_model_links
			 WHERE repository_id = $1
			   AND EXISTS (
			       SELECT 1 FROM repositories
			       WHERE id = $1 AND installation_id = $2
			   )",
		)
		.bind(repository_id)
		.bind(expected_installation_id)
		.execute(&mut *transaction)
		.await?;
		if deleted.rows_affected() > 0 {
			transaction.commit().await?;
			return Ok(SetRepositoryLinkOutcome::Updated);
		}
		let still_owned: Option<i32> =
			sqlx::query_scalar("SELECT 1 FROM repositories WHERE id = $1 AND installation_id = $2")
				.bind(repository_id)
				.bind(expected_installation_id)
				.fetch_optional(&mut *transaction)
				.await?;
		transaction.commit().await?;
		return Ok(if still_owned.is_some() {
			SetRepositoryLinkOutcome::Updated
		} else {
			SetRepositoryLinkOutcome::InstallationChanged
		});
	};

	let now = now_rfc3339();
	let result = sqlx::query(&format!(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id, created_at, updated_at
		 )
		 SELECT r.id, r.installation_id, r.github_full_name, $3, $4, $4
		 FROM repositories r
		 JOIN installations i ON i.id = r.installation_id
		 JOIN organizations o ON {VERIFIED_OWNER_PREDICATE}
		 WHERE r.id = $1
		   AND r.installation_id = $2
		   AND r.provider = 'github'
		   AND o.account_type = 'User'
		 ON CONFLICT(repository_id) DO UPDATE SET
		     installation_id = excluded.installation_id,
		     repository_full_name = excluded.repository_full_name,
		     model_key_id = excluded.model_key_id,
		     updated_at = excluded.updated_at"
	))
	.bind(repository_id)
	.bind(expected_installation_id)
	.bind(model_key_id)
	.bind(&now)
	.execute(pool)
	.await?;
	Ok(if result.rows_affected() > 0 {
		SetRepositoryLinkOutcome::Updated
	} else {
		SetRepositoryLinkOutcome::InstallationChanged
	})
}

/// Fetch repository links (`repository_id -> model_key_id`) restricted to keys
/// owned by `user_id` so one user never learns another user's linked key id.
pub async fn list_user_repository_links(
	pool: &DbPool,
	user_id: i32,
) -> Result<HashMap<i32, i32>, sqlx::Error> {
	let rows = sqlx::query(
		"SELECT l.repository_id, l.model_key_id
		 FROM repository_model_links l
		 JOIN model_keys k ON k.id = l.model_key_id
		 WHERE k.user_id = $1 AND k.organization_id IS NULL",
	)
	.bind(user_id)
	.fetch_all(pool)
	.await?;
	Ok(rows
		.into_iter()
		.map(|row| (row.get("repository_id"), row.get("model_key_id")))
		.collect())
}

/// List every repository link currently pointing to any personal key owned by
/// `user_id`, regardless of installation status or current org membership.
///
/// Returns the repository full name snapshotted when each link was written so
/// subsequent renames of private repositories are never disclosed to a former
/// organization admin.
pub async fn list_user_key_links(
	pool: &DbPool,
	user_id: i32,
) -> Result<Vec<UserModelKeyLinkRecord>, sqlx::Error> {
	let rows = sqlx::query(&format!(
		"SELECT l.repository_id, l.repository_full_name,
		        k.id AS model_key_id, k.label AS model_key_label, k.key_hint AS model_key_hint,
		        o.account_type AS verified_account_type
		 FROM repository_model_links l
		 JOIN model_keys k ON k.id = l.model_key_id
		 LEFT JOIN repositories r ON r.id = l.repository_id
		 LEFT JOIN installations i
		   ON i.id = r.installation_id
		  AND i.id = l.installation_id
		  AND i.provider = 'github'
		 LEFT JOIN organizations o ON {VERIFIED_OWNER_PREDICATE}
		 WHERE k.user_id = $1 AND k.organization_id IS NULL
		 ORDER BY l.repository_full_name ASC, l.repository_id ASC"
	))
	.bind(user_id)
	.fetch_all(pool)
	.await?;
	Ok(rows
		.into_iter()
		.map(|row| {
			let verified_account_type: Option<String> = row.get("verified_account_type");
			let owner_kind =
				RepositoryOwnerKind::from_account_type(verified_account_type.as_deref());
			UserModelKeyLinkRecord {
				repository_id: row.get("repository_id"),
				repository_full_name: row.get("repository_full_name"),
				model_key_id: row.get("model_key_id"),
				model_key_label: row.get("model_key_label"),
				model_key_hint: row.get("model_key_hint"),
				inactive: owner_kind != RepositoryOwnerKind::User,
			}
		})
		.collect())
}

/// Delete a repository link authorized solely by ownership of the linked
/// personal key. Returns `true` if a row was deleted, or `false` if no link
/// exists for `repository_id` or the link belongs to another user's key.
pub async fn delete_user_key_link(
	pool: &DbPool,
	user_id: i32,
	repository_id: i32,
) -> Result<bool, sqlx::Error> {
	let result = sqlx::query(
		"DELETE FROM repository_model_links
		 WHERE repository_id = $1
		   AND model_key_id IN (
		       SELECT id FROM model_keys
		       WHERE user_id = $2 AND organization_id IS NULL
		   )",
	)
	.bind(repository_id)
	.bind(user_id)
	.execute(pool)
	.await?;
	Ok(result.rows_affected() > 0)
}

/// Return the subset of `organization_ids` that currently have an active
/// organization model key.
pub async fn organizations_with_active_keys(
	pool: &DbPool,
	organization_ids: &[i32],
) -> Result<HashSet<i32>, sqlx::Error> {
	if organization_ids.is_empty() {
		return Ok(HashSet::new());
	}

	let ids_json = serde_json::to_string(organization_ids).unwrap_or_else(|_| "[]".to_owned());
	let rows = sqlx::query(
		"SELECT DISTINCT k.organization_id
		 FROM json_each($1) AS req
		 JOIN model_keys k ON k.organization_id = CAST(req.value AS INTEGER)
		 WHERE k.user_id IS NULL",
	)
	.bind(ids_json)
	.fetch_all(pool)
	.await?;
	Ok(rows
		.into_iter()
		.filter_map(|row| row.get::<Option<i32>, _>("organization_id"))
		.collect())
}

/// Classify the verified owner kind for each installation in `installation_ids`,
/// filtering strictly by the requested ids in SQL via `json_each` and applying
/// [`VERIFIED_OWNER_PREDICATE`].
pub async fn installation_owner_kinds(
	pool: &DbPool,
	installation_ids: &[i32],
) -> Result<HashMap<i32, RepositoryOwnerKind>, sqlx::Error> {
	if installation_ids.is_empty() {
		return Ok(HashMap::new());
	}

	let ids_json = serde_json::to_string(installation_ids).unwrap_or_else(|_| "[]".to_owned());
	let rows = sqlx::query(&format!(
		"SELECT DISTINCT i.id AS installation_id, o.account_type AS verified_account_type
		 FROM json_each($1) AS req
		 JOIN installations i ON i.id = CAST(req.value AS INTEGER)
		 LEFT JOIN organizations o ON {VERIFIED_OWNER_PREDICATE}"
	))
	.bind(ids_json)
	.fetch_all(pool)
	.await?;
	Ok(rows
		.into_iter()
		.map(|row| {
			let id: i32 = row.get("installation_id");
			let verified_account_type: Option<String> = row.get("verified_account_type");
			(
				id,
				RepositoryOwnerKind::from_account_type(verified_account_type.as_deref()),
			)
		})
		.collect())
}

/// Look up ownership metadata for a repository by its internal id.
pub async fn find_repository_ownership(
	pool: &DbPool,
	repository_id: i32,
) -> Result<Option<RepositoryOwnership>, sqlx::Error> {
	let row = sqlx::query(&format!(
		"SELECT r.id AS repository_id, i.id AS installation_id, i.github_installation_id,
		        i.user_id AS installer_user_id, i.organization_id,
		        o.account_type AS verified_account_type,
		        i.target_type
		 FROM repositories r
		 JOIN installations i ON i.id = r.installation_id
		 LEFT JOIN organizations o ON {VERIFIED_OWNER_PREDICATE}
		 WHERE r.id = $1 AND r.provider = 'github' AND i.provider = 'github'"
	))
	.bind(repository_id)
	.fetch_optional(pool)
	.await?;
	Ok(row.map(|row| {
		let verified_account_type: Option<String> = row.get("verified_account_type");
		RepositoryOwnership {
			repository_id: row.get("repository_id"),
			installation_id: row.get("installation_id"),
			github_installation_id: row.get("github_installation_id"),
			installer_user_id: row.get("installer_user_id"),
			owner_kind: RepositoryOwnerKind::from_account_type(verified_account_type.as_deref()),
			organization_id: row.get("organization_id"),
			suspended: row.get::<String, _>("target_type") == "suspended",
		}
	}))
}

fn resolved_record_from_row(row: &sqlx::sqlite::SqliteRow) -> Option<ModelKeyRecord> {
	let id: i32 = row.get::<Option<i32>, _>("key_id")?;
	Some(ModelKeyRecord {
		id,
		user_id: row.get("key_user_id"),
		organization_id: row.get("key_organization_id"),
		label: row.get("key_label"),
		provider: row.get("key_provider"),
		base_url: row.get("key_base_url"),
		model: row.get("key_model"),
		sealed_api_key: row.get("key_sealed_api_key"),
		key_hint: row.get("key_hint"),
		created_at: row.get("key_created_at"),
		updated_at: row.get("key_updated_at"),
		last_used_at: row.get("key_last_used_at"),
	})
}

/// Resolve the effective CI model key for a GitHub repository by its numeric
/// GitHub repository id (`repositories.github_repo_id`) and verified OIDC
/// owner id (`repository_owner_id`) in one consistent SQL read.
///
/// Suspended installations (`installations.target_type = 'suspended'`) resolve
/// as [`RepositoryModelLookup::NotInstalled`]. Installations whose
/// `github_account_id` is `NULL` or differs from `expected_owner_id`, or whose
/// linked `organizations` row fails [`VERIFIED_OWNER_PREDICATE`], resolve as
/// [`RepositoryModelLookup::OwnerMismatch`] without returning any key.
///
/// Key scoping by verified `organizations.account_type`:
/// - `Organization`: returns the organization's active key, or `None` (personal
///   repository links are ignored).
/// - `User`: returns the repository's linked personal key, or `None`.
/// - `Unknown` (unlinked installation or unrecognized `account_type`):
///   always returns `None`.
pub async fn resolve_key_for_github_repository(
	pool: &DbPool,
	github_repo_id: i64,
	expected_owner_id: i64,
) -> Result<RepositoryModelLookup, sqlx::Error> {
	let repo_row = sqlx::query(&format!(
		"SELECT r.id AS repository_id,
		        i.id AS installation_id,
		        i.github_account_id,
		        i.organization_id,
		        o.id AS verified_org_id,
		        o.account_type AS verified_account_type,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.id
		            WHEN o.account_type = 'User' THEN user_k.id
		            ELSE NULL
		        END AS key_id,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.user_id
		            WHEN o.account_type = 'User' THEN user_k.user_id
		            ELSE NULL
		        END AS key_user_id,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.organization_id
		            WHEN o.account_type = 'User' THEN user_k.organization_id
		            ELSE NULL
		        END AS key_organization_id,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.label
		            WHEN o.account_type = 'User' THEN user_k.label
		            ELSE NULL
		        END AS key_label,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.provider
		            WHEN o.account_type = 'User' THEN user_k.provider
		            ELSE NULL
		        END AS key_provider,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.base_url
		            WHEN o.account_type = 'User' THEN user_k.base_url
		            ELSE NULL
		        END AS key_base_url,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.model
		            WHEN o.account_type = 'User' THEN user_k.model
		            ELSE NULL
		        END AS key_model,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.sealed_api_key
		            WHEN o.account_type = 'User' THEN user_k.sealed_api_key
		            ELSE NULL
		        END AS key_sealed_api_key,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.key_hint
		            WHEN o.account_type = 'User' THEN user_k.key_hint
		            ELSE NULL
		        END AS key_hint,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.created_at
		            WHEN o.account_type = 'User' THEN user_k.created_at
		            ELSE NULL
		        END AS key_created_at,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.updated_at
		            WHEN o.account_type = 'User' THEN user_k.updated_at
		            ELSE NULL
		        END AS key_updated_at,
		        CASE
		            WHEN o.account_type = 'Organization' THEN org_k.last_used_at
		            WHEN o.account_type = 'User' THEN user_k.last_used_at
		            ELSE NULL
		        END AS key_last_used_at
		 FROM repositories r
		 JOIN installations i ON i.id = r.installation_id
		 LEFT JOIN organizations o ON {VERIFIED_OWNER_PREDICATE}
		 LEFT JOIN model_keys org_k
		   ON o.account_type = 'Organization'
		  AND org_k.organization_id = o.id
		  AND org_k.user_id IS NULL
		 LEFT JOIN repository_model_links l
		   ON o.account_type = 'User'
		  AND l.repository_id = r.id
		  AND l.installation_id = r.installation_id
		 LEFT JOIN model_keys user_k
		   ON user_k.id = l.model_key_id
		  AND user_k.user_id IS NOT NULL
		  AND user_k.organization_id IS NULL
		 WHERE r.github_repo_id = $1
		   AND r.provider = 'github'
		   AND i.provider = 'github'
		   AND i.target_type <> 'suspended'"
	))
	.bind(github_repo_id)
	.fetch_optional(pool)
	.await?;

	let Some(repo_row) = repo_row else {
		return Ok(RepositoryModelLookup::NotInstalled);
	};

	let repository_id: i32 = repo_row.get("repository_id");
	let installation_id: i32 = repo_row.get("installation_id");
	let stored_account_id: Option<i64> = repo_row.get("github_account_id");
	if stored_account_id != Some(expected_owner_id) {
		return Ok(RepositoryModelLookup::OwnerMismatch {
			repository_id,
			installation_id,
			stored_account_id,
		});
	}

	let organization_id: Option<i32> = repo_row.get("organization_id");
	let verified_org_id: Option<i32> = repo_row.get("verified_org_id");
	if organization_id.is_some() && verified_org_id.is_none() {
		return Ok(RepositoryModelLookup::OwnerMismatch {
			repository_id,
			installation_id,
			stored_account_id,
		});
	}

	let verified_account_type: Option<String> = repo_row.get("verified_account_type");
	let key = match RepositoryOwnerKind::from_account_type(verified_account_type.as_deref()) {
		RepositoryOwnerKind::Organization | RepositoryOwnerKind::User => {
			resolved_record_from_row(&repo_row).map(Box::new)
		}
		RepositoryOwnerKind::Unknown => None,
	};
	Ok(RepositoryModelLookup::Installed { repository_id, key })
}

/// Record that `key_id` was successfully used by `hosted_ci_decide`.
pub async fn touch_last_used(pool: &DbPool, key_id: i32) -> Result<(), sqlx::Error> {
	let now = now_rfc3339();
	sqlx::query("UPDATE model_keys SET last_used_at = $2 WHERE id = $1")
		.bind(key_id)
		.bind(&now)
		.execute(pool)
		.await?;
	Ok(())
}

#[cfg(test)]
#[path = "__tests__/model_keys_tests.rs"]
mod tests;
