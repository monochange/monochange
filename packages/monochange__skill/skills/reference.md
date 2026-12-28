# monochange reference

monochange produces versioned packages from a monorepo. It connects package discovery, changeset intent, version planning, changelog rendering, versioned file updates, release records, source-provider releases, and package publishing workflows.

## Operating model

1. `monochange.toml` declares package ids, groups, ecosystems, versioned files, publishing settings, lints, and custom CLI workflows.
2. `.changeset/*.md` files declare release intent.
3. `PrepareRelease` computes package/group versions, updates files, and emits release-plan data.
4. Follow-up steps can commit, open release requests, tag releases, publish provider releases, publish package artifacts, and comment on issues.

Release records and prerelease state under `.monochange/` are committed release state, not local scratch space. Only `.monochange/local/` may be gitignored; never add `.monochange/` as a whole to `.gitignore`, because `CommitRelease`, `publish-readiness`, `tag-release`, and provider release automation read `.monochange/releases/<id>/release.json` from git history and ignoring them makes releases unpublishable. monochange adds `.monochange/local/` to `.git/info/exclude` on its own when it writes a local artifact.

## Inspecting a repository

```bash
monochange help
monochange step validate
monochange check
monochange config
monochange discover --format json
```

If a repository defines user workflows, `monochange help` will show them under user-defined commands. The monochange repo defines `change`, `publish-check`, and `release`; those are configuration-defined, not universal built-ins.

## Version planning flow

```bash
monochange step validate
monochange discover --format json
monochange diagnose --format json
monochange preview --format json
```

The short commands are aliases for `monochange step discover`, `monochange step diagnose-changesets`, and `monochange step prepare-release --dry-run`; see [commands.md](commands.md#top-level-step-aliases). If the repository defines a configured release workflow, prefer it for local maintainer flows:

```bash
monochange run release --dry-run --format json
monochange run release --dry-run --diff
```

## Release mutation flow

A safe release workflow usually does this:

1. Validate and lint (`monochange step validate`, `monochange check`).
2. Preview versioned files (`PrepareRelease` dry-run).
3. Apply `PrepareRelease` for real.
4. Run configured lockfile/schema/format commands.
5. Commit release changes with `CommitRelease`.
6. Open a release request or tag/publish from the release record.

Do not skip review before commit, tag, provider-release, or package-publish steps.

## Package publishing flow

Built-in package publishing is release-record oriented. Store transient readiness and publish artifacts under `.monochange/local/`:

```bash
monochange publish readiness --from HEAD --output .monochange/local/readiness.json
monochange publish placeholder
monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json --format json
monochange publish packages --output .monochange/local/publish-result.json
```

Prefer `monochange publish readiness`, `monochange publish placeholder`, and `monochange publish packages` over `monochange step publish-readiness`, `monochange step placeholder-publish`, and `monochange step publish-packages`; both spellings run the exact same steps. `monochange step plan-publish-rate-limits` has no short alias.

For a stricter release gate, add `--require-published` and `--require-trusted-publisher` (step inputs `require_published = true` and `require_trusted_publisher = true`). They require the published registry baseline (including `0.0.0`) and a matching crates.io GitHub trusted-publisher record for trust-enabled packages, using the configured publish identity and configured workflow file rather than the runner's OIDC identity. The trusted-publisher check needs a dedicated scoped `CARGO_REGISTRY_TOKEN`; `trusted_publishing` is a privileged endpoint scope, so do not assume a read-only token scope exists. Both flags exit nonzero when blocked while keeping the report and artifact. Run strict readiness only in trusted workflows on trusted release trees because the dry run can execute package build scripts; as a required release PR check, restrict it to trusted same-repository release PRs from trusted automation in a protected environment with branch protections, and never expose credentials to arbitrary pull request code or fork PRs. Keep trusted publishing enabled on unsupported registries rather than disabling it to satisfy the check. See [trusted-publishing.md](./trusted-publishing.md) for the credential, rate-limit, and workflow rules.

Use `mode = "external"` for private registries or custom CI publication pipelines.

### Require the whole release to be ready

<!-- {=publishWholeReleaseGate} -->

Run this gate in CI after the release commit and before any publish step. It does not publish anything.

```bash
set -euo pipefail

mkdir -p .monochange/local
readiness=.monochange/local/readiness.json
plan=.monochange/local/publish-plan.json

monochange publish readiness --from HEAD --cross-cohort-dependencies block --format json --output "$readiness"
jq -e '.status == "ready"' "$readiness" >/dev/null
monochange step plan-publish-rate-limits --mode publish --readiness "$readiness" --format json > "$plan"
```

Omit `--package` from both commands to cover every package in the recorded release. The saved report tells the planner which packages are approved, so do not keep a second package list.

Always check the top-level `status`, because `monochange publish readiness` can succeed when the status is `blocked`. Upstream versions missing from their registry, failed registry lookups, and packages with `mode = "external"` all block the release. A check for one kind of finding lets the others through.

This gate is stricter than the planner on purpose. The planner checks readiness again and keeps only packages that are ready in both the saved and the fresh report, so on its own it can plan the ready part of a blocked release. Without `--cross-cohort-dependencies block`, unconfirmed versions from other cohorts are only warnings.

<!-- {/publishWholeReleaseGate} -->

## Frozen release cuts, CI gatekeeper, and feedback

- **Frozen release cuts (`strategy = "cut"`)**: isolate shipping from continuous merges on `main`, then sync bookkeeping back with `monochange step sync-release` / `monochange step open-sync-request`. See [release-workflows.md](./release-workflows.md).
- **Conditional CI gatekeeper (`monochange ci`)**: skip unaffected CI jobs safely using workspace dependency graphs and optional decision models, validated with `monochange ci check`. See [ci-gatekeeper.md](./ci-gatekeeper.md).
- **Product feedback SDKs & connected worker**: web widget/client/iframe (`@monochange/feedback`), React Native, Flutter, and `@monochange/feedback-worker`. See [feedback.md](./feedback.md).

## MCP and offline skill usage

Run `monochange mcp` to expose 12 structured JSON tools over stdio (11 read-only/dry-run plus `monochange_change`). See [mcp.md](./mcp.md) for tool parameters, the `skip_cli_snapshots` caveat, and MCP vs. CLI best practices. When an external skill directory is not mounted, run `monochange skill` and `monochange skill read <topic>` directly from the CLI.
