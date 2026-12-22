---
"@monochange/skill": patch
monochange: minor
monochange_config: minor
monochange_core: minor
---

# Keep a separate prerelease state file for every named release cohort

Cohorts can now run independent prerelease series. `PrepareRelease --cohort backend` reads, writes, and deletes only `.monochange/prerelease-state/backend.json`, so its counter, stable baseline, and reported changesets no longer depend on what other cohorts released. The `default` cohort and workspaces without `[cohort.*]` keep `.monochange/prerelease-state.json` and their current behavior.

- **Graduation:** when a cohort's last prerelease member becomes stable, its state file is deleted and listed in `changed_files`, so `CommitRelease` commits the deletion. In workspaces with `[cohort.*]` this includes the `default` cohort's `.monochange/prerelease-state.json`. Other cohorts' files stay untouched.
- **Workspace-wide prerelease mode:** a cohort whose members all set `prerelease = false` is treated as stable and leaves no empty state file.
- **Stable consumers:** a stable package that depends on another cohort's prerelease keeps its existing dependency constraint when it releases. Previously its release rewrote the constraint to the prerelease version. The graduated version still arrives through a handoff changeset.
- **Prepared release cache:** a cohort's cached plan is invalidated by its own state file, not by another cohort's.

**Action needed if you add `[cohort.*]` while a prerelease series is open:** move the affected entries first. Planning stops instead of restarting the series, and `monochange step validate` lists every misplaced entry:

```text
prerelease state is recorded in the wrong file, so planning would restart a prerelease series:
- `.monochange/prerelease-state.json` records package `api`, which belongs to cohort `backend`; move it to `.monochange/prerelease-state/backend.json`
```

Copy the shared file to each cohort's path, keep only that cohort's `packages`, `groups`, and `settled_changeset_targets` in each file, and leave the versions unchanged. The same check covers renamed and removed cohorts. A malformed state file, or one with an unsupported `schema_version`, stops planning for every cohort.

Library callers can use `prerelease_state_path`, `prerelease_state_relative_path`, `PRERELEASE_STATE_PATH`, `COHORT_PRERELEASE_STATE_DIR`, and `PRERELEASE_STATE_SCHEMA_VERSION` from `monochange_core::cohort`, and `monochange_config::validate_prerelease_state_ownership`:

```rust
use monochange_core::cohort::{CohortSelector, prerelease_state_path};

let backend = CohortSelector::named("backend")?;
let path = prerelease_state_path(root, &backend);
```
