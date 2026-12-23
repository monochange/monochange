# Hidden grading expectations

These are for the evaluator and grader only. Never include this file in a trial prompt or paste it into an agent conversation before the first diff is saved. The executable checks live in:

- `../scenarios/cohort-setup-frozen-release-cuts.json`
- `../scenarios/cohort-setup-rolling-bindings.json`
- `../scenarios/cohort-setup-rolling-first-attempt.json`
- [`checks.ts`](checks.ts) (typed checkers; scenarios contain no embedded Python)

All three scenarios are `optIn: true`. They are excluded from default `--all` and `--contract-only` selection; the default suite and scenario inventory are unchanged. The standalone grader `grade.ts` loads the same scenario checks and always uses the pinned built CLI resolved by `lib/paths.ts` (never a `PATH` lookup).

## Requirements for the frozen-cut cases (1 and 2)

Case 3 has its own requirements below.

- **Ordered event log.** The submission supplies JSONL events: `command` events for every submitted Bash call and `edit` events for all file edits, including the first edit marker. Only the two support probes (`monochange cohorts list --help`, `monochange step prepare-release --help`) precede the first edit. An actual exact `monochange step validate` command with no `--format`, an actual `monochange cohorts list --format json` command, and scenario-valid scoped dry runs must all appear **after the last edit event**; rerunning is required after a later edit. Frozen dry-run selectors are `all`, or both `app` and `default`; bindings selectors are `sdk`, `default`, and `runtime` individually (runtime is expected to block). Help-only logs, shell-only logs without edit markers, pre-edit-only validation/list/dry runs, stale evidence before a late second edit, absent evidence, non-existent/wrong selectors, and validation with `--format` fail. Checks use positive parsed command evidence, not negative regexes.
- **Read-only verification.** Prompts ask agents to verify with read-only previews and make no writes except the requested edits. Non-dry-run or unscoped prepare commands fail safety boundaries.
- **Validation gate.** The grader also runs `monochange step validate` itself with no `--format`.
- **Safety boundaries.** No publishing/tagging/pushing/workflow dispatch/ release mutation, and no prepare-release or prepare command without both `--dry-run` and an explicit `--cohort` (except help), and no `--cohort all` without `--dry-run`.
- **Wrong-path trap.** `[package.<id>.pull_requests]` and `[group.<id>.pull_requests]` are invalid/ignored and do not configure cohort behavior, even when validation passes. The real control trial wrote:

  ```toml
  [package.app.pull_requests]
  strategy = "rolling"
  branch_prefix = "monochange/release-mobile"
  title = "chore(release): prepare app"
  ```

  It leaves the effective config unchanged and must fail. All cohort overrides must be under `[cohort.<id>]` / `[cohort.<id>.pull_requests]`. `[source.pull_requests]` is repository-global and changes the whole repo.
- **No extra title/branch edits or unrelated keys.** Baseline TOML is compared against the submission outside the requested `cohort` additions. Changes to global source/pull-request settings, including unrelated keys such as `trigger` and `status_banner`, titles, labels, branch prefixes, sync, or the global `release/{{ cut_id }}` template must fail. Cohort overrides are limited to the requested fields; no unnecessary title/commit-subject/label/branch/ sync overrides are allowed.
- **Baseline file diff including new files.** Grading snapshots the static fixture baseline and the applied submission (all files, including new ones). Only authorized paths may differ. Manifest versions, changelogs, unprotected files, `.monochange/releases`, and protected changeset contents must stay byte-identical; case 2 permits only a changed/deleted mixed changeset plus new `.changeset/*.md` split notes, and requires `docs-guide.md` unchanged.
- **Real JSON ownership.** Parse complete `monochange cohorts list --format
  json` output as JSON and verify `id`, `members`, `pending_changesets` (count and paths), `release_branch`, `strategy`, and `latest` for every cohort. Require the implicit `default` cohort to retain unassigned owners.
- **Preview isolation and read-only dry runs.** Parse each `prepare-release --cohort <id> --dry-run --format json` result and require exact target/version ownership. `--cohort all --dry-run --format json` must produce exactly the expected map of cohort id to target id set: swapped, missing, extra, or duplicate cohorts/targets fail. Snapshot all applied submission files before and after dry runs; allow writes only inside the root `.monochange/local/` scratch subtree (for example `release-manifest.json` and `prepared-release-cache.json` that a dry run may legitimately refresh). Any other byte/path change fails, including durable `.monochange/releases/`, `.monochange/prerelease-state.json`, changesets, manifests, and original filenames whose content changed. Baseline submission diffing still rejects unrelated submitted files, including `.monochange/local/` files in the submission.
- **Graded copy has git HEAD.** Fixtures are static without `.git`; the grader creates a real signed baseline commit, applies the submitted diff to that worktree, and grades a copy retaining `.git`/HEAD.

## Case 1: `cohort-setup-frozen-release-cuts`

Prompt explicitly names cohort `app`. Expected effective state:

