//! Schema v0.12 adds per-package/per-group `prerelease` overrides,
//! `start_number`, and the versioned `.monochange/overrides.toml` schema
//! (`overrides.schema.json`).
//!
//! Release records are unchanged in wire shape, so v0.11 payloads migrate
//! unchanged. The edge exists so artifacts created under v0.11 migrate cleanly
//! to current while published v0.11 contracts remain frozen.

use serde_json::Value;

use crate::SchemaError;

/// The `Result` signature matches the migration-edge contract; the v0.12
/// change adds config and overrides schema surface without altering release
/// records, so every payload migrates unchanged.
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn apply(_value: &mut Value) -> Result<(), SchemaError> {
	Ok(())
}
