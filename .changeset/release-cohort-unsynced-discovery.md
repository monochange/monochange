---
monochange: patch
---

# Discover unsynced release records across all release cohorts in one scan

Frozen cut status banners previously scanned unsynced release tags twice—once for the active cohort and once for `default`—which missed already-consumed changesets when package ownership moved between two named cohorts.

- **All-cohort direct-commit lookup:** Adds `discover_release_record_at_commit_any_cohort` in `release_record` to load the release record on a commit at distance 0 across every cohort without falling back to ancestors and without silently preferring `default` over named cohorts when a commit holds conflicting non-sync records for multiple cohorts.
- **Single-scan all-cohort unsynced discovery:** Adds `collect_unsynced_published_releases_all_cohorts` in `release_cut` over the existing bounded-concurrency tag probe path. It deduplicates tag aliases per release commit, excludes merged, on-disk-synced, and sync commits, preserves `cohort` and `handoff_changesets`, and returns records in deterministic chronological order. Existing `collect_unsynced_published_releases` (default-only) and `collect_unsynced_published_releases_for_cohort` callers keep their current semantics.
- **Cohort banner consumed-changeset filter:** Updates `pending_cohort_changesets` to filter against all unsynced published releases from one scan while continuing to treat `handoff_changesets` created by a release as downstream work rather than deleted changesets.
