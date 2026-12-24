# Release pull request workflow

A release PR command is configured via `[cli.<name>]`. `OpenReleaseRequest` reads `[source]` and `[source.pull_requests]`:

```toml
[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.pull_requests]
base = "main"
title = "chore(release): prepare release"
labels = ["release", "automated"]

[cli.release]
help_text = "Prepare a release pull request"

[[cli.release.inputs]]
name = "format"
type = "choice"
choices = ["markdown", "json"]
default = "markdown"

[[cli.release.steps]]
name = "plan release"
type = "PrepareRelease"
inputs = ["format"]

[[cli.release.steps]]
name = "refresh lockfile"
type = "Command"
command = "pnpm install --lockfile-only"
# `when` skips the step when there is nothing to release, avoiding empty commits.
when = "{{ number_of_changesets > 0 }}"

[[cli.release.steps]]
name = "create release commit"
type = "CommitRelease"
inputs = { stage_all = true }
when = "{{ number_of_changesets > 0 }}"

[[cli.release.steps]]
name = "open release request"
type = "OpenReleaseRequest"
inputs = ["format"]
when = "{{ number_of_changesets > 0 }}"
```

Preview safely before mutating branches:

```bash
monochange run release --dry-run --diff
```

## Verified bot commits via the hosted GitHub App

To run the same workflow on GitHub Actions so the release PR gets verified bot commits and triggers CI checks without a personal access token, grant `id-token: write` and `contents: write` on the job and set `MONOCHANGE_RELEASE_BACKEND=hosted` (or use `monochange/actions@v0` with `name: hosted-release`).

## High-velocity repositories: frozen cuts

If PRs merge faster than CI completes on your rolling release PR, add `strategy = "cut"` under `[source.pull_requests]` and wire `monochange step open-sync-request --from HEAD` after publishing. See [skills/release-workflows.md](../skills/release-workflows.md) for the complete frozen-cut lifecycle.

## Separate release pull requests: cohorts

To release a backend, a frontend, and SDKs independently, add `[cohort.<id>]` tables and run the same command once per cohort, each time in a clean checkout of the base branch:

```bash
monochange run release --cohort backend
```

Remove the `when` condition from the `OpenReleaseRequest` step first. With cohorts, that step closes the pull request of a cohort that has nothing left to release. See [the setup steps](../skills/release-workflows.md#separate-release-pull-requests-cohorts).
