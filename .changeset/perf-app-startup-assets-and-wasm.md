---
monochange_app: major
monochange_extension: patch
---

# Speed up web app cold startup, asset delivery, SSR caching, and WASM bundle size

Adds compile-time book and search-index pre-rendering (`app/crates/monochange_app/build.rs`), parallelized in-memory static asset caching (`monochange_app::static_assets::StaticAssets`) with precompressed `.br`/`.gz` negotiation and `ETag`/`If-Modified-Since` 304 handling, anonymous public-route SSR response caching (`monochange_app::ssr_cache::SsrCache`), and `build_router_with_assets` so server startup overlaps route discovery and asset preloading with database initialization.

Also slims both browser WASM bundles via `app/.cargo/config.toml` (`-Zlocation-detail=none`, `-Zfmt-debug=none`), `#[lazy_route]` home splitting, moving server-only dependencies (`leptoskit_rpc`, `chrono`, `tracing`, `url`, `schemars`) under `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]` and removing `leptoskit_rpc/web` from the `hydrate` feature, splitting `monochange_shared::client_types`, subsetting critical fonts, optimizing PNGs and `.ico` compression, and caching GitHub App RSA keys/JWTs and feedback CORS origin lookups while parallelizing organization repository verification.
