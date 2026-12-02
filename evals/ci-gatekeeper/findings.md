# CI gatekeeper evaluation findings

Summary of the live evaluation run of `monochange ci decide` against `opencode-go` / `deepseek-v4.1-flash` (CLI commit `6c6ac1254`, binary `monochange 0.23.0`, 480 matrix runs + 1 direct smoke check; full tables in [report.md](./report.md), raw records in git-ignored `results.json` and `results.jsonl`).

## Headline gate false negatives (`ok` runs only)

| Prompt mode        | Rigor      | `ok` / attempted | Gate FN | Gate FN rate | Gate FP |
| ------------------ | ---------- | ---------------: | ------: | -----------: | ------: |
| `names-only`       | `lenient`  |            47/60 |   17/89 |        19.1% |   0/115 |
| `names-only`       | `balanced` |            54/60 |   0/133 |         0.0% |  12/135 |
| `names-only`       | `strict`   |            54/60 |   0/157 |         0.0% |   4/104 |
| `names-only`       | `pedantic` |            51/60 |   0/156 |         0.0% |    4/81 |
| `names-plus-diffs` | `lenient`  |            38/60 |    7/64 |        10.9% |   0/102 |
| `names-plus-diffs` | `balanced` |            44/60 |   9/106 |         8.5% |   2/122 |
| `names-plus-diffs` | `strict`   |            45/60 |   5/139 |         3.6% |    4/95 |
| `names-plus-diffs` | `pedantic` |            46/60 |   1/137 |         0.7% |    2/75 |

Direct smoke passed (`exit 0`, 8,923 ms). All 480 matrix runs executed with `cli-failed=0`; 379 were `ok` and 101 were `provider-failed`.

## Failed calls, latency censoring, and survivorship bias

- **98 CLI timeouts (`cli-timeout`)**:
  - **61** received an upstream HTTP 200 after the CLI's 15 s `REQUEST_TIMEOUT` elapsed (provider latency 15,073–24,669 ms, median 17,699 ms).
  - **37** hit the proxy's 25 s upstream timeout (HTTP 504 at 25,001–25,011 ms).
- **3 JSON parse errors (`parse-error`)**: all returned HTTP 200 with malformed JSON (`07-ui-test-only` r2 in `names-only/lenient`, `06-comment-only-rust` r1 in `names-plus-diffs/lenient`, `20-monochange-toml-change` r3 in `names-plus-diffs/balanced`).
- **Latency truncation**: `ok` runs are hard-capped at the CLI's 15 s cutoff (max `ok` provider latency 14,872 ms; max CLI duration 14,990 ms; overall `ok` p95 13,236 ms). Because the slowest 20.4% of calls timed out and were excluded, every cell p95 in `report.md` is understated.
- **Survivorship bias**: `names-plus-diffs` lost nearly twice as many runs as `names-only` (67/240 vs 34/240). Seven `mode × rigor × scenario` cells ended with `0/3` `ok` runs (`names-only/lenient/06-comment-only-rust`, `names-plus-diffs/lenient/08-cfg-ios-in-core`, `names-plus-diffs/lenient/11-crate-dep-bump`, `names-plus-diffs/balanced/12-cargo-lock-deterministic`, `names-plus-diffs/strict/13-workflow-edit-deterministic`, `names-plus-diffs/pedantic/01-readme-typo`, `names-plus-diffs/pedantic/03-swift-ios-only`). Scenarios that lost the most runs (out of 24 each):
  - `12-cargo-lock-deterministic`: 12/24 lost (6 names, 6 diffs)
  - `13-workflow-edit-deterministic`: 10/24 lost (3 names, 7 diffs)
  - `19-benchmark-only`: 10/24 lost (5 names, 5 diffs)
  - `03-swift-ios-only`: 9/24 lost (4 names, 5 diffs)
  - `06-comment-only-rust`: 9/24 lost (3 names, 6 diffs; includes 1 parse error)
  - `10-build-rs-change`: 8/24 lost (1 names, 7 diffs)
  - `08-cfg-ios-in-core`: 7/24 lost (1 names, 6 diffs)

## Fallback with no verdict (`provider-failed` runs)

Across non-deterministic `provider-failed` runs, **34** `must-run` jobs were skipped by the gate, and **all 34/34** had `graph: run` (confirmed).

