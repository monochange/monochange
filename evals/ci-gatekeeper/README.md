# CI gatekeeper evaluation harness

Evaluates `monochange ci decide --format json` across 20 realistic scenarios, all 4 rigor levels (`lenient`, `balanced`, `strict`, `pedantic`), 3 repetitions per cell, and 2 prompt contexts (`names-only` vs `names-plus-diffs`) against DeepSeek V4.1 Flash (`opencode-go` / `deepseek-v4.1-flash`).

## Structure

- `fixtures/workspace/` — Cargo workspace (`core`, `ui`, `ios_host`, `android_host`, `desktop_host`, `cli`, plus `docs/`, `apple/`, `android/`, `locales/`) and `monochange.toml` configuring `lint`, `unit`, `ios`, `android`, `desktop`, and `docs-site`.
- `scenarios/*.json` — 20 scenario definitions with changed files, realistic diff snippets, PR title/body, and per-rigor ground-truth expectations (`must-run`, `must-skip`, `either`).
- `smoke.ts` — Single-request smoke check exercising `[ci.model]` preset URL directly (or `--mock` against a local server via `--api-url`).
- `run.ts` — Full evaluation matrix runner with a localhost `127.0.0.1` proxy passed via `--api-url`, separate model/gate/`would_run` scoring, repetition agreement, latency/token metrics, report generation, and a final check ensuring the API key never appears in any written output.

## Commands

Build the CLI first inside `devenv shell`:

```bash
devenv shell -- env CARGO_BUILD_JOBS=4 cargo build -p monochange
```

List scenarios and planned request counts:

```bash
pnpm node evals/ci-gatekeeper/run.ts --list
```

Run offline end-to-end against the built-in local mock server:

```bash
pnpm node evals/ci-gatekeeper/smoke.ts --mock
pnpm node evals/ci-gatekeeper/run.ts --mock --output /tmp/ci-eval-mock-report.md --raw-output /tmp/ci-eval-mock-results.json
```

Run live (supplying `OPENCODE_API_KEY` in the runner's environment; note that `devenv.yaml` enables `clean` and strips unlisted environment variables, so wrap the runner directly rather than passing secrets through `devenv shell`):

```bash
pnpm node evals/ci-gatekeeper/run.ts --live
```
