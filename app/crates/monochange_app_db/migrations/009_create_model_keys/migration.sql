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

CREATE TRIGGER IF NOT EXISTS trg_repositories_clear_model_link_on_transfer
	AFTER UPDATE OF installation_id ON repositories
	WHEN NEW.installation_id <> OLD.installation_id
	BEGIN
		DELETE FROM repository_model_links WHERE repository_id = NEW.id;
	END;
