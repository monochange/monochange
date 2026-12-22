mod prop_tests;

use std::collections::BTreeMap;
use std::path::PathBuf;

use monochange_core::BumpSeverity;
use monochange_core::ChangeSignal;
use monochange_core::DependencyEdge;
use monochange_core::DependencyKind;
use monochange_core::DependencySourceKind;
use monochange_core::Ecosystem;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use monochange_core::VersionGroup;
use monochange_core::cohort::CrossCohortBumps;
use rstest::rstest;
use semver::Version;

use crate::CohortReleasePlan;
use crate::NormalizedGraph;
use crate::build_release_plan;

fn package(id: &str, version: Version) -> PackageRecord {
	let manifest_path = PathBuf::from(id.replace(':', "/")).join("manifest");
	let mut package = PackageRecord::new(
		Ecosystem::Cargo,
		id.to_string(),
		manifest_path,
		PathBuf::from("fixtures/mixed"),
		Some(version),
		PublishState::Public,
	);
	package.id = id.to_string();
	package
}

fn edge(from: &str, to: &str) -> DependencyEdge {
	DependencyEdge {
		from_package_id: from.to_string(),
		to_package_id: to.to_string(),
		dependency_kind: DependencyKind::Runtime,
		source_kind: DependencySourceKind::Manifest,
		version_constraint: None,
		is_optional: false,
		is_direct: true,
		source_field: None,
	}
}

#[test]
fn transitive_dependents_handles_cycles_without_looping_forever() {
	let packages = [
		package("a", Version::new(1, 0, 0)),
		package("b", Version::new(1, 0, 0)),
	];
	let edges = [edge("a", "b"), edge("b", "a")];
	let graph = NormalizedGraph::new(&packages, &edges);

	let dependents = graph.transitive_dependents("a");
	assert!(dependents.contains("b"));
	assert_eq!(dependents.len(), 2);
}

#[test]
fn build_release_plan_propagates_explicit_member_versions_to_group_version() {
	let mut core = package("cargo:core", Version::new(1, 0, 0));
	core.version_group_id = Some("sdk".to_string());
	let mut web = package("npm:web", Version::new(1, 0, 0));
	web.version_group_id = Some("sdk".to_string());
	let version_group = VersionGroup {
		group_id: "sdk".to_string(),
		display_name: "sdk".to_string(),
		members: vec![core.id.clone(), web.id.clone()],
		member_max_bumps: BTreeMap::new(),
		mismatch_detected: false,
	};
	let plan = build_release_plan(
		PathBuf::from("fixtures/mixed").as_path(),
		&[core.clone(), web.clone()],
		&[],
		&[version_group],
		&[ChangeSignal {
			package_id: core.id.clone(),
			requested_bump: Some(BumpSeverity::Major),
			explicit_version: Some(Version::new(2, 0, 0)),
			change_origin: "direct-change".to_string(),
			evidence_refs: Vec::new(),
			notes: Some("promote sdk".to_string()),
			details: None,
			change_type: None,
			caused_by: Vec::new(),
			source_path: PathBuf::from(".changeset/group-pin.md"),
		}],
		&[],
		BumpSeverity::Patch,
		&BTreeMap::new(),
		false,
	)
	.unwrap_or_else(|error| panic!("release plan: {error}"));

	let group = plan
		.groups
		.first()
		.unwrap_or_else(|| panic!("expected one group"));
	assert_eq!(group.planned_version, Some(Version::new(2, 0, 0)));
	assert!(
		plan.decisions
			.iter()
			.all(|decision| decision.planned_version == Some(Version::new(2, 0, 0)))
	);
}

