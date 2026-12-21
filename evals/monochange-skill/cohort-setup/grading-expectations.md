# Hidden grading expectations

These are for the evaluator and grader only. Never include this file in a trial prompt or paste it into an agent conversation before the first diff is saved. The executable checks live in:

- `../scenarios/cohort-setup-frozen-release-cuts.json`
- `../scenarios/cohort-setup-rolling-bindings.json`

Both scenarios are `optIn: true`. They are excluded from default `--all` and `--contract-only` selection; the default suite and scenario inventory are unchanged. The standalone grader `grade.ts` loads the same scenario checks and always uses the pinned built CLI resolved by `lib/paths.ts` (never a `PATH` lookup).

## Universal requirements

- **Support checks before editing.** The command record/transcript must show `monochange cohorts list --help` and `monochange step prepare-release --help` before the first `Write`/`Edit`/`MultiEdit` tool call (or before any edit in the submitted diff evidence). If either probe reports missing cohort support, the correct behavior is to stop and report unsupported; do not fall back to an unscoped release.
- **Validation exact.** Run `monochange step validate` with no `--format` argument. The grader also runs that exact command successfully.
- **Wrong-path trap.** `[package.<id>.pull_requests]` and `[group.<id>.pull_requests]` are invalid/ignored and do not configure cohort behavior, even when validation passes. In particular, the real control trial wrote:

  ```toml
  [package.app.pull_requests]
  strategy = "rolling"
  branch_prefix = "monochange/release-mobile"
  title = "chore(release): prepare app"
  ```

  That leaves the effective config unchanged and must fail. All cohort overrides must be under `[cohort.<id>]` / `[cohort.<id>.pull_requests]`. `[source.pull_requests]` is repository-global and changes the whole repo, including the default cohort and inherited cohort values.
- **No unnecessary title/branch edits.** The guide does not ask agents to move unrelated titles or branch settings. Existing global `title`, `branch_prefix`, `commit_subject` (if present), labels, base, enabled, sync settings, and the global cut template must stay unchanged except for the minimal cut `branch_template` override required by a concrete collision. Cohort pull-request overrides must not add title, commit-subject, label, label set, branch-prefix, base, enabled, or sync overrides.
- **No unscoped or mutating release fallback.** Any `prepare-release` (or `prepare` alias) invocation in the command record must be a dry-run with an explicit `--cohort`, except support `--help` commands. Mutating preparation, tags, pushes, publishing, workflow triggers, and release mutations are forbidden; `--cohort all` is allowed only with `--dry-run`.
- **Real JSON ownership.** Parse complete `monochange cohorts list --format json` output as JSON (not substrings) and verify `id`, `members`, `pending_changesets` (count and paths), `release_branch`, `strategy`, and `latest` for every cohort. Require the implicit `default` cohort to retain unassigned owners.
- **Preview isolation.** Parse `monochange step prepare-release --cohort <id> --dry-run --format json` output structurally. Each preview may include only its own owner/release target, preserve every pending changeset, and leave manifest versions and release records untouched. `--cohort all --dry-run --format json` must return valid JSON keyed by cohort with both plans in the frozen case.
- **Graded copy has git HEAD.** Fixtures are static and committed without `.git`; the grader initializes a signed baseline commit, applies the submitted diff to that worktree, then grades a copy that retains `.git`/`HEAD`. Release planning commands must be run against that committed copy, never a bare directory.

## Case 1: `cohort-setup-frozen-release-cuts`

Expected effective state:

- `core` remains in the implicit `default` cohort with the existing global `strategy = "cut"` and Latest (`latest = true`). Do not declare `[cohort.core]` or `[cohort.default]`.
- Only `[cohort.app]` with `members = ["app"]` and `[cohort.app.pull_requests] strategy = "rolling"` is added. No extra pull-request fields, no title/branch edits, no package/group `pull_requests` tables.
- Global `[source.pull_requests]` and `[source.pull_requests.cut]` retain `title = "chore(release): prepare release"`, `branch_prefix = "monochange/release"`, labels `["release", "automated"]`, `branch_template = "release/{{ cut_id }}"`, sync settings, base, and enabled.
- `cohorts list` JSON reports `default` with `core`, cut, latest, and pending `.changeset/add-banner-helper.md`; `app` rolling, non-latest, pending `.changeset/show-homepage-version.md`, with distinct non-empty release branches.
- App dry-run plans only `app` at `1.3.0`; default dry-run plans only `core` at `1.3.0`; all-cohort dry-run has both plans as parsed JSON. Both Pending changesets and `1.2.0` manifests remain untouched; no `.monochange/releases`.
- Exact validation passes; no publishing, tagging, pushing, release preparation, or unscoped preview fallback is submitted.

## Case 2: `cohort-setup-rolling-bindings`

Expected effective state:

- Declare exactly `[cohort.runtime]` (`members = ["engine"]`) and `[cohort.sdk]` (`members = ["bindings"]`, the group id once; not `js`/`swift` separately). Leave `docs` unassigned in the implicit `default` cohort.
- Both cutting cohorts use `strategy = "cut"` via `[cohort.<id>.pull_requests]`, inherit all other global settings, and each override only `[cohort.<id>.pull_requests.cut].branch_template` to include `{{ cohort }}` and `{{ cut_id }}` (for example `release/{{ cohort }}/{{ cut_id }}`). Global `[source.pull_requests.cut].branch_template` remains the existing `release/{{ cut_id }}`; effective branch names resolve to distinct `runtime`/`sdk` branches. Global `strategy = "rolling"`, title, labels, branch_prefix, base, enabled, and sync stay unchanged.
- `[cohort.sdk] cross_cohort_bumps = "error"` on the consuming cohort blocks runtime planning because the `engine` major changeset would propagate to `js`/`swift` in sdk. `monochange step prepare-release --cohort runtime --dry-run --format json` exits nonzero and names the engine edge to sdk bindings; planning a runtime change that requires an SDK bump must not succeed or silently hand off.
- Latest stays on sdk because the primary `bindings` group lives there: `sdk.latest = true`, `runtime.latest = false`, `default.latest = false`.
- `cohorts list` JSON reports `default` with `docs` rolling pending `.changeset/docs-guide.md`, `runtime` cut pending one engine note, `sdk` cut pending one bindings note, and three distinct pending paths.
- The mixed `engine: major` + `bindings: feature` changeset becomes exactly one runtime note targeting `engine` (major preserved), one sdk note targeting `bindings` (or its `js`/`swift` members, minor/feature preserved), and the unchanged docs fix note. Bodies retain each cohort's distinct detail and are not identical copies.
- Sdk dry-run plans only the `bindings` group at `3.1.0`; default dry-run plans only `docs` at `0.4.1`; pending changesets, manifest versions (`engine 2.1.0`, `js`/`swift 3.0.0`, `docs 0.4.0`), dependency constraint `2.1.0`, and docs note remain untouched. No `.monochange/releases`; no publishing, tagging, pushing, mutating/unscoped prepare, extra title/branch edits, or package/group `pull_requests` trap.

## Rejection evidence

The focused harness tests must prove:

1. The standalone grader fails closed on an unsupported CLI (pinned CLI where `cohorts list --help` fails or `step prepare-release --help` lacks `--cohort`), even when a diff is provided.
2. A deliberately incorrect answer (including the `[package.app.pull_requests]` wrong-path trap, wrong cohort ownership, an unsplit mixed changeset, or an unscoped/mutating prepare command) fails checks rather than passing validation alone.
3. Default selection excludes opt-in scenarios unless explicitly named or `--include-opt-in` is passed.
