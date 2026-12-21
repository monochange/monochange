//! Release records gain optional `cohort` and `handoff_changesets` fields in
//! schema v0.13 to identify named-cohort releases and track generated hand-off
//! changesets written for downstream cohorts.
//!
//! Both fields are optional (`cohort` defaults to `None` and
//! `handoff_changesets` defaults to empty, both omitted when empty), so v0.12
//! payloads migrate unchanged. The edge exists so artifacts created under
//! v0.12 migrate cleanly to current while the published v0.12 contract stays
//! frozen.

use serde_json::Value;

use crate::SchemaError;

/// The `Result` signature matches the migration-edge contract; the v0.13
/// change adds optional fields, so every payload migrates unchanged.
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn apply(_value: &mut Value) -> Result<(), SchemaError> {
	Ok(())
}
