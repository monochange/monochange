---
"@monochange/skill": patch
monochange: minor
monochange_app: patch
---

# Leave a cohort's release pull request alone while it is current

`CommitRelease` and `OpenReleaseRequest` no longer rewrite a rolling cohort's GitHub pull request when publishing it again would not change it. A push to `main` that does not affect the cohort now leaves its release branch and running checks alone.

Before the first write, the command compares the release request it would publish with the open pull request, through `find_current_cohort_pull_request`. If they match, there is no release commit, push, or request to the hosted app:

```text
acme/cohorts #7 (skipped) via github: cohort `backend` is already current
```

JSON output then has `current_release_request`, next to the usual `release_request`, and `release_commit` is `null`:

```json
{ "current_release_request": { "cohort": "backend", "number": 7 } }
```

The check needs no configuration. It runs when all of these hold, for the local and the hosted backend:

- the workspace has `[cohort.*]`, the provider is GitHub, and the strategy is `rolling`.
- the workflow ends with `PrepareRelease`, an optional `CommitRelease`, and `OpenReleaseRequest`. With a `Command` or any other step between or after them, the pull request is always updated. Steps before `PrepareRelease` are fine.
- the release was prepared by the same command, not loaded from another command's artifact.
- the only changed files in the workspace are the release's own. This keeps `stage_all = true` working when other files changed.
- the checked-out commit is the tip of the base branch on GitHub.

Everything else publishes as before, including a pull request without a fingerprint and any state that GitHub does not confirm. If the lookup fails, for example because `GITHUB_TOKEN` is missing with the hosted backend, the command prints a warning and publishes.

To update a pull request that is already current, add a `refresh` input to the command's existing `inputs`, and run the workflow with `--refresh`. The steps do not need to forward it:

```toml
[cli.release-pr]
inputs = [
	# keep the command's other inputs
	{ name = "refresh", type = "boolean", default = false },
]
```

A dry run does not look for the pull request, and a cohort with nothing to release still closes it.

- `PrepareRelease` still writes locally before the check: versions, changelogs, and deleted changesets stay uncommitted in the checkout. Running the same command again reuses that prepared release as long as the commit, configuration, and files stay the same. Once any of them changes, `PrepareRelease` stops with an error if one of the cohort's committed changesets is deleted in the checkout, because releasing without it could close or overwrite the pull request. Use a fresh checkout for each run, as CI jobs do, or restore every file the earlier run changed, not only the changesets. To drop a changeset from the release, commit its deletion. Dry runs and other cohorts are not stopped.
- File contents in the pull request are not compared, so a release commit that was amended by hand but kept its message is left as it is. Use `--refresh` to replace it.

The release cohorts section of the configuration guide describes these conditions.
