---
monochange: major
monochange_config: major
monochange_schema: patch
monochange_app: patch
---

# Add `opencode-go-decision` provider for `monochange ci decide`

> **Breaking change:** `monochange::ci::CiDecisionProvider` and `monochange_config::CiModelProvider` are now `#[non_exhaustive]`, `CiDecisionProvider` gained the `OpencodeGoDecision` variant, and `CiModelProvider` gained `thresholds: Option<CiModelThresholds>`.
>
> Update exhaustive `match` arms on `CiDecisionProvider` to include `CiDecisionProvider::OpencodeGoDecision` and a wildcard (`_ => ...`) arm, and replace external struct literals constructing `CiModelProvider` with `CiModelProvider::new(...)` (setting optional fields afterward).

`monochange ci decide` now supports `provider = "opencode-go-decision"` under `[ci.model]` and `--provider opencode-go-decision` to query OpenCode Go's System One decision endpoint (`https://opencode.ai/inference/go/systemone/v1/systemone`, overridable via `OPENCODE_GO_DECISION_API_URL`, `[ci.model].url`, or `--api-url`) using `OPENCODE_GO_API_KEY` and defaulting to `gpt-6-luna-decision`. Each decide run sends one names-only `POST` with `User-Agent: monochange-ci/1.0` (and no `x-opencode-session` header), omitting `always = true` and learned-rule jobs, and evaluates valid per-job `noul` probabilities with `noul >= threshold[rigor]` (falling back per job to the workspace graph on invalid or missing `noul`).

```toml
[ci.model]
provider = "opencode-go-decision"
name = "gpt-6-luna-decision"

[ci.model.thresholds]
lenient = 0.70
balanced = 0.50
strict = 0.30
pedantic = 0.05
```

The built-in thresholds (`0.70` / `0.50` / `0.30` / `0.05`) are provisional and untuned; they will change after a held-out evaluation on a fresh scenario set, so pin `[ci.model.thresholds]` if you need stable behaviour.

```rust
// before
// let cfg = CiModelProvider { provider: "openrouter".into(), name: None, api_key_env: None, url: None };

// after
let mut cfg = monochange_config::CiModelProvider::new("opencode-go-decision");
cfg.thresholds = Some(monochange_config::DEFAULT_DECISION_THRESHOLDS);
```
