---
monochange: minor
monochange_config: minor
"@monochange/skill": patch
monochange_schema: patch
---

# Add rigor levels, default-skip jobs, and readable `[ci]` config

`monochange ci decide` and `monochange ci check` now support a readable `[ci]` schema with per-repo and per-job `default` (`"run"` or `"skip"`), `rigor` (`"lenient"`, `"balanced"`, `"strict"`, or `"pedantic"`), `[ci.model]`, `[ci.run_everything]`, and `[ci.ignore]`.

Pull request labels (`ci:rigor:<level>`) can raise rigor without lowering it, the `main` branch enforces a `strict` floor, `pedantic` bypasses `[ci.ignore].paths` so ignored files count as unowned changes, and `model = "account"` parses cleanly as a reserved mode. Every decision record in JSON output and `.monochange/ci-memory.json` now includes `would_run` (the rules 2–6 verdict ignoring rule 1, still consulting a configured model under run-everything without failing the gate), and `monochange ci verify` uses `would_run` to detect false negatives so repositories with `[ci.run_everything] branches = ["main"]` still learn override rules from `main` failures. `DEFAULT_OPENCODE_GO_API_URL` is updated to `https://opencode.ai/zen/go/v1/chat/completions`. `run-all` in `--format github-outputs` is now `true` only under `[ci.run_everything]` rules (with `decisions` unchanged), `--on-error run-all` keeps default-skip jobs skipped (`false`) with `run-all=false`, and `monochange ci check` validates each job's `if:` expression against its effective default.

Legacy flat `[ci]` keys (`provider`, `ai_can_skip`, `max_skips_on_main`, `unconditional_*`, `ignore_paths`) remain supported with deprecation warnings in both `monochange ci` and `monochange check`. Run `monochange migrate ci-config --dry-run` to preview the rewrite and `monochange migrate ci-config` to update `monochange.toml` in place while preserving comments.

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
