---
monochange: patch
monochange_github: patch
---

#### Accelerate GitHub release-cut lookups, tag creation, and branch ancestry checks

- **Single-query GitHub green-commit lookup**: Replace the sequential 41-request REST loop in `monochange_github::lookup_latest_green_commit` with a single GraphQL `statusCheckRollup` query and cache `gh auth token` per `PATH`.
- **Batched git tag and branch operations**: Batch tag resolution via `git for-each-ref`, batch tag creation and floating-tag moves via `git update-ref --stdin`, replace per-branch ancestry checks with `git for-each-ref --contains`, and avoid redundant release-record discovery during `tag-release`.
- **Parallelized release-cut & sync orchestration**: Parallelize independent git/GitHub checks in `prepare-release`, `sync-release`, and sticky banner updates, skip no-op banner `PATCH` requests, and filter `affected-packages --verify` semantic analysis to requested packages.
