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
use super::validate_generated_handoff_changeset;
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

#[test]
fn validate_generated_handoff_changeset_round_trips_generator_and_rejects_forgeries() {
	let tempdir = TempDir::new().expect("tempdir");
	let root = tempdir.path();
	std::fs::write(
		root.join("monochange.toml"),
		r#"[package.api]
path = "crates/api"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.admin]
path = "crates/admin"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[group.frontend_group]
packages = ["web", "admin"]

[cohort.backend]
members = ["api"]

[cohort.frontend]
members = ["frontend_group"]
cross_cohort_bumps = "handoff"

[cohort.sdk]
members = ["sdk"]
cross_cohort_bumps = "handoff"
"#,
	)
	.expect("write config");
	for (dir, name) in [
		("crates/api", "api"),
		("crates/web", "web"),
		("crates/admin", "admin"),
		("crates/sdk", "sdk"),
	] {
		std::fs::create_dir_all(root.join(dir).join("src")).expect("mkdir");
		std::fs::write(
			root.join(dir).join("Cargo.toml"),
			format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
		)
		.expect("write Cargo.toml");
		std::fs::write(root.join(dir).join("src/lib.rs"), "").expect("write lib.rs");
	}
	std::fs::write(
		root.join("Cargo.toml"),
		"[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
	)
	.expect("write workspace Cargo.toml");

	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let discovery = crate::workspace_ops::discover_release_workspace(root, &loaded.configuration)
		.expect("discover");
	let context = monochange_config::build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&discovery.packages,
		&loaded.cohorts,
	);

	// 1. Canonical multi-dependent + multi-ancestor handoff passes validation.
	let dependents = BTreeSet::from(["web", "admin"]);
	let caused_by = vec!["api".to_string(), "sdk".to_string()];
	let (file_name, contents) = render_handoff_changeset_markdown(
		&loaded.configuration,
		&dependents,
		&caused_by,
		"api",
		&Version::new(1, 1, 0),
	)
	.expect("render");
	let rel = PathBuf::from(".changeset").join(&file_name);
	let parsed = validate_generated_handoff_changeset(
		root,
		&loaded.configuration,
		&rel,
		&file_name,
		&contents,
		&context,
	)
	.expect("canonical handoff should validate");
	assert_eq!(parsed.targets.len(), 2);
	assert_eq!(parsed.summary.as_deref(), Some("Updated `api` to 1.1.0"));

	// 2. Hash mismatch against filename fails clearly.
	let hash_err = validate_generated_handoff_changeset(
		root,
		&loaded.configuration,
		&PathBuf::from(".changeset/handoff-0000000000000000.md"),
		"handoff-0000000000000000.md",
		&contents,
		&context,
	)
	.expect_err("hash mismatch must fail")
	.to_string();
	assert!(
		hash_err.contains("content hash does not match"),
		"{hash_err}"
	);

	// 3. Forged or non-canonical contents whose filename hash matches the bytes
	//    still fail with precise diagnostics.
	let forged_cases = [
		(
			"major bump instead of patch",
			"---\nweb:\n  bump: major\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"contains non-canonical target metadata for `web`",
		),
		(
			"explicit version on target",
			"---\nweb:\n  bump: patch\n  version: 1.0.1\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"contains non-canonical target metadata for `web`",
		),
		(
			"change type with patch bump",
			"---\nweb:\n  bump: patch\n  type: fix\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"contains non-canonical target metadata for `web`",
		),
		(
			"change type inferring patch bump",
			"---\nweb:\n  type: fix\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"contains non-canonical target metadata for `web`",
		),
		(
			"extra body details",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n\nExtra details.\n",
			"does not match canonical generated handoff format",
		),
		(
			"missing caused_by",
			"---\nweb: patch\n---\n\n# Updated `api` to 1.1.0\n",
			"is missing `caused_by` metadata",
		),
		(
			"mismatched caused_by across targets",
			"---\nadmin:\n  bump: patch\n  caused_by:\n    - sdk\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"contains non-canonical target metadata for `web`",
		),
		(
			"wrong summary",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Arbitrary heading\n",
			"does not match canonical summary `# Updated `api` to <version>`",
		),
		(
			"prerelease version",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0-alpha.1\n",
			"must not reference prerelease version `1.1.0-alpha.1`",
		),
		(
			"non-semver version",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to not-a-version\n",
			"has invalid release version `not-a-version`",
		),
		(
			"group target instead of package",
			"---\nfrontend_group:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"contains non-canonical target metadata for `frontend_group`",
		),
		(
			"unknown package target",
			"---\nghost:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"references unknown package or group `ghost`",
		),
		(
			"cross-cohort mixed targets",
			"---\nsdk:\n  bump: patch\n  caused_by:\n    - api\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"multiple release cohorts",
		),
		(
			"re-render mismatch from extra blank line",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n\n# Updated `api` to 1.1.0\n",
			"does not match canonical generated handoff contents",
		),
		(
			"re-render mismatch from missing trailing newline",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0",
			"does not match canonical generated handoff contents",
		),
		(
			"re-render mismatch from unsorted targets",
			"---\nweb:\n  bump: patch\n  caused_by:\n    - api\nadmin:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
			"does not match canonical generated handoff contents",
		),
	];

	for (label, forged_contents, expected_diagnostic) in forged_cases {
		let forged_name = handoff_changeset_file_name(content_hash(forged_contents.as_bytes()));
		let forged_rel = PathBuf::from(".changeset").join(&forged_name);
		let err = validate_generated_handoff_changeset(
			root,
			&loaded.configuration,
			&forged_rel,
			&forged_name,
			forged_contents,
			&context,
		)
		.expect_err(&format!("expected forged case `{label}` to be rejected"))
		.to_string();
		assert!(
			err.contains(expected_diagnostic),
			"forged case `{label}` expected diagnostic `{expected_diagnostic}`, got `{err}`"
		);
	}
}
