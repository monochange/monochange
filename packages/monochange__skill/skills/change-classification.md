# Choose changeset severity

Use this workflow before you create or edit a changeset for code, configuration, a CLI, a protocol, or another published behavior.

## Classify the change

1. Fetch the PR's base branch and head commit, and ensure release tags are available.
2. Run the command from the repository root with the PR's actual base and head SHAs, including for stacked PRs.

   ```bash
   monochange change classify --base "$PR_BASE_SHA" --head "$PR_HEAD_SHA" \
     --detection-level semantic --format json --dependency-propagation public
   ```

3. If the CLI is unavailable and the monochange MCP server is configured, call `monochange_classify_changes` with `base` and `head` set to those SHAs, `packages: []`, `detection_level: "semantic"`, and `dependency_propagation: "public"`. MCP skips CLI snapshot emitters. Use the CLI for final classification when `[package.<id>].cli` is configured.
4. Verify `base_commit` and `head_commit` in the report before using it. Rerun after each push and whenever the PR base moves.

Pass `--release <ref>` to reproduce a known release baseline. Use repeated `--package <id-or-name>` flags to narrow an investigation, then classify the full change before final validation.

With the default `--head HEAD`, monochange materializes committed, staged, unstaged, deleted, and untracked files into one temporary Git candidate without changing the real index or worktree. Base the bump on `pull_request`, which describes the net result after merge. Use `working_tree` only to explain the local part of that result; do not add its severity to the pull-request severity a second time.

## Read the decision

When present, start with `breaking_changes` at the top level of CLI JSON or inside MCP's `report`. Each entry contains `package_id`, `status` (`missing`, `understated`, `matched`, or `review`), `declared_bump` (a string or `null`), and `finding_ids` (an array of strings). Use the package's `findings` to inspect the evidence for those IDs.

- `missing` or `understated` requires a major declaration with migration instructions or an authorized reviewer's written justification for the current revision. Verify the evidence even when default API validation passes. An unresolved declaration counts as `understated`.
- `matched` still calls for checking the dedicated changeset and its migration instructions.
- `review` means the package has disabled classification enforcement. Check coverage and reproduce the affected contract before deciding the bump.

If the field is absent in an older report, use each package's `decision`, `findings`, `existing_changesets`, and `action` to make the same assessment. An empty list still warrants checking for missed breaks.

Use `decision.proposed_changeset_bump` as the starting bump for the current pull request. It is already capped by the release comparison: a modeled finding never proposes more than the release-relative bump for the package, because nobody holding the latest release can observe a break in an API the release never shipped. Use `decision.release_impact` to read that release-relative verdict, and `decision.release_floor` to understand all unreleased changes since the latest release. Do not copy `release_floor` into the current changeset when an earlier merged change caused it.

If `decision.pull_request_changes` is `false`, the classifier has no evidence that this contribution changed the package. The proposal is `none`. Check warnings before declaring the package unaffected. A pending changeset may describe a cross-package effect.

Findings whose `comparisons` contain only `release` and `release_to_default` can describe work already on the base branch. A CLI finding with only `release` can also signal uncertain attribution. Compare both endpoints before assigning it to the PR.

Trace `decision.finding_ids` into `findings`. Confirm the source location, before and after signatures, and `comparisons` for each finding that determines a `major` or `minor` proposal.

The same item can have separate comparison-qualified findings when its signatures differ between the pull request and release intervals. A finding that includes `pull_request` but not `release` describes a break against the default branch only; the decision has already accounted for it, so write the changeset the decision proposes and describe the refinement in the changeset body. Use `release` findings to explain the accumulated release floor.

Interpret the remaining fields together:

- `compatibility_impact: breaking` means a caller of the PR base can require migration. Use `release_impact` and its findings to check whether the same contract breaks for a released caller. Keep the capped `proposed_changeset_bump` when the break affects only unreleased work. Review gaps in the release comparison before choosing the bump.
- `compatibility_impact: additive` means the public surface grew compatibly. Start with a minor changeset.
- `compatibility_impact: compatible` means the modeled public contract remains compatible. Use `proposed_changeset_bump`: `none` means no declaration-driven bump, while a future analyzer may still recommend `patch` for compatible behavior.
- `compatibility_impact: unmodeled` means the built-in analyzer could not classify the surface. Inspect the diff before choosing a bump; unmodeled findings are never capped by the release comparison.
- `review_required: true` means you must inspect the evidence. Use `breaking_changes` to identify packages that need a declaration or written justification.
- `completeness: complete` with `proposed_changeset_bump: none` supports no release intent. A warning, unavailable comparison, or partial result requires review.

