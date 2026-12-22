---
"@monochange/skill": patch
monochange: minor
monochange_graph: minor
---

# Hand dependency bumps to the cohort that owns the dependent package

Releasing a cohort now applies the `cross_cohort_bumps` policy of each cohort that depends on it. Previously, any dependency bump that crossed cohorts failed planning. Workspaces without `[cohort.*]` are unaffected.

- **`"handoff"` (default, and always used by the `default` cohort):** The release adds one `.changeset/handoff-<hash>.md` file per released package and dependent cohort, with a `patch` bump and `caused_by`. It also updates each dependency constraint that excludes the new version, and leaves every other constraint as it is. The dependent package is not released, and its pending changesets are not consumed.
- **`"ignore"`:** Nothing is written for the dependent cohort. A warning names each of its constraints that excludes the new version.
- **`"error"`:** Planning fails before any file is written, and the error names every blocked dependency and how to resolve it.

Release records and `prepare-release --format json` list generated files under `handoff_changesets`. The key is omitted when there are none. Prereleases are never handed off.

Cohorts may depend on each other in a cycle. Generated changesets list the releases that led to them in `caused_by`, so a bump is never handed back to a package that caused it, while new changes still reach every dependent cohort.

Tags, URLs, other constraints that are not version ranges, and Go requirements on another major version are not rewritten. A warning names them.

A cohort release also leaves `[workspace.package].version` alone when packages in another cohort inherit it.

To keep planning failures for a cohort that must not depend on unreleased changes, set the policy explicitly:

```toml
[cohort.sdk]
members = ["sdk"]
cross_cohort_bumps = "error"
```

In `monochange_graph`, the new `build_release_plan_with_cohort_handoffs` takes the policy of each cohort and returns a `CohortReleasePlan` with the `plan` and its `handoffs`. `build_release_plan_for_cohort` still fails when a bump would cross cohorts:

```rust
let planned = build_release_plan_with_cohort_handoffs(
	workspace_root,
	&packages,
	&dependency_edges,
	&version_groups,
	&change_signals,
	&compatibility_evidence,
	BumpSeverity::Patch,
	&bump_propagations,
	false,
	&cohort_scope,
	&cross_cohort_bumps,
)?;
```
