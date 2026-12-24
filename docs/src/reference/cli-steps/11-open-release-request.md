# `OpenReleaseRequest`

## What it does

`OpenReleaseRequest` turns a prepared release into a hosted release request, such as a release pull request.

It uses the prepared release state to build branch names, commit descriptions, and request bodies that correspond to the exact release content monochange prepared.

## Why use it

Use `OpenReleaseRequest` when you want a reviewable, provider-hosted release flow before publication.

This is a strong fit when your release process includes:

- opening or updating a release PR for human review
- staging release artifacts on a branch before merge
- reusing monochange's structured release data in the request body

## Inputs

- `format`: `text` or `json`

## Step-level `when` condition

All CLI steps support an optional `when = "..."` condition.

If the expression resolves to false at runtime, monochange skips the step and continues with the next step.

```toml
when = "{{ inputs.enabled }}"
```

## Step-level `always_run` flag

All CLI steps support an optional `always_run = true` flag.

When set, the step executes even if a previous step in the same command has failed. This is useful for cleanup, notification, or dry-run preview steps that must run regardless of earlier outcomes.

```toml
always_run = true
```

## Prerequisites

- a previous `PrepareRelease` step in the same command
- `[source]` configuration

## Side effects and outputs

- in dry-run mode, previews the request payload
- in normal mode, performs git and provider operations needed to open or update the request
- contributes release-request data to the command result

## JSON output

With `--format json`, `release_request` has the request that monochange sent. When the provider returned the pull request, it also has the pull request's `number` and `url`:

```json
{
	"release_request": {
		"repository": "acme/widgets",
		"head_branch": "monochange/release/release-pr",
		"base_branch": "main",
		"title": "chore(release): prepare release",
		"number": 7,
		"url": "https://github.com/acme/widgets/pull/7"
	}
}
```

The example leaves out the other fields of the request. To use the pull request in a later step of a workflow:

```bash
monochange run release-pr --format json --jq '.release_request.url // empty'
```

- **Created, updated, and unchanged pull requests** all have both keys, for rolling release requests and frozen cuts, and with `backend = "local"` and `backend = "hosted"`.
- **The keys are missing** in a dry run, or when the provider did not return them.
- **`release_request` is `null` or missing** when there is no release request, for example because a merged cut is not tagged yet, or because the cohort has nothing to release.

With `--banner-only`, `active_cut_pr` has the open cut that was updated. Without an open cut, the command succeeds, and `active_cut_pr` and `release_request` are both `null`. `command_logs` says why nothing was updated.

## Release request body bounding

<!-- {=cliStepOpenReleaseRequestBodyBounding} -->

The release request body is the rendered release notes for every outward release target, and every provider bounds it so a long-lived release pull request cannot grow past its own limit.

- `[source.pull_requests].body_style = "full"` (the default) inlines the notes for every target, capped at the provider limit.
- `[source.pull_requests].body_style = "summary"` renders only the prepared-release header, the outward target list, and the changelog paths, which keeps the body small when a release pull request stays open for a long time.
- `[source.pull_requests].max_body_chars` overrides the provider limit. Without it, GitHub is capped at 65536 characters, because GitHub rejects a larger body when it creates a pull request. GitLab, Gitea, and Forgejo document no comparable limit and stay unbounded unless you set one.

When the notes do not fit, entries are dropped from the end of the body, a pointer to the changelog files replaces them, and the step reports how many entries were dropped. The complete notes are always written to `changelog.md`, the per-package changelogs, the hosted release body, and every configured changelog output, so a shortened body never loses notes from anywhere a reader looks for them.

<!-- {/cliStepOpenReleaseRequestBodyBounding} -->

## GitHub Actions verified commit behavior

<!-- {=cliStepOpenReleaseRequestGitHubActionsVerifiedCommitBehavior} -->

When `OpenReleaseRequest` publishes a GitHub release pull request in normal mode, monochange first uses local git as the durable fallback path: it checks out the release branch, stages the tracked release files, creates the release commit, and pushes that branch before opening or updating the pull request.

When `[source.pull_requests].verified_commits = true` and the command is running inside GitHub Actions for the same repository as `[source]`, the GitHub provider then tries to replace that pushed fallback commit with a GitHub-verified commit:

1. It builds the GitHub API client from `GITHUB_TOKEN` or `GH_TOKEN`.
2. It reads the pushed fallback commit through the Git Database API.
3. It creates a new Git commit object with the same message, tree, and parents.
4. It accepts the replacement only when GitHub returns `verification.verified = true` for the new commit.
5. It confirms the release branch still points at the fallback commit, then moves the branch ref to the verified commit.

Verified commit replacement is opt-in and defaults to off. Any failure keeps the original pushed git commit in place. That includes missing tokens, non-GitHub Actions environments, repository mismatches, GitHub returning an unverified commit, API errors, or the release branch moving between the fallback push and the ref update. The fallback is intentional: release PR automation should keep working even when verified commit replacement is unavailable.

Dry runs never create commits, push branches, or call the provider APIs. Non-GitHub providers continue to use their normal release-request behavior.

<!-- {/cliStepOpenReleaseRequestGitHubActionsVerifiedCommitBehavior} -->

## Example

<!-- {=cliStepOpenReleaseRequestExample} -->

```toml
[cli.release-pr]
help_text = "Prepare a release and open or update a release request"

[[cli.release-pr.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.release-pr.steps]]
type = "PrepareRelease"
inputs = ["format"]

[[cli.release-pr.steps]]
type = "OpenReleaseRequest"
inputs = ["format"]
```

<!-- {/cliStepOpenReleaseRequestExample} -->

## Composition ideas

### Prepare, commit, then open a release request

```toml
[cli.release-pr-from-commit]
help_text = "Prepare a release, create the release commit, and open a release PR"

[[cli.release-pr-from-commit.steps]]
type = "PrepareRelease"

[[cli.release-pr-from-commit.steps]]
type = "CommitRelease"

[[cli.release-pr-from-commit.steps]]
type = "OpenReleaseRequest"
```

### Open a request and run an extra notification step

```toml
[cli.release-pr-notify]
help_text = "Open a release request and notify another system"

[[cli.release-pr-notify.steps]]
type = "PrepareRelease"

[[cli.release-pr-notify.steps]]
type = "OpenReleaseRequest"

[[cli.release-pr-notify.steps]]
type = "Command"
command = "echo opened release request for {{ release.version }}"
shell = true
```

## Why choose it over a custom git + provider script?

Because `OpenReleaseRequest` already knows:

- which release targets were prepared
- which files changed
- how monochange wants release requests described
- how dry-run should behave

## Common mistake

Do not assume `OpenReleaseRequest` can infer a release on its own. It is not a replacement for `PrepareRelease`.
