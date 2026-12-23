---
monochange: patch
---

# Route cohort frozen-cut commits through validated cohort cut branches

`commit_release_for_cohort` and `hosted_commit_release_for_cohort` now run a shared preflight for workspaces with `[cohort.*]` declarations (covering both named cohorts and the implicit `default` cohort) instead of calling unscoped `resolve_cut_branches`.

- **Consistent cohort cut branches across backends:** both local and hosted `CommitRelease` paths resolve cut branches with `monochange_hosting::cut::resolve_cohort_cut_branches` against the cohort's effective source configuration, manifest, and selector—matching `build_cohort_source_change_request`, keeping same-version sibling cohorts isolated, and honoring per-cohort overrides (`branch_prefix`, `base`, and `cut.branch_template`).
- **Prepared frozen base and checkout alignment before side effects:** configured cohort cuts require a valid prepared `cut_base_commit` and verify real-checkout alignment with `verify_cut_workspace_alignment` before any release record writes, deduplication, staging, branch updates, tree uploads, or hosted/provider network requests. Dry-run commits with a legitimate historical base preserve the original `HEAD`.
- **Legacy and rolling behavior preserved:** workspaces without `[cohort.*]` keep legacy unscoped cut branch resolution and `HEAD` base fallback, rolling cohorts remain unchanged, and the interim cohort-cut guard stays in place until the remaining cut paths land.
