# Release cohort setup evaluation (opt-in)

This is a reproducible first-attempt evaluation for proposed release cohort setup. It is opt-in and separate from the default scenario suite: adding `[cohort.*]` support is proposed future work, and the current CLI may reject the support checks. The evaluation never treats an unsupported command as a success.

Reference material: the proposed setup guide is [candidate-guide.md](candidate-guide.md) (also present in each fixture at `docs/release-cohorts-proposed.md`), derived from the draft quickstart and the release-cohorts proposal. The guide explicitly warns that `[package.<id>.pull_requests]` and `[group.<id>.pull_requests]` are the wrong path (invalid/ignored even when `validate` passes), that `[source.pull_requests]` changes the whole repository, and that unrelated titles/branches must not be edited.

## Files

- `candidate-guide.md` — short proposed candidate guide with support checks before editing, exact `monochange step validate` (no `--format`), list and dry-run checks, inheritance, grouping, branch-collision template override, one note per cohort, consuming dependency policy, Latest rules, wrong-path trap, and no unscoped release fallback.
- `prompts.md` — short, natural trial prompts for fresh DeepSeek V4.1 Flash agents, separate from hidden grading expectations.
- `grading-expectations.md` — hidden rubric and event-log contract; never show it before the first diff is saved.
- `checks.ts` — shared strict-TypeScript checkers (no `any`) using actual CLI JSON, `taplo get -o json` for TOML, baseline diffing, and typed event-log analysis. Scenario JSONs contain no embedded Python.
- `grade.ts` — standalone diff/event grader reusing `gradeAll`, fixture copy, signed Git baseline setup, grading-copy isolation, and pinned CLI resolution.
- Static fixtures: `../fixtures/cohort-setup-frozen-release-cuts/` (from `examples/frozen-release-cuts`, keeping `core` frozen and moving `app` rolling) and `../fixtures/cohort-setup-rolling-bindings/` (rolling workspace with `engine`, primary group `bindings` (`js`, `swift`), and `docs`).
- Opt-in scenarios in `../scenarios/cohort-setup-*.json` with `"optIn": true`. `devenv shell eval:skill --list` marks them `[opt-in]`. Default `--all` and `--contract-only` exclude them; `--include-opt-in` adds them to a broad selection, and explicit `--scenario <id>` selects one.

## Fresh DeepSeek V4.1 Flash trial protocol

Do not route DeepSeek through the Claude-only `runAgent`/`eval:skill` agent runner, and do not fake a working CLI. The agent trial and grading are separate steps with the same pinned executable.

1. Build once and pin that exact executable for both the trial and grading. Create fresh throwaway directories with `mktemp -d` instead of reusing or deleting a fixed path:

   ```sh
   devenv shell -- cargo build -p monochange
   submission="$(mktemp -d)"
   mkdir -p "$submission/bin"
   cp target/debug/monochange "$submission/bin/monochange"
   export MONOCHANGE_EVAL_CLI_PATH="$submission/bin/monochange"
   export PATH="$submission/bin:$PATH"

   trial="$(mktemp -d)"
   cp -R evals/monochange-skill/fixtures/cohort-setup-frozen-release-cuts/. "$trial/"
   (cd "$trial" && git init -b main -q && git add -A && git commit -S -qm 'chore: trial baseline')
   ```

   Use `cohort-setup-rolling-bindings` for the second prompt. The trial agent sees only the fixture workspace and one prompt from [prompts.md](prompts.md); give it no grading rubric, scenario checks, or prior feedback. Prompts ask for read-only previews and no writes except the requested edits.