A `monochange/package-lifecycle` finding comes from manifest presence at both comparison endpoints. Treat a removed package as high-confidence breaking evidence and use a major changeset. This finding makes the bump decision complete because no higher bump exists. The finding remains available when the candidate also removes the package entry from `monochange.toml`. Use its preserved `release_owner.latest_release` to inspect the release interval.

`action` describes the pending changeset work: `create`, `update`, `keep`, `review`, or `no_changeset`. For `review`, determine whether the changeset intentionally describes a cross-package consumer effect; remove it only after confirming that the release intent is stale. Read `existing_changesets` before adding a file so you do not duplicate release intent.

## Check the registered CLI surface

For packages registered with `[package.<id>].cli`, inspect the `cli` block and `monochange/cli-surface` findings. The CLI compares a fresh capture with the committed baseline under `.monochange/cli-snapshots/`. Removed commands or options raise the release floor to `major`. Additions raise it to at least `minor`. They affect the PR proposal only when the verified release commit is the PR base and the checkout matches the merge candidate. Otherwise, review the warnings and compare the actual base and candidate command surfaces before attributing a break to the PR.

If the status is `missing_baseline` or `stale_baseline`, capture one with `monochange snapshot --package <id> --save` during the next release preparation.

A `failed` status means the configured snapshot command exited non-zero, printed unparsable JSON, or emitted a document that does not match the published command snapshot schema. Run `monochange snapshot --package <id>` to reproduce it and validate the output against <https://monochange.github.io/monochange/schemas/command-snapshot.schema.json>. Emitter code for TypeScript, Python, Go, and Dart CLIs is documented at [CLI snapshot emitters](https://monochange.github.io/monochange/reference/cli-snapshot-emitters.html).

## Check ecosystem coverage

Package lifecycle findings are high-confidence and complete. Built-in Cargo, JavaScript, Deno, and Dart source findings are medium-confidence and partial. The source analyzers model syntax and package metadata, but they do not prove every source-compatible behavior.

A public Rust `const` or `static` whose declared type is `&[T]`, `[T; N]`, or `Vec<T>` and whose initializer is a literal is the exception: appending elements to the end is high-confidence `additive`/`minor`, matching `cargo semver-checks`, because the element type and every existing element are unchanged. A removal, a reorder, an element edit, or a changed element type is still `breaking`. A non-literal initializer stays conservative.

For a TypeScript package, install `node`, the workspace's `typescript` compiler, and the package dependencies. Then use `detection_level: "semantic"`. monochange emits declarations independently for the before and after snapshots, resolves explicit `exports`, `types`, and `typings` entrypoints, and asks TypeScript to check consumer assignability.

Read these fields on every TypeScript finding:

- `analyzer.id: "npm/typescript"` confirms declaration comparison ran.
- `analyzer.engine` and `analyzer.version` identify the compiler that produced the evidence.
- `coverage.completeness: "complete"` means every explicit typed entrypoint in the declared scope was checked.
- `coverage.fallback_reason` explains missing config, dependencies, wildcard exports, or identity-sensitive declarations.

Treat a complete TypeScript `breaking` result as major and an `additive` result as minor. A complete `compatible` result can support `none` for declaration impact, but it does not prove runtime behavior. Review implementation semantics, side effects, and dynamic entrypoints separately. Keep `patch` and `review_required: true` when the result is inconclusive.

Inherited config and dependency declarations may only exist in the current checkout rather than both Git snapshots. monochange uses them to keep the comparison useful but marks that evidence partial. Changed generic declarations and classes with private or protected members are also inconclusive when cross-snapshot identity prevents a sound comparison. Never upgrade partial evidence to complete from the absence of a diagnostic.

For high-assurance Rust classification, install cargo-semver-checks and enable the repository's explicit matrix:

```bash
cargo install cargo-semver-checks --locked
monochange change classify --detection-level semantic --format json --dependency-propagation public
```

```toml
[ecosystems.cargo.semver_checks]
enabled = true

[[ecosystems.cargo.semver_checks.matrix]]
name = "default"
feature_mode = "default"

[[ecosystems.cargo.semver_checks.matrix]]
name = "all-features"
feature_mode = "all"
```

Configure every supported feature/target combination, up to 16 uniquely named cells, and install each target before classification. Read `finding.coverage.checks` rather than inferring coverage from the overall bump. Each cell records its configuration, status, outcome, bump, and cargo-semver-checks lint diagnostics.

- Any checked cell that proves a break is sufficient for `major`, even if another cell fails.
- Only a fully checked, clean matrix can prove compatibility and replace syntax-derived removals or modifications.
- Syntax-derived additions remain `minor` because cargo-semver-checks does not enable every additive lint by default.
- A missing tool, target, failed build, timeout, skipped cell, or unrecognized tool response preserves the syntax fallback and requires review.

