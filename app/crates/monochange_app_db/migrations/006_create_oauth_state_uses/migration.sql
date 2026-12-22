CREATE TABLE IF NOT EXISTS oauth_state_uses (
	nonce TEXT PRIMARY KEY NOT NULL,
	expires_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_oauth_state_uses_expiry ON oauth_state_uses(expires_at);