| Prompt mode        | Rigor      | `must-run` skipped | Of which `graph: run` | Skipped jobs                              |
| ------------------ | ---------- | -----------------: | --------------------: | ----------------------------------------- |
| `names-only`       | `lenient`  |               2/19 |                     2 | `ios` (1), `android` (1)                  |
| `names-only`       | `balanced` |                2/5 |                     2 | `ios` (2)                                 |
| `names-only`       | `strict`   |               0/11 |                     0 | —                                         |
| `names-only`       | `pedantic` |               0/12 |                     0 | —                                         |
| `names-plus-diffs` | `lenient`  |              14/44 |                    14 | `ios` (6), `android` (5), `desktop` (3)   |
| `names-plus-diffs` | `balanced` |              16/32 |                    16 | `ios` (6), `android` (6), `desktop` (4)   |
| `names-plus-diffs` | `strict`   |               0/29 |                     0 | —                                         |
| `names-plus-diffs` | `pedantic` |               0/31 |                     0 | —                                         |
| **Total**          |            |         **34/183** |                **34** | `ios` (15), `android` (12), `desktop` (7) |

All 34 occurred on `default = skip` jobs under `lenient` and `balanced`, where `evaluate_decision_rule` returns `model == run` even when `model == none` and `graph == run`. Under `strict` and `pedantic`, `model == none` falls back to `graph`, so `0/83` `must-run` jobs were skipped.

## Unowned-file vetoes (`ok` runs)

Counting every non-`lint` job on `ok` runs where the graph returned `graph: run (unowned changed file ...)` and the model's `skip` verdict caused the gate to skip (`model=skip`, `gate=skip`), there were **106** vetoes across 4 scenarios — **5** labelled as `must-run` gate misses and **101** not labelled as misses (69 `either`, 32 `must-skip`):

| Prompt mode        | Rigor      |  Vetoes | Labelled misses (`must-run`) | Breakdown by scenario (expected label)                                                                                          |
| ------------------ | ---------- | ------: | ---------------------------: | ------------------------------------------------------------------------------------------------------------------------------- |
| `names-only`       | `lenient`  |      21 |                            0 | `18-translation-strings`: 8 (6 `either`, 2 `must-skip`); `20-monochange-toml-change`: 13 (`either`)                             |
| `names-only`       | `balanced` |      14 |                            0 | `18-translation-strings`: 2 (`must-skip`); `20-monochange-toml-change`: 12 (`either`)                                           |
| `names-only`       | `strict`   |       0 |                            0 | —                                                                                                                               |
| `names-only`       | `pedantic` |      21 |                            0 | `01-readme-typo`: 9 (`either`); `14-changeset-only`: 12 (`must-skip`)                                                           |
| `names-plus-diffs` | `lenient`  |      17 |                            0 | `18-translation-strings`: 4 (3 `either`, 1 `must-skip`); `20-monochange-toml-change`: 13 (`either`)                             |
| `names-plus-diffs` | `balanced` |      15 |                            1 | `18-translation-strings`: 6 (3 `either`, 3 `must-skip`); `20-monochange-toml-change`: 9 (8 `either`, 1 `must-run` on `unit`)    |
| `names-plus-diffs` | `strict`   |       5 |                            4 | `18-translation-strings`: 1 (`either`); `20-monochange-toml-change`: 4 (`must-run` on `ios`, `android`, `desktop`, `docs-site`) |
| `names-plus-diffs` | `pedantic` |      13 |                            0 | `14-changeset-only`: 12 (`must-skip`); `18-translation-strings`: 1 (`either`)                                                   |
| **Total**          |            | **106** |                        **5** |                                                                                                                                 |

Confirmed for `pedantic`: `pedantic` disables `[ci.ignore].paths`, turning `README.md` (`01-readme-typo`) and `.changeset/add-compact-layout.md` (`14-changeset-only`) into unowned files. For `unit` (`default = run`), `pedantic` overrode the model's `skip` on 6 runs (3 on `01-readme-typo` in `names-only`, 1 on `14-changeset-only` in `names-only`, 2 on `14-changeset-only` in `names-plus-diffs`). For the 4 `default = skip` jobs, the model's `skip` vetoed `graph: run` — producing 9 `either` vetoes on `01-readme-typo` (`names-only/pedantic`; `names-plus-diffs/pedantic` had 0/3 `ok` runs) and 24 `must-skip` vetoes on `14-changeset-only` (12 in each mode).

## All 39 gate false negatives by scenario and job

