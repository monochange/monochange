# Release cohorts: separate release pull requests

By default, monochange collects every pending changeset into one release pull request. Merging it releases everything. With release cohorts, the backend, the frontend, and the SDKs in one repository each get their own release pull request, and merging one releases only that part.

This guide takes a repository with one release pull request to one per part. The commands and output come from the [`release-cohorts` example](https://github.com/monochange/monochange/tree/main/examples/release-cohorts), which has these packages:

| Package              | Path                                 | Released as     |
| -------------------- | ------------------------------------ | --------------- |
| `api`, `api-types`   | `services/api`, `crates/api-types`   | group `backend` |
| `web`                | `apps/web`                           | on its own      |
| `sdk-js`, `sdk-rust` | `packages/sdk-js`, `crates/sdk-rust` | group `sdk`     |

`sdk-rust` depends on `api-types`.

## When to use cohorts

Use cohorts when parts of the repository should ship at different times. For example, the frontend ships several times a day, while the SDK waits for a reviewed release.

Keep one release pull request when:

- **The packages always ship together.** A [group](./05-version-groups.md) already gives them one version.
- **You only want separate versions or changelogs.** Packages have those without cohorts.
- **Most changes touch several parts.** Each part would need its own changeset and its own merge, in the right order.
- **Your only problem is that the release pull request goes stale before CI finishes.** [Frozen release cuts](./16-frozen-release-cuts.md) solve that without splitting the release.

## The smallest setup

Check your version first. monochange 0.27.0 and earlier do not know cohorts, and stop with `` unknown field `cohort` ``.

Add one table per part to a `monochange.toml` that already opens a release pull request:

```toml
[cohort.backend]
members = ["backend"] # a group id covers all its packages

[cohort.frontend]
members = ["web"]

[cohort.sdk]
members = ["sdk"]
```

Everything else is inherited from `[source.pull_requests]`. Branches, titles, and labels are made distinct for you: the backend's pull request comes from `monochange/release/backend`, is called `chore(release): prepare release (backend)`, and has the label `release:backend`.

Packages and groups that you do not list stay together in the built-in `default` cohort, which keeps its own release pull request. So you can start with one table and leave the rest as it is.

The [configuration reference](./04-configuration.md#release-cohorts) lists every key, its default, and what a cohort inherits.

## Check the setup

Run these three commands after your last edit. They change no release files.

```bash
monochange step validate
```

```text
✔ Workspace validation passed
```

Then look at who owns what:

```bash
monochange cohorts list
```

```text
Cohorts (3)
  Cohort    Members  Pending  Strategy  Cross-cohort  Latest  Release branch
  backend   backend  1        rolling   handoff       no      monochange/release/backend
  frontend  web      1        rolling   handoff       no      monochange/release/frontend
  sdk       sdk      1        rolling   handoff       yes     monochange/release/sdk

Pending changesets (3)
  backend: .changeset/add-order-status.md
  frontend: .changeset/speed-up-order-page.md
  sdk: .changeset/retry-sdk-requests.md

• Release cohorts · 3 cohorts · 3 pending changesets
```

If a package you meant to assign shows up under `default`, add it or its group to a cohort. Finally, preview what each cohort would release:

```bash
monochange preview --cohort all
```

```text
Cohort `backend` (1)
  backend  backend/v1.5.0  group

Cohort `frontend` (1)
  web  web/v3.1.1  package

Cohort `sdk` (1)
  sdk  v2.1.0  group

• All-cohort release preview · 3 cohorts · 3 releasing · 3 release targets · dry-run, no files were changed
```

Use `monochange preview --cohort sdk` to see one cohort in detail. In a repository with cohorts, `monochange preview` needs `--cohort`, and `monochange next` shows only the `default` cohort.

## One release, from changeset to published

The steps below release only the frontend. In CI, [the workflow](#the-github-actions-workflow) runs these commands.

**1. Write a changeset for the frontend.** A changeset file belongs to exactly one cohort.

```markdown
---
web: fix
---

# Load the order page without waiting for recommendations

The order page now renders as soon as the order arrives. Recommendations appear when they are ready.
```

If a change touches several cohorts, `monochange create --package api --package web ...` writes one file for each:

```text
✔ Created 2 changesets (auto-split across cohorts)
```

**2. After the change is merged, open the release pull request.** `release-pr` stands for your own `[cli.*]` release command, with the steps `PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest`.

```bash
monochange run release-pr --cohort frontend
```

```text
Releases
  web  web/v3.1.1  package · tag · release

Release request
  acme/monochange-release-cohorts #3 (created) via github

✔ Prepared release · 1 package · 2 files changed
```

Later frontend changesets update the same pull request. Changes that do not affect the frontend's release leave it alone, so its checks are not restarted.

**3. Review and merge it.** The commit bumps `apps/web/package.json`, updates `apps/web/CHANGELOG.md`, deletes the frontend's changeset, and adds a release record at `.monochange/releases/frontend-504ca40560d1a2f8/release.json`. The backend and SDK changesets stay in place.

**4. Tag and publish the merge commit.** These commands read the cohort from the release record, so they take no `--cohort`:

```bash
monochange step tag-release --from HEAD
monochange publish packages
monochange step publish-release
```

```text
Tags (1)
  web/v3.1.1  created  → 4e37218  new tag

✔ Created 1 release tag · push enabled
• No packages matched publishing criteria
Provider releases (1)
  acme/monochange-release-cohorts web/v3.1.1 (created) via github
```

`web` has `publish = { enabled = false }`, so it gets a tag and a GitHub release but nothing goes to npm. The `backend` and `sdk` pull requests are still open and unchanged.

Merge one release pull request per push. A workflow that looks at the newest commit misses a release when a single push contains two.

## Dependencies between cohorts

`sdk-rust` depends on `api-types`, which the backend releases. When the backend ships `api-types` 1.5.0, the SDK cannot be released in the same pull request. By default, the backend's release commit adds a changeset for it:

```markdown
---
sdk-rust:
  bump: patch
  caused_by: ["api-types"]
---

# Updated `api-types` to 1.5.0
```

This handoff waits in `.changeset/` like any other changeset, and the SDK's next release includes it.

If the backend uses [frozen cuts](#mix-rolling-and-frozen-releases), its release is not on `main` yet, and neither is the handoff. Both arrive when you merge the sync pull request. Until then, the SDK can release its own changes, but not the new `api-types`. `monochange cohorts list` shows what waits:

```text
Handoffs waiting for the sync pull request (1)
  sdk: .changeset/handoff-3f2a9c1b7d5e8046.md from backend/v1.5.0
```

The cohort that **depends on** the other one decides what happens, with `cross_cohort_bumps`:

<!-- {=releaseCohortBumpPolicies} -->

| Policy                | When a dependency in another cohort is released                                                                                                                                                              |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `"handoff"` (default) | Adds a `.changeset/handoff-<hash>.md` patch changeset for the dependent packages, and updates their dependency constraints when those exclude the new version. The `default` cohort always uses this policy. |
| `"ignore"`            | Leaves the cohort alone, and warns when one of its dependency constraints excludes the new version.                                                                                                          |
| `"error"`             | Stops the other cohort's release before anything is written, and names each blocked dependency.                                                                                                              |

<!-- {/releaseCohortBumpPolicies} -->

- **Keep `handoff`** for published packages, so that their users get the updated dependency.
- **Use `ignore`** for something that is always built from the current source, such as a private app.
- **Use `error`** when the two cohorts should not depend on each other. If they do and always ship together, put them in one cohort instead.

### Release them in the right order

If the SDK needs a change that the backend has not released yet, release the backend first. If the backend uses frozen cuts, also merge the sync pull request before you release the SDK. The SDK's release pull request lists what it waits for:

```markdown
- cohort: `sdk`
- unreleased changes in upstream cohorts (release them first if this release needs their changes):
  - `backend`: `backend`
```

That list does not block the merge. To stop the SDK from being published too early, check readiness before you publish, and stop unless the `status` is `ready`:

```bash
monochange publish readiness --from HEAD --cross-cohort-dependencies block --format json
```

Until `api-types` 1.5.0 is on crates.io, the SDK's report says:

```text
`sdk-rust` (cohort `sdk`) requires `api-types` `1.5.0` from cohort `backend`, but crates.io has no matching public version; release and publish cohort `backend` first, then rerun `monochange publish readiness`
```

The command itself can succeed with the status `blocked`, so check the `status` field, as in [this gate](./15-publish-rate-limits.md#require-the-whole-release-to-be-ready).

## Mix rolling and frozen releases

A rolling release pull request is rebuilt when its content changes. In a part that changes all day, its checks may never finish. Freeze only that part:

```toml
[cohort.backend.pull_requests]
strategy = "cut"

[cohort.backend.pull_requests.cut]
source_commit = "head"

[source.releases]
branches = ["main", "release/*"]
```

`monochange cohorts list` now shows the difference:

```text
Cohort    Members  Pending  Strategy  Cross-cohort  Latest  Release branch
backend   backend  1        cut       handoff       no      release/backend/{{ cut_id }}
frontend  web      1        rolling   handoff       no      monochange/release/frontend
```

|                                   | Rolling                                | Frozen cut                                                                     |
| --------------------------------- | -------------------------------------- | ------------------------------------------------------------------------------ |
| Pull request                      | `monochange/release/frontend` → `main` | `monochange/release/backend/backend-v1.5.0` → `release/backend/backend-v1.5.0` |
| New backend or frontend changeset | Rebuilds the pull request              | Updates only the status banner. Comment `/refresh` to cut again.               |
| After the merge                   | The release is on `main`               | The release is on its own branch. A sync pull request brings it to `main`.     |

All cohorts share one sync pull request. [Frozen release cuts](./16-frozen-release-cuts.md) explains cuts, the sync, and why `source_commit = "head"` fits a workflow that runs on every push.

## The `Latest` badge

GitHub shows one release per repository as `Latest`, and links such as `/releases/latest/download/...` point to it. Without cohorts, the release published last usually takes the badge. With cohorts, only one cohort's releases can take it:

1. The cohort with `latest = true`.
2. Otherwise, the cohort that holds the package or group with `version_format = "primary"`. In the example that is `sdk`, whose tags look like `v2.1.0`.
3. Otherwise, `default`.

Set it only to move the badge:

```toml
[cohort.backend]
members = ["backend"]
latest = true
```

At most one cohort can have `latest = true`. The `Latest` column of `monochange cohorts list` shows the result.

## The GitHub Actions workflow

Copy [the example workflow](https://github.com/monochange/monochange/blob/main/examples/release-cohorts/.github/workflows/release.yml), which handles rolling and frozen cohorts. It runs on pushes to `main` and `release/**`, on `/refresh` comments, and by hand:

| Job          | Runs                             | What it does                                                                                            |
| ------------ | -------------------------------- | ------------------------------------------------------------------------------------------------------- |
| `plan`       | Always                           | Finds the cohort of a release that was just merged, and the cohorts whose release pull request changed. |
| `release-pr` | Once for each changed cohort     | Runs `monochange run release-pr --cohort <id>`.                                                         |
| `publish`    | When a release was merged        | Tags, checks readiness, publishes the packages, and creates the GitHub release.                         |
| `sync`       | After a frozen cut was published | Opens or updates the shared sync pull request.                                                          |

`plan` compares the push with the commit before it:

```bash
monochange cohorts affected --since "$BEFORE" --format json-min --jq .affected
```

```json
["frontend"]
```

A run started by hand lists every cohort instead. Use one to catch up after a failed run.

Before you use it:

- **Use a monochange version that has cohorts** in every `npm install --global @monochange/cli` step. Pin it.
- **Allow GitHub Actions to create pull requests** in the repository's Actions settings.
- **Create the labels** `release`, `automated`, `release-sync`, and one `release:<cohort>` for each cohort.
- **Set up [trusted publishing](./07-trusted-publishing.md)** for each published package. A new package needs `monochange publish placeholder` once.
- **Decide who approves the checks.** Pull requests opened with `GITHUB_TOKEN` wait until a maintainer [approves their workflow runs](https://docs.github.com/en/actions/concepts/security/github_token). The [monochange GitHub App](./github-app.md) avoids that.

`release-pr` and `publish` share one concurrency group per cohort, and `sync` has its own. [Concurrency groups](./16-frozen-release-cuts.md#concurrency-groups) explains why one group for everything can cancel a waiting publish job.

If you use another CI system, run `monochange run release-pr --cohort <id>` once per cohort, each time in a clean checkout of `main` with the full history.

## Move an existing repository to cohorts

1. **Merge or close the open release pull request.** monochange does not take it over. If you leave it open, the next `default` run reports it and leaves it alone:

   ```text
   acme/monochange-release-cohorts #1 (left open): `monochange/release/release-pr` is not marked as managed by cohort `default`
   ```

   Close it by hand. Merging it would still release everything at once.
2. **Split changesets that name packages from several cohorts.** Validation lists them. Keep every bump, and give each file only the text about its own packages.
3. **Split the prerelease state** if a prerelease series is open. The [configuration reference](./04-configuration.md#publish-and-keep-state-per-cohort) has the steps.
4. **Add the `[cohort.*]` tables** and run the [three checks](#check-the-setup).
5. **Pass `--cohort` in CI.** Every command that prepares a release needs it, including custom scripts. Tagging and publishing commands do not.
6. **Merge the configuration and the workflow in one pull request.** A change to `monochange.toml` affects every cohort, so the first run opens a release pull request for each cohort with pending changesets.

Tags and published versions stay the same. To go back, close the cohorts' release pull requests and remove the tables.

When you later change a cohort from rolling to `cut`, first merge or close its release pull request and delete the branch `monochange/release/<cohort>`. Git cannot keep that branch next to `monochange/release/<cohort>/<cut_id>`.

## Common errors

### `this workspace defines release cohorts; pass --cohort <id>`

A command that prepares a release ran without a cohort. Add `--cohort backend`. To look at all of them, use `monochange preview --cohort all`. The value `all` does not work with a command that commits or opens a pull request, not even with `--dry-run`.

### `changeset targets resolve to multiple release cohorts: backend, frontend`

One changeset names packages from two cohorts. Split it into one file per cohort.

### `` cohort `sdk` cannot list package `sdk-js` directly because it belongs to group `sdk` ``

A group releases as a whole. List the group id, `members = ["sdk"]`. To release its packages separately, remove them from the group first.

### `` cohort `frontend` references unknown package or group `webb` ``

`members` takes ids from `monochange.toml`, such as the `web` in `[package.web]`, not names from manifests such as `@acme/web`.

### `` invalid cohort id `default` ``

`default`, `release`, and `all` are reserved. Leave packages unassigned to put them in `default`, and configure it in `[source.pull_requests]`.

### `` unknown field `base` ``

`enabled`, `base`, `branch_prefix`, and `sync` apply to the whole repository. Set them in `[source.pull_requests]`.

### `` this release would bump packages in other cohorts that set `cross_cohort_bumps = "error"` ``

The message names each dependency, such as `` `api-types` (cohort `backend`) -> `sdk-rust` (cohort `sdk`) ``. Put both packages in one cohort, or change the policy of the dependent cohort to `handoff` or `ignore`. `monochange step validate` does not report this, because it depends on the pending changesets.

### `` effective cut `branch_template` (`release/{{ cut_id }}`) must include `{{ cohort }}` ``

Several cohorts use cuts, and `[source.pull_requests.cut]` sets a branch that would be the same for all of them. Remove that `branch_template`, or change it to `release/{{ cohort }}/{{ cut_id }}`.

### ``changelog path `CHANGELOG.md` is written by multiple cohorts``

Give each cohort its own changelog file, for example with `path = "{{ path }}/CHANGELOG.md"` in `[defaults.changelog]`.

### ``cargo packages inheriting `[workspace.package].version` from `Cargo.toml` must belong to the same cohort``

These crates share one version. Keep them in one cohort, or give each crate its own `version`.

### `` no green commit found among the last 20 commits on `main` ``

A frozen cut looks for a commit whose checks all passed, and the running release job is itself such a check. Set `source_commit = "head"` for the cohort, or pass `--from <sha>` if your command has that input.

### `` cannot release cohort `sdk` from `release/backend/backend-v1.5.0`, the release branch of cohort `backend` ``

Run every release command in a clean checkout of `main`.
