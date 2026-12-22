//! Unit tests for database models, migrations, and error types.

// `#[tokio::test]` generates `Builder::expect("Failed building the Runtime")`
// internally; the app code below never calls `Result::expect` directly.
#![allow(clippy::disallowed_methods)]

use crate::DbError;
use crate::DbPool;
use crate::MIGRATIONS;
use crate::Migration;
use crate::MigrationError;
use crate::sql;

// ── Migration tests ──
#[tokio::test]
async fn sqlite_migrations_add_expiring_github_user_token_columns() {
	let pool = crate::create_pool("sqlite::memory:")
		.await
		.unwrap_or_else(|error| panic!("create sqlite pool: {error}"));
	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("run sqlite migrations: {error}"));
	let columns: Vec<String> = sql::query("SELECT name FROM pragma_table_info('users')")
		.all(&pool)
		.await
		.unwrap_or_else(|error| panic!("load users columns: {error}"));
	for column in [
		"github_refresh_token",
		"github_access_token_expires_at",
		"github_refresh_token_expires_at",
	] {
		assert!(columns.contains(&column.to_string()), "missing {column}");
	}
	let installation_columns: Vec<String> =
		sql::query("SELECT name FROM pragma_table_info('installations')")
			.all(&pool)
			.await
			.unwrap_or_else(|error| panic!("load installations columns: {error}"));
	assert!(
		installation_columns.contains(&"github_account_id".to_string()),
		"missing installations.github_account_id"
	);
}

// ── SQLite integration tests ──
#[tokio::test]
async fn sqlite_migrations_create_expected_timestamp_columns() {
	let pool = crate::create_pool("sqlite::memory:")
		.await
		.unwrap_or_else(|error| panic!("create sqlite pool: {error}"));
	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("run sqlite migrations: {error}"));

	for table in [
		"users",
		"organizations",
		"organization_members",
		"installations",
		"repositories",
		"release_schedules",
		"release_jobs",
	] {
		let columns: Vec<String> =
			sql::query(format!("SELECT name FROM pragma_table_info('{table}')"))
				.all(&pool)
				.await
				.unwrap_or_else(|error| panic!("load columns for {table}: {error}"));
		assert!(
			columns.contains(&"created_at".to_string()),
			"{table} should have created_at"
		);
		assert!(
			columns.contains(&"updated_at".to_string()),
			"{table} should have updated_at"
		);
	}
}

// ── Opening and migrating ──

#[tokio::test]
async fn a_url_with_options_is_refused_instead_of_opening_a_file_named_after_them() {
	let error = crate::create_pool("sqlite:app.sqlite3?mode=rwc")
		.await
		.map_or_else(|error| error, |_| panic!("options must be refused"));

	assert!(matches!(error, DbError::Connection(_)), "{error:?}");
	assert!(
		crate::describe(&error).contains("can't carry options"),
		"{}",
		crate::describe(&error)
	);
}

#[tokio::test]
async fn a_database_a_newer_release_migrated_still_starts() {
	let pool = migrated_pool().await;
	sql::query(
		"INSERT INTO _leptoskit_migrations (name, checksum, applied_at) VALUES (?1, ?2, ?3)",
	)
	.bind("999_from_a_newer_release")
	.bind("a checksum this build can't know")
	.bind("2027-01-01T00:00:00.000Z")
	.execute(&pool)
	.await
	.unwrap_or_else(|error| panic!("record a newer migration: {error}"));

	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("start after an image rollback: {error}"));

	assert_eq!(
		applied_names(&pool).await.last().map(String::as_str),
		Some("999_from_a_newer_release"),
		"the newer release finds its own migration still applied"
	);
}

#[tokio::test]
async fn an_applied_migration_whose_sql_changed_stops_startup() {
	let pool = migrated_pool().await;
	sql::query("UPDATE _leptoskit_migrations SET checksum = 'edited' WHERE name = ?1")
		.bind("001_create_users")
		.execute(&pool)
		.await
		.unwrap_or_else(|error| panic!("edit a checksum: {error}"));

	let error = crate::run_migrations(&pool).await.map_or_else(
		|error| error,
		|()| panic!("a changed migration must stop startup"),
	);

	assert!(matches!(error, MigrationError::Changed { .. }), "{error:?}");
}

