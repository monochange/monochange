---
monochange_app: fix
monochange_extension: fix
---

# Adopt the published leptoskit 0.5.0 release

The web app, native workspace, browser extension, and managed `leptoskit` CLI now build against the published `0.5.0` release from crates.io. The web app keeps its Leptos 0.9 view tree; a small adapter (`monochange_rpc_macros`) publishes each existing Leptos `#[server]` function to `leptoskit_rpc` 0.5's OpenAPI registry, because 0.5 replaced the re-exported Leptos `ServerFn` trait with its own. The adapter records the same `/api/<endpoint>` path, successful output type, JSON error encoder, and default `POST`/JSON protocol, so the existing `#[api]` metadata and generated clients are unchanged.

The native and extension screens moved from the removed `view!` markup to the typed builder API. The file-route map was regenerated with the 0.5 router plugin and still calls each route's `page()`. The web app no longer depends on the unused `leptoskit` facade, and the extension no longer depends on external Leptos. The managed CLI pin in `[workspace.metadata.bin]` is `0.5.0`; `scripts/leptoskit-cli.sh` installs and verifies that release from crates.io.
