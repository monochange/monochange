# Trusted publishing

monochange publishing settings can opt packages into trusted/OIDC publishing where supported.

```toml
[ecosystems.npm.publish]
trusted_publishing = true

[package."@acme/api".publish]
enabled = true
mode = "builtin"
registry = "npm"
trusted_publishing = true
```

Use a table when the trust context needs explicit repository/workflow/environment metadata:

```toml
[package."@acme/api".publish.trusted_publishing]
enabled = true
mode = "preferred"
repository = "acme/widgets"
workflow = "publish.yml"
environment = "npm"
```

`publish.trusted_publishing.mode` supports both publishing paths from one configuration:

- `mode = "required"` (default) fails any local or manual publish; trusted publishing is the only allowed path.
- `mode = "preferred"` uses trusted publishing when a verifiable CI identity is detected and falls back to local registry credentials otherwise, so `monochange run publish` works from a maintainer machine while CI still verifies the repository, workflow, and environment.

Registry support and setup requirements vary. Treat trusted-publishing setup as a registry-side operation that may require a human maintainer. Agents should generate configuration and workflow code, but should not use local credentials or perform registry-side changes unless explicitly authorized and allowed by project policy.

## Strict crates.io trusted-publisher verification

`monochange publish readiness --require-trusted-publisher` (step input `require_trusted_publisher = true`) verifies the registry-side GitHub trusted-publisher record for every trust-enabled crates.io package in the selected release. It compares repository owner, repository name, workflow filename, and environment against the intended identity from `publish.trusted_publishing` and `[source]`; it never uses the current pull request runner's `GITHUB_REPOSITORY`, `GITHUB_WORKFLOW_REF`, or `GITHUB_JOB`, so set `publish.trusted_publishing.workflow` (and `environment` when used) explicitly. Packages with trusted publishing disabled are `not_required`; enabled trust on other registries is unsupported and blocks.

Set `CARGO_REGISTRY_TOKEN` to a dedicated crates.io API token scoped to the `trusted_publishing` endpoint and the checked crates. That endpoint scope is privileged because it can manage publisher records, so treat the token as a secret and do not assume a read-only token scope exists. The check sends it only to the fixed first-party `https://crates.io/api/v1/trusted_publishing/github_configs` HTTPS endpoint, refuses redirects, ignores registry endpoint environment overrides, paces requests at one per second, and never includes the token or response bodies in logs or diagnostics. The response must identify the queried crate in its `crate` field; missing, mismatched, malformed, unsupported, or failed records all fail closed. Keep trusted publishing enabled if you use another registry: omit the strict flag or verify that registry's publisher separately instead of disabling trust to satisfy this check. Add `--require-published` to require an existing published version (`0.0.0` counts) for every selected package independent of trust.

Strict readiness resolves the configured publisher identity and validates the configured workflow file on disk without needing the current runner's OIDC identity or current workflow to match the publish workflow. It can be a required release pull request check only in a trusted same-repository release PR context from trusted automation, with a protected environment secret and branch protection preventing untrusted workflow or code changes; never expose the token to arbitrary pull request code, fork pull requests, or untrusted `pull_request_target` checkouts. Strict readiness exits nonzero when blocked (including with `--format json`) while still printing the report and writing `--output`. It still performs the normal publish dry run, which can execute package build scripts from the selected release tree. The dry run does not forward registry credential environment variables to subprocesses.

## pub.dev requires a tag run ref

pub.dev validates the run ref inside the GitHub OIDC token for every publish, including `workflow_dispatch` runs: the ref must be `refs/tags/<tag-pattern>`, where `<tag-pattern>` is configured in the package's pub.dev admin and contains `{{version}}` matching the published version. The "Enable publishing from `workflow_dispatch` events" checkbox on pub.dev only allows the event name; a workflow dispatched on a branch (`refs/heads/*`) is always rejected with "publishing is only allowed from 'tag' refType".

To publish through `workflow_dispatch`, push the release tag first and dispatch the workflow on that tag so the run's ref is the tag:

```sh
git push origin refs/tags/<package>-v<version>
gh workflow run publish.yml --ref <package>-v<version>
```

A single run ref authorizes only packages whose pub.dev tag pattern and version match it, so in a monorepo each dart package version needs its own tagged dispatch (or a shared pattern when versions move together). `monochange publish packages` applies the rule before minting any token. A trusted pub.dev package that the run cannot upload (another ref, a branch, an event other than `push` or `workflow_dispatch`, or no `GITHUB_REF`) is marked `deferred_to_tag`, and `deferred_to` names the `reason`, the tag, and the `gh workflow run` command that publishes it. When a release has a trusted pub.dev package, monochange gives each package of the release to exactly one run on the release's tags: a trusted pub.dev package to the run on its own tag, and every other package to the run on the primary tag (without one, to its own tag or the first tag no trusted pub.dev package uses). Runs on the release's other tags mark the package `skipped_out_of_scope` and name the run that publishes it, so the publish workflow must start one run for every tag the release creates. Runs on branches and on tags the release does not create publish everything but the trusted pub.dev packages. A `wrong_event` or `unknown_ref` deferral ends the run with a warning, because no run of that workflow can publish the package until the workflow is fixed. A non-empty `PUB_TOKEN` bypasses the policy; set `publish.trusted_publishing = false` for such a package so `monochange step validate` stops requiring a release tag.
