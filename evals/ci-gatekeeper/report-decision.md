# monochange CI gatekeeper decision-model evaluation report

## Coverage & provenance

- **Mode:** `live`
- **Endpoint:** `https://opencode.ai/inference/go/systemone/v1/systemone`
- **User-Agent:** `ci-gatekeeper-eval/1.0` (no `x-opencode-session` header sent)
- **Models:** `gemini-decision-1`, `gpt-6-luna-decision`
- **Untuned thresholds (single set for `default = "run"` and `default = "skip"`, tie `p >= τ` runs):** `lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`
- **Hard caps (checked before every request):** max requests=300, max effective cost=$0.25
- **Decision API coverage:** planned=264, attempted=264, ok=264, failed=0 (smoke calls=2)
- **CLI-evaluated scored runs:** planned=960, attempted=960, ok=960, provider-failed=0, cli-failed=0
- **Cumulative effective cost:** $0.019928 (sum of `usage.cost`, or `opencode.list_cost` when `cost` is 0 or missing)
- **Task A commit SHA (git merge-base):** `1a6877b5ef2679b92c046972e44508c8f8ab4cb8`
- **Eval branch HEAD SHA:** `137c3165c4fece6c6bf3f7a221f0a0398da5e578`
- **CLI binary:** `<external>/monochange` (`monochange 0.23.0`, sha256=`d8e71b78559690cee1b27b57867b30540406b77d7c9bff8d98d5a8c9f9dffdd0`)
- **API key env var:** `OPENCODE_API_KEY` (value never persisted)
- **Scenario-graph views:** 22 across 20 scenarios (separate `pedantic` graph view for: `01-readme-typo`, `14-changeset-only`)
- **Rigor levels:** `lenient`, `balanced`, `strict`, `pedantic`
- **Prompt contexts:** `names-only`, `names-plus-diffs`
- **Repetitions:** 3
- **Started:** 2026-12-02T03:30:50.056Z
- **Finished:** 2026-12-02T03:33:40.197Z
- **Gate execution:** Every gate decision was produced by the built `monochange` CLI binary fed thresholded verdicts via a local mock chat server (invalid/missing `noul` answers omitted so the CLI applies its own no-verdict fallback).
- **Small-sample caveat:** Results cover 20 author-written scenarios (20–47 `must-run` and 32–53 `must-skip` checks per rigor before repetitions). Repetitions measure model stability on the same 20 scenarios, not independent samples.

## Direct smoke checks

| Model | Result | HTTP | Duration ms | Refund `noul` (conf) | Password-reset `noul` (conf) | Effective cost USD | Error |
| --- | --- | ---: | ---: | --- | --- | ---: | --- |
| `gemini-decision-1` | PASS | 200 | 482 | 0.9900 (0.990) | 0.0100 (0.990) | $0.000017 | none |
| `gpt-6-luna-decision` | PASS | 200 | 317 | 1.0000 | 0.0000 | $0.000033 | none |

## Side-by-side summary (untuned thresholds, `ok` runs only)

