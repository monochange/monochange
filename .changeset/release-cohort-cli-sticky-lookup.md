---
monochange: patch
---

# Route sticky cut lookups through cohort-scoped discovery in CLI release steps

`PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest` (including `--banner-only`) now route active frozen cut lookups through `monochange_github::find_active_cohort_cut_pull_request` whenever `[cohort.*]` is declared, including for the implicit `default` cohort.

- **Per-cohort effective settings:** sticky decisions and status banner updates read `strategy`, `cut.trigger`, `cut.source_commit`, `cut.status_banner`, `cut.refresh_command`, and `cut.branch_template` from `cohort::effective_source`, so a sibling cohort's open cut never suppresses a rolling cohort or gets patched by `--banner-only`.
- **Fail closed on invalid cut metadata:** malformed, mismatched, or duplicate cohort cut metadata returned by scoped lookup surfaces its diagnostic error directly (including in dry-run) instead of falling back to unscoped lookup.
- **No cross-cohort sticky state bleed:** `CutExecutionContext` scopes cached active-cut lookup and sticky banner state to the selected cohort, clearing stale sticky state when a subsequent step selects another cohort.
- **Legacy workspaces unchanged:** repositories without `[cohort.*]` keep the existing unscoped lookup and dry-run fallback behavior.

This prepares cohort-aware frozen cuts without lifting the interim guard yet: `strategy = "cut"` remains rejected when `[cohort.*]` is configured until the remaining cut pieces land.
