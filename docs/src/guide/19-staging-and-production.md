# Deploy every merge to staging, and graduate releases to production

For an app, merging a change and releasing it can be two decisions. Every merge to `main` goes to staging. When you like what staging runs, you **graduate** that commit to production. `main` keeps moving, and nothing that was merged later slips into the release.

This guide builds that from three workflows and one command. It uses [frozen release cuts](./16-frozen-release-cuts.md), which explains the branches and the sync in depth.

## When to use this

| You want                                                               | Use                                                                                     |
| ---------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| A person picks a commit that staging ran, and only that goes live      | This guide                                                                              |
| Every pending change is released together, by merging one pull request | The [release pull request](./13-ci-and-publishing.md), the default                      |
| Packages for a registry, from a `main` that moves faster than its CI   | [Frozen release cuts](./16-frozen-release-cuts.md)                                      |
| The backend and the frontend go live at different times                | [Release cohorts](./18-release-cohorts.md). Each cohort can graduate releases like this |

## What happens

```text
main             A ───► B ───► C ───► D ───► E ───► sync
                 │      │      │      │      │       ▲
staging          A      B      C      D      E       │ 5. version and changelog
                               │                     │
                               │ 1. graduate C       │
release/v1.3.0                 C ──► release ────────┘
                                 2. PR  │ 3. merge: tag v1.3.0
                                        ▼
production                           v1.3.0 (4. the code of C)
```

1. Someone runs the **graduate** workflow. It takes the newest commit that staging ran, or the one they name.
2. monochange freezes that commit as `release/v1.3.0` and opens a pull request into it. The diff is only the version, the changelog, and the release record.
3. Merging that pull request tags the release.
4. The production workflow checks that staging ran the code, then deploys the tag.
5. A second pull request brings the version and the changelog back to `main`.

## Configure monochange

Turn off publishing for the app, because nothing of it goes to a registry:

```toml
[package.shop]
path = "."
type = "npm"
changelog = "CHANGELOG.md"
tag = true
release = true
version_format = "primary"
publish = { enabled = false }
```

Then set up the cuts and the `graduate` command:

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

Try it without changing anything:

```bash
monochange run graduate --from "$(git rev-parse HEAD)" --dry-run
```

## Workflow 1: deploy every merge to staging

