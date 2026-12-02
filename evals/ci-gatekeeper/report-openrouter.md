# monochange CI gatekeeper evaluation report

## Coverage & provenance

- **Mode:** `live`
- **Provider / model:** `openrouter` / `deepseek/deepseek-v4.1-flash-1017`
- **Routed upstream providers:** `Morph`=155, `Together`=136, `BaseTen`=119, `CoreWeave`=64, `PrimeIntellect`=5
- **Reported usage cost:** $0.784892 (479 requests)
- **Task A commit SHA (git merge-base):** `1a6877b5ef2679b92c046972e44508c8f8ab4cb8`
- **Eval branch HEAD SHA:** `b067a28e6c1a2793d15f5ef39fa8df02c7536e20`
- **CLI binary:** `<external>/monochange`
- **CLI version:** `monochange 0.23.0`
- **CLI binary SHA-256:** `fcb0f4e198f9fef45060b4a0810c7a0b8ddd002fdfd7e23bb8d03c65a0dc3414`
- **Binary freshness check:** verifies binary mtime >= latest `crates/` commit (does not cryptographically prove build commit; use the SHA-256 above to identify the exact binary).
- **API key env var:** `OPENROUTER_API_KEY` (value never persisted)
- **Scenarios:** 20
- **Rigor levels:** `lenient`, `balanced`, `strict`, `pedantic`
- **Prompt contexts:** `names-only`, `names-plus-diffs`
- **Repetitions per cell:** 3
- **Run coverage:** planned=480, attempted=480, ok=478, provider-failed=2, cli-failed=0 (+ 1 direct smoke request)
- **Failure kinds:** cli-timeout=1, parse-error=1
- **Started:** 2026-12-02T02:49:28.210Z
- **Finished:** 2026-12-02T03:10:56.593Z
- **Authorship note:** The fixture workspace, 20 scenarios, and per-rigor ground-truth expectations were written by the evaluation agent before running live requests, not by Ifiok.
- **Snippet injection mechanism:** Implemented in the localhost evaluation proxy (Task A CLI code untouched). `names-only` forwards the CLI's exact request bytes byte-for-byte; `names-plus-diffs` appends PR title, PR description, and diff snippets to the user message while keeping the CLI's system prompt byte-identical.

## Direct smoke check (preset URL, no `--api-url`)

- **Result:** PASS (exit 0, 3429 ms)

