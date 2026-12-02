# monochange CI gatekeeper decision-v2 threshold tuning report

**Held-out hard-bar verdict: FAIL.** **Decision: reject the tuned flat `0.65` vector and keep the shipped defaults (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`).**

## Run identity

- **Repository HEAD:** `56560df78`
- **CLI binary:** `monochange 0.23.0` (`sha256`: `1a335c90b6296cc4dcf9e66d0e6fda021f2e83de1827f1c3432720fac4a47301`)
- **Models:** `gpt-6-luna-decision`, `gemini-decision-1`
- **Source mode:** `live` (recording mode: `record`, `names-only`)
- **Split seed:** `monochange-ci-decision-v2-split-2026-12-02-r4` (20 `tune` / 20 `holdout` scenarios across 8 strata)
- **Manifest SHA-256:** `5b91d86d4e5d5796c51662ead6f6b50596b239b8d43e237b5de9a9ac9e7b460c`
- **Tune recording SHA-256:** `98d6e1814b2309e24a56ecc91fb944c1fa01e0247f648067e138ebb24381add9`
- **Holdout recording SHA-256:** `a9c9d717488b8680a1816386134b8f6b9dfb695ce1b5827ee3c8d856909e6d8d`
- **Frozen candidate vector SHA-256:** `ed62c50c52b9dcfb4c47423d7b95697b100b5fef6e06e441b84b2569e1d4d2f2`
- **Holdout evaluation marker:** evaluated once (`reevaluationCount: 0`, `hardBarPassed: false`, `evaluatedAt: 2026-12-02T16:58:03.918Z`)
- **Live upstream calls & cost:**
  - `tune` capture: 46 upstream calls, 160 entries stored, effective cost `$0.005118`, overall latency `p50=368 ms`, `p95=628 ms` (`n=46`)
  - `holdout` blind capture: 42 upstream calls, 160/160 entries captured (`160 ok`, `0 failed`, `0 non-2xx`), effective cost `$0.004687`, overall latency `p50=365 ms`, `p95=520 ms` (`n=42`)
  - Combined live capture: 88 upstream calls, total effective cost `$0.009805`
  - Offline tune sweep + full-CLI replay verification: 706 CLI invocations (0 upstream calls)

## Tune results at provisional defaults (`0.70 / 0.50 / 0.30 / 0.05`, after relabel)

Evaluated on the 20 `tune` scenarios at the shipped provisional thresholds (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`). Both models achieved **0 gate FN** at every rigor (and 0/4, 0/4, 0/5, 0/5 Rule 1 counterfactual FN):

| Model                 | Rigor      | Threshold | Gate FN / must-run | Gate FP / must-skip | Raw Model FN / must-run | Raw Model FP / must-skip | Latency p50 / p95      |
| --------------------- | ---------- | --------: | ------------------ | ------------------- | ----------------------- | ------------------------ | ---------------------- |
| `gpt-6-luna-decision` | `lenient`  |      0.70 | 0/58 (0.0%)        | 11/86 (12.8%)       | 0/26 (0.0%)             | 11/86 (12.8%)            | 365 ms / 479 ms (n=23) |
| `gpt-6-luna-decision` | `balanced` |      0.50 | 0/58 (0.0%)        | 11/86 (12.8%)       | 0/26 (0.0%)             | 11/86 (12.8%)            | —                      |
| `gpt-6-luna-decision` | `strict`   |      0.30 | 0/115 (0.0%)       | 6/123 (4.9%)        | 3/76 (3.9%)             | 6/123 (4.9%)             | —                      |
| `gpt-6-luna-decision` | `pedantic` |      0.05 | 0/92 (0.0%)        | 23/66 (34.8%)       | 0/61 (0.0%)             | 23/66 (34.8%)            | —                      |
| `gemini-decision-1`   | `lenient`  |      0.70 | 0/58 (0.0%)        | 10/86 (11.6%)       | 0/26 (0.0%)             | 10/86 (11.6%)            | 407 ms / 937 ms (n=23) |
| `gemini-decision-1`   | `balanced` |      0.50 | 0/58 (0.0%)        | 16/86 (18.6%)       | 0/26 (0.0%)             | 16/86 (18.6%)            | —                      |
| `gemini-decision-1`   | `strict`   |      0.30 | 0/115 (0.0%)       | 11/123 (8.9%)       | 0/76 (0.0%)             | 11/123 (8.9%)            | —                      |
| `gemini-decision-1`   | `pedantic` |      0.05 | 0/92 (0.0%)        | 55/66 (83.3%)       | 0/61 (0.0%)             | 55/66 (83.3%)            | —                      |

