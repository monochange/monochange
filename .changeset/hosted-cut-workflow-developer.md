---
monochange_app: fix
---

# Fix the release workflow in release-cut setup pull requests

The setup pull request adds a `.github/workflows/release-cut.yml` that works with the `release-pr` and `post-merge-release` variants of `monochange/actions`. `examples/frozen-release-cuts` now contains the same workflow.

If you merged an earlier setup pull request, replace the workflow with the [current one](https://github.com/monochange/monochange/blob/main/examples/frozen-release-cuts/.github/workflows/release-cut.yml), or make these changes:

- **Token:** pass `github-token`. The old workflow passed `token`, which the action ignores, so pull requests were opened with the default token even if you set the `MONOCHANGE_GITHUB_TOKEN` secret.

  ```yaml
  # Before
  token: ${{ secrets.MONOCHANGE_GITHUB_TOKEN || secrets.GITHUB_TOKEN }}

  # After
  github-token: ${{ secrets.MONOCHANGE_GITHUB_TOKEN || github.token }}
  ```

- **Concurrency:** give the `cut` and `publish` jobs the same group. Without it, a new cut can overwrite a merged one before it is tagged.

  ```yaml
  concurrency:
    group: release
    queue: max
  ```

- **Branches:** run on `release/**`. `release/*` misses branches with another slash in their name.
- **Permissions:** add `checks: read` and `statuses: read`, which `source_commit = "latest_green"` needs to find a green commit.

The workflow needs a `monochange/actions` release that includes [the fix for `release-pr`](https://github.com/monochange/actions/pull/188). Older versions, including v0.12.7, fail because they don't prepare the release first.

It creates the tags and the GitHub release. To publish to package registries too, set `publish-packages: true` on the `post-merge-release` step.
