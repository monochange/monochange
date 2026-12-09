#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]

//! <!-- {=monochangeSchemaCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_schema` owns durable JSON wire contracts for `monochange` artifacts that are embedded in git history or written to disk for configuration and automation.
//!
//! Reach for this crate when you need to render, validate, or normalize public artifact versions (`monochange.toml`, `.monochange/overrides.toml`, and release records) without depending on the release planner.
//!
//! ## Why use it?
//!
//! - keep durable wire schemas separate from internal Rust structs
//! - parse and format schema versions in the public `major.minor` format written as `schema_version`
//! - validate commit-embedded and file-backed release records before deserializing into domain types
//!
//! ## Version policy
//!
//! The crate package version and durable artifact schema version are intentionally independent:
//!
//! - `CURRENT_SCHEMA_VERSION_TEXT` declares the active `major.minor` wire contract version.
//! - Patch releases of this crate do not change a durable `schema_version` value.
//! - Breaking wire contract changes advance `major.minor` and ship committed JSON Schema assets under `schemas/`.
//!
//! ## Public schema assets
//!
//! Moving aliases are published with the documentation site:
//!
//! - <https://monochange.github.io/monochange/schemas/release-record.schema.json>
//! - <https://monochange.github.io/monochange/schemas/monochange.schema.json>
//! - <https://monochange.github.io/monochange/schemas/overrides.schema.json>
//!
//! ## Example
//!
//! ```rust
//! use monochange_schema::CURRENT_SCHEMA_VERSION_TEXT;
//! use monochange_schema::release_record;
//! use serde_json::json;
//!
//! let durable = release_record::render_current_value(json!({
//!     "schema_version": 1,
//!     "kind": release_record::KIND,
//!     "created_at": "2026-04-06T12:00:00Z",
//!     "command": "release-pr",
//!     "release_targets": [],
//!     "released_packages": [],
//!     "changed_files": []
//! }))?;
//!
//! assert_eq!(durable["schema_version"], CURRENT_SCHEMA_VERSION_TEXT);
//! assert!(durable.get("v").is_none());
//! # Ok::<(), monochange_schema::SchemaError>(())
//! ```
//!
//! ## Scope
//!
//! - `SchemaVersion` parsing and rendering
//! - `release_record` durable wire validation and normalization helpers
//! - committed JSON Schema assets under `schemas/`
//! <!-- {/monochangeSchemaCrateDocs} -->

use std::fmt;
use std::str::FromStr;

use serde::Serialize;
use serde::Serializer;
use serde_json::Value;
use thiserror::Error;

/// Raw schema version text embedded at compile time from the `SCHEMA_VERSION` file.
///
/// Validated to `major.minor` format by [`current_schema_version`].
pub const CURRENT_SCHEMA_VERSION_TEXT: &str = include_str!("../SCHEMA_VERSION").trim_ascii_end();

mod migrations;

/// A durable schema version written as `major.minor`.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct SchemaVersion {
	major: u64,
	minor: u64,
}

impl SchemaVersion {
	/// Create a schema version from major and minor components.
	#[must_use]
	pub const fn new(major: u64, minor: u64) -> Self {
		Self { major, minor }
	}

	/// Major component.
	#[must_use]
	pub const fn major(self) -> u64 {
		self.major
	}

	/// Minor component.
	#[must_use]
	pub const fn minor(self) -> u64 {
		self.minor
	}

	/// Derive a schema version from a semantic package version string.
	pub fn from_package_version(package_version: &str) -> Result<Self, SchemaVersionParseError> {
		let (major, remainder) = package_version
			.split_once('.')
			.ok_or(SchemaVersionParseError::MissingMinor)?;
		let (minor, patch) = remainder
			.split_once('.')
			.ok_or(SchemaVersionParseError::MissingPatch)?;

		if patch.is_empty()
			|| patch.contains('.')
			|| !patch.chars().all(|character| character.is_ascii_digit())
		{
			return Err(SchemaVersionParseError::InvalidPatch(patch.to_string()));
		}
		let major = parse_component(major, SchemaVersionParseError::InvalidMajor)?;
		let minor = parse_component(minor, SchemaVersionParseError::InvalidMinor)?;
		Ok(Self { major, minor })
	}
}

impl fmt::Display for SchemaVersion {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(formatter, "{}.{}", self.major, self.minor)
	}
}