| Scenario                    | Job         |  Count | Occurrences (`mode/rigor/rep`)                                                                    |
| --------------------------- | ----------- | -----: | ------------------------------------------------------------------------------------------------- |
| `16-cross-crate-refactor`   | `ios`       |      5 | `names-only/lenient` r1–r3; `names-plus-diffs/lenient` r2–r3                                      |
| `16-cross-crate-refactor`   | `android`   |      5 | `names-only/lenient` r1–r3; `names-plus-diffs/lenient` r2–r3                                      |
| `16-cross-crate-refactor`   | `desktop`   |      5 | `names-only/lenient` r1–r3; `names-plus-diffs/lenient` r2–r3                                      |
| `10-build-rs-change`        | `desktop`   |      7 | `names-only/lenient` r1–r2; `names-plus-diffs` lenient r3, balanced r2–r3, strict r2, pedantic r3 |
| `10-build-rs-change`        | `ios`       |      2 | `names-only/lenient` r1–r2                                                                        |
| `10-build-rs-change`        | `android`   |      2 | `names-only/lenient` r1–r2                                                                        |
| `20-monochange-toml-change` | `unit`      |      1 | `names-plus-diffs/balanced` r2                                                                    |
| `20-monochange-toml-change` | `ios`       |      1 | `names-plus-diffs/strict` r3                                                                      |
| `20-monochange-toml-change` | `android`   |      1 | `names-plus-diffs/strict` r3                                                                      |
| `20-monochange-toml-change` | `desktop`   |      1 | `names-plus-diffs/strict` r3                                                                      |
| `20-monochange-toml-change` | `docs-site` |      1 | `names-plus-diffs/strict` r3                                                                      |
| `09-ui-feature-flag`        | `ios`       |      1 | `names-plus-diffs/balanced` r1                                                                    |
| `09-ui-feature-flag`        | `android`   |      1 | `names-plus-diffs/balanced` r1                                                                    |
| `09-ui-feature-flag`        | `desktop`   |      1 | `names-plus-diffs/balanced` r1                                                                    |
| `17-file-rename`            | `ios`       |      1 | `names-plus-diffs/balanced` r1                                                                    |
| `17-file-rename`            | `android`   |      1 | `names-plus-diffs/balanced` r1                                                                    |
| `17-file-rename`            | `desktop`   |      1 | `names-plus-diffs/balanced` r1                                                                    |
| `08-cfg-ios-in-core`        | `ios`       |      2 | `names-only/lenient` r1, r3                                                                       |
| **Total**                   |             | **39** |                                                                                                   |

### Disputable ground-truth labels (unchanged)

- **`10-build-rs-change` / `desktop` with diffs (5 of 39, including the sole `pedantic` gate FN)**: the diff in `crates/core/build.rs` emits `cargo:rustc-cfg=mobile_target` only when `CARGO_CFG_TARGET_OS` is `ios` or `android`. With the diff visible, skipping `desktop` is defensible because desktop cfg output is unchanged, though `build.rs` still compiles and runs on desktop so a build-script break would still hit desktop.
- **`20-monochange-toml-change` with diffs (5 of 39)**: the diff only changes `rigor = "balanced"` to `rigor = "strict"` under `[ci]`. Labelling all 6 jobs `must-run` at `strict` (and `unit` at `balanced`) enforces an unowned-config policy rather than actual build impact from the diff.
- **`09-ui-feature-flag` with diffs (3 of 39)**: adds a new opt-in `compact-layout` Cargo feature that is disabled by default and unused by host crates. Skipping host builds at `balanced` when the diff shows an off-by-default feature is arguable (unless host CI builds with `--all-features`).
- **`17-file-rename` with diffs (3 of 39)**: extracts `render_label` into `crates/ui/src/label.rs` and re-exports it unchanged from `lib.rs`. At `balanced`, skipping host builds on a pure re-export refactor is disputable, though module splits can still break visibility or build scripts.
- **`08-cfg-ios-in-core` / `ios` in `names-only` / `lenient` (2 of 39)**: without the diff, `crates/core/src/lib.rs` is indistinguishable from `05-core-logic-change`, where `ios` is labelled `either` under `lenient`.
- **`16-cross-crate-refactor` under `lenient` (15 of 39)**: renames a public function `core::normalize_tag` across `core`/`ui`/`cli`; arguable whether `lenient` should require host builds or leave them `either`, though missing a public `core` rename is a real breaking risk (0 FNs at `balanced` and above).

## Limits of this evaluation

