---
monochange: patch
---

# Select named and default cohort records for coalesced sync when cohorts are configured

When `[cohort.*]` tables are configured in `monochange.toml`, `execute_sync_release` now selects unsynced published releases across both named and `default` cohorts instead of scanning only `default`-cohort records.

- **Opt-in all-cohort selection:** configured cohort workspaces use `collect_unsynced_published_releases_all_cohorts`, exact-commit any-cohort `--from` resolution (`discover_release_record_at_commit_any_cohort`), cohort-scoped record paths (`ReleasePaths::from_record_for_cohort`) even when cohorts share a semantic version, already-synced/merged `--from` skipping, and fail-closed rejection of malformed, ambiguous, ancestor, and sync-only inputs before any writes.
- **Unchanged legacy behavior:** workspaces without `[cohort.*]` keep default-only lenient tag collection, default-only `--from` discovery, and prior explicit `--from` reapplication semantics.