#[tokio::test]
async fn descriptions_carry_what_the_driver_reported() {
	let pool = migrated_pool().await;

	let error = sql::query("SELECT missing_column FROM users")
		.first::<i64>(&pool)
		.await
		.map_or_else(|error| error, |row| panic!("read {row:?}"));

	assert!(!error.to_string().contains("missing_column"));
	assert!(crate::describe(&error).contains("missing_column"));
}

#[tokio::test]
async fn every_migration_rolls_back_to_an_empty_database_and_applies_again() {
	let pool = migrated_pool().await;

	pool.rollback(MIGRATIONS, MIGRATIONS.len())
		.await
		.unwrap_or_else(|error| panic!("roll every migration back: {error}"));
	let left: Vec<String> = sql::query(
		"SELECT name FROM sqlite_schema
		 WHERE name NOT LIKE '_leptoskit_%' AND name NOT LIKE 'sqlite_%'",
	)
	.all(&pool)
	.await
	.unwrap_or_else(|error| panic!("list what is left: {error}"));
	assert!(left.is_empty(), "left behind: {left:?}");

	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("apply again: {error}"));
	assert_eq!(applied_names(&pool).await.len(), MIGRATIONS.len());
}

async fn migrated_pool() -> DbPool {
	let pool = crate::create_pool("sqlite::memory:")
		.await
		.unwrap_or_else(|error| panic!("create sqlite pool: {error}"));
	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("run migrations: {error}"));
	pool
}

/// The names of the applied migrations, in order.
async fn applied_names(pool: &DbPool) -> Vec<String> {
	sql::query("SELECT name FROM _leptoskit_migrations ORDER BY name")
		.all(pool)
		.await
		.unwrap_or_else(|error| panic!("read applied migrations: {error}"))
}

// ── Release-upgrade rehearsal (v0.3.3 → candidate) ──
//
// Proves the deployed upgrade path: an authentic v0.3.3 database (its real
// first five migrations and their history table, seeded from checked-in text
// fixtures), upgraded through the current runner. The same upgrade is snapshotted
// and restored through the deployed `sqlite3 .backup` mechanism (rehearsed by
// scripts/sqlite-backup-rehearsal.ts against the same schema fixtures).

fn release_upgrade_fixture(name: &str) -> std::path::PathBuf {
	std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../../fixtures/tests/app-sqlite-release-upgrade/")
		.join(name)
}

fn release_upgrade_fixture_content(name: &str) -> String {
	std::fs::read_to_string(release_upgrade_fixture(name))
		.unwrap_or_else(|error| panic!("read fixture {name}: {error}"))
}

/// The migrations v0.3.3 applied.
fn legacy_v033_migrations() -> &'static [Migration] {
	&MIGRATIONS[..5]
}

/// A database that a release before leptoskit's database layer migrated: the
/// same SQL, recorded in that release's own `_welds_migrations` table.
async fn pool_from_an_earlier_release(migrations: &[Migration]) -> DbPool {
	let pool = crate::create_pool("sqlite::memory:")
		.await
		.unwrap_or_else(|error| panic!("create sqlite pool: {error}"));
	pool.run_script(&release_upgrade_fixture_content("welds-migrations.sql"))
		.await
		.unwrap_or_else(|error| panic!("create the earlier history table: {error}"));

	for (migration, when_applied) in migrations.iter().zip(1_780_000_000_i64..) {
		pool.run_script(&migration.sql)
			.await
			.unwrap_or_else(|error| panic!("run {}: {error}", migration.name));
		sql::query(
			"INSERT INTO _welds_migrations (name, when_applied, rollback_sql) VALUES (?1, ?2, ?3)",
		)
		.bind(migration.name.as_ref())
		.bind(when_applied)
		.bind(migration.down.as_deref().unwrap_or_default())
		.execute(&pool)
		.await
		.unwrap_or_else(|error| panic!("record {}: {error}", migration.name));
	}

	pool
}