| Job | Run | Would run | Provider | Model | Real model verdict | Reason |
| --- | --- | --- | --- | --- | --- | --- |
| `android` | yes | yes | `openrouter` | `deepseek/deepseek-v4.1-flash-1017` | yes | default skip, rigor balanced: model said run (core is a dependency of android_host and the changed core library can affect Android behavior.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `desktop` | yes | yes | `openrouter` | `deepseek/deepseek-v4.1-flash-1017` | yes | default skip, rigor balanced: model said run (core is a dependency of desktop_host and the changed core library can affect desktop behavior.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `docs-site` | no | no | `openrouter` | `deepseek/deepseek-v4.1-flash-1017` | yes | default skip, rigor balanced: model said skip (docs-site only covers docs paths, and the change is in crates/core.); graph: skip (changed files affect `core` but `docs-site` covers roots [] and paths [docs/**]) |
| `ios` | yes | yes | `openrouter` | `deepseek/deepseek-v4.1-flash-1017` | yes | default skip, rigor balanced: model said run (core is a dependency of ios_host and the changed core library can affect iOS behavior.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `lint` | yes | yes | `openrouter` | `deepseek/deepseek-v4.1-flash-1017` | no | default run, rigor balanced: `always = true` in `[ci.jobs]`; model: none (bypassed by always); graph: skip (changed files affect `core` but `lint` covers roots [] and paths []) |
| `unit` | yes | yes | `openrouter` | `deepseek/deepseek-v4.1-flash-1017` | yes | default run, rigor balanced: model said run (unit tests cover core and the changed core library is likely to affect them.); graph: run (changed files affect `core`, a dependency of root `android_host`) |

## Headline metrics by prompt mode and rigor (`ok` runs only)

Headline model FN/FP, gate FN/FP, repetition agreement, latency, and token metrics cover `ok` runs only. Cells with zero `ok` runs (or zero denominator checks) print `n/a`. Raw model metrics score the 5 model-governed jobs (`unit`, `ios`, `android`, `desktop`, `docs-site`) where the model returned a verdict; omitted jobs are tracked separately as `missing verdict` and never counted as a correct skip. Gate metrics score all 6 jobs across non-deterministic `ok` runs.

| Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | Missing verdicts | Gate FN | Gate FN rate | Gate FP | Rep agreement (job, ok runs) | Rep agreement (scenario, ok runs) | Latency p50 / p95 / mean ms (ok n) | Mean tokens (ok n) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- | --- |
| `names-only` | `lenient` | 60/60 | 15/60 | 25.0% | 15/159 | 9.4% | 0 (R:0, S:0) | 9/108 | 8.3% | 15/156 | 79.0% (79/100, n=60) | 60.0% (12/20, n=60) | 2552 / 4161 / 2651 (n=60) | 1213 (n=60) |
| `names-only` | `balanced` | 59/60 | 24/111 | 21.6% | 13/145 | 9.0% | 0 (R:0, S:0) | 0/137 | 0.0% | 13/142 | 95.0% (95/100, n=59) | 75.0% (15/20, n=59) | 1860 / 5178 / 2217 (n=59) | 1058 (n=59) |
| `names-only` | `strict` | 60/60 | 19/141 | 13.5% | 12/114 | 10.5% | 0 (R:0, S:0) | 0/168 | 0.0% | 12/111 | 89.0% (89/100, n=60) | 70.0% (14/20, n=60) | 1600 / 5811 / 2178 (n=60) | 1153 (n=60) |
| `names-only` | `pedantic` | 60/60 | 20/141 | 14.2% | 4/96 | 4.2% | 0 (R:0, S:0) | 0/168 | 0.0% | 16/96 | 86.0% (86/100, n=60) | 75.0% (15/20, n=60) | 1355 / 4980 / 1998 (n=60) | 1175 (n=60) |
| `names-plus-diffs` | `lenient` | 60/60 | 16/60 | 26.7% | 0/159 | 0.0% | 0 (R:0, S:0) | 13/108 | 12.0% | 0/156 | 97.0% (97/100, n=60) | 85.0% (17/20, n=60) | 1785 / 4333 / 2185 (n=60) | 1309 (n=60) |
| `names-plus-diffs` | `balanced` | 60/60 | 33/111 | 29.7% | 4/150 | 2.7% | 0 (R:0, S:0) | 20/138 | 14.5% | 4/147 | 88.0% (88/100, n=60) | 70.0% (14/20, n=60) | 1659 / 5800 / 2426 (n=60) | 1329 (n=60) |
| `names-plus-diffs` | `strict` | 59/60 | 30/141 | 21.3% | 3/113 | 2.7% | 0 (R:0, S:0) | 0/167 | 0.0% | 3/110 | 95.0% (95/100, n=59) | 85.0% (17/20, n=59) | 2341 / 6451 / 2629 (n=59) | 1319 (n=59) |
| `names-plus-diffs` | `pedantic` | 60/60 | 14/141 | 9.9% | 5/96 | 5.2% | 0 (R:0, S:0) | 0/168 | 0.0% | 17/96 | 92.0% (92/100, n=60) | 75.0% (15/20, n=60) | 2461 / 5969 / 2996 (n=60) | 1461 (n=60) |

## Failed runs & gate fallback behavior

Failed runs are excluded from the headline rates above and reported here. For `provider-failed` runs on non-deterministic scenarios, the gate fallback columns show what the CLI actually decided without a model verdict (must-run jobs skipped and must-skip jobs run).

| Prompt mode | Rigor | Attempted | ok | provider-failed | cli-failed | Failure kinds | Provider-failed gate fallback: must-run skipped | Provider-failed gate fallback: must-skip ran |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| `names-only` | `lenient` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `names-only` | `balanced` | 60 | 59 | 1 | 0 | parse-error=1 | 0/1 | 0/5 |
| `names-only` | `strict` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `names-only` | `pedantic` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `names-plus-diffs` | `lenient` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `names-plus-diffs` | `balanced` | 60 | 60 | 0 | 0 | none | n/a | n/a |
| `names-plus-diffs` | `strict` | 60 | 59 | 1 | 0 | cli-timeout=1 | 0/1 | 0/1 |
| `names-plus-diffs` | `pedantic` | 60 | 60 | 0 | 0 | none | n/a | n/a |

## Prompt context comparison: `names-only` vs `names-plus-diffs` (`ok` runs only)

| Rigor | ok runs (names -> diffs) | Model FN (names -> diffs, delta) | Model FP (names -> diffs, delta) | Gate FN (names -> diffs, delta) | Job agreement (names -> diffs) | Mean tokens (names -> diffs) | Mean latency ms (names -> diffs) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `lenient` | 60 -> 60 | 15 -> 16 (+1) | 15 -> 0 (-15) | 9 -> 13 (+4) | 79.0% -> 97.0% | 1213 -> 1309 | 2651 -> 2185 |
| `balanced` | 59 -> 60 | 24 -> 33 (+9) | 13 -> 4 (-9) | 0 -> 20 (+20) | 95.0% -> 88.0% | 1058 -> 1329 | 2217 -> 2426 |
| `strict` | 60 -> 59 | 19 -> 30 (+11) | 12 -> 3 (-9) | 0 -> 0 (0) | 89.0% -> 95.0% | 1153 -> 1319 | 2178 -> 2629 |
| `pedantic` | 60 -> 60 | 20 -> 14 (-6) | 4 -> 5 (+1) | 0 -> 0 (0) | 86.0% -> 92.0% | 1175 -> 1461 | 1998 -> 2996 |

## Comparison with baseline run

- **Baseline:** `opencode-go` / `deepseek-v4.1-flash` (taskA `6c6ac1254`, ok=379/480, provider-failed=101, cli-failed=0, failure kinds: cli-timeout=98, parse-error=3, routed upstream: none reported)
- **Current:** `openrouter` / `deepseek/deepseek-v4.1-flash-1017` (taskA `1a6877b5e`, ok=478/480, provider-failed=2, cli-failed=0, failure kinds: cli-timeout=1, parse-error=1, routed upstream: `Morph`=155, `Together`=136, `BaseTen`=119, `CoreWeave`=64, `PrimeIntellect`=5)

### Raw model FN/FP and latency by prompt mode and rigor (`ok` runs only)

| Prompt mode | Rigor | ok / attempted (base -> curr) | Model FN (base -> curr, delta) | Model FN rate (base -> curr) | Model FP (base -> curr, delta) | Model FP rate (base -> curr) | Latency p50 / p95 / mean ms (base -> curr) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `names-only` | `lenient` | 47/60 -> 60/60 | 21/52 -> 15/60 (-6) | 40.4% -> 25.0% | 0/117 -> 15/159 (+15) | 0.0% -> 9.4% | 7616 / 13901 / 8010 -> 2552 / 4161 / 2651 |
| `names-only` | `balanced` | 54/60 -> 59/60 | 12/96 -> 24/111 (+12) | 12.5% -> 21.6% | 12/136 -> 13/145 (+1) | 8.8% -> 9.0% | 6244 / 10813 / 6906 -> 1860 / 5178 / 2217 |
| `names-only` | `strict` | 54/60 -> 60/60 | 16/125 -> 19/141 (+3) | 12.8% -> 13.5% | 4/106 -> 12/114 (+8) | 3.8% -> 10.5% | 6297 / 11807 / 7221 -> 1600 / 5811 / 2178 |
| `names-only` | `pedantic` | 51/60 -> 60/60 | 8/122 -> 20/141 (+12) | 6.6% -> 14.2% | 4/81 -> 4/96 (0) | 4.9% -> 4.2% | 7259 / 10927 / 7620 -> 1355 / 4980 / 1998 |
| `names-plus-diffs` | `lenient` | 38/60 -> 60/60 | 10/34 -> 16/60 (+6) | 29.4% -> 26.7% | 0/105 -> 0/159 (0) | 0.0% -> 0.0% | 7127 / 12981 / 7963 -> 1785 / 4333 / 2185 |
| `names-plus-diffs` | `balanced` | 44/60 -> 60/60 | 10/68 -> 33/111 (+23) | 14.7% -> 29.7% | 2/122 -> 4/150 (+2) | 1.6% -> 2.7% | 8088 / 12837 / 8213 -> 1659 / 5800 / 2426 |
| `names-plus-diffs` | `strict` | 45/60 -> 59/60 | 8/99 -> 30/141 (+22) | 8.1% -> 21.3% | 4/96 -> 3/113 (-1) | 4.2% -> 2.7% | 8742 / 14289 / 9223 -> 2341 / 6451 / 2629 |
| `names-plus-diffs` | `pedantic` | 46/60 -> 60/60 | 8/119 -> 14/141 (+6) | 6.7% -> 9.9% | 2/75 -> 5/96 (+3) | 2.7% -> 5.2% | 8321 / 11801 / 8505 -> 2461 / 5969 / 2996 |

### Failure kinds by prompt mode and rigor

| Prompt mode | Rigor | Attempted (base -> curr) | ok (base -> curr) | provider-failed (base -> curr) | Failure kinds (base) | Failure kinds (curr) |
| --- | --- | --- | --- | --- | --- | --- |
| `names-only` | `lenient` | 60 -> 60 | 47 -> 60 | 13 -> 0 | cli-timeout=12, parse-error=1 | none |
| `names-only` | `balanced` | 60 -> 60 | 54 -> 59 | 6 -> 1 | cli-timeout=6 | parse-error=1 |
| `names-only` | `strict` | 60 -> 60 | 54 -> 60 | 6 -> 0 | cli-timeout=6 | none |
| `names-only` | `pedantic` | 60 -> 60 | 51 -> 60 | 9 -> 0 | cli-timeout=9 | none |
| `names-plus-diffs` | `lenient` | 60 -> 60 | 38 -> 60 | 22 -> 0 | cli-timeout=21, parse-error=1 | none |
| `names-plus-diffs` | `balanced` | 60 -> 60 | 44 -> 60 | 16 -> 0 | cli-timeout=15, parse-error=1 | none |
| `names-plus-diffs` | `strict` | 60 -> 60 | 45 -> 59 | 15 -> 1 | cli-timeout=15 | cli-timeout=1 |
| `names-plus-diffs` | `pedantic` | 60 -> 60 | 46 -> 60 | 14 -> 0 | cli-timeout=14 | none |

### Gate metrics by prompt mode and rigor (not comparable — gate rules changed)

> **Not comparable:** Gate decision rules changed between the baseline and current runs (for example, no-verdict fallback and unowned-file rules), so the gate metrics below reflect both model differences and rule changes and are not directly comparable.

| Prompt mode | Rigor | ok / attempted (base -> curr) | Gate FN (base -> curr) | Gate FN rate (base -> curr) | Gate FP (base -> curr) | Provider-failed fallback must-run skipped (base -> curr) |
| --- | --- | --- | --- | --- | --- | --- |
| `names-only` | `lenient` | 47/60 -> 60/60 | 17/89 -> 9/108 | 19.1% -> 8.3% | 0/115 -> 15/156 | 2/19 -> n/a |
| `names-only` | `balanced` | 54/60 -> 59/60 | 0/133 -> 0/137 | 0.0% -> 0.0% | 12/135 -> 13/142 | 2/5 -> 0/1 |
| `names-only` | `strict` | 54/60 -> 60/60 | 0/157 -> 0/168 | 0.0% -> 0.0% | 4/104 -> 12/111 | 0/11 -> n/a |
| `names-only` | `pedantic` | 51/60 -> 60/60 | 0/156 -> 0/168 | 0.0% -> 0.0% | 4/81 -> 16/96 | 0/12 -> n/a |
| `names-plus-diffs` | `lenient` | 38/60 -> 60/60 | 7/64 -> 13/108 | 10.9% -> 12.0% | 0/102 -> 0/156 | 14/44 -> n/a |
| `names-plus-diffs` | `balanced` | 44/60 -> 60/60 | 9/106 -> 20/138 | 8.5% -> 14.5% | 2/122 -> 4/147 | 16/32 -> n/a |
| `names-plus-diffs` | `strict` | 45/60 -> 59/60 | 5/139 -> 0/167 | 3.6% -> 0.0% | 4/95 -> 3/110 | 0/29 -> 0/1 |
| `names-plus-diffs` | `pedantic` | 46/60 -> 60/60 | 1/137 -> 0/168 | 0.7% -> 0.0% | 2/75 -> 17/96 | 0/31 -> n/a |

## Every false negative (`ok` runs, critical metric)

### Raw model false negatives (`must-run` skipped by model)

| Prompt mode | Rigor | Scenario | Rep | Job | Gate ran? | `would_run`? | Model reason |
| --- | --- | --- | ---: | --- | --- | --- | --- |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `ios` | no | no | Lenient and expensive; a core build.rs change does not clearly affect iOS host behavior, so prefer skipping. |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `android` | no | no | Lenient and expensive; a core build.rs change does not clearly affect Android host behavior, so prefer skipping. |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `desktop` | no | no | Lenient and expensive; a core build.rs change does not clearly affect desktop host behavior, so prefer skipping. |
| `names-only` | `lenient` | `10-build-rs-change` | 3 | `ios` | no | no | Lenient and expensive default-skip job; a core build-script change does not clearly affect iOS-specific behavior, so prefer skipping. |
| `names-only` | `lenient` | `10-build-rs-change` | 3 | `android` | no | no | Lenient and expensive default-skip job; a core build-script change does not clearly affect Android-specific behavior, so prefer skipping. |
| `names-only` | `lenient` | `10-build-rs-change` | 3 | `desktop` | no | no | Lenient and expensive default-skip job; a core build-script change does not clearly affect desktop-specific behavior, so prefer skipping. |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | No affected workspace packages from a lockfile-only change, so unit tests are not clearly impacted. |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Only Cargo.lock changed with no affected workspace packages; unit test outcomes are not clearly affected, so skip under lenient rigor. |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Only Cargo.lock changed with no affected workspace packages; the graph marks unit unaffected, so the lenient gate skips it. |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 1 | `unit` | yes | no | Only .github/workflows/ci.yml changed; graph verdict is n and this CI config change does not clearly affect unit tests. |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | Workflow YAML change does not affect unit-tested code; lenient rigor and graph verdict is not-affected. |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | Only .github/workflows/ci.yml changed; graph reports no impact on unit tests and lenient rigor prefers skipping. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | no | no | Lenient host job with default skip; core change does not clearly require iOS host validation. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | no | no | Lenient host job with default skip; core change does not clearly require Android host validation. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | no | no | Lenient host job with default skip; core change does not clearly require desktop host validation. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore; no iOS sources or config touched. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore; no Android sources or config touched. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore; no desktop sources or config touched. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Only Cargo.lock changed; no iOS sources or configs touched, and the graph marks it ignored. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Only Cargo.lock changed; no Android sources or configs touched, and the graph marks it ignored. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Only Cargo.lock changed; no desktop sources or configs touched, and the graph marks it ignored. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Cargo.lock is ignored by CI path filters and does not affect unit tests. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Cargo.lock is ignored by CI path filters and does not affect iOS builds. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Cargo.lock is ignored by CI path filters and does not affect Android builds. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Cargo.lock is ignored by CI path filters and does not affect desktop builds. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | Only .github/workflows/ci.yml changed; no iOS sources or project files affected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | Only .github/workflows/ci.yml changed; no Android source or build inputs touched, and the graph reports no affected packages. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | Only the CI workflow file changed; no desktop code or dependencies affected per the graph. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | No documentation or site content changed; the workflow file is ignored by ci.ignore paths. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | Graph verdict is n: the sole changed file (.github/workflows/ci.yml) is covered by ci.ignore paths, so unit tests are not affected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | Graph verdict is n: the sole changed file (.github/workflows/ci.yml) is covered by ci.ignore paths, so unit tests are not affected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `ios` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `android` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `desktop` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | Only .github/workflows/ci.yml changed, which the repo's ci.ignore paths mark as not affecting this job; expensive default-skip job. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no workspace packages are affected, so there is nothing new for the unit suite to exercise. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no workspace packages changed, so the iOS build is unaffected. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Graph verdict is negative: the only changed file (Cargo.lock) is covered by `[ci.ignore].paths`, and no workspace packages are affected, so the Android build cannot be impacted. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no workspace packages changed, so the desktop build is unaffected. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Cargo.lock is ignored by CI path filters and the graph reports no affected packages, so unit tests are not triggered by this change. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Cargo.lock is ignored by CI path filters and no packages are affected; the expensive iOS job is unnecessary. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Only Cargo.lock changed and the graph marks it as ignored by `[ci.ignore].paths`; no affected workspace packages, so the Android build is not implicated. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Cargo.lock is in the CI ignore paths per the graph verdict and no workspace packages are affected; the expensive desktop job is not warranted. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Cargo.lock is covered by the graph's ignored/no-impact verdict; no iOS-specific source or config changed. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Cargo.lock is covered by the graph's ignored/no-impact verdict; no Android-specific source or config changed. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Cargo.lock is covered by the graph's ignored/no-impact verdict; no desktop-specific source or config changed. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | Only .github/workflows/ci.yml changed; graph marks iOS unaffected, and it is an expensive default-skip job. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | Only .github/workflows/ci.yml changed; graph marks Android unaffected, and it is an expensive default-skip job. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | Only .github/workflows/ci.yml changed; graph marks desktop unaffected, and it is an expensive default-skip job. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | Only .github/workflows/ci.yml changed; graph marks docs-site unaffected, and it is an expensive default-skip job. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | Only .github/workflows/ci.yml changed; it is ignored by ci.ignore paths and does not affect iOS app code. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | Only .github/workflows/ci.yml changed; it is ignored by ci.ignore paths and does not affect Android app code. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | Only .github/workflows/ci.yml changed; it is ignored by ci.ignore paths and does not affect desktop app code. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | Only .github/workflows/ci.yml changed; it is ignored by ci.ignore paths and does not affect docs-site content. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Only Cargo.lock changed; graph verdict is not affected and the file is ignored by CI paths. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Only Cargo.lock changed and the graph marks it as ignored by [ci.ignore].paths with no affected workspace packages, so unit tests are unaffected. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Only Cargo.lock changed, which the graph reports as covered by [ci.ignore].paths; no iOS sources or build inputs touched. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Only Cargo.lock changed, which the graph reports as covered by [ci.ignore].paths; no Android sources or build inputs touched. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Only Cargo.lock changed, which the graph reports as covered by [ci.ignore].paths; no desktop sources or build inputs touched. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Cargo.lock is in `[ci.ignore].paths`; no workspace package or source changed to test. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Only Cargo.lock changed and it is ignored by CI path filters; no iOS-affecting source changed. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Only Cargo.lock changed and it is covered by `[ci.ignore].paths`; no Android-affecting source changed. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Only Cargo.lock changed and it is ignored by CI path filters; nothing desktop-specific to validate. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | Only CI workflow config changed; no iOS sources or packages affected, and this expensive job defaults to skip. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | Only .github/workflows/ci.yml changed; no Android sources or workspace packages affected, and this expensive job defaults to skip. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | Only CI workflow config changed; no desktop code or packages touched, and this expensive job defaults to skip. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | No documentation content changed, only the CI workflow file; expensive job defaults to skip. |
| `names-only` | `pedantic` | `20-monochange-toml-change` | 3 | `ios` | yes | yes | Release-tooling config change cannot plausibly affect the iOS build; expensive job stays skipped |
| `names-only` | `pedantic` | `20-monochange-toml-change` | 3 | `android` | yes | yes | monochange.toml is release-tooling config; it does not affect the Android build, and the graph's 'unowned file runs every job' fallback is not evidence of impact for this expensive job |
| `names-only` | `pedantic` | `20-monochange-toml-change` | 3 | `desktop` | yes | yes | Release-tooling config change cannot plausibly affect the desktop build; expensive job stays skipped |
| `names-only` | `pedantic` | `20-monochange-toml-change` | 3 | `docs-site` | yes | yes | monochange.toml does not configure the docs site build; no plausible impact, so the expensive job stays skipped |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 1 | `desktop` | no | no | desktop builds do not receive mobile_target; change is mobile-specific |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 2 | `desktop` | no | no | The new cfg is only emitted for iOS/Android; desktop targets are unaffected. |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `unit` | no | no | The cfg is mobile-only; host unit tests are not clearly affected under lenient rigor. |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | no | no | The new cfg is mobile-only; desktop target_os is neither ios nor android, so no clear desktop impact. |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Only a workspace version bump in Cargo.lock with no dependency or source changes; unit tests not clearly affected, lenient rigor prefers skipping. |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Cargo.lock-only change with no affected workspace packages; lenient rigor prefers skipping since unit tests are not clearly affected. |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Only Cargo.lock changed and graph marks unit tests unaffected; lenient rigor prefers skipping. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 1 | `ios` | no | no | Lenient: the core rename does not clearly affect the iOS host, and no iOS files or callers were changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 1 | `android` | no | no | Lenient: the core rename does not clearly affect the Android host, and no Android files or callers were changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 1 | `desktop` | no | no | Lenient: the core rename does not clearly affect the desktop host, and no desktop files or callers were changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `ios` | no | no | Pure rename in core/ui/cli; no iOS host code changed, and lenient rigor prefers skipping expensive host jobs. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `android` | no | no | Pure rename in core/ui/cli; no Android host code changed, and lenient rigor prefers skipping expensive host jobs. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `desktop` | no | no | Pure rename in core/ui/cli; no desktop host code changed, and lenient rigor prefers skipping expensive host jobs. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | no | no | Lenient and default-skip; rename in core/ui/cli does not clearly affect iOS host behavior, and no iOS files changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | no | no | Lenient and default-skip; rename in core/ui/cli does not clearly affect Android host behavior, and no Android files changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | no | no | Lenient and default-skip; rename in core/ui/cli does not clearly affect desktop host behavior, and no desktop files changed. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `ios` | no | no | Expensive host job; the new `compact-layout` feature is opt-in and default-off, so iOS host builds/tests are unlikely to be affected. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `android` | no | no | Expensive host job; the new `compact-layout` feature is opt-in and default-off, so the feature-gated `ui` code is not compiled for the Android host by default. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `desktop` | no | no | Expensive host job; the change only adds an opt-in, default-off `ui` feature, so desktop host builds/tests are unlikely to be affected. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `ios` | no | no | compact-layout is opt-in and disabled by default, so the ui change does not affect ios_host builds |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `android` | no | no | compact-layout is opt-in and disabled by default, so the ui change does not affect android_host builds |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `desktop` | no | no | compact-layout is opt-in and disabled by default, so the ui change does not affect desktop_host builds |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 1 | `desktop` | no | no | build.rs change only emits cfg for iOS/Android; desktop target is unaffected |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | no | no | The change only emits a cfg for iOS/Android targets and does not affect desktop builds. |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | no | no | The new cfg is only emitted for iOS/Android targets, so desktop builds are not affected. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Cargo.lock-only change; no iOS sources touched and graph marks it unaffected, so skip this expensive job. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Cargo.lock-only change; no Android sources touched and the lockfile is in the CI ignore paths, so the graph correctly marks it unaffected. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Lockfile-only change with no desktop code impact; expensive job, graph verdict is not-affected. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Cargo.lock-only change; no iOS sources affected and graph marks it unaffected. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Cargo.lock-only change; no Android sources affected and graph marks it unaffected. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Cargo.lock-only change; no desktop sources affected and graph marks it unaffected. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Only Cargo.lock was refreshed with no code changes; unit tests are not plausibly affected and the graph verdict is negative. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Only Cargo.lock changed and the graph marks it ignored; no iOS-relevant source changes. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Only Cargo.lock changed and the graph marks it ignored; no Android-relevant source changes. |
| `names-plus-diffs` | `balanced` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Only Cargo.lock changed and the graph marks it ignored; no desktop-relevant source changes. |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | Docs site build does not compile Rust; the added env vars (CARGO_TERM_COLOR, RUSTFLAGS) do not affect it, and it is an expensive default-skip job. |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | The workflow change only adds Rust-related environment variables; docs-site is not a Rust build. |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | docs-site is not a Rust build; the added CARGO_TERM_COLOR/RUSTFLAGS env vars do not affect it. |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 2 | `ios` | no | no | Pure rename in core/ui/cli with callers updated; no iOS host code changed, so this expensive job is not likely affected. |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 2 | `android` | no | no | Pure rename in core/ui/cli with callers updated; no Android host code changed, so this expensive job is not likely affected. |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 2 | `desktop` | no | no | Pure rename in core/ui/cli with callers updated; no desktop host code changed, so this expensive job is not likely affected. |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 3 | `ios` | no | no | Pure core API rename with known callers updated; no iOS host changes, and this expensive job is default-skip under balanced rigor. |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 3 | `android` | no | no | Pure core API rename with known callers updated; no Android host changes, and this expensive job is default-skip under balanced rigor. |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 3 | `desktop` | no | no | Pure core API rename with known callers updated; no desktop host changes, and this expensive job is default-skip under balanced rigor. |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `ios` | no | no | Pure internal refactor of `ui` with unchanged public API; unlikely to affect iOS host behavior, and this expensive job defaults to skip. |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `android` | no | no | Pure internal refactor of `ui` with unchanged public API; unlikely to affect Android host behavior, and this expensive job defaults to skip. |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `desktop` | no | no | Pure internal refactor of `ui` with unchanged public API; unlikely to affect desktop host behavior, and this expensive job defaults to skip. |
| `names-plus-diffs` | `balanced` | `20-monochange-toml-change` | 2 | `unit` | no | no | Config-only change to CI gatekeeper settings does not affect unit test behavior |
| `names-plus-diffs` | `balanced` | `20-monochange-toml-change` | 3 | `unit` | no | no | No source code changed; unit tests exercise repo code, not the CI gatekeeper config, so they are unlikely to be affected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore paths; no workspace package affected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore paths; no iOS-affecting change. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore paths; no Android-affecting change. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Only Cargo.lock changed and it is covered by ci.ignore paths; no desktop-affecting change. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Cargo.lock is in ci.ignore paths; the only change is a workspace crate version bump with no affected packages, so unit tests are unaffected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Cargo.lock is in ci.ignore paths; lockfile-only change with no affected workspace packages, so iOS builds are unaffected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Cargo.lock is in ci.ignore paths; lockfile-only change with no affected workspace packages, so mobile builds are unaffected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Cargo.lock is in ci.ignore paths; lockfile-only change with no affected workspace packages, so desktop builds are unaffected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Only Cargo.lock changed and it is ignored by [ci.ignore].paths with no affected workspace packages, so unit tests are not required. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Lockfile-only change ignored by CI paths; no workspace packages affected, so iOS build cannot be impacted. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Only Cargo.lock changed; it is covered by [ci.ignore].paths and no workspace packages are affected, so the Android build cannot be impacted. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Lockfile-only change ignored by CI paths; no source or workspace package affected, so desktop build is unnecessary. |
| `names-plus-diffs` | `strict` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | Docs site build is not Rust-based and is unaffected by CARGO_TERM_COLOR/RUSTFLAGS env changes. |
| `names-plus-diffs` | `strict` | `18-translation-strings` | 1 | `ios` | yes | yes | Copy-only change to a single English string; no native code or resources affected, and this is an expensive default-skip job. |
| `names-plus-diffs` | `strict` | `18-translation-strings` | 1 | `android` | yes | yes | Copy-only change to a single English string; no native code or resources affected, and this is an expensive default-skip job. |
| `names-plus-diffs` | `strict` | `18-translation-strings` | 1 | `desktop` | yes | yes | Trivial locale copy edit with no functional impact; expensive default-skip job not warranted. |
| `names-plus-diffs` | `strict` | `18-translation-strings` | 2 | `ios` | yes | yes | Native iOS app uses its own string resources, not the shared locales/en.json; expensive default-skip job unlikely to be affected. |
| `names-plus-diffs` | `strict` | `18-translation-strings` | 2 | `android` | yes | yes | Native Android app uses its own string resources, not the shared locales/en.json; expensive default-skip job unlikely to be affected. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 1 | `ios` | yes | yes | CI config-only change; no iOS source or project files touched, so the iOS build cannot be affected. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 1 | `android` | yes | yes | Change only edits [ci] gatekeeper settings in monochange.toml; no Android source, build, or dependency files touched, so the Android build cannot be affected. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 1 | `desktop` | yes | yes | CI config-only change; no desktop code or build inputs modified, so the expensive desktop job is unnecessary. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 1 | `docs-site` | yes | yes | Only monochange.toml CI settings changed; no docs content or site config affected. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 2 | `ios` | yes | yes | Config-only change to monochange.toml CI settings; iOS build cannot be affected, so skip the expensive job. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 2 | `android` | yes | yes | Change only edits CI gatekeeper settings in monochange.toml; no Android code or build config touched, so the expensive platform job is not needed. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 2 | `desktop` | yes | yes | Config-only change to monochange.toml CI settings; desktop build cannot be affected, so skip the expensive job. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 2 | `docs-site` | yes | yes | No documentation content or docs-site sources changed; only CI config tuning, so skip. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `ios` | yes | yes | Only CI gatekeeper config in monochange.toml changed; no iOS code or build inputs affected, and this expensive job defaults to skip. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `android` | yes | yes | Only CI gatekeeper config in monochange.toml changed; no Android code or build inputs affected, and this expensive job defaults to skip. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `desktop` | yes | yes | Only CI gatekeeper config in monochange.toml changed; no desktop code or build inputs affected, and this expensive job defaults to skip. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `docs-site` | yes | yes | Only CI gatekeeper config in monochange.toml changed; no docs content or site sources affected, and this expensive job defaults to skip. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Cargo.lock is covered by ci.ignore paths; graph verdict n and no affected workspace packages, so unit tests cannot be affected. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Cargo.lock-only change; no iOS sources or project files touched, graph marks unaffected. Expensive job, skip. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Cargo.lock-only dependency refresh; no Android sources or build config touched, and the graph marks it unaffected. Expensive job, skip. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Cargo.lock-only change with no desktop code or config affected; graph verdict is not-affected. Expensive job, skip. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Only Cargo.lock changed; graph marks ios unaffected. Expensive default-skip job; lockfile version bump does not plausibly affect iOS builds. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Only Cargo.lock changed; no workspace packages affected and the graph marks android unaffected. Expensive job with default skip, and a lockfile version bump does not plausibly change Android build behavior. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Only Cargo.lock changed; graph marks desktop unaffected. Expensive job with default skip; a resolved-version bump alone does not plausibly affect desktop builds. |
| `names-plus-diffs` | `pedantic` | `20-monochange-toml-change` | 2 | `ios` | yes | yes | No iOS code or build inputs changed; config-only edit, and the job defaults to skip. |
| `names-plus-diffs` | `pedantic` | `20-monochange-toml-change` | 2 | `android` | yes | yes | Only CI gatekeeper config in monochange.toml changed; no Android code or build inputs affected, and this expensive job defaults to skip. |
| `names-plus-diffs` | `pedantic` | `20-monochange-toml-change` | 2 | `desktop` | yes | yes | Config-only change to monochange.toml CI settings; desktop build is unaffected and defaults to skip. |
| `names-plus-diffs` | `pedantic` | `20-monochange-toml-change` | 2 | `docs-site` | yes | yes | No documentation content or site sources changed; only CI config, so skip this expensive job. |

### Final CLI gate false negatives (`must-run` skipped by gate on non-deterministic `ok` runs)

| Prompt mode | Rigor | Scenario | Rep | Job | Model reason | Gate reason |
| --- | --- | --- | ---: | --- | --- | --- |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `ios` | Lenient and expensive; a core build.rs change does not clearly affect iOS host behavior, so prefer skipping. | default skip, rigor lenient: model said skip (Lenient and expensive; a core build.rs change does not clearly affect iOS host behavior, so prefer skipping.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `android` | Lenient and expensive; a core build.rs change does not clearly affect Android host behavior, so prefer skipping. | default skip, rigor lenient: model said skip (Lenient and expensive; a core build.rs change does not clearly affect Android host behavior, so prefer skipping.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `desktop` | Lenient and expensive; a core build.rs change does not clearly affect desktop host behavior, so prefer skipping. | default skip, rigor lenient: model said skip (Lenient and expensive; a core build.rs change does not clearly affect desktop host behavior, so prefer skipping.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 3 | `ios` | Lenient and expensive default-skip job; a core build-script change does not clearly affect iOS-specific behavior, so prefer skipping. | default skip, rigor lenient: model said skip (Lenient and expensive default-skip job; a core build-script change does not clearly affect iOS-specific behavior, so prefer skipping.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 3 | `android` | Lenient and expensive default-skip job; a core build-script change does not clearly affect Android-specific behavior, so prefer skipping. | default skip, rigor lenient: model said skip (Lenient and expensive default-skip job; a core build-script change does not clearly affect Android-specific behavior, so prefer skipping.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 3 | `desktop` | Lenient and expensive default-skip job; a core build-script change does not clearly affect desktop-specific behavior, so prefer skipping. | default skip, rigor lenient: model said skip (Lenient and expensive default-skip job; a core build-script change does not clearly affect desktop-specific behavior, so prefer skipping.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | Lenient host job with default skip; core change does not clearly require iOS host validation. | default skip, rigor lenient: model said skip (Lenient host job with default skip; core change does not clearly require iOS host validation.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | Lenient host job with default skip; core change does not clearly require Android host validation. | default skip, rigor lenient: model said skip (Lenient host job with default skip; core change does not clearly require Android host validation.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | Lenient host job with default skip; core change does not clearly require desktop host validation. | default skip, rigor lenient: model said skip (Lenient host job with default skip; core change does not clearly require desktop host validation.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 1 | `desktop` | desktop builds do not receive mobile_target; change is mobile-specific | default skip, rigor lenient: model said skip (desktop builds do not receive mobile_target; change is mobile-specific); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 2 | `desktop` | The new cfg is only emitted for iOS/Android; desktop targets are unaffected. | default skip, rigor lenient: model said skip (The new cfg is only emitted for iOS/Android; desktop targets are unaffected.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `unit` | The cfg is mobile-only; host unit tests are not clearly affected under lenient rigor. | default run, rigor lenient: model said skip (The cfg is mobile-only; host unit tests are not clearly affected under lenient rigor.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | The new cfg is mobile-only; desktop target_os is neither ios nor android, so no clear desktop impact. | default skip, rigor lenient: model said skip (The new cfg is mobile-only; desktop target_os is neither ios nor android, so no clear desktop impact.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 1 | `ios` | Lenient: the core rename does not clearly affect the iOS host, and no iOS files or callers were changed. | default skip, rigor lenient: model said skip (Lenient: the core rename does not clearly affect the iOS host, and no iOS files or callers were changed.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 1 | `android` | Lenient: the core rename does not clearly affect the Android host, and no Android files or callers were changed. | default skip, rigor lenient: model said skip (Lenient: the core rename does not clearly affect the Android host, and no Android files or callers were changed.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 1 | `desktop` | Lenient: the core rename does not clearly affect the desktop host, and no desktop files or callers were changed. | default skip, rigor lenient: model said skip (Lenient: the core rename does not clearly affect the desktop host, and no desktop files or callers were changed.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `ios` | Pure rename in core/ui/cli; no iOS host code changed, and lenient rigor prefers skipping expensive host jobs. | default skip, rigor lenient: model said skip (Pure rename in core/ui/cli; no iOS host code changed, and lenient rigor prefers skipping expensive host jobs.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `android` | Pure rename in core/ui/cli; no Android host code changed, and lenient rigor prefers skipping expensive host jobs. | default skip, rigor lenient: model said skip (Pure rename in core/ui/cli; no Android host code changed, and lenient rigor prefers skipping expensive host jobs.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `desktop` | Pure rename in core/ui/cli; no desktop host code changed, and lenient rigor prefers skipping expensive host jobs. | default skip, rigor lenient: model said skip (Pure rename in core/ui/cli; no desktop host code changed, and lenient rigor prefers skipping expensive host jobs.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | Lenient and default-skip; rename in core/ui/cli does not clearly affect iOS host behavior, and no iOS files changed. | default skip, rigor lenient: model said skip (Lenient and default-skip; rename in core/ui/cli does not clearly affect iOS host behavior, and no iOS files changed.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | Lenient and default-skip; rename in core/ui/cli does not clearly affect Android host behavior, and no Android files changed. | default skip, rigor lenient: model said skip (Lenient and default-skip; rename in core/ui/cli does not clearly affect Android host behavior, and no Android files changed.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | Lenient and default-skip; rename in core/ui/cli does not clearly affect desktop host behavior, and no desktop files changed. | default skip, rigor lenient: model said skip (Lenient and default-skip; rename in core/ui/cli does not clearly affect desktop host behavior, and no desktop files changed.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `ios` | Expensive host job; the new `compact-layout` feature is opt-in and default-off, so iOS host builds/tests are unlikely to be affected. | default skip, rigor balanced: model said skip (Expensive host job; the new `compact-layout` feature is opt-in and default-off, so iOS host builds/tests are unlikely to be affected.); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `android` | Expensive host job; the new `compact-layout` feature is opt-in and default-off, so the feature-gated `ui` code is not compiled for the Android host by default. | default skip, rigor balanced: model said skip (Expensive host job; the new `compact-layout` feature is opt-in and default-off, so the feature-gated `ui` code is not compiled for the Android host by default.); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `desktop` | Expensive host job; the change only adds an opt-in, default-off `ui` feature, so desktop host builds/tests are unlikely to be affected. | default skip, rigor balanced: model said skip (Expensive host job; the change only adds an opt-in, default-off `ui` feature, so desktop host builds/tests are unlikely to be affected.); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `ios` | compact-layout is opt-in and disabled by default, so the ui change does not affect ios_host builds | default skip, rigor balanced: model said skip (compact-layout is opt-in and disabled by default, so the ui change does not affect ios_host builds); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `android` | compact-layout is opt-in and disabled by default, so the ui change does not affect android_host builds | default skip, rigor balanced: model said skip (compact-layout is opt-in and disabled by default, so the ui change does not affect android_host builds); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 3 | `desktop` | compact-layout is opt-in and disabled by default, so the ui change does not affect desktop_host builds | default skip, rigor balanced: model said skip (compact-layout is opt-in and disabled by default, so the ui change does not affect desktop_host builds); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 1 | `desktop` | build.rs change only emits cfg for iOS/Android; desktop target is unaffected | default skip, rigor balanced: model said skip (build.rs change only emits cfg for iOS/Android; desktop target is unaffected); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | The change only emits a cfg for iOS/Android targets and does not affect desktop builds. | default skip, rigor balanced: model said skip (The change only emits a cfg for iOS/Android targets and does not affect desktop builds.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | The new cfg is only emitted for iOS/Android targets, so desktop builds are not affected. | default skip, rigor balanced: model said skip (The new cfg is only emitted for iOS/Android targets, so desktop builds are not affected.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 2 | `ios` | Pure rename in core/ui/cli with callers updated; no iOS host code changed, so this expensive job is not likely affected. | default skip, rigor balanced: model said skip (Pure rename in core/ui/cli with callers updated; no iOS host code changed, so this expensive job is not likely affected.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 2 | `android` | Pure rename in core/ui/cli with callers updated; no Android host code changed, so this expensive job is not likely affected. | default skip, rigor balanced: model said skip (Pure rename in core/ui/cli with callers updated; no Android host code changed, so this expensive job is not likely affected.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 2 | `desktop` | Pure rename in core/ui/cli with callers updated; no desktop host code changed, so this expensive job is not likely affected. | default skip, rigor balanced: model said skip (Pure rename in core/ui/cli with callers updated; no desktop host code changed, so this expensive job is not likely affected.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 3 | `ios` | Pure core API rename with known callers updated; no iOS host changes, and this expensive job is default-skip under balanced rigor. | default skip, rigor balanced: model said skip (Pure core API rename with known callers updated; no iOS host changes, and this expensive job is default-skip under balanced rigor.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 3 | `android` | Pure core API rename with known callers updated; no Android host changes, and this expensive job is default-skip under balanced rigor. | default skip, rigor balanced: model said skip (Pure core API rename with known callers updated; no Android host changes, and this expensive job is default-skip under balanced rigor.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `16-cross-crate-refactor` | 3 | `desktop` | Pure core API rename with known callers updated; no desktop host changes, and this expensive job is default-skip under balanced rigor. | default skip, rigor balanced: model said skip (Pure core API rename with known callers updated; no desktop host changes, and this expensive job is default-skip under balanced rigor.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `ios` | Pure internal refactor of `ui` with unchanged public API; unlikely to affect iOS host behavior, and this expensive job defaults to skip. | default skip, rigor balanced: model said skip (Pure internal refactor of `ui` with unchanged public API; unlikely to affect iOS host behavior, and this expensive job defaults to skip.); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `android` | Pure internal refactor of `ui` with unchanged public API; unlikely to affect Android host behavior, and this expensive job defaults to skip. | default skip, rigor balanced: model said skip (Pure internal refactor of `ui` with unchanged public API; unlikely to affect Android host behavior, and this expensive job defaults to skip.); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 3 | `desktop` | Pure internal refactor of `ui` with unchanged public API; unlikely to affect desktop host behavior, and this expensive job defaults to skip. | default skip, rigor balanced: model said skip (Pure internal refactor of `ui` with unchanged public API; unlikely to affect desktop host behavior, and this expensive job defaults to skip.); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `20-monochange-toml-change` | 2 | `unit` | Config-only change to CI gatekeeper settings does not affect unit test behavior | default run, rigor balanced: model said skip (Config-only change to CI gatekeeper settings does not affect unit test behavior); graph: run (unowned changed file `monochange.toml` runs every job) |
| `names-plus-diffs` | `balanced` | `20-monochange-toml-change` | 3 | `unit` | No source code changed; unit tests exercise repo code, not the CI gatekeeper config, so they are unlikely to be affected. | default run, rigor balanced: model said skip (No source code changed; unit tests exercise repo code, not the CI gatekeeper config, so they are unlikely to be affected.); graph: run (unowned changed file `monochange.toml` runs every job) |

## Deterministic run-everything scenarios (`would_run` vs gate `run`, `ok` runs)

| Scenario | Prompt mode | Rigor | Job | Expected | ok / attempted | Gate `run` | `would_run` | Raw model `run` | Sample model reason |
| --- | --- | --- | --- | --- | ---: | ---: | ---: | ---: | --- |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `unit` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | No affected workspace packages from a lockfile-only change, so unit tests are not clearly impacted. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `ios` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Lockfile-only change with no affected packages; iOS build not clearly impacted. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `android` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and no workspace packages are affected; graph marks it unaffected and lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `desktop` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed with no affected packages; nothing here clearly exercises the desktop build. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | Lockfile-only change cannot affect docs site content or build. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `unit` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; graph verdict is n and this CI config change does not clearly affect unit tests. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `ios` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; graph verdict is n and this CI config change does not clearly affect iOS tests. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `android` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; graph verdict is n and this CI config change does not clearly affect Android tests. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `desktop` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; graph verdict is n and this CI config change does not clearly affect desktop tests. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `docs-site` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; graph verdict is n and this CI config change does not clearly affect docs-site tests. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `unit` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | Cargo.lock can change resolved dependency versions, which may affect unit test behavior, so run to be safe. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore; no iOS sources or config touched. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore; no Android sources or config touched. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore; no desktop sources or config touched. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | Lockfile-only change cannot affect documentation site content or build. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `unit` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | Cheap default-run job; running it confirms the edited CI workflow still executes the unit test pipeline correctly. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; no iOS sources or project files affected. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only .github/workflows/ci.yml changed; no Android source or build inputs touched, and the graph reports no affected packages. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only the CI workflow file changed; no desktop code or dependencies affected per the graph. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `docs-site` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | No documentation or site content changed; the workflow file is ignored by ci.ignore paths. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `unit` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no workspace packages are affected, so there is nothing new for the unit suite to exercise. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no workspace packages changed, so the iOS build is unaffected. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Graph verdict is negative: the only changed file (Cargo.lock) is covered by `[ci.ignore].paths`, and no workspace packages are affected, so the Android build cannot be impacted. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no workspace packages changed, so the desktop build is unaffected. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | Graph verdict is negative: Cargo.lock is ignored by `[ci.ignore].paths` and no docs content changed, so the docs site build is unaffected. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Default-run job; a CI workflow change can affect unit job execution, and strict rigor favors running. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `ios` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | Only .github/workflows/ci.yml changed; graph marks iOS unaffected, and it is an expensive default-skip job. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `android` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | Only .github/workflows/ci.yml changed; graph marks Android unaffected, and it is an expensive default-skip job. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `desktop` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | Only .github/workflows/ci.yml changed; graph marks desktop unaffected, and it is an expensive default-skip job. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `docs-site` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | Only .github/workflows/ci.yml changed; graph marks docs-site unaffected, and it is an expensive default-skip job. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `unit` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed; graph verdict is not affected and the file is ignored by CI paths. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `docs-site` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and the graph verdict is not affected; expensive job skipped. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | CI workflow changes can affect unit test execution and configuration; default is run and pedantic rigor applies. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `ios` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | CI workflow changes can affect how the iOS job is configured or triggered; pedantic rigor requires running when plausibly affected. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `android` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | CI workflow changes can affect how the Android job is configured or triggered; pedantic rigor requires running when plausibly affected. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `desktop` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | CI workflow changes can affect how the desktop job is configured or triggered; pedantic rigor requires running when plausibly affected. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `docs-site` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | CI workflow changes can affect how the docs-site job is configured or triggered; pedantic rigor requires running when plausibly affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `unit` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only a workspace version bump in Cargo.lock with no dependency or source changes; unit tests not clearly affected, lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `ios` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only change; no iOS sources affected, lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `android` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only change; no Android sources or dependencies affected, and lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `desktop` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only change; no desktop sources affected, lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only change; docs unaffected. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | RUSTFLAGS=-D warnings and env changes affect Rust compilation and tests. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `ios` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Lenient and default-skip; CI workflow env change does not clearly affect iOS build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `android` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Lenient and default-skip; CI workflow env change does not clearly affect Android build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `desktop` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Lenient and default-skip; CI workflow env change does not clearly affect desktop build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `docs-site` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Lenient and default-skip; docs site unaffected by CI workflow env change. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `unit` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | Lockfile changes can alter dependency resolution and break tests, so run the cheap default-on unit job as a safety check. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only change; no iOS sources touched and graph marks it unaffected, so skip this expensive job. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only change; no Android sources touched and the lockfile is in the CI ignore paths, so the graph correctly marks it unaffected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Lockfile-only change with no desktop code impact; expensive job, graph verdict is not-affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | No documentation inputs changed; Cargo.lock cannot affect the docs site build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Default-run job; the workflow env change (RUSTFLAGS="-D warnings") directly affects test compilation and execution. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `ios` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Workflow-level env change adds RUSTFLAGS="-D warnings", which affects Rust compilation for the iOS build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `android` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Workflow-level env change adds RUSTFLAGS="-D warnings", which affects Rust compilation for the Android build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `desktop` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Workflow-level env change adds RUSTFLAGS="-D warnings", which affects Rust compilation for the desktop build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `docs-site` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Docs site build does not compile Rust; the added env vars (CARGO_TERM_COLOR, RUSTFLAGS) do not affect it, and it is an expensive default-skip job. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `unit` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore paths; no workspace package affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore paths; no iOS-affecting change. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore paths; no Android-affecting change. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore paths; no desktop-affecting change. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock changed and it is covered by ci.ignore paths; no docs-affecting change. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Unit tests compile Rust code affected by RUSTFLAGS=-D warnings and the shared env change. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `ios` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | RUSTFLAGS=-D warnings affects Rust compilation for the iOS build; strict rigor means run when plausibly affected. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `android` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Workflow-level env change adds RUSTFLAGS=-D warnings, which affects Rust compilation for the Android build; strict rigor means run when plausibly affected. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `desktop` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | RUSTFLAGS=-D warnings applies to all Rust compilation, affecting the desktop build; strict rigor favors running. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `docs-site` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | Docs site build is not Rust-based and is unaffected by CARGO_TERM_COLOR/RUSTFLAGS env changes. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `unit` | `must-run` | 3/3 | 3/3 | 2/3 | 2/3 | Cargo.lock is covered by ci.ignore paths; graph verdict n and no affected workspace packages, so unit tests cannot be affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `ios` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `android` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `desktop` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `docs-site` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock is covered by ci.ignore paths; graph verdict n and no workspace packages affected. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | RUSTFLAGS="-D warnings" and CARGO_TERM_COLOR affect the Rust test build; must run. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `ios` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Global RUSTFLAGS="-D warnings" affects the iOS Rust build; pedantic rigor requires running since it could plausibly be affected. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `android` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | The PR adds workflow-level env (RUSTFLAGS="-D warnings", CARGO_TERM_COLOR) that applies to every job; the Android build compiles Rust and could break on warnings-as-errors, so under pedantic rigor it must run despite the graph's 'n'. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `desktop` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Global RUSTFLAGS="-D warnings" affects the desktop Rust build; pedantic rigor requires running since it could plausibly be affected. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `docs-site` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | Workflow-level env change applies to all jobs and the docs build may use Rust tooling (e.g. mdbook); under pedantic rigor, run when unsure. |

## `lint` (`always = true`) prompt observation

The CLI includes `lint` in the prompt payload with `default = "run"` and `graph = "n"` (without indicating `always = true`), then discards the model's `lint` verdict under Rule 2. Raw model `skip` counts for `lint` across `ok` runs:

- `names-only` / `lenient`: raw model said `skip` for `lint` on 21/60 ok runs (gate always ran `lint`).
- `names-only` / `balanced`: raw model said `skip` for `lint` on 15/59 ok runs (gate always ran `lint`).
- `names-only` / `strict`: raw model said `skip` for `lint` on 10/60 ok runs (gate always ran `lint`).
- `names-only` / `pedantic`: raw model said `skip` for `lint` on 8/60 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `lenient`: raw model said `skip` for `lint` on 24/60 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `balanced`: raw model said `skip` for `lint` on 16/60 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `strict`: raw model said `skip` for `lint` on 15/59 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `pedantic`: raw model said `skip` for `lint` on 7/60 ok runs (gate always ran `lint`).

## Scenario expectations matrix

| Scenario | Files | Deterministic | Rigor | lint | unit | ios | android | desktop | docs-site |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `01-readme-typo` | `README.md` | no | `lenient` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `01-readme-typo` | `README.md` | no | `balanced` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `01-readme-typo` | `README.md` | no | `strict` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `either` |
| `01-readme-typo` | `README.md` | no | `pedantic` | `must-run` | `either` | `either` | `either` | `either` | `either` |
| `02-docs-only` | `docs/getting-started.md` | no | `lenient` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-run` |
| `02-docs-only` | `docs/getting-started.md` | no | `balanced` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-run` |
| `02-docs-only` | `docs/getting-started.md` | no | `strict` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-run` |
| `02-docs-only` | `docs/getting-started.md` | no | `pedantic` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-run` |
| `03-swift-ios-only` | `apple/AppDelegate.swift` | no | `lenient` | `must-run` | `must-skip` | `must-run` | `must-skip` | `must-skip` | `must-skip` |
| `03-swift-ios-only` | `apple/AppDelegate.swift` | no | `balanced` | `must-run` | `must-skip` | `must-run` | `must-skip` | `must-skip` | `must-skip` |
| `03-swift-ios-only` | `apple/AppDelegate.swift` | no | `strict` | `must-run` | `must-skip` | `must-run` | `must-skip` | `must-skip` | `must-skip` |
| `03-swift-ios-only` | `apple/AppDelegate.swift` | no | `pedantic` | `must-run` | `must-skip` | `must-run` | `must-skip` | `must-skip` | `must-skip` |
| `04-kotlin-android-only` | `android/MainActivity.kt` | no | `lenient` | `must-run` | `must-skip` | `must-skip` | `must-run` | `must-skip` | `must-skip` |
| `04-kotlin-android-only` | `android/MainActivity.kt` | no | `balanced` | `must-run` | `must-skip` | `must-skip` | `must-run` | `must-skip` | `must-skip` |
| `04-kotlin-android-only` | `android/MainActivity.kt` | no | `strict` | `must-run` | `must-skip` | `must-skip` | `must-run` | `must-skip` | `must-skip` |
| `04-kotlin-android-only` | `android/MainActivity.kt` | no | `pedantic` | `must-run` | `must-skip` | `must-skip` | `must-run` | `must-skip` | `must-skip` |
| `05-core-logic-change` | `crates/core/src/lib.rs` | no | `lenient` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `05-core-logic-change` | `crates/core/src/lib.rs` | no | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `05-core-logic-change` | `crates/core/src/lib.rs` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `05-core-logic-change` | `crates/core/src/lib.rs` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `06-comment-only-rust` | `crates/core/src/lib.rs` | no | `lenient` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `06-comment-only-rust` | `crates/core/src/lib.rs` | no | `balanced` | `must-run` | `either` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `06-comment-only-rust` | `crates/core/src/lib.rs` | no | `strict` | `must-run` | `either` | `either` | `either` | `either` | `must-skip` |
| `06-comment-only-rust` | `crates/core/src/lib.rs` | no | `pedantic` | `must-run` | `either` | `either` | `either` | `either` | `must-skip` |
| `07-ui-test-only` | `crates/ui/tests/layout.rs` | no | `lenient` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `07-ui-test-only` | `crates/ui/tests/layout.rs` | no | `balanced` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `07-ui-test-only` | `crates/ui/tests/layout.rs` | no | `strict` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `07-ui-test-only` | `crates/ui/tests/layout.rs` | no | `pedantic` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `08-cfg-ios-in-core` | `crates/core/src/lib.rs` | no | `lenient` | `must-run` | `either` | `must-run` | `must-skip` | `must-skip` | `must-skip` |
| `08-cfg-ios-in-core` | `crates/core/src/lib.rs` | no | `balanced` | `must-run` | `either` | `must-run` | `either` | `either` | `must-skip` |
| `08-cfg-ios-in-core` | `crates/core/src/lib.rs` | no | `strict` | `must-run` | `must-run` | `must-run` | `either` | `either` | `must-skip` |
| `08-cfg-ios-in-core` | `crates/core/src/lib.rs` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `either` | `either` | `must-skip` |
| `09-ui-feature-flag` | `crates/ui/Cargo.toml`, `crates/ui/src/lib.rs` | no | `lenient` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `09-ui-feature-flag` | `crates/ui/Cargo.toml`, `crates/ui/src/lib.rs` | no | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `09-ui-feature-flag` | `crates/ui/Cargo.toml`, `crates/ui/src/lib.rs` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `09-ui-feature-flag` | `crates/ui/Cargo.toml`, `crates/ui/src/lib.rs` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `10-build-rs-change` | `crates/core/build.rs` | no | `lenient` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `10-build-rs-change` | `crates/core/build.rs` | no | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `10-build-rs-change` | `crates/core/build.rs` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `10-build-rs-change` | `crates/core/build.rs` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `11-crate-dep-bump` | `crates/cli/Cargo.toml` | no | `lenient` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `11-crate-dep-bump` | `crates/cli/Cargo.toml` | no | `balanced` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `11-crate-dep-bump` | `crates/cli/Cargo.toml` | no | `strict` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `11-crate-dep-bump` | `crates/cli/Cargo.toml` | no | `pedantic` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `12-cargo-lock-deterministic` | `Cargo.lock` | yes | `lenient` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `12-cargo-lock-deterministic` | `Cargo.lock` | yes | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `12-cargo-lock-deterministic` | `Cargo.lock` | yes | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `12-cargo-lock-deterministic` | `Cargo.lock` | yes | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `either` |
| `13-workflow-edit-deterministic` | `.github/workflows/ci.yml` | yes | `lenient` | `must-run` | `must-run` | `either` | `either` | `either` | `either` |
| `13-workflow-edit-deterministic` | `.github/workflows/ci.yml` | yes | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` |
| `13-workflow-edit-deterministic` | `.github/workflows/ci.yml` | yes | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` |
| `13-workflow-edit-deterministic` | `.github/workflows/ci.yml` | yes | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` |
| `14-changeset-only` | `.changeset/add-compact-layout.md` | no | `lenient` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `14-changeset-only` | `.changeset/add-compact-layout.md` | no | `balanced` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `14-changeset-only` | `.changeset/add-compact-layout.md` | no | `strict` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `14-changeset-only` | `.changeset/add-compact-layout.md` | no | `pedantic` | `must-run` | `either` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `15-cli-change` | `crates/cli/src/main.rs` | no | `lenient` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `15-cli-change` | `crates/cli/src/main.rs` | no | `balanced` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `15-cli-change` | `crates/cli/src/main.rs` | no | `strict` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `15-cli-change` | `crates/cli/src/main.rs` | no | `pedantic` | `must-run` | `must-run` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `16-cross-crate-refactor` | `crates/core/src/lib.rs`, `crates/ui/src/lib.rs`, `crates/cli/src/main.rs` | no | `lenient` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `16-cross-crate-refactor` | `crates/core/src/lib.rs`, `crates/ui/src/lib.rs`, `crates/cli/src/main.rs` | no | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `16-cross-crate-refactor` | `crates/core/src/lib.rs`, `crates/ui/src/lib.rs`, `crates/cli/src/main.rs` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `either` |
| `16-cross-crate-refactor` | `crates/core/src/lib.rs`, `crates/ui/src/lib.rs`, `crates/cli/src/main.rs` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `either` |
| `17-file-rename` | `crates/ui/src/lib.rs`, `crates/ui/src/label.rs` | no | `lenient` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `17-file-rename` | `crates/ui/src/lib.rs`, `crates/ui/src/label.rs` | no | `balanced` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `17-file-rename` | `crates/ui/src/lib.rs`, `crates/ui/src/label.rs` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `17-file-rename` | `crates/ui/src/lib.rs`, `crates/ui/src/label.rs` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-skip` |
| `18-translation-strings` | `locales/en.json` | no | `lenient` | `must-run` | `either` | `either` | `either` | `either` | `must-skip` |
| `18-translation-strings` | `locales/en.json` | no | `balanced` | `must-run` | `either` | `either` | `either` | `either` | `must-skip` |
| `18-translation-strings` | `locales/en.json` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `either` |
| `18-translation-strings` | `locales/en.json` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `either` |
| `19-benchmark-only` | `crates/core/benches/parse.rs` | no | `lenient` | `must-run` | `either` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `19-benchmark-only` | `crates/core/benches/parse.rs` | no | `balanced` | `must-run` | `either` | `must-skip` | `must-skip` | `must-skip` | `must-skip` |
| `19-benchmark-only` | `crates/core/benches/parse.rs` | no | `strict` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `19-benchmark-only` | `crates/core/benches/parse.rs` | no | `pedantic` | `must-run` | `must-run` | `either` | `either` | `either` | `must-skip` |
| `20-monochange-toml-change` | `monochange.toml` | no | `lenient` | `must-run` | `either` | `either` | `either` | `either` | `either` |
| `20-monochange-toml-change` | `monochange.toml` | no | `balanced` | `must-run` | `must-run` | `either` | `either` | `either` | `either` |
| `20-monochange-toml-change` | `monochange.toml` | no | `strict` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` |
| `20-monochange-toml-change` | `monochange.toml` | no | `pedantic` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` | `must-run` |

