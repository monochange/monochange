//! `SQLite` database connection and migration runner for `monochange_app`.
//!
//! The app stores its state in a local `SQLite` database so development and
//! production use the same database engine.

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::sqlite::SqlitePoolOptions;
use thiserror::Error;

pub mod client_sessions;
pub mod feedback;
pub mod model_keys;
pub mod models;
pub mod oauth;
pub mod projects;
pub mod velocity;

pub type DbPool = sqlx::SqlitePool;
pub type DbClient = welds_connections::sqlite::SqliteClient;

/// Database error type.
#[derive(Debug, Error)]
pub enum DbError {
	#[error("Connection failed: {0}")]
	Connection(String),

	#[error("Migration failed: {0}")]
	Migration(String),
}

/// Create a `SQLite` connection pool.
pub async fn create_pool(database_url: &str) -> Result<DbPool, DbError> {
	let options = database_url
		.parse::<SqliteConnectOptions>()
		.map_err(|error| DbError::Connection(error.to_string()))?
		.create_if_missing(true)
		.foreign_keys(true)
		.journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
		.synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
		.pragma("temp_store", "MEMORY")
		.pragma("cache_size", "-16000")
		.pragma("mmap_size", "67108864")
		.busy_timeout(std::time::Duration::from_secs(5));

	SqlitePoolOptions::new()
		.max_connections(10)
		.connect_with(options)
		.await
		.map_err(|error| DbError::Connection(error.to_string()))
}

/// Get a Welds client from the pool for ORM operations.
pub fn get_client(pool: &DbPool) -> Result<DbClient, DbError> {
	Ok(welds_connections::sqlite::SqliteClient::from(pool.clone()))
}

/// Run database migrations.
pub async fn run_migrations(pool: &DbPool) -> Result<(), DbError> {
	let client = get_client(pool)?;

	let migrations: &[welds::migrations::MigrationFn] = &[
		create_users_tables,
		create_release_automation_tables,
		add_github_user_token_refresh,
		add_organizations_and_projects,
		create_project_feedback,
		create_oauth_state_uses,
		create_client_sessions,
		create_repository_merged_prs,
		create_model_keys,
		add_installation_github_account_id,
		clear_model_links_on_installation_owner_change,
	];

	welds::migrations::up(&client, migrations)
		.await
		.map_err(|error| DbError::Migration(error.to_string()))?;

	for statement in [
		"CREATE INDEX IF NOT EXISTS idx_organizations_provider_login ON organizations(provider, github_login COLLATE NOCASE)",
		"CREATE INDEX IF NOT EXISTS idx_repositories_full_name ON repositories(github_full_name)",
	] {
		sqlx::query(statement)
			.execute(pool)
			.await
			.map_err(|error| DbError::Migration(error.to_string()))?;
	}

	Ok(())
}

// ── Migration functions ──
// The welds `MigrationFn` type alias requires the `Result` return type.
#[allow(clippy::unnecessary_wraps)]
fn create_users_tables(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"001_create_users",
		CreateUsersTable,
	))
}

// The welds `MigrationFn` type alias requires the `Result` return type.
#[allow(clippy::unnecessary_wraps)]
fn create_release_automation_tables(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"002_create_release_automation",
		CreateReleaseAutomationTables,
	))
}

// The welds `MigrationFn` type alias requires the `Result` return type.
#[allow(clippy::unnecessary_wraps)]
fn add_github_user_token_refresh(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"003_add_github_user_token_refresh",
		AddGitHubUserTokenRefresh,
	))
}

// The welds `MigrationFn` type alias requires the `Result` return type.
#[allow(clippy::unnecessary_wraps)]
fn add_organizations_and_projects(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"004_add_organizations_and_projects",
		AddOrganizationsAndProjects,
	))
}

// The welds `MigrationFn` type alias requires the `Result` return type.
#[allow(clippy::unnecessary_wraps)]
fn create_project_feedback(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"005_create_project_feedback",
		CreateProjectFeedback,
	))
}

// The welds migration callback requires this Result signature.
#[allow(clippy::unnecessary_wraps)]
fn create_oauth_state_uses(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"006_create_oauth_state_uses",
		CreateOAuthStateUses,
	))
}

// The welds migration callback requires this Result signature.
#[allow(clippy::unnecessary_wraps)]
fn create_client_sessions(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"007_create_client_sessions",
		CreateClientSessions,
	))
}

