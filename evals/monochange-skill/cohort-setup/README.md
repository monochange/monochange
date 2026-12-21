# Release cohort setup evaluation (opt-in)

This is a reproducible first-attempt evaluation for proposed release cohort setup. It is opt-in and separate from the default scenario suite: adding `[cohort.*]` support is proposed future work, and the current CLI may reject the support checks. The evaluation never treats an unsupported command as a success.

Reference material: the proposed setup guide is [candidate-guide.md](candidate-guide.md) (also copied into each fixture at `docs/release-cohorts-proposed.md`), derived from the draft quickstart and the release-cohorts proposal. The guide explicitly warns that `[package.<id>.pull_requests]` and `[group.<id>.pull_requests]` are the wrong path (invalid/ignored even when `validate` passes), that `[source.pull_requests]` changes the whole repository, and that unrelated titles/branches must not be edited.

## Files

- `candidate-guide.md` — short proposed candidate guide with support checks before editing, exact `monochange step validate` (no `--format`), list and dry-run checks, inheritance, grouping, branch-collision template override, one note per cohort, consuming dependency policy, Latest rules, wrong-path trap, and no unscoped release fallback.
- `prompts.md` — clean trial prompts for fresh DeepSeek V4.1 Flash agents, separate from hidden grading expectations.
- `grading-expectations.md` — hidden rubric; never show it before the first diff is saved.
- `grade.ts` — standalone diff grader reusing the harness's `gradeAll`, fixture copy, Git setup, grading-copy isolation, and pinned CLI resolution.
- Static fixtures: `../fixtures/cohort-setup-frozen-release-cuts/` (copied from `examples/frozen-release-cuts`, keeping `core` frozen and moving `app` rolling) and `../fixtures/cohort-setup-rolling-bindings/` (rolling workspace with `engine`, primary group `bindings` (`js`, `swift`), and `docs`).
- Opt-in scenarios in `../scenarios/cohort-setup-*.json` with `"optIn": true`. `devenv shell eval:skill --list` marks them `[opt-in]`. Default `--all` and `--contract-only` exclude them; `--include-opt-in` adds them to a broad selection, and explicit `--scenario <id>` selects one.

## Fresh DeepSeek V4.1 Flash trial protocol

Do not route DeepSeek through the Claude-only `runAgent`/`eval:skill` agent runner, and do not fake a working CLI. The agent trial and grading are separate steps.

1. Pick one clean prompt from [prompts.md](prompts.md) and its matching fixture. Create a fresh throwaway checkout outside the repository with that fixture and its own signed Git baseline, so `git HEAD` exists before any edits:

   ```sh
   trial=/tmp/cohort-trial-frozen
   rm -rf "$trial"
   mkdir -p "$trial"
   cp -R evals/monochange-skill/fixtures/cohort-setup-frozen-release-cuts/. "$trial/"
   (cd "$trial" && git init -b main -q && git add -A && git commit -S -qm 'chore: trial baseline')
   ```

   Use `cohort-setup-rolling-bindings` for the second prompt. The proposed candidate guide is already at `docs/release-cohorts-proposed.md`; give the agent no grading rubric, no scenario checks, and no prior feedback.

2. Start a fresh DeepSeek V4.1 Flash agent with only that workspace and the chosen clean prompt. Ask it to make its first-attempt file edits and stop without questions or follow-up feedback, returning `git diff` as its first file diff. Keep the session's submitted Bash command log; do not iterate or coach before grading.

3. Save the first diff and command log outside the repository, for example `.work/cohort-setup/first-file.diff` and `.work/cohort-setup/commands.log` under `evals/monochange-skill/` (both git-ignored). Do not commit or edit the fixture again before saving the diff.

4. Separately grade that diff with the **pinned built CLI**, never a `PATH` binary. Build from the checkout and optionally snapshot the executable under its required filename `monochange`:

   ```sh
   devenv shell -- cargo build -p monochange
   # Optional immutable snapshot for comparing batches:
   # export MONOCHANGE_EVAL_CLI_PATH=/absolute/pinned/bin/monochange

   node evals/monochange-skill/cohort-setup/grade.ts \
     --scenario cohort-setup-frozen-release-cuts \
     --diff /absolute/path/to/first-file.diff \
     --commands /absolute/path/to/commands.log
   ```

   `lib/paths.ts` resolves `<repo>/target/debug/monochange` or `MONOCHANGE_EVAL_CLI_PATH` and never falls back to `PATH`. The grader copies the static fixture, initializes and commits its Git baseline, applies the submitted diff, grades a separate isolated copy with `gradeAll`, and runs the support probes first. If the CLI lacks `cohorts list` or `--cohort`, the support check fails and the run exits nonzero; missing command evidence fails closed for command transcript checks. The grader prints each check and exits 0 only when the support check and every check pass.

## Checks and limits

Both scenarios grade:

- support probes before edits, exact `monochange step validate` (no `--format`), and no mutating/unscoped release fallback;
- real `monochange cohorts list --format json` ownership/pending paths/strategy/Latest plus parsed `prepare-release --cohort ... --dry-run --format json` isolation and unconsumed changesets;
- effective TOML configuration, including rejection of the `[package.app.pull_requests]` wrong-path trap, unchanged global title/branch/template settings, grouping (`bindings` once), branch-collision overrides, consuming `cross_cohort_bumps = "error"` blocking runtime planning when an SDK bump is required, one note per cohort split, preserved Latest, unchanged docs/default behavior, and unchanged manifests/release state;
- graded-copy Git HEAD and no publishing/tagging/pushing/release mutations.

The transcripts are lexical checks, not a shell sandbox. The fixtures are small static synthetic workspaces. The current checkout's built CLI does not support release cohorts yet; therefore positive-path execution cannot pass until the feature lands, and only unsupported-CLI rejection and incorrect-answer rejection are demonstrated here. Do not weaken the support precheck or add a fake working CLI to manufacture a pass.
