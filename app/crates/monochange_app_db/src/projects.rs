//! Organisations and the projects created from them.
//!
//! An organisation is a provider account the monochange app is installed on:
//! a GitHub organisation, or a personal account. A project groups one or more
//! of an organisation's repositories under one name. Projects reference
//! repositories by the provider's stable id, so they survive the app being
//! uninstalled and reinstalled.

use thiserror::Error;

use crate::DbError;
use crate::DbPool;
use crate::Tx;
use crate::sql;
use crate::sql::FromRow;
use crate::sql::Row;

/// The provider every row created today belongs to.
pub const GITHUB: &str = "github";

#[derive(Debug, Error)]
pub enum ProjectStoreError {
	#[error("a project with the slug `{0}` already exists in this organisation")]
	SlugTaken(String),
	#[error(transparent)]
	Database(#[from] DbError),
}

/// Two stored accounts share the login a lookup named.
#[derive(Debug, Error)]
#[error("organization login is ambiguous")]
struct AmbiguousLogin;

/// A provider account as reported by the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountIdentity {
	pub provider: String,
	pub external_id: i64,
	pub login: String,
	/// `Organization` or `User`, as the provider names them.
	pub account_type: String,
	pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationRecord {
	pub id: i32,
	pub provider: String,
	pub external_id: i64,
	pub login: String,
	pub account_type: String,
	pub avatar_url: Option<String>,
}

const ORGANIZATION_COLUMNS: &str =
	"id, provider, github_id, github_login, account_type, github_avatar_url";

/// Reads [`ORGANIZATION_COLUMNS`].
impl FromRow for OrganizationRecord {
	fn from_row(row: &mut Row) -> Result<Self, DbError> {
		Ok(Self {
			id: row.take()?,
			provider: row.take()?,
			external_id: row.take()?,
			login: row.take()?,
			account_type: row.take()?,
			avatar_url: row.take()?,
		})
	}
}

/// A repository a project includes, by its provider identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepositoryRecord {
	pub provider: String,
	pub external_id: i64,
	/// Last known `owner/name`; kept so a disconnected repository still has a
	/// readable name.
	pub full_name: String,
}