## Tune threshold sweep

Selection rule: highest threshold in `0.05..0.95` (step `0.05`) with 0 combined gate FN across both models on `tune`, minus one `0.05` safety step, clamped monotonically downward from `lenient` (`pedantic <= strict <= balanced <= lenient`; never raises `lenient`).

| Rigor      | Zero-FN edge | Raw pick (edge minus 0.05) | Frozen candidate (monotonic) |
| ---------- | -----------: | -------------------------: | ---------------------------: |
| `lenient`  |         0.70 |                       0.65 |                     **0.65** |
| `balanced` |         0.70 |                       0.65 |                     **0.65** |
| `strict`   |         0.75 |                       0.70 |                     **0.65** |
| `pedantic` |         0.75 |                       0.70 |                     **0.65** |

Monotonicity clamp messages recorded during the sweep:

- `strict safe pick (0.70) > balanced (0.65); lowered strict to 0.65.`
- `pedantic safe pick (0.70) > strict (0.65); lowered pedantic to 0.65.`

Full-CLI replay on `tune` with the frozen flat `0.65` vector verified 0 gate FN at every rigor for both models (gate FP: `gpt-6-luna-decision` 11/86, 11/86, 6/123, 12/66; `gemini-decision-1` 12/86, 12/86, 6/123, 6/66).

## Held-out evaluation — FAIL

One-shot evaluation of the frozen flat `0.65` candidate vector on the 20 `holdout` scenarios failed the pre-registered hard bar (0 gate FN at `balanced`, `strict`, and `pedantic`, names-only, for both `gpt-6-luna-decision` and `gemini-decision-1`):

- `gemini-decision-1` had 1/58 gate FN at `balanced` (hard bar requires 0).
- `gemini-decision-1` had 1/122 gate FN at `strict` (hard bar requires 0).
- `gemini-decision-1` had 1/88 gate FN at `pedantic` (hard bar requires 0).

### Per-model gate FN/FP on holdout (frozen flat `0.65` vector)

| Model                 | Rigor      | Gate FN / must-run | Gate FP / must-skip | Raw Model FN / must-run | Raw Model FP / must-skip | Latency p50 / p95      |
| --------------------- | ---------- | ------------------ | ------------------- | ----------------------- | ------------------------ | ---------------------- |
| `gpt-6-luna-decision` | `lenient`  | 0/58 (0.0%)        | 13/86 (15.1%)       | 8/29 (27.6%)            | 13/92 (14.1%)            | 358 ms / 593 ms (n=21) |
| `gpt-6-luna-decision` | `balanced` | 0/58 (0.0%)        | 13/86 (15.1%)       | 8/29 (27.6%)            | 13/92 (14.1%)            | —                      |
| `gpt-6-luna-decision` | `strict`   | 0/122 (0.0%)       | 4/112 (3.6%)        | 27/93 (29.0%)           | 4/118 (3.4%)             | —                      |
| `gpt-6-luna-decision` | `pedantic` | 0/88 (0.0%)        | 4/66 (6.1%)         | 26/59 (44.1%)           | 4/72 (5.6%)              | —                      |
| `gemini-decision-1`   | `lenient`  | 1/58 (1.7%)        | 8/86 (9.3%)         | 9/29 (31.0%)            | 8/92 (8.7%)              | 376 ms / 520 ms (n=21) |
| `gemini-decision-1`   | `balanced` | 1/58 (1.7%)        | 8/86 (9.3%)         | 9/29 (31.0%)            | 8/92 (8.7%)              | —                      |
| `gemini-decision-1`   | `strict`   | 1/122 (0.8%)       | 4/112 (3.6%)        | 38/93 (40.9%)           | 4/118 (3.4%)             | —                      |
| `gemini-decision-1`   | `pedantic` | 1/88 (1.1%)        | 4/66 (6.1%)         | 24/59 (40.7%)           | 4/72 (5.6%)              | —                      |