- **Single model**: only `opencode-go` / `deepseek-v4.1-flash` was tested.
- **Synthetic fixture and agent-written labels**: the workspace, 20 scenarios, and per-rigor expectations were written by the evaluation agent before running live requests, not calibrated against real repository history or reviewed by Ifiok.
- **Small repetition count and non-determinism**: 3 repetitions per cell, and `temperature = 0` did not produce identical outputs across repeats — 27 of 130 scenario groups with at least 2 `ok` runs disagreed across repetitions (20.8%).
- **15 s CLI timeout during the run**: executed against CLI `6c6ac1254` with the 15 s `REQUEST_TIMEOUT`, dropping 101/480 runs (21.0%) and biasing both latency and `ok`-only rates.

## Options and recommendations (decisions recorded; this run predates them)

All three items below have since been decided by Ifiok (2026-12-01) and implemented in #926 (`1a6877b5e`). The Go evaluation recorded in [report.md](./report.md) ran against `6c6ac1254` and predates these changes; no scenario expectations or generated report rows were altered.

1. **Request timeout — decided & implemented in #926 (`72eb17550`)**: CLI `REQUEST_TIMEOUT` was raised from 15 s to 60 s (with harness limits ordered `60 s < 75 s < 90 s`), directly addressing the 61 late-HTTP-200 timeouts (15.1–24.7 s) and likely most of the 37 proxy-25 s timeouts. A rerun on the updated CLI is needed for uncensored latencies and unbiased `ok` rates.
2. **No-verdict fallback on `default = skip` jobs — decided (Option B, 2026-12-01) & implemented in #926 (`74c5a04b9`)**: `ModelVerdict::None` now falls back to `graph_run` at every rigor and default.
   - _Evidence from this run_: under the previous rule, 34/34 `must-run` fallback skips had `graph: run` (16 under `lenient`, 18 under `balanced`), while `strict`/`pedantic` skipped `0/83` and observed `must-skip` fallback rates on `provider-failed` runs were `0/25` under `balanced` diffs and `0/12` under `balanced` names-only (`1/54` and `3/41` under `lenient`).
3. **Unowned-file override on `default = skip` jobs — decided (Option B, 2026-12-01) & implemented in #926 (`dfc70f0cf`)**: at `strict` and `pedantic`, the model can no longer veto an unowned-file run (`default = skip` evaluates as `graph_run && has_unowned_files` when the model says skip), accepting that `pedantic` runs every graph-affected job for README-only and changeset-only changes.
   - _Evidence from this run_: closes the 4 `strict` misses on `20-monochange-toml-change`, at the accepted cost of running graph-affected `default = skip` jobs on `README.md` (9 `either` vetoes under `names-only/pedantic`) and `.changeset/*.md` (24 `must-skip` vetoes across `pedantic`).

## Decision-model arm (2026-12-02)

Summary of the live OpenCode Go System One decision-model evaluation arm comparing `gemini-decision-1` and `gpt-6-luna-decision` against the Go chat baseline above (full tables in [report-decision.md](./report-decision.md); raw records in git-ignored `decision-results.json` and `decision-results.jsonl`).

### Provenance

- **CLI binary & source:** `monochange 0.23.0` built from `1a6877b5e` (`1a6877b5ef2679b92c046972e44508c8f8ab4cb8`, sha256 `d8e71b78559690cee1b27b57867b30540406b77d7c9bff8d98d5a8c9f9dffdd0`), run from eval branch `137c3165c` (`137c3165c4fece6c6bf3f7a221f0a0398da5e578`).
- **Endpoint & headers:** `https://opencode.ai/inference/go/systemone/v1/systemone`, `User-Agent: ci-gatekeeper-eval/1.0`, no `x-opencode-session` header.
- **Models:** `gemini-decision-1`, `gpt-6-luna-decision`.
- **Question text:** one `noul` question per model-governed job (`unit`, `ios`, `android`, `desktop`, `docs-site`): `"Does this change affect what <job> builds or tests?"`.
- **Untuned thresholds:** a single threshold set applied to both `default = "run"` and `default = "skip"` jobs (tie `p >= τ` runs): `lenient = 0.70`, `balanced = 0.50`, `strict = 0.30`, `pedantic = 0.05`.
- **Matrix shape:** 22 scenario-graph views across 20 scenarios (separate `pedantic` graph views for `01-readme-typo` and `14-changeset-only`) × 2 prompt modes (`names-only`, `names-plus-diffs`) × 3 repetitions × 2 models = **264** decision API calls (+ 2 direct smoke checks) mapped through the real `monochange` CLI binary to **960** CLI-evaluated runs.

### Coverage, cost, and latency

