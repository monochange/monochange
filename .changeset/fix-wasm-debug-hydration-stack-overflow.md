---
monochange_app: fix
---

# Prevent debug WASM hydration from overflowing the 1 MiB shadow stack

Debug web builds (`leptoskit dev` and `build:web` without `--release`) previously trapped during client hydration with `RuntimeError: memory access out of bounds` on every route in both the website (`monochange_app`) and projects (`monochange_projects_web`) browser entries. Because `tachys` implements `RenderHtml::hydrate_async` as unboxed async state machines across nested static view tuples, unoptimized (`opt-level = 0`) frames from `wasm-bindgen`'s `future_to_promise` through `hydrate_from_async` into `NavBar` accumulated more than the default 1 MiB (`1,048,576` B) shadow stack and underflowed `__stack_pointer`, leaving global 0 corrupted for all subsequent WASM calls.

`NavBar` in `monochange_projects` now erases its view tree at the component boundary with `.into_any()` (heap-boxing its `hydrate_async` future), and both browser `hydrate()` entrypoints (`monochange_app` and `monochange_projects_web`) wrap `leptos::mount::hydrate_from_async(...)` in `Box::pin(...)` so the outer `wasm-bindgen` async wrapper frames no longer carry the root view future on the shadow stack. This keeps the default 1 MiB shadow stack and initial linear memory footprint unchanged, shrinks the largest debug shadow stack frames from `209.4 KiB` / `195.0 KiB` to `50.5 KiB` / `44.5 KiB` (and release frames from `94.2 KiB` / `86.7 KiB` to `9.9 KiB` / `6.4 KiB`), and adds a unit test (`navbar_erases_its_view_type_at_the_component_boundary`) to catch regressions.