#[test]
fn build_release_plan_uses_highest_conflicting_explicit_version_with_warning() {
	let packages = vec![package("cargo:core", Version::new(1, 0, 0))];
	let plan = build_release_plan(
		PathBuf::from("fixtures/cargo").as_path(),
		&packages,
		&[],
		&[],
		&[
			ChangeSignal {
				package_id: "cargo:core".to_string(),
				requested_bump: Some(BumpSeverity::Minor),
				explicit_version: Some(Version::new(1, 1, 0)),
				change_origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				notes: Some("first pin".to_string()),
				details: None,
				change_type: None,
				caused_by: Vec::new(),
				source_path: PathBuf::from(".changeset/001-first.md"),
			},
			ChangeSignal {
				package_id: "cargo:core".to_string(),
				requested_bump: Some(BumpSeverity::Major),
				explicit_version: Some(Version::new(2, 0, 0)),
				change_origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				notes: Some("second pin".to_string()),
				details: None,
				change_type: None,
				caused_by: Vec::new(),
				source_path: PathBuf::from(".changeset/002-second.md"),
			},
		],
		&[],
		BumpSeverity::Patch,
		&BTreeMap::new(),
		false,
	)
	.unwrap_or_else(|error| panic!("release plan: {error}"));

	let decision = plan
		.decisions
		.first()
		.unwrap_or_else(|| panic!("expected one decision"));
	let warning = plan
		.warnings
		.first()
		.unwrap_or_else(|| panic!("expected one warning"));
	assert_eq!(decision.planned_version, Some(Version::new(2, 0, 0)));
	assert_eq!(plan.warnings.len(), 1);
	insta::assert_snapshot!(
		"build_release_plan_conflicting_explicit_versions_warning",
		warning
	);
}

#[test]
fn build_release_plan_suppresses_matching_dependency_propagation_when_caused_by_references_group() {
	let mut core = package("cargo:core", Version::new(1, 0, 0));
	core.version_group_id = Some("sdk".to_string());
	let mut util = package("cargo:util", Version::new(1, 0, 0));
	util.version_group_id = Some("sdk".to_string());
	let packages = vec![
		core.clone(),
		util.clone(),
		package("cargo:app", Version::new(1, 0, 0)),
	];
	let version_group = VersionGroup {
		group_id: "sdk".to_string(),
		display_name: "sdk".to_string(),
		members: vec![core.id.clone(), util.id.clone()],
		member_max_bumps: BTreeMap::new(),
		mismatch_detected: false,
	};
	let plan = build_release_plan(
		PathBuf::from("fixtures/cargo").as_path(),
		&packages,
		&[edge("cargo:app", "cargo:core")],
		&[version_group],
		&[
			ChangeSignal {
				package_id: core.id.clone(),
				requested_bump: Some(BumpSeverity::Minor),
				explicit_version: None,
				change_origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				notes: Some("core feature".to_string()),
				details: None,
				change_type: None,
				caused_by: Vec::new(),
				source_path: PathBuf::from(".changeset/core.md"),
			},
			ChangeSignal {
				package_id: "cargo:app".to_string(),
				requested_bump: Some(BumpSeverity::None),
				explicit_version: None,
				change_origin: "direct-change".to_string(),
				evidence_refs: Vec::new(),
				notes: Some("dependency-only follow-up".to_string()),
				details: None,
				change_type: None,
				caused_by: vec!["sdk".to_string()],
				source_path: PathBuf::from(".changeset/app.md"),
			},
		],
		&[],
		BumpSeverity::Patch,
		&BTreeMap::new(),
		false,
	)
	.unwrap_or_else(|error| panic!("release plan: {error}"));

	let app = plan
		.decisions
		.iter()
		.find(|decision| decision.package_id == "cargo:app")
		.unwrap_or_else(|| panic!("expected app decision"));
	assert_eq!(app.recommended_bump, BumpSeverity::None);
	assert_eq!(app.trigger_type, "direct-change");
	assert_eq!(
		app.upstream_sources,
		vec!["cargo:core".to_string(), "cargo:util".to_string()]
	);
}

fn signal(package_id: &str, bump: BumpSeverity, caused_by: &[&str]) -> ChangeSignal {
	ChangeSignal {
		package_id: package_id.to_string(),
		requested_bump: Some(bump),
		explicit_version: None,
		change_origin: "direct-change".to_string(),
		evidence_refs: Vec::new(),
		notes: None,
		details: None,
		change_type: None,
		caused_by: caused_by.iter().map(ToString::to_string).collect(),
		source_path: PathBuf::from(".changeset/change.md"),
	}
}