async fn legacy_pool() -> DbPool {
	let pool = pool_from_an_earlier_release(legacy_v033_migrations()).await;
	pool.run_script(&release_upgrade_fixture_content("seed.sql"))
		.await
		.unwrap_or_else(|error| panic!("seed legacy database: {error}"));
	pool
}

async fn upgraded_pool() -> DbPool {
	let pool = legacy_pool().await;
	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("upgrade legacy database: {error}"));
	pool
}

/// Column lists of every legacy table, captured from the live schema so the
/// digest compares like with like across schema changes.
async fn legacy_table_columns(pool: &DbPool) -> Vec<(String, Vec<String>)> {
	let tables = [
		"feedback_notifications",
		"installations",
		"organization_members",
		"organizations",
		"project_feedback",
		"project_repositories",
		"projects",
		"release_jobs",
		"release_schedules",
		"repositories",
		"users",
	];
	let mut captured = Vec::with_capacity(tables.len());
	for table in tables {
		let columns: Vec<String> =
			sql::query(format!("SELECT name FROM pragma_table_info('{table}')"))
				.all(pool)
				.await
				.unwrap_or_else(|error| panic!("read columns of {table}: {error}"));
		captured.push(((*table).to_string(), columns));
	}
	captured
}

/// Every legacy table's complete content as a SHA-256 digest. Cells are
/// hex-encoded in SQL, so opaque token bytes participate without any UTF-8
/// assumption; the column lists come from the pre-upgrade snapshot.
async fn legacy_state_digest(pool: &DbPool, tables: &[(String, Vec<String>)]) -> String {
	use sha2::Digest;

	let mut material = String::new();
	for (table, columns) in tables {
		let projection: Vec<String> = columns
			.iter()
			.map(|column| format!("hex(\"{column}\")"))
			.collect();
		let rows: Vec<String> = sql::query(format!(
			"SELECT {} FROM \"{table}\" ORDER BY rowid",
			projection.join(" || ',' || ")
		))
		.all(pool)
		.await
		.unwrap_or_else(|error| panic!("read rows of {table}: {error}"));
		material.push_str(table);
		material.push('\n');
		for row in rows {
			material.push_str(&row);
			material.push('\n');
		}
	}
	let digest = sha2::Sha256::digest(material.as_bytes());
	hex::encode(digest)
}

/// What an earlier release recorded, as (name, `when_applied`) in order.
async fn earlier_release_log(pool: &DbPool) -> Vec<(String, i64)> {
	sql::query("SELECT name, when_applied FROM _welds_migrations ORDER BY id")
		.all(pool)
		.await
		.unwrap_or_else(|error| panic!("read the earlier migration log: {error}"))
}

/// What leptoskit recorded, as (name, `applied_at`) in order.
async fn migration_log(pool: &DbPool) -> Vec<(String, String)> {
	sql::query("SELECT name, applied_at FROM _leptoskit_migrations ORDER BY name")
		.all(pool)
		.await
		.unwrap_or_else(|error| panic!("read migration log: {error}"))
}

/// The rehearsal's record of every legacy table's expected row counts.
async fn assert_legacy_row_counts(pool: &DbPool) {
	for (table, expected) in [
		("users", 3),
		("organizations", 2),
		("organization_members", 3),
		("installations", 2),
		("repositories", 3),
		("release_schedules", 1),
		("release_jobs", 2),
		("projects", 2),
		("project_repositories", 2),
		("project_feedback", 1),
		("feedback_notifications", 2),
	] {
		let count: i64 = sql::query(format!("SELECT count(*) FROM {table}"))
			.one(pool)
			.await
			.unwrap_or_else(|error| panic!("count {table}: {error}"));
		assert_eq!(count, expected, "{table} row count");
	}
}

