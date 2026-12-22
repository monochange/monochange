CREATE TRIGGER IF NOT EXISTS trg_installations_clear_model_link_on_owner_change
	AFTER UPDATE OF github_account_id, organization_id, user_id ON installations
	WHEN (OLD.github_account_id IS NOT NULL AND NEW.github_account_id IS NOT OLD.github_account_id)
	OR (OLD.organization_id IS NOT NULL AND NEW.organization_id IS NOT OLD.organization_id)
	OR (NEW.user_id <> OLD.user_id)
	BEGIN
		DELETE FROM repository_model_links WHERE installation_id = NEW.id;
	END;
