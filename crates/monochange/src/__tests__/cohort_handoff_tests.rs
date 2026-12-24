#![allow(clippy::disallowed_methods)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use monochange_core::BumpSeverity;
use monochange_core::ReleaseDecision;
use monochange_core::ReleasePlan;
use monochange_graph::handoff_changeset_file_name;
use semver::Version;
use tempfile::TempDir;

use super::is_canonical_handoff_relative_path;
use super::render_handoff_changeset_markdown;
use super::stable_released_versions;
use super::validate_canonical_handoff_path;
use crate::prepared_release_cache::content_hash;

#[test]
fn prerelease_versions_never_reach_other_cohorts() {
	let decision = |package_id: &str, version: &str| {
		ReleaseDecision {
			package_id: package_id.to_string(),
			trigger_type: "changeset".to_string(),
			recommended_bump: BumpSeverity::Major,
			planned_version: Version::parse(version).ok(),
			group_id: None,
			reasons: Vec::new(),
			upstream_sources: Vec::new(),
			warnings: Vec::new(),
		}
	};
	let plan = ReleasePlan {
		workspace_root: PathBuf::new(),
		decisions: vec![
			decision("api-types", "2.0.0-beta.1"),
			decision("client", "2.0.0"),
		],
		groups: Vec::new(),
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	};

	assert_eq!(
		stable_released_versions(&plan)
			.into_iter()
			.collect::<Vec<_>>(),
		[("client".to_string(), Version::new(2, 0, 0))]
	);
}

#[test]
fn validate_canonical_handoff_path_accepts_only_canonical_generated_names() {
	let canonical = ".changeset/handoff-0123456789abcdef.md";
	let (relative, file_name) =
		validate_canonical_handoff_path(canonical, "backend/v1.1.0", "1234567890abcdef")
			.expect("canonical path should pass");
	assert_eq!(relative, PathBuf::from(canonical));
	assert_eq!(file_name, "handoff-0123456789abcdef.md");
	assert!(is_canonical_handoff_relative_path(&relative));

	for invalid in [
		"",
		".changeset/",
		"Cargo.toml",
		".changeset/feature.md",
		".changeset/handoff-1234.md",
		".changeset/handoff-0123456789ABCDEF.md",
		".changeset/handoff-0123456789abcdeg.md",
		".changeset/sub/handoff-0123456789abcdef.md",
		"../.changeset/handoff-0123456789abcdef.md",
		".changeset/../handoff-0123456789abcdef.md",
		"/.changeset/handoff-0123456789abcdef.md",
		".changeset\\handoff-0123456789abcdef.md",
		"./.changeset/handoff-0123456789abcdef.md",
	] {
		assert!(
			validate_canonical_handoff_path(invalid, "backend/v1.1.0", "1234567890abcdef").is_err(),
			"expected `{invalid}` to be rejected"
		);
		assert!(!is_canonical_handoff_relative_path(std::path::Path::new(
			invalid
		)));
	}
}
