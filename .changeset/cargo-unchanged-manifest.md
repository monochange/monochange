---
monochange_cargo: fix
---

# Report the root `Cargo.toml` as changed only when it changes

The list of changed files in the release manifest and in the body of the release pull request always contained the workspace's root `Cargo.toml`, even when the release left it as it was. Reviewers and scripts were pointed to a change that Git did not have.

For a release of one crate that does not touch the root manifest:

```json
// before
"changed_files": ["Cargo.toml", "crates/api/Cargo.toml"]

// after
"changed_files": ["crates/api/Cargo.toml"]
```

The root manifest is still listed when the release updates its version or its workspace dependencies.