// The welds migration callback requires this Result signature.
#[allow(clippy::unnecessary_wraps)]
fn create_repository_merged_prs(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"008_create_repository_merged_prs",
		CreateRepositoryMergedPrs,
	))
}

// The welds migration callback requires this Result signature.
#[allow(clippy::unnecessary_wraps)]
fn create_model_keys(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"009_create_model_keys",
		CreateModelKeys,
	))
}

// The welds migration callback requires this Result signature.
#[allow(clippy::unnecessary_wraps)]
fn add_installation_github_account_id(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"010_add_installation_github_account_id",
		AddInstallationGitHubAccountId,
	))
}

// The welds migration callback requires this Result signature.
#[allow(clippy::unnecessary_wraps)]
fn clear_model_links_on_installation_owner_change(
	_state: &welds::migrations::TableState,
) -> Result<welds::migrations::MigrationStep, welds::WeldsError> {
	Ok(welds::migrations::MigrationStep::new(
		"011_clear_model_links_on_installation_owner_change",
		ClearModelLinksOnInstallationOwnerChange,
	))
}

pub(crate) struct CreateUsersTable;
pub(crate) struct CreateReleaseAutomationTables;
pub(crate) struct AddGitHubUserTokenRefresh;
pub(crate) struct AddOrganizationsAndProjects;
pub(crate) struct CreateProjectFeedback;
pub(crate) struct CreateOAuthStateUses;
pub(crate) struct CreateClientSessions;
pub(crate) struct CreateRepositoryMergedPrs;
pub(crate) struct CreateModelKeys;
pub(crate) struct AddInstallationGitHubAccountId;
pub(crate) struct ClearModelLinksOnInstallationOwnerChange;

fn sql_statements(sql: &str) -> Vec<String> {
	sql.split(';')
		.map(str::trim)
		.filter(|statement| !statement.is_empty())
		.map(|statement| format!("{statement};"))
		.collect()
}

impl welds::migrations::MigrationWriter for CreateUsersTable {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            CREATE TABLE IF NOT EXISTS users (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                github_id INTEGER NOT NULL UNIQUE,
                github_login TEXT NOT NULL,
                github_avatar_url TEXT,
                github_access_token TEXT NOT NULL,
                email TEXT,
                plan_tier TEXT NOT NULL DEFAULT 'free',
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE TABLE IF NOT EXISTS organizations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                github_id INTEGER NOT NULL UNIQUE,
                github_login TEXT NOT NULL,
                github_avatar_url TEXT,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE TABLE IF NOT EXISTS organization_members (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                org_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
                role TEXT NOT NULL DEFAULT 'member',
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                UNIQUE(user_id, org_id)
            );

            CREATE TABLE IF NOT EXISTS installations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                github_installation_id INTEGER NOT NULL UNIQUE,
                github_account_login TEXT NOT NULL,
                github_account_type TEXT NOT NULL,
                target_type TEXT NOT NULL DEFAULT 'selected',
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE TABLE IF NOT EXISTS repositories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                installation_id INTEGER NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
                github_repo_id INTEGER NOT NULL UNIQUE,
                github_full_name TEXT NOT NULL,
                github_private INTEGER NOT NULL DEFAULT 0,
                monochange_config_hash TEXT,
                settings_json TEXT,
                plan_tier TEXT NOT NULL DEFAULT 'free',
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_repos_installation ON repositories(installation_id);
            CREATE INDEX IF NOT EXISTS idx_installations_user ON installations(user_id);
            CREATE INDEX IF NOT EXISTS idx_org_members_user ON organization_members(user_id);
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP TABLE IF EXISTS repositories;
            DROP TABLE IF EXISTS installations;
            DROP TABLE IF EXISTS organization_members;
            DROP TABLE IF EXISTS organizations;
            DROP TABLE IF EXISTS users;
        ",
		)
	}
}

