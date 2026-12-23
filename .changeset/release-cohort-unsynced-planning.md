---
monochange: patch
---

# Scope unsynced release planning and cleanup to the selected cohort

Release preparation in `prepare_cohort_release_execution` previously keyed unsynced tag discovery off `[source.pull_requests].strategy = "cut"`, read only default-cohort release records, replayed every unsynced changelog entry, and deleted every stale consumed changeset across the workspace.

- **Single-scan all-cohort unsynced discovery:** Configured cohort workspaces where any cohort (including the implicit `default` cohort) effectively uses `strategy = "cut"` now call `collect_unsynced_published_releases_all_cohorts` once per plan, so rolling cohorts also skip changesets already consumed by unsynced releases while continuing to treat `handoff_changesets` created by a release as downstream work rather than consumed notes. Unconfigured workspaces and all-rolling cohort workspaces retain their previous behavior.
- **Positive-ownership changelog carry-forward:** Cohort-configured planning carries forward only same-cohort unsynced records whose changelog entry owner still belongs to the selected cohort and whose currently configured default or named output path (including `{{ path }}`, `{{ id }}`, and `{{ version }}` templates rendered from the record's release version) matches the entry path. Sibling changelogs, moved-ownership files, and disabled or relocated outputs are skipped.
- **Safely attributed stale changeset cleanup:** Cohort-configured planning deletes an already-consumed stale changeset only when every unsynced release record that consumed it belongs to the selected cohort and the file on disk still parses cleanly with targets exclusively owned by that cohort. Sibling notes, files whose ownership moved, and unattributable files are left on disk for `sync-release`.
