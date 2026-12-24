---
monochange_app: breaking
---

# Name the release cohort when opening a release-cut setup pull request

`open_release_cut_setup_pr` in `monochange_app::server_fns::installation` and `open_release_cut_setup_pull_request` in `monochange_app_api::release_cut_setup` take the release cohort to switch as a new last argument.

**Migration:** pass `None` for a repository without release cohorts. The result is the same as before.

```rust
// Before
open_release_cut_setup_pr(&state, user_id, "acme/web").await?;

// After
open_release_cut_setup_pr(&state, user_id, "acme/web", None).await?;
open_release_cut_setup_pr(&state, user_id, "acme/tracks", Some("backend")).await?;
```

For a repository with `[cohort.*]` tables:

- `None` and unknown cohorts are refused before anything is written, and the error lists the cohorts. An id that breaks the cohort id rules is refused before any request to GitHub.
- A named cohort sets `strategy = "cut"` in `[cohort.<id>.pull_requests]`, and no other cohort changes its strategy.
- `default` sets it in `[source.pull_requests]`, and pins every cohort that inherited the strategy to `strategy = "rolling"`.
- The setup branch is `monochange/enable-release-cuts-<cohort>`, and no workflow file is committed.
