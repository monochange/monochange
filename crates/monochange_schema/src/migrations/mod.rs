//! Durable artifact migration registry.

mod release_record_0_0_to_0_1;
mod release_record_0_1_to_0_2;
mod release_record_0_2_to_0_3;
mod release_record_0_3_to_0_4;
mod release_record_0_4_to_0_5;
mod release_record_0_5_to_0_6;
mod release_record_0_6_to_0_7;
mod release_record_0_7_to_0_8;

mod release_record_0_10_to_0_11;
mod release_record_0_11_to_0_12;
mod release_record_0_12_to_0_13;
mod release_record_0_8_to_0_9;
mod release_record_0_9_to_0_10;

use serde_json::Value;

use crate::SchemaError;
use crate::SchemaVersion;
use crate::object_mut;
use crate::release_record;

pub(crate) struct MigrationEdge {
	from: SchemaVersion,
	to: SchemaVersion,
	apply: fn(&mut Value) -> Result<(), SchemaError>,
}

const RELEASE_RECORD_EDGES: &[MigrationEdge] = &[
	MigrationEdge {
		from: SchemaVersion::new(0, 0),
		to: SchemaVersion::new(0, 1),
		apply: release_record_0_0_to_0_1::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 1),
		to: SchemaVersion::new(0, 2),
		apply: release_record_0_1_to_0_2::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 2),
		to: SchemaVersion::new(0, 3),
		apply: release_record_0_2_to_0_3::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 3),
		to: SchemaVersion::new(0, 4),
		apply: release_record_0_3_to_0_4::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 4),
		to: SchemaVersion::new(0, 5),
		apply: release_record_0_4_to_0_5::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 5),
		to: SchemaVersion::new(0, 6),
		apply: release_record_0_5_to_0_6::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 6),
		to: SchemaVersion::new(0, 7),
		apply: release_record_0_6_to_0_7::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 7),
		to: SchemaVersion::new(0, 8),
		apply: release_record_0_7_to_0_8::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 8),
		to: SchemaVersion::new(0, 9),
		apply: release_record_0_8_to_0_9::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 9),
		to: SchemaVersion::new(0, 10),
		apply: release_record_0_9_to_0_10::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 10),
		to: SchemaVersion::new(0, 11),
		apply: release_record_0_10_to_0_11::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 11),
		to: SchemaVersion::new(0, 12),
		apply: release_record_0_11_to_0_12::apply,
	},
	MigrationEdge {
		from: SchemaVersion::new(0, 12),
		to: SchemaVersion::new(0, 13),
		apply: release_record_0_12_to_0_13::apply,
	},
];

pub(crate) fn normalize_release_record_shape(value: &mut Value) -> Result<(), SchemaError> {
	release_record_0_3_to_0_4::apply(value)?;
	release_record_0_4_to_0_5::apply(value)?;
	release_record_0_5_to_0_6::apply(value)?;
	release_record_0_6_to_0_7::apply(value)?;
	release_record_0_7_to_0_8::apply(value)?;
	release_record_0_8_to_0_9::apply(value)?;
	release_record_0_9_to_0_10::apply(value)?;
	release_record_0_10_to_0_11::apply(value)?;
	release_record_0_11_to_0_12::apply(value)?;
	release_record_0_12_to_0_13::apply(value)
}

pub(crate) fn apply_release_record_edges(
	value: &mut Value,
	from: SchemaVersion,
	to: SchemaVersion,
) -> Result<(), SchemaError> {
	let mut cursor = from;

	while cursor != to {
		let Some(edge) = release_record_edge_from(cursor) else {
			return Err(missing_release_record_path(cursor, to));
		};

		if edge.to > to {
			return Err(missing_release_record_path(cursor, to));
		}

		(edge.apply)(value)?;
		cursor = edge.to;
	}

	Ok(())
}

fn release_record_edge_from(version: SchemaVersion) -> Option<&'static MigrationEdge> {
	debug_assert_eq!(
		RELEASE_RECORD_EDGES.len(),
		release_record_edge_versions().len()
	);
	RELEASE_RECORD_EDGES
		.iter()
		.find(|edge| edge.from == version)
}

fn missing_release_record_path(from: SchemaVersion, to: SchemaVersion) -> SchemaError {
	SchemaError::MissingMigrationPath {
		artifact: release_record::KIND,
		from,
		to,
	}
}

pub(crate) fn rename_top_level_field(
	value: &mut Value,
	source: &str,
	destination: &str,
) -> Result<(), SchemaError> {
	let object = object_mut(value)?;

	if let Some(field_value) = object.remove(source) {
		object.insert(destination.to_string(), field_value);
	}

	Ok(())
}

pub(crate) fn remove_top_level_field(value: &mut Value, field: &str) -> Result<(), SchemaError> {
	object_mut(value)?.remove(field);
	Ok(())
}

pub(crate) fn release_record_edge_versions() -> &'static [(SchemaVersion, SchemaVersion)] {
	const VERSIONS: &[(SchemaVersion, SchemaVersion)] = &[
		(SchemaVersion::new(0, 0), SchemaVersion::new(0, 1)),
		(SchemaVersion::new(0, 1), SchemaVersion::new(0, 2)),
		(SchemaVersion::new(0, 2), SchemaVersion::new(0, 3)),
		(SchemaVersion::new(0, 3), SchemaVersion::new(0, 4)),
		(SchemaVersion::new(0, 4), SchemaVersion::new(0, 5)),
		(SchemaVersion::new(0, 5), SchemaVersion::new(0, 6)),
		(SchemaVersion::new(0, 6), SchemaVersion::new(0, 7)),
		(SchemaVersion::new(0, 7), SchemaVersion::new(0, 8)),
		(SchemaVersion::new(0, 8), SchemaVersion::new(0, 9)),
		(SchemaVersion::new(0, 9), SchemaVersion::new(0, 10)),
		(SchemaVersion::new(0, 10), SchemaVersion::new(0, 11)),
		(SchemaVersion::new(0, 11), SchemaVersion::new(0, 12)),
		(SchemaVersion::new(0, 12), SchemaVersion::new(0, 13)),
	];
	VERSIONS
}
