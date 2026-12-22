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
