//! The app's `SQLite` database, on leptoskit's database layer.
//!
//! The app stores its state in one local `SQLite` file, so development and
//! production use the same database engine. [`create_pool`] opens it,
//! [`run_migrations`] brings it up to date, and [`sql`] runs the app's own SQL
//! on it. See <https://leptoskit.dev/docs/guide/22-database.html>.

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;

pub mod client_sessions;
pub mod feedback;
pub mod model_keys;
pub mod oauth;
pub mod projects;
pub mod sql;
pub mod velocity;

use std::borrow::Cow;
use std::error::Error;

pub use leptoskit_db::DbError;
use leptoskit_db::Migration;
pub use leptoskit_db::MigrationError;
use leptoskit_db::PoolOptions;
pub use leptoskit_db::Tx;

/// The app's database: a cheap-to-clone handle to a connection pool.
pub type DbPool = leptoskit_db::Db;

/// The most connections open at once.
const MAX_CONNECTIONS: usize = 10;

/// Every migration, in the order `migrations/registry.txt` lists them.
static MIGRATIONS: &[Migration] = leptoskit_db::migrations!("migrations");

/// Why a database URL can't be opened.
#[derive(Debug, thiserror::Error)]
#[error("the database URL can't carry options after `?`; the app sets them itself")]
struct UrlOptions;

/// Opens the `SQLite` database at `database_url`, creating the file if it's
/// missing.
///
/// # Errors
/// Returns [`DbError::Connection`] when the URL isn't a plain `sqlite:` one, or
/// the file can't be opened.
pub async fn create_pool(database_url: &str) -> Result<DbPool, DbError> {
	// leptoskit reads everything after the scheme as the path, so options would
	// silently open a new, empty file named after them.
	if database_url.contains('?') {
		return Err(DbError::Connection(Box::new(UrlOptions)));
	}

	DbPool::connect_with(
		database_url,
		PoolOptions {
			max_connections: MAX_CONNECTIONS,
		},
	)
	.await
}

/// Applies the migrations this database hasn't had yet.
///
/// # Errors
/// Returns [`MigrationError`] when an applied migration's SQL has changed, or a
/// migration fails, which rolls that migration back.
pub async fn run_migrations(pool: &DbPool) -> Result<(), MigrationError> {
	adopt_previous_history(pool).await?;

	let mut migrations = MIGRATIONS.to_vec();
	migrations.extend(newer_migrations(pool).await?);
	pool.migrate(&migrations).await?;
	Ok(())
}

/// Carries over the history of a database that releases before leptoskit's
/// database layer migrated, so none of its migrations runs twice.
///
/// Those releases recorded migrations in `_welds_migrations`. The table stays as
/// it is, because an image rolled back to one of them reads it at startup.
async fn adopt_previous_history(pool: &DbPool) -> Result<(), MigrationError> {
	let recorded = sql::query(
		"SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = '_welds_migrations'",
	)
	.one::<i64>(pool)
	.await?;

	if recorded == 0 || !pool.applied_migrations().await?.is_empty() {
		return Ok(());
	}

	// Creates leptoskit's history table without applying anything.
	pool.migrate(&[]).await?;
	pool.transaction(async |tx| {
		for migration in MIGRATIONS {
			sql::query(
				"INSERT OR IGNORE INTO _leptoskit_migrations (name, checksum, applied_at)
				 SELECT name, ?2, COALESCE(
				     strftime('%Y-%m-%dT%H:%M:%fZ', when_applied, 'unixepoch'),
				     strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
				 )
				 FROM _welds_migrations WHERE name = ?1",
			)
			.bind(migration.name.as_ref())
			.bind(migration.checksum.as_ref())
			.execute(tx)
			.await?;
		}

		Ok(())
	})
	.await
}

/// The migrations a newer release applied, which this build doesn't have.
///
/// leptoskit refuses to start on a database with migrations it doesn't know.
/// Migrations only ever add to the schema, so an image rolled back after one
/// must still start; naming them as already applied lets it.
async fn newer_migrations(pool: &DbPool) -> Result<Vec<Migration>, MigrationError> {
	if pool.applied_migrations().await?.is_empty() {
		return Ok(Vec::new());
	}

	let applied = sql::query("SELECT name, checksum FROM _leptoskit_migrations ORDER BY name")
		.all::<(String, String)>(pool)
		.await?;

	Ok(applied
		.into_iter()
		.filter(|(name, _)| !MIGRATIONS.iter().any(|known| known.name == *name))
		.map(|(name, checksum)| {
			tracing::warn!(
				migration = name,
				"a newer release already changed this database; continuing without its migration"
			);
			Migration {
				name: Cow::Owned(name),
				sql: Cow::Borrowed(""),
				checksum: Cow::Owned(checksum),
				down: None,
				replaces: Vec::new(),
			}
		})
		.collect())
}

/// An error and everything that caused it, for logs.
///
/// Database errors name only the kind of failure when displayed, so that they
/// are safe to show; the driver's own message is in their source.
#[must_use]
pub fn describe(error: &dyn Error) -> String {
	let mut description = error.to_string();
	let mut source = error.source();

	while let Some(cause) = source {
		description.push_str(": ");
		description.push_str(&cause.to_string());
		source = cause.source();
	}

	description
}
