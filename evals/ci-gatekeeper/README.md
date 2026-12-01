# CI gatekeeper evaluation harness

Evaluates `monochange ci decide --format json` across 20 realistic scenarios, all 4 rigor levels (`lenient`, `balanced`, `strict`, `pedantic`), 3 repetitions per cell, and 2 prompt contexts (`names-only` vs `names-plus-diffs`) against DeepSeek V4.1 Flash (`opencode-go` / `deepseek-v4.1-flash`).

## Structure

- `fixtures/workspace/` — Cargo workspace (`core`, `ui`, `ios_host`, `android_host`, `desktop_host`, `cli`, plus `docs/`, `apple/`, `android/`, `locales/`) and `monochange.toml` configuring `lint`, `unit`, `ios`, `android`, `desktop`, and `docs-site`.
- `scenarios/*.json` — 20 scenario definitions with changed files, realistic diff snippets, PR title/body, and per-rigor ground-truth expectations (`must-run`, `must-skip`, `either`).
- `smoke.ts` — Standalone single-request smoke check exercising `[ci.model]` preset URL directly (or `--mock` against a local server via `--api-url`). Supports `--api-key-env <NAME>` (default `OPENCODE_API_KEY`).
- `run.ts` — Full evaluation matrix runner (`lib/matrix.ts`) with upfront precondition checks (including CLI `--version` and binary SHA-256), a direct preset-URL smoke check first in `--live` mode, a localhost `127.0.0.1` per-run-bound proxy passed via `--api-url` that forwards only `x-opencode-session` (validated UUID), separate `ok` / `provider-failed` / `cli-failed` run classification, honest coverage and `n/a` reporting, incremental JSONL persistence, and a final check ensuring neither the API key nor any local path or username appears in any written artifact.

## Commands

1. Build the CLI binary first inside `devenv shell`:

```bash
devenv shell -- env CARGO_BUILD_JOBS=4 cargo build -p monochange
```

2. List scenarios and planned request counts:

```bash
pnpm node evals/ci-gatekeeper/run.ts --list
```

3. Run offline end-to-end against the built-in local mock server:

```bash
pnpm node evals/ci-gatekeeper/smoke.ts --mock
pnpm node evals/ci-gatekeeper/run.ts --mock --output /tmp/ci-eval-mock-report.md --raw-output /tmp/ci-eval-mock-results.json
```

4. Run the single live evaluation (direct preset-URL smoke check + full 480-request matrix) from `/tmp` **outside `devenv shell`** — never wrap `devenv shell` with `monosecret`, because `devenv.yaml` enables `clean` mode and strips the key variable. Use `--api-key-env <NAME>` (default `OPENCODE_API_KEY`) to select the environment variable holding the API key:

```bash
cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci gatekeeper evals" --include OPENCODE_API_KEY -- pnpm node <repo>/evals/ci-gatekeeper/run.ts --live --api-key-env OPENCODE_API_KEY
```