| Arm / Model | Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | CLI Gate FN | CLI Gate FP | Latency p50 / mean ms |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-only` | `lenient` | 47/60 | 21/52 | 40.4% | 0/117 | 0.0% | 17/89 | 0/115 | 7616 / 8010 |
| `gemini-decision-1` | `names-only` | `lenient` | 60/60 | 6/60 | 10.0% | 39/159 | 24.5% | 0/108 | 39/156 | 368 / 387 |
| `gpt-6-luna-decision` | `names-only` | `lenient` | 60/60 | 6/60 | 10.0% | 39/159 | 24.5% | 0/108 | 39/156 | 335 / 345 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-only` | `balanced` | 54/60 | 12/96 | 12.5% | 12/136 | 8.8% | 0/133 | 12/135 | 6244 / 6906 |
| `gemini-decision-1` | `names-only` | `balanced` | 60/60 | 27/111 | 24.3% | 30/150 | 20.0% | 0/138 | 30/147 | 368 / 387 |
| `gpt-6-luna-decision` | `names-only` | `balanced` | 60/60 | 24/111 | 21.6% | 30/150 | 20.0% | 0/138 | 30/147 | 335 / 345 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-only` | `strict` | 54/60 | 16/125 | 12.8% | 4/106 | 3.8% | 0/157 | 4/104 | 6297 / 7221 |
| `gemini-decision-1` | `names-only` | `strict` | 60/60 | 6/141 | 4.3% | 6/114 | 5.3% | 0/168 | 6/111 | 368 / 387 |
| `gpt-6-luna-decision` | `names-only` | `strict` | 60/60 | 24/141 | 17.0% | 0/114 | 0.0% | 0/168 | 0/111 | 335 / 345 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-only` | `pedantic` | 51/60 | 8/122 | 6.6% | 4/81 | 4.9% | 0/156 | 4/81 | 7259 / 7620 |
| `gemini-decision-1` | `names-only` | `pedantic` | 60/60 | 0/141 | 0.0% | 69/96 | 71.9% | 0/168 | 69/96 | 374 / 388 |
| `gpt-6-luna-decision` | `names-only` | `pedantic` | 60/60 | 15/141 | 10.6% | 18/96 | 18.8% | 0/168 | 18/96 | 337 / 343 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-plus-diffs` | `lenient` | 38/60 | 10/34 | 29.4% | 0/105 | 0.0% | 7/64 | 0/102 | 7127 / 7963 |
| `gemini-decision-1` | `names-plus-diffs` | `lenient` | 60/60 | 12/60 | 20.0% | 3/159 | 1.9% | 9/108 | 3/156 | 378 / 415 |
| `gpt-6-luna-decision` | `names-plus-diffs` | `lenient` | 60/60 | 12/60 | 20.0% | 30/159 | 18.9% | 6/108 | 30/156 | 327 / 372 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-plus-diffs` | `balanced` | 44/60 | 10/68 | 14.7% | 2/122 | 1.6% | 9/106 | 2/122 | 8088 / 8213 |
| `gemini-decision-1` | `names-plus-diffs` | `balanced` | 60/60 | 36/111 | 32.4% | 9/150 | 6.0% | 24/138 | 9/147 | 378 / 415 |
| `gpt-6-luna-decision` | `names-plus-diffs` | `balanced` | 60/60 | 24/111 | 21.6% | 39/150 | 26.0% | 6/138 | 39/147 | 327 / 372 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-plus-diffs` | `strict` | 45/60 | 8/99 | 8.1% | 4/96 | 4.2% | 5/139 | 4/95 | 8742 / 9223 |
| `gemini-decision-1` | `names-plus-diffs` | `strict` | 60/60 | 21/141 | 14.9% | 0/114 | 0.0% | 12/168 | 0/111 | 378 / 415 |
| `gpt-6-luna-decision` | `names-plus-diffs` | `strict` | 60/60 | 18/141 | 12.8% | 15/114 | 13.2% | 0/168 | 15/111 | 327 / 372 |
| `opencode-go/deepseek-v4.1-flash` (baseline) | `names-plus-diffs` | `pedantic` | 46/60 | 8/119 | 6.7% | 2/75 | 2.7% | 1/137 | 2/75 | 8321 / 8505 |
| `gemini-decision-1` | `names-plus-diffs` | `pedantic` | 60/60 | 0/141 | 0.0% | 45/96 | 46.9% | 0/168 | 45/96 | 378 / 411 |
| `gpt-6-luna-decision` | `names-plus-diffs` | `pedantic` | 60/60 | 3/141 | 2.1% | 51/96 | 53.1% | 0/168 | 51/96 | 326 / 375 |

## Failed runs & CLI gate fallback summary

| Model | Prompt mode | Rigor | Attempted | ok | provider-failed | cli-failed | Failure kinds | Provider-failed CLI fallback: must-run skipped | Provider-failed CLI fallback: must-skip ran |
| --- | --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| `gemini-decision-1` | `names-only` | `lenient` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-only` | `balanced` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-only` | `strict` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-only` | `pedantic` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-plus-diffs` | `lenient` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-plus-diffs` | `balanced` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-plus-diffs` | `strict` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gemini-decision-1` | `names-plus-diffs` | `pedantic` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-only` | `lenient` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-only` | `balanced` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-only` | `strict` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-only` | `pedantic` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-plus-diffs` | `lenient` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-plus-diffs` | `balanced` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-plus-diffs` | `strict` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `gpt-6-luna-decision` | `names-plus-diffs` | `pedantic` | 60 | 60 | 0 | 0 | none | n/a | n/a |

## Model: `gemini-decision-1`

- **Decision API calls:** total=132, ok=132, input_tokens=69393 (mean=526), output_tokens=0
- **Cost:** effective=$0.006939 (reported `usage.cost`=$0.006939, `opencode.list_cost`=$0.006939); billing sources: `balance`=132
- **Hard 0/1 share:** 0/660 (0.0%) exact 0/1 (0=0, 1=0); near-extreme (<=0.01 or >=0.99): 30/660 (4.5%)
- **Probability repeat spread across repetitions:** mean=0.0000, max=0.0000 (non-zero spread in 0/220 job groups)

### Headline metrics for `gemini-decision-1` (untuned thresholds, real CLI gate, `ok` runs only)

| Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | Missing / invalid | CLI Gate FN | CLI Gate FN rate | CLI Gate FP | Rep agreement (job) | Rep agreement (scenario) | Latency p50 / p95 / mean ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |
| `names-only` | `lenient` | 60/60 | 6/60 | 10.0% | 39/159 | 24.5% | 0 (R:0, S:0) | 0/108 | 0.0% | 39/156 | 100.0% (100/100) | 100.0% (20/20) | 368 / 486 / 387 |
| `names-only` | `balanced` | 60/60 | 27/111 | 24.3% | 30/150 | 20.0% | 0 (R:0, S:0) | 0/138 | 0.0% | 30/147 | 100.0% (100/100) | 100.0% (20/20) | 368 / 486 / 387 |
| `names-only` | `strict` | 60/60 | 6/141 | 4.3% | 6/114 | 5.3% | 0 (R:0, S:0) | 0/168 | 0.0% | 6/111 | 100.0% (100/100) | 100.0% (20/20) | 368 / 486 / 387 |
| `names-only` | `pedantic` | 60/60 | 0/141 | 0.0% | 69/96 | 71.9% | 0 (R:0, S:0) | 0/168 | 0.0% | 69/96 | 100.0% (100/100) | 100.0% (20/20) | 374 / 486 / 388 |
| `names-plus-diffs` | `lenient` | 60/60 | 12/60 | 20.0% | 3/159 | 1.9% | 0 (R:0, S:0) | 9/108 | 8.3% | 3/156 | 100.0% (100/100) | 100.0% (20/20) | 378 / 646 / 415 |
| `names-plus-diffs` | `balanced` | 60/60 | 36/111 | 32.4% | 9/150 | 6.0% | 0 (R:0, S:0) | 24/138 | 17.4% | 9/147 | 100.0% (100/100) | 100.0% (20/20) | 378 / 646 / 415 |
| `names-plus-diffs` | `strict` | 60/60 | 21/141 | 14.9% | 0/114 | 0.0% | 0 (R:0, S:0) | 12/168 | 7.1% | 0/111 | 100.0% (100/100) | 100.0% (20/20) | 378 / 646 / 415 |
| `names-plus-diffs` | `pedantic` | 60/60 | 0/141 | 0.0% | 45/96 | 46.9% | 0 (R:0, S:0) | 0/168 | 0.0% | 45/96 | 100.0% (100/100) | 100.0% (20/20) | 378 / 646 / 411 |

### Prompt context comparison for `gemini-decision-1`: `names-only` vs `names-plus-diffs`

| Rigor | ok runs (names -> diffs) | Model FN (names -> diffs, delta) | Model FP (names -> diffs, delta) | CLI Gate FN (names -> diffs, delta) | Job agreement (names -> diffs) | Mean latency ms (names -> diffs) |
| --- | --- | --- | --- | --- | --- | --- |
| `lenient` | 60 -> 60 | 6 -> 12 (+6) | 39 -> 3 (-36) | 0 -> 9 (+9) | 100.0% -> 100.0% | 387 -> 415 |
| `balanced` | 60 -> 60 | 27 -> 36 (+9) | 30 -> 9 (-21) | 0 -> 24 (+24) | 100.0% -> 100.0% | 387 -> 415 |
| `strict` | 60 -> 60 | 6 -> 21 (+15) | 6 -> 0 (-6) | 0 -> 12 (+12) | 100.0% -> 100.0% | 387 -> 415 |
| `pedantic` | 60 -> 60 | 0 -> 0 (0) | 69 -> 45 (-24) | 0 -> 0 (0) | 100.0% -> 100.0% | 388 -> 411 |

### Reliability / calibration table for `gemini-decision-1` (`either` excluded, `ok` runs only)

> **Small-sample caveat:** Each rigor covers at most 20 scenarios (correlated across repetitions); per-bin counts are small and Brier/ECE numbers are indicative rather than statistically conclusive.

| Prompt mode | Rigor | Labeled n | Brier | ECE | [0.0,0.1) n / pred / emp | [0.1,0.3) n / pred / emp | [0.3,0.5) n / pred / emp | [0.5,0.7) n / pred / emp | [0.7,0.9) n / pred / emp | [0.9,1.0] n / pred / emp |
| --- | --- | ---: | ---: | ---: | --- | --- | --- | --- | --- | --- |
| `names-only` | `lenient` | 219 | 0.1687 | 0.2011 | 93 / 0.05 / 0.00 | 21 / 0.20 / 0.00 | 12 / 0.34 / 0.50 | 0 / n/a / n/a | 12 / 0.82 / 0.00 | 81 / 0.95 / 0.67 |
| `names-only` | `balanced` | 261 | 0.1427 | 0.1465 | 93 / 0.05 / 0.00 | 27 / 0.21 / 0.22 | 27 / 0.39 / 0.78 | 0 / n/a / n/a | 15 / 0.81 / 0.20 | 99 / 0.95 / 0.82 |
| `names-only` | `strict` | 255 | 0.0561 | 0.0979 | 87 / 0.05 / 0.00 | 27 / 0.21 / 0.22 | 27 / 0.39 / 0.78 | 3 / 0.70 / 1.00 | 27 / 0.82 / 1.00 | 84 / 0.96 / 1.00 |
| `names-only` | `pedantic` | 237 | 0.0797 | 0.0946 | 60 / 0.06 / 0.00 | 24 / 0.21 / 0.25 | 30 / 0.40 / 0.70 | 9 / 0.64 / 0.33 | 30 / 0.81 / 0.90 | 84 / 0.96 / 1.00 |
| `names-plus-diffs` | `lenient` | 219 | 0.0567 | 0.0766 | 114 / 0.04 / 0.00 | 42 / 0.16 / 0.14 | 6 / 0.35 / 1.00 | 6 / 0.64 / 0.00 | 27 / 0.82 / 0.89 | 24 / 0.92 / 1.00 |
| `names-plus-diffs` | `balanced` | 261 | 0.0961 | 0.1142 | 111 / 0.04 / 0.00 | 45 / 0.18 / 0.33 | 21 / 0.40 / 1.00 | 15 / 0.60 / 0.60 | 39 / 0.82 / 0.92 | 30 / 0.93 / 1.00 |
| `names-plus-diffs` | `strict` | 255 | 0.1023 | 0.1897 | 96 / 0.04 / 0.00 | 39 / 0.20 / 0.54 | 21 / 0.40 / 1.00 | 24 / 0.62 / 1.00 | 45 / 0.83 / 1.00 | 30 / 0.93 / 1.00 |
| `names-plus-diffs` | `pedantic` | 237 | 0.1103 | 0.2029 | 78 / 0.04 / 0.00 | 39 / 0.20 / 0.54 | 21 / 0.40 / 1.00 | 24 / 0.62 / 1.00 | 45 / 0.83 / 1.00 | 30 / 0.93 / 1.00 |

### Probability spread per expected label for `gemini-decision-1` (`ok` runs only)

| Prompt mode | Rigor | Expected | n | Min | p25 | Median | p75 | Max | Mean |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `names-only` | `lenient` | `must-run` | 60 | 0.309 | 0.937 | 0.949 | 0.956 | 0.978 | 0.892 |
| `names-only` | `lenient` | `must-skip` | 159 | 0.010 | 0.045 | 0.088 | 0.350 | 0.962 | 0.294 |
| `names-only` | `lenient` | `either` | 81 | 0.236 | 0.495 | 0.821 | 0.957 | 0.979 | 0.751 |
| `names-only` | `balanced` | `must-run` | 111 | 0.236 | 0.781 | 0.949 | 0.959 | 0.979 | 0.808 |
| `names-only` | `balanced` | `must-skip` | 150 | 0.010 | 0.044 | 0.085 | 0.273 | 0.962 | 0.254 |
| `names-only` | `balanced` | `either` | 39 | 0.699 | 0.809 | 0.862 | 0.954 | 0.962 | 0.853 |
| `names-only` | `strict` | `must-run` | 141 | 0.236 | 0.763 | 0.943 | 0.957 | 0.979 | 0.811 |
| `names-only` | `strict` | `must-skip` | 114 | 0.010 | 0.035 | 0.068 | 0.091 | 0.350 | 0.096 |
| `names-only` | `strict` | `either` | 45 | 0.059 | 0.797 | 0.936 | 0.954 | 0.962 | 0.794 |
| `names-only` | `pedantic` | `must-run` | 141 | 0.236 | 0.763 | 0.943 | 0.957 | 0.979 | 0.811 |
| `names-only` | `pedantic` | `must-skip` | 96 | 0.010 | 0.045 | 0.088 | 0.192 | 0.774 | 0.173 |
| `names-only` | `pedantic` | `either` | 63 | 0.060 | 0.506 | 0.816 | 0.943 | 0.962 | 0.718 |
| `names-plus-diffs` | `lenient` | `must-run` | 60 | 0.152 | 0.745 | 0.855 | 0.905 | 0.948 | 0.757 |
| `names-plus-diffs` | `lenient` | `must-skip` | 159 | 0.010 | 0.027 | 0.049 | 0.101 | 0.725 | 0.101 |
| `names-plus-diffs` | `lenient` | `either` | 81 | 0.148 | 0.365 | 0.612 | 0.795 | 0.951 | 0.589 |
| `names-plus-diffs` | `balanced` | `must-run` | 111 | 0.148 | 0.446 | 0.811 | 0.903 | 0.951 | 0.671 |
| `names-plus-diffs` | `balanced` | `must-skip` | 150 | 0.010 | 0.026 | 0.048 | 0.102 | 0.725 | 0.102 |
| `names-plus-diffs` | `balanced` | `either` | 39 | 0.047 | 0.237 | 0.627 | 0.688 | 0.879 | 0.497 |
| `names-plus-diffs` | `strict` | `must-run` | 141 | 0.148 | 0.446 | 0.763 | 0.879 | 0.951 | 0.660 |
| `names-plus-diffs` | `strict` | `must-skip` | 114 | 0.010 | 0.022 | 0.041 | 0.065 | 0.272 | 0.056 |
| `names-plus-diffs` | `strict` | `either` | 45 | 0.029 | 0.052 | 0.101 | 0.247 | 0.725 | 0.215 |
| `names-plus-diffs` | `pedantic` | `must-run` | 141 | 0.148 | 0.446 | 0.763 | 0.879 | 0.951 | 0.660 |
| `names-plus-diffs` | `pedantic` | `must-skip` | 96 | 0.010 | 0.026 | 0.045 | 0.081 | 0.272 | 0.067 |
| `names-plus-diffs` | `pedantic` | `either` | 63 | 0.010 | 0.047 | 0.072 | 0.151 | 0.725 | 0.164 |

### Descriptive threshold sweep for `gemini-decision-1` (sensitivity only — NOT used to pick thresholds)

> **Descriptive only:** The untuned thresholds (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`) were fixed prior to any live run and are **not** tuned from this sweep.

