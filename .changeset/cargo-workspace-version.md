---
monochange_cargo: fix
---

# Stop adding a version to `[workspace.package]`

A release wrote its version into the `[workspace.package]` table of the root `Cargo.toml` even if that table had no `version`. Repositories that use the table only for shared fields such as `edition` got a line they never asked for. This happened when all released crates of the workspace had the same new version.

```diff
 [workspace.package]
 edition = "2024"
-version = "1.0.1"
```

A `version` that is already in `[workspace.package]` is still updated. If an earlier release added one that no crate inherits with `version.workspace = true`, you can delete it.