Do not translate “no diagnostic” into “no release” unless `coverage.completeness` is `complete`, every configured check has `status: "checked"`, and the package has no retained additive or runtime finding. The matrix proves only configured cargo-semver-checks rules and configurations; still inspect runtime behavior and supported configurations omitted from the matrix.

cargo-semver-checks executes Cargo builds, including build scripts and procedural macros, at both endpoints. Use it only for repository code you are prepared to execute. In CI, never combine semantic classification of untrusted changes with `pull_request_target`, registry credentials, or publishing secrets.

For JavaScript-only packages, inspect every published entrypoint manually. For TypeScript, inspect runtime behavior plus every fallback named in the report. For Rust, inspect `cfg`, features, traits, impls, and re-exports that are outside the analyzer's coverage note.

## Resolve breaking changes before merge

Check runtime behavior and generated contracts even with a clean report. Reproduce any suspected break with a consumer test at both endpoints. Include changes to defaults, error behavior, generated declarations, schemas, or clients when they affect existing consumers.

- For a confirmed break against a released contract, require a dedicated breaking changeset with the affected usage and concrete migration steps. Declare `major` for breaking intent under SemVer, including pre-1.0 packages. monochange applies its pre-1.0 version shift during planning, so a `major` intent at `0.4.2` yields `0.5.0`.
- For a disputed result, require a specific explanation committed with the change, such as a companion code or test change that demonstrates compatibility, or a tracked decision note. Require written maintainer review that explicitly covers the finding and the exact revision before merging. Generic approval or a passing check leaves the dispute unresolved. If a later push changes the revision, rerun classification and obtain review of any remaining dispute on the new revision.

Record the tracked explanation and upstream regression feedback with this template.

```text
Package: <package_id>
Rule and finding: <rule_id> / <finding_id>
Endpoints: <base SHA> -> <head SHA>; release <tag or SHA if relevant>
Proof: <same consumer contract at both endpoints, with a test or diff link>
Minimal reproduction: <fixture, feature/target if relevant, command, expected and actual result>
Upstream regression feedback: <issue or regression test link, or where to file the reproduction>
```

## Validate release intent

Write the changeset for the audience stream selected by its configured type. Put developer migration detail in the default stream and user-visible outcomes in a separate user stream when both audiences need the change.

Then run:

```bash
monochange step validate
monochange changeset validate --api --format markdown
monochange preview --format json
```

`monochange preview` is the dry-run form of `monochange prepare` and `monochange step prepare-release`; it is also the command that rejects a changeset whose targets resolve to more than one changelog stream.

The default API validation fails only on high-confidence evidence. To enforce every proposal after the repository has calibrated its analyzers, add `--strict`.

Before merging, confirm the report covers the current PR endpoints, every break or dispute meets the requirements above, both validations pass, and the dry-run release manifest shows the expected package, stream, output, and bump.

## Surface the decision on pull requests

Use the `change-classification` action when a repository should publish the same evidence for maintainers and agents:

```yaml
permissions:
  contents: read
  pull-requests: write

steps:
  - uses: actions/checkout@v6
    with:
      fetch-depth: 0
      ref: ${{ github.event.pull_request.head.sha }}
  - id: classify
    uses: monochange/actions/change-classification@v0
    with:
      detection-level: semantic
      dependency-propagation: public
```

Keep `fetch-depth: 0` so the classifier can resolve the merge base, default branch, and release tags. Check out the pull request head SHA so the candidate excludes GitHub's synthetic test-merge commit. The action compares the pull request with its own base branch, so stacked pull requests do not inherit the changes of the branch below them.

Install repository dependencies before the classification step when TypeScript packages publish declarations. The action writes the full report to the job summary and exposes `json`, `markdown`, `recommendation`, `review-required`, and `summary` outputs. With `post-comment: true`, it also updates one marker comment rather than adding a new comment on every run. The comment includes analyzer engine, version, completeness, coverage, and fallback reasons beneath each finding. Treat `recommendation` as a routing hint only: read `json` and resolve every package whose `review_required` is true before writing its changeset. Comment creation is best-effort so fork pull requests with read-only tokens still produce outputs and a job summary.

With reconciliation support in the action, read `breaking-changes` for the JSON array and `explanation-required` for any `missing` or `understated` package. Classification still succeeds. Confirm `json` contains `breaking_changes` and `skipped: false` before relying on a false flag. The action supports reports from schema 0.1 onward. Schema 0.5 adds the array. A skipped or legacy report yields `[]` and `false` for the new outputs.

To make the policy gate enforce classification in CI, give the `changeset-policy` action a `from` ref instead of an explicit path list:

```yaml
- uses: monochange/actions/changeset-policy@v0
  with:
    from: origin/main
```

With `from` set, the policy can reject an understated bump and warn on an overstated one. Use the evidence to resolve a mismatch before merging.