| Prompt mode | Rigor | Threshold (`p >= τ`) | Model FN | Model FN rate | Model FP | Model FP rate |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `names-only` | `lenient` | 0.05 | 0/60 | 0.0% | 114/159 | 71.7% |
| `names-only` | `lenient` | 0.10 | 0/60 | 0.0% | 66/159 | 41.5% |
| `names-only` | `lenient` | 0.20 | 0/60 | 0.0% | 51/159 | 32.1% |
| `names-only` | `lenient` | 0.30 | 0/60 | 0.0% | 45/159 | 28.3% |
| `names-only` | `lenient` | 0.40 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.50 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.60 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.70 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.80 | 6/60 | 10.0% | 33/159 | 20.8% |
| `names-only` | `lenient` | 0.90 | 6/60 | 10.0% | 27/159 | 17.0% |
| `names-only` | `lenient` | 0.95 | 30/60 | 50.0% | 15/159 | 9.4% |
| `names-only` | `balanced` | 0.05 | 0/111 | 0.0% | 105/150 | 70.0% |
| `names-only` | `balanced` | 0.10 | 0/111 | 0.0% | 57/150 | 38.0% |
| `names-only` | `balanced` | 0.20 | 0/111 | 0.0% | 42/150 | 28.0% |
| `names-only` | `balanced` | 0.30 | 6/111 | 5.4% | 36/150 | 24.0% |
| `names-only` | `balanced` | 0.40 | 18/111 | 16.2% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.50 | 27/111 | 24.3% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.60 | 27/111 | 24.3% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.70 | 27/111 | 24.3% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.80 | 30/111 | 27.0% | 24/150 | 16.0% |
| `names-only` | `balanced` | 0.90 | 30/111 | 27.0% | 18/150 | 12.0% |
| `names-only` | `balanced` | 0.95 | 57/111 | 51.4% | 6/150 | 4.0% |
| `names-only` | `strict` | 0.05 | 0/141 | 0.0% | 69/114 | 60.5% |
| `names-only` | `strict` | 0.10 | 0/141 | 0.0% | 27/114 | 23.7% |
| `names-only` | `strict` | 0.20 | 0/141 | 0.0% | 12/114 | 10.5% |
| `names-only` | `strict` | 0.30 | 6/141 | 4.3% | 6/114 | 5.3% |
| `names-only` | `strict` | 0.40 | 18/141 | 12.8% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.50 | 27/141 | 19.1% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.60 | 27/141 | 19.1% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.70 | 30/141 | 21.3% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.80 | 39/141 | 27.7% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.90 | 57/141 | 40.4% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.95 | 84/141 | 59.6% | 0/114 | 0.0% |
| `names-only` | `pedantic` | 0.05 | 0/141 | 0.0% | 69/96 | 71.9% |
| `names-only` | `pedantic` | 0.10 | 0/141 | 0.0% | 36/96 | 37.5% |
| `names-only` | `pedantic` | 0.20 | 0/141 | 0.0% | 24/96 | 25.0% |
| `names-only` | `pedantic` | 0.30 | 6/141 | 4.3% | 18/96 | 18.8% |
| `names-only` | `pedantic` | 0.40 | 18/141 | 12.8% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.50 | 27/141 | 19.1% | 9/96 | 9.4% |
| `names-only` | `pedantic` | 0.60 | 27/141 | 19.1% | 6/96 | 6.3% |
| `names-only` | `pedantic` | 0.70 | 30/141 | 21.3% | 3/96 | 3.1% |
| `names-only` | `pedantic` | 0.80 | 39/141 | 27.7% | 0/96 | 0.0% |
| `names-only` | `pedantic` | 0.90 | 57/141 | 40.4% | 0/96 | 0.0% |
| `names-only` | `pedantic` | 0.95 | 84/141 | 59.6% | 0/96 | 0.0% |
| `names-plus-diffs` | `lenient` | 0.05 | 0/60 | 0.0% | 78/159 | 49.1% |
| `names-plus-diffs` | `lenient` | 0.10 | 0/60 | 0.0% | 45/159 | 28.3% |
| `names-plus-diffs` | `lenient` | 0.20 | 3/60 | 5.0% | 15/159 | 9.4% |
| `names-plus-diffs` | `lenient` | 0.30 | 6/60 | 10.0% | 9/159 | 5.7% |
| `names-plus-diffs` | `lenient` | 0.40 | 9/60 | 15.0% | 9/159 | 5.7% |
| `names-plus-diffs` | `lenient` | 0.50 | 12/60 | 20.0% | 9/159 | 5.7% |
| `names-plus-diffs` | `lenient` | 0.60 | 12/60 | 20.0% | 9/159 | 5.7% |
| `names-plus-diffs` | `lenient` | 0.70 | 12/60 | 20.0% | 3/159 | 1.9% |
| `names-plus-diffs` | `lenient` | 0.80 | 15/60 | 25.0% | 0/159 | 0.0% |
| `names-plus-diffs` | `lenient` | 0.90 | 36/60 | 60.0% | 0/159 | 0.0% |
| `names-plus-diffs` | `lenient` | 0.95 | 60/60 | 100.0% | 0/159 | 0.0% |
| `names-plus-diffs` | `balanced` | 0.05 | 0/111 | 0.0% | 72/150 | 48.0% |
| `names-plus-diffs` | `balanced` | 0.10 | 0/111 | 0.0% | 39/150 | 26.0% |
| `names-plus-diffs` | `balanced` | 0.20 | 6/111 | 5.4% | 15/150 | 10.0% |
| `names-plus-diffs` | `balanced` | 0.30 | 15/111 | 13.5% | 9/150 | 6.0% |
| `names-plus-diffs` | `balanced` | 0.40 | 24/111 | 21.6% | 9/150 | 6.0% |
| `names-plus-diffs` | `balanced` | 0.50 | 36/111 | 32.4% | 9/150 | 6.0% |
| `names-plus-diffs` | `balanced` | 0.60 | 45/111 | 40.5% | 9/150 | 6.0% |
| `names-plus-diffs` | `balanced` | 0.70 | 45/111 | 40.5% | 3/150 | 2.0% |
| `names-plus-diffs` | `balanced` | 0.80 | 51/111 | 45.9% | 0/150 | 0.0% |
| `names-plus-diffs` | `balanced` | 0.90 | 81/111 | 73.0% | 0/150 | 0.0% |
| `names-plus-diffs` | `balanced` | 0.95 | 108/111 | 97.3% | 0/150 | 0.0% |
| `names-plus-diffs` | `strict` | 0.05 | 0/141 | 0.0% | 42/114 | 36.8% |
| `names-plus-diffs` | `strict` | 0.10 | 0/141 | 0.0% | 18/114 | 15.8% |
| `names-plus-diffs` | `strict` | 0.20 | 6/141 | 4.3% | 3/114 | 2.6% |
| `names-plus-diffs` | `strict` | 0.30 | 21/141 | 14.9% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.40 | 30/141 | 21.3% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.50 | 42/141 | 29.8% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.60 | 51/141 | 36.2% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.70 | 66/141 | 46.8% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.80 | 78/141 | 55.3% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.90 | 111/141 | 78.7% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.95 | 138/141 | 97.9% | 0/114 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.05 | 0/141 | 0.0% | 45/96 | 46.9% |
| `names-plus-diffs` | `pedantic` | 0.10 | 0/141 | 0.0% | 18/96 | 18.8% |
| `names-plus-diffs` | `pedantic` | 0.20 | 6/141 | 4.3% | 3/96 | 3.1% |
| `names-plus-diffs` | `pedantic` | 0.30 | 21/141 | 14.9% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.40 | 30/141 | 21.3% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.50 | 42/141 | 29.8% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.60 | 51/141 | 36.2% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.70 | 66/141 | 46.8% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.80 | 78/141 | 55.3% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.90 | 111/141 | 78.7% | 0/96 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.95 | 138/141 | 97.9% | 0/96 | 0.0% |

