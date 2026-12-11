---
monochange_app: fix
monochange_extension: fix
---

# Adopt the published leptoskit 0.4.0 and MonoSecret 0.5.4 releases

The web app, native workspace, browser extension, and the managed `leptoskit` CLI now build against the published `0.4.0` release (upstream tag `v0.4.0`, commit `53bc831f18612affb2723f5b810f136eda4e94e8`) from crates.io instead of the immutably pinned Git revision `fa3d29f8e8c837b19f92f1e9a95f699803543767`. Every direct dependency in the three workspaces and the root CLI pin name the same version, and all three lockfiles resolve it from the registry.

Before:

```toml
# Cargo.toml [workspace.metadata.bin]
leptoskit_cli = { version = "0.3.0", git = "https://github.com/leptoskit/leptoskit", rev = "fa3d29f8e8c837b19f92f1e9a95f699803543767", locked = true, bins = ["leptoskit"] }
```

After:

```toml
# Cargo.toml [workspace.metadata.bin]
leptoskit_cli = { version = "0.4.0", locked = true, bins = ["leptoskit"] }
```

`scripts/leptoskit-cli.sh` now proves registry provenance instead of a Git revision: every `leptoskit*` package in `app/Cargo.lock`, `app/native/Cargo.lock`, and `extension/Cargo.lock` must resolve from crates.io at the pinned version, and a cached `.bin` install is reused only when cargo's install manifest names `leptoskit_cli <version> (registry+https://github.com/rust-lang/crates.io-index)` and owns the `leptoskit` binary. The Docker image installs and verifies the same pinned release. `wasm-bindgen` stays at `=0.2.129`, the version embedded in the new CLI's `wasm-bindgen-cli-support`.

The app's own MonoSecret dependency moves from `0.3.5` to the published `0.5.4` release, so one MonoSecret version serves both the app and leptoskit's dependency instead of resolving two copies. `declare_secrets!`, `Config::try_from`, and `Resolved<T>` keep their existing shapes; the secret-loading tests exercise the manifest and provider routing against the new release.