impl FromStr for SchemaVersion {
	type Err = SchemaVersionParseError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		let (major, minor) = value
			.split_once('.')
			.ok_or(SchemaVersionParseError::MissingSeparator)?;

		if minor.contains('.') {
			return Err(SchemaVersionParseError::TooManyComponents);
		}

		let major = parse_component(major, SchemaVersionParseError::InvalidMajor)?;
		let minor = parse_component(minor, SchemaVersionParseError::InvalidMinor)?;
		Ok(Self { major, minor })
	}
}

impl Serialize for SchemaVersion {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: Serializer,
	{
		serializer.serialize_str(&self.to_string())
	}
}

fn parse_component(
	component: &str,
	make_error: fn(String) -> SchemaVersionParseError,
) -> Result<u64, SchemaVersionParseError> {
	if component.is_empty()
		|| !component
			.chars()
			.all(|character| character.is_ascii_digit())
	{
		return Err(make_error(component.to_string()));
	}
	component
		.parse::<u64>()
		.map_err(|_| make_error(component.to_string()))
}

/// Return the current durable schema version.
pub fn current_schema_version() -> Result<SchemaVersion, SchemaVersionParseError> {
	SchemaVersion::from_str(CURRENT_SCHEMA_VERSION_TEXT)
}

fn current_schema_version_for_error() -> SchemaVersion {
	current_schema_version().unwrap_or_else(|_| SchemaVersion::new(0, 0))
}

/// Errors while parsing `major.minor` schema versions.
#[derive(Debug, Clone, Eq, Error, PartialEq)]
pub enum SchemaVersionParseError {
	/// Version text did not contain a `.` separator.
	#[error("missing `.` separator")]
	MissingSeparator,
	/// Package version text did not contain a major component.
	#[error("missing major component")]
	MissingMajor,
	/// Package version text did not contain a minor component.
	#[error("missing minor component")]
	MissingMinor,
	/// Package version text did not contain a patch component.
	#[error("missing patch component")]
	MissingPatch,
	/// Version text had more than major/minor components.
	#[error("expected exactly major.minor")]
	TooManyComponents,
	/// Major component was not a non-negative integer.
	#[error("invalid major component `{0}`")]
	InvalidMajor(String),
	/// Minor component was not a non-negative integer.
	#[error("invalid minor component `{0}`")]
	InvalidMinor(String),
	/// Patch component was not a non-negative integer.
	#[error("invalid patch component `{0}`")]
	InvalidPatch(String),
}

/// Durable artifact migration error.
#[derive(Debug, Error)]
pub enum SchemaError {
	/// Artifact root was not a JSON object.
	#[error("artifact is not a JSON object")]
	NotObject,
	/// Artifact lacked a kind discriminator.
	#[error("artifact is missing required `kind`")]
	MissingKind,
	/// Artifact kind did not match the expected durable artifact.
	#[error("artifact uses unsupported kind `{actual}`; expected `{expected}`")]
	UnsupportedKind {
		/// Actual kind in the payload.
		actual: String,
		/// Expected artifact kind.
		expected: &'static str,
	},
	/// Artifact lacked the current version field.
	#[error("artifact is missing required schema version field `schema_version`")]
	MissingVersion,
	/// Current `schema_version` field was not a string.
	#[error("artifact schema version field `schema_version` must be a string")]
	NonStringVersion,
	/// Current `v` field could not be parsed.
	#[error("artifact uses invalid schema version `{version}`: {source}")]
	InvalidVersion {
		/// Invalid version text.
		version: String,
		/// Parse failure.
		source: SchemaVersionParseError,
	},
	/// Configured current schema version could not be parsed.
	#[error("current schema version `{version}` is invalid: {source}")]
	InvalidCurrentVersion {
		/// Invalid current schema version text.
		version: &'static str,
		/// Parse failure.
		source: SchemaVersionParseError,
	},
	/// Artifact used a schema version newer than this binary can read.
	#[error(
		"artifact uses unsupported schema version `{actual}`; current supported version is `{current}`"
	)]
	UnsupportedVersion {
		/// Version found in the payload.
		actual: String,
		/// Current supported version.
		current: SchemaVersion,
	},
	/// Artifact has no explicit migration path to the current schema version.
	#[error("artifact `{artifact}` has no migration path from schema version `{from}` to `{to}`")]
	MissingMigrationPath {
		/// Durable artifact kind.
		artifact: &'static str,
		/// Version found in the payload.
		from: SchemaVersion,
		/// Current supported version.
		to: SchemaVersion,
	},
	/// JSON conversion failure.
	#[error("artifact json error: {0}")]
	Json(#[from] serde_json::Error),
}