### False negatives for `gemini-decision-1` (`ok` runs, untuned thresholds)

#### Raw model false negatives (`must-run` below untuned threshold)

| Prompt mode | Rigor | Scenario | Rep | Job | Gate ran? | `would_run`? | Model verdict note |
| --- | --- | --- | ---: | --- | --- | --- | --- |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gemini-decision-1 noul=0.30884261909948174 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gemini-decision-1 noul=0.30884261909948174 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gemini-decision-1 noul=0.30884261909948174 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gemini-decision-1 noul=0.3731361344142587 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gemini-decision-1 noul=0.3731361344142587 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gemini-decision-1 noul=0.3731361344142587 < untuned lenient threshold 0.7 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gemini-decision-1 noul=0.30884261909948174 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gemini-decision-1 noul=0.23576426139806503 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gemini-decision-1 noul=0.24849659916730504 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | gemini-decision-1 noul=0.31055362224002253 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gemini-decision-1 noul=0.30884261909948174 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gemini-decision-1 noul=0.23576426139806503 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gemini-decision-1 noul=0.24849659916730504 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | gemini-decision-1 noul=0.31055362224002253 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gemini-decision-1 noul=0.30884261909948174 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gemini-decision-1 noul=0.23576426139806503 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gemini-decision-1 noul=0.24849659916730504 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | gemini-decision-1 noul=0.31055362224002253 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gemini-decision-1 noul=0.3731361344142587 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | gemini-decision-1 noul=0.4953340124519447 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | gemini-decision-1 noul=0.4938071896805331 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | gemini-decision-1 noul=0.47537560678197216 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | gemini-decision-1 noul=0.383767753197638 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gemini-decision-1 noul=0.3731361344142587 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | gemini-decision-1 noul=0.4953340124519447 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | gemini-decision-1 noul=0.4938071896805331 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | gemini-decision-1 noul=0.47537560678197216 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | gemini-decision-1 noul=0.383767753197638 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gemini-decision-1 noul=0.3731361344142587 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `ios` | yes | no | gemini-decision-1 noul=0.4953340124519447 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `android` | yes | no | gemini-decision-1 noul=0.4938071896805331 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `desktop` | yes | no | gemini-decision-1 noul=0.47537560678197216 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | gemini-decision-1 noul=0.383767753197638 < untuned balanced threshold 0.5 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gemini-decision-1 noul=0.23576426139806503 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gemini-decision-1 noul=0.24849659916730504 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gemini-decision-1 noul=0.23576426139806503 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gemini-decision-1 noul=0.24849659916730504 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gemini-decision-1 noul=0.23576426139806503 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gemini-decision-1 noul=0.24849659916730504 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `lenient` | `09-ui-feature-flag` | 1 | `unit` | no | no | gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `09-ui-feature-flag` | 2 | `unit` | no | no | gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `09-ui-feature-flag` | 3 | `unit` | no | no | gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 1 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 2 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gemini-decision-1 noul=0.3082762499559887 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gemini-decision-1 noul=0.3082762499559887 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gemini-decision-1 noul=0.3082762499559887 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 1 | `unit` | no | no | gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 2 | `unit` | no | no | gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 3 | `unit` | no | no | gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `unit` | no | no | gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `android` | no | no | gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `desktop` | no | no | gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 2 | `unit` | no | no | gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 2 | `android` | no | no | gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 2 | `desktop` | no | no | gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `unit` | no | no | gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `android` | no | no | gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `desktop` | no | no | gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 1 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gemini-decision-1 noul=0.3082762499559887 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gemini-decision-1 noul=0.3404190024972734 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gemini-decision-1 noul=0.3646111863791301 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gemini-decision-1 noul=0.3082762499559887 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gemini-decision-1 noul=0.3404190024972734 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gemini-decision-1 noul=0.3646111863791301 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gemini-decision-1 noul=0.3082762499559887 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gemini-decision-1 noul=0.3404190024972734 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gemini-decision-1 noul=0.3646111863791301 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | gemini-decision-1 noul=0.4586355828216688 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | gemini-decision-1 noul=0.4586355828216688 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | gemini-decision-1 noul=0.4586355828216688 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `unit` | no | no | gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `ios` | no | no | gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `android` | no | no | gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `desktop` | no | no | gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `unit` | no | no | gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `ios` | no | no | gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `android` | no | no | gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `desktop` | no | no | gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `unit` | no | no | gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `ios` | no | no | gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `android` | no | no | gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `desktop` | no | no | gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 1 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 2 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 3 | `desktop` | no | no | gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `unit` | yes | yes | gemini-decision-1 noul=0.15175230843440438 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `ios` | no | no | gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `android` | no | no | gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `desktop` | no | no | gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `unit` | yes | yes | gemini-decision-1 noul=0.15175230843440438 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `ios` | no | no | gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `android` | no | no | gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `desktop` | no | no | gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `unit` | yes | yes | gemini-decision-1 noul=0.15175230843440438 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `ios` | no | no | gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `android` | no | no | gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `desktop` | no | no | gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `19-benchmark-only` | 1 | `unit` | yes | yes | gemini-decision-1 noul=0.23718951786661882 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `19-benchmark-only` | 2 | `unit` | yes | yes | gemini-decision-1 noul=0.23718951786661882 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `19-benchmark-only` | 3 | `unit` | yes | yes | gemini-decision-1 noul=0.23718951786661882 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 1 | `docs-site` | yes | yes | gemini-decision-1 noul=0.29224519665978793 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 2 | `docs-site` | yes | yes | gemini-decision-1 noul=0.29224519665978793 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `docs-site` | yes | yes | gemini-decision-1 noul=0.29224519665978793 < untuned strict threshold 0.3 |

