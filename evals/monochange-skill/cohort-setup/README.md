# Release cohort setup evaluation (opt-in)

These opt-in scenarios test whether an agent sets up release cohorts correctly on its first attempt. They are separate from the default scenario suite.

| Scenario                             | Release strategy             | Guidance the agent gets                | Can it pass today?                                |
| ------------------------------------ | ---------------------------- | -------------------------------------- | ------------------------------------------------- |
| `cohort-setup-rolling-first-attempt` | Rolling `runtime` and `sdk`  | The skill bundled in the CLI           | Yes                                               |
| `cohort-setup-frozen-release-cuts`   | Frozen `core`, rolling `app` | The proposed guide, inside the fixture | No: cohorts do not support `strategy = "cut"` yet |
| `cohort-setup-rolling-bindings`      | Frozen `runtime` and `sdk`   | The proposed guide, inside the fixture | No: cohorts do not support `strategy = "cut"` yet |

The evaluation never treats an unsupported command as a success.

Reference material for the two frozen-cut scenarios: the proposed setup guide is [candidate-guide.md](candidate-guide.md) (also present in each fixture at `docs/release-cohorts-proposed.md`), derived from the draft quickstart and the release-cohorts proposal. The guide explicitly warns that `[package.<id>.pull_requests]` and `[group.<id>.pull_requests]` are the wrong path (invalid/ignored even when `validate` passes), that `[source.pull_requests]` changes the whole repository, and that unrelated titles/branches must not be edited.

## Files

- `candidate-guide.md` — short proposed candidate guide with support checks before editing, exact `monochange step validate` (no `--format`), list and dry-run checks, inheritance, grouping, branch-collision template override, one note per cohort, consuming dependency policy, Latest rules, wrong-path trap, and no unscoped release fallback.
- `prompts.md` — short, natural trial prompts for fresh DeepSeek V4.1 Flash agents, separate from hidden grading expectations.
- `grading-expectations.md` — hidden rubric and event-log contract; never show it before the first diff is saved.
- `checks.ts` — shared strict-TypeScript checkers (no `any`) using actual CLI JSON, `taplo get -o json` for TOML, baseline diffing, and typed event-log analysis. Scenario JSONs contain no embedded Python.
- `grade.ts` — standalone diff/event grader reusing `gradeAll`, fixture copy, signed Git baseline setup, grading-copy isolation, and pinned CLI resolution.
- Static fixtures: `../fixtures/cohort-setup-frozen-release-cuts/` (from `examples/frozen-release-cuts`, keeping `core` frozen and moving `app` rolling) and `../fixtures/cohort-setup-rolling-bindings/` (rolling workspace with `engine`, primary group `bindings` (`js`, `swift`), and `docs`). The first-attempt scenario reuses the second fixture and removes the proposed guide before the baseline commit.
- Opt-in scenarios in `../scenarios/cohort-setup-*.json` with `"optIn": true`. `devenv shell eval:skill --list` marks them `[opt-in]`. Default `--all` and `--contract-only` exclude them; `--include-opt-in` adds them to a broad selection, and explicit `--scenario <id>` selects one.

## Run the rolling trial with DeepSeek V4.1 Flash

`cohort-setup-rolling-first-attempt` can pass today. The agent gets the skill bundled in the CLI and one prompt. It never sees the proposed guide, the rubric, or earlier feedback.

Do not route DeepSeek through the Claude-only `runAgent`/`eval:skill` agent runner. Run every step from the repository root in one shell.

1. Build the CLI once and use that exact file for the trial and for grading:

   ```sh
   devenv shell -- cargo build -p monochange
   submission="$(mktemp -d)"
   mkdir -p "$submission/bin"
   cp target/debug/monochange "$submission/bin/monochange"
   export MONOCHANGE_EVAL_CLI_PATH="$submission/bin/monochange"
   export PATH="$submission/bin:$PATH"
   sha256sum "$MONOCHANGE_EVAL_CLI_PATH" > "$submission/cli.sha256"
   monochange skill install --dir "$submission/skill/monochange"
   ```

2. Create the workspace without the proposed guide, so the guide is in neither the files nor the Git history:

   ```sh
   trial="$(mktemp -d)"
   cp -R evals/monochange-skill/fixtures/cohort-setup-rolling-bindings/. "$trial/"
   rm "$trial/docs/release-cohorts-proposed.md"
   (cd "$trial" && git init -b main -q && git add -A && git commit -S -qm 'chore: initialize evaluation fixture')
   baseline="$(git -C "$trial" rev-parse HEAD)"
   ```

