---
monochange: major
monochange_config: major
"@monochange/skill": patch
monochange_schema: patch
---

# Add rigor levels, default-skip jobs, and readable `[ci]` config

`monochange ci decide` and `monochange ci check` now support a readable `[ci]` schema with per-repo and per-job `default` (`"run"` or `"skip"`), `rigor` (`"lenient"`, `"balanced"`, `"strict"`, or `"pedantic"`), `[ci.model]` (requiring `https://` for `[ci.model].url`), `[ci.run_everything]`, and `[ci.ignore]`.

### Breaking Rust API changes

- `monochange_config::CiSettings`: replaced flat legacy fields (`provider`, `model: Option<String>`, `ai_can_skip`, `max_skips_on_main`, `unconditional_events`, `unconditional_branches`, `unconditional_paths`, `ignore_paths`) with `default: CiDefault`, `rigor: CiRigor`, `model: CiModel`, `run_everything: CiRunEverything`, `ignore: CiIgnore`, and `deprecation_warnings: Vec<String>`. Update Rust consumers constructing or reading `CiSettings` to use the new structured fields.
- `monochange_config::CiJob`: added `default: Option<CiDefault>` and `rigor: Option<CiRigor>`. Update struct literals to specify both fields (or spread `..CiJob::default()`).
- `monochange::ci::CiDecisionRecord`: added `would_run: bool`. Update struct literals to populate `would_run` (existing JSON ledgers without `would_run` continue to deserialize with `would_run = run`).
- `monochange::ci::DEFAULT_OPENCODE_GO_API_URL`: updated value from `https://api.opencode.ai/v1/chat/completions` to `https://opencode.ai/inference/go/openai/v1/chat/completions`. Update tests or callers asserting the old constant value.
- `monochange::ci::DEFAULT_OPENCODE_GO_MODEL`: updated value from `deepseek-v4.1` to `deepseek-v4.1-flash` (used by both the `opencode-go` and `openai-compatible` presets). Update tests or callers asserting the old constant value.
- `monochange::ci::DEFAULT_OPENROUTER_MODEL`: updated value from `deepseek/deepseek-chat` to `deepseek/deepseek-v4.1-flash`. Update tests or callers asserting the old constant value.

The `opencode-go` provider now sends a fresh random UUID v4 `x-opencode-session` header on every `ci decide` request (including when the endpoint URL is overridden), the `openrouter` preset adds `"provider": {"sort": "throughput"}` and `"reasoning": {"effort": "low"}` to its request body (leaving every other preset's body unchanged), the provider whole-request timeout is raised from 15 s to 60 s (keeping the 5 s connect timeout) so slower model responses do not time out prematurely, and non-2xx provider errors now append a bounded (8 KiB read cap, 300-char truncated), API-key-redacted, single-line, GitHub-workflow-command-neutralized excerpt of the response body to the fallback reason. Whenever no model verdict is available (`model = "off"`, reserved `model = "account"`, provider timeout or error, unreadable reply, or a job omitted from the reply), `monochange ci decide` falls back to the workspace graph verdict at every rigor level and for both `default = "run"` and `default = "skip"` jobs so unknown changes still run instead of silently skipping. At `strict` and `pedantic` rigor, the model can no longer veto a run caused by an unowned changed file (even for `default = "skip"` jobs or when the job was also matched by a package dependency), and the job's decision reason states why the skip was overruled; `lenient` and `balanced` keep the model veto. Because `pedantic` disables `[ci.ignore].paths`, a root `README.md` typo or a changeset-only PR (`.changeset/*.md`) becomes an unowned change under `pedantic` and runs every model-governed job that has no package root or `paths` glob excluding it.

Pull request labels (`ci:rigor:<level>`) can raise rigor without lowering it, the `main` branch enforces a `strict` floor, `pedantic` bypasses `[ci.ignore].paths` so ignored files count as unowned changes, `[ci.run_everything].after_skips_on_main` forces only the job at the limit without setting `run-all=true`, and `model = "account"` parses cleanly as a reserved mode. Every decision record in JSON output and `.monochange/ci-memory.json` now includes `would_run` (rules 2–6 evaluated with the configured job or repo rigor — ignoring rule 1, per-job `after_skips_on_main`, PR rigor labels, and the `main` floor — still consulting a configured model under rule 1 without failing the gate), and `monochange ci verify` uses `would_run` (even overriding `--prior-decision y` on an exact commit match) so repositories with `[ci.run_everything] branches = ["main"]` still learn override rules from `main` failures. `run-all` in `--format github-outputs` is now `true` only for whole-run `[ci.run_everything]` triggers (with `decisions` unchanged), `--on-error run-all` prints an escaped `::error::` annotation and stderr fallback notice (exiting non-zero when `monochange.toml` cannot be loaded, and keeping default-skip jobs `false` with `run-all=false` and valid `--format json` stdout on later failures), and `monochange ci check` validates each job's `if:` expression against its effective default.

Legacy flat `[ci]` keys (`provider`, `ai_can_skip`, `max_skips_on_main`, `unconditional_*`, `ignore_paths`) remain supported with deprecation warnings in both `monochange ci` and `monochange check` (legacy AI `provider` without `rigor` or `ai_can_skip` defaults to `rigor = "strict"` to match the previous `ai_can_skip = false` default). Legacy configs keep the same job decisions on pull requests, with these exceptions:

- With `ai_can_skip = true`, runs on `main`/`master` now enforce a `strict` rigor floor.
- `max_skips_on_main` (`after_skips_on_main`) now applies per job rather than forcing every job or setting `run-all=true`.
- `run-all` in `--format github-outputs` is now `true` only for a whole-run `[ci.run_everything]` trigger.
- Under `--on-error run-all`, an unloadable config now prints an escaped `::error::` annotation and stderr notice and exits non-zero, while post-config failures emit `run-all=false` and keep `default = "skip"` jobs `false`.

Run `monochange migrate ci-config --dry-run` to preview the rewrite and `monochange migrate ci-config` to update `monochange.toml` in place while preserving comments.

**Before:**

```toml
[ci]
provider = "openrouter"
model = "deepseek/deepseek-v4.1-flash"
ai_can_skip = false
max_skips_on_main = 5
unconditional_events = ["schedule", "workflow_dispatch"]
ignore_paths = ["**/*.md", "docs/**"]

[ci.jobs.ios]
packages = ["leptoskit_ios"]
```

**After:**

```toml
[ci]
default = "run"
rigor = "strict"

[ci.model]
provider = "openrouter"
name = "deepseek/deepseek-v4.1-flash"

[ci.run_everything]
events = ["schedule", "workflow_dispatch"]
after_skips_on_main = 5

[ci.ignore]
paths = ["**/*.md", "docs/**"]

[ci.jobs.ios]
default = "skip"
rigor = "strict"
packages = ["leptoskit_ios"]
```
