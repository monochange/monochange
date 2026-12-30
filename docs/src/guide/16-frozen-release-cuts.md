# Frozen release cuts (`strategy = "cut"`)

When a repository ships at high velocity, the standard rolling release PR workflow can livelock. `strategy = "cut"` fixes that by separating **shipping a release** from **continuous merging on `main`**.

---

## Why rolling release PRs break down in high-frequency repositories

Suppose your CI suite takes **10 minutes** to run, and your team (or coding agents) merges **more than 1 pull request every 10 minutes** onto `main`:

```text
t =  0m  PR #101 merges -> main moves to M1 -> rolling Release PR updated -> CI starts (needs 10m)
t =  3m  PR #102 merges -> main moves to M2 -> rolling Release PR force-pushed -> CI CANCELED & restarts!
t =  7m  PR #103 merges -> main moves to M3 -> rolling Release PR force-pushed -> CI CANCELED & restarts!
t = 10m  PR #104 merges -> main moves to M4 -> rolling Release PR force-pushed -> CI CANCELED & restarts!
```

Even if CI somehow finishes on `M1`, fast-forward merging requires the release commit to sit directly on top of the current tip of `main`. Because `main` is already at `M4`, GitHub blocks the merge until the release PR is rebased—which restarts 10-minute CI all over again.

You are forced to either **freeze `main`** (blocking every developer) or **never ship**.

---

## The mental model in one sentence

> **Freeze a known-green snapshot of `main` on a short-lived release branch, run CI once, ship immediately from that branch, and sync the release bookkeeping back to `main` asynchronously.**

Developers never wait for releases, and releases never wait for developers.

To deploy an app, where every merge goes to staging and you choose what goes to production, start with [Staging and production](./19-staging-and-production.md). It uses these cuts and includes the deployment workflows.

---

## Visual workflow: how branches, PRs, tags, and sync fit together

```text
main (never pauses — PRs merge continuously)
  M1 (green) ──► M2 ──► M3 ──► M4 ──► M5 ──► M6 ──► S1 (sync PR merged) ──► M7 ...
   │                                                  ▲
   │ 1. Auto-cut once from latest green M1            │ 5. Non-blocking Sync PR
   │    (creates frozen base `release/v1.1.0` at M1)  │    (`monochange/sync-release` -> `main`)
   ▼                                                  │    Replays: deleted .changeset/, changelog,
release/v1.1.0  M1 ─────────────────────────► C_rel   │    synced release.json, optional manifests
                  \                          ▲  │     │
                   \  2. Cut PR opens:       │  │     │    (in `merge_pr` mode, S1 is a clean
                    └─ monochange/release/   │  │     │     two-parent bridge commit (M6, C_rel)
                       v1.1.0 (C_rel) ───────┘  │     │     so `v1.1.0` appears in `git log main`
                       • Diff is ONLY M1..C_rel │     │     with ZERO lockfile conflicts!)
                       • Pushes to main (M2..M5)│     │
                         update ONLY the status │     │
                         banner — 0 CI restarts!│     │
                                                │     │
                       3. CI goes green -> merge│     │
                          Cut PR into           │     │
                          release/v1.1.0        │     │
                                                ▼     │
                       4. Tag `v1.1.0` on C_rel ──────┘
                          Publish crates/npm/GitHub release
                          Delete `release/v1.1.0` (retention = "delete")
```

---

## Step-by-step walkthrough

### Step 1: Sticky auto-cut from a green commit (`M*`)

When `main` has pending `.changeset/*.md` files and **no Cut PR is open**, `monochange` automatically:

1. Finds the newest commit `M*` on `main` whose GitHub checks/statuses are green (`source_commit = "latest_green"`, the default), or the newest commit with `"head"`.
2. Creates a frozen base branch at `M*` — by default `release/<cut_id>` (for example `release/v1.1.0`).
3. Prepares the release on top of `M*` (bumping versions, updating changelogs and lockfiles, deleting consumed changesets, writing `.monochange/releases/<id>/release.json` with `cut_base_commit = M*`) and commits `C_rel` to `monochange/release/v1.1.0`.
4. Opens the **Cut PR**: `monochange/release/v1.1.0` → `release/v1.1.0`.

Because `release/v1.1.0` starts at `M*`, the PR diff contains **only** the release commit (`M*..C_rel`) — never unrelated feature commits from `main`.

### Step 2: Stay frozen while `main` keeps moving (live status banner)

While the Cut PR is open, PRs #102, #103, #104… keep merging into `main` at full speed.