After each deployment, the workflow records a [commit status](https://docs.github.com/en/rest/commits/statuses) named `staging`. That status is how the other two workflows know what staging ran.

```yaml
name: deploy staging

on:
  push:
    branches: [main]

permissions: {}

jobs:
  deploy:
    runs-on: ubuntu-latest
    environment: staging
    concurrency:
      group: staging
    permissions:
      contents: read
      statuses: write
    steps:
      - uses: actions/checkout@v5
      - run: ./deploy.sh staging # your deployment
      - name: record that staging ran this commit
        run: |
          gh api "repos/$GITHUB_REPOSITORY/statuses/$GITHUB_SHA" \
            -f context=staging -f state=success -f description="Deployed to staging"
        env:
          GH_TOKEN: ${{ github.token }}
```

- **Test first.** If your tests run on `main`, make this the last job of that workflow, with `needs: test`.
- **Not every commit gets a status.** When merges come faster than deployments, GitHub drops the waiting run for a newer one. You can still graduate the newer commit, which contains the older ones.

## Workflow 2: graduate a commit

The jobs `cut` and `sync` use the [monochange GitHub App](./github-app.md). It writes verified commits, and the checks of its pull requests run by themselves.

```yaml
name: graduate

on:
  workflow_dispatch:
    inputs:
      commit:
        description: Commit of main to release. Leave empty for the newest one staging ran
        type: string
        default: ""
      refresh:
        description: Cut the open release again
        type: boolean
        default: false
  push:
    branches: ["release/**"]

permissions: {}

jobs:
  # Freeze a commit that staging ran, and open its release pull request.
  cut:
    if: github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'
    runs-on: ubuntu-latest
    concurrency:
      group: release
      queue: max
    permissions:
      contents: write
      id-token: write
      pull-requests: read
      statuses: read
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - name: find the commit that staging ran
        run: |
          set -euo pipefail
          staging_ran() {
            local state
            # No answer is not a "no": that would release an older commit.
            if ! state="$(gh api "repos/$GITHUB_REPOSITORY/commits/$1/status?per_page=100" \
              --jq '.statuses[] | select(.context == "staging").state')"; then
              echo "::error::GitHub did not say whether staging ran $1"
              exit 1
            fi
            [[ "$state" == success ]]
          }
          if [[ -n "$COMMIT" ]]; then
            commit="$(git rev-parse --verify --end-of-options "$COMMIT^{commit}")"
            git merge-base --is-ancestor "$commit" origin/main || commit=""
          else
            commit=""
            for candidate in $(git rev-list --first-parent --max-count=50 origin/main); do
              if staging_ran "$candidate"; then
                commit="$candidate"
                break
              fi
            done
          fi
          if [[ -z "$commit" ]] || ! staging_ran "$commit"; then
            echo "::error::not a commit of main that staging ran: ${COMMIT:-the last 50}"
            exit 1
          fi
          echo "RELEASE_COMMIT=$commit" >> "$GITHUB_ENV"
        env:
          COMMIT: ${{ inputs.commit }}
          GH_TOKEN: ${{ github.token }}
      - run: npm install --global @monochange/cli
      - name: open the release pull request
        run: monochange run graduate --from "$RELEASE_COMMIT" ${REFRESH:+--refresh}
        env:
          MONOCHANGE_RELEASE_BACKEND: hosted
          REFRESH: ${{ inputs.refresh && 'true' || '' }}
          GH_TOKEN: ${{ github.token }}
          GITHUB_TOKEN: ${{ github.token }}

  # Tag a merged release, and start its deployment.
  release:
    # Skip the push that creates a release branch and the one that deletes it.
    if: github.event_name == 'push' && !github.event.created && !github.event.deleted
    runs-on: ubuntu-latest
    concurrency:
      group: release
      queue: max
    permissions:
      actions: write
      contents: write
    outputs:
      released: ${{ steps.merged.outputs.released }}
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - name: find the merged release
        id: merged
        run: |
          set -euo pipefail
          # Cutting again also moves the branch, but to a commit of `main`.
          if git merge-base --is-ancestor HEAD origin/main; then
            echo "no release was merged"
          else
            echo "released=true" >> "$GITHUB_OUTPUT"
          fi
      - if: steps.merged.outputs.released
        run: npm install --global @monochange/cli
      - name: tag the release and deploy it
        if: steps.merged.outputs.released
        run: |
          set -euo pipefail
          git config user.name "github-actions[bot]"
          git config user.email "41898283+github-actions[bot]@users.noreply.github.com"
          tag="$(monochange step tag-release --from HEAD --format json --jq .tags.shop)"
          monochange step publish-release
          gh workflow run deploy-production.yml --ref main -f tag="$tag"
        env:
          GH_TOKEN: ${{ github.token }}
          GITHUB_TOKEN: ${{ github.token }}

  # Bring the version and the changelog back to `main`.
  sync:
    needs: release
    if: needs.release.outputs.released
    runs-on: ubuntu-latest
    concurrency:
      group: sync-release
    permissions:
      contents: write
      id-token: write
      pull-requests: read
    steps:
      - uses: actions/checkout@v5
        with:
          ref: main
          fetch-depth: 0
      - run: npm install --global @monochange/cli
      - run: monochange step open-sync-request
        env:
          MONOCHANGE_RELEASE_BACKEND: hosted
          GH_TOKEN: ${{ github.token }}
          GITHUB_TOKEN: ${{ github.token }}
```

Replace `shop` in `.tags.shop` with the id of your package or group.

## Workflow 3: deploy a release to production

This workflow always runs from `main`, so a release branch cannot change it. It has no secrets until the check has passed.

```yaml
name: deploy production
run-name: deploy ${{ inputs.tag }} to production

on:
  workflow_dispatch:
    inputs:
      tag:
        description: Release to deploy. An older one rolls production back
        type: string
        required: true

permissions: {}

jobs:
  check:
    runs-on: ubuntu-latest
    permissions:
      contents: read
      statuses: read
    outputs:
      commit: ${{ steps.release.outputs.commit }}
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
          persist-credentials: false
      - run: npm install --global @monochange/cli
      - name: check that staging ran this code
        id: release
        run: |
          set -euo pipefail
          commit="$(git rev-parse --verify --end-of-options "refs/tags/$TAG^{commit}")"
          source="$(monochange step release-record --from "$commit" --format json --jq .record.cut_base_commit)"
          git merge-base --is-ancestor "$source" origin/main
          state="$(gh api "repos/$GITHUB_REPOSITORY/commits/$source/status?per_page=100" \
            --jq '.statuses[] | select(.context == "staging").state')"
          if [[ "$state" != success ]]; then
            echo "::error::staging never ran $source, the commit of $TAG"
            exit 1
          fi
          # A release may only add its version and notes to what staging ran.
          other="$(git diff --name-only "$source" "$commit" | grep -vxE "$RELEASE_FILES" || true)"
          if [[ -n "$other" ]]; then
            echo "::error::$TAG also changes: ${other//$'\n'/, }"
            exit 1
          fi
          echo "commit=$commit" >> "$GITHUB_OUTPUT"
        env:
          TAG: ${{ inputs.tag }}
          RELEASE_FILES: '(\.changeset|\.monochange)/.+|CHANGELOG\.md|package\.json'
          GH_TOKEN: ${{ github.token }}

  deploy:
    needs: check
    if: github.ref == 'refs/heads/main'
    runs-on: ubuntu-latest
    environment: production
    concurrency:
      group: production
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@v5
        with:
          ref: ${{ needs.check.outputs.commit }}
      - run: ./deploy.sh production # your deployment
```

- **List your own files in `RELEASE_FILES`:** every manifest, lockfile, and changelog that a release changes. The dry run above prints them.
- **To roll back,** run this workflow with an older tag. Check first that the older version can work with the current database.

## Set up GitHub

1. Install the [monochange GitHub App](./github-app.md) for the repository.
2. Create the [environments](https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments) `staging` and `production`. Limit both to the branch `main`, and store each one's secrets in the environment, not in the repository.
3. For a second approval, add required reviewers to `production`. Without them, merging the release pull request is the approval.

Then rehearse the whole path once with a small change, before a release matters.

## Release without committed changesets

If your team does not write changesets, generate them when you graduate, for example from the titles of the merged pull requests. monochange releases uncommitted changesets too, but only when the commit you release is checked out. Add this before the release pull request is opened:

```bash
git checkout --detach "$RELEASE_COMMIT"
./write-changesets.sh # writes .changeset/*.md for everything since the last tag
```

## Rules that are easy to miss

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

## Copy-paste prompt for your coding agent

```text
Set up staging and production releases with monochange in this repository: every merge to `main` deploys to staging, and a person graduates a commit that staging ran to production.

1. Read https://monochange.dev/book/guide/19-staging-and-production and follow it. Keep its three workflows, their permissions, and their concurrency groups.
2. Find out how this repository deploys today. Reuse that for `./deploy.sh staging` and `./deploy.sh production`.
3. Set `RELEASE_FILES` to exactly the files that `monochange run graduate --from "$(git rev-parse HEAD)" --dry-run` lists.
4. Look for checks that expect release tags on `main`, and for workflows that start on a pushed tag. Neither works for a graduated release.
5. Verify with `monochange step validate` and the dry run. Do not start a deployment or publish a release. Tell me which GitHub settings and secrets I still have to add.
```