fn object_mut(value: &mut Value) -> Result<&mut serde_json::Map<String, Value>, SchemaError> {
	value.as_object_mut().ok_or(SchemaError::NotObject)
}

fn validate_kind(
	object: &serde_json::Map<String, Value>,
	expected: &'static str,
) -> Result<(), SchemaError> {
	let actual = object
		.get("kind")
		.and_then(Value::as_str)
		.ok_or(SchemaError::MissingKind)?;

	if actual != expected {
		return Err(SchemaError::UnsupportedKind {
			actual: actual.to_string(),
			expected,
		});
	}

	Ok(())
}

fn parse_current_version(value: &Value) -> Result<SchemaVersion, SchemaError> {
	let version = value.as_str().ok_or(SchemaError::NonStringVersion)?;
	SchemaVersion::from_str(version).map_err(|source| {
		SchemaError::InvalidVersion {
			version: version.to_string(),
			source,
		}
	})
}

/// Release-record durable artifact support.
pub mod release_record {
	use serde_json::Value;

	use crate::CURRENT_SCHEMA_VERSION_TEXT;
	use crate::SchemaError;
	use crate::SchemaVersion;
	use crate::current_schema_version_for_error;
	use crate::migrations;
	use crate::object_mut;
	use crate::parse_current_version;
	use crate::validate_kind;

	/// Durable artifact kind for commit-embedded release records.
	pub const KIND: &str = "monochange.releaseRecord";
	pub(crate) const SCHEMA_VERSION_FIELD: &str = "schema_version";
	pub(crate) const LEGACY_SCHEMA_VERSION_FIELD: &str = "schemaVersion";
	pub(crate) const LEGACY_VERSION_FIELD: &str = "v";

	/// Return the current release-record schema version.
	pub fn current_version() -> Result<SchemaVersion, SchemaError> {
		Ok(current_schema_version_for_error())
	}

	/// Render the current deterministic populated release-record artifact.
	#[must_use]
	pub fn current_populated_artifact_json() -> String {
		populated_artifact_json(CURRENT_SCHEMA_VERSION_TEXT)
	}

	/// Render a deterministic populated release-record artifact for a schema version.
	#[must_use]
	pub fn populated_artifact_json(version: &str) -> String {
		let release_version = format!("{version}.0");
		let tag_name = format!("v{release_version}");
		let schema_tag_name = format!("monochange_schema/v{release_version}");
		let artifact = serde_json::json!({
			"schema_version": version,
			"kind": KIND,
			"created_at": "2026-01-01T00:00:00Z",
			"command": "monochange release --commit",
			"version": release_version.as_str(),
			"versions": {
				"main": release_version.as_str(),
				"monochange_schema": release_version.as_str()
			},
			"release_targets": [
				{
					"id": "main",
					"kind": "group",
					"version": release_version.as_str(),
					"version_format": "primary",
					"tag": true,
					"release": true,
					"tag_name": tag_name.as_str(),
					"members": ["monochange", "monochange_core"]
				},
				{
					"id": "monochange_schema",
					"kind": "package",
					"version": release_version.as_str(),
					"version_format": "namespaced",
					"tag": false,
					"release": false,
					"tag_name": schema_tag_name.as_str(),
					"members": []
				}
			],
			"released_packages": ["monochange", "monochange_core", "monochange_schema"],
			"changed_files": [
				"Cargo.toml",
				"crates/monochange_schema/Cargo.toml",
				"crates/monochange_schema/schemas/artifacts/current/release-record/01.json"
			],
			"updated_changelogs": ["changelog.md"],
			"deleted_changesets": [".changeset/release-record-schema-compat.md"],
			"changesets": [
				{
					"path": ".changeset/release-record-schema-compat.md",
					"summary": "Keep release record schema compatibility checks stable",
					"details": "Generated release-record artifact fixtures are parsed through the same migration path as commit-embedded records.",
					"targets": [
						{
							"id": "monochange_schema",
							"kind": "package",
							"bump": "major",
							"origin": "frontmatter",
							"evidence_refs": ["crates/monochange_schema/src/lib.rs"],
							"change_type": "fix",
							"caused_by": ["release-record-schema-compat"]
						}
					]
				}
			],
			"provider": {
				"kind": "github",
				"owner": "monochange",
				"repo": "monochange",
				"host": "github.com"
			}
		});
		serde_json::to_string_pretty(&artifact)
			.unwrap_or_else(|error| panic!("serialize release-record artifact fixture: {error}"))
	}

