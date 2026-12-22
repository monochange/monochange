---
"@monochange/skill": patch
monochange: minor
monochange_graph: minor
---

# Hand dependency bumps to the cohort that owns the dependent package

Releasing a cohort now applies the `cross_cohort_bumps` policy of each cohort that depends on it. Previously, any dependency bump that crossed cohorts failed planning. Workspaces without `[cohort.*]` are unaffected.

- **`"handoff"` (default, and always used by the `default` cohort):** The release adds one `.changeset/handoff-<hash>.md` file per released package and dependent cohort, with a `patch` bump and `caused_by`. It also updates dependency constraints that exclude the new version. The dependent package is not released, and its pending changesets are not consumed.
- **`"ignore"`:** Nothing is written for the dependent cohort. A warning names each of its constraints that excludes the new version.
- **`"error"`:** Planning fails before any file is written, and the error names every blocked dependency and how to resolve it.

Release records and `prepare-release --format json` list generated files under `handoff_changesets`. The key is omitted when there are none. Prereleases are never handed off.

A cohort release also leaves `[workspace.package].version` alone when packages in another cohort inherit it.

To keep planning failures for a cohort that must not depend on unreleased changes, set the policy explicitly:

```toml
[cohort.sdk]
members = ["sdk"]
cross_cohort_bumps = "error"
```

In `monochange_graph`, `CohortPropagationScope` gains the `cross_cohort_bumps` field, and `build_release_plan_for_cohort` returns a `CohortReleasePlan` with the `plan` and its `handoffs`. Both were added after 0.27.0, so no released API changes. `build_release_plan` is unchanged.
