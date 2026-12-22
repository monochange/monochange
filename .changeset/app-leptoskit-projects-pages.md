---
monochange_app: breaking
monochange_extension: refactor
---

# Render the projects and feedback pages with leptoskit's web runtime, and drop the WASM bundles

`/projects`, the pages below it, and the public feedback portals at `/p/{organization}/{project}` are now HTML built with [`leptoskit_web`](https://docs.rs/leptoskit_web/0.5.1) in `monochange_app::site`. They were the last pages on Leptos. The app no longer depends on Leptos, `leptos_axum`, `leptos_meta`, `leptos_router`, or `server_fn`, and it ships no WASM. A feedback page used to load at least 560 KB of compressed modules before it could answer a click.

- **One build:** `leptoskit build --release --platform web --out <dir>`, run in `app/`, builds the server and the finished, precompressed site. `app/projects/leptoskit.toml` and the script that joined two sites into one are gone. `build:web` still writes to `app/target/site`.
- **Smaller image build:** the `Dockerfile` needs no `wasm32-unknown-unknown` target, Binaryen, or esbuild. The site has no `/pkg/projects` directory.
- **Site directory:** the image sets `LEPTOSKIT_SITE_ROOT`. The server still reads `LEPTOS_SITE_ROOT` and `LEPTOS_SITE_ADDR` when the new names are missing, so an environment written for an older image keeps working.
- **Forms have routes:** each form of these pages posts to a route beside its page, and the answer is a whole page or a `303` redirect. `editor.js` adds the formatting buttons, the preview, and the similar requests to the feedback form.
- **Reads for the clients stay:** the native apps and the extension still call the five addresses in `monochange_shared::api::READ_PATHS`, such as `/api/list_organizations` and `/api/project_overview`. The other generated `/api/…` addresses served only the website's own pages, and are gone.

**Migration for Rust code that uses the old pages:** `monochange_app::{app, components, frontend}`, `monochange_projects::{color_mode, components, error, pages}`, and the crates `monochange_projects_web` and `monochange_rpc_macros` are gone, with the `ssr` and `hydrate` features that chose between the server and the browser. Load the site before you build the router:

```rust
// Before
let router = build_router(&state, leptos_options, rate_limit);

// After
let assets = Arc::new(StaticAssets::load(&site_root));
let router = build_router(&state, rate_limit, assets);
```

- The functions in `monochange_projects::server_fns` take the state and the person who asks, and return `Refusal`. Call `portal_vote(&state, member, …)` where `portal_vote(…)` used to read both from the request.
- The bundle addresses in `monochange_shared::routing`, `is_projects_path`, and `cross_surface_target` are gone. Every link is an ordinary link now. The browser extension builds against the smaller crate and needs no change.
