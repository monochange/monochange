---
monochange_app: breaking
monochange_extension: patch
---

# Serve public website routes as zero-WASM SSR and shrink web bundles and server binary

- Add `monochange_shared::routing::is_public_ssr_path` and route cross-boundary links via `cross_surface_target` so public pages (`/`, `/install`, `/pricing`, `/changelog`, `/book`, `/book/*`, `/login`) render pure SSR with a lightweight progressive script (`public-chrome.js`, 100% V8 test coverage) instead of preloading or hydrating WebAssembly.
- Gate `monochange_app::pages::{book, changelog, home, install, pricing}` and `monochange_app::server_fns::{book, releases}` with `#[cfg(not(target_arch = "wasm32"))]` so they are excluded from the browser WASM bundle, reducing `site/` WASM by 636 KB raw (-25.9%) / 264 KB gzip (-26.5%) and the eager website entry (`monochange_app_bg.wasm`) by 78.4 KB raw (-9.4%) / 20.9 KB gzip (-6.4%). Callers targeting `wasm32` should only reference the interactive website modules (`account`, `connect`, `dashboard`).
- Collapse 9 duplicate `<ActionForm>` monomorphizations in `monochange_projects_web`'s feedback console into a shared `ConsoleActionForm` helper (-5.3 KB raw on `split___feedback_console_route_view`).
- Deflate precompiled book sections and static book assets in `monochange_app/build.rs` and inflate lazily on demand via `OnceLock`, shrinking the stripped `monochange_app` server binary by 3.20 MiB (-5.0%) and collapsing generated `compiled_book.rs` from 2.8 MB to 252 bytes.
- Configure size-oriented release profiles (`opt-level = "z"`, strip, `panic = "abort"`) in `app/native/Cargo.toml`, `extension/Cargo.toml`, and `extension/leptoskit.toml` (`optimize = "size"`).
- Refresh `scripts/website-size-baseline.json`, tighten `scripts/website-budgets.json` and `app/leptoskit.toml` (`budget_kib = 270`), and wire `node scripts/website-size.ts check` plus chrome/size Vitest suites into `.github/workflows/app-ci.yml`.

Code importing public page modules from `monochange_app` should gate them to non-`wasm32` targets:

```rust
#[cfg(not(target_arch = "wasm32"))]
use monochange_app::pages::{book, changelog, home, install, pricing};
```
