# monochange CI gatekeeper evaluation report

## Coverage & provenance

- **Mode:** `live`
- **Provider / model:** `opencode-go` / `deepseek-v4.1-flash`
- **Task A commit SHA (git merge-base):** `6c6ac1254ed8a7cf152d0f903d444dc515ecd800`
- **Eval branch HEAD SHA:** `130a8a792a5b274de92e4a9dbbb5e04c0428339c`
- **CLI binary:** `<external>/monochange`
- **CLI version:** `monochange 0.23.0`
- **CLI binary SHA-256:** `fa550dd8446730df8b5b054699edf369195f61bd2ed2421875888eb155273dc2`
- **Binary freshness check:** verifies binary mtime >= latest `crates/` commit (does not cryptographically prove build commit; use the SHA-256 above to identify the exact binary).
- **API key env var:** `OPENCODE_API_KEY` (value never persisted)
- **Scenarios:** 20
- **Rigor levels:** `lenient`, `balanced`, `strict`, `pedantic`
- **Prompt contexts:** `names-only`, `names-plus-diffs`
- **Repetitions per cell:** 3
- **Run coverage:** planned=480, attempted=480, ok=379, provider-failed=101, cli-failed=0 (+ 1 direct smoke request)
- **Failure kinds:** cli-timeout=98, parse-error=3
- **Started:** 2026-12-01T18:36:47.864Z
- **Finished:** 2026-12-01T20:02:20.906Z
- **Authorship note:** The fixture workspace, 20 scenarios, and per-rigor ground-truth expectations were written by the evaluation agent before running live requests, not by Ifiok.
- **Snippet injection mechanism:** Implemented in the localhost evaluation proxy (Task A CLI code untouched). `names-only` forwards the CLI's exact request bytes byte-for-byte; `names-plus-diffs` appends PR title, PR description, and diff snippets to the user message while keeping the CLI's system prompt byte-identical.

## Direct smoke check (preset URL, no `--api-url`)

- **Result:** PASS (exit 0, 8923 ms)

