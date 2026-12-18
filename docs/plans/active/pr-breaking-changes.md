# Reconcile breaking changes with pull request intent

Implementation is in review. The classification contract lives in `crates/monochange_classification/src/classification.rs`.

1. Reproduce the missing declaration when `--head` names a different checkout and pin the JSON shape in tests.
2. Derive one entry per effective breaking package. Intersect the decision's supporting IDs with net pull request findings. Read declarations from the same Git tree as the comparison.
3. Use the same result for Rust callers, serialization, MCP and human guidance. Keep validation opt-in and leave affected-packages policy unchanged.
4. Generate classification schema 0.5 and snapshots, update the reference and add developer release notes.
5. Verify with the classification tests, `cargo_api_classification`, the MCP parity test, versioned schema checks, changeset validation, release preview and `coverage:patch` against `origin/main`.

## Decisions

- Computing `breaking_changes` keeps public Rust struct literals and older report inputs valid. The array is required in new output, even for a skipped run.
- A clean merge uses the base and synthetic candidate for inventory. On conflict, the source comparison avoids attributing base-only changes to the pull request.
- A pre-1.0 minor component increase can satisfy a semantic major. The release preview resolves the classification crate's major changeset to version 0.5.0.
