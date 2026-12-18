//! JSON Schema generation for the classification report.

use schemars::Schema;

use crate::classification::ChangeClassificationReport;

/// Generate the JSON Schema for the `monochange change classify` report.
pub fn classification_report() -> Schema {
	schemars::schema_for!(ChangeClassificationReport)
}

// The report always emits this key, including when its value is null.
pub(crate) fn declared_bump(generator: &mut schemars::SchemaGenerator) -> Schema {
	generator.subschema_for::<Option<monochange_core::BumpSeverity>>()
}