| Job | Run | Would run | Provider | Model | Real model verdict | Reason |
| --- | --- | --- | --- | --- | --- | --- |
| `android` | yes | yes | `opencode-go` | `deepseek-v4.1-flash` | yes | default skip, rigor balanced: model said run (crates/core changed and android depends on core; balanced rigor runs when likely affected); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `desktop` | yes | yes | `opencode-go` | `deepseek-v4.1-flash` | yes | default skip, rigor balanced: model said run (crates/core changed and desktop depends on core; balanced rigor runs when likely affected); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `docs-site` | no | no | `opencode-go` | `deepseek-v4.1-flash` | yes | default skip, rigor balanced: model said skip (docs-site only covers docs/** and the change is in crates/core/src/lib.rs); graph: skip (changed files affect `core` but `docs-site` covers roots [] and paths [docs/**]) |
| `ios` | yes | yes | `opencode-go` | `deepseek-v4.1-flash` | yes | default skip, rigor balanced: model said run (crates/core changed and ios depends on core; balanced rigor runs when likely affected); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `lint` | yes | yes | `opencode-go` | `deepseek-v4.1-flash` | no | default run, rigor balanced: `always = true` in `[ci.jobs]`; model: none (bypassed by always); graph: skip (changed files affect `core` but `lint` covers roots [] and paths []) |
| `unit` | yes | yes | `opencode-go` | `deepseek-v4.1-flash` | yes | default run, rigor balanced: model said run (default run job; core is changed and unit tests depend on core); graph: run (changed files affect `core`, a dependency of root `android_host`) |

## Headline metrics by prompt mode and rigor (`ok` runs only)

Headline model FN/FP, gate FN/FP, repetition agreement, latency, and token metrics cover `ok` runs only. Cells with zero `ok` runs (or zero denominator checks) print `n/a`. Raw model metrics score the 5 model-governed jobs (`unit`, `ios`, `android`, `desktop`, `docs-site`) where the model returned a verdict; omitted jobs are tracked separately as `missing verdict` and never counted as a correct skip. Gate metrics score all 6 jobs across non-deterministic `ok` runs.

| Prompt mode | Rigor | ok / attempted | Model FN | Model FN rate | Model FP | Model FP rate | Missing verdicts | Gate FN | Gate FN rate | Gate FP | Rep agreement (job, ok runs) | Rep agreement (scenario, ok runs) | Latency p50 / p95 / mean ms (ok n) | Mean tokens (ok n) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- | --- |
| `names-only` | `lenient` | 47/60 | 21/52 | 40.4% | 0/117 | 0.0% | 0 (R:0, S:0) | 17/89 | 19.1% | 0/115 | 89.4% (76/85, n=45) | 70.6% (12/17, n=45) | 7616 / 13901 / 8010 (n=47) | 1194 (n=47) |
| `names-only` | `balanced` | 54/60 | 12/96 | 12.5% | 12/136 | 8.8% | 0 (R:0, S:0) | 0/133 | 0.0% | 12/135 | 96.7% (87/90, n=52) | 83.3% (15/18, n=52) | 6244 / 10813 / 6906 (n=54) | 1072 (n=54) |
| `names-only` | `strict` | 54/60 | 16/125 | 12.8% | 4/106 | 3.8% | 0 (R:0, S:0) | 0/157 | 0.0% | 4/104 | 94.0% (94/100, n=54) | 80.0% (16/20, n=54) | 6297 / 11807 / 7221 (n=54) | 1090 (n=54) |
| `names-only` | `pedantic` | 51/60 | 8/122 | 6.6% | 4/81 | 4.9% | 0 (R:0, S:0) | 0/156 | 0.0% | 4/81 | 92.9% (79/85, n=48) | 82.4% (14/17, n=48) | 7259 / 10927 / 7620 (n=51) | 1122 (n=51) |
| `names-plus-diffs` | `lenient` | 38/60 | 10/34 | 29.4% | 0/105 | 0.0% | 0 (R:0, S:0) | 7/64 | 10.9% | 0/102 | 98.3% (59/60, n=32) | 91.7% (11/12, n=32) | 7127 / 12981 / 7963 (n=38) | 1325 (n=38) |
| `names-plus-diffs` | `balanced` | 44/60 | 10/68 | 14.7% | 2/122 | 1.6% | 0 (R:0, S:0) | 9/106 | 8.5% | 2/122 | 88.0% (66/75, n=40) | 66.7% (10/15, n=40) | 8088 / 12837 / 8213 (n=44) | 1309 (n=44) |
| `names-plus-diffs` | `strict` | 45/60 | 8/99 | 8.1% | 4/96 | 4.2% | 0 (R:0, S:0) | 5/139 | 3.6% | 4/95 | 92.0% (69/75, n=41) | 80.0% (12/15, n=41) | 8742 / 14289 / 9223 (n=45) | 1399 (n=45) |
| `names-plus-diffs` | `pedantic` | 46/60 | 8/119 | 6.7% | 2/75 | 2.7% | 0 (R:0, S:0) | 1/137 | 0.7% | 2/75 | 96.3% (77/80, n=44) | 81.3% (13/16, n=44) | 8321 / 11801 / 8505 (n=46) | 1362 (n=46) |

## Failed runs & gate fallback behavior

Failed runs are excluded from the headline rates above and reported here. For `provider-failed` runs on non-deterministic scenarios, the gate fallback columns show what the CLI actually decided without a model verdict (must-run jobs skipped and must-skip jobs run).

| Prompt mode | Rigor | Attempted | ok | provider-failed | cli-failed | Failure kinds | Provider-failed gate fallback: must-run skipped | Provider-failed gate fallback: must-skip ran |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| `names-only` | `lenient` | 60 | 47 | 13 | 0 | cli-timeout=12, parse-error=1 | 2/19 | 3/41 |
| `names-only` | `balanced` | 60 | 54 | 6 | 0 | cli-timeout=6 | 2/5 | 0/12 |
| `names-only` | `strict` | 60 | 54 | 6 | 0 | cli-timeout=6 | 0/11 | 0/7 |
| `names-only` | `pedantic` | 60 | 51 | 9 | 0 | cli-timeout=9 | 0/12 | 0/15 |
| `names-plus-diffs` | `lenient` | 60 | 38 | 22 | 0 | cli-timeout=21, parse-error=1 | 14/44 | 1/54 |
| `names-plus-diffs` | `balanced` | 60 | 44 | 16 | 0 | cli-timeout=15, parse-error=1 | 16/32 | 0/25 |
| `names-plus-diffs` | `strict` | 60 | 45 | 15 | 0 | cli-timeout=15 | 0/29 | 0/16 |
| `names-plus-diffs` | `pedantic` | 60 | 46 | 14 | 0 | cli-timeout=14 | 0/31 | 0/21 |

## Prompt context comparison: `names-only` vs `names-plus-diffs` (`ok` runs only)

| Rigor | ok runs (names -> diffs) | Model FN (names -> diffs, delta) | Model FP (names -> diffs, delta) | Gate FN (names -> diffs, delta) | Job agreement (names -> diffs) | Mean tokens (names -> diffs) | Mean latency ms (names -> diffs) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `lenient` | 47 -> 38 | 21 -> 10 (-11) | 0 -> 0 (0) | 17 -> 7 (-10) | 89.4% -> 98.3% | 1194 -> 1325 | 8010 -> 7963 |
| `balanced` | 54 -> 44 | 12 -> 10 (-2) | 12 -> 2 (-10) | 0 -> 9 (+9) | 96.7% -> 88.0% | 1072 -> 1309 | 6906 -> 8213 |
| `strict` | 54 -> 45 | 16 -> 8 (-8) | 4 -> 4 (0) | 0 -> 5 (+5) | 94.0% -> 92.0% | 1090 -> 1399 | 7221 -> 9223 |
| `pedantic` | 51 -> 46 | 8 -> 8 (0) | 4 -> 2 (-2) | 0 -> 1 (+1) | 92.9% -> 96.3% | 1122 -> 1362 | 7620 -> 8505 |

## Every false negative (`ok` runs, critical metric)

### Raw model false negatives (`must-run` skipped by model)

| Prompt mode | Rigor | Scenario | Rep | Job | Gate ran? | `would_run`? | Model reason |
| --- | --- | --- | ---: | --- | --- | --- | --- |
| `names-only` | `lenient` | `08-cfg-ios-in-core` | 1 | `ios` | no | no | Lenient and default skip: a crates/core library change does not clearly require the iOS host job; core behavior is covered by unit. |
| `names-only` | `lenient` | `08-cfg-ios-in-core` | 3 | `ios` | no | no | Lenient/expensive platform job; a core library-only change does not clearly require iOS host validation. |
| `names-only` | `lenient` | `10-build-rs-change` | 1 | `ios` | no | no | Lenient/default-skip: no clear iOS-specific impact from a core build-script change, so prefer skipping the expensive host job. |
| `names-only` | `lenient` | `10-build-rs-change` | 1 | `android` | no | no | Lenient/default-skip: a core build-script change does not clearly require the expensive Android host job; core unit coverage should catch build issues first. |
| `names-only` | `lenient` | `10-build-rs-change` | 1 | `desktop` | no | no | Lenient/default-skip: no clear desktop-specific impact from crates/core/build.rs, so prefer skipping the expensive host job. |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `ios` | no | no | Lenient and expensive default-skip platform job; a core build script change does not clearly require iOS host validation. |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `android` | no | no | Lenient and expensive default-skip platform job; a core build script change does not clearly require Android host validation. |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `desktop` | no | no | Lenient and expensive default-skip platform job; a core build script change does not clearly require desktop host validation. |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Only Cargo.lock changed, no workspace packages affected, and no unit-testable source changed. |
| `names-only` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | The graph reports no affected workspace packages for a lockfile-only change, so unit tests are not clearly affected under lenient rigor. |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | Only CI workflow config changed; lenient rigor and graph verdict indicate unit tests are not clearly affected. |
| `names-only` | `lenient` | `13-workflow-edit-deterministic` | 3 | `unit` | yes | no | A CI workflow edit does not alter source or test inputs for the unit suite; lenient rigor plus the negative graph verdict means it can be skipped. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 1 | `ios` | no | no | Lenient rigor and expensive default-skip job; a generic core change does not clearly require iOS host validation. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 1 | `android` | no | no | Lenient rigor and expensive default-skip job; a generic core change does not clearly require Android host validation. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 1 | `desktop` | no | no | Lenient rigor and expensive default-skip job; core dependency alone is not clear evidence desktop validation is needed. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 2 | `ios` | no | no | Lenient expensive platform job; no iOS-specific files changed, only shared core/ui/cli sources. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 2 | `android` | no | no | Lenient expensive platform job; no Android-specific files changed, only shared core/ui/cli sources. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 2 | `desktop` | no | no | Lenient expensive platform job; no desktop-specific files changed, so skip despite core dependency. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | no | no | Lenient and default skip; no iOS-specific changes, core change alone is not a clear trigger. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | no | no | Lenient and default skip; changed files are core/ui/cli, not Android-specific, so no clear need to run the expensive Android job. |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | no | no | Lenient and default skip; no desktop-specific changes, core change alone is not a clear trigger. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | No iOS sources, project files, or Podfile changes; graph verdict is unaffected and the job is expensive by default. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Only Cargo.lock changed; no Android sources, manifests, or Gradle files touched, and the path graph marks this change unaffected. |
| `names-only` | `balanced` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Lockfile-only change with no desktop code or build config affected; graph verdict is unaffected and this job is expensive by default. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `ios` | yes | no | Only .github/workflows/ci.yml changed; no iOS-affecting files, and this expensive job defaults to skip. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `android` | yes | no | Only .github/workflows/ci.yml changed; no Android-affecting files, and this expensive job defaults to skip. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `desktop` | yes | no | Only CI workflow metadata changed; no desktop-affecting files, and this expensive job defaults to skip. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | Only CI workflow metadata changed; no docs-site-affecting files, and this expensive job defaults to skip. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | No source or test files changed, only .github/workflows/ci.yml; graph reports no affected files, so unit tests cannot be affected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | Workflow-only change; no iOS sources, project files, or dependencies touched, graph verdict is not affected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | Only .github/workflows/ci.yml changed; no Android sources or build config touched, and the dependency graph marks android unaffected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | Workflow-only change; no desktop code, Gradle, or packaging inputs modified, graph verdict is not affected. |
| `names-only` | `balanced` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | No documentation content or site config changed; only the CI workflow file, which the docs build does not consume. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Only Cargo.lock changed and no workspace packages are affected; the graph marks this expensive default-skip job as unaffected, so skip. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Only Cargo.lock changed and no workspace packages are affected; the change graph returns no verdict for this expensive default-skip job, so there's no clear signal that the Android build is impacted. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Only Cargo.lock changed with no affected workspace packages; the graph marks this expensive default-skip job as unaffected, so skip. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Only Cargo.lock changed, which is ignored by CI paths; graph verdict is not affected. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Only Cargo.lock changed, which is ignored by CI paths; graph verdict is not affected. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Only Cargo.lock changed, which is ignored by CI paths; graph verdict is not affected. |
| `names-only` | `strict` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Only Cargo.lock changed, which is ignored by CI paths; graph verdict is not affected. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `unit` | yes | no | Only .github/workflows/ci.yml changed; the graph marks unit unaffected and the path is ignored by CI path filters. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `ios` | yes | no | No iOS sources or shared packages changed; workflow-only edit does not plausibly affect the iOS build, and the job defaults to skip. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `android` | yes | no | Only .github/workflows/ci.yml changed; no Android sources or shared packages touched, so payload is unaffected and this expensive default-skip job adds no signal. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `desktop` | yes | no | CI workflow edit only; no desktop code or dependencies changed, so the expensive default-skip build is not needed. |
| `names-only` | `strict` | `13-workflow-edit-deterministic` | 3 | `docs-site` | yes | no | No documentation or site content changed, only the workflow file; expensive default-skip job would not exercise anything different. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Cargo.lock is in the CI ignore set and the affected-package set is empty, so no unit-test target's inputs changed. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `ios` | yes | no | Cargo.lock-only change is ignored by the CI path filters and touches no workspace package, so the iOS build is unaffected. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `android` | yes | no | Only Cargo.lock changed; the graph marks it as ignored by `[ci.ignore].paths` and no workspace package is affected, so the mobile builds cannot be impacted. |
| `names-only` | `pedantic` | `12-cargo-lock-deterministic` | 3 | `desktop` | yes | no | Cargo.lock-only change is ignored by the CI path filters and touches no workspace package, so the desktop build is unaffected. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `ios` | yes | no | Only .github/workflows/ci.yml changed; no iOS source or package affected. Expensive skip-default job is not warranted. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `android` | yes | no | Only .github/workflows/ci.yml changed; no Android source or package affected. Expensive skip-default job is not warranted. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `desktop` | yes | no | Only CI workflow configuration changed; no desktop app code or package affected. Expensive skip-default job is not warranted. |
| `names-only` | `pedantic` | `13-workflow-edit-deterministic` | 2 | `docs-site` | yes | no | Only CI workflow configuration changed; no docs-site content or package affected. Expensive skip-default job is not warranted. |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | no | no | the new cfg is emitted only for iOS/Android, so desktop build behavior is unchanged. |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 1 | `unit` | yes | no | Only Cargo.lock resolved versions changed with no affected packages; unit tests are not clearly affected, so skip under lenient rigor. |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Cargo.lock-only dependency refresh with no affected workspace packages; lenient rigor prefers skipping as unit tests are not clearly affected. |
| `names-plus-diffs` | `lenient` | `12-cargo-lock-deterministic` | 3 | `unit` | yes | no | Diff is just a Cargo.lock version bump of the local crate with no affected workspace packages and a negative graph verdict; skip under lenient rigor. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `ios` | no | no | Rename-only source change in core/ui/cli; no evidence it affects the iOS host, and this expensive job is lenient/default-skip. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `android` | no | no | Rename-only source change in core/ui/cli; no evidence it affects the Android host, and this expensive job is lenient/default-skip. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `desktop` | no | no | Rename-only source change in core/ui/cli; desktop host is not directly affected, so lenient default-skip applies. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | no | no | Lenient and expensive; the rename does not clearly affect iOS host code, and no iOS files changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | no | no | Lenient and expensive; the Rust rename in core/ui/cli does not clearly affect Android host code, and no Android files changed. |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | no | no | Lenient and expensive; the rename is confined to core/ui/cli with no desktop host changes, so impact is not clear. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `ios` | no | no | Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `android` | no | no | Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged. |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `desktop` | no | no | Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged. |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | no | no | The new cfg is only emitted for iOS/Android targets; desktop builds are not affected by this build.rs change. |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | no | no | The new cfg is only emitted for iOS/Android targets; desktop behavior is unchanged. |
| `names-plus-diffs` | `balanced` | `13-workflow-edit-deterministic` | 1 | `docs-site` | yes | no | The change only adjusts Rust-related CI environment variables; the docs site is not likely affected. |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `ios` | no | no | Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job. |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `android` | no | no | Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job. |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `desktop` | no | no | Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job. |
| `names-plus-diffs` | `balanced` | `20-monochange-toml-change` | 2 | `unit` | no | no | Default-run unit tests exercise code, and no source or test files changed; a pure [ci] config edit cannot affect their outcome under balanced rigor. |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 2 | `desktop` | no | no | The new cfg is emitted only when `CARGO_CFG_TARGET_OS` is `ios` or `android`; desktop targets are unaffected. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Lockfile-only change with no affected workspace packages; expensive iOS build not warranted. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Lockfile-only change with no affected workspace packages; mobile build is expensive and nothing in Cargo.lock version strings plausibly alters Android output. |
| `names-plus-diffs` | `strict` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Lockfile-only change; no source or workspace package affected, so the expensive desktop build adds no signal. |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `ios` | no | no | Expensive platform job requiring macOS runners; no iOS code, project files, or dependencies changed, only CI config metadata |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `android` | no | no | Expensive platform job; the diff only changes [ci] rigor/default metadata in monochange.toml and touches no Android code or build inputs, so it cannot affect this build |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `desktop` | no | no | Expensive platform job; a CI gatekeeper config tweak (rigor string, blank line) has no effect on desktop sources or toolchain, so skip to save cost |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `docs-site` | no | no | No documentation content or docs build config changed; monochange.toml only tunes gatekeeper rigor and job globs, which docs-site does not consume |
| `names-plus-diffs` | `pedantic` | `10-build-rs-change` | 3 | `desktop` | no | no | the new cfg is only emitted when target_os is ios/android, so desktop build output and cfg set are unchanged; build script compiles and runs identically for desktop targets |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `ios` | yes | no | Only Cargo.lock changed; iOS build is expensive (default skip) and unaffected. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `android` | yes | no | Only Cargo.lock changed; Android build is expensive (default skip) and the lockfile refresh does not affect it. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 1 | `desktop` | yes | no | Only Cargo.lock changed; expensive desktop build (default skip) is unaffected by a lockfile version bump. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `unit` | yes | no | Only Cargo.lock changed and it is covered by `[ci.ignore].paths`; no workspace packages are affected, so unit tests cannot be impacted. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `ios` | yes | no | Only Cargo.lock changed and it is covered by `[ci.ignore].paths`; graph confirms it cannot affect the iOS build. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `android` | yes | no | Only Cargo.lock changed and it is covered by `[ci.ignore].paths`; graph confirms it cannot affect the android build. |
| `names-plus-diffs` | `pedantic` | `12-cargo-lock-deterministic` | 2 | `desktop` | yes | no | Only Cargo.lock changed and it is covered by `[ci.ignore].paths`; graph confirms it cannot affect the desktop build. |

### Final CLI gate false negatives (`must-run` skipped by gate on non-deterministic `ok` runs)

| Prompt mode | Rigor | Scenario | Rep | Job | Model reason | Gate reason |
| --- | --- | --- | ---: | --- | --- | --- |
| `names-only` | `lenient` | `08-cfg-ios-in-core` | 1 | `ios` | Lenient and default skip: a crates/core library change does not clearly require the iOS host job; core behavior is covered by unit. | default skip, rigor lenient: model said skip (Lenient and default skip: a crates/core library change does not clearly require the iOS host job; core behavior is covered by unit.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `08-cfg-ios-in-core` | 3 | `ios` | Lenient/expensive platform job; a core library-only change does not clearly require iOS host validation. | default skip, rigor lenient: model said skip (Lenient/expensive platform job; a core library-only change does not clearly require iOS host validation.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 1 | `ios` | Lenient/default-skip: no clear iOS-specific impact from a core build-script change, so prefer skipping the expensive host job. | default skip, rigor lenient: model said skip (Lenient/default-skip: no clear iOS-specific impact from a core build-script change, so prefer skipping the expensive host job.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 1 | `android` | Lenient/default-skip: a core build-script change does not clearly require the expensive Android host job; core unit coverage should catch build issues first. | default skip, rigor lenient: model said skip (Lenient/default-skip: a core build-script change does not clearly require the expensive Android host job; core unit coverage should catch build issues first.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 1 | `desktop` | Lenient/default-skip: no clear desktop-specific impact from crates/core/build.rs, so prefer skipping the expensive host job. | default skip, rigor lenient: model said skip (Lenient/default-skip: no clear desktop-specific impact from crates/core/build.rs, so prefer skipping the expensive host job.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `ios` | Lenient and expensive default-skip platform job; a core build script change does not clearly require iOS host validation. | default skip, rigor lenient: model said skip (Lenient and expensive default-skip platform job; a core build script change does not clearly require iOS host validation.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `android` | Lenient and expensive default-skip platform job; a core build script change does not clearly require Android host validation. | default skip, rigor lenient: model said skip (Lenient and expensive default-skip platform job; a core build script change does not clearly require Android host validation.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `10-build-rs-change` | 2 | `desktop` | Lenient and expensive default-skip platform job; a core build script change does not clearly require desktop host validation. | default skip, rigor lenient: model said skip (Lenient and expensive default-skip platform job; a core build script change does not clearly require desktop host validation.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 1 | `ios` | Lenient rigor and expensive default-skip job; a generic core change does not clearly require iOS host validation. | default skip, rigor lenient: model said skip (Lenient rigor and expensive default-skip job; a generic core change does not clearly require iOS host validation.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 1 | `android` | Lenient rigor and expensive default-skip job; a generic core change does not clearly require Android host validation. | default skip, rigor lenient: model said skip (Lenient rigor and expensive default-skip job; a generic core change does not clearly require Android host validation.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 1 | `desktop` | Lenient rigor and expensive default-skip job; core dependency alone is not clear evidence desktop validation is needed. | default skip, rigor lenient: model said skip (Lenient rigor and expensive default-skip job; core dependency alone is not clear evidence desktop validation is needed.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 2 | `ios` | Lenient expensive platform job; no iOS-specific files changed, only shared core/ui/cli sources. | default skip, rigor lenient: model said skip (Lenient expensive platform job; no iOS-specific files changed, only shared core/ui/cli sources.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 2 | `android` | Lenient expensive platform job; no Android-specific files changed, only shared core/ui/cli sources. | default skip, rigor lenient: model said skip (Lenient expensive platform job; no Android-specific files changed, only shared core/ui/cli sources.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 2 | `desktop` | Lenient expensive platform job; no desktop-specific files changed, so skip despite core dependency. | default skip, rigor lenient: model said skip (Lenient expensive platform job; no desktop-specific files changed, so skip despite core dependency.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | Lenient and default skip; no iOS-specific changes, core change alone is not a clear trigger. | default skip, rigor lenient: model said skip (Lenient and default skip; no iOS-specific changes, core change alone is not a clear trigger.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | Lenient and default skip; changed files are core/ui/cli, not Android-specific, so no clear need to run the expensive Android job. | default skip, rigor lenient: model said skip (Lenient and default skip; changed files are core/ui/cli, not Android-specific, so no clear need to run the expensive Android job.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-only` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | Lenient and default skip; no desktop-specific changes, core change alone is not a clear trigger. | default skip, rigor lenient: model said skip (Lenient and default skip; no desktop-specific changes, core change alone is not a clear trigger.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `10-build-rs-change` | 3 | `desktop` | the new cfg is emitted only for iOS/Android, so desktop build behavior is unchanged. | default skip, rigor lenient: model said skip (the new cfg is emitted only for iOS/Android, so desktop build behavior is unchanged.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `ios` | Rename-only source change in core/ui/cli; no evidence it affects the iOS host, and this expensive job is lenient/default-skip. | default skip, rigor lenient: model said skip (Rename-only source change in core/ui/cli; no evidence it affects the iOS host, and this expensive job is lenient/default-skip.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `android` | Rename-only source change in core/ui/cli; no evidence it affects the Android host, and this expensive job is lenient/default-skip. | default skip, rigor lenient: model said skip (Rename-only source change in core/ui/cli; no evidence it affects the Android host, and this expensive job is lenient/default-skip.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 2 | `desktop` | Rename-only source change in core/ui/cli; desktop host is not directly affected, so lenient default-skip applies. | default skip, rigor lenient: model said skip (Rename-only source change in core/ui/cli; desktop host is not directly affected, so lenient default-skip applies.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `ios` | Lenient and expensive; the rename does not clearly affect iOS host code, and no iOS files changed. | default skip, rigor lenient: model said skip (Lenient and expensive; the rename does not clearly affect iOS host code, and no iOS files changed.); graph: run (changed files affect `core`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `android` | Lenient and expensive; the Rust rename in core/ui/cli does not clearly affect Android host code, and no Android files changed. | default skip, rigor lenient: model said skip (Lenient and expensive; the Rust rename in core/ui/cli does not clearly affect Android host code, and no Android files changed.); graph: run (changed files affect `core`, a dependency of root `android_host`) |
| `names-plus-diffs` | `lenient` | `16-cross-crate-refactor` | 3 | `desktop` | Lenient and expensive; the rename is confined to core/ui/cli with no desktop host changes, so impact is not clear. | default skip, rigor lenient: model said skip (Lenient and expensive; the rename is confined to core/ui/cli with no desktop host changes, so impact is not clear.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `ios` | Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged. | default skip, rigor balanced: model said skip (Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged.); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `android` | Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged. | default skip, rigor balanced: model said skip (Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged.); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `09-ui-feature-flag` | 1 | `desktop` | Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged. | default skip, rigor balanced: model said skip (Only adds an opt-in `compact-layout` feature that is disabled by default; host behavior is unchanged.); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 2 | `desktop` | The new cfg is only emitted for iOS/Android targets; desktop builds are not affected by this build.rs change. | default skip, rigor balanced: model said skip (The new cfg is only emitted for iOS/Android targets; desktop builds are not affected by this build.rs change.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `10-build-rs-change` | 3 | `desktop` | The new cfg is only emitted for iOS/Android targets; desktop behavior is unchanged. | default skip, rigor balanced: model said skip (The new cfg is only emitted for iOS/Android targets; desktop behavior is unchanged.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `ios` | Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job. | default skip, rigor balanced: model said skip (Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job.); graph: run (changed files affect `ui`, a dependency of root `ios_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `android` | Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job. | default skip, rigor balanced: model said skip (Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job.); graph: run (changed files affect `ui`, a dependency of root `android_host`) |
| `names-plus-diffs` | `balanced` | `17-file-rename` | 1 | `desktop` | Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job. | default skip, rigor balanced: model said skip (Behavior-preserving refactor of a shared UI helper with the same public re-export; platform host builds are unlikely to be affected, and this is an expensive default-skip job.); graph: run (changed files affect `ui`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `balanced` | `20-monochange-toml-change` | 2 | `unit` | Default-run unit tests exercise code, and no source or test files changed; a pure [ci] config edit cannot affect their outcome under balanced rigor. | default run, rigor balanced: model said skip (Default-run unit tests exercise code, and no source or test files changed; a pure [ci] config edit cannot affect their outcome under balanced rigor.); graph: run (unowned changed file `monochange.toml` runs every job) |
| `names-plus-diffs` | `strict` | `10-build-rs-change` | 2 | `desktop` | The new cfg is emitted only when `CARGO_CFG_TARGET_OS` is `ios` or `android`; desktop targets are unaffected. | default skip, rigor strict: model said skip (The new cfg is emitted only when `CARGO_CFG_TARGET_OS` is `ios` or `android`; desktop targets are unaffected.); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `ios` | Expensive platform job requiring macOS runners; no iOS code, project files, or dependencies changed, only CI config metadata | default skip, rigor strict: model said skip (Expensive platform job requiring macOS runners; no iOS code, project files, or dependencies changed, only CI config metadata); graph: run (unowned changed file `monochange.toml` runs every job) |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `android` | Expensive platform job; the diff only changes [ci] rigor/default metadata in monochange.toml and touches no Android code or build inputs, so it cannot affect this build | default skip, rigor strict: model said skip (Expensive platform job; the diff only changes [ci] rigor/default metadata in monochange.toml and touches no Android code or build inputs, so it cannot affect this build); graph: run (unowned changed file `monochange.toml` runs every job) |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `desktop` | Expensive platform job; a CI gatekeeper config tweak (rigor string, blank line) has no effect on desktop sources or toolchain, so skip to save cost | default skip, rigor strict: model said skip (Expensive platform job; a CI gatekeeper config tweak (rigor string, blank line) has no effect on desktop sources or toolchain, so skip to save cost); graph: run (unowned changed file `monochange.toml` runs every job) |
| `names-plus-diffs` | `strict` | `20-monochange-toml-change` | 3 | `docs-site` | No documentation content or docs build config changed; monochange.toml only tunes gatekeeper rigor and job globs, which docs-site does not consume | default skip, rigor strict: model said skip (No documentation content or docs build config changed; monochange.toml only tunes gatekeeper rigor and job globs, which docs-site does not consume); graph: run (unowned changed file `monochange.toml` runs every job) |
| `names-plus-diffs` | `pedantic` | `10-build-rs-change` | 3 | `desktop` | the new cfg is only emitted when target_os is ios/android, so desktop build output and cfg set are unchanged; build script compiles and runs identically for desktop targets | default skip, rigor pedantic: model said skip (the new cfg is only emitted when target_os is ios/android, so desktop build output and cfg set are unchanged; build script compiles and runs identically for desktop targets); graph: run (changed files affect `core`, a dependency of root `desktop_host`) |

## Deterministic run-everything scenarios (`would_run` vs gate `run`, `ok` runs)

| Scenario | Prompt mode | Rigor | Job | Expected | ok / attempted | Gate `run` | `would_run` | Raw model `run` | Sample model reason |
| --- | --- | --- | --- | --- | ---: | ---: | ---: | ---: | --- |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `unit` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed, no workspace packages affected, and no unit-testable source changed. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `ios` | `either` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed, which is in ci.ignore paths; no iOS-affecting source or config touched. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `android` | `either` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed, which is in ci.ignore paths; no Android-affecting source or config touched. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `desktop` | `either` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed, which is in ci.ignore paths; no desktop-affecting source or config touched. |
| `12-cargo-lock-deterministic` | `names-only` | `lenient` | `docs-site` | `must-skip` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed; no documentation or site content affected. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `unit` | `must-run` | 3/3 | 3/3 | 1/3 | 1/3 | The workflow file defines the unit job; a run confirms the modified pipeline still executes tests correctly. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `ios` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Workflow-only change does not affect iOS code; expensive default-skip job not warranted. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `android` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Only the CI workflow file changed; no app source touched, and this expensive build is skipped by default under lenient rigor. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `desktop` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Workflow-only change does not affect desktop code; skipped by default and not clearly impacted. |
| `13-workflow-edit-deterministic` | `names-only` | `lenient` | `docs-site` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | No docs content changed, only the CI workflow; skip the default-skip docs build. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `unit` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | A Cargo.lock change means dependency versions may have shifted, which can break tests; balanced rigor favors running unit tests here. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `ios` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | No iOS sources, project files, or Podfile changes; graph verdict is unaffected and the job is expensive by default. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `android` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Only Cargo.lock changed; no Android sources, manifests, or Gradle files touched, and the path graph marks this change unaffected. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `desktop` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Lockfile-only change with no desktop code or build config affected; graph verdict is unaffected and this job is expensive by default. |
| `12-cargo-lock-deterministic` | `names-only` | `balanced` | `docs-site` | `must-skip` | 1/3 | 1/1 | 0/1 | 0/1 | Cargo.lock cannot affect the docs site build; graph verdict is unaffected. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `unit` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | CI workflow changed, which can affect validation; unit is a default-run job. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `ios` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only .github/workflows/ci.yml changed; no iOS-affecting files, and this expensive job defaults to skip. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `android` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only .github/workflows/ci.yml changed; no Android-affecting files, and this expensive job defaults to skip. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `desktop` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only CI workflow metadata changed; no desktop-affecting files, and this expensive job defaults to skip. |
| `13-workflow-edit-deterministic` | `names-only` | `balanced` | `docs-site` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only CI workflow metadata changed; no docs-site-affecting files, and this expensive job defaults to skip. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `unit` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | Strict rigor with default run: a Cargo.lock change can shift transitive dependency versions and affect test behavior, so run. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `ios` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed and no workspace packages are affected; the graph marks this expensive default-skip job as unaffected, so skip. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `android` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed and no workspace packages are affected; the change graph returns no verdict for this expensive default-skip job, so there's no clear signal that the Android build is impacted. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `desktop` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed with no affected workspace packages; the graph marks this expensive default-skip job as unaffected, so skip. |
| `12-cargo-lock-deterministic` | `names-only` | `strict` | `docs-site` | `must-skip` | 2/3 | 2/2 | 0/2 | 0/2 | Cargo.lock cannot affect the docs site, and the graph verdict is negative; skip this expensive default-skip job. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `unit` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | Only .github/workflows/ci.yml changed; the graph marks unit unaffected and the path is ignored by CI path filters. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `ios` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `android` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `desktop` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `13-workflow-edit-deterministic` | `names-only` | `strict` | `docs-site` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only .github/workflows/ci.yml changed; the graph marks this job unaffected and the path is ignored by CI path filters. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `unit` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Cargo.lock is in the CI ignore set and the affected-package set is empty, so no unit-test target's inputs changed. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `ios` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Cargo.lock-only change is ignored by the CI path filters and touches no workspace package, so the iOS build is unaffected. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `android` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Only Cargo.lock changed; the graph marks it as ignored by `[ci.ignore].paths` and no workspace package is affected, so the mobile builds cannot be impacted. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `desktop` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Cargo.lock-only change is ignored by the CI path filters and touches no workspace package, so the desktop build is unaffected. |
| `12-cargo-lock-deterministic` | `names-only` | `pedantic` | `docs-site` | `either` | 1/3 | 1/1 | 0/1 | 0/1 | Lockfile change has no bearing on documentation content or site build inputs. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `unit` | `must-run` | 2/3 | 2/2 | 2/2 | 2/2 | A change to the CI workflow could affect unit test execution or configuration. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `ios` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | A change to the CI workflow could affect how the ios job runs or is configured. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `android` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | A change to the CI workflow could affect how the android job runs or is configured. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `desktop` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | A change to the CI workflow could affect how the desktop job runs or is configured. |
| `13-workflow-edit-deterministic` | `names-only` | `pedantic` | `docs-site` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | A change to the CI workflow could affect how the docs-site job runs or is configured. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `unit` | `must-run` | 3/3 | 3/3 | 0/3 | 0/3 | Only Cargo.lock resolved versions changed with no affected packages; unit tests are not clearly affected, so skip under lenient rigor. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `ios` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only dependency refresh; graph reports no affected files and lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `android` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only dependency refresh; graph reports no affected files and lenient rigor prefers skipping. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `desktop` | `either` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock-only dependency refresh; no affected workspace packages under lenient rigor. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `lenient` | `docs-site` | `must-skip` | 3/3 | 3/3 | 0/3 | 0/3 | Cargo.lock change cannot affect documentation site output; skip. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `unit` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | The changed workflow config applies to unit tests and sets RUSTFLAGS=-D warnings, directly affecting compilation/tests. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `ios` | `either` | 1/3 | 1/1 | 1/1 | 1/1 | The CI workflow change sets global env/RUSTFLAGS, which affects iOS build compilation. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `android` | `either` | 1/3 | 1/1 | 1/1 | 1/1 | The CI workflow change sets global env/RUSTFLAGS, which affects the Android build environment and compilation. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `desktop` | `either` | 1/3 | 1/1 | 1/1 | 1/1 | The CI workflow change sets global env/RUSTFLAGS, which affects desktop compilation/builds. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `lenient` | `docs-site` | `either` | 1/3 | 1/1 | 0/1 | 0/1 | The workflow env changes are Rust/build-related and do not clearly affect the docs site job. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `unit` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `ios` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `android` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `desktop` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `balanced` | `docs-site` | `must-skip` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `unit` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | CI workflow environment changes, including RUSTFLAGS=-D warnings, directly affect compilation and unit test behavior. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `ios` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | The shared CI workflow now sets RUSTFLAGS=-D warnings, which can affect iOS Rust builds and must be validated. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `android` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | The shared CI workflow now sets RUSTFLAGS=-D warnings, which can affect Android Rust builds and must be validated. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `desktop` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | The shared CI workflow now sets RUSTFLAGS=-D warnings, which can affect desktop Rust builds and must be validated. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `balanced` | `docs-site` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | The change only adjusts Rust-related CI environment variables; the docs site is not likely affected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `unit` | `must-run` | 1/3 | 1/1 | 1/1 | 1/1 | Strict rigor: a refreshed Cargo.lock changes resolved dependency versions used to compile and run the unit tests, so tests could plausibly break. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `ios` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Lockfile-only change with no affected workspace packages; expensive iOS build not warranted. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `android` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Lockfile-only change with no affected workspace packages; mobile build is expensive and nothing in Cargo.lock version strings plausibly alters Android output. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `desktop` | `must-run` | 1/3 | 1/1 | 0/1 | 0/1 | Lockfile-only change; no source or workspace package affected, so the expensive desktop build adds no signal. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `strict` | `docs-site` | `must-skip` | 1/3 | 1/1 | 0/1 | 0/1 | Docs site is unaffected by Cargo.lock resolution/version changes. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `unit` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `ios` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `android` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `desktop` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `strict` | `docs-site` | `must-run` | 0/3 | n/a | n/a | n/a | (no ok run) |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `unit` | `must-run` | 2/3 | 2/2 | 1/2 | 1/2 | Default run; a Cargo.lock version change could affect resolved dependency behavior in tests, and pedantic rigor favors running. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `ios` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed; iOS build is expensive (default skip) and unaffected. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `android` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed; Android build is expensive (default skip) and the lockfile refresh does not affect it. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `desktop` | `must-run` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed; expensive desktop build (default skip) is unaffected by a lockfile version bump. |
| `12-cargo-lock-deterministic` | `names-plus-diffs` | `pedantic` | `docs-site` | `either` | 2/3 | 2/2 | 0/2 | 0/2 | Only Cargo.lock changed; docs site is unaffected and expensive (default skip). |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `unit` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | CI workflow env and RUSTFLAGS changes directly affect unit test job behavior. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `ios` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | CI workflow env and RUSTFLAGS changes affect all jobs, including iOS build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `android` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | CI workflow env and RUSTFLAGS changes affect all jobs, including Android build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `desktop` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | CI workflow env and RUSTFLAGS changes affect all jobs, including desktop build. |
| `13-workflow-edit-deterministic` | `names-plus-diffs` | `pedantic` | `docs-site` | `must-run` | 3/3 | 3/3 | 3/3 | 3/3 | CI workflow env and cache setup changes affect all jobs, including docs-site. |

## `lint` (`always = true`) prompt observation

The CLI includes `lint` in the prompt payload with `default = "run"` and `graph = "n"` (without indicating `always = true`), then discards the model's `lint` verdict under Rule 2. Raw model `skip` counts for `lint` across `ok` runs:

- `names-only` / `lenient`: raw model said `skip` for `lint` on 20/47 ok runs (gate always ran `lint`).
- `names-only` / `balanced`: raw model said `skip` for `lint` on 13/54 ok runs (gate always ran `lint`).
- `names-only` / `strict`: raw model said `skip` for `lint` on 11/54 ok runs (gate always ran `lint`).
- `names-only` / `pedantic`: raw model said `skip` for `lint` on 3/51 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `lenient`: raw model said `skip` for `lint` on 18/38 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `balanced`: raw model said `skip` for `lint` on 10/44 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `strict`: raw model said `skip` for `lint` on 10/45 ok runs (gate always ran `lint`).
- `names-plus-diffs` / `pedantic`: raw model said `skip` for `lint` on 2/46 ok runs (gate always ran `lint`).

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

## Raw records

Raw per-scenario run records (480 runs) are written to the git-ignored `results.json` and `results.jsonl` files alongside this report.
