# CI gatekeeper evaluation harness

Evaluates `monochange ci decide --format json` across 20 realistic scenarios, all 4 rigor levels (`lenient`, `balanced`, `strict`, `pedantic`), 3 repetitions per cell, and 2 prompt contexts (`names-only` vs `names-plus-diffs`) against `opencode-go` or `openrouter`.

## Structure

- `fixtures/workspace/` — Cargo workspace (`core`, `ui`, `ios_host`, `android_host`, `desktop_host`, `cli`, plus `docs/`, `apple/`, `android/`, `locales/`) and `monochange.toml` configuring `lint`, `unit`, `ios`, `android`, `desktop`, and `docs-site`.
- `scenarios/*.json` — 20 scenario definitions with changed files, realistic diff snippets, PR title/body, and per-rigor ground-truth expectations (`must-run`, `must-skip`, `either`).
- `smoke.ts` — Standalone single-request smoke check exercising `[ci.model]` preset URL directly (or `--mock` against a local server via `--api-url`). Supports `--provider opencode-go|openrouter`, `--model <id>`, and `--api-key-env <NAME>`.
- `run.ts` — Full evaluation matrix runner (`lib/matrix.ts`) with upfront precondition checks (CLI `--version`, binary SHA-256, banned-model guard refusing every DeepSeek Pro model variant case-insensitively, and baseline validation when `--compare-results <path>` is passed), a direct preset-URL smoke check first in `--live` mode, a localhost `127.0.0.1` per-run-bound proxy passed via `--api-url`, separate `ok` / `provider-failed` / `cli-failed` classification, routed upstream provider and cost capture, incremental JSONL persistence, and a final check ensuring neither the API key nor any local path or username appears in any written artifact.

## Provider and model flags

- `--provider opencode-go|openrouter` (default `opencode-go`).
- `--model <id>`: defaults to `deepseek-v4.1-flash` on `opencode-go`; **required** on `openrouter` (no default). Every DeepSeek Pro model variant (e.g. `deepseek-v4-pro`, `opencode-go/deepseek-v4-pro`, `deepseek/deepseek-v4-pro-0813`, `~deepseek/deepseek-pro-latest`) is refused case-insensitively on every provider before smoke or any request is made.
- `--api-key-env <NAME>`: defaults to `OPENCODE_API_KEY` on `opencode-go` and `OPENROUTER_API_KEY` on `openrouter`.
- `--compare-results <path>`: loads an earlier `results.json` and adds a baseline comparison section to `report.md` (raw-model FN/FP, failure kinds, latency, and gate metrics marked as not comparable when gate rules changed).
- Timeout defaults are strictly ordered: CLI `REQUEST_TIMEOUT` (60 s) < proxy upstream limit (75 s) < CLI kill limit (90 s).

## Commands

1. Build the CLI binary first inside `devenv shell`:

```bash
devenv shell -- env CARGO_BUILD_JOBS=4 cargo build -p monochange
```

2. List scenarios and planned request counts:

```bash
pnpm node evals/ci-gatekeeper/run.ts --list
```

3. Run offline end-to-end against the built-in local mock server (both providers, optionally comparing against a baseline):

```bash
# opencode-go (default model: deepseek-v4.1-flash)
pnpm node evals/ci-gatekeeper/smoke.ts --mock --provider opencode-go
pnpm node evals/ci-gatekeeper/run.ts --mock --provider opencode-go \
  --output /tmp/ci-eval-go-report.md --raw-output /tmp/ci-eval-go-results.json

# openrouter (--model is required)
pnpm node evals/ci-gatekeeper/smoke.ts --mock --provider openrouter --model deepseek/deepseek-v4.1-flash-1017 --api-key-env OPENROUTER_API_KEY
pnpm node evals/ci-gatekeeper/run.ts --mock --provider openrouter --model deepseek/deepseek-v4.1-flash-1017 \
  --api-key-env OPENROUTER_API_KEY --compare-results <path-to-go-baseline-results.json> \
  --output /tmp/ci-eval-or-report.md --raw-output /tmp/ci-eval-or-results.json
```

