# Release workflows, frozen cuts, and hosted automation

`monochange` supports two pull-request release models, branch-level overrides, prerelease series, durable release records, repairable tags, and a free GitHub App for verified release commits.

## Durable release records

Every release commit embeds a structured `ReleaseRecord` in the commit body and writes `.monochange/releases/<id>/release.json`. Downstream steps (`tag-release`, `publish-readiness`, `publish-packages`, `publish-release`, `sync-release`, `retarget-release`) read that record from git history.

- Inspect any release commit or tag: `monochange step release-record --from <ref> --format json`
- Never gitignore `.monochange/` as a whole — only `.monochange/local/` is ephemeral scratch space.

## Model 1: Rolling release PRs (default)

On each push to the base branch, `PrepareRelease` + `CommitRelease` + `OpenReleaseRequest` rebuilds a single rolling release branch (`<branch_prefix>/release`) and refreshes the open release pull request.

For separate release pull requests per app, service, or SDK, see [Separate release pull requests](#separate-release-pull-requests-cohorts).

When the release PR merges:

1. `monochange step tag-release --from HEAD --format json` creates and pushes every declared tag and moves any configured `floating_tags`. Use the flat top-level `.tags.<id>` map (not `tagResults[0]`) to drive downstream jobs.
2. `monochange publish readiness --from HEAD --output .monochange/local/readiness.json` verifies registry and OIDC state.
3. `monochange publish packages --output .monochange/local/publish-result.json` publishes eligible packages in dependency order.
4. `monochange step publish-release` creates or updates hosted releases (GitHub, GitLab, Gitea, Forgejo).

## Model 2: Frozen release cuts (`strategy = "cut"`)

High-velocity repositories where PRs merge faster than CI finishes can livelock rolling release PRs. Frozen release cuts decouple shipping from merging on `main`, either for the whole repository as below or for [one release cohort](#separate-release-pull-requests-cohorts) with `[cohort.<id>.pull_requests] strategy = "cut"`:

```toml
[source.pull_requests]
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
source_commit = "head" # default "latest_green"; see below
trigger = "sticky" # open one cut when none is open; update status banner on later pushes
branch_template = "release/{{ cut_id }}" # frozen base branch, e.g. release/v1.2.0
retention = "delete" # delete release/<id> after publish ("keep" retains it)

[source.pull_requests.sync]
mode = "semantic_pr" # "semantic_pr" | "merge_pr" | "bookkeeping_only" | "none"
branch = "monochange/sync-release"

[source.releases]
branches = ["release/*"] # tag and publish from the frozen branches

[cli.release-pr]
inputs = [{ name = "refresh", type = "boolean", default = false }]
steps = [
	{ type = "PrepareRelease", inputs = ["refresh"] },
	{ type = "CommitRelease", inputs = ["refresh"] },
	{ type = "OpenReleaseRequest", inputs = ["refresh"] },
]
```

- `branch_prefix` belongs to `[source.pull_requests]`, where it names the pull request's head branch. The frozen branch is `cut.branch_template`.
- Use `source_commit = "head"` when the release job runs on pushes to `main`. The job is itself a pending check on that commit, so `"latest_green"` skips the commit and cuts from an older one.
- Run all three steps in one command. `OpenReleaseRequest` fails without a prepared release, and a cut without `CommitRelease` has no release record to tag.

Lifecycle:

1. `monochange` picks a commit `M*` on `main` (see `source_commit`), creates frozen base `release/<cut_id>`, commits the release onto `monochange/release/<cut_id>`, and opens a Cut PR targeting `release/<cut_id>`.
2. Later pushes to `main` update only an HTML status banner on the Cut PR without touching the branch or restarting CI. Maintainers can comment `/refresh` (or pass `--refresh`) to re-cut on demand.
3. Merging the Cut PR into `release/<cut_id>` triggers `tag-release`, `publish-packages`, and `publish-release` immediately on the exact commit CI validated.
4. `monochange step sync-release --from HEAD` and `monochange step open-sync-request --from HEAD` open a single coalesced sync PR back to `main` (replaying deleted changesets, changelogs, synced `release.json` with `synced_from_commit`, and optional manifests/lockfiles).
5. `TagRelease` refuses to re-tag commits marked with `synced_from_commit`.

### Concurrency groups in GitHub Actions

<!-- {=releaseCohortConcurrency} -->

Give every job that writes a cohort's release branches the same [concurrency group](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#concurrency), one group per cohort. Give the sync job one group for the whole repository, because every cohort's sync writes the same branch:

| Job                                                      | Group              | `queue` | Why                                                                                                                |
| -------------------------------------------------------- | ------------------ | ------- | ------------------------------------------------------------------------------------------------------------------ |
| Prepare the cut, update its banner, `/refresh`           | `release-<cohort>` | `max`   | Rebuilds the release branches of this cohort. A dropped job loses a `/refresh`.                                    |
| Tag and publish after the release pull request is merged | `release-<cohort>` | `max`   | Same group as above, so a new cut waits for the tag. A dropped job leaves a release unpublished.                   |
| Open the sync pull request                               | `sync-release`     | default | One branch for all cohorts. A newer run may replace a waiting one, because each run syncs every published release. |

For example, `release-${{ matrix.cohort }}` in a matrix job. Without cohorts, use one `release` group for the first two jobs.

- **A waiting job can be cancelled even with `cancel-in-progress: false`.** That setting only protects the job that is running. GitHub keeps one waiting job per group by default, and a third job cancels the waiting one. With one group for all cohorts, a banner update for the frontend can cancel the backend's waiting publish job. `queue: max` keeps up to 100 waiting jobs. It cannot be combined with `cancel-in-progress: true`.
- **Group names are shared by all workflows in the repository** and ignore case. The jobs may be in different files, as long as the names match. A workflow that uses `sync-release` for something else would block the sync.
- **Set `concurrency` on the job, not on the workflow.** At the workflow level, one group covers every job of the run, and `matrix` and `needs` are not available there.
- **Keep the shared group although monochange protects a merged cut.** Between the merge and the tag, a scheduled or push-triggered run is skipped, and nothing cuts the changes it was started for until the next run. With the group, the run waits for the tag instead. CLI versions without this check can still overwrite the merged release, and the hosted backend can if the pull request is merged during its last request.
- **Tag first in the publish job,** before readiness checks and publishing. This cohort's new cuts are skipped until the tag exists, so a later step that fails must not hold it back.

<!-- {/releaseCohortConcurrency} -->

## Staging and production: graduate a commit

Use this when every merge to `main` should deploy to staging, and a person decides which of those commits goes to production. It is a frozen cut that nothing starts by itself, from a commit that staging ran.

| The user says                                                     | Choose                                                                       |
| ----------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| "Not every change should go to production", "promote", "graduate" | This section                                                                 |
| "Release what is pending when I merge the release pull request"   | [Rolling release PRs](#model-1-rolling-release-prs-default)                  |
| "The release pull request goes stale before its checks finish"    | [Frozen release cuts](#model-2-frozen-release-cuts-strategy--cut)            |
| "The backend and the frontend ship at different times"            | [Cohorts](#separate-release-pull-requests-cohorts), alone or with this setup |

Set it up in this order:

1. Set `publish = { enabled = false }` on every package that is an app.
2. Add the configuration below, then run `monochange step validate`.
3. Add the three workflows from the [staging and production guide](https://monochange.dev/book/guide/19-staging-and-production): deploy `main` to staging and record a `staging` commit status, graduate, and deploy a tag to production. Reuse the repository's own deployment commands.
4. Set `RELEASE_FILES` in the production workflow to the files that `monochange run graduate --from "$(git rev-parse HEAD)" --dry-run` lists.
5. Search the workflows and scripts for checks that expect a release tag on `main`, and for workflows that start on a pushed tag. Neither works for a graduated release.
6. Tell the user what only they can do: install the GitHub App, limit the `staging` and `production` environments to `main`, and add the secrets. Do not start a deployment to try it.

<!-- {=graduateReleaseConfig} -->

```toml
[source]
provider = "github"
owner = "acme"
repo = "shop"

[source.releases]
enabled = true
branches = ["release/*"] # tag only what was merged into a release branch

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"
title = "chore(release): release {{ cut_id }}"
labels = ["release"]

[source.pull_requests.cut]
trigger = "manual" # nothing cuts a release when `main` moves
source_commit = "head"
branch_template = "release/{{ cut_id }}"

[source.pull_requests.sync]
mode = "semantic_pr"
branch = "monochange/sync-release"
auto_merge = false # `true` needs "Allow auto-merge" in the repository settings

[cli.graduate]
help_text = "Release a commit that staging ran"
inputs = [
	{ name = "from", type = "string" },
	{ name = "refresh", type = "boolean", default = false },
]
steps = [
	{ type = "PrepareRelease", inputs = ["from", "refresh"] },
	{ type = "CommitRelease", inputs = ["from", "refresh"] },
	{ type = "OpenReleaseRequest", inputs = ["from", "refresh"] },
]
```

<!-- {/graduateReleaseConfig} -->

Rules that are easy to miss:

<!-- {=graduateReleaseRules} -->

- **Pass a full commit SHA to `--from`.** Every step resolves the value again, and preparing the release moves `HEAD`, so `HEAD~1` fails in the second step.
- **A release takes everything up to its commit.** Keep a finished change out of production with a feature flag, or graduate the commit before it.
- **The release commit is never on `main`.** A check like "the tag must be on `main`" always fails. Read the commit it was cut from instead: `monochange step release-record --from <tag> --format json --jq .record.cut_base_commit`.
- **A tag pushed with `GITHUB_TOKEN` starts no workflow**, and neither does anything else that token does, except [`workflow_dispatch` and `repository_dispatch`](https://docs.github.com/en/actions/concepts/security/github_token). Start the deployment with `gh workflow run`, which needs `actions: write`.
- **Publishing a draft release starts `on: release`, not `on: push: tags`.** monochange has pushed the tag before.
- **GitHub runs the workflow file of the branch that was pushed.** After the merge, that is the copy in the released commit. A commit from before you added these workflows cannot be graduated.
- **Merge the sync pull request soon.** Until then, `main` shows the old version. The next release still gets the right one from the tags.
- **Exclude `.monochange/` and the changelog from your formatter's check.** monochange writes both its own way. Otherwise the release pull request fails that check, and so does `main` after the sync, which stops a staging deployment that waits for passed checks.

<!-- {/graduateReleaseRules} -->

## Separate release pull requests (cohorts)

Use `[cohort.<id>]` tables when parts of the repository should ship at different times. Do not add them for separate versions or changelogs only, or for packages that always ship together: a group covers those.

Set them up in this order:

1. Read `monochange.toml`, then list the packages and groups each part ships. List a group by its id, never its members. Leave everything else in the built-in `default` cohort.
2. Add one table with `members` per part, and nothing else. Settings are inherited from `[source.pull_requests]`. Add `[cohort.<id>.pull_requests]` only for a value that must differ. See [All cohort keys](./configuration.md#all-cohort-keys).
3. Look for dependencies between the parts with `monochange discover --format json`. The default, `cross_cohort_bumps = "handoff"`, gives the dependent cohort a patch changeset. Ask before you choose `"error"` or `"ignore"`.
4. Split pending changesets that name packages of several cohorts. Keep every bump.
5. Pass `--cohort <id>` to every CI command that prepares a release, and give the jobs the [concurrency groups](#concurrency-groups-in-github-actions) above. Start from the [example workflow](https://github.com/monochange/monochange/blob/main/examples/release-cohorts/.github/workflows/release.yml).
6. Tell the user to close the old release pull request. monochange leaves it open.

Then check, in this order, after the last edit:

| Command                                         | What to check                                                                                                               |
| ----------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `monochange step validate`                      | It passes. It does not check `cross_cohort_bumps = "error"`, which depends on pending changesets.                           |
| `monochange cohorts list --format json`         | Every package is in the intended cohort, `default` holds only what you meant to leave there, and `latest` is on one cohort. |
| `monochange preview --cohort all --format json` | Each cohort releases the versions you expect. If one is blocked, preview the others one at a time.                          |

The [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) covers the whole flow, the migration, and common errors.

## Hosted GitHub App backend (`monochange.dev`)

To create GitHub-verified bot commits that trigger CI checks on release PRs without storing a PAT:

1. Install the monochange GitHub App on the repository via [monochange.dev](https://monochange.dev/login).
2. Grant `id-token: write`, `contents: write`, and `pull-requests: read` on the release job.
3. Set `MONOCHANGE_RELEASE_BACKEND=hosted` (or `commit_backend = "hosted"` on `CommitRelease` and `backend = "hosted"` on `OpenReleaseRequest`).

The same installation can dispatch workflows in another repository owned by the same account or organization without a PAT:

```bash
monochange gh workflow run release.yml --repo owner/other-repo --ref main --field tag=v1.2.3
```

## Reusable GitHub Actions (`monochange/actions`)

<!-- {=githubActionsCatalog} -->

Reusable GitHub Actions are published in [`monochange/actions`](https://github.com/monochange/actions). Invoke any variant from the root action with `name: <variant>` (for example `uses: monochange/actions@v0` with `with: { name: changeset-policy }`) or directly via its subpath (`uses: monochange/actions/changeset-policy@v0`); pin to a full commit SHA in production workflows.

| Action variant                        | Purpose                                                                                                    |
| ------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `setup-monochange`                    | Resolve and cache the pinned `monochange` CLI binary for subsequent workflow steps                         |
| `check`                               | Run `monochange check` workspace validation and manifest/changeset lints                                   |
| `changeset-policy`                    | Enforce pull-request changeset coverage via `monochange step affected-packages`                            |
| `change-classification`               | Classify PR vs. base and latest-release diffs and post evidence-backed severity guidance                   |
| `ci`                                  | Run `monochange ci` (`decide`, `verify`, or `check`) conditional gatekeeper and emit `decisions`/`run-all` |
| `release-preview`                     | Preview `monochange step prepare-release --dry-run` plans and diffs on pull requests                       |
| `open-release-request` / `release-pr` | Prepare a release and open or refresh a release pull request                                               |
| `hosted-release`                      | Create a verified release commit and PR via `monochange.dev` and the monochange GitHub App (OIDC)          |
| `merge`                               | Fast-forward-only (or `cherry-pick`) merge for release pull requests without merge commits                 |
| `post-merge-release`                  | Tag and publish after a release PR merges, with optional frozen-cut sync and next-cut chaining             |
| `release-record`                      | Inspect and expose the durable `ReleaseRecord` at a ref                                                    |
| `tag-release`                         | Create or report release tags from a merged release record                                                 |
| `publish-draft-releases`              | Publish draft GitHub releases for a release record with retries                                            |
| `publish-readiness`                   | Run non-mutating registry and OIDC readiness checks from a release record                                  |
| `publish-plan`                        | Plan dependency-ordered registry publish batches against rate limits                                       |
| `publish-packages`                    | Publish packages to configured registries from readiness and release state                                 |
| `sync-release`                        | Replay published frozen-cut release bookkeeping onto the base branch via a coalesced sync PR               |
| `fail-when`                           | Conditionally fail a workflow step with a clear message when an earlier gate requires it                   |

<!-- {/githubActionsCatalog} -->

## Branch-level overrides (`.monochange/overrides.toml`)

Commit `.monochange/overrides.toml` on a release or prerelease branch (for example `next` or `release/1.x`) to override release settings such as `[prerelease]`, `[source.pull_requests]`, or `[source.releases]` without editing the shared `monochange.toml` on `main`. `monochange` merges `.monochange/overrides.toml` automatically when loading configuration; never gitignore it.

## Repairable releases (`retarget-release`)

If a source/provider release was tagged on the wrong commit **before** immutable registry artifacts were published:

```bash
monochange step retarget-release --from v1.2.3 --target HEAD --dry-run
monochange step retarget-release --from v1.2.3 --target HEAD
```

- Moves the entire declared tag set together and syncs the hosted GitHub release by default (`--sync-provider=false` disables hosted sync).
- Defaults to descendant-only moves unless `--force` is passed.
- Once packages are live on immutable registries (`crates.io`, `npm`, `pub.dev`, PyPI), ship a new patch release instead of retargeting tags.