impl welds::migrations::MigrationWriter for CreateReleaseAutomationTables {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            CREATE TABLE IF NOT EXISTS release_schedules (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                repository_id INTEGER NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
                enabled INTEGER NOT NULL DEFAULT 1,
                cadence_json TEXT NOT NULL,
                next_run_at TEXT NOT NULL,
                window_batch_index INTEGER NOT NULL DEFAULT 0,
                last_enqueued_at TEXT,
                base_ref TEXT NOT NULL DEFAULT 'main',
                requested_by_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE TABLE IF NOT EXISTS release_jobs (
                id TEXT PRIMARY KEY,
                schedule_id INTEGER NOT NULL REFERENCES release_schedules(id) ON DELETE CASCADE,
                repository_id INTEGER NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
                kind TEXT NOT NULL,
                status TEXT NOT NULL,
                run_after TEXT NOT NULL,
                scheduled_for TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                max_attempts INTEGER NOT NULL DEFAULT 5,
                locked_by TEXT,
                locked_until TEXT,
                idempotency_key TEXT NOT NULL UNIQUE,
                payload_json TEXT NOT NULL,
                result_json TEXT,
                last_error TEXT,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_release_schedules_due ON release_schedules(enabled, next_run_at);
            CREATE INDEX IF NOT EXISTS idx_release_jobs_due ON release_jobs(status, run_after);
            CREATE INDEX IF NOT EXISTS idx_release_jobs_lock ON release_jobs(locked_until);
            CREATE INDEX IF NOT EXISTS idx_release_jobs_repository ON release_jobs(repository_id);
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP TABLE IF EXISTS release_jobs;
            DROP TABLE IF EXISTS release_schedules;
        ",
		)
	}
}

impl welds::migrations::MigrationWriter for AddGitHubUserTokenRefresh {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            ALTER TABLE users ADD COLUMN github_refresh_token TEXT;
            ALTER TABLE users ADD COLUMN github_access_token_expires_at INTEGER;
            ALTER TABLE users ADD COLUMN github_refresh_token_expires_at INTEGER;
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            ALTER TABLE users DROP COLUMN github_refresh_token_expires_at;
            ALTER TABLE users DROP COLUMN github_access_token_expires_at;
            ALTER TABLE users DROP COLUMN github_refresh_token;
        ",
		)
	}
}

/// Organisations become the dashboard's top level, and projects group an
/// organisation's repositories.
///
/// Every account and repository row gains a `provider` so GitLab, Gitea, and
/// Forgejo can be added as adapters later. `organizations.github_id` keeps its
/// original single-column unique constraint until a non-GitHub provider
/// arrives; the composite `(provider, github_id)` index is the key new code
/// conflicts on.
///
/// Project repositories reference the provider's stable repository id rather
/// than `repositories.id`, because uninstalling and reinstalling the app
/// deletes and recreates repository rows. A project survives that round trip
/// and simply shows its repositories as disconnected in between.
impl welds::migrations::MigrationWriter for AddOrganizationsAndProjects {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            ALTER TABLE users ADD COLUMN provider TEXT NOT NULL DEFAULT 'github';
            ALTER TABLE organizations ADD COLUMN provider TEXT NOT NULL DEFAULT 'github';
            ALTER TABLE organizations ADD COLUMN account_type TEXT NOT NULL DEFAULT 'Organization';
            ALTER TABLE installations ADD COLUMN provider TEXT NOT NULL DEFAULT 'github';
            ALTER TABLE installations ADD COLUMN organization_id INTEGER REFERENCES organizations(id) ON DELETE SET NULL;
            ALTER TABLE repositories ADD COLUMN provider TEXT NOT NULL DEFAULT 'github';

            CREATE UNIQUE INDEX IF NOT EXISTS idx_organizations_provider_account ON organizations(provider, github_id);
            CREATE INDEX IF NOT EXISTS idx_installations_organization ON installations(organization_id);

            CREATE TABLE IF NOT EXISTS projects (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                organization_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
                slug TEXT NOT NULL,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                created_by_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                UNIQUE(organization_id, slug)
            );

            CREATE TABLE IF NOT EXISTS project_repositories (
                project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                provider TEXT NOT NULL DEFAULT 'github',
                repository_external_id INTEGER NOT NULL,
                full_name TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                PRIMARY KEY (project_id, provider, repository_external_id)
            );

            CREATE INDEX IF NOT EXISTS idx_project_repositories_repository ON project_repositories(provider, repository_external_id);
        ",
		)
	}

	// SQLite cannot drop a column that is a foreign key, so rolling back
	// leaves `installations.organization_id` in place; nothing reads it once
	// this migration is reverted.
	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP INDEX IF EXISTS idx_project_repositories_repository;
            DROP TABLE IF EXISTS project_repositories;
            DROP TABLE IF EXISTS projects;
            DROP INDEX IF EXISTS idx_installations_organization;
            DROP INDEX IF EXISTS idx_organizations_provider_account;
            ALTER TABLE repositories DROP COLUMN provider;
            ALTER TABLE installations DROP COLUMN provider;
            ALTER TABLE organizations DROP COLUMN account_type;
            ALTER TABLE organizations DROP COLUMN provider;
            ALTER TABLE users DROP COLUMN provider;
        ",
		)
	}
}

