# Publish rate-limit planning

`monochange step plan-publish-rate-limits` previews package-registry publish work against monochange's built-in ecosystem rate-limit metadata.

```bash
monochange publish readiness --from HEAD --output .monochange/local/readiness.json
monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json --format json
monochange step plan-publish-rate-limits --mode placeholder --format json
monochange step plan-publish-rate-limits --ci github-actions
```

The report includes:

- registry windows grouped by publish operation
- the number of pending package publishes per registry
- whether the work fits in a single rate-limit window
- how many batches are required when it does not fit
- a provider-agnostic batch schedule with package ids per batch
- evidence links and confidence levels for the built-in limits

`monochange step plan-publish-rate-limits` only counts package versions that are still missing from their registries. If you rerun a release after some packages were already published, the remaining batches shrink automatically. When you pass `--readiness <path>`, the plan first validates that the readiness artifact covers the current release record, selected package set, and publish input fingerprint, then excludes package ids that are not ready in both the artifact and the fresh local readiness check.

If the artifact leaves no package to plan, the result depends on why:

- Every selected package is blocked in the artifact or in the fresh check: the command fails. Run `monochange publish readiness` again and resolve its findings.
- The release publishes none of the selected packages, or all of them use `mode = "external"`: the plan is empty and the command succeeds. For external packages, this applies only to artifacts written without `--cross-cohort-dependencies block`.

An artifact never widens the plan to other packages, with or without `--all`.

## Require the whole release to be ready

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

## Built-in coverage

- `crates.io`: source-backed publish window metadata
- `npm`: conservative advisory metadata when exact package publish quotas are not officially documented
- `pub.dev`: conservative daily publish planning metadata for CI batching

Use `monochange publish readiness --from HEAD --output <path>`, then `monochange step plan-publish-rate-limits --readiness <path>`, then `monochange publish packages` when you want CI to fail early instead of discovering registry throttling mid-release. Rerun `monochange publish readiness` if workspace config, package manifests, lockfiles, or registry/tooling files changed since the artifact was written. The `--readiness` input is only valid for normal publish planning; placeholder planning still uses `monochange step plan-publish-rate-limits --mode placeholder` without a readiness artifact.

## Filtering and enforcement

Both `monochange publish packages` and `monochange publish placeholder` accept repeated `--package <id>` filters so you can execute one planned batch at a time. For planning, generate the readiness artifact with the same `--package <id>` selection, or pass a broader readiness artifact to `monochange step plan-publish-rate-limits --readiness <path> --package <id>` so the plan can validate that the artifact covers the selected package subset. The later `monochange publish packages --package <id>` run derives work directly from release state and does not consume the readiness artifact.

If you want monochange to block risky built-in publishes instead of only warning, enable:

```toml
[ecosystems.dart.publish.rate_limits]
enforce = true
```

That setting is inherited by matching packages and causes monochange to stop before publishing when the selected package set needs more than one known registry window.

## CI snippets

`monochange step plan-publish-rate-limits --ci github-actions` renders a GitHub Actions job matrix snippet.

`monochange step plan-publish-rate-limits --ci gitlab-ci` renders a GitLab CI matrix snippet.

Both snippets use explicit `monochange publish packages --package ...` invocations for each planned batch so you can wire the batches into manual, scheduled, or follow-up pipelines without relying on long sleeps inside CI. Pair each planned batch with `monochange publish readiness --from HEAD --package ... --output <path>` when you want a preflight report for that subset; publish the batch with `monochange publish packages --package ...`.
