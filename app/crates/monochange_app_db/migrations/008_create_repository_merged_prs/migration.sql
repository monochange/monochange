CREATE TABLE IF NOT EXISTS repository_merged_prs (
	id INTEGER PRIMARY KEY AUTOINCREMENT,
	github_repo_id INTEGER NOT NULL,
	pull_request_number INTEGER NOT NULL,
	base_branch TEXT NOT NULL,
	merged_at INTEGER NOT NULL,
	UNIQUE(github_repo_id, pull_request_number)
);

CREATE INDEX IF NOT EXISTS idx_repo_merged_prs_repo_time
	ON repository_merged_prs(github_repo_id, merged_at DESC);