/// Four Cargo packages: `api` and `worker` release in `backend`, `sdk` in
/// `sdk`, and `docs` has no entry, so it belongs to `default`.
struct CohortWorkspace {
	edges: Vec<DependencyEdge>,
	groups: Vec<VersionGroup>,
	policies: BTreeMap<String, CrossCohortBumps>,
	parent_bump: BumpSeverity,
}

impl CohortWorkspace {
	fn new(edges: &[(&str, &str)]) -> Self {
		Self {
			edges: edges.iter().map(|(from, to)| edge(from, to)).collect(),
			groups: Vec::new(),
			policies: BTreeMap::new(),
			parent_bump: BumpSeverity::Patch,
		}
	}

	fn with_policy(mut self, cohort: &str, policy: CrossCohortBumps) -> Self {
		self.policies.insert(cohort.to_string(), policy);
		self
	}

	fn plan(&self, signals: &[ChangeSignal]) -> MonochangeResult<CohortReleasePlan> {
		let packages = ["cargo:api", "cargo:docs", "cargo:sdk", "cargo:worker"].map(|id| {
			let mut package = package(id, Version::new(1, 0, 0));
			package.version_group_id = self
				.groups
				.iter()
				.find(|group| group.members.iter().any(|member| member == id))
				.map(|group| group.group_id.clone());
			package
		});
		let package_cohorts = [
			("cargo:api", "backend"),
			("cargo:worker", "backend"),
			("cargo:sdk", "sdk"),
		]
		.map(|(id, cohort)| (id.to_string(), cohort.to_string()))
		.into();
		let package_labels = packages
			.iter()
			.map(|package| (package.id.clone(), package.id.replace("cargo:", "")))
			.collect();

		crate::build_release_plan_for_cohort(
			PathBuf::from("fixtures/cargo").as_path(),
			&packages,
			&self.edges,
			&self.groups,
			signals,
			&[],
			self.parent_bump,
			&BTreeMap::new(),
			false,
			&crate::CohortPropagationScope {
				package_cohorts: &package_cohorts,
				package_labels: &package_labels,
				cross_cohort_bumps: &self.policies,
			},
		)
	}
}

fn released(planned: &CohortReleasePlan) -> Vec<&str> {
	planned
		.plan
		.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
		.map(|decision| decision.package_id.as_str())
		.collect()
}

fn handoffs(planned: &CohortReleasePlan) -> Vec<(&str, &str)> {
	planned
		.handoffs
		.iter()
		.map(|handoff| {
			(
				handoff.source_package_id.as_str(),
				handoff.dependent_package_id.as_str(),
			)
		})
		.collect()
}

#[test]
fn cohort_plan_bumps_dependents_only_inside_the_cohort() {
	let planned = CohortWorkspace::new(&[
		("cargo:worker", "cargo:api"),
		("cargo:sdk", "cargo:api"),
		("cargo:docs", "cargo:sdk"),
	])
	.plan(&[signal("cargo:api", BumpSeverity::Minor, &[])])
	.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(released(&planned), ["cargo:api", "cargo:worker"]);
	// `docs` depends on `sdk`, which does not release yet.
	assert_eq!(handoffs(&planned), [("cargo:api", "cargo:sdk")]);
}

#[rstest]
#[case::unset_named_cohort(None, true)]
#[case::handoff(Some(CrossCohortBumps::Handoff), true)]
#[case::ignore(Some(CrossCohortBumps::Ignore), false)]
fn cohort_plan_follows_the_consuming_cohort_policy(
	#[case] policy: Option<CrossCohortBumps>,
	#[case] hands_off: bool,
) {
	let mut workspace = CohortWorkspace::new(&[("cargo:sdk", "cargo:api")])
		// The releasing cohort's own policy has no say.
		.with_policy("backend", CrossCohortBumps::Error);

	if let Some(policy) = policy {
		workspace = workspace.with_policy("sdk", policy);
	}

	let planned = workspace
		.plan(&[signal("cargo:api", BumpSeverity::Major, &[])])
		.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(released(&planned), ["cargo:api"]);
	assert_eq!(!planned.handoffs.is_empty(), hands_off);
}

