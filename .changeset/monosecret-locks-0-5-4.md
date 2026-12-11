---
monochange_app: fix
monochange_extension: fix
---

# Refresh the native and extension locks to MonoSecret 0.5.4

`app/native/Cargo.lock` and `extension/Cargo.lock` still resolved MonoSecret 0.5.0 after the leptoskit 0.4.0 upgrade, while `app/Cargo.lock` already resolved 0.5.4 from the app's direct dependency. Both nested workspaces reach MonoSecret only through leptoskit 0.4.0, which requires `0.5.0` with the `client` feature and default features off. The caret requirement allows 0.5.4, and 0.5.4 provides the same `client` feature (`dep:secrecy`), so the lock refresh changes only the version and checksum. No new packages are pulled in.

Verified with `cargo metadata --locked` in app, native, and extension, and `cargo check --locked` for the native host, the native `web` feature on wasm32, and the extension `extension` feature on wasm32.
