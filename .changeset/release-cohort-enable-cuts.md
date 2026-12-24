---
"@monochange/skill": patch
monochange: feat
monochange_config: fix
---

# Use frozen release cuts in individual cohorts

A release cohort can now use `strategy = "cut"`. A busy part of the repository freezes its releases on `release/<cohort>/<cut_id>`, while the other cohorts keep a rolling release pull request:

```toml
[cohort.backend]
members = ["api", "worker"]

[cohort.backend.pull_requests]
strategy = "cut"

[cohort.frontend]
members = ["web"]

[source.releases]
branches = ["main", "release/*"]
```

Each cohort has at most one open cut. You can cut a cohort again before the previous cut is synced to `main`: the new release continues from the published version and leaves out the changesets that are already released.

- **Several cutting cohorts:** a custom `[source.pull_requests.cut].branch_template` must include `{{ cohort }}`. Without a custom template, nothing needs to change.
- **Moving a cohort from rolling to cut:** merge or close its release pull request and delete its `<branch_prefix>/<cohort>` branch first. Git cannot store that branch next to `<branch_prefix>/<cohort>/<cut_id>`.
- **Workspaces without `[cohort.*]`** are not affected.

`monochange_config` no longer exports `cohort_interim_guard_errors` and `validate_cohort_interim_guards`, which rejected this setup. This is not a breaking change: both were added after `v0.27.0` and were never part of a release.
