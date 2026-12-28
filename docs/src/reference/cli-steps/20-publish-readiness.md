# `PublishReadiness`

## What it does

`PublishReadiness` checks package-registry publishing readiness without publishing packages.

Run it from the command line with `monochange publish readiness`. `monochange step publish-readiness` runs the same step with the same inputs and remains supported for compatibility, but prefer `monochange publish readiness` in CI, scripts, and docs.

It reads package publications from a release commit, compares them with the current workspace configuration and target registries, and reports which packages are ready, already published, or unsupported by built-in publishing.

## Why use it

Use `PublishReadiness` as a reviewable preflight before mutating registry state with package publishing.

It is especially useful for:

- CI jobs that should prove a release can publish before credentials are available
- human review of a package-publish plan
- generating a JSON readiness artifact for `PlanPublishRateLimits` in publish mode
- resuming after partial registry publication, because already-published versions are reported as resumable instead of blocking

## Inputs

- `from`: required tag or commit-ish used to locate the release record
- `format`: `text`, `markdown`, or `json`, defaulting to `text`
- `package`: optional repeated package ids used to restrict the report
- `output`: optional path for a JSON readiness artifact
- `cross_cohort_dependencies`: `warn` (default) or `block`; what to do when a version required from another release cohort is not confirmed on its registry. It has no effect without `[cohort.*]`. See [Dependencies on other cohorts](#dependencies-on-other-cohorts)
- `require_published`: default `false`; require every selected package to have at least one published version on its registry, including `0.0.0`. This check is independent of trusted publishing and blocks packages whose existence cannot be verified
- `require_trusted_publisher`: default `false`; for every selected package with trusted publishing enabled, require a crates.io GitHub trusted-publisher record that matches the configured intended GitHub repository, workflow filename, and environment. It requires a scoped `CARGO_REGISTRY_TOKEN` and blocks unsupported registries, mismatches, missing records, and lookup failures

## Prerequisites

`PublishReadiness` needs a release record from `CommitRelease` and any package-registry credentials or local tooling required to perform dry-run existence checks for the selected ecosystems.

`--require-trusted-publisher` also needs `CARGO_REGISTRY_TOKEN` set to a dedicated crates.io API token with the `trusted_publishing` endpoint scope and access to the checked crates. That endpoint scope is privileged because it can manage publisher records, so use a tight crate scope and treat the token as a secret rather than assuming a read-only token scope exists.

## Side effects and outputs

The step is read-only. It may contact registries for existence checks, but it does not publish package artifacts.

When `output` is set, monochange writes a JSON readiness artifact that includes the release record commit, selected packages, package-set fingerprint, publish input fingerprint, the dependency-corrected `publish_order`, per-package trusted-publishing findings, and order findings. Re-run readiness if workspace configuration, manifests, lockfiles, or registry/tooling files change after the artifact was written.

## Strict readiness checks

By default, a blocked report still exits successfully so callers can inspect the artifact and choose their own gate. The strict flags opt into a failing exit without changing that default:

- `--require-published` (step input `require_published = true`) requires every selected package to have any published registry version, including `0.0.0`. It reuses the package-existence probe for npm, crates.io, and pub.dev, independent of trusted publishing. A missing package, a registry that cannot be probed, or a failed lookup blocks the package.
- `--require-trusted-publisher` (step input `require_trusted_publisher = true`) applies only to packages with trusted publishing enabled. It verifies the configured intended GitHub repository, workflow filename, and environment from `publish.trusted_publishing` and `[source]`, validates that the configured workflow file exists under `.github/workflows/`, and requires a matching crates.io GitHub trusted-publisher record from `https://crates.io/api/v1/trusted_publishing/github_configs?crate=<name>`. It never consults the current runner's OIDC identity, `GITHUB_WORKFLOW_REF`, or whether the current workflow matches the publish workflow, so strict readiness can run as a release pull request check. Registry records must contain the queried `crate` field and match the repository owner and name, workflow filename, and environment (including no environment); missing or mismatched crate names must fail closed. Packages with trusted publishing disabled are reported as `not_required`. Enabled trust on any other registry is unsupported and blocks; keep trusted publishing enabled and omit the strict flag or verify that registry's trusted publisher settings separately rather than disabling trust to satisfy this check.

The crates.io lookup sends `CARGO_REGISTRY_TOKEN` only to that fixed first-party HTTPS endpoint, rejects redirects, ignores endpoint environment overrides, and paces requests at one per second. Failure responses never include the token or response bodies. Missing credentials, HTTP errors, malformed or missing `github_configs`, empty records, mismatched `crate` fields, mismatches, unsupported registries, and network failures all fail closed.

When either flag is set and the report status is `blocked`, the command exits nonzero. It still renders the complete report—including JSON—to stdout and writes the `output` artifact before exiting. Each package records its strict results as `published` and `trusted_publisher` objects with `satisfied`, `not_required`, or `blocked` status, and the report records enabled flags as `require_published` and `require_trusted_publisher`.

## Trusted workflow example

Readiness validates publish commands with a dry run, which can execute package build scripts from the selected release tree. Run strict readiness only in a trusted workflow on a trusted release commit or tag, inside a protected environment, with least-privilege permissions. Never expose the crates.io token to arbitrary pull request code or untrusted forks. The readiness check does not forward registry credential environment variables to its dry-run subprocesses; keep the token secret scoped to this trusted job.

```yaml
name: Verify crates.io publish readiness

on:
  push:
    tags:
      - "v*"

permissions:
  contents: read

jobs:
  verify:
    runs-on: ubuntu-latest
    environment: release
    steps:
      - uses: actions/checkout@v6
        with:
          fetch-depth: 0
      - name: Verify published baseline and trusted publishers
        env:
          # Privileged crates.io token scoped to trusted_publishing and the checked crates.
          CARGO_REGISTRY_TOKEN: ${{ secrets.CRATES_IO_TRUSTED_PUBLISHING_TOKEN }}
        run: |
          # Install the monochange CLI for the runner first, for example:
          # npm install --global @monochange/cli
          monochange publish readiness --from HEAD \
            --require-published \
            --require-trusted-publisher \
            --format json \
            --output .monochange/local/readiness.json
```

### Required release pull request check

Strict readiness can be the required status check on a monochange release pull request because it verifies the configured publish workflow file and configured GitHub publisher identity instead of the pull request runner's OIDC identity or workflow file. The check still executes package build scripts during the publish dry run and needs the privileged scoped `CARGO_REGISTRY_TOKEN`, so enable it only for release pull requests from trusted automation in a protected environment:

- Keep the job restricted to same-repository release pull requests from the trusted release bot and release label; fork pull requests and arbitrary contributor branches must not enter the job.
- Store `CARGO_REGISTRY_TOKEN` as a secret on a protected GitHub environment, restrict that environment's deployment branches to release branches, and require reviewer approval. Do not store it as an open repository-wide secret.
- Remember that `pull_request` workflows use workflow files from the pull request branch. Branch protection must keep release pull request branches writable only by trusted automation, and the environment gate must stop unreviewed code from receiving the token.
- Make the `publish-readiness` job a required status check in branch protection. Never expose the token to `pull_request_target` checkout of untrusted PR code, fork pull requests, or workflows that untrusted contributors can edit.

```yaml
name: Verify release PR publish readiness

on:
  pull_request:
    branches: ["release/**"]
    types: [opened, synchronize, reopened, labeled]

permissions:
  contents: read

jobs:
  publish-readiness:
    # Replace this with your trusted release bot identity, branch pattern, and label.
    if: >-
      github.event.pull_request.head.repo.full_name == github.repository &&
      github.event.pull_request.user.login == 'monochange[bot]' &&
      contains(github.event.pull_request.labels.*.name, 'release')
    runs-on: ubuntu-latest
    environment: publish-readiness
    steps:
      - uses: actions/checkout@v6
        with:
          fetch-depth: 0
      - name: Require published baseline and matching crates.io trusted publisher
        env:
          CARGO_REGISTRY_TOKEN: ${{ secrets.CRATES_IO_TRUSTED_PUBLISHING_TOKEN }}
        run: |
          monochange publish readiness --from HEAD \
            --require-published \
            --require-trusted-publisher \
            --format json \
            --output .monochange/local/readiness.json
```

## Trusted publishing checks

For every package with `publish.trusted_publishing = true`, the step verifies the configuration before anything is published:

- the GitHub trust context (repository, workflow, optional environment) resolves from `monochange.toml`, the source configuration, or the CI environment
- the referenced workflow file exists under `.github/workflows/`
- the current environment can verify the CI/OIDC identity when a supported CI provider is detected
- the package exists on npm, crates.io, or pub.dev, because those registries only accept trusted publishing for existing packages; unpublished packages are blocked with guidance to run `monochange publish placeholder` first
- a pub.dev package that publishes with trusted publishing (no `PUB_TOKEN`) gets a release tag, because pub.dev only accepts the upload from a run on `refs/tags/<package tag>`; a package whose releases create no tag is blocked with guidance to set `tag = true` on the package or its group

Findings are recorded per package as `disabled`, `verified`, `manual_verification_required`, or `blocked`. Registry-side trusted publisher entries cannot be read back without registry credentials by default, so existing packages surface as `manual_verification_required` with the registry setup URL instead of a hard block. Network lookup failures also stay non-blocking by default, keeping the step usable offline. Opt into registry-side confirmation with [`--require-trusted-publisher`](#strict-readiness-checks).

In strict mode, readiness instead validates the configured publisher workflow file on disk from `publish.trusted_publishing` and `[source]`. It does not require the current GitHub runner's OIDC identity or require the current workflow to match the publish workflow, which is what makes strict readiness usable as the trusted release pull request gate described above.

## Packages published from another tag

Readiness checks every package in the release, whichever ref the run is on. A trusted pub.dev package that the current run could not upload is still checked, so a readiness artifact from the primary tag covers the packages that publish later from their own tags. `monochange publish packages` decides which packages each run publishes; see [How monochange publishes to pub.dev](../../guide/07-trusted-publishing.md#how-monochange-publishes-to-pubdev).

## Publication order checks

The step validates the planned publish order against the workspace dependency graph, including dev-dependencies, and records it as `publish_order` in the artifact. A package scheduled before one of its workspace dependencies is a blocking order finding. A release record whose recorded publication order differs from the corrected plan is a non-blocking note, because package publishing follows the dependency-corrected order.

## Dependencies on other cohorts

In a workspace with [release cohorts](../../guide/18-release-cohorts.md), a package can be released before the package it needs from another cohort. For every package in the release that is not published yet, the step reads the published dependencies in its manifest and asks the registry of each upstream package whether it serves a version in the required range. Available versions produce no finding. Everything else becomes an order finding with a `kind`:

| `kind`                            | Meaning                                                                                                  | What to do                                                              |
| --------------------------------- | -------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| `upstream_version_missing`        | The registry answered and has no matching version, or the upstream package is private                    | Release and publish the upstream cohort first, then run readiness again |
| `upstream_lookup_failed`          | The registry did not give a usable answer, so the version may or may not be published                    | Run readiness again when the registry responds                          |
| `upstream_requirement_unverified` | The requirement is not a version range, such as a tag or URL, or the package uses a custom registry      | Use a version range, or check the version by hand and run with `warn`   |
| `dependency_blocked`              | With `block` only: the package depends on a package in its own cohort that has one of the findings above | Resolve the finding on that package                                     |

With `warn`, findings are notes and the status does not change. With `block`, each of them blocks its package, and the report status is `blocked`. A failed lookup blocks too, so an outage never passes for a published version.

```toml
[cli.publish-check]
steps = [
	{ type = "PublishReadiness", inputs = { from = "HEAD", cross_cohort_dependencies = "block", output = ".monochange/local/readiness.json" } },
]
```

`monochange publish readiness` exits successfully when the status is `blocked`, so CI must read it:

```bash
monochange publish readiness --from HEAD --cross-cohort-dependencies block --format json | jq --exit-status '.status == "ready"'
```

The artifact records the setting as `cross_cohort_dependencies`. `PlanPublishRateLimits` repeats the check for an artifact written with `block`, plans only packages that are ready in both reports, and fails when none is left. An artifact written with `warn` is not checked again. `monochange publish packages` does not read the artifact, so run it only after the status check, or publish the batches of the plan.

What the check covers:

- Version requirements use the rules of the package's ecosystem: caret and tilde ranges, npm `workspace:` protocols, PEP 440 specifiers, and exact Go module versions. Versions yanked from crates.io, PyPI, or JSR and versions retracted on pub.dev do not count.
- Development dependencies are not checked.
- Requests carry no credentials. A package that needs a login looks unpublished.
- Each upstream package is requested once per run.
- Versions of an upstream package that is part of the same release record still have to be on the registry.
- Swift, CocoaPods, and Gradle dependencies, and bare Deno workspace imports that name no version, are not read from manifests and produce no finding.

## Example

```bash
monochange publish readiness --from HEAD
monochange publish readiness --from HEAD --cross-cohort-dependencies block
monochange publish readiness --from HEAD --require-published --require-trusted-publisher --output .monochange/local/readiness.json
monochange publish readiness --from HEAD --output .monochange/local/readiness.json
monochange publish readiness --from v1.2.3 --package core --format json
```

A readiness-backed rate-limit plan can then consume the artifact:

```bash
monochange step plan-publish-rate-limits --mode publish --readiness .monochange/local/readiness.json
```
