---
monochange_github: minor
---

# Read an explicitly numbered cohort cut pull request

`find_active_cohort_cut_pull_request_by_number` reads one open frozen release cut by pull request number, using the cohort's effective settings to validate its cut metadata and branches:

```rust
use monochange_core::cohort::CohortSelector;
use monochange_github::find_active_cohort_cut_pull_request_by_number;

let candidates = vec![(CohortSelector::named("backend")?, backend_source)];
let cut = find_active_cohort_cut_pull_request_by_number(&source, 42, &candidates).await?;
```

The lookup sends one `GET /repos/{owner}/{repo}/pulls/{number}` request, apart from retries, and never writes. It checks the returned number, requires an open pull request from the configured repository, and runs the existing strict cut validation against each candidate whose effective `strategy = "cut"`. Rolling cohorts are ignored. Every candidate must use the same provider and repository as `source`.

It returns an error instead of falling back when the pull request is missing, closed, from a fork, reports another number, has invalid or conflicting metadata, matches no configured cut, or matches more than one candidate. Errors do not include the pull request body. `find_active_cohort_cut_pull_request` and the paginated single-cohort lookup are unchanged.
