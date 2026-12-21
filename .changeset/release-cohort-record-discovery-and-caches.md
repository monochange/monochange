---
monochange: minor
---

# Make release-record discovery, previous-release versioning, and local caches cohort-aware

Prepares the CLI orchestration layer for release cohorts with no behavior change for existing workspaces:

- **Multi-record commit discovery:** Reads every `.monochange/releases/<id>/release.json` file in a release commit and selects the record matching a `CohortSelector` via `discover_release_record_for_cohort` (returning `CohortReleaseRecordDiscovery` with `cohort` and `handoff_changesets` preserved) while keeping `discover_release_record` source-compatible for existing callers. Coalesced sync commits whose matching records all carry distinct non-empty `synced_from_commit` SHAs resolve deterministically to the first git path in cohort scope (preserving prior legacy behavior); conflicting non-sync or duplicate-sync records still fail with an error naming all matching paths.
- **Per-cohort previous release lookup:** Threads `CohortSelector` through `discover_release_record_at_commit`, `collect_unsynced_published_releases_for_cohort`, `latest_unsynced_release_versioning`, and `previous_release_versioning`.
- **Cohort-keyed local caches:** Routes `release-manifest.json`, `prepared-release-cache.json`, `release-index.jsonl`, and `sync-release-report.json` under `.monochange/local/` through `monochange_core::cohort::local_cache_path` / `local_cache_relative_path`. All existing callers pass `CohortSelector::Default`, keeping every path identical to before.
- **Backwards-compatible durable `release.json` output:** Existing workspaces without `[cohort.*]` continue emitting `schema_version: "0.12"` across normal, cut, validated, and synced durable `release.json` files so older `v0.12` readers remain compatible. Payloads carrying `cohort` or `handoff_changesets` always emit `schema_version: "0.13"` and require `0.13`-capable readers when opting into cohorts.
