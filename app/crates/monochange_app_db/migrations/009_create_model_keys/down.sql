DROP TRIGGER IF EXISTS trg_repositories_clear_model_link_on_transfer;
DROP INDEX IF EXISTS idx_repository_model_links_key;
DROP TABLE IF EXISTS repository_model_links;
DROP INDEX IF EXISTS idx_model_keys_user;
DROP INDEX IF EXISTS idx_model_keys_organization_unique;
DROP TABLE IF EXISTS model_keys;