4. Run a live evaluation (direct preset-URL smoke check + full 480-request matrix) from `/tmp` **outside `devenv shell`** — never wrap `devenv shell` with `monosecret`, because `devenv.yaml` enables `clean` mode and strips key variables:

```bash
# opencode-go
cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci gatekeeper evals" --include OPENCODE_API_KEY -- \
  pnpm node <repo>/evals/ci-gatekeeper/run.ts --live --provider opencode-go --api-key-env OPENCODE_API_KEY

# openrouter (with comparison against a saved Go baseline results.json)
cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci gatekeeper evals" --include OPENROUTER_API_KEY -- \
  pnpm node <repo>/evals/ci-gatekeeper/run.ts --live --provider openrouter --model deepseek/deepseek-v4.1-flash-1017 \
  --api-key-env OPENROUTER_API_KEY --compare-results <path-to-go-baseline-results.json>
```

## Decision-model arm (`gemini-decision-1` & `gpt-6-luna-decision`)

`smoke-decision.ts` and `run-decision.ts` evaluate OpenCode Go's System One decision models (`POST https://opencode.ai/inference/go/systemone/v1/systemone`, generic `User-Agent: ci-gatekeeper-eval/1.0`, no `x-opencode-session`) across the same 20 scenarios, 4 rigors, 2 prompt modes, and 3 repetitions. Untuned fixed thresholds (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`; tie `p >= threshold` runs; no skip margin) convert each job's `noul` probability into a verdict (leaving out missing/invalid/out-of-range jobs), and every gate verdict is produced by running the built `target/debug/monochange` CLI against a local mock chat bridge. Hard caps default to `--max-requests 300` and `--max-cost-usd 0.25` (checked before every request) and stop immediately without retry on `401`/`402`/`403`/`429` or cap exhaustion. Outputs default to `decision-report.md` (no raw JSON) and git-ignored `decision-results.json` / `decision-results.jsonl`.

1. Offline `--mock` preflight (smoke + full matrix through the built CLI):

```bash
pnpm node evals/ci-gatekeeper/smoke-decision.ts --mock
pnpm node evals/ci-gatekeeper/run-decision.ts --mock \
  --output /tmp/ci-eval-decision-mock-report.md \
  --raw-output /tmp/ci-eval-decision-mock-results.json
```

2. Live evaluation (smoke first + matrix) from `/tmp` **outside `devenv shell`**:

```bash
cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci gatekeeper decision evals" --include OPENCODE_API_KEY -- \
  pnpm node <repo>/evals/ci-gatekeeper/run-decision.ts --live --api-key-env OPENCODE_API_KEY
```

## Decision-model v2 tuning harness (40-scenario tune/holdout protocol)

See [report-decision-v2.md](./report-decision-v2.md) for the live `-r4` tune/holdout results and why `DEFAULT_DECISION_THRESHOLDS` remains at `0.70 / 0.50 / 0.30 / 0.05`.

`run-decision-v2.ts` drives the built `monochange ci decide --provider opencode-go-decision` binary directly against the frozen 40-scenario v2 suite (`scenarios-decision-v2/`, stratified 50/50 in `split.json` across 8 strata into 20 `tune` and 20 `holdout` scenarios, with paired scenario groups kept in the same split) and the polyglot `fixtures/workspace-v2/` workspace (`lint`, `unit`, `ios`, `android`, `desktop`, `docs-site`, `cli-telemetry`, `web`, `security`). Every command verifies all 40 scenario SHA-256 hashes, all 76 fixture file SHA-256 hashes under `fixtures/workspace-v2/`, and `manifestSha256` against `split.json` before running. Recordings, incremental `.jsonl` journals, and `.evaluated.json` markers are never committed (write them under `/tmp` or git-ignored paths).

