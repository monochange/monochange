---
monochange: patch
---

# Scope cut cleanup and publish retries to the released cohort

`PublishRelease`, `PublishPackages`, and publish branch verification now resolve cohort-specific pull request settings and cut branch templates from the actual prepared or discovered release instead of using global `[source.pull_requests]` settings and unscoped default-cohort discovery.

- **Cohort-scoped `PublishRelease` cleanup:** `PublishRelease` derives its effective source through `cohort::effective_source` (preserving `draft` and `latest` badge policy) and preflights `resolve_cohort_cut_branches` before any provider writes whenever `[cohort.*]` is configured. Only the releasing cohort's own cut base branch is eligible for `retention = "delete"` cleanup, including per-cohort overrides and the implicit `default` cohort, and only when the published ref carries attributable exact-commit cut metadata (never from ancestor, ambiguous, synced, or mismatching records). A `strategy = "rolling"` or `retention = "keep"` override under global cut never deletes a branch.
- **Fail-safe preflight checks:** unknown or invalid configured cohort identities, mismatched refs, and invalid cut branch templates fail before any provider release creation or branch deletion runs.
- **Consistent deleted-cut retry verification:** `PublishRelease` and `PublishPackages` share cohort-aware `verify_release_ref_for_publish`, requiring a single exact-commit non-sync release record for a configured cohort whose effective strategy is `cut` with `retention = "delete"`, a matching published tag, valid `cut_base_commit` ancestry, and an allowed cut branch pattern, with no fallback to sibling or `default` records.
- **Unchanged legacy and guard behavior:** workspaces without `[cohort.*]` retain unscoped cut branch behavior, existing publish branch and checkout safety checks remain enforced, and the interim guard rejecting `strategy = "cut"` with `[cohort.*]` stays in place.