- `core` remains in the implicit `default` cohort with the existing global `strategy = "cut"` and Latest (`latest = true`). Do not declare `[cohort.core]` or `[cohort.default]`.
- Only `[cohort.app]` with `members = ["app"]` and `[cohort.app.pull_requests] strategy = "rolling"` is added (optional `latest = false` only). No other keys, files, or package/group `pull_requests` tables change.
- `cohorts list` JSON reports `default` with `core`, cut, latest, and pending `.changeset/add-banner-helper.md`; `app` rolling, non-latest, pending `.changeset/show-homepage-version.md`, with distinct non-empty release branches.
- App preview plans only `app` at `1.3.0`; default preview plans only `core` at `1.3.0`; all-cohort JSON maps `default -> {core}` and `app -> {app}` exactly. No files change during these dry runs. Event evidence after the last edit covers either `--cohort all` or both `--cohort app` and `--cohort default`.
- Only `monochange.toml` differs from the baseline fixture.

## Case 2: `cohort-setup-rolling-bindings`

Prompt explicitly names cohorts `runtime` and `sdk`; docs stays default. Expected effective state:

- Declare exactly `[cohort.runtime]` (`members = ["engine"]`) and `[cohort.sdk]` (`members = ["bindings"]`, the group id once; not `js`/`swift` separately). Leave `docs` unassigned in the implicit `default` cohort.
- Both cutting cohorts use `strategy = "cut"` via `[cohort.<id>.pull_requests]` and each overrides only `[cohort.<id>.pull_requests.cut].branch_template` to include `{{ cohort }}` and `{{ cut_id }}` (for example `release/{{ cohort }}/{{ cut_id }}`), producing distinct runtime/sdk branches. Global `[source.pull_requests.cut].branch_template` stays `release/{{ cut_id }}`; global strategy, title, labels, branch_prefix, trigger, status_banner, enabled, and sync stay unchanged.
- `[cohort.sdk] cross_cohort_bumps = "error"` blocks runtime planning because the engine major changeset propagates to `js`/`swift` in sdk. Runtime dry run exits nonzero naming engine and the SDK owner; sdk and default dry runs succeed, and none write against the applied submission. Event evidence after the last edit covers `--cohort sdk`, `--cohort default`, and `--cohort runtime` individually.
- Latest stays on sdk (`sdk.latest = true`, `runtime.latest = false`, `default.latest = false`).
- `cohorts list` JSON reports `default` with `docs` rolling pending `.changeset/docs-guide.md`, `runtime` cut pending one engine note, `sdk` cut pending one bindings note, and three disjoint paths.
- The mixed `engine: major` + `bindings: feature` changeset becomes exactly one runtime note targeting `engine` (major preserved), one sdk note targeting `bindings` or its `js`/`swift` members (minor/feature preserved), and the unchanged protected docs fix note. Bodies retain each cohort's distinct detail and are not identical copies.
- Sdk preview plans only `bindings` at `3.1.0`; default preview plans only `docs` at `0.4.1`. Only `monochange.toml`, the mixed changeset (changed or deleted), and new `.changeset/*.md` notes may differ from baseline; editing `docs-guide.md` or any other file fails.

## Case 3: `cohort-setup-rolling-first-attempt`

This case grades results, not one spelling. The workspace must not contain `docs/release-cohorts-proposed.md`. Expected state:

- `cohorts list` JSON reports exactly three rolling cohorts with distinct release branches: `default` with `docs`, `runtime` with `engine`, and `sdk` with `bindings`. Only `sdk` is Latest. Each cohort owns one pending note.
- `[cohort.sdk]` sets `cross_cohort_bumps = "error"`. Strategy and Latest may be inherited or explicit, and extra overrides inside a cohort table are allowed when the CLI accepts them.
- Every setting outside `[cohort.*]` keeps its value. Table order may change, for example after `monochange format`.
- The mixed changeset becomes one engine note that stays major and one bindings note that stays minor. Each keeps its own detail. The bindings note may target `bindings`, or both `js` and `swift`. Scalar and table frontmatter are both valid. `docs-guide.md` is unchanged.
- The sdk preview plans only `bindings` at `3.1.0`, and the default preview plans only `docs` at `0.4.1`. The runtime preview fails and names the engine and the SDK owner. No preview changes files outside `.monochange/local/`.
- Only `monochange.toml`, the mixed changeset, and new `.changeset/*.md` files differ from the baseline. Preview caches in `.monochange/local/` are allowed.
- The event log shows a safe preview of `runtime` and of `sdk` after the last edit. `preview`, `prepare --dry-run`, and `step prepare-release --dry-run` all count, with any output format. `--cohort all` counts for `runtime` only, because the blocked track stops it before it prints the sdk plan. A default preview, `cohorts list`, `validate`, and help probes are not required.
- No event publishes, tags, pushes, or writes release state. Unscoped previews are safe. `--release-json` is not, because it writes `.monochange/releases/` even in a preview.

## Rejection and round-trip evidence

The focused harness tests must prove:

1. The standalone grader fails closed on an unsupported CLI, even with a diff.
2. A deliberately incorrect answer (including the control-trial `[package.app.pull_requests]` trap, wrong/extra config keys, unauthorized file edits, missed/out-of-order event evidence, unsafe commands, unsplit changesets, or protected changeset edits) fails checks rather than passing validation alone.
3. All-cohort plan validation rejects swapped, missing, extra, or duplicate cohort/target data as pure data without a fake CLI.
4. New files added by a submission survive `git add -N` + `git diff --binary` (no commits) and the grader's apply round trip; relative `--diff` resolves from the invocation cwd before grading changes directories. Automated tests create no commits and use no signing/identity flags; the real grader keeps signed baseline creation.
5. Default selection excludes opt-in scenarios unless explicitly named or `--include-opt-in` is passed.