/// Representative legacy values, including the opaque token bytes, that must
/// survive the upgrade byte for byte.
async fn assert_representative_legacy_values(pool: &DbPool) {
	let user: (String, String, String, String, i64, String, i64) = sql::query(
		"SELECT github_login, plan_tier, hex(github_access_token), hex(github_refresh_token),
		 github_access_token_expires_at, provider, session_epoch
		 FROM users WHERE id = 2",
	)
	.one(pool)
	.await
	.unwrap_or_else(|error| panic!("read user 2: {error}"));
	assert_eq!(
		user,
		(
			"fixture-release-lead".into(),
			"pro".into(),
			"3D84F6E21B09AC57D0C83E661F224B558890".into(),
			"7A55C9E301D46B289FC0E7312A6D4599".into(),
			1_791_000_000,
			"github".into(),
			0,
		),
		"opaque token bytes must survive unchanged",
	);

	let repo: (String, String, String, bool) = sql::query(
		"SELECT monochange_config_hash, settings_json, plan_tier, github_private
		 FROM repositories WHERE id = 1",
	)
	.one(pool)
	.await
	.unwrap_or_else(|error| panic!("read repository 1: {error}"));
	assert_eq!(repo.0, "fixture-config-hash-4f1e2d");
	assert_eq!(repo.1, "{\"releaseBranch\":\"trunk\"}");
	assert!(repo.3, "the repository stays private");

	let schedule: (String, i64, String, i64) = sql::query(
		"SELECT cadence_json, window_batch_index, base_ref, requested_by_user_id
		 FROM release_schedules WHERE id = 1",
	)
	.one(pool)
	.await
	.unwrap_or_else(|error| panic!("read schedule 1: {error}"));
	assert_eq!(
		schedule,
		(
			"{\"kind\":\"weekly\",\"day\":\"tuesday\"}".into(),
			2,
			"trunk".into(),
			1
		)
	);

	let (state, version): (String, i64) =
		sql::query("SELECT state_json, version FROM project_feedback WHERE project_id = 1")
			.one(pool)
			.await
			.unwrap_or_else(|error| panic!("read feedback 1: {error}"));
	assert_eq!(version, 3);
	assert!(state.contains("fixture-item-1"));

	// The upgraded schema must still serve every column a v0.3.3 reader names
	// (equivalent reader SQL from the tag's model definitions, in a fixture).
	for (index, statement) in release_upgrade_fixture_content("legacy-reader-checks.sql")
		.split(";\n")
		.map(str::trim)
		.filter(|statement| !statement.is_empty())
		.enumerate()
	{
		let rows: i64 = sql::query(format!(
			"SELECT count(*) FROM (\n{}\n)",
			statement.trim_end_matches(';')
		))
		.one(pool)
		.await
		.unwrap_or_else(|error| panic!("legacy reader query {index}: {error}"));
		assert!(rows > 0, "legacy reader query {index} returned no rows");
	}
}

async fn assert_database_integrity(pool: &DbPool) {
	let quick_check: String = sql::query("PRAGMA quick_check")
		.one(pool)
		.await
		.unwrap_or_else(|error| panic!("quick_check: {error}"));
	assert_eq!(quick_check, "ok");
	let foreign_key_violations: i64 = sql::query("SELECT count(*) FROM pragma_foreign_key_check")
		.one(pool)
		.await
		.unwrap_or_else(|error| panic!("foreign_key_check: {error}"));
	assert_eq!(foreign_key_violations, 0, "foreign_key_check must be clean");
}

#[test]
fn release_upgrade_schema_fixtures_match_the_migrations() {
	let words = |sql: &str| sql.split_whitespace().collect::<Vec<_>>().join(" ");

	for (fixture, migrations) in [
		("legacy-schema.sql", &MIGRATIONS[..5]),
		("candidate-schema.sql", &MIGRATIONS[5..7]),
	] {
		let sql: Vec<_> = migrations
			.iter()
			.map(|migration| migration.sql.as_ref())
			.collect();
		assert_eq!(
			words(&release_upgrade_fixture_content(fixture)),
			words(&sql.join("\n")),
			"{fixture} must stay the SQL of the migrations it stands for",
		);
	}
}

