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
