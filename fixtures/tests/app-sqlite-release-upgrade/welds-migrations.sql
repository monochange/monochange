-- The migration history table of releases before leptoskit's database layer.
CREATE TABLE IF NOT EXISTS _welds_migrations (
	id INTEGER PRIMARY KEY AUTOINCREMENT,
	name TEXT NOT NULL UNIQUE,
	when_applied INTEGER NOT NULL,
	rollback_sql TEXT NOT NULL
);