#[tokio::test]
async fn release_upgrade_preserves_v033_data_and_records_the_candidate_migrations() {
	let pool = legacy_pool().await;
	let legacy_columns = legacy_table_columns(&pool).await;
	let digest_before = legacy_state_digest(&pool, &legacy_columns).await;
	let legacy_log = earlier_release_log(&pool).await;
	assert_eq!(
		legacy_log
			.iter()
			.map(|(name, _)| name.as_str())
			.collect::<Vec<_>>(),
		[
			"001_create_users",
			"002_create_release_automation",
			"003_add_github_user_token_refresh",
			"004_add_organizations_and_projects",
			"005_create_project_feedback",
		],
	);

	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("upgrade: {error}"));

	// The only legacy-schema changes are the documented `users.session_epoch`
	// and `installations.github_account_id` columns; every other legacy table
	// keeps its exact column set.
	let columns_after = legacy_table_columns(&pool).await;
	for (index, (table, columns_before)) in legacy_columns.iter().enumerate() {
		let (table_after, columns) = &columns_after[index];
		assert_eq!(table_after, table);
		if table == "users" {
			assert_eq!(columns.len(), columns_before.len() + 1);
			assert_eq!(&columns[..columns_before.len()], columns_before.as_slice());
			assert_eq!(columns[columns_before.len()], "session_epoch");
		} else if table == "installations" {
			assert_eq!(columns.len(), columns_before.len() + 1);
			assert_eq!(&columns[..columns_before.len()], columns_before.as_slice());
			assert_eq!(columns[columns_before.len()], "github_account_id");
		} else {
			assert_eq!(
				columns, columns_before,
				"{table} column set must not change"
			);
		}
	}

	// Every legacy row survives byte for byte, including opaque token bytes.
	assert_eq!(
		legacy_state_digest(&pool, &legacy_columns).await,
		digest_before
	);
	assert_legacy_row_counts(&pool).await;
	assert_representative_legacy_values(&pool).await;
	assert_database_integrity(&pool).await;

	// The history an earlier release reads after an image rollback is untouched,
	// and leptoskit's history carries it over with its original times.
	assert_eq!(earlier_release_log(&pool).await, legacy_log);
	let upgraded_log = migration_log(&pool).await;
	assert_eq!(
		upgraded_log
			.iter()
			.map(|(name, _)| name.as_str())
			.collect::<Vec<_>>(),
		MIGRATIONS
			.iter()
			.map(|migration| migration.name.as_ref())
			.collect::<Vec<_>>(),
	);
	assert_eq!(upgraded_log[0].1, "2026-05-28T20:26:40.000Z");
	assert_eq!(upgraded_log[4].1, "2026-05-28T20:26:44.000Z");

	// New auth, velocity, and model-key schemas exist, and every existing user reads the epoch default.
	let tables: Vec<String> =
		sql::query("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
			.all(&pool)
			.await
			.unwrap_or_else(|error| panic!("list tables: {error}"));
	for table in [
		"oauth_state_uses",
		"client_grants",
		"client_sessions",
		"repository_merged_prs",
		"model_keys",
		"repository_model_links",
	] {
		assert!(
			tables.contains(&table.to_string()),
			"missing new table {table}"
		);
	}
	let indexes: Vec<String> = sql::query(
		"SELECT name FROM sqlite_master WHERE type = 'index' AND name IS NOT NULL ORDER BY name",
	)
	.all(&pool)
	.await
	.unwrap_or_else(|error| panic!("list indexes: {error}"));
	for index in [
		"idx_oauth_state_uses_expiry",
		"idx_client_grants_user",
		"idx_client_grants_expiry",
		"idx_client_sessions_user",
		"idx_client_sessions_expiry",
		"idx_client_sessions_token",
		"idx_repo_merged_prs_repo_time",
		"idx_model_keys_organization_unique",
		"idx_model_keys_user",
		"idx_repository_model_links_key",
	] {
		assert!(
			indexes.contains(&index.to_string()),
			"missing new index {index}"
		);
	}
	let epochs: Vec<i64> = sql::query("SELECT session_epoch FROM users ORDER BY id")
		.all(&pool)
		.await
		.unwrap_or_else(|error| panic!("read epochs: {error}"));
	assert_eq!(
		epochs,
		[0, 0, 0],
		"existing users must read the session_epoch default"
	);
	let installation_account_ids: Vec<Option<i64>> =
		sql::query("SELECT github_account_id FROM installations ORDER BY id")
			.all(&pool)
			.await
			.unwrap_or_else(|error| panic!("read installation github_account_id: {error}"));
	assert!(
		!installation_account_ids.is_empty()
			&& installation_account_ids.iter().all(Option::is_none),
		"migration 010 must leave existing installations rows untouched with NULL github_account_id: {installation_account_ids:?}"
	);
}

