use std::path::PathBuf;

use monochange_core::BumpSeverity;
use monochange_core::Ecosystem;
use monochange_core::ReleaseDecision;
use monochange_core::ReleasePlan;
use rstest::rstest;
use semver::Version;

use super::constraint_excludes;
use super::stable_released_versions;

#[rstest]
// Cargo: a bare version is a caret range.
#[case::cargo_compatible(Ecosystem::Cargo, "1.0.0", "1.5.0", false)]
#[case::cargo_major(Ecosystem::Cargo, "1.0.0", "2.0.0", true)]
#[case::cargo_unstable_minor(Ecosystem::Cargo, "0.1.0", "0.2.0", true)]
#[case::cargo_exact(Ecosystem::Cargo, "=1.0.0", "1.0.1", true)]
#[case::cargo_wide(Ecosystem::Cargo, ">=1, <3", "2.0.0", false)]
// npm: a bare version is exact, and alternatives widen a range.
#[case::npm_caret(Ecosystem::Npm, "^1.0.0", "1.5.0", false)]
#[case::npm_caret_major(Ecosystem::Npm, "^1.0.0", "2.0.0", true)]
#[case::npm_exact(Ecosystem::Npm, "1.0.0", "1.0.1", true)]
#[case::npm_same_exact(Ecosystem::Npm, "1.0.1", "1.0.1", false)]
#[case::npm_wildcard_minor(Ecosystem::Npm, "1.x", "1.5.0", false)]
#[case::npm_wildcard_major(Ecosystem::Npm, "1.x", "2.0.0", true)]
#[case::npm_alternative(Ecosystem::Npm, "^1.0.0 || ^2.0.0", "2.1.0", false)]
#[case::npm_no_alternative(Ecosystem::Npm, "^1.0.0 || ^2.0.0", "3.0.0", true)]
#[case::npm_spaced_bounds(Ecosystem::Npm, ">= 1.0.0 < 3.0.0", "2.0.0", false)]
#[case::npm_outside_spaced_bounds(Ecosystem::Npm, ">= 1.0.0 < 2.0.0", "2.0.0", true)]
#[case::npm_outside_bounds(Ecosystem::Npm, ">=1.0.0 <2.0.0", "2.0.0", true)]
#[case::npm_any(Ecosystem::Npm, "*", "2.0.0", false)]
#[case::npm_empty(Ecosystem::Npm, "", "2.0.0", false)]
#[case::deno_caret(Ecosystem::Deno, "^1.0.0", "2.0.0", true)]
#[case::dart_caret(Ecosystem::Dart, "^1.0.0", "2.0.0", true)]
#[case::dart_bounds(Ecosystem::Dart, ">=1.0.0 <3.0.0", "2.0.0", false)]
// Python: commas join specifiers.
#[case::python_minimum(Ecosystem::Python, ">=1.0.0", "2.0.0", false)]
#[case::python_bounds(Ecosystem::Python, ">=1.0,<2", "2.0.0", true)]
#[case::python_pinned(Ecosystem::Python, "==1.0.0", "1.0.1", true)]
#[case::python_pinned_wildcard(Ecosystem::Python, "==1.*", "1.5.0", false)]
#[case::python_compatible_patch(Ecosystem::Python, "~=1.4.2", "1.4.9", false)]
#[case::python_compatible_patch_minor(Ecosystem::Python, "~=1.4.2", "1.5.0", true)]
#[case::python_compatible_minor(Ecosystem::Python, "~=0.4", "0.9.0", false)]
#[case::python_compatible_minor_major(Ecosystem::Python, "~=0.4", "1.0.0", true)]
// Go: a requirement is a minimum within one major version.
#[case::go_newer(Ecosystem::Go, "v1.0.0", "1.5.0", false)]
#[case::go_major(Ecosystem::Go, "v1.0.0", "2.0.0", true)]
// Anything that is not a version range is left for a person to judge.
#[case::npm_tag(Ecosystem::Npm, "latest", "2.0.0", false)]
#[case::npm_path(Ecosystem::Npm, "file:../api", "2.0.0", false)]
#[case::npm_hyphen(Ecosystem::Npm, "1.0.0 - 1.9.0", "2.0.0", false)]
#[case::npm_partly_readable(Ecosystem::Npm, "^1.0.0 || latest", "2.0.0", false)]
#[case::npm_dangling_operator(Ecosystem::Npm, "^1.0.0 <", "2.0.0", false)]
#[case::deno_specifier(Ecosystem::Deno, "jsr:@acme/api@^1.0.0", "2.0.0", false)]
#[case::dart_path(Ecosystem::Dart, "path: ../api", "2.0.0", false)]
#[case::dart_any(Ecosystem::Dart, "any", "2.0.0", false)]
#[case::go_replacement(Ecosystem::Go, "main", "2.0.0", false)]
fn constraint_excludes_only_readable_ranges_without_the_version(
	#[case] ecosystem: Ecosystem,
	#[case] constraint: &str,
	#[case] version: &str,
	#[case] excluded: bool,
) {
	let version = Version::parse(version).unwrap_or_else(|error| panic!("version: {error}"));

	assert_eq!(
		constraint_excludes(ecosystem, constraint, &version),
		excluded
	);
}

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