/// Each project's feedback is one versioned document, saved with optimistic
/// concurrency; notifications for its subscribers are rows written in the
/// same transaction as the document that produced them.
impl welds::migrations::MigrationWriter for CreateProjectFeedback {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            CREATE TABLE IF NOT EXISTS project_feedback (
                project_id INTEGER PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
                state_json TEXT NOT NULL,
                version INTEGER NOT NULL,
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE TABLE IF NOT EXISTS feedback_notifications (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                recipient TEXT NOT NULL,
                item_id TEXT NOT NULL,
                notification_json TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_feedback_notifications_recipient ON feedback_notifications(project_id, recipient, id);
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP INDEX IF EXISTS idx_feedback_notifications_recipient;
            DROP TABLE IF EXISTS feedback_notifications;
            DROP TABLE IF EXISTS project_feedback;
        ",
		)
	}
}

/// Consumed browser state survives process restarts and concurrent callbacks.
impl welds::migrations::MigrationWriter for CreateOAuthStateUses {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            CREATE TABLE IF NOT EXISTS oauth_state_uses (
                nonce TEXT PRIMARY KEY NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_oauth_state_uses_expiry ON oauth_state_uses(expires_at);
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements("DROP TABLE IF EXISTS oauth_state_uses;")
	}
}

/// Opaque client-session grants and tokens for the native guest and extension
/// handoff. Only hashes are stored. `users.session_epoch` lets one transaction
/// revoke every browser JWT and client credential a user owns.
impl welds::migrations::MigrationWriter for CreateClientSessions {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            ALTER TABLE users ADD COLUMN session_epoch INTEGER NOT NULL DEFAULT 0;

            CREATE TABLE IF NOT EXISTS client_grants (
                code_hash TEXT PRIMARY KEY NOT NULL,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                client TEXT NOT NULL,
                redirect_uri TEXT NOT NULL,
                code_challenge TEXT NOT NULL,
                session_epoch INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_client_grants_user ON client_grants(user_id);
            CREATE INDEX IF NOT EXISTS idx_client_grants_expiry ON client_grants(expires_at);

            CREATE TABLE IF NOT EXISTS client_sessions (
                id TEXT PRIMARY KEY NOT NULL,
                user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                token_hash TEXT NOT NULL UNIQUE,
                client TEXT NOT NULL,
                session_epoch INTEGER NOT NULL,
                created_at INTEGER NOT NULL,
                last_used_at INTEGER,
                expires_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_client_sessions_user ON client_sessions(user_id);
            CREATE INDEX IF NOT EXISTS idx_client_sessions_expiry ON client_sessions(expires_at);
            CREATE INDEX IF NOT EXISTS idx_client_sessions_token ON client_sessions(token_hash);
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP INDEX IF EXISTS idx_client_sessions_token;
            DROP INDEX IF EXISTS idx_client_sessions_expiry;
            DROP INDEX IF EXISTS idx_client_sessions_user;
            DROP TABLE IF EXISTS client_sessions;
            DROP INDEX IF EXISTS idx_client_grants_expiry;
            DROP INDEX IF EXISTS idx_client_grants_user;
            DROP TABLE IF EXISTS client_grants;
            ALTER TABLE users DROP COLUMN session_epoch;
        ",
		)
	}
}

/// Recent merged pull request timestamps per repository for high-velocity
/// release cut recommendations.
impl welds::migrations::MigrationWriter for CreateRepositoryMergedPrs {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            CREATE TABLE IF NOT EXISTS repository_merged_prs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                github_repo_id INTEGER NOT NULL,
                pull_request_number INTEGER NOT NULL,
                base_branch TEXT NOT NULL,
                merged_at INTEGER NOT NULL,
                UNIQUE(github_repo_id, pull_request_number)
            );

            CREATE INDEX IF NOT EXISTS idx_repo_merged_prs_repo_time
                ON repository_merged_prs(github_repo_id, merged_at DESC);
        ",
		)
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP INDEX IF EXISTS idx_repo_merged_prs_repo_time;
            DROP TABLE IF EXISTS repository_merged_prs;
        ",
		)
	}
}

