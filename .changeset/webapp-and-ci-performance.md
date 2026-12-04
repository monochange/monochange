---
monochange_app: patch
---

#### Accelerate web app SQLite/API paths and CI/local build times

- **Batched velocity backfills & indexed project lookups (`monochange_app_db`)**: Batch merged-PR velocity backfills inside a single SQLite transaction (`record_merged_pull_requests_batch`, `recent_merged_timestamps_batch`) and switch organization/repository lookups in `projects` to covering-index queries.
- **Pooled HTTP clients, release-cut scan caching & static-asset auth bypass (`monochange_app_api`)**: Reuse a shared non-redirecting `reqwest::Client` across preset AI model proxy/CI-decide calls, parallelize and cache per-repository high-velocity release-cut scans with webhook invalidation, and bypass JWT/SQLite session resolution in `principal_middleware` for static public assets even when browsers send session cookies.
- **Faster CI, Docker, and local Rust builds**: Set `debug = "line-tables-only"` in `[profile.dev]`, drop unused `monochange_app_feedback` from `monochange_integration_tests`, enable ThinLTO on `app/` native release builds, share `rust-cache` keys and pnpm caches across CI jobs, reuse the attested CLI release binary in `publish.yml`, install prebuilt `mdbook` with path filters in `docs-release.yml`, and build `monochange` once in `devenv.nix` lint/fix scripts.
