# Conditional CI gatekeeper (`monochange ci`)

<!-- {=ciGatekeeperOverview} -->

`monochange ci` is a conditional CI gatekeeper that decides which jobs actually need to run on a pull request or branch push, cutting wasted runner minutes while preserving safety.

It combines:

1. **Deterministic workspace dependency graph analysis (`G`)** — maps changed files to owning packages, expands transitive dependencies (with feature-aware Cargo resolution for facade crates), applies per-job `paths` globs and `[ci.ignore].paths`, and fails safe on unowned files.
2. **Optional AI decision model (`M`)** — supports `off` (pure graph), OpenCode Go (`opencode-go`, `opencode-go-decision` System One calibrated probabilities), OpenRouter (`openrouter`), Cloudflare (`cloudflare`), `jev`, and any HTTPS `openai-compatible` endpoint.
3. **Per-job defaults and rigor levels** — every job chooses `default = "run"` (fail open when the gate errors) or `default = "skip"` (expensive jobs like iOS/E2E that stay skipped on gate failure), plus `rigor = "lenient" | "balanced" | "strict" | "pedantic"` (floored at `strict` on `main`/`master` and raisable via `ci:rigor:<level>` PR labels).
4. **Closed-loop verification and memory (`.monochange/ci-memory.json`)** — `monochange ci verify` compares post-run outcomes against recorded `would_run` predictions, learns deterministic rules from false negatives, and feeds `monochange ci analytics` and `monochange ci history`.
5. **Workflow validation (`monochange ci check`)** — statically verifies `[ci]` config globs, root packages, and GitHub Actions job `if:` expressions so a broken gate can never silently skip required checks.

<!-- {/ciGatekeeperOverview} -->

## Commands

| Command                                                           | Purpose                                                                                                   |
| ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `monochange ci decide --format github-outputs --on-error run-all` | Evaluate configured CI jobs for the current diff and emit `decisions`, `affected-packages`, and `run-all` |
| `monochange ci check [--workflow <path>]...`                      | Validate `[ci]` packages, globs, job ids, and GitHub Actions `if:` expressions                            |
| `monochange ci verify --job <id> --outcome <pass\|fail> ...`      | Compare post-run job outcomes against recorded `would_run` predictions and learn rules                    |
| `monochange ci analytics [--format text\|json\|markdown]`         | Summarize skip rate, time saved, false negatives, and slow jobs                                           |
| `monochange ci history [--job <id>] [--limit <n>] [--format ...]` | Inspect recent decision and verification records from `.monochange/ci-memory.json`                        |
| `monochange ci auth init\|token\|verify`                          | Manage repository-scoped HMAC tokens for CI memory and analytics access                                   |

## Configuration (`[ci]` in `monochange.toml`)

```toml
[ci]
default = "run" # "run" (fail open) or "skip" (expensive/platform jobs)
rigor = "balanced" # "lenient" | "balanced" | "strict" | "pedantic"
model = "off" # "off" (deterministic graph only) or configure [ci.model]

[ci.run_everything]
events = ["schedule", "workflow_dispatch"]
branches = ["release/*", "monochange/release/*", "refs/tags/v*"]
paths = ["Cargo.lock", "rust-toolchain.toml", ".github/workflows/**"]
after_skips_on_main = 5 # per-job skip cap on main (forces only that job, not run-all)

[ci.ignore]
paths = ["**/*.md", "docs/**"]

[ci.jobs.lint]
always = true

[ci.jobs.test-api]
packages = ["api", { name = "facade", features = ["http"] }]
paths = ["scripts/api-smoke/**"]

[ci.jobs.ios]
default = "skip"
rigor = "strict"
packages = ["mobile_ios", { name = "core", default_features = false, features = ["ios"] }]
paths = ["apple/**"]
```

### Feature-aware job roots

- A bare string package root follows all features conservatively.
- A table entry `{ name, features, default_features, all_features }` mirrors Cargo feature activation so facade crates do not trigger unrelated jobs.
- Setting `all_features = true` together with `features` or `default_features` is a configuration error. Unknown feature names fall back to all-features with a warning (fail-safe: run, never skip).

### Defaults and rigor matrix

- **On `main`/`master`**, effective rigor is floored at `strict`.
- **PR labels `ci:rigor:<level>`** can only raise rigor (`lenient < balanced < strict < pedantic`), never lower it.
- Under `strict` and `pedantic`:
  - `default = "run"` jobs cannot be vetoed by the model when the workspace graph says run (`G || M == run`).
  - `default = "skip"` jobs cannot be vetoed by the model when any unowned file changed.
- Under `pedantic`, `[ci.ignore].paths` is disabled so ignored files count as unowned changes.

### Optional AI decision providers (`[ci.model]`)

Supported `[ci.model].provider` values:

- `opencode-go` (chat completions, default `deepseek-v4.1-flash`)
- `opencode-go-decision` (OpenCode Go System One calibrated `noul` probabilities with `[ci.model.thresholds]` satisfying `pedantic <= strict <= balanced <= lenient`)
- `openrouter`, `cloudflare`, `jev`, `openai-compatible` (must use `https://` for `[ci.model].url`)

Every external provider is called at most once per `decide` run and falls back safely to the workspace graph (`M = none`) on timeout, HTTP error, or malformed output.

**Security rule:** never run `monochange ci decide` with model API keys exposed on `pull_request_target` or any workflow that checks out untrusted `monochange.toml`, because `[ci.model].url` and `[ci.model].api_key_env` are read from `monochange.toml`.

## Safe GitHub Actions wiring

Always pass `--on-error run-all` on the gate job and validate the workflow with `monochange ci check --workflow .github/workflows/ci.yml`:

- **`default = "run"` and `always = true` jobs** (fail open):
  ```yaml
  if: >-
    !cancelled()
    && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-api'])
  ```
- **`default = "skip"` jobs** (stay skipped if the gate fails):
  ```yaml
  if: >-
    !cancelled()
    && needs.gate.result == 'success'
    && fromJSON(needs.gate.outputs.decisions)['ios']
  ```

`!cancelled()` is required because GitHub implicitly prepends `success() && (...)` when no status function is present. You can also invoke the gate via `monochange/actions@v0` with `name: ci` (or `monochange/actions/ci@v0`).
