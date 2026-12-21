---
monochange_app: patch
---

# Document `--from` for `PublishPackages`

The `PublishPackages` step reference, CLI step guide, and generated configuration schema now describe the optional `from` git ref and its `HEAD` default. The step reads package publication targets from the release record at that commit when no prepared release is present.
