---
monochange_app: fix
monochange_extension: fix
---

# Keep native and extension lockfiles in sync with app releases

Release preparation now updates both clients’ local Cargo packages when the app version changes. It verifies locked resolution before creating the release commit so Android and iOS builds can keep using `cargo test --workspace --lib --locked`.