On each push to `main`, `monochange` sees that a Cut PR is already open (`trigger = "sticky"`). It does **not** touch `release/v1.1.0` or `monochange/release/v1.1.0`, does **not** run lockfile commands, and does **not** restart CI. Instead, it updates an idempotent HTML-comment status banner at the top of the Cut PR description:

```markdown
> **Frozen release cut `v1.1.0`** from `main` (`abc1234`) · **4 newer commits** (2 changesets) on `main` since this cut. Merge as-is to ship `v1.1.0` now, or comment `/refresh` to re-cut from `main`.
```

### Step 3: Optional `/refresh` on demand

If a maintainer _wants_ to pull newer changes from `main` into the pending release before shipping, they comment `/refresh` on the Cut PR (or run `monochange run release-pr --refresh`):

- The workflow checks that the commenter can write to the repository, then runs the release command with `--refresh`.
- `monochange` cuts again from the newest commit on `main` that `source_commit` allows.
- If the release version stays `v1.1.0`, it updates `release/v1.1.0` and `monochange/release/v1.1.0` in place.
- If a new breaking or minor changeset bumps the version (for example `v1.1.0` → `v1.2.0`), it opens the new `v1.2.0` Cut PR, comments on the old `v1.1.0` PR linking to the replacement, and closes the old PR cleanly.

### Step 4: Merge the Cut PR → tag & publish immediately

Once CI passes on the Cut PR, click **Merge** (fast-forward or merge into `release/v1.1.0`).

- `release/v1.1.0` moves to `C_rel`, which triggers your post-merge release job immediately.
- `monochange step tag-release` creates and pushes `v1.1.0` pointing directly at `C_rel` (the exact commit whose CI just passed!).
- `monochange step publish-packages` and `monochange step publish-release` publish your packages and GitHub Release.
- When `retention = "delete"` (default), `PublishRelease` deletes the temporary `release/v1.1.0` branch automatically once published. The `v1.1.0` tag stays permanent, and `verify_release_ref_for_publish` uses `cut_base_commit` ancestry on `main` so retries or re-runs still pass after the branch is gone.

### Step 5: Non-blocking sync back to `main`

After tagging and publishing, `monochange` runs `SyncRelease` + `OpenSyncRequest` to catch `main` up cleanly in a single PR (`monochange/sync-release` → `main`):

