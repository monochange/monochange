---
monochange: patch
---

# Select named and default cohort records for coalesced release sync

`execute_sync_release` previously scanned only `default`-cohort tags and resolved explicit `--from` references against `CohortSelector::Default` using unscoped `ReleasePaths::from_record`, which skipped named-cohort releases and could collide on durable record paths when named and default cohorts shared the same version.

- **All-cohort automatic selection:** `execute_sync_release` now collects unsynced published releases across named and `default` cohorts via `collect_unsynced_published_releases_all_cohorts`, deduplicating tag aliases per release commit, preserving chronological `(created_at, tag_name, commit)` ordering, and failing closed before any writes on ambiguous or invalid tagged records.
- **Exact-commit any-cohort `--from` resolution:** explicit `--from` references now resolve through `discover_release_record_at_commit_any_cohort` while preserving existing ancestor-distance and missing-record diagnostics, rejecting sync-only and ambiguous commits before mutation, skipping already-synced or already-merged commits on repeat sync, and supporting untagged named-cohort release commits.
- **Shared cohort-scoped record paths:** both automatic discovery and explicit `--from` share the same record conversion using `ReleasePaths::from_record_for_cohort`, keeping durable synced release records distinct even when named and default releases share the same semantic version and target identifiers while preserving legacy compatibility in unconfigured repositories.
