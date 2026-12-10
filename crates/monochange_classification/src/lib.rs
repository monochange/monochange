#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]

//! <!-- {=monochangeClassificationCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_classification` owns the compatibility-finding types and report contract produced by `monochange change classify`.
//!
//! Reach for this crate when you need to deserialize, inspect, validate, or produce release-aware change classification reports and CLI surface findings.
//!
//! ## Why use it?
//!
//! - separate the published classification report contract from analyzer execution
//! - represent both pull-request findings and release-interval floors with explicit confidence, coverage, and evidence references
//! - version the classification schema independently through `SCHEMA_VERSION` and committed JSON Schema assets under `schemas/`
//!
//! ## Best for
//!
//! - consuming `monochange change classify --format json` output in CI, GitHub Actions, or AI agents
//! - implementing new compatibility analyzers or CLI surface diff checks
//! - validating classification artifacts against `classification.schema.json`
//!
//! ## Public entry points
//!
//! - `SCHEMA_VERSION` exposes the current classification schema version text
//! - `ChangeClassificationReport` models the top-level report contract
//! - `cli_surface` maps `monochange_snapshot` command-surface diffs into classification findings
//! - `schema::classification_report` generates the JSON Schema when the `schema` feature is enabled
//! <!-- {/monochangeClassificationCrateDocs} -->
#![allow(unstable_features)]
#![cfg_attr(test, allow(unused_imports, unused_qualifications))]
#![feature(coverage_attribute)]

/// Raw classification schema version text embedded at compile time from the
/// `SCHEMA_VERSION` file.
pub const SCHEMA_VERSION: &str = include_str!("../SCHEMA_VERSION").trim_ascii_end();

pub mod cli_surface;
#[cfg(feature = "schema")]
pub mod schema;

mod classification;

pub use classification::*;
