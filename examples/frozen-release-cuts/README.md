# Frozen release cuts, multi-stream notes, and conditional CI

This example combines three advanced `monochange` capabilities in one high-velocity Cargo workspace:

1. **Frozen release cuts (`strategy = "cut"`)**: decouples shipping from continuous merges on `main` and syncs release bookkeeping back asynchronously via `monochange/sync-release`.
2. **Multi-stream release notes**: separates developer notes (`core` in `default`) from product JSON release notes (`app` in `user`, rendered via `monochange notes --output user_json --target app`).
3. **Conditional CI gatekeeper (`[ci]`)**: skips unaffected test jobs using the workspace dependency graph while failing safe on errors (`--on-error run-all`).

## Recommended validation flow

```bash
monochange format --check
monochange step validate
monochange check
monochange next --format json
monochange notes --output user_json --target app
monochange preview --diff
monochange ci check --workflow .github/workflows/ci.yml
```

## The release workflow

[`.github/workflows/release-cut.yml`](./.github/workflows/release-cut.yml) is the workflow that monochange.dev adds when it sets up frozen release cuts. It opens a cut, cuts again on `/refresh`, and tags, releases, and syncs a merged cut.

Before you copy it:

- Use a `monochange/actions` release that includes [the fix for `release-pr`](https://github.com/monochange/actions/pull/188). v0.12.7 and earlier cannot open a cut.
- Allow GitHub Actions to create pull requests in the repository's Actions settings.
- To merge sync pull requests automatically, turn on **Allow auto-merge** in the repository settings and set `auto_merge = true` in `[source.pull_requests.sync]`.
- To publish to package registries too, set `publish-packages: true` on the `post-merge-release` step and set up the credentials.
