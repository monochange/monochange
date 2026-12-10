# Conditional CI gatekeeper

<!-- {=ciGatekeeperOverview} -->

`monochange ci` is a conditional CI gatekeeper that decides which jobs actually need to run on a pull request or branch push, cutting wasted runner minutes while preserving safety.

It combines:

1. **Deterministic workspace dependency graph analysis (`G`)** — maps changed files to owning packages, expands transitive dependencies (with feature-aware Cargo resolution for facade crates), applies per-job `paths` globs and `[ci.ignore].paths`, and fails safe on unowned files.
2. **Optional AI decision model (`M`)** — supports `off` (pure graph), OpenCode Go (`opencode-go`, `opencode-go-decision` System One calibrated probabilities), OpenRouter (`openrouter`), Cloudflare (`cloudflare`), `jev`, and any HTTPS `openai-compatible` endpoint.
3. **Per-job defaults and rigor levels** — every job chooses `default = "run"` (fail open when the gate errors) or `default = "skip"` (expensive jobs like iOS/E2E that stay skipped on gate failure), plus `rigor = "lenient" | "balanced" | "strict" | "pedantic"` (floored at `strict` on `main`/`master` and raisable via `ci:rigor:<level>` PR labels).
4. **Closed-loop verification and memory (`.monochange/ci-memory.json`)** — `monochange ci verify` compares post-run outcomes against recorded `would_run` predictions, learns deterministic rules from false negatives, and feeds `monochange ci analytics` and `monochange ci history`.
5. **Workflow validation (`monochange ci check`)** — statically verifies `[ci]` config globs, root packages, and GitHub Actions job `if:` expressions so a broken gate can never silently skip required checks.

<!-- {/ciGatekeeperOverview} -->

> [!IMPORTANT]
> Always pass `--on-error run-all` (or `on-error: run-all` in `monochange/actions`) and run `monochange ci check` in CI so a misconfigured workflow expression or transient error fails open instead of silently skipping required checks.

## Quick start

1. Add a `[ci]` section to `monochange.toml` mapping each CI job to the packages and paths it exercises:

```toml
[ci]
default = "run"
rigor = "balanced"
model = "off"

[ci.run_everything]
events = ["schedule", "workflow_dispatch"]
branches = ["release/*", "monochange/release/*", "refs/tags/v*"]
paths = ["Cargo.lock", "pnpm-lock.yaml", "rust-toolchain.toml", ".github/workflows/**"]
after_skips_on_main = 5

[ci.ignore]
paths = ["**/*.md", "docs/**"]

[ci.jobs.lint]
always = true

[ci.jobs.test-core]
packages = ["core", { name = "facade", default_features = false, features = ["runtime"] }]
paths = ["scripts/smoke/**"]

[ci.jobs.e2e-ios]
default = "skip"
rigor = "strict"
packages = ["mobile_ios"]
paths = ["apple/**"]
```

2. Wire a gate job in GitHub Actions with `--on-error run-all`:

```yaml
jobs:
  gate:
    runs-on: ubuntu-latest
    timeout-minutes: 5
    outputs:
      decisions: ${{ steps.gate.outputs.decisions }}
      run-all: ${{ steps.gate.outputs.run-all }}
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - uses: monochange/actions@v0
        id: gate
        with:
          name: ci
          on-error: run-all

  test-core:
    needs: gate
    if: >-
      !cancelled()
      && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-core'])
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v5
      - run: cargo test -p core

  e2e-ios:
    needs: gate
    if: >-
      !cancelled()
      && needs.gate.result == 'success'
      && fromJSON(needs.gate.outputs.decisions)['e2e-ios']
    runs-on: macos-latest
    steps:
      - uses: actions/checkout@v5
      - run: ./scripts/e2e-ios.sh
```

3. Validate both `[ci]` configuration and your workflow's `if:` expressions:

```bash
monochange ci check --workflow .github/workflows/ci.yml
```

## Commands

