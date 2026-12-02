---
monochange_config: patch
monochange_schema: patch
monochange_app: patch
---

# Replace provisional CI threshold wording with held-out check results

The `opencode-go-decision` threshold documentation in `monochange_config`, the generated `monochange.schema.json` schemas, and the configuration guide no longer describe the built-in `noul` defaults (`0.70` / `0.50` / `0.30` / `0.05`) as provisional or untuned. The docs now record that these defaults were checked post hoc against a 20-scenario held-out set with no missed must-run jobs at `balanced`, `strict`, or `pedantic` (with `lenient` not covered and a tuned flat `0.65` vector rejected), link to `evals/ci-gatekeeper/report-decision-v2.md`, recommend the default model `gpt-6-luna-decision`, and keep the advice to pin `[ci.model.thresholds]` for stable behaviour.
