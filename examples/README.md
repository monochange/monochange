# monochange examples

Complete, runnable, repo-shaped example workspaces demonstrating `monochange` configurations, linting policies, multi-stream release notes, frozen release cuts, release cohorts, conditional CI gating, and CI workflows.

Every example in this directory is validated end to end by [`./validate-examples.sh`](./validate-examples.sh) (`monochange format --check`, `monochange step validate`, `monochange check`, `monochange next --format json`, and `monochange preview --diff`, with `--cohort all` for a workspace with release cohorts).

## Example tracks

- [github-npm-quickstart](./github-npm-quickstart/README.md): pnpm workspace on GitHub Actions with built-in npm OIDC publishing, changeset policy, and manifest linting
- [github-cargo-quickstart](./github-cargo-quickstart/README.md): grouped Cargo workspace on GitHub Actions with external crates.io OIDC publishing
- [mixed-workspace](./mixed-workspace/README.md): polyglot Cargo + npm monorepo sharing a synchronized `[group.sdk]` version and tag
- [frozen-release-cuts](./frozen-release-cuts/README.md): high-velocity Cargo workspace combining frozen release cuts (`strategy = "cut"`), multi-stream JSON release notes, and `[ci]` conditional CI gating
- [release-cohorts](./release-cohorts/README.md): Cargo and npm workspace with a separate release pull request for the backend (frozen cuts), the frontend, and an SDK group (`[cohort.<id>]`)
- [gitlab-external-publish](./gitlab-external-publish/README.md): GitLab CI pipeline pairing `monochange` planning and tagging with an external publish script (`mode = "external"`)
- [public-packages-placeholder-publish](./public-packages-placeholder-publish/README.md): bootstrapping first-time Cargo and npm package names with placeholder READMEs ahead of trusted-publishing enrollment
- [internal-only-workspace](./internal-only-workspace/README.md): internal versioning, changelogs, and manifest linting with registry publishing disabled
- [release-pr-workflow](./release-pr-workflow/README.md): rolling release PR automation using the hosted `monochange` GitHub App backend (`hosted-release`)

## Running validation locally

```bash
./examples/validate-examples.sh
```

Set `MONOCHANGE_BIN` to point at an already-built `monochange` binary to skip recompiling:

```bash
MONOCHANGE_BIN=$PWD/target/debug/monochange ./examples/validate-examples.sh
```
