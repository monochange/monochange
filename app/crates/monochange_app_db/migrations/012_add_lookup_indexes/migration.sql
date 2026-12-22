CREATE INDEX IF NOT EXISTS idx_organizations_provider_login ON organizations(provider, github_login COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_repositories_full_name ON repositories(github_full_name);
CREATE INDEX IF NOT EXISTS idx_repository_model_links_installation ON repository_model_links(installation_id);
CREATE INDEX IF NOT EXISTS idx_release_jobs_schedule ON release_jobs(schedule_id);
CREATE INDEX IF NOT EXISTS idx_release_schedules_repository ON release_schedules(repository_id);