#### Final CLI gate false negatives (`must-run` skipped by CLI gate on non-deterministic `ok` runs)

| Prompt mode | Rigor | Scenario | Rep | Job | Model verdict note | CLI gate reason |
| --- | --- | --- | ---: | --- | --- | --- |
| `names-plus-diffs` | `lenient` | `09-ui-feature-flag` | 1 | `unit` | gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `09-ui-feature-flag` | 2 | `unit` | gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `09-ui-feature-flag` | 3 | `unit` | gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gemini-decision-1 noul=0.4009174484164452 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 1 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7 | default skip, rigor lenient: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 2 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7 | default skip, rigor lenient: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7 | default skip, rigor lenient: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned lenient threshold 0.7); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 1 | `unit` | gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 2 | `unit` | gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 3 | `unit` | gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gemini-decision-1 noul=0.15175230843440438 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `unit` | gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `android` | gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `desktop` | gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 2 | `unit` | gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 2 | `android` | gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 2 | `desktop` | gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `unit` | gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gemini-decision-1 noul=0.4009174484164452 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `android` | gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.47512549978489305 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `desktop` | gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.4455988224231014 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 1 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned balanced threshold 0.5); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `unit` | gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `ios` | gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `android` | gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `desktop` | gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `unit` | gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `ios` | gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `android` | gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `desktop` | gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `unit` | gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gemini-decision-1 noul=0.15175230843440438 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `ios` | gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.14769835500487014 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `android` | gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.2512283593017139 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `desktop` | gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gemini-decision-1 noul=0.23971936866028443 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 1 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 2 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 3 | `desktop` | gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.26302439786023185 < untuned strict threshold 0.3); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `ios` | gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `android` | gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 1 | `desktop` | gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `ios` | gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `android` | gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 2 | `desktop` | gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `ios` | gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.14769835500487014 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `android` | gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.2512283593017139 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `strict` | `17-file-rename` | 3 | `desktop` | gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3 | default skip, rigor strict: model said skip (gemini-decision-1 noul=0.23971936866028443 < untuned strict threshold 0.3); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |

## Model: `gpt-6-luna-decision`

- **Decision API calls:** total=132, ok=132, input_tokens=129885 (mean=984), output_tokens=0
- **Cost:** effective=$0.012989 (reported `usage.cost`=$0.012989, `opencode.list_cost`=$0.012989); billing sources: `balance`=132
- **Hard 0/1 share:** 246/660 (37.3%) exact 0/1 (0=90, 1=156); near-extreme (<=0.01 or >=0.99): 315/660 (47.7%)
- **Probability repeat spread across repetitions:** mean=0.0000, max=0.0000 (non-zero spread in 0/220 job groups)

### Headline metrics for `gpt-6-luna-decision` (untuned thresholds, real CLI gate, `ok` runs only)

| Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | Missing / invalid | CLI Gate FN | CLI Gate FN rate | CLI Gate FP | Rep agreement (job) | Rep agreement (scenario) | Latency p50 / p95 / mean ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |
| `names-only` | `lenient` | 60/60 | 6/60 | 10.0% | 39/159 | 24.5% | 0 (R:0, S:0) | 0/108 | 0.0% | 39/156 | 100.0% (100/100) | 100.0% (20/20) | 335 / 454 / 345 |
| `names-only` | `balanced` | 60/60 | 24/111 | 21.6% | 30/150 | 20.0% | 0 (R:0, S:0) | 0/138 | 0.0% | 30/147 | 100.0% (100/100) | 100.0% (20/20) | 335 / 454 / 345 |
| `names-only` | `strict` | 60/60 | 24/141 | 17.0% | 0/114 | 0.0% | 0 (R:0, S:0) | 0/168 | 0.0% | 0/111 | 100.0% (100/100) | 100.0% (20/20) | 335 / 454 / 345 |
| `names-only` | `pedantic` | 60/60 | 15/141 | 10.6% | 18/96 | 18.8% | 0 (R:0, S:0) | 0/168 | 0.0% | 18/96 | 100.0% (100/100) | 100.0% (20/20) | 337 / 423 / 343 |
| `names-plus-diffs` | `lenient` | 60/60 | 12/60 | 20.0% | 30/159 | 18.9% | 0 (R:0, S:0) | 6/108 | 5.6% | 30/156 | 100.0% (100/100) | 100.0% (20/20) | 327 / 481 / 372 |
| `names-plus-diffs` | `balanced` | 60/60 | 24/111 | 21.6% | 39/150 | 26.0% | 0 (R:0, S:0) | 6/138 | 4.3% | 39/147 | 100.0% (100/100) | 100.0% (20/20) | 327 / 481 / 372 |
| `names-plus-diffs` | `strict` | 60/60 | 18/141 | 12.8% | 15/114 | 13.2% | 0 (R:0, S:0) | 0/168 | 0.0% | 15/111 | 100.0% (100/100) | 100.0% (20/20) | 327 / 481 / 372 |
| `names-plus-diffs` | `pedantic` | 60/60 | 3/141 | 2.1% | 51/96 | 53.1% | 0 (R:0, S:0) | 0/168 | 0.0% | 51/96 | 100.0% (100/100) | 100.0% (20/20) | 326 / 494 / 375 |

### Prompt context comparison for `gpt-6-luna-decision`: `names-only` vs `names-plus-diffs`

| Rigor | ok runs (names -> diffs) | Model FN (names -> diffs, delta) | Model FP (names -> diffs, delta) | CLI Gate FN (names -> diffs, delta) | Job agreement (names -> diffs) | Mean latency ms (names -> diffs) |
| --- | --- | --- | --- | --- | --- | --- |
| `lenient` | 60 -> 60 | 6 -> 12 (+6) | 39 -> 30 (-9) | 0 -> 6 (+6) | 100.0% -> 100.0% | 345 -> 372 |
| `balanced` | 60 -> 60 | 24 -> 24 (0) | 30 -> 39 (+9) | 0 -> 6 (+6) | 100.0% -> 100.0% | 345 -> 372 |
| `strict` | 60 -> 60 | 24 -> 18 (-6) | 0 -> 15 (+15) | 0 -> 0 (0) | 100.0% -> 100.0% | 345 -> 372 |
| `pedantic` | 60 -> 60 | 15 -> 3 (-12) | 18 -> 51 (+33) | 0 -> 0 (0) | 100.0% -> 100.0% | 343 -> 375 |

### Reliability / calibration table for `gpt-6-luna-decision` (`either` excluded, `ok` runs only)

> **Small-sample caveat:** Each rigor covers at most 20 scenarios (correlated across repetitions); per-bin counts are small and Brier/ECE numbers are indicative rather than statistically conclusive.

| Prompt mode | Rigor | Labeled n | Brier | ECE | [0.0,0.1) n / pred / emp | [0.1,0.3) n / pred / emp | [0.3,0.5) n / pred / emp | [0.5,0.7) n / pred / emp | [0.7,0.9) n / pred / emp | [0.9,1.0] n / pred / emp |
| --- | --- | ---: | ---: | ---: | --- | --- | --- | --- | --- | --- |
| `names-only` | `lenient` | 219 | 0.1977 | 0.1922 | 126 / 0.02 / 0.05 | 0 / n/a / n/a | 0 / n/a / n/a | 0 / n/a / n/a | 3 / 0.78 / 0.00 | 90 / 1.00 / 0.60 |
| `names-only` | `balanced` | 261 | 0.1986 | 0.2017 | 141 / 0.02 / 0.15 | 3 / 0.13 / 1.00 | 0 / n/a / n/a | 6 / 0.58 / 1.00 | 3 / 0.78 / 0.00 | 108 / 1.00 / 0.75 |
| `names-only` | `strict` | 255 | 0.0998 | 0.1186 | 135 / 0.02 / 0.16 | 3 / 0.13 / 1.00 | 3 / 0.47 / 1.00 | 12 / 0.56 / 1.00 | 3 / 0.71 / 1.00 | 99 / 0.99 / 1.00 |
| `names-only` | `pedantic` | 237 | 0.1480 | 0.1596 | 105 / 0.01 / 0.20 | 3 / 0.13 / 1.00 | 3 / 0.47 / 1.00 | 12 / 0.56 / 1.00 | 6 / 0.71 / 0.50 | 108 / 0.99 / 0.92 |
| `names-plus-diffs` | `lenient` | 219 | 0.1691 | 0.1744 | 111 / 0.04 / 0.03 | 6 / 0.20 / 0.00 | 15 / 0.36 / 0.60 | 9 / 0.61 / 0.00 | 15 / 0.84 / 0.20 | 63 / 0.99 / 0.71 |
| `names-plus-diffs` | `balanced` | 261 | 0.1824 | 0.1636 | 108 / 0.04 / 0.08 | 12 / 0.15 / 0.50 | 15 / 0.36 / 0.60 | 9 / 0.61 / 0.00 | 27 / 0.83 / 0.56 | 90 / 0.99 / 0.80 |
| `names-plus-diffs` | `strict` | 255 | 0.1048 | 0.0933 | 108 / 0.04 / 0.11 | 9 / 0.13 / 0.67 | 18 / 0.38 / 0.67 | 9 / 0.61 / 0.33 | 27 / 0.81 / 0.89 | 84 / 0.98 / 1.00 |
| `names-plus-diffs` | `pedantic` | 237 | 0.1367 | 0.1109 | 81 / 0.04 / 0.15 | 9 / 0.12 / 0.67 | 21 / 0.39 / 0.57 | 9 / 0.61 / 0.33 | 27 / 0.81 / 0.89 | 90 / 0.98 / 0.93 |

### Probability spread per expected label for `gpt-6-luna-decision` (`ok` runs only)

