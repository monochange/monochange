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
