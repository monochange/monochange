---
monochange_cargo: fix
---

# Distinguish additive Rust declarations from breaking changes

Cargo analysis now suggests a minor bump when a public struct or enum gains only `schemars::JsonSchema`, including through `#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]`. Adding a unit variant with a fresh explicit code to a non-exhaustive `#[repr(u32)]` enum also qualifies when every existing variant keeps its explicit code and position relative to the others.

Renaming `pub fn validate(_fields: &[String])` to `pub fn validate(fields: &[String])` now suggests a patch. Callers still pass the same arguments. Changing a parameter type, removing a derive or changing an existing error code still calls for a major bump.

Editing only the message in `#[error("...")]` on an enum deriving `thiserror::Error` with no generic type parameters now suggests a patch. Review snapshots and callers that match the displayed message. Changes to variants or `#[from]` conversions still receive separate compatibility checks.
