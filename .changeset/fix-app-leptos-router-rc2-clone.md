---
monochange_app: patch
---

# Derive `Clone` on `LazyRoute` types for `leptos_router` 0.9.0-rc2

`leptos_router 0.9.0-rc2` added a `Clone` supertrait bound to `leptos_router::LazyRoute`.

- Derives `Clone` on all 15 `LazyRoute` route structs across `monochange_projects_web` and `monochange_app`.
- Updates `app/Cargo.lock` to the `leptos 0.9.0-rc2` crate family so CI and release PR builds validate cleanly against the latest compatible crates.io release.