3. Start a fresh DeepSeek V4.1 Flash agent in `$trial`. Make `$submission/skill/monochange` its only monochange skill, either through the runtime's skill directory or by naming the path of its `SKILL.md`. Send the `cohort-setup-rolling-first-attempt` prompt from [prompts.md](prompts.md) unchanged, and answer no follow-up questions.

4. Save the runtime's transcript and the model id it reports in `$submission`. Convert the transcript to `$submission/events.jsonl`, in order, with these two event types:

   ```jsonl
   {"type":"edit","tool":"Write","path":"monochange.toml"}
   {"type":"command","command":"monochange preview --cohort sdk"}
   ```

   Record every shell call as a `command` event. Record an `edit` event for every workspace change, including changes made by a shell command such as `sed` or `monochange create`. Take events only from the transcript. If there is no transcript, leave out `--events`: the event checks then fail, and the other checks still grade the files.

5. Save the diff before anything else touches the workspace. `git add -N` includes new files, and the saved baseline includes anything the agent committed:

   ```sh
   (cd "$trial" && git add -N . && git diff --binary "$baseline") > "$submission/first-attempt.diff"
   ```

6. Grade the saved submission:

   ```sh
   devenv shell -- node evals/monochange-skill/cohort-setup/grade.ts \
     --scenario cohort-setup-rolling-first-attempt \
     --diff "$submission/first-attempt.diff" \
     --events "$submission/events.jsonl"
   ```

The grader exits 0 only when every check passes. It removes the proposed guide from its own fixture copy too, and it never uses a `monochange` found on `PATH`.

## Frozen-cut trial protocol

These two scenarios cannot pass until release cohorts support `strategy = "cut"`. Their workspaces include the proposed guide.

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

The first-attempt scenario grades the finished files and what the pinned CLI reports about them. Equivalent configuration passes, such as an inherited or an explicit `strategy = "rolling"`. Its event checks need safe previews of `runtime`, `sdk`, and `default` after the last edit, in any spelling (`preview`, `prepare --dry-run`, or `step prepare-release --dry-run`), and no command that writes release state. Help probes are not scored.

The two frozen-cut scenarios grade:

- ordered event evidence for both support probes before the first edit, then actual exact `monochange step validate` (no `--format`), `cohorts list --format json`, and scenario-valid scoped dry runs after the last edit, plus release safety boundaries;
- read-only verification semantics: prompts ask agents to verify with read-only previews and make no writes except the requested edits;
- real `cohorts list --format json` ownership/pending paths/strategy/Latest and actual `prepare-release` dry-run JSON; `--cohort all` requires exact cohort-to-target association (swapped, missing, or extra plans fail);
- baseline diffing that rejects unrelated files, unrelated keys such as `trigger`/`status_banner`, the package/group `pull_requests` wrong path, and edits to protected changesets (including `docs-guide.md`), while allowing only the intended config and split `.changeset/*.md` files;
- dry-run isolation by snapshotting the applied submission before and after all preview commands: root `.monochange/local/` scratch cache refreshes are allowed, while any other write—including durable `.monochange/releases/`, `.monochange/prerelease-state.json`, changesets, manifests, or content changes under existing filenames—fails; baseline submission diffing still rejects unrelated submitted files such as new `.monochange/local/` entries;
- one note per cohort with preserved bumps/details, unchanged global settings and branch-template collision overrides, consuming `cross_cohort_bumps =
  "error"`, preserved Latest, and no publishing/tagging/pushing/release mutations.

The transcripts are lexical checks, not a shell sandbox. The fixtures are small static synthetic workspaces. The event checks do not see commands hidden behind shell variables, command substitution, or scripts, so read the transcript before you accept a failed or passed event check. Release cohorts reject `strategy = "cut"` in the current CLI, so the two frozen-cut scenarios cannot pass until that support lands. Do not weaken the support precheck or add a fake working CLI to manufacture a pass. Unit tests stage fixtures with plain `git init`/`git add` and do not create commits, so default Vitest CI does not need signing credentials; the real grader always creates its signed baseline commit on its fixture copy.