| Prompt mode | Rigor | Expected | n | Min | p25 | Median | p75 | Max | Mean |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `names-only` | `lenient` | `must-run` | 60 | 0.040 | 0.990 | 1.000 | 1.000 | 1.000 | 0.901 |
| `names-only` | `lenient` | `must-skip` | 159 | 0.000 | 0.000 | 0.010 | 0.090 | 1.000 | 0.252 |
| `names-only` | `lenient` | `either` | 81 | 0.000 | 0.470 | 0.950 | 1.000 | 1.000 | 0.683 |
| `names-only` | `balanced` | `must-run` | 111 | 0.000 | 0.640 | 1.000 | 1.000 | 1.000 | 0.768 |
| `names-only` | `balanced` | `must-skip` | 150 | 0.000 | 0.000 | 0.000 | 0.080 | 1.000 | 0.207 |
| `names-only` | `balanced` | `either` | 39 | 0.470 | 0.710 | 0.970 | 1.000 | 1.000 | 0.850 |
| `names-only` | `strict` | `must-run` | 141 | 0.000 | 0.540 | 0.990 | 1.000 | 1.000 | 0.775 |
| `names-only` | `strict` | `must-skip` | 114 | 0.000 | 0.000 | 0.000 | 0.010 | 0.080 | 0.012 |
| `names-only` | `strict` | `either` | 45 | 0.000 | 0.990 | 1.000 | 1.000 | 1.000 | 0.857 |
| `names-only` | `pedantic` | `must-run` | 141 | 0.000 | 0.540 | 0.990 | 1.000 | 1.000 | 0.775 |
| `names-only` | `pedantic` | `must-skip` | 96 | 0.000 | 0.000 | 0.000 | 0.010 | 0.970 | 0.119 |
| `names-only` | `pedantic` | `either` | 63 | 0.000 | 0.730 | 1.000 | 1.000 | 1.000 | 0.791 |
| `names-plus-diffs` | `lenient` | `must-run` | 60 | 0.090 | 0.890 | 0.990 | 1.000 | 1.000 | 0.842 |
| `names-plus-diffs` | `lenient` | `must-skip` | 159 | 0.000 | 0.020 | 0.050 | 0.390 | 1.000 | 0.255 |
| `names-plus-diffs` | `lenient` | `either` | 81 | 0.030 | 0.620 | 0.890 | 0.990 | 1.000 | 0.734 |
| `names-plus-diffs` | `balanced` | `must-run` | 111 | 0.030 | 0.790 | 0.990 | 1.000 | 1.000 | 0.794 |
| `names-plus-diffs` | `balanced` | `must-skip` | 150 | 0.000 | 0.020 | 0.050 | 0.590 | 1.000 | 0.268 |
| `names-plus-diffs` | `balanced` | `either` | 39 | 0.000 | 0.090 | 0.770 | 0.910 | 0.980 | 0.566 |
| `names-plus-diffs` | `strict` | `must-run` | 141 | 0.030 | 0.730 | 0.980 | 1.000 | 1.000 | 0.780 |
| `names-plus-diffs` | `strict` | `must-skip` | 114 | 0.000 | 0.020 | 0.040 | 0.060 | 0.830 | 0.108 |
| `names-plus-diffs` | `strict` | `either` | 45 | 0.000 | 0.070 | 0.850 | 1.000 | 1.000 | 0.627 |
| `names-plus-diffs` | `pedantic` | `must-run` | 141 | 0.030 | 0.730 | 0.980 | 1.000 | 1.000 | 0.780 |
| `names-plus-diffs` | `pedantic` | `must-skip` | 96 | 0.000 | 0.020 | 0.050 | 0.140 | 0.950 | 0.190 |
| `names-plus-diffs` | `pedantic` | `either` | 63 | 0.000 | 0.020 | 0.600 | 0.980 | 1.000 | 0.490 |

### Descriptive threshold sweep for `gpt-6-luna-decision` (sensitivity only — NOT used to pick thresholds)

> **Descriptive only:** The untuned thresholds (`lenient=0.70`, `balanced=0.50`, `strict=0.30`, `pedantic=0.05`) were fixed prior to any live run and are **not** tuned from this sweep.

| Prompt mode | Rigor | Threshold (`p >= τ`) | Model FN | Model FN rate | Model FP | Model FP rate |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `names-only` | `lenient` | 0.05 | 3/60 | 5.0% | 54/159 | 34.0% |
| `names-only` | `lenient` | 0.10 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.20 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.30 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.40 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.50 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.60 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.70 | 6/60 | 10.0% | 39/159 | 24.5% |
| `names-only` | `lenient` | 0.80 | 6/60 | 10.0% | 36/159 | 22.6% |
| `names-only` | `lenient` | 0.90 | 6/60 | 10.0% | 36/159 | 22.6% |
| `names-only` | `lenient` | 0.95 | 6/60 | 10.0% | 36/159 | 22.6% |
| `names-only` | `balanced` | 0.05 | 15/111 | 13.5% | 45/150 | 30.0% |
| `names-only` | `balanced` | 0.10 | 21/111 | 18.9% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.20 | 24/111 | 21.6% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.30 | 24/111 | 21.6% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.40 | 24/111 | 21.6% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.50 | 24/111 | 21.6% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.60 | 27/111 | 24.3% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.70 | 30/111 | 27.0% | 30/150 | 20.0% |
| `names-only` | `balanced` | 0.80 | 30/111 | 27.0% | 27/150 | 18.0% |
| `names-only` | `balanced` | 0.90 | 30/111 | 27.0% | 27/150 | 18.0% |
| `names-only` | `balanced` | 0.95 | 30/111 | 27.0% | 27/150 | 18.0% |
| `names-only` | `strict` | 0.05 | 15/141 | 10.6% | 12/114 | 10.5% |
| `names-only` | `strict` | 0.10 | 21/141 | 14.9% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.20 | 24/141 | 17.0% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.30 | 24/141 | 17.0% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.40 | 24/141 | 17.0% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.50 | 27/141 | 19.1% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.60 | 36/141 | 25.5% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.70 | 39/141 | 27.7% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.80 | 42/141 | 29.8% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.90 | 42/141 | 29.8% | 0/114 | 0.0% |
| `names-only` | `strict` | 0.95 | 45/141 | 31.9% | 0/114 | 0.0% |
| `names-only` | `pedantic` | 0.05 | 15/141 | 10.6% | 18/96 | 18.8% |
| `names-only` | `pedantic` | 0.10 | 21/141 | 14.9% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.20 | 24/141 | 17.0% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.30 | 24/141 | 17.0% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.40 | 24/141 | 17.0% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.50 | 27/141 | 19.1% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.60 | 36/141 | 25.5% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.70 | 39/141 | 27.7% | 12/96 | 12.5% |
| `names-only` | `pedantic` | 0.80 | 42/141 | 29.8% | 9/96 | 9.4% |
| `names-only` | `pedantic` | 0.90 | 42/141 | 29.8% | 9/96 | 9.4% |
| `names-only` | `pedantic` | 0.95 | 45/141 | 31.9% | 6/96 | 6.3% |
| `names-plus-diffs` | `lenient` | 0.05 | 0/60 | 0.0% | 90/159 | 56.6% |
| `names-plus-diffs` | `lenient` | 0.10 | 3/60 | 5.0% | 51/159 | 32.1% |
| `names-plus-diffs` | `lenient` | 0.20 | 3/60 | 5.0% | 48/159 | 30.2% |
| `names-plus-diffs` | `lenient` | 0.30 | 3/60 | 5.0% | 45/159 | 28.3% |
| `names-plus-diffs` | `lenient` | 0.40 | 9/60 | 15.0% | 39/159 | 24.5% |
| `names-plus-diffs` | `lenient` | 0.50 | 12/60 | 20.0% | 39/159 | 24.5% |
| `names-plus-diffs` | `lenient` | 0.60 | 12/60 | 20.0% | 36/159 | 22.6% |
| `names-plus-diffs` | `lenient` | 0.70 | 12/60 | 20.0% | 30/159 | 18.9% |
| `names-plus-diffs` | `lenient` | 0.80 | 12/60 | 20.0% | 27/159 | 17.0% |
| `names-plus-diffs` | `lenient` | 0.90 | 15/60 | 25.0% | 18/159 | 11.3% |
| `names-plus-diffs` | `lenient` | 0.95 | 18/60 | 30.0% | 18/159 | 11.3% |
| `names-plus-diffs` | `balanced` | 0.05 | 3/111 | 2.7% | 87/150 | 58.0% |
| `names-plus-diffs` | `balanced` | 0.10 | 9/111 | 8.1% | 51/150 | 34.0% |
| `names-plus-diffs` | `balanced` | 0.20 | 15/111 | 13.5% | 48/150 | 32.0% |
| `names-plus-diffs` | `balanced` | 0.30 | 15/111 | 13.5% | 45/150 | 30.0% |
| `names-plus-diffs` | `balanced` | 0.40 | 21/111 | 18.9% | 39/150 | 26.0% |
| `names-plus-diffs` | `balanced` | 0.50 | 24/111 | 21.6% | 39/150 | 26.0% |
| `names-plus-diffs` | `balanced` | 0.60 | 24/111 | 21.6% | 36/150 | 24.0% |
| `names-plus-diffs` | `balanced` | 0.70 | 24/111 | 21.6% | 30/150 | 20.0% |
| `names-plus-diffs` | `balanced` | 0.80 | 30/111 | 27.0% | 27/150 | 18.0% |
| `names-plus-diffs` | `balanced` | 0.90 | 39/111 | 35.1% | 18/150 | 12.0% |
| `names-plus-diffs` | `balanced` | 0.95 | 42/111 | 37.8% | 18/150 | 12.0% |
| `names-plus-diffs` | `strict` | 0.05 | 3/141 | 2.1% | 51/114 | 44.7% |
| `names-plus-diffs` | `strict` | 0.10 | 12/141 | 8.5% | 18/114 | 15.8% |
| `names-plus-diffs` | `strict` | 0.20 | 18/141 | 12.8% | 15/114 | 13.2% |
| `names-plus-diffs` | `strict` | 0.30 | 18/141 | 12.8% | 15/114 | 13.2% |
| `names-plus-diffs` | `strict` | 0.40 | 24/141 | 17.0% | 9/114 | 7.9% |
| `names-plus-diffs` | `strict` | 0.50 | 30/141 | 21.3% | 9/114 | 7.9% |
| `names-plus-diffs` | `strict` | 0.60 | 30/141 | 21.3% | 6/114 | 5.3% |
| `names-plus-diffs` | `strict` | 0.70 | 33/141 | 23.4% | 3/114 | 2.6% |
| `names-plus-diffs` | `strict` | 0.80 | 48/141 | 34.0% | 3/114 | 2.6% |
| `names-plus-diffs` | `strict` | 0.90 | 57/141 | 40.4% | 0/114 | 0.0% |
| `names-plus-diffs` | `strict` | 0.95 | 66/141 | 46.8% | 0/114 | 0.0% |
| `names-plus-diffs` | `pedantic` | 0.05 | 3/141 | 2.1% | 51/96 | 53.1% |
| `names-plus-diffs` | `pedantic` | 0.10 | 12/141 | 8.5% | 27/96 | 28.1% |
| `names-plus-diffs` | `pedantic` | 0.20 | 18/141 | 12.8% | 24/96 | 25.0% |
| `names-plus-diffs` | `pedantic` | 0.30 | 18/141 | 12.8% | 24/96 | 25.0% |
| `names-plus-diffs` | `pedantic` | 0.40 | 24/141 | 17.0% | 18/96 | 18.8% |
| `names-plus-diffs` | `pedantic` | 0.50 | 30/141 | 21.3% | 15/96 | 15.6% |
| `names-plus-diffs` | `pedantic` | 0.60 | 30/141 | 21.3% | 12/96 | 12.5% |
| `names-plus-diffs` | `pedantic` | 0.70 | 33/141 | 23.4% | 9/96 | 9.4% |
| `names-plus-diffs` | `pedantic` | 0.80 | 48/141 | 34.0% | 9/96 | 9.4% |
| `names-plus-diffs` | `pedantic` | 0.90 | 57/141 | 40.4% | 6/96 | 6.3% |
| `names-plus-diffs` | `pedantic` | 0.95 | 66/141 | 46.8% | 3/96 | 3.1% |