#[tokio::test]
async fn second_upgrade_pass_is_idempotent_and_preserves_post_upgrade_writes() {
	let pool = upgraded_pool().await;
	let upgraded_columns = legacy_table_columns(&pool).await;
	let log_after_upgrade = migration_log(&pool).await;
	assert_legacy_row_counts(&pool).await;

	// First writes the upgraded app performs: a new user (epoch default
	// applies), an oauth state nonce, and a hashed client session.
	pool.run_script(&release_upgrade_fixture_content("post-upgrade-writes.sql"))
		.await
		.unwrap_or_else(|error| panic!("post-upgrade writes: {error}"));

	// A second migration pass over the running database must change nothing:
	// compare a full digest taken after these writes with one taken after the
	// pass, so even the newest rows are proven untouched.
	let digest_before_second_pass = legacy_state_digest(&pool, &upgraded_columns).await;
	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("second migration pass: {error}"));

	assert_eq!(
		legacy_state_digest(&pool, &upgraded_columns).await,
		digest_before_second_pass,
	);
	assert_eq!(
		migration_log(&pool).await,
		log_after_upgrade,
		"no migration may re-apply or rewrite history"
	);
	assert_database_integrity(&pool).await;

	// The post-upgrade writes survive the second pass: nothing in the
	// migration path rolls back or overwrites newer data.
	let session: (i64, String) =
		sql::query("SELECT session_epoch, hex(token_hash) FROM client_sessions WHERE user_id = 4")
			.one(&pool)
			.await
			.unwrap_or_else(|error| panic!("read post-upgrade session: {error}"));
	assert_eq!(session.0, 0);
	assert_eq!(session.1, "AABBCCDD0011EE2233445566");
	let nonce: i64 = sql::query(
		"SELECT expires_at FROM oauth_state_uses WHERE nonce = X'6E6F6E636531323334353637383930'",
	)
	.one(&pool)
	.await
	.unwrap_or_else(|error| panic!("read post-upgrade nonce: {error}"));
	assert_eq!(nonce, 1_792_000_000);
	let new_user_login: String = sql::query("SELECT github_login FROM users WHERE id = 4")
		.one(&pool)
		.await
		.unwrap_or_else(|error| panic!("read post-upgrade user: {error}"));
	assert_eq!(new_user_login, "fixture-post-upgrade");

	// Plain INSERT without the new column still receives the epoch default.
	let inserted_epoch: i64 = sql::query(
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES (5, 77005, 'fixture-default-epoch', '') RETURNING session_epoch",
	)
	.one(&pool)
	.await
	.unwrap_or_else(|error| panic!("insert default-epoch user: {error}"));
	assert_eq!(
		inserted_epoch, 0,
		"session_epoch default must apply to plain inserts"
	);
}

/// The release running just before this one had every migration but the last.
#[tokio::test]
async fn an_up_to_date_earlier_database_only_gains_the_new_migrations() {
	let pool = pool_from_an_earlier_release(&MIGRATIONS[..11]).await;

	crate::run_migrations(&pool)
		.await
		.unwrap_or_else(|error| panic!("upgrade: {error}"));

	let applied = applied_names(&pool).await;
	assert_eq!(applied.len(), MIGRATIONS.len());
	assert_eq!(earlier_release_log(&pool).await.len(), 11);
	assert_database_integrity(&pool).await;
}

/// Limits of image rollback: a v0.3.3 image skips every migration it finds in
/// `_welds_migrations`, so it starts as long as its own five are still listed
/// there. This proves the history and an additive schema, NOT that the v0.3.3
/// binary itself was re-run.
#[tokio::test]
async fn a_rolled_back_v033_image_finds_all_its_migrations_applied() {
	let pool = upgraded_pool().await;
	let applied: Vec<String> = earlier_release_log(&pool)
		.await
		.into_iter()
		.map(|(name, _)| name)
		.collect();

	for migration in legacy_v033_migrations() {
		assert!(
			applied.iter().any(|name| *name == migration.name),
			"v0.3.3 would run {} again",
			migration.name
		);
	}
}