- Deletes the `.changeset/*.md` files already shipped in `v1.1.0`.
- Inserts the rendered changelog section(s) cleanly at the top of `CHANGELOG.md`.
- Writes the synced `.monochange/releases/<id>/release.json` marked with `synced_from_commit = "<C_rel>"`.
- Updates manifest versions, `versioned_files` of packages and groups, and lockfiles cleanly on top of current `main` (depending on `sync.mode`). A newer version on `main` stays as it is.
- Writes [counter files](./04-configuration.md#counter-files), such as the one that holds an app's build number, in every mode except `none`.

One sync pull request covers every published cut that `main` does not have yet, from every [release cohort](./18-release-cohorts.md). Its title lists the tags, oldest first:

```text
chore(release): sync backend/v1.5.0, backend/v1.5.1 to main
```

- **Titles longer than 255 bytes** end with `and N more`. The pull request body always lists every synced release with its cohort and commit.
- **Another cut published before the merge** is added to the open sync pull request. There is never a second one, because every sync writes `[source.pull_requests.sync].branch`.
- **Handoff changesets** that a cut created for [dependent cohorts](./18-release-cohorts.md#dependencies-between-cohorts) reach `main` with the sync, together with the new versions. Until then, a dependent cohort releases only its own changes, with the dependency constraints it has. `monochange cohorts list` names the handoffs that wait for the sync.
- **Dependency constraints** that a release raised for a package of another cohort reach `main` too. A constraint that you changed on `main` after the cut stays as it is.
- **`sync` settings are repository-wide.** A cohort cannot have its own mode, branch, or title.

**Important:** `TagRelease` and `monochange/actions/post-merge-release` inspect `synced_from_commit` and **refuse to re-tag** synced bookkeeping commits when the sync PR merges to `main`.

---

## Frequently asked questions

### What if we cut `v1.2.0` before `v1.1.0`'s sync PR finishes merging into `main`?

It works automatically! Under `strategy = "cut"`, release planning is **tag- and record-aware**:

1. **Baselines**: `monochange` computes each package's starting version as `max(manifest_version, latest_published_tag)` (or strictly from tags when `[defaults].version_source = "tag"`). So even though `main`'s `Cargo.toml` still says `1.0.0`, `monochange` sees the `v1.1.0` tag and plans `1.2.0`.
2. **Consumed changesets**: `monochange` reads `deleted_changesets` from unsynced published release records (`v1.1.0`), ignores those stale changesets when planning `v1.2.0`, and deletes their stale copies from the `v1.2.0` cut branch.
3. **Changelogs**: Unsynced rendered changelog entries from `v1.1.0` are carried forward chronologically so `v1.2.0`'s `CHANGELOG.md` shows `1.2.0` → `1.1.0` → `1.0.0` without losing history.
4. **Manifests**: Versions that `v1.1.0` published are also written to the manifests, `versioned_files`, and lockfiles of the `v1.2.0` cut, even for packages that `v1.2.0` does not release. The commit therefore contains every version that its manifests require. Those packages are not tagged or published again. With [release cohorts](./18-release-cohorts.md), this covers the packages of the cut's own cohort. Versions that only live in tags, and prereleases with `write_manifests = false`, are left out.
5. **Counters**: A `file` counter continues from the value that `v1.1.0` stamped, not from the older one in `main`'s counter file. App stores refuse a build number that they already have, so no two releases share one.
6. **Coalesced sync**: When `SyncRelease` runs next, it replays every unsynced published tag (`v1.1.0`, `v1.2.0`, …) in chronological order into a single sync PR.

### What if a run starts after the Cut PR merges but before the tag exists?

The release commit is only on `release/v1.1.0` at that point. `monochange` reads the branches and tags of `origin` before it plans a cut, and again right before it writes one, and leaves the merged release alone:

- A scheduled or push-triggered run skips the release and succeeds with a warning. A failed run would turn the commit red, and `latest_green` would never cut from it.
- A run with `--refresh` or `--from` fails.

Both name the branch, the release commit, and the next command, `monochange step tag-release --from <commit>`. With `--format json`, a skipped run reports them as `untagged_cut`. To drop a merged release instead of publishing it, delete its frozen branch on `origin`.

The check works in shallow clones, but the checkout needs the tags of earlier releases. Use `fetch-depth: 0`, as in the workflow below.

### Can only one part of the repository use cuts?

Yes. With [release cohorts](./18-release-cohorts.md), set `strategy = "cut"` under `[cohort.<id>.pull_requests]`. That cohort freezes its releases on `release/<cohort>/<cut_id>`, and the other cohorts keep their own rolling release pull request or cut.

### Does the `release/v1.1.0` branch clutter the repository?

No. By default, `cut.retention = "delete"` deletes `release/v1.1.0` automatically right after `PublishRelease` succeeds. Set `retention = "keep"` only if you intentionally maintain long-lived release branches (for example `release/v1.x` backport branches).

### Will `git log main` still show `(tag: v1.1.0)`?

That depends on the `sync.mode` you choose:

| Mode                    | Manifests on `main`     | Lockfiles on `main`                     | `(tag: vX.Y.Z)` in `git log main`  | Best for                                                                                                                                           |
| ----------------------- | ----------------------- | --------------------------------------- | ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| `semantic_pr` (default) | Updated cleanly         | Regenerated cleanly via `Command` steps | No (linear history)                | Repos using squash/rebase or GitHub Merge Queue with versioned manifests                                                                           |
| `merge_pr`              | Updated cleanly         | Regenerated cleanly via `Command` steps | **Yes** (two-parent bridge commit) | Repos that allow merge commits and want `(tag: vX.Y.Z)` in `git log main` and working `git describe --tags` — **with zero raw lockfile conflicts** |
| `bookkeeping_only`      | Untouched (`0.0.0-dev`) | Untouched                               | No                                 | Highest-velocity repos paired with `[defaults].version_source = "tag"` (zero manifest/lockfile churn on `main`)                                    |
| `none`                  | Untouched               | Untouched                               | No                                 | Tag-driven repos that prefer no write-back PRs at all                                                                                              |

#### How `merge_pr` gives you `(tag: v1.1.0)` in `git log main` without merge conflicts

A raw `git merge release/v1.1.0` into a moved `main` almost always hits painful lockfile conflicts (`Cargo.lock`, `pnpm-lock.yaml`).

Instead, `sync.mode = "merge_pr"` builds the **exact same clean, freshly regenerated tree** as `semantic_pr` on top of current `main`, and writes it as a **two-parent bridge commit** whose parents are `(main_head, C_rel)`. When the sync PR merges with a merge commit, `C_rel` (and its `v1.1.0` tag) becomes a true Git ancestor of `main` — so `git log --decorate` and `git describe --tags` show every release tag, with zero raw merge conflicts.

With `auto_merge = true`, `monochange` asks GitHub to merge this pull request with a merge commit, so the repository settings must allow merge commits.

---

## Configuration (`monochange.toml`)

```toml
[defaults]
# Optional: set to "tag" for versionless `main` (`0.0.0-dev` in manifests) paired
# with `sync.mode = "bookkeeping_only"`.
# version_source = "manifest"

[source]
provider = "github"
owner = "acme"
repo = "monorepo"

[source.releases]
enabled = true
branches = ["release/*"] # also matches release/<cohort>/<cut_id>
enforce_for_tags = true
enforce_for_publish = true

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"
title = "chore(release): prepare release {{ cut_id }}"
labels = ["release", "automated"]

[source.pull_requests.cut]
branch_template = "release/{{ cut_id }}"
trigger = "sticky" # "sticky" (default) | "manual"
source_commit = "head" # "latest_green" (default) | "head"; see the workflow notes
refresh_command = "/refresh"
status_banner = true
retention = "delete" # "delete" (default) | "keep"

[source.pull_requests.sync]
mode = "semantic_pr" # "semantic_pr" | "bookkeeping_only" | "merge_pr" | "none"
branch = "monochange/sync-release"
title = "chore(release): sync {{ cut_id }} to {{ base }}"
labels = ["release", "automated", "release-sync"]
auto_merge = true # needs "Allow auto-merge" in the repository settings

[cli.release-pr]
help_text = "Prepare a release and open, update, or refresh its pull request"
inputs = [
	{ name = "refresh", type = "boolean", default = false },
	{ name = "from", type = "string" },
]
steps = [
	{ type = "PrepareRelease", inputs = ["refresh", "from"] },
	{ type = "CommitRelease", inputs = ["refresh"] },
	{ type = "OpenReleaseRequest", inputs = ["refresh"] },
]
```

## GitHub Actions workflow (`.github/workflows/release-cut.yml`)

The workflow calls the `[cli.release-pr]` command from the configuration above. This version is for a repository without cohorts. For cohorts, start from the [`release-cohorts` example workflow](https://github.com/monochange/monochange/blob/main/examples/release-cohorts/.github/workflows/release.yml).

```yaml
name: release cuts

on:
  push:
    branches: [main, "release/**"]
  issue_comment:
    types: [created]
  workflow_dispatch:
    inputs:
      refresh:
        description: Re-cut the open release from the newest commit
        type: boolean
        default: false
      from:
        description: Optional commit or ref to cut from
        type: string
        default: ""

permissions: {}

jobs:
  # Open a cut, update the banner of the open one, or re-cut it on `/refresh`.
  cut:
    if: >-
      (github.event_name == 'push' && github.ref == 'refs/heads/main') ||
      github.event_name == 'workflow_dispatch' ||
      (github.event_name == 'issue_comment' &&
        github.event.issue.pull_request &&
        github.event.issue.state == 'open' &&
        github.event.comment.body == '/refresh')
    runs-on: ubuntu-latest
    concurrency:
      group: release
      queue: max
    permissions:
      contents: write
      pull-requests: write
    steps:
      - name: check that the commenter can write to the repository
        if: github.event_name == 'issue_comment'
        run: |
          permission="$(gh api "repos/$GITHUB_REPOSITORY/collaborators/$GITHUB_ACTOR/permission" --jq .permission)"
          [[ "$permission" == admin || "$permission" == write ]]
        env:
          GH_TOKEN: ${{ github.token }}
      - uses: actions/checkout@v5
        with:
          ref: main
          fetch-depth: 0
      - run: npm install --global @monochange/cli
      - name: set the git identity for release commits
        run: |
          git config user.name "github-actions[bot]"
          git config user.email "41898283+github-actions[bot]@users.noreply.github.com"
      - name: open or update the cut
        run: |
          set -euo pipefail
          pending="$(monochange cohorts list --format json-min | jq '.cohorts[0].pending_changesets.count')"
          if [[ "$pending" == 0 ]]; then
            echo "nothing to release"
            exit 0
          fi
          monochange run release-pr ${REFRESH:+--refresh} ${FROM:+--from "$FROM"}
        env:
          REFRESH: ${{ (github.event_name == 'issue_comment' || inputs.refresh) && 'true' || '' }}
          FROM: ${{ inputs.from }}
          GITHUB_TOKEN: ${{ github.token }}

  # Tag and publish a merged cut.
  publish:
    # Skip the push that creates a release branch and the one that deletes it.
    if: >-
      github.event_name == 'push' &&
      startsWith(github.ref, 'refs/heads/release/') &&
      !github.event.created &&
      !github.event.deleted
    runs-on: ubuntu-latest
    concurrency:
      group: release
      queue: max
    permissions:
      contents: write
      id-token: write
    outputs:
      released: ${{ steps.release.outputs.released }}
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - name: find the merged release
        id: release
        run: |
          set -euo pipefail
          # `/refresh` also moves the release branch, but adds no release record.
          for record in $(git diff-tree --no-commit-id --name-only -r --diff-filter=A HEAD^1 HEAD -- '.monochange/releases/*/release.json'); do
            if jq -e 'has("synced_from_commit") | not' "$record" >/dev/null; then
              echo "released=true" >> "$GITHUB_OUTPUT"
            fi
          done
      - if: steps.release.outputs.released
        run: npm install --global @monochange/cli
      - name: tag and publish
        if: steps.release.outputs.released
        run: |
          set -euo pipefail
          git config user.name "github-actions[bot]"
          git config user.email "41898283+github-actions[bot]@users.noreply.github.com"
          monochange step tag-release --from HEAD
          monochange publish packages
          monochange step publish-release
        env:
          GITHUB_TOKEN: ${{ github.token }}

  # Copy the published release back to `main`.
  sync:
    needs: publish
    if: needs.publish.outputs.released
    runs-on: ubuntu-latest
    concurrency:
      group: sync-release
    permissions:
      contents: write
      pull-requests: write
    steps:
      - uses: actions/checkout@v5
        with:
          ref: main
          fetch-depth: 0
      - run: npm install --global @monochange/cli
      - name: set the git identity for the sync commit
        run: |
          git config user.name "github-actions[bot]"
          git config user.email "41898283+github-actions[bot]@users.noreply.github.com"
      - run: monochange step open-sync-request
        env:
          GITHUB_TOKEN: ${{ github.token }}
```

- **Prepare, commit, and open in one command.** `monochange step open-release-request` fails unless a release was prepared first. `CommitRelease` writes the release record, and `tag-release` cannot find a release without it.
- **`source_commit = "head"`** is there because the `cut` job is itself a check on the commit that was pushed. The default, `"latest_green"`, would skip that commit while the job runs, and cut from an older one without the new changeset. If no recent commit is green, the job stops with an error.
- **Pull requests opened with `GITHUB_TOKEN`** need a maintainer to [approve their workflow runs](https://docs.github.com/en/actions/concepts/security/github_token). To run their checks without approval, use the [monochange GitHub App](./github-app.md), or a GitHub App or personal access token instead of `github.token`.

### Concurrency groups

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

---

## Automatic suggestions in `monochange.dev`

When your repositories are connected to the monochange GitHub App, `monochange.dev` monitors merge velocity across every rolling 24-hour window. If any repository merges **more than 1 pull request every 10 minutes on average for at least an hour** (7 or more merged PRs inside any 60-minute window) and is not yet using `strategy = "cut"`, your `/dashboard` surfaces a recommendation card with two options:

1. **Open setup PR**: creates a ready-to-review pull request (`monochange/enable-release-cuts`) that patches `monochange.toml` and adds `.github/workflows/release-cut.yml` automatically.
2. **Copy prompt for agent**: copies a repository-specific setup prompt you can paste directly into Claude Code, Cursor, Codex, or any coding agent.

## Copy-paste prompt for your coding agent

To have a coding agent configure frozen release cuts for your repository, paste this prompt:

```text
Configure monochange's frozen release cut workflow (`strategy = "cut"`) for this repository.

1. Update `monochange.toml` to enable `[source.releases]` (`branches = ["release/*"]`), `[source.pull_requests]` (`strategy = "cut"`), `[source.pull_requests.cut]` (`branch_template = "release/{{ cut_id }}"`, `trigger = "sticky"`, `source_commit = "head"`, `refresh_command = "/refresh"`, `status_banner = true`, `retention = "delete"`), and `[source.pull_requests.sync]` (`mode = "semantic_pr"`, or `"merge_pr"` if this repo uses merge commits and wants tags in `git log main`).
2. Add a `[cli.release-pr]` command with the steps `PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest`, and `refresh` and `from` inputs.
3. Add or update `.github/workflows/release-cut.yml` from the workflow in https://monochange.dev/book/guide/16-frozen-release-cuts. Keep its three jobs (`cut`, `publish`, `sync`) and their concurrency groups.
4. Preserve all existing package/group definitions, lockfile commands, and publish steps.
5. Verify with `monochange step validate` and `monochange preview --diff`.
```
