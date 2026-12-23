---
monochange_github: minor
---

# Find the open frozen cut of one release cohort

`find_active_cohort_cut_pull_request` returns the open cut of a single cohort, with metadata that was checked against the pull request. Cuts of other cohorts no longer get in the way, even when they have the same version:

```rust
use monochange_core::cohort::CohortSelector;
use monochange_github::find_active_cohort_cut_pull_request;

let cohort = CohortSelector::named("backend")?;

if let Some(cut) = find_active_cohort_cut_pull_request(&source, &cohort).await? {
	println!("#{} is cut {}", cut.pull_request.number, cut.metadata.cut.cut_id);
}
```

`source` must hold the cohort's effective settings. Pass `CohortSelector::Default` for the `default` cohort, or for a workspace without `[cohort.*]`.

The lookup reads every page of open pull requests and never writes. It ignores forks, other cohorts, and rolling release pull requests. It returns an error, not `None`, when:

- the cohort has more than one open cut.
- the metadata is missing, malformed, or names another cohort.
- the metadata does not match the pull request's head and base or the configured source branch.
- the branches do not fit the cohort's `cut.branch_template`, for example because the template changed after the cut was opened.

Do not open a new cut after an error.

`{{ cohort }}` and `{{ cut_id }}` in the template are compared exactly. Cut metadata does not record the values of `{{ tag }}`, `{{ version }}`, `{{ major }}`, and `{{ minor }}`, so for those only the form and the surrounding text are checked. The lookup also does not check who created the cut, or that `cut_base_commit` is where the frozen base was created.

`find_active_cut_pull_request` is unchanged, and the monochange commands do not use the new lookup yet: `strategy = "cut"` is still rejected in workspaces with `[cohort.*]`.
