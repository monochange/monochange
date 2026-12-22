use std::path::PathBuf;

use monochange_core::BumpSeverity;
use monochange_core::ReleaseDecision;
use monochange_core::ReleasePlan;
use semver::Version;

use super::stable_released_versions;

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