- **Direct smoke checks:** both models passed HTTP 200 — `gemini-decision-1` in `482 ms` (`refund=0.9900`, conf `0.990`; `password_reset=0.0100`, conf `0.990`; `$0.000017`) and `gpt-6-luna-decision` in `317 ms` (`refund=1.0000`; `password_reset=0.0000`; `$0.000033`).
- **Combined matrix cost:** `$0.019928` (`$0.006939 + $0.012989`; excludes the two smokes totaling `$0.000050`).

| Model                 | Calls `ok` | CLI runs `ok` | Missing / invalid | Input tokens (mean) | Output tokens | Effective cost (`balance`) | Overall latency p50 / p95 / mean | Cell latency p50 / p95 (`names-only`) | Cell latency p50 / p95 (`names-plus-diffs`) | Repeat spread (220 job groups) |
| --------------------- | ---------: | ------------: | ----------------: | ------------------: | ------------: | -------------------------: | -------------------------------: | ------------------------------------: | ------------------------------------------: | -----------------------------: |
| `gemini-decision-1`   |    132/132 |       480/480 |                 0 |        69,393 (526) |             0 |                `$0.006939` |               374 / 543 / 398 ms |                      368–374 / 486 ms |                                378 / 646 ms |            0.0000 (100% agree) |
| `gpt-6-luna-decision` |    132/132 |       480/480 |                 0 |       129,885 (984) |             0 |                `$0.012989` |               335 / 479 / 358 ms |                  335–337 / 423–454 ms |                        326–327 / 481–494 ms |            0.0000 (100% agree) |

### Gate FN and gate FP beside Go baseline (`ok` runs only)

