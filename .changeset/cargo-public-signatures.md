---
monochange_cargo: fix
---

# Compare Rust public declarations independently of implementation details

When `pub use host::{Host, start};` becomes `pub use host::{Host, start, try_start};`, `cargo/public-api` now reports one addition. Previously it also reported the original group as removed.

Inline module implementation edits, provided trait method bodies, and equivalent type spellings such as `std::io::Error` and `io::Error` with `use std::io;` no longer change the public signature. If only opaque private field types change, review the low-confidence finding for possible effects on layout and auto traits such as `Send` and `Sync`. Explicit representation and public field changes still receive breaking-change checks.

The analyzer now checks public inherent methods declared alongside their public types, including foreign handles exposed through glob exports. It also checks the library root and sibling files before excluding declarations inside unreferenced private modules.