#[test]
fn cohort_plan_reports_every_blocked_edge_with_a_resolution() {
	let error = CohortWorkspace::new(&[
		("cargo:sdk", "cargo:worker"),
		("cargo:sdk", "cargo:api"),
		("cargo:worker", "cargo:api"),
		("cargo:docs", "cargo:api"),
	])
	.with_policy("sdk", CrossCohortBumps::Error)
	.plan(&[signal("cargo:api", BumpSeverity::Minor, &[])])
	.expect_err("an `error` cohort must block the release");

	insta::assert_snapshot!(error.to_string());
}

#[test]
fn cohort_plan_ignores_boundaries_no_bump_reaches() {
	let mut workspace =
		CohortWorkspace::new(&[("cargo:sdk", "cargo:api"), ("cargo:docs", "cargo:worker")])
			.with_policy("sdk", CrossCohortBumps::Error);
	let blocked_package_unchanged = workspace
		.plan(&[signal("cargo:worker", BumpSeverity::Minor, &[])])
		.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(
		handoffs(&blocked_package_unchanged),
		[("cargo:worker", "cargo:docs")]
	);

	workspace.parent_bump = BumpSeverity::None;
	let not_propagating = workspace
		.plan(&[signal("cargo:api", BumpSeverity::Major, &[])])
		.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(released(&not_propagating), ["cargo:api"]);
	assert_eq!(handoffs(&not_propagating), []);
}

#[test]
fn cohort_plan_hands_off_each_dependency_once() {
	let planned = CohortWorkspace::new(&[
		("cargo:sdk", "cargo:worker"),
		("cargo:sdk", "cargo:api"),
		("cargo:sdk", "cargo:api"),
		("cargo:worker", "cargo:api"),
	])
	.plan(&[
		signal("cargo:api", BumpSeverity::Patch, &[]),
		signal("cargo:api", BumpSeverity::Minor, &[]),
	])
	.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(
		handoffs(&planned),
		[("cargo:api", "cargo:sdk"), ("cargo:worker", "cargo:sdk")]
	);
}

#[test]
fn cohort_plan_releases_groups_whole_and_hands_off_every_member() {
	let mut workspace = CohortWorkspace::new(&[("cargo:sdk", "cargo:worker")]);
	workspace.groups = vec![VersionGroup {
		group_id: "server".to_string(),
		display_name: "server".to_string(),
		members: vec!["cargo:api".to_string(), "cargo:worker".to_string()],
		mismatch_detected: false,
		member_max_bumps: BTreeMap::new(),
	}];
	let planned = workspace
		.plan(&[signal("cargo:api", BumpSeverity::Minor, &[])])
		.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(released(&planned), ["cargo:api", "cargo:worker"]);
	assert_eq!(handoffs(&planned), [("cargo:worker", "cargo:sdk")]);
}

#[rstest]
#[case::by_label(&[("cargo:sdk", &["api"][..])], false)]
#[case::by_record_id(&[("cargo:sdk", &["cargo:api"][..])], false)]
#[case::own_change_too(&[("cargo:sdk", &["api"][..]), ("cargo:sdk", &[][..])], true)]
#[case::another_cause(&[("cargo:sdk", &["docs"][..])], true)]
#[case::several_causes(&[("cargo:sdk", &["api", "docs"][..])], true)]
fn cohort_plan_does_not_hand_a_release_back_to_its_only_cause(
	#[case] signals: &[(&str, &[&str])],
	#[case] hands_off: bool,
) {
	// `api` and `sdk` depend on each other across the cohort boundary.
	let signals = signals
		.iter()
		.map(|(package_id, caused_by)| signal(package_id, BumpSeverity::Patch, caused_by))
		.collect::<Vec<_>>();
	let planned = CohortWorkspace::new(&[("cargo:sdk", "cargo:api"), ("cargo:api", "cargo:sdk")])
		.plan(&signals)
		.unwrap_or_else(|error| panic!("cohort plan: {error}"));

	assert_eq!(released(&planned), ["cargo:sdk"]);
	assert_eq!(!planned.handoffs.is_empty(), hands_off);
}