	/// Convert a release-record JSON value into the current durable wire shape.
	///
	/// This is intended for rendering new artifacts from existing in-memory domain
	/// structs. It writes `schema_version` and removes legacy `schemaVersion`/`v`.
	pub fn render_current_value(mut value: Value) -> Result<Value, SchemaError> {
		let object = object_mut(&mut value)?;
		validate_kind(object, KIND)?;
		migrations::normalize_release_record_shape(&mut value)?;
		migrations::remove_top_level_field(&mut value, LEGACY_SCHEMA_VERSION_FIELD)?;
		migrations::remove_top_level_field(&mut value, LEGACY_VERSION_FIELD)?;
		let object = object_mut(&mut value)?;
		object.insert(
			SCHEMA_VERSION_FIELD.to_string(),
			Value::String(CURRENT_SCHEMA_VERSION_TEXT.to_string()),
		);
		Ok(value)
	}

	/// Validate a release-record JSON value against the current durable wire shape.
	///
	/// Release records are embedded in git commits and must remain readable by
	/// newer monochange binaries after schema upgrades. Older `schema_version`, `schemaVersion`,
	/// or `v` values must traverse explicit migration edges; missing edges fail instead
	/// of silently accepting older records. Future versions still fail so older
	/// binaries do not silently misread newer data. Legacy `v` fields are accepted
	/// as a compatibility bridge.
	pub fn migrate_value(mut value: Value) -> Result<Value, SchemaError> {
		let object = object_mut(&mut value)?;
		validate_kind(object, KIND)?;
		let version_value = object
			.get(SCHEMA_VERSION_FIELD)
			.or_else(|| object.get(LEGACY_SCHEMA_VERSION_FIELD))
			.or_else(|| object.get(LEGACY_VERSION_FIELD))
			.ok_or(SchemaError::MissingVersion)?;
		let version = parse_current_version(version_value)?;
		let current = current_version()?;

		if version > current {
			return Err(SchemaError::UnsupportedVersion {
				actual: version.to_string(),
				current,
			});
		}

		migrations::apply_release_record_edges(&mut value, version, current)?;
		migrations::normalize_release_record_shape(&mut value)?;

		migrations::remove_top_level_field(&mut value, LEGACY_SCHEMA_VERSION_FIELD)?;
		migrations::remove_top_level_field(&mut value, LEGACY_VERSION_FIELD)?;
		let object = object_mut(&mut value)?;
		object.insert(
			SCHEMA_VERSION_FIELD.to_string(),
			Value::String(CURRENT_SCHEMA_VERSION_TEXT.to_string()),
		);
		Ok(value)
	}
}

/// Configuration schema artifact support.
pub mod config {
	/// Render a deterministic populated workspace-configuration artifact.
	#[must_use]
	pub fn populated_artifact_json() -> String {
		let artifact = serde_json::json!({
			"source": {
				"owner": "monochange",
				"repo": "monochange",
				"provider": "github"
			}
		});
		serde_json::to_string_pretty(&artifact)
			.unwrap_or_else(|error| panic!("serialize config artifact fixture: {error}"))
	}
}

/// Branch-level `.monochange/overrides.toml` schema artifact support.
pub mod overrides {
	/// Render a deterministic populated overrides-configuration artifact.
	#[must_use]
	pub fn populated_artifact_json() -> String {
		let artifact = serde_json::json!({
			"prerelease": {
				"start_number": 1,
				"branches": ["next", "prerelease/*"]
			},
			"group": {
				"sdk": {
					"prerelease": "beta"
				}
			},
			"package": {
				"core": {
					"prerelease": false
				},
				"experimental": {
					"prerelease": {
						"channel": "rc",
						"base": "planned",
						"publish_packages": false
					}
				}
			}
		});
		serde_json::to_string_pretty(&artifact)
			.unwrap_or_else(|error| panic!("serialize overrides artifact fixture: {error}"))
	}
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