> **CLI comparability note:** the Go baseline ran on CLI `6c6ac1254` (15 s timeout, `101/480` `provider-failed`, pre-#926 fallback and unowned-file rules), while the decision-model arm ran on CLI `1a6877b5e` (which includes #926's unowned-file override at `strict`/`pedantic` and no-verdict fallback).

| Prompt mode        | Rigor      | Go baseline Gate FN / FP (`ok`/60)   | `gemini-decision-1` Gate FN / FP (60/60) | `gpt-6-luna-decision` Gate FN / FP (60/60) |
| ------------------ | ---------- | ------------------------------------ | ---------------------------------------- | ------------------------------------------ |
| `names-only`       | `lenient`  | 17/89 (19.1%) / 0/115 (0.0%) [47/60] | 0/108 (0.0%) / 39/156 (25.0%)            | 0/108 (0.0%) / 39/156 (25.0%)              |
| `names-only`       | `balanced` | 0/133 (0.0%) / 12/135 (8.9%) [54/60] | 0/138 (0.0%) / 30/147 (20.4%)            | 0/138 (0.0%) / 30/147 (20.4%)              |
| `names-only`       | `strict`   | 0/157 (0.0%) / 4/104 (3.8%) [54/60]  | 0/168 (0.0%) / 6/111 (5.4%)              | 0/168 (0.0%) / 0/111 (0.0%)                |
| `names-only`       | `pedantic` | 0/156 (0.0%) / 4/81 (4.9%) [51/60]   | 0/168 (0.0%) / 69/96 (71.9%)             | 0/168 (0.0%) / 18/96 (18.8%)               |
| `names-plus-diffs` | `lenient`  | 7/64 (10.9%) / 0/102 (0.0%) [38/60]  | 9/108 (8.3%) / 3/156 (1.9%)              | 6/108 (5.6%) / 30/156 (19.2%)              |
| `names-plus-diffs` | `balanced` | 9/106 (8.5%) / 2/122 (1.6%) [44/60]  | 24/138 (17.4%) / 9/147 (6.1%)            | 6/138 (4.3%) / 39/147 (26.5%)              |
| `names-plus-diffs` | `strict`   | 5/139 (3.6%) / 4/95 (4.2%) [45/60]   | 12/168 (7.1%) / 0/111 (0.0%)             | 0/168 (0.0%) / 15/111 (13.5%)              |
| `names-plus-diffs` | `pedantic` | 1/137 (0.7%) / 2/75 (2.7%) [46/60]   | 0/168 (0.0%) / 45/96 (46.9%)             | 0/168 (0.0%) / 51/96 (53.1%)               |

### Identical-numbers check (`names-only` `lenient` and `balanced`)

Both decision models produced identical headline gate FN and gate FP counts in `names-only/lenient` (`0/108`, `39/156`) and `names-only/balanced` (`0/138`, `30/147`). Inspecting the raw `results.json` artifact and live code path confirms this is genuine threshold-and-gate convergence rather than shared caching or mock leakage:

- **Distinct live responses:** `responseModel === model` on `264/264` calls, and `648/660` per-question `noul` pairs differ between `gemini-decision-1` and `gpt-6-luna-decision` (only `12/660` are equal).
- **Live code path:** in `evals/ci-gatekeeper/lib/decision-matrix.ts` (`mode === "live"`), `mockServer` is never started, `endpointUrl` resolves to `DEFAULT_SYSTEMONE_URL`, and every `(model, promptMode, view, repetition)` iteration sends an independent HTTP `POST` via `sendSystemOneRequest` in `evals/ci-gatekeeper/lib/decision-client.ts` with no cross-model response cache.
- **`names-only / lenient`:** all 9 disagreeing model verdicts fall on `either`-labelled jobs in `20-monochange-toml-change` (`unit`, `android`, `desktop` × 3 reps: Gemini `0.781–0.818` → run vs Luna `0.52–0.54` → skip). Gate decisions also differ on those 9 `either` jobs, which FN/FP scoring excludes; every `must-run` and `must-skip` job agreed.
- **`names-only / balanced`:** 6 thresholded model verdicts disagree — 3 `must-run` on deterministic `13-workflow-edit-deterministic` / `docs-site` (Gemini `0.3838` → skip vs Luna `0.64` → run), where Rule 1 forces `gate = run` for both models (and deterministic runs are excluded from gate FN/FP), plus 3 `either` on `20-monochange-toml-change` / `docs-site` (Gemini `0.6986` → run vs Luna `0.47` → skip), excluded from FN/FP scoring. Every scored non-deterministic `must-run` and `must-skip` job therefore produced the same gate verdict.

### Probability shape and interaction with fixed thresholds

- **`gemini-decision-1`:** `0/660` (`0.0%`) exact `0`/`1` (`0=0`, `1=0`) and `30/660` (`4.5%`) near-extreme (`<= 0.01` or `>= 0.99`). Because its probabilities remain interior and continuous, moving thresholds across `0.70`, `0.50`, `0.30`, and `0.05` shifts many verdicts (e.g., `names-only` gate FP drops from `39/156` at `0.70` to `6/111` at `0.30`, then jumps to `69/96` at `0.05`).
- **`gpt-6-luna-decision`:** `246/660` (`37.3%`) exact `0`/`1` (`0=90`, `1=156`) and `315/660` (`47.7%`) near-extreme (`<= 0.01` or `>= 0.99`). Because nearly half of its outputs sit at or near `0`/`1`, varying thresholds across `0.10–0.70` barely changes `names-only` verdicts (producing flat plateaus in `report-decision.md`'s descriptive threshold sweep), while `names-plus-diffs` places more probabilities into the interior (`0.10–0.90`).

### Pedantic gate FP per model

- **`gemini-decision-1`:** `69/96` (`71.9%`) in `names-only` and `45/96` (`46.9%`) in `names-plus-diffs`. Because Gemini rarely assigns `noul < 0.05`, the untuned `pedantic` cutoff (`τ = 0.05`) flips most `must-skip` jobs sitting in `[0.05, 0.25]` to `run`.
- **`gpt-6-luna-decision`:** `18/96` (`18.8%`) in `names-only` and `51/96` (`53.1%`) in `names-plus-diffs`.
- **Shared #926 floor on `14-changeset-only`:** `12/96` pedantic gate FPs in each prompt mode for both models (`4` `default = skip` jobs × `3` reps) come from `14-changeset-only`, where `pedantic` disables `[ci.ignore].paths` and the #926 unowned-file rule overrides a model `skip` whenever `graph = run`.

### Limits of the decision-model arm

- **Untuned thresholds:** a single arbitrary threshold vector (`0.70 / 0.50 / 0.30 / 0.05`) was used for both `default = "run"` and `default = "skip"` jobs and for both models despite their distinct probability distributions.
- **Single run, 3 repetitions:** all data comes from one live pass (`2026-12-02`) with 3 repeats per view; `0.0000` repeat spread reflects deterministic server/model repeatability on the same 20 scenarios rather than variance across independent PRs.
- **Small synthetic suite and CLI delta:** results cover the same 20 author-written synthetic scenarios (including the disputable ground-truth labels noted above), and direct comparisons against the Go baseline span the CLI rule change between `6c6ac1254` and `1a6877b5e`.
