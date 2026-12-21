---
monochange_core: minor
monochange_schema: major
---

# Add release cohort domain types, additive `CohortReleaseRecord`, and schema v0.13

Adds the `monochange_core::cohort` module as backwards-compatible groundwork for release cohorts while keeping `monochange_core::ReleaseRecord` and `monochange_core::ReleaseRecordDiscovery` source-compatible for existing callers:

- **Constants and validation:** `DEFAULT_COHORT_ID`, `RESERVED_COHORT_IDS`, `LOCAL_ARTIFACTS_DIR`, `CohortId`, `CohortIdError`, `is_reserved_cohort_id`, and `validate_cohort_id` (`^[a-z0-9]+(?:[-_][a-z0-9]+)*$`, rejecting `default`, `release`, and `all`).
- **Domain and selector types:** `CohortDefinition`, `CohortPullRequestOverrides`, `CohortCutPullRequestOverrides`, `CrossCohortBumps` (`handoff`, `ignore`, `error`), `CohortSelector` (carrying a validated `CohortId`), `local_cache_relative_path`, and `local_cache_path`.
- **Additive cohort release-record wire wrapper:** `CohortReleaseRecord` (flattening unchanged `ReleaseRecord` with optional `cohort: Option<String>` and `handoff_changesets: Vec<String>`), `CohortReleaseRecordDiscovery`, `parse_cohort_release_record_json`, `render_cohort_release_record_block`, and `parse_cohort_release_record_block`.

Advances the `monochange_schema` durable contract from `0.12` to `0.13` with a no-op `0.12` to `0.13` release-record migration edge so published `v0.12` schema assets remain frozen while `v0.13` accepts the optional `cohort` and `handoff_changesets` fields. Because `monochange_schema` is pre-1.0 (`0.x`), advancing the `major.minor` wire contract from `0.12` to `0.13` requires a `major` changeset bump (`0.12.0` -> `0.13.0`; a `minor` bump on `0.x` only advances the patch version).

**Compatibility and opt-in reader guidance:** Repositories without `[cohort.*]` keep writing `v0.12`-compatible durable `release.json` files (including cut and synced records) so existing `v0.12` readers keep working without interruption. Workspaces opting into `cohort` or `handoff_changesets` wire metadata emit `v0.13` records and require upgrading release-record readers (such as CI publish and tag jobs) to a `0.13`-capable `monochange` release.

```rust
use monochange_core::cohort::CohortReleaseRecord;
use monochange_core::cohort::CohortSelector;

let selector = CohortSelector::named("backend")?;
let record = CohortReleaseRecord {
	record: existing_release_record,
	cohort: Some(selector.id().to_string()),
	handoff_changesets: Vec::new(),
};
```
