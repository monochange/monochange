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