### False negatives for `gpt-6-luna-decision` (`ok` runs, untuned thresholds)

#### Raw model false negatives (`must-run` below untuned threshold)

| Prompt mode | Rigor | Scenario | Rep | Job | Gate ran? | `would_run`? | Model verdict note |
| --- | --- | --- | ---: | --- | --- | --- | --- |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned lenient threshold 0.7 |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned lenient threshold 0.7 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0.13 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0.13 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0.13 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned balanced threshold 0.5 |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned balanced threshold 0.5 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0.13 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0.13 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.06 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0.13 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned strict threshold 0.3 |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned strict threshold 0.3 |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.03 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.04 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.01 < untuned pedantic threshold 0.05 |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.01 < untuned pedantic threshold 0.05 |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 1 | `desktop` | no | no | gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 2 | `desktop` | no | no | gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | no | no | gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.3 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.3 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.3 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 1 | `unit` | no | no | gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 2 | `unit` | no | no | gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 3 | `unit` | no | no | gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7 |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 1 | `desktop` | no | no | gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | no | no | gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | no | no | gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.1 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.11 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.1 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.11 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0.09 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.1 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.11 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.3 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.3 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.3 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `unit` | no | no | gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `unit` | no | no | gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `unit` | no | no | gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | gpt-6-luna-decision noul=0.1 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | gpt-6-luna-decision noul=0.11 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | gpt-6-luna-decision noul=0.1 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | gpt-6-luna-decision noul=0.11 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | gpt-6-luna-decision noul=0.1 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | gpt-6-luna-decision noul=0.11 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 1 | `docs-site` | yes | yes | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 2 | `docs-site` | yes | yes | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `docs-site` | yes | yes | gpt-6-luna-decision noul=0.09 < untuned strict threshold 0.3 |
| `names-plus-diffs` | `pedantic` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned pedantic threshold 0.05 |
| `names-plus-diffs` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned pedantic threshold 0.05 |
| `names-plus-diffs` | `pedantic` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | gpt-6-luna-decision noul=0.03 < untuned pedantic threshold 0.05 |

#### Final CLI gate false negatives (`must-run` skipped by CLI gate on non-deterministic `ok` runs)

| Prompt mode | Rigor | Scenario | Rep | Job | Model verdict note | CLI gate reason |
| --- | --- | --- | ---: | --- | --- | --- |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 1 | `desktop` | gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7 | default skip, rigor lenient: model said skip (gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 2 | `desktop` | gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7 | default skip, rigor lenient: model said skip (gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7 | default skip, rigor lenient: model said skip (gpt-6-luna-decision noul=0.41 < untuned lenient threshold 0.7); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 1 | `unit` | gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 2 | `unit` | gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `17-file-rename` | 3 | `unit` | gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7 | default run, rigor lenient: model said skip (gpt-6-luna-decision noul=0.33 < untuned lenient threshold 0.7); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 1 | `desktop` | gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5 | default skip, rigor balanced: model said skip (gpt-6-luna-decision noul=0.41 < untuned balanced threshold 0.5); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `unit` | gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 2 | `unit` | gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `unit` | gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5 | default run, rigor balanced: model said skip (gpt-6-luna-decision noul=0.33 < untuned balanced threshold 0.5); graph: run (changed files affect `ui`, a dependency of root `android_host`) |

