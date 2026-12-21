# Frozen release cuts, multi-stream notes, and conditional CI

This example combines three advanced `monochange` capabilities in one high-velocity Cargo workspace:

1. **Frozen release cuts (`strategy = "cut"`)**: decouples shipping from continuous merges on `main` and syncs release bookkeeping back asynchronously via `monochange/sync-release`.
2. **Multi-stream release notes**: separates developer notes (`core` in `default`) from product JSON release notes (`app` in `user`, rendered via `monochange notes --output user_json --target app`).
3. **Conditional CI gatekeeper (`[ci]`)**: skips unaffected test jobs using the workspace dependency graph while failing safe on errors (`--on-error run-all`).

## Recommended validation flow

```bash
monochange format --check
monochange step validate
monochange check
monochange next --format json
monochange notes --output user_json --target app
monochange preview --diff
monochange ci check --workflow .github/workflows/ci.yml
```
