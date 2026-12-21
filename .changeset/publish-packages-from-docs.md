---
monochange_app: patch
---

# Document `--from` for `PublishPackages`

The `PublishPackages` step reference, CLI step guide, and generated configuration schema now describe the optional `from` git ref, its `HEAD` default, and that it selects the release record without checking out source. They also document that a real publish with an explicit `from` requires the current checkout to match the selected revision and fails closed before registry contact otherwise.
