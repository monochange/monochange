---
monochange: patch
---

# Preserve the selected cohort when preparing from a historical cut commit

Preparing a release from a historical cut base commit now keeps the selected cohort and loads workspace configuration and cohort ownership from that snapshot instead of falling back to the `default` cohort.

Both dry-run temporary worktrees and detached real checkouts load the snapshot through `load_workspace_configuration_with_cohorts` and plan through `prepare_release_execution_with_loaded_for_cohort`:

- Historical cohort ownership is respected, including packages moved between cohorts or out of the implicit `default` cohort after the cut base commit.
- Planning fails closed when a requested named cohort is absent from the snapshot or when a cohort-enabled workspace cuts from a commit without `monochange.toml`.
- Legacy workspaces without `[cohort.*]` keep the no-cohort configuration fallback, and snapshot configs that omit `source.api_url` continue inheriting the caller's fallback API URL.
- Dry-run path normalization now rebases `handoff_changesets` alongside other execution paths so temporary worktree paths do not leak out of dry-run output, and dirty-worktree rejection still runs before detached checkout writes.

This is an internal step toward cohort-aware frozen cuts: `strategy = "cut"` remains guarded in workspaces with `[cohort.*]`, and no configuration changes or migrations are required.
