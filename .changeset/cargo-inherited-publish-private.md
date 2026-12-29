---
monochange: fix
monochange_cargo: fix
---

# Treat Cargo packages that inherit `publish = false` as private

`monochange check` reported `cargo/unlisted-package-private` for Cargo packages that `cargo metadata` already lists as private, and `--fix` replaced their inherited setting with a literal `publish = false`. Cargo discovery recognized only a literal `publish = false` and treated packages inheriting the value from the workspace root as public:

```toml
# Cargo.toml
[workspace.package]
publish = false

# crates/app/Cargo.toml
[package]
name = "app"
publish.workspace = true # or publish = { workspace = true }
```

Discovery now resolves `publish.workspace = true` against the root's `[workspace.package]` table, including a root package that inherits from its own workspace. Those packages are private everywhere monochange reads Cargo publish state: manifest lints, publish planning, and cohort checks. A publishable crate that depends on one of them is now reported by `cargo/publishable-dependencies`, matching an explicit `publish = false`.

Explicit `publish` values keep their meaning. A package with no `publish` field, or one inheriting a value its workspace does not declare, stays public and is still reported when it is not listed in `monochange.toml`.