/// Encrypted user- and organization-owned AI provider keys and repository links
/// for hosted CI decision proxying.
impl welds::migrations::MigrationWriter for CreateModelKeys {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		let mut statements = sql_statements(
			r"
            CREATE TABLE IF NOT EXISTS model_keys (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
                organization_id INTEGER REFERENCES organizations(id) ON DELETE CASCADE,
                label TEXT NOT NULL,
                provider TEXT NOT NULL CHECK (provider IN ('openrouter', 'opencode-go', 'ollama', 'openai-compatible')),
                base_url TEXT,
                model TEXT NOT NULL,
                sealed_api_key TEXT NOT NULL,
                key_hint TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                last_used_at TEXT,
                CHECK ((user_id IS NOT NULL AND organization_id IS NULL) OR (user_id IS NULL AND organization_id IS NOT NULL)),
                CHECK ((provider = 'openai-compatible' AND base_url IS NOT NULL AND length(trim(base_url)) > 0) OR (provider <> 'openai-compatible' AND base_url IS NULL))
            );

            CREATE UNIQUE INDEX IF NOT EXISTS idx_model_keys_organization_unique
                ON model_keys(organization_id)
                WHERE organization_id IS NOT NULL;

            CREATE INDEX IF NOT EXISTS idx_model_keys_user
                ON model_keys(user_id)
                WHERE user_id IS NOT NULL;

            CREATE TABLE IF NOT EXISTS repository_model_links (
                repository_id INTEGER PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
                installation_id INTEGER NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
                repository_full_name TEXT NOT NULL,
                model_key_id INTEGER NOT NULL REFERENCES model_keys(id) ON DELETE CASCADE,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_repository_model_links_key
                ON repository_model_links(model_key_id);
        ",
		);
		// Defence in depth: moving a repository row to a different installation
		// must never leave the previous owner's personal model key link attached.
		statements.push(
			r"CREATE TRIGGER IF NOT EXISTS trg_repositories_clear_model_link_on_transfer
                AFTER UPDATE OF installation_id ON repositories
                WHEN NEW.installation_id <> OLD.installation_id
                BEGIN
                    DELETE FROM repository_model_links WHERE repository_id = NEW.id;
                END;"
				.to_owned(),
		);
		statements
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements(
			r"
            DROP TRIGGER IF EXISTS trg_repositories_clear_model_link_on_transfer;
            DROP INDEX IF EXISTS idx_repository_model_links_key;
            DROP TABLE IF EXISTS repository_model_links;
            DROP INDEX IF EXISTS idx_model_keys_user;
            DROP INDEX IF EXISTS idx_model_keys_organization_unique;
            DROP TABLE IF EXISTS model_keys;
        ",
		)
	}
}

/// Stable GitHub account id on each installation so OIDC `repository_owner_id`
/// checks fail closed before a repository-transfer webhook arrives.
///
/// Additive-only on `SQLite`: adding a nullable column without a non-NULL default
/// updates `sqlite_schema` in O(1) without rewriting or rebuilding existing
/// rows. Existing installations stay `NULL` (failing closed on CI decide) until
/// a signed GitHub installation webhook populates `github_account_id`.
impl welds::migrations::MigrationWriter for AddInstallationGitHubAccountId {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements("ALTER TABLE installations ADD COLUMN github_account_id INTEGER;")
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements("ALTER TABLE installations DROP COLUMN github_account_id;")
	}
}

/// Defence in depth: a personal repository model-key link must never survive an
/// installation's owner change (`github_account_id`, `organization_id`, or
/// `user_id` changing from a previously recorded owner). Backfilling an initial
/// `NULL` `github_account_id` or `NULL` `organization_id` does not fire the
/// trigger.
impl welds::migrations::MigrationWriter for ClearModelLinksOnInstallationOwnerChange {
	fn up_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		vec![
			r"CREATE TRIGGER IF NOT EXISTS trg_installations_clear_model_link_on_owner_change
                AFTER UPDATE OF github_account_id, organization_id, user_id ON installations
                WHEN (OLD.github_account_id IS NOT NULL AND NEW.github_account_id IS NOT OLD.github_account_id)
                  OR (OLD.organization_id IS NOT NULL AND NEW.organization_id IS NOT OLD.organization_id)
                  OR (NEW.user_id <> OLD.user_id)
                BEGIN
                    DELETE FROM repository_model_links WHERE installation_id = NEW.id;
                END;"
				.to_owned(),
		]
	}

	fn down_sql(&self, _syntax: welds::Syntax) -> Vec<String> {
		sql_statements("DROP TRIGGER IF EXISTS trg_installations_clear_model_link_on_owner_change;")
	}
}
