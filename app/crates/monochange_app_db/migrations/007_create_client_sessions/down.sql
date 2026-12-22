DROP INDEX IF EXISTS idx_client_sessions_token;
DROP INDEX IF EXISTS idx_client_sessions_expiry;
DROP INDEX IF EXISTS idx_client_sessions_user;
DROP TABLE IF EXISTS client_sessions;
DROP INDEX IF EXISTS idx_client_grants_expiry;
DROP INDEX IF EXISTS idx_client_grants_user;
DROP TABLE IF EXISTS client_grants;
ALTER TABLE users DROP COLUMN session_epoch;
