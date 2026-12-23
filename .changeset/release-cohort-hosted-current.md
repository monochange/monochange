---
monochange: patch
monochange_github: minor
---

# Recognize a current cohort pull request that the hosted app published

With `backend = "hosted"`, `CommitRelease` and `OpenReleaseRequest` now leave a rolling cohort's unchanged GitHub pull request alone. Before, every run made a new commit and updated the pull request, which restarted its checks. The monochange app ends each pull request body with a signature line, and the comparison treated that line as an edit:

```text
<!-- monochange-release-pr:v1:<64 lowercase hex characters> -->
```

The comparison now accepts exactly one such line at the end of the body when the hosted backend opens the release request, whether you select it with `backend` or `MONOCHANGE_RELEASE_BACKEND`. The `commit_backend` of `CommitRelease` does not matter. Any other difference in the body still updates the pull request, and so does `--refresh`. The local backend still requires an identical body. No configuration change is needed.

In `monochange_github`, call `find_current_hosted_cohort_pull_request` for requests that the app publishes. It takes the same arguments as `find_current_cohort_pull_request`, which still requires an identical body:

```rust
let current =
	find_current_hosted_cohort_pull_request(&source, &request, &cohort, Some(&base_sha)).await?;
```

The signature line is only checked for its format, because only the app can verify it. A returned pull request number is not proof that the app opened the pull request. The app still verifies the signature before it updates one.