Run offline commands inside `devenv shell` so `cargo` uses the repo's pinned toolchain without triggering rustup downloads (the harness also sets `RUSTUP_AUTO_INSTALL=0`, `CARGO_NET_OFFLINE=true`, and `RUSTUP_TOOLCHAIN` when `cargo` is a rustup shim, and runs an offline `cargo metadata` preflight on the fixture).

Caps default to `--max-requests 120` and `--max-cost-usd 0.10` (checked before every upstream request), stopping immediately with no retry on any HTTP `4xx` response (`400`–`499`, checked before reading the response body) and stopping after 3 consecutive `5xx` responses (`500`–`599`), while appending each completed entry to `<recording-output>.jsonl` (opened only after preflight, without truncating prior attempts). Replay verifies exact request-body SHA-256, canonical request equality, strict recording `mode` (`record` or `mock`), no foreign or duplicate cells, and CLI binary SHA-256. Holdout capture (`--mock` or `--record` with `--split holdout`) is blind and reports only completeness and reliability (never FN/FP or labels). `--sweep` and `--replay` refuse `holdout` recordings; `--evaluate-holdout` requires `--tune-recording <path>` alongside `--thresholds <vector>`, re-hashes the tune recording and re-derives the candidate vector via sweep to verify an exact match, covers both models (`gpt-6-luna-decision` and `gemini-decision-1`) in a single one-shot invocation, refuses mock vectors/recordings unless `--mock` is passed, writes `<recording>.evaluated.json` beside the holdout recording (refusing repeat evaluation on that path unless `--force-reevaluate` is passed), and checks the hard bar (**0 gate FN** at `balanced`, `strict`, and `pedantic`, names-only, for both models).

Run the offline harness tests with:

```bash
devenv shell -- test:ci-eval-v2
```

Build the CLI binary first (`devenv shell -- env CARGO_BUILD_JOBS=4 cargo build -p monochange`), then run the maintainer workflow from the repository root in order using distinct, mode-labelled paths (live steps run inside subshells so your shell stays in the repository root):

1. **Mock preflight** (offline, inside `devenv shell`; verifies CLI integration, planted-miss detection, sweep mechanics, blind holdout capture, and mock holdout evaluation):

```bash
pnpm node evals/ci-gatekeeper/run-decision-v2.ts --mock --split tune \
  --recording-output /tmp/decision-v2-mock-tune.recording.json \
  --output /tmp/decision-v2-mock-tune.md
pnpm node evals/ci-gatekeeper/run-decision-v2.ts --sweep /tmp/decision-v2-mock-tune.recording.json \
  --vector-output /tmp/decision-v2-mock-vector.json \
  --output /tmp/decision-v2-mock-sweep.md
pnpm node evals/ci-gatekeeper/run-decision-v2.ts --mock --split holdout \
  --recording-output /tmp/decision-v2-mock-holdout.recording.json \
  --output /tmp/decision-v2-mock-holdout.md
pnpm node evals/ci-gatekeeper/run-decision-v2.ts --evaluate-holdout /tmp/decision-v2-mock-holdout.recording.json \
  --tune-recording /tmp/decision-v2-mock-tune.recording.json \
  --thresholds /tmp/decision-v2-mock-vector.json \
  --mock \
  --output /tmp/decision-v2-mock-holdout-eval.md
```

2. **Record tune** (live, run from a subshell in `/tmp` **outside `devenv shell`** so `monosecret` passes `OPENCODE_API_KEY` without changing your working directory; `--api-key-env` takes whatever environment variable name your secret store exports):

```bash
(
  REPO_ROOT="$(pwd)"
  cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci decision v2 record tune" --include OPENCODE_API_KEY -- \
    pnpm node "$REPO_ROOT/evals/ci-gatekeeper/run-decision-v2.ts" --record --split tune \
    --api-key-env OPENCODE_API_KEY \
    --recording-output /tmp/decision-v2-live-tune.recording.json \
    --output /tmp/decision-v2-live-tune-record.md
)
```

