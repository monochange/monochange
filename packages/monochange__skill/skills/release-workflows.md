# Release workflows, frozen cuts, and hosted automation

`monochange` supports two pull-request release models, branch-level overrides, prerelease series, durable release records, repairable tags, and a free GitHub App for verified release commits.

## Durable release records

Every release commit embeds a structured `ReleaseRecord` in the commit body and writes `.monochange/releases/<id>/release.json`. Downstream steps (`tag-release`, `publish-readiness`, `publish-packages`, `publish-release`, `sync-release`, `retarget-release`) read that record from git history.

- Inspect any release commit or tag: `monochange step release-record --from <ref> --format json`
- Never gitignore `.monochange/` as a whole — only `.monochange/local/` is ephemeral scratch space.

## Model 1: Rolling release PRs (default)

On each push to the base branch, `PrepareRelease` + `CommitRelease` + `OpenReleaseRequest` rebuilds a single rolling release branch (`<branch_prefix>/release`) and refreshes the open release pull request.

For separate release pull requests per app, service, or SDK, see [Release cohorts](./configuration.md#release-cohorts).

When the release PR merges:

1. `monochange step tag-release --from HEAD --format json` creates and pushes every declared tag and moves any configured `floating_tags`. Use the flat top-level `.tags.<id>` map (not `tagResults[0]`) to drive downstream jobs.
2. `monochange publish readiness --from HEAD --output .monochange/local/readiness.json` verifies registry and OIDC state.
3. `monochange publish packages --output .monochange/local/publish-result.json` publishes eligible packages in dependency order.
4. `monochange step publish-release` creates or updates hosted releases (GitHub, GitLab, Gitea, Forgejo).

## Model 2: Frozen release cuts (`strategy = "cut"`)

High-velocity repositories where PRs merge faster than CI finishes can livelock rolling release PRs. Frozen release cuts decouple shipping from merging on `main`, either for the whole repository as below or for [one release cohort](./configuration.md#release-cohorts) with `[cohort.<id>.pull_requests] strategy = "cut"`:

```toml
[source.pull_requests]
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
source_commit = "latest_green" # or "head"
trigger = "sticky" # open one cut when none is open; update status banner on later pushes
branch_prefix = "release" # frozen base branch, e.g. release/v1.2.0
retention = "delete" # delete release/<id> after publish ("keep" retains it)

[source.pull_requests.sync]
mode = "semantic_pr" # "semantic_pr" | "merge_pr" | "bookkeeping_only" | "none"
branch = "monochange/sync-release"
```

Lifecycle:

1. `monochange` picks a green commit `M*` on `main`, creates frozen base `release/<cut_id>`, commits the release onto `monochange/release/<cut_id>`, and opens a Cut PR targeting `release/<cut_id>`.
2. Later pushes to `main` update only an HTML status banner on the Cut PR without touching the branch or restarting CI. Maintainers can comment `/refresh` (or pass `--refresh`) to re-cut on demand.
3. Merging the Cut PR into `release/<cut_id>` triggers `tag-release`, `publish-packages`, and `publish-release` immediately on the exact commit CI validated.
4. `monochange step sync-release --from HEAD` and `monochange step open-sync-request --from HEAD` open a single coalesced sync PR back to `main` (replaying deleted changesets, changelogs, synced `release.json` with `synced_from_commit`, and optional manifests/lockfiles).
5. `TagRelease` refuses to re-tag commits marked with `synced_from_commit`.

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
