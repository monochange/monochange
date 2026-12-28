# Multi-package publishing

monochange can coordinate package publication after a release record exists. Publishing settings live in `[ecosystems.<name>.publish]` and `[package.<id>.publish]`.

Treat publishing as a separate phase from release preparation. Release preparation decides which versions should exist and records that decision; publishing checks registry state, handles first-time placeholder setup when needed, and then publishes only the packages selected by the release record and readiness artifacts.

## Recommended flow

1. Prepare and commit a release so a release record exists.
2. Run `monochange publish readiness --from HEAD --output .monochange/local/readiness.json`.
3. Run `monochange publish placeholder` when first-time packages are missing from registries, then re-run readiness.
4. Run `monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json --format json` and `monochange publish packages --output .monochange/local/publish-result.json` (or the repository's configured publish workflow).
5. Retain output artifacts under `.monochange/local/` (or CI job artifacts) so failed publishes can be resumed with `--resume`.

In a workspace with `[cohort.*]`, readiness also checks that every version a released package requires from another cohort is on its registry. It warns by default. Pass `--cross-cohort-dependencies block` (step input `cross_cohort_dependencies = "block"`) to block those packages, then check that the JSON `status` is `ready` before publishing: the command exits successfully either way. A failed registry lookup blocks as well; rerun readiness instead of switching back to `warn`.

Opt-in strict checks are also available: `--require-published` (step input `require_published = true`) requires every selected package to have any published registry version, including `0.0.0`, on npm, crates.io, or pub.dev, independent of trusted publishing. `--require-trusted-publisher` (step input `require_trusted_publisher = true`) checks trust-enabled crates.io packages against their registry-side GitHub trusted-publisher record (repository owner, repository name, workflow filename, and environment) using the intended publish identity from `publish.trusted_publishing` and `[source]`, never the current pull request runner's OIDC identity, and validates the configured publish workflow file on disk. It needs a dedicated scoped `CARGO_REGISTRY_TOKEN` (`trusted_publishing` is a privileged endpoint scope, not a read-only scope), calls only the fixed first-party crates.io HTTPS endpoint without redirects, paces requests at 1/s, and fails closed for unsupported registries, missing or mismatched `crate` records, missing credentials, and lookup failures. Keep trusted publishing enabled on other registries and omit the strict flag or verify that registry separately. Either flag makes blocked readiness exit nonzero while still printing the report (including JSON) and writing `--output`. Run strict readiness only in trusted workflows on trusted release trees because the dry run can execute package build scripts; as a required release PR check, restrict it to trusted same-repository release PRs from trusted automation inside a protected environment with branch protections, and never expose the token to arbitrary pull request code or fork pull requests. Registry credential environment variables are not forwarded to dry-run subprocesses.

Readiness and publish artifacts are part of the safety model. They make a publish job auditable, let later steps confirm they are operating on the same release record, and help distinguish already-published packages from packages that still need work.

## Dry-run publish checks

<!-- {=publishDryRunChecks} -->

Publishing is the only release phase that cannot be rolled back. A broken release commit is fixed with a follow-up commit, and release tags can be deleted and re-created, but registry publications are permanent: when a multi-package publish fails partway, earlier packages are already live, later packages are missing, and cleanup usually means manual unpublishing or burned version numbers.

Run a dry-run publish check before anything mutates:

```bash
monochange publish packages --dry-run
```

The dry run resolves the same publish set and dependency-aware batches as a real publish, checks each selected version against its registry, and validates the configured publishing flow without mutating any registry. Repositories commonly expose it through a configured workflow command such as `monochange run publish-check` or through a lint script.

Use it at two checkpoints:

1. **A required CI job on every pull request.** Changes that would break publication fail CI instead of merging. This protects the default branch, but the pull request tree is not yet the release tree, so problems that only appear after versions change can still slip through.
2. **A simulated release commit.** In the same pull request, create a local release commit without pushing (`monochange prepare && monochange step commit-release`, or your repository's release workflow), run `monochange publish packages --dry-run` against that tree, then discard the commit. This validates the exact bumped versions, manifests, and changelogs the release will publish, and it is the strongest pre-merge signal.

For compiled ecosystems, also verify packages build from their packaged tarballs (for example `cargo package --workspace`) so a tarball that cannot compile fails CI instead of surfacing during publication.

Keep a dry-run publish check in the release workflow as the final gate before real publication. A problem that slips past CI then fails the release job before tags and hosted releases are created, so the fix is another commit instead of rolling back half-published registries.

<!-- {/publishDryRunChecks} -->

## Configuration pattern

```toml
[ecosystems.npm.publish]
enabled = true
mode = "builtin"
registry = "npm"
trusted_publishing = true

[ecosystems.npm.publish_order]
dependency_fields = ["dependencies", "devDependencies"]

[package."@acme/private-app"]
path = "apps/private"
type = "npm"
publish = { enabled = false }

[package."@acme/custom-registry"]
path = "packages/custom-registry"
type = "npm"
publish = { enabled = true, mode = "external" }
```

Built-in publishing targets canonical public registries. Use external mode for private registries, custom scheduling, or registry-specific orchestration that monochange should not manage.

Prefer ecosystem-level defaults when every public package publishes the same way, then override individual package tables for private packages, custom registries, or packages that need a different trust model.

Publish ordering uses ecosystem-specific dependency fields. npm defaults to `dependencies` and `devDependencies`; add `peerDependencies` or custom package.json fields through `[ecosystems.npm.publish_order].dependency_fields`, or remove `devDependencies` by setting the list to only `dependencies`. Cargo continues to order by `dependencies`, `dev-dependencies`, and `build-dependencies`. Deno uses `dependencies` and `imports`, Dart/Flutter use `dependencies` and `dev_dependencies`, Python uses `dependencies`, and Go uses `require` by default. Opt Python into `optional-dependencies` or `group.dependencies` only when optional extras or Poetry groups should block publish order.

## Safety

- Do not run real publish commands when the user only asked for a preview.
- Run `monochange publish readiness` before package publication.
- Prefer dry-run workflows such as a configured `monochange run publish-check` when available.
- Retain JSON artifacts from readiness, bootstrap, plan, and publish runs.
- Re-run readiness when manifests, lockfiles, publish config, registry auth mode, or package selection changes after an artifact was created.
- Use dry-run or readiness commands for investigation; reserve actual package publication for explicit release operations by an authorized maintainer or CI workflow.
