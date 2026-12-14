---
monochange_app: major
---

# Reduce web app binary size, CSS output, and runtime overhead

- Precompile static book assets (`.svg`, `.png`, `.json`) with build-time SHA-256 ETags in `build.rs` and remove runtime `include_dir`, `syntect`, and duplicate markdown rendering from `monochange_app::book`.
- Replace `welds`, `welds-connections`, `typed-builder`, and unused ORM models in `monochange_app_db` with a lightweight `sqlx` migration runner over `_welds_migrations`, and add missing SQLite indexes on `repository_model_links(installation_id)`, `release_jobs(schedule_id)`, and `release_schedules(repository_id)`.
- Remove unused workspace dependencies (`monochange_github`, `monochange_hosting`, `minijinja`, `argon2`), dead files (`wbindgen-externref-xform.js`, `index.html`, unused `AppError` / `ai_analyze_issue`), the stray `@source` directive in `style/input.css`, and 12 unreferenced CSS rules.
- Cache parsed `DecodingKey` values in `OidcVerifier`'s JWKS cache, avoid deep-cloning `FeedbackState` in `console_view`, fix oversized-body handling in `SsrCache`, stop refetching `get_session()` on every pathname navigation in `NavBar`, and extract `MONOCHANGE_WEBSITE_VERSION` at compile time.

The release bundle can be built and measured with:

```text
cargo build --profile dist -p monochange_app
```