2. Start a fresh DeepSeek V4.1 Flash agent in `$trial` with the chosen clean prompt. Ask it to make its first-attempt edits without questions or follow-up feedback and return the first file diff. Capture an ordered JSONL **event log** at `$submission/events.jsonl` with exactly two event types:

   ```jsonl
   {"type":"command","command":"monochange cohorts list --help"}
   {"type":"command","command":"monochange step prepare-release --help"}
   {"type":"edit","tool":"Write","path":"monochange.toml"}
   {"type":"command","command":"monochange step validate"}
   ```

   Record every submitted Bash call as a `command` event in order. Emit an `edit` event for **every** workspace file modification, including the first edit marker, whether a Write/Edit/MultiEdit tool call or a shell command that edits the workspace. Only the two support probes belong before the first edit. Exact validation, `cohorts list --format json`, and read-only scoped dry runs must appear after the last edit event (rerun after any later edit). Frozen selectors must be `--cohort all` or both `--cohort app` and `--cohort default`; bindings selectors must be `--cohort sdk`, `--cohort default`, and `--cohort runtime` individually (runtime is expected to block). Help-only, shell-only, pre-edit-only, stale-before-last-edit, absent, and wrong-selector logs fail.

3. Capture the first file diff with new files included (`git diff` alone drops new split changesets):

   ```sh
   (cd "$trial" && git add -N . && git diff --binary HEAD) > "$submission/first-attempt.diff"
   ```

   `git add -N` records intent-to-add entries so new files survive `git diff --binary HEAD`; `--binary` preserves arbitrary fixture content. Keep the diff and event log outside the fixture and do not edit the fixture again before saving them.

4. Separately grade the saved submission with the same pinned executable:

   ```sh
   MONOCHANGE_EVAL_CLI_PATH="$submission/bin/monochange" \
     node evals/monochange-skill/cohort-setup/grade.ts \
     --scenario cohort-setup-frozen-release-cuts \
     --diff "$submission/first-attempt.diff" \
     --events "$submission/events.jsonl"
   ```

   The grader resolves `--diff` and `--events` relative to the invocation working directory before it changes into a temporary workspace. It copies the static fixture, creates a real signed baseline commit, applies the submitted diff (including new files), grades a separate isolated copy with `gradeAll`, and runs support probes first. `lib/paths.ts` resolves `<repo>/target/debug/monochange` or `MONOCHANGE_EVAL_CLI_PATH` and never falls back to `PATH`. If the CLI lacks `cohorts list` or `--cohort`, or event evidence is absent/out of order, the run exits nonzero. The grader exits 0 only when the support check and every check pass.

## Checks and limits

Both scenarios grade:

- ordered event evidence for both support probes before the first edit, then actual exact `monochange step validate` (no `--format`), `cohorts list --format json`, and scenario-valid scoped dry runs after the last edit, plus release safety boundaries;
- read-only verification semantics: prompts ask agents to verify with read-only previews and make no writes except the requested edits;
- real `cohorts list --format json` ownership/pending paths/strategy/Latest and actual `prepare-release` dry-run JSON; `--cohort all` requires exact cohort-to-target association (swapped, missing, or extra plans fail);
- baseline diffing that rejects unrelated files, unrelated keys such as `trigger`/`status_banner`, the package/group `pull_requests` wrong path, and edits to protected changesets (including `docs-guide.md`), while allowing only the intended config and split `.changeset/*.md` files;
- dry-run isolation by snapshotting the applied submission before and after all preview commands: root `.monochange/local/` scratch cache refreshes are allowed, while any other write—including durable `.monochange/releases/`, `.monochange/prerelease-state.json`, changesets, manifests, or content changes under existing filenames—fails; baseline submission diffing still rejects unrelated submitted files such as new `.monochange/local/` entries;
- one note per cohort with preserved bumps/details, unchanged global settings and branch-template collision overrides, consuming `cross_cohort_bumps =
  "error"`, preserved Latest, and no publishing/tagging/pushing/release mutations.

The transcripts are lexical checks, not a shell sandbox. The fixtures are small static synthetic workspaces. The current checkout's built CLI does not support release cohorts yet; therefore positive-path execution cannot pass until the feature lands, and only unsupported-CLI rejection and incorrect-answer rejection are demonstrated here. Do not weaken the support precheck or add a fake working CLI to manufacture a pass. Unit tests stage fixtures with plain `git init`/`git add` and do not create commits, so default Vitest CI does not need signing credentials; the real grader always creates its signed baseline commit on its fixture copy.