3. **Sweep** (offline, tune recording only, outputs frozen live candidate vector JSON):

```bash
pnpm node evals/ci-gatekeeper/run-decision-v2.ts --sweep /tmp/decision-v2-live-tune.recording.json \
  --vector-output /tmp/decision-v2-live-candidate-vector.json \
  --output /tmp/decision-v2-live-sweep.md
```

4. **Record holdout** (live, blind completeness-only capture in a separate recording file, from a subshell in `/tmp` **outside `devenv shell`**):

```bash
(
  REPO_ROOT="$(pwd)"
  cd /tmp && monosecret run -f ~/monosecret.toml -P default --reason "ci decision v2 record holdout" --include OPENCODE_API_KEY -- \
    pnpm node "$REPO_ROOT/evals/ci-gatekeeper/run-decision-v2.ts" --record --split holdout \
    --api-key-env OPENCODE_API_KEY \
    --recording-output /tmp/decision-v2-live-holdout.recording.json \
    --output /tmp/decision-v2-live-holdout-record.md
)
```

5. **Evaluate holdout** (offline, one-shot check across both models, re-verifying the candidate vector against `--tune-recording`):

```bash
pnpm node evals/ci-gatekeeper/run-decision-v2.ts --evaluate-holdout /tmp/decision-v2-live-holdout.recording.json \
  --tune-recording /tmp/decision-v2-live-tune.recording.json \
  --thresholds /tmp/decision-v2-live-candidate-vector.json \
  --output /tmp/decision-v2-live-holdout-eval.md
```

### Post-hoc label changes

The holdout half was unrecorded and unseen when this change was made:

| Date       | Scenario                              | Job    | Change                                                      | Observed tune `noul`                                      | Reason                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ---------- | ------------------------------------- | ------ | ----------------------------------------------------------- | --------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2026-12-02 | `v2-08-desktop-menus-and-icon` (tune) | `unit` | `must-run` → `either` (lenient, balanced, strict, pedantic) | `gpt-6-luna-decision` `0.12`, `gemini-decision-1` `0.032` | Changed after the live tune recording showed both models and the graph skipping `unit`. `crates/desktop_host/src/lib.rs` embeds `desktop/menus.json` and `desktop/icons/app.svg` via `include_str!` under paths hidden from `unit` by the fixture ignore/path config, which cannot be derived from file names; the right fix belongs in repository config (remove compiled-in assets from `[ci.ignore]` or list them in the job's `paths`). |

### Trust boundary

This harness is an offline maintainer evaluation tool for selecting four threshold numbers, not an adversarial security boundary.

- **What the guards prevent (accidental misuse):** picking the wrong split or stale vector, mixing `mock` and `record` artifacts, evaluating an unverified or mismatched vector against a tune recording, peeking at holdout FN/FP during capture, accidentally re-evaluating the same holdout recording path twice, ingesting partial/non-2xx/foreign/duplicate cells, mutating frozen scenario or fixture files, or triggering unintended rustup toolchain downloads.
- **What relies on the trusted maintainer:**
  - deleting or hand-editing local `.evaluated.json` marker files, copying a holdout recording to a new filename to bypass a path-based marker, running two holdout evaluations concurrently on the same file, or performing coordinated manual edits to both a recording's `mode` field and its paired vector's `sourceMode`;
  - raw capture files contain per-job probabilities, so deliberately joining them to the frozen labels can score the holdout outside the CLI;
  - local digests bind artifacts to each other and can be recomputed after deliberate edits.
- **Fixture scope note:** the `ios` and `android` fixture jobs check only their Rust host crates (`cargo check -p ios_host` / `cargo check -p android_host`) rather than stubbing an Xcode project or Gradle wrapper, which is why native bundle assets and Gradle inputs are labeled `either`.
