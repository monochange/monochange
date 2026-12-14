---
monochange_app: fix
monochange_extension: fix
---

# Adopt the published leptoskit 0.5.1 patch

The web app, native guest, browser extension, and managed `leptoskit` CLI now build against the published `0.5.1` release from crates.io. Every direct dependency in the three workspaces and the root `[workspace.metadata.bin]` `leptoskit_cli` pin name `0.5.1`, and all three lockfiles resolve it from the registry.

The `monochange_rpc_macros` adapter keeps publishing the existing Leptos `#[server]` functions to `leptoskit_rpc` 0.5.1's `ServerFn` trait; the file-route map and the native/extension builder screens are unchanged. This is a patch for `monochange_app` and `monochange_extension`.