| Command                                                           | Purpose                                                                                 |
| ----------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| `monochange ci decide --format github-outputs --on-error run-all` | Evaluate every configured job and write `decisions`, `affected-packages`, and `run-all` |
| `monochange ci check [--workflow <path>]...`                      | Validate `[ci]` packages, globs, job ids, and workflow `if:` expressions                |
| `monochange ci verify --job <id> --outcome <pass\|fail> ...`      | Compare post-run job outcomes against recorded `would_run` predictions and learn rules  |
| `monochange ci analytics [--format text\|json\|markdown]`         | Report skip rate, time saved, false-negative incidents, and slow jobs                   |
| `monochange ci history [--job <id>] [--limit <n>] [--format ...]` | Inspect recent decision and verification records from `.monochange/ci-memory.json`      |
| `monochange ci auth init\|token\|verify`                          | Create and verify repository-scoped HMAC tokens for CI memory access                    |

## Defaults and rigor

Every job has an effective **default** (`run` or `skip`) and **rigor** (`lenient`, `balanced`, `strict`, or `pedantic`). Job-level settings override `[ci]`.

- **Fail-safe defaults**: `default = "run"` jobs fail open when the gate errors or `monochange.toml` fails to parse; `default = "skip"` jobs stay skipped when the gate fails. `always = true` jobs always run.
- **Main-branch safety floor**: pushes to `main` or `master` automatically raise effective rigor to at least `strict`.
- **Pull request rigor labels**: adding `ci:rigor:<level>` to a PR raises rigor (`lenient < balanced < strict < pedantic`) and never lowers it.
- **Model veto boundaries**: under `strict` and `pedantic`, the model cannot veto a `default = "run"` job that the workspace graph marked to run, nor a `default = "skip"` job when any unowned file changed. Under `pedantic`, `[ci.ignore].paths` is disabled so ignored files count as unowned changes.

> [!NOTE]
> Always keep `!cancelled()` in downstream GitHub Actions `if:` expressions. Without a status-check function, GitHub implicitly wraps `if:` in `success() && (...)`, which would cause `default = "run"` jobs to be skipped if the gate job failed.

## Feature-aware Cargo roots

A bare string package entry in `packages = [...]` follows every dependency edge conservatively, including optional dependencies. For Cargo facade crates, pass a feature-pinned table so only dependencies activated by those features trigger the job:

```toml
[ci.jobs.nightly]
packages = [
	"rpc_core",
	{ name = "facade", features = ["nightly"] },
	{ name = "utils", default_features = false },
]
```

If a configured feature does not exist on the crate, `monochange` falls back to all-features for that root and records a warning — unknown always means run, never skip.

## Optional AI decision models

By default `model = "off"` uses only the deterministic workspace dependency graph. To add an optional single-shot AI decision call (with automatic fallback to the workspace graph on timeout, HTTP error, or malformed reply), configure `[ci.model]`:

- `provider = "opencode-go"` — OpenCode Go chat completions (default `deepseek-v4.1-flash`)
- `provider = "opencode-go-decision"` — OpenCode Go System One calibrated `noul` probabilities (`gpt-6-luna-decision` or `gemini-decision-1`) with optional `[ci.model.thresholds]` satisfying `pedantic <= strict <= balanced <= lenient`
- `provider = "openrouter"`, `"cloudflare"`, `"jev"`, or `"openai-compatible"` — HTTPS OpenAI-compatible endpoints

> [!WARNING]
> Never run `monochange ci decide` with model API keys exposed on `pull_request_target` or any workflow checking out an untrusted `monochange.toml`. Because `[ci.model].url` and `[ci.model].api_key_env` are read from `monochange.toml`, an untrusted PR could point `url` at an attacker-controlled HTTPS host and select an arbitrary secret environment variable.

## Closed-loop verification and memory

Every `decide` run records both `run` and `would_run` (evaluated under the configured PR rigor, ignoring `[ci.run_everything]` overrides, `after_skips_on_main`, PR rigor labels, and the `main` `strict` floor) in `.monochange/ci-memory.json`.

When `monochange ci verify` sees a job fail on a commit where `would_run` was `false`, it records a false-negative incident and synthesizes a deterministic learned rule so future matching changes run that job automatically. Track skip rate and incidents with `monochange ci analytics --format markdown` and `monochange ci history`.

For the complete key-by-key schema of `[ci]`, see [Configuration reference — Conditional CI](./04-configuration.md#conditional-ci-ci).