impl FromRow for ProjectRepositoryRecord {
	fn from_row(row: &mut Row) -> Result<Self, DbError> {
		Ok(Self {
			provider: row.take()?,
			external_id: row.take()?,
			full_name: row.take()?,
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
	pub id: i32,
	pub organization_id: i32,
	pub slug: String,
	pub name: String,
	pub description: String,
	pub repository_count: i64,
}

const PROJECT_COLUMNS: &str = "p.id, p.organization_id, p.slug, p.name, p.description,
	(SELECT COUNT(*) FROM project_repositories r WHERE r.project_id = p.id) AS repository_count";

/// Reads [`PROJECT_COLUMNS`].
impl FromRow for ProjectRecord {
	fn from_row(row: &mut Row) -> Result<Self, DbError> {
		Ok(Self {
			id: row.take()?,
			organization_id: row.take()?,
			slug: row.take()?,
			name: row.take()?,
			description: row.take()?,
			repository_count: row.take()?,
		})
	}
}

/// What a new or edited project contains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDraft {
	pub slug: String,
	pub name: String,
	pub description: String,
	pub repositories: Vec<ProjectRepositoryRecord>,
}

fn now() -> String {
	chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Outcome of linking an installation to its provider account's organisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkInstallationOutcome {
	/// The installation is linked to the organisation row with this id.
	Linked(i32),
	/// The installation already records a different `github_account_id` or is
	/// already linked to an organisation with a different provider/account id,
	/// so no organisation or installation row was modified.
	AccountConflict,
	/// The installation row no longer exists or changed before the link could
	/// be written, so nothing was written.
	InstallationUnavailable,
	/// A GitHub account identity carried a non-positive external id, so nothing
	/// was written.
	InvalidAccount,
}

/// Inserts or refreshes an organisation and links the installation to it.
///
/// Called whenever the provider tells monochange about an installation's
/// account, so logins and avatars follow renames. When linking a GitHub
/// installation whose `github_account_id` is still `NULL`, this also fills it
/// from `account.external_id`. Runs in a savepoint of the caller's transaction:
/// if a GitHub account id is non-positive, the stored identity conflicts, or
/// the guarded update does not update exactly one installation row, it writes
/// nothing, and what the caller wrote before stays for it to commit.
///
/// # Errors
/// Returns database failures, having written nothing.
pub async fn link_installation_organization(
	transaction: &Tx,
	installation_id: i32,
	account: &AccountIdentity,
) -> Result<LinkInstallationOutcome, DbError> {
	let github_account_id = if account.provider == GITHUB {
		if account.external_id <= 0
			|| account.login.trim().is_empty()
			|| account.account_type.trim().is_empty()
		{
			tracing::warn!(
				installation_id,
				"refusing to link installation with incomplete GitHub account identity"
			);
			return Ok(LinkInstallationOutcome::InvalidAccount);
		}
		Some(account.external_id)
	} else {
		None
	};

	sql::query("SAVEPOINT link_installation")
		.execute(transaction)
		.await?;
	let outcome =
		write_installation_link(transaction, installation_id, account, github_account_id).await;

	if !matches!(outcome, Ok(LinkInstallationOutcome::Linked(_))) {
		sql::query("ROLLBACK TO link_installation")
			.execute(transaction)
			.await?;
	}

	sql::query("RELEASE link_installation")
		.execute(transaction)
		.await?;
	outcome
}

/// Writes the link, or part of it: the caller undoes everything but
/// [`LinkInstallationOutcome::Linked`].
async fn write_installation_link(
	transaction: &Tx,
	installation_id: i32,
	account: &AccountIdentity,
	github_account_id: Option<i64>,
) -> Result<LinkInstallationOutcome, DbError> {
	let existing = sql::query(
		"SELECT i.github_account_id, i.organization_id,
		        o.provider AS org_provider, o.github_id AS org_github_id
		 FROM installations i
		 LEFT JOIN organizations o ON o.id = i.organization_id
		 WHERE i.id = ?1",
	)
	.bind(installation_id)
	.first::<(Option<i64>, Option<i32>, Option<String>, Option<i64>)>(transaction)
	.await?;
	if let (
		Some(expected),
		Some((stored_account_id, linked_org_id, linked_org_provider, linked_org_github_id)),
	) = (github_account_id, existing)
	{
		let account_mismatch = stored_account_id.is_some_and(|stored| stored != expected);
		let organization_mismatch = linked_org_id.is_some()
			&& (linked_org_provider.as_deref() != Some(GITHUB)
				|| linked_org_github_id != Some(expected));
		if account_mismatch || organization_mismatch {
			tracing::warn!(
				installation_id,
				"refusing to link installation whose stored identity differs from account identity"
			);
			return Ok(LinkInstallationOutcome::AccountConflict);
		}
	}

	let timestamp = now();
	let organization_id: i32 = sql::query(
		"INSERT INTO organizations (provider, github_id, github_login, github_avatar_url, account_type, created_at, updated_at)
		 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
		 ON CONFLICT(provider, github_id) DO UPDATE SET
		     github_login = excluded.github_login,
		     github_avatar_url = COALESCE(excluded.github_avatar_url, organizations.github_avatar_url),
		     account_type = excluded.account_type,
		     updated_at = excluded.updated_at
		 RETURNING id",
	)
	.bind(&account.provider)
	.bind(account.external_id)
	.bind(&account.login)
	.bind(&account.avatar_url)
	.bind(&account.account_type)
	.bind(&timestamp)
	.one(transaction)
	.await?;
	let updated = sql::query(
		"UPDATE installations
		 SET organization_id = ?2,
		     github_account_id = COALESCE(github_account_id, ?3),
		     github_account_login = ?4,
		     github_account_type = ?5,
		     updated_at = ?6
		 WHERE id = ?1
		   AND (?3 IS NULL OR github_account_id IS NULL OR github_account_id = ?3)
		   AND (
		       ?3 IS NULL
		       OR organization_id IS NULL
		       OR EXISTS (
		           SELECT 1
		           FROM organizations o
		           WHERE o.id = installations.organization_id
		             AND o.provider = 'github'
		             AND o.github_id = ?3
		       )
		   )",
	)
	.bind(installation_id)
	.bind(organization_id)
	.bind(github_account_id)
	.bind(&account.login)
	.bind(&account.account_type)
	.bind(&timestamp)
	.execute(transaction)
	.await?;
	if updated != 1 {
		return Ok(LinkInstallationOutcome::InstallationUnavailable);
	}
	Ok(LinkInstallationOutcome::Linked(organization_id))
}

/// Resolves a provider login only when it identifies exactly one account.
///
/// Logins can be renamed and reused. Ambiguous stored metadata must not
/// select an arbitrary tenant for the public project portal.
///
/// # Errors
/// Returns a database error on query failure or an ambiguous login.
pub async fn find_organization(
	pool: &DbPool,
	provider: &str,
	login: &str,
) -> Result<Option<OrganizationRecord>, DbError> {
	let mut records = sql::query(format!(
		"SELECT {ORGANIZATION_COLUMNS}
		 FROM organizations WHERE provider = ?1 AND github_login = ?2 COLLATE NOCASE LIMIT 2"
	))
	.bind(provider)
	.bind(login)
	.all(pool)
	.await?;

	if records.len() > 1 {
		return Err(DbError::Query(Box::new(AmbiguousLogin)));
	}

	Ok(records.pop())
}

/// Resolves the stable organization identity linked to an installation.
///
/// # Errors
/// Returns a database error when the organization query fails.
pub async fn find_organization_by_id(
	pool: &DbPool,
	provider: &str,
	organization_id: i32,
) -> Result<Option<OrganizationRecord>, DbError> {
	sql::query(format!(
		"SELECT {ORGANIZATION_COLUMNS} FROM organizations WHERE provider = ?1 AND id = ?2"
	))
	.bind(provider)
	.bind(organization_id)
	.first(pool)
	.await
}

/// Resolves multiple stable organization identities in one query, keyed by `id`.
///
/// # Errors
/// Returns a database error when the organization query fails.
pub async fn find_organizations_by_ids(
	pool: &DbPool,
	provider: &str,
	organization_ids: &[i32],
) -> Result<std::collections::HashMap<i32, OrganizationRecord>, DbError> {
	if organization_ids.is_empty() {
		return Ok(std::collections::HashMap::new());
	}

	Ok(sql::query(format!(
		"SELECT {ORGANIZATION_COLUMNS} FROM organizations
		 WHERE provider = ?1 AND id IN (SELECT value FROM json_each(?2))"
	))
	.bind(provider)
	.bind_ids(organization_ids)
	.all::<OrganizationRecord>(pool)
	.await?
	.into_iter()
	.map(|record| (record.id, record))
	.collect())
}

pub async fn list_projects(
	pool: &DbPool,
	organization_id: i32,
) -> Result<Vec<ProjectRecord>, DbError> {
	sql::query(format!(
		"SELECT {PROJECT_COLUMNS} FROM projects p WHERE p.organization_id = ?1 ORDER BY p.name COLLATE NOCASE"
	))
	.bind(organization_id)
	.all(pool)
	.await
}

/// Load projects for multiple organizations in one query, keyed by `organization_id`.
pub async fn list_projects_for_organizations(
	pool: &DbPool,
	organization_ids: &[i32],
) -> Result<std::collections::HashMap<i32, Vec<ProjectRecord>>, DbError> {
	use std::collections::HashMap;

	let mut by_org: HashMap<i32, Vec<ProjectRecord>> =
		HashMap::with_capacity(organization_ids.len());
	if organization_ids.is_empty() {
		return Ok(by_org);
	}

	let records = sql::query(format!(
		"SELECT {PROJECT_COLUMNS} FROM projects p
		 WHERE p.organization_id IN (SELECT value FROM json_each(?1))
		 ORDER BY p.organization_id ASC, p.name COLLATE NOCASE"
	))
	.bind_ids(organization_ids)
	.all::<ProjectRecord>(pool)
	.await?;

	for record in records {
		by_org
			.entry(record.organization_id)
			.or_default()
			.push(record);
	}

	Ok(by_org)
}

pub async fn find_project(
	pool: &DbPool,
	organization_id: i32,
	slug: &str,
) -> Result<Option<ProjectRecord>, DbError> {
	sql::query(format!(
		"SELECT {PROJECT_COLUMNS} FROM projects p WHERE p.organization_id = ?1 AND p.slug = ?2"
	))
	.bind(organization_id)
	.bind(slug)
	.first(pool)
	.await
}

pub async fn project_repositories(
	pool: &DbPool,
	project_id: i32,
) -> Result<Vec<ProjectRepositoryRecord>, DbError> {
	sql::query(
		"SELECT provider, repository_external_id, full_name FROM project_repositories
		 WHERE project_id = ?1 ORDER BY full_name COLLATE NOCASE",
	)
	.bind(project_id)
	.all(pool)
	.await
}

fn slug_conflict(error: DbError, slug: &str) -> ProjectStoreError {
	if error.is_conflict() {
		ProjectStoreError::SlugTaken(slug.to_owned())
	} else {
		ProjectStoreError::Database(error)
	}
}

async fn replace_repositories(
	transaction: &Tx,
	project_id: i32,
	repositories: &[ProjectRepositoryRecord],
) -> Result<(), DbError> {
	sql::query("DELETE FROM project_repositories WHERE project_id = ?1")
		.bind(project_id)
		.execute(transaction)
		.await?;

	for repository in repositories {
		sql::query(
			"INSERT INTO project_repositories (project_id, provider, repository_external_id, full_name, created_at)
			 VALUES (?1, ?2, ?3, ?4, ?5)",
		)
		.bind(project_id)
		.bind(&repository.provider)
		.bind(repository.external_id)
		.bind(&repository.full_name)
		.bind(now())
		.execute(transaction)
		.await?;
	}

	Ok(())
}

/// Creates a project and its repository links in one transaction.
pub async fn create_project(
	pool: &DbPool,
	organization_id: i32,
	created_by_user_id: i32,
	draft: &ProjectDraft,
) -> Result<i32, ProjectStoreError> {
	let transaction = pool.begin().await?;
	let project_id: i32 = sql::query(
		"INSERT INTO projects (organization_id, slug, name, description, created_by_user_id, created_at, updated_at)
		 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) RETURNING id",
	)
	.bind(organization_id)
	.bind(&draft.slug)
	.bind(&draft.name)
	.bind(&draft.description)
	.bind(created_by_user_id)
	.bind(now())
	.one(&transaction)
	.await
	.map_err(|error| slug_conflict(error, &draft.slug))?;
	replace_repositories(&transaction, project_id, &draft.repositories).await?;
	transaction.commit().await?;
	Ok(project_id)
}

/// Renames a project and replaces its repositories in one transaction.
pub async fn update_project(
	pool: &DbPool,
	project_id: i32,
	draft: &ProjectDraft,
) -> Result<(), ProjectStoreError> {
	let transaction = pool.begin().await?;
	sql::query(
		"UPDATE projects SET slug = ?2, name = ?3, description = ?4, updated_at = ?5 WHERE id = ?1",
	)
	.bind(project_id)
	.bind(&draft.slug)
	.bind(&draft.name)
	.bind(&draft.description)
	.bind(now())
	.execute(&transaction)
	.await
	.map_err(|error| slug_conflict(error, &draft.slug))?;
	replace_repositories(&transaction, project_id, &draft.repositories).await?;
	transaction.commit().await?;
	Ok(())
}

pub async fn delete_project(pool: &DbPool, project_id: i32) -> Result<(), DbError> {
	sql::query("DELETE FROM projects WHERE id = ?1")
		.bind(project_id)
		.execute(pool)
		.await?;
	Ok(())
}

#[cfg(test)]
#[path = "__tests__/projects_tests.rs"]
mod tests;