### Hard-bar failure rows (all gate false negatives on holdout)

Every gate false negative came from the same single cell (`gemini-decision-1`, `v2-18-cli-flags-test` / `cli-telemetry`, `noul=0.5079 < 0.65`, `graph: run`):

| Model               | Scenario               | Stratum                  | Rigor      | Job             | Rule 1 | `noul` | Gate reason                                                                                                                                 |
| ------------------- | ---------------------- | ------------------------ | ---------- | --------------- | ------ | -----: | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `gemini-decision-1` | `v2-18-cli-flags-test` | `tests-benches-examples` | `lenient`  | `cli-telemetry` | no     | 0.5079 | default skip, rigor lenient: model said skip (noul=0.5079 < lenient threshold 0.65); graph: run (changed files affect root package `cli`)   |
| `gemini-decision-1` | `v2-18-cli-flags-test` | `tests-benches-examples` | `balanced` | `cli-telemetry` | no     | 0.5079 | default skip, rigor balanced: model said skip (noul=0.5079 < balanced threshold 0.65); graph: run (changed files affect root package `cli`) |
| `gemini-decision-1` | `v2-18-cli-flags-test` | `tests-benches-examples` | `strict`   | `cli-telemetry` | no     | 0.5079 | default skip, rigor strict: model said skip (noul=0.5079 < strict threshold 0.65); graph: run (changed files affect root package `cli`)     |
| `gemini-decision-1` | `v2-18-cli-flags-test` | `tests-benches-examples` | `pedantic` | `cli-telemetry` | no     | 0.5079 | default skip, rigor pedantic: model said skip (noul=0.5079 < pedantic threshold 0.65); graph: run (changed files affect root package `cli`) |

## Post-hoc label changes

The holdout half was unrecorded and unseen when this change was made:

| Date       | Scenario                              | Job    | Change                                                      | Observed tune `noul`                                      | Reason                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ---------- | ------------------------------------- | ------ | ----------------------------------------------------------- | --------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2026-12-02 | `v2-08-desktop-menus-and-icon` (tune) | `unit` | `must-run` → `either` (lenient, balanced, strict, pedantic) | `gpt-6-luna-decision` `0.12`, `gemini-decision-1` `0.032` | Changed after the live tune recording showed both models and the graph skipping `unit`. `crates/desktop_host/src/lib.rs` embeds `desktop/menus.json` and `desktop/icons/app.svg` via `include_str!` under paths hidden from `unit` by the fixture ignore/path config, which cannot be derived from file names; the right fix belongs in repository config (remove compiled-in assets from `[ci.ignore]` or list them in the job's `paths`). |

Root cause pointer: config ownership of compiled-in assets.

## What we ship and why

- The tuned flat `0.65` vector failed the pre-registered hard bar and would collapse the four rigor levels into one, so it is **rejected**.
- `DEFAULT_DECISION_THRESHOLDS` stays at `0.70 / 0.50 / 0.30 / 0.05` (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`).
- The shipped defaults are lower than `0.65` at `balanced` (`0.50`), `strict` (`0.30`), and `pedantic` (`0.05`). Because a job runs when `noul >= threshold`, gate FN can only fall as the threshold falls. On these same recordings, the shipped defaults therefore miss no more than `0.65` did.
- `gpt-6-luna-decision` had `0` FN. `gemini-decision-1`'s only miss, at `0.5079`, clears `0.50`, `0.30`, and `0.05`. That gives `0` held-out gate FN at `balanced`, `strict`, and `pedantic` for both models at the shipped defaults.
- **This is a deduction from the recorded values, not the pre-registered test.**

### Limits

- Single run (one live capture per split, without repetition).
- 40 synthetic scenarios in total, with 20 held out.
- Holdout FP at the shipped defaults was **not measured**, so the tune FP table above is the reference.
- `gemini-decision-1`'s margin is thin (`0.5079` against `0.50` at `balanced`).
- **`lenient` is not covered by the hard bar.** At its shipped default of `0.70`, which is higher than `0.65`, `gemini-decision-1`'s `v2-18-cli-flags-test` / `cli-telemetry` cell would be missed, and so would any `must-run` cell with `noul` in `[0.65, 0.70)`.
- `gpt-6-luna-decision` is the recommended default model.
