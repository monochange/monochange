---
monochange_github: minor
---

# Check whether a cohort's release pull request can stay as it is

`find_current_cohort_pull_request` asks GitHub whether publishing a rolling cohort's release request would change anything. It returns the number of the open pull request to leave alone, or `None` when the request has to be published as usual:

```rust
let current = find_current_cohort_pull_request(&source, &request, &cohort, Some(&base_sha)).await?;

if let Some(number) = current {
	println!("release pull request #{number} is up to date");
} else {
	publish_release_pull_request(&source, root, &request, &paths, false, false).await?;
}
```

`request` must be rendered from the current base branch and carry the cohort's fingerprint. A pull request qualifies only when all of these hold:

- it is the only open pull request between the two branches, is not a draft, and comes from the same repository.
- its title and body equal the request's, it has the requested labels, and auto-merge is on exactly when requested.
- its head is a single commit with the requested message.
- GitHub reports it as mergeable, with the merge state `CLEAN`, `UNSTABLE`, or `BLOCKED`. A pull request that is waiting for a required check or review is `BLOCKED`, so its checks can finish while the base branch moves.
- no branch protection rule or ruleset requires it to be up to date with the base branch.
- the base branch is still at `base_sha`, if you pass one.

Anything else, including missing data, returns `None`. That covers these cases too:

- GitHub has not computed the merge state yet, which is common right after a push to the base branch.
- the base branch has a branch protection rule whose details the token cannot read.
- the base branch has more than 100 ruleset rules.

An `Err` means that GitHub could not be asked, not that the pull request is up to date.

The files in the head commit are not compared, so a commit that was amended by hand but kept its message is not detected.

The lookup sends one GraphQL query and never writes. `publish_release_pull_request` and `OpenReleaseRequest` behave as before.
