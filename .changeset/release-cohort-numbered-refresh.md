---
monochange: minor
monochange_core: minor
---

# Route --refresh --pull-request to explicitly numbered cut lookups

`PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest` (including standard multi-step release commands) now accept `--pull-request <number>` alongside `--refresh` to refresh one explicitly numbered open GitHub frozen release cut.

```bash
monochange run release --refresh --pull-request 42
monochange step prepare-release --refresh --pull-request 42 --dry-run --format json
```

- **Owner inference before cohort selection:** when `--refresh --pull-request <number>` is passed without `--cohort`, monochange resolves the pull request through `monochange_github::find_active_cohort_cut_pull_request_by_number` against every concrete cohort's effective `[source]` settings and infers the owning cohort (`default` or a named cohort) before applying the required `--cohort` check.
- **Strict validation and fail-closed verification:** `--pull-request` requires a positive integer and `--refresh`, rejects `--banner-only`, `--cohort all`, rolling targets, non-GitHub providers, and contradictory `--cohort` overrides, and verifies uniqueness and matching pull-request identity against the paginated single-cohort active cut lookup. Lookup, staleness, and cached/prepared owner mismatch errors always fail closed, even in `--dry-run`.
- **Scoped reuse and live write-time rechecks:** later steps in the same command reuse the verified cohort scope without repeating numbered discovery; before real writes (`CommitRelease` and `OpenReleaseRequest` outside `--dry-run`), monochange rechecks the owner's unique open pull request against the cached number, branches, metadata, and head SHA (allowing head SHA updates written by `CommitRelease`), failing closed if the target changed, and `OpenReleaseRequest` only supersedes the targeted active pull request when the refreshed cut moves to a new head branch.
- **Unnumbered flows unchanged:** unnumbered refreshes, sticky banner updates, legacy unconfigured cut workflows, and the interim guard on cohorts with `strategy = "cut"` remain intact.
