#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeGraphCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_graph` turns normalized workspace data into release decisions.
//!
//! Reach for this crate when you already have discovered packages, dependency edges, configuration, and change signals and need to calculate propagated bumps, synchronized version groups, and final release-plan output.
//!
//! ## Why use it?
//!
//! - calculate release impact across direct and transitive dependents
//! - keep version groups synchronized during planning
//! - produce one deterministic release plan from normalized input data
//!
//! ## Best for
//!
//! - embedding release-planning logic in custom automation or other tools
//! - computing the exact set of packages that need to move after a change
//! - separating planning logic from ecosystem-specific discovery code
//!
//! ## Public entry points
//!
//! - `NormalizedGraph` builds adjacency and reverse-dependency views over package data
//! - `build_release_plan(workspace_root, packages, dependency_edges, version_groups, change_signals, compatibility_evidence, default_parent_bump, bump_propagations, strict_version_conflicts)` computes the release plan, honoring per-package and per-group `bump_propagation` declarations (most-specific-first: package beats group beats defaults)
//!
//! ## Responsibilities
//!
//! - build reverse dependency views
//! - propagate release impact across direct and transitive dependents
//! - synchronize version groups
//! - calculate planned group versions
//! <!-- {/monochangeGraphCrateDocs} -->
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::path::Path;
use std::path::PathBuf;

use monochange_core::BumpPropagation;
use monochange_core::BumpSeverity;
use monochange_core::ChangeSignal;
use monochange_core::CompatibilityAssessment;
use monochange_core::DependencyEdge;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::PlannedVersionGroup;
use monochange_core::ReleaseDecision;
use monochange_core::ReleasePlan;
use monochange_core::VersionGroup;
use monochange_core::cohort::CrossCohortBumps;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_semver::direct_release_severity;
use monochange_semver::propagated_release_severity;
use semver::Version;

/// Reverse-dependency graph over discovered packages.
///
/// `NormalizedGraph` borrows string slices from the input `PackageRecord` and
/// `DependencyEdge` slices. It must be consumed (queried and dropped) before
/// the input data goes out of scope. If you need to store the graph across
/// async boundaries or function returns, clone the relevant data first.
#[derive(Debug, Clone)]
pub struct NormalizedGraph<'a> {
	package_ids: BTreeSet<&'a str>,
	reverse_edges: BTreeMap<&'a str, BTreeSet<&'a str>>,
}

#[derive(Debug, Clone)]
struct DecisionState {
	severity: BumpSeverity,
	trigger_type: &'static str,
	reasons: BTreeSet<String>,
	upstream_sources: BTreeSet<String>,
	warnings: Vec<String>,
}

impl Default for DecisionState {
	fn default() -> Self {
		Self {
			severity: BumpSeverity::None,
			trigger_type: "none",
			reasons: BTreeSet::new(),
			upstream_sources: BTreeSet::new(),
			warnings: Vec::new(),
		}
	}
}

impl<'a> NormalizedGraph<'a> {
	/// Build a reverse-dependency graph from discovered packages and edges.
	#[must_use]
	pub fn new(packages: &'a [PackageRecord], dependency_edges: &'a [DependencyEdge]) -> Self {
		let mut reverse_edges = BTreeMap::<&'a str, BTreeSet<&'a str>>::new();
		let package_ids = packages.iter().map(|package| package.id.as_str()).collect();

		for edge in dependency_edges {
			reverse_edges
				.entry(&edge.to_package_id)
				.or_default()
				.insert(&edge.from_package_id);
		}

		Self {
			package_ids,
			reverse_edges,
		}
	}

	/// Return the packages that directly depend on `package_id`.
	#[must_use]
	pub fn direct_dependents(&self, package_id: &str) -> Vec<&'a str> {
		self.reverse_edges
			.get(package_id)
			.map(|set| set.iter().copied().collect())
			.unwrap_or_default()
	}

	/// Return the transitive dependent closure for `package_id`.
	#[must_use]
	pub fn transitive_dependents(&self, package_id: &str) -> BTreeSet<&'a str> {
		let mut discovered = BTreeSet::new();
		let mut queue: VecDeque<&str> = VecDeque::from([package_id]);

		while let Some(current) = queue.pop_front() {
			if let Some(dependents) = self.reverse_edges.get(current) {
				for &dependent in dependents {
					if discovered.insert(dependent) {
						queue.push_back(dependent);
					}
				}
			}
		}

		discovered
	}

	/// Return `true` when the graph contains `package_id`.
	#[must_use]
	pub fn contains(&self, package_id: &str) -> bool {
		self.package_ids.contains(package_id)
	}
}

#[allow(clippy::too_many_arguments)]
#[tracing::instrument(skip_all)]
/// Compute a release plan from normalized packages, changes, and compatibility evidence.
#[must_use = "the release plan result must be checked"]
pub fn build_release_plan(
	workspace_root: &Path,
	packages: &[PackageRecord],
	dependency_edges: &[DependencyEdge],
	version_groups: &[VersionGroup],
	change_signals: &[ChangeSignal],
	compatibility_evidence: &[CompatibilityAssessment],
	default_parent_bump: BumpSeverity,
	bump_propagations: &BTreeMap<String, BumpPropagation>,
	strict_version_conflicts: bool,
) -> MonochangeResult<ReleasePlan> {
	build_release_plan_inner(
		workspace_root,
		packages,
		dependency_edges,
		version_groups,
		change_signals,
		compatibility_evidence,
		default_parent_bump,
		bump_propagations,
		strict_version_conflicts,
		None,
	)
	.map(|planned| planned.plan)
}

/// Cohort ownership and consumer policies that keep dependency propagation
/// inside a single release cohort.
#[derive(Debug, Clone)]
pub struct CohortPropagationScope<'a> {
	/// Map from discovered package record id to owning cohort id. Packages
	/// without an entry belong to the `default` cohort.
	pub package_cohorts: &'a BTreeMap<String, String>,
	/// Optional human-readable label (such as configured package id) per
	/// discovered package record id for actionable edge diagnostics.
	pub package_labels: &'a BTreeMap<String, String>,
	/// `cross_cohort_bumps` policy per consuming cohort id. Cohorts without an
	/// entry, including `default`, use [`CrossCohortBumps::Handoff`].
	pub cross_cohort_bumps: &'a BTreeMap<String, CrossCohortBumps>,
}

impl CohortPropagationScope<'_> {
	fn cohort(&self, package_id: &str) -> &str {
		self.package_cohorts
			.get(package_id)
			.map_or(DEFAULT_COHORT_ID, String::as_str)
	}

	fn label<'a>(&'a self, package_id: &'a str) -> &'a str {
		self.package_labels
			.get(package_id)
			.map_or(package_id, String::as_str)
	}

	fn crosses_cohorts(&self, source_package_id: &str, dependent_package_id: &str) -> bool {
		self.cohort(source_package_id) != self.cohort(dependent_package_id)
	}

	fn policy(&self, cohort_id: &str) -> CrossCohortBumps {
		self.cross_cohort_bumps
			.get(cohort_id)
			.copied()
			.unwrap_or_default()
	}
}

/// A propagated bump that stopped at a cohort boundary and is handed to the
/// consuming cohort instead of releasing the dependent package now.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct CohortHandoff {
	/// Record id of the package releasing in the planned cohort.
	pub source_package_id: String,
	/// Record id of the package in another cohort that depends on it.
	pub dependent_package_id: String,
}

/// Release plan of one cohort plus the bumps it hands to other cohorts.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CohortReleasePlan {
	/// Release plan that never bumps a package outside the source cohorts.
	pub plan: ReleasePlan,
	/// Sorted, duplicate-free hand-offs to consuming cohorts.
	pub handoffs: Vec<CohortHandoff>,
}

#[allow(clippy::too_many_arguments)]
#[tracing::instrument(skip_all)]
/// Compute a release plan that keeps propagated bumps inside each cohort.
///
/// A bump that would cross into another cohort follows the consuming cohort's
/// `cross_cohort_bumps` policy: `handoff` reports it in
/// [`CohortReleasePlan::handoffs`], `ignore` drops it, and `error` fails.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] naming every dependency edge into a
/// cohort whose policy is `error`, or any error [`build_release_plan`] returns.
#[must_use = "the release plan result must be checked"]
pub fn build_release_plan_for_cohort(
	workspace_root: &Path,
	packages: &[PackageRecord],
	dependency_edges: &[DependencyEdge],
	version_groups: &[VersionGroup],
	change_signals: &[ChangeSignal],
	compatibility_evidence: &[CompatibilityAssessment],
	default_parent_bump: BumpSeverity,
	bump_propagations: &BTreeMap<String, BumpPropagation>,
	strict_version_conflicts: bool,
	cohort_scope: &CohortPropagationScope<'_>,
) -> MonochangeResult<CohortReleasePlan> {
	build_release_plan_inner(
		workspace_root,
		packages,
		dependency_edges,
		version_groups,
		change_signals,
		compatibility_evidence,
		default_parent_bump,
		bump_propagations,
		strict_version_conflicts,
		Some(cohort_scope),
	)
}

#[allow(clippy::too_many_arguments)]
fn build_release_plan_inner(
	workspace_root: &Path,
	packages: &[PackageRecord],
	dependency_edges: &[DependencyEdge],
	version_groups: &[VersionGroup],
	change_signals: &[ChangeSignal],
	compatibility_evidence: &[CompatibilityAssessment],
	default_parent_bump: BumpSeverity,
	bump_propagations: &BTreeMap<String, BumpPropagation>,
	strict_version_conflicts: bool,
	cohort_scope: Option<&CohortPropagationScope<'_>>,
) -> MonochangeResult<CohortReleasePlan> {
	let graph = NormalizedGraph::new(packages, dependency_edges);
	let package_by_id = packages
		.iter()
		.map(|package| (package.id.as_str(), package))
		.collect::<BTreeMap<_, _>>();
	let group_by_id = version_groups
		.iter()
		.map(|group| (group.group_id.as_str(), group))
		.collect::<BTreeMap<_, _>>();

	let mut strongest_assessment_by_package: std::collections::HashMap<
		&str,
		&CompatibilityAssessment,
	> = std::collections::HashMap::new();
	for assessment in compatibility_evidence {
		strongest_assessment_by_package
			.entry(assessment.package_id.as_str())
			.and_modify(|current| {
				if assessment.severity >= current.severity {
					*current = assessment;
				}
			})
			.or_insert(assessment);
	}

	let (explicit_package_versions, explicit_group_versions, warnings) = resolve_explicit_versions(
		&package_by_id,
		&group_by_id,
		change_signals,
		strict_version_conflicts,
	)?;
	let propagation_suppression =
		build_propagation_suppression(change_signals, &package_by_id, &group_by_id);

	let mut states = packages
		.iter()
		.map(|package| (package.id.as_str(), DecisionState::default()))
		.collect::<BTreeMap<&str, _>>();
	let mut queue: VecDeque<&str> = VecDeque::new();

	// Process all change signals to establish initial decisions.
	for change_signal in change_signals {
		let assessment = strongest_assessment_by_package
			.get(change_signal.package_id.as_str())
			.copied();
		let direct_severity = direct_release_severity(change_signal.requested_bump, assessment);
		let reason = change_signal
			.notes
			.as_deref()
			.unwrap_or("explicit change input");
		let upstream_sources =
			resolved_upstream_sources(change_signal, &package_by_id, &group_by_id);

		apply_decision(
			&mut states,
			&mut queue,
			&change_signal.package_id,
			direct_severity,
			"direct-change",
			reason,
			&upstream_sources,
		);
	}

	// Propagate decisions through the dependency graph.
	while let Some(source_package_id) = queue.pop_front() {
		let Some(source_severity) = states.get(source_package_id).map(|state| state.severity)
		else {
			continue;
		};

		if !source_severity.is_release() {
			continue;
		}

		let source_assessment = strongest_assessment_by_package
			.get(source_package_id)
			.copied();
		let declaration = bump_propagations.get(source_package_id);
		let propagated_severity = propagated_release_severity(
			default_parent_bump,
			declaration,
			source_severity,
			source_assessment,
		);

		let dependents = propagated_severity
			.is_release()
			.then(|| graph.reverse_edges.get(source_package_id))
			.flatten();
		let group = package_by_id
			.get(source_package_id)
			.and_then(|package| package.version_group_id.as_deref())
			.and_then(|group_id| group_by_id.get(group_id).copied());

		if dependents.is_none() && group.is_none() {
			continue;
		}

		let upstream_sources = states
			.get(source_package_id)
			.map(|state| state.upstream_sources.clone())
			.unwrap_or_default();

		if let Some(dependents) = dependents {
			let mut reason: Option<String> = None;
			for &dependent_id in dependents {
				if cohort_scope
					.is_some_and(|scope| scope.crosses_cohorts(source_package_id, dependent_id))
				{
					continue;
				}

				if propagation_is_suppressed(
					dependent_id,
					&upstream_sources,
					&propagation_suppression,
				) {
					continue;
				}

				let reason =
					reason.get_or_insert_with(|| format!("depends on `{source_package_id}`"));
				apply_decision(
					&mut states,
					&mut queue,
					dependent_id,
					propagated_severity,
					"transitive-dependency",
					reason,
					&upstream_sources,
				);
			}
		}

		let Some(group) = group else {
			continue;
		};
		let group_id = group.group_id.as_str();

		let group_max = group
			.members
			.iter()
			.map(|member| {
				states.get(member.as_str()).map_or_else(
					|| {
						tracing::warn!(
							"version group `{group_id}` member `{member}` was not found in discovered packages"
						);
						BumpSeverity::None
					},
					|state| cap_member_bump(group, member, state.severity),
				)
			})
			.max()
			.unwrap_or(BumpSeverity::None);

		if group_max.is_release() {
			let reason = format!("shares version group `{group_id}`");

			for member_id in &group.members {
				apply_decision(
					&mut states,
					&mut queue,
					member_id,
					group_max,
					"version-group-synchronization",
					&reason,
					&upstream_sources,
				);
			}
		}
	}

	let handoffs = match cohort_scope {
		Some(scope) => {
			resolve_cross_cohort_bumps(scope, &graph, change_signals, |source_package_id| {
				let severity = states
					.get(source_package_id)
					.map_or(BumpSeverity::None, |state| state.severity);

				severity.is_release()
					&& propagated_release_severity(
						default_parent_bump,
						bump_propagations.get(source_package_id),
						severity,
						strongest_assessment_by_package
							.get(source_package_id)
							.copied(),
					)
					.is_release()
			})?
		}
		None => Vec::new(),
	};

	let planned_groups = version_groups
		.iter()
		.filter_map(|group| planned_group(group, &package_by_id, &states, &explicit_group_versions))
		.collect::<Vec<_>>();
	let planned_group_by_id: BTreeMap<&str, &PlannedVersionGroup> = planned_groups
		.iter()
		.map(|group| (group.group_id.as_str(), group))
		.collect();

	let decisions = packages
		.iter()
		.map(|package| {
			let state = states.remove(package.id.as_str()).unwrap_or_default();
			let planned_version = package.version_group_id.as_deref().and_then(|group_id| {
				planned_group_by_id
					.get(group_id)
					.and_then(|group| group.planned_version.clone())
			});
			let standalone_planned_version =
				if planned_version.is_none() && state.severity.is_release() {
					explicit_package_versions
						.get(&package.id)
						.cloned()
						.or_else(|| {
							package
								.current_version
								.as_ref()
								.map(|version| state.severity.apply_to_version(version))
						})
				} else {
					None
				};

			ReleaseDecision {
				package_id: package.id.clone(),
				trigger_type: state.trigger_type.to_string(),
				recommended_bump: state.severity,
				planned_version: planned_version.or(standalone_planned_version),
				group_id: package.version_group_id.clone(),
				reasons: state.reasons.into_iter().collect(),
				upstream_sources: state.upstream_sources.into_iter().collect(),
				warnings: state.warnings,
			}
		})
		.collect();

	Ok(CohortReleasePlan {
		plan: ReleasePlan {
			workspace_root: workspace_root.to_path_buf(),
			decisions,
			groups: planned_groups,
			warnings,
			unresolved_items: Vec::new(),
			compatibility_evidence: compatibility_evidence.to_vec(),
		},
		handoffs,
	})
}

/// Apply each consuming cohort's policy to the bumps that stopped at its
/// boundary.
///
/// Every `error` edge is reported at once, so one run shows everything that
/// blocks the release.
fn resolve_cross_cohort_bumps(
	scope: &CohortPropagationScope<'_>,
	graph: &NormalizedGraph<'_>,
	change_signals: &[ChangeSignal],
	propagates: impl Fn(&str) -> bool,
) -> MonochangeResult<Vec<CohortHandoff>> {
	let mut handoffs = Vec::new();
	let mut blocked = BTreeMap::<&str, Vec<String>>::new();

	for (&source, dependents) in &graph.reverse_edges {
		if !propagates(source) {
			continue;
		}

		for &dependent in dependents {
			if !scope.crosses_cohorts(source, dependent) {
				continue;
			}

			let consumer = scope.cohort(dependent);

			match scope.policy(consumer) {
				CrossCohortBumps::Handoff => {
					if !only_follows(scope, change_signals, source, dependent) {
						handoffs.push(CohortHandoff {
							source_package_id: source.to_string(),
							dependent_package_id: dependent.to_string(),
						});
					}
				}

				CrossCohortBumps::Ignore => {}

				// A policy this version does not know must not release silently.
				_ => {
					blocked.entry(consumer).or_default().push(format!(
						"`{}` (cohort `{}`) -> `{}` (cohort `{consumer}`)",
						scope.label(source),
						scope.cohort(source),
						scope.label(dependent),
					));
				}
			}
		}
	}

	if blocked.is_empty() {
		return Ok(handoffs);
	}

	let edges = blocked
		.values()
		.flatten()
		.cloned()
		.collect::<Vec<_>>()
		.join(", ");
	let settings = blocked
		.keys()
		.map(|cohort| format!("`[cohort.{cohort}].cross_cohort_bumps`"))
		.collect::<Vec<_>>()
		.join(" and ");

	Err(MonochangeError::Config(format!(
		"this release would bump packages in other cohorts that set `cross_cohort_bumps = \"error\"`: {edges}; put both packages of each edge in one cohort, or set {settings} to `handoff` (release the dependent later) or `ignore` (no bump)"
	)))
}

/// Return `true` when `source` releases only because `dependent` did.
///
/// Packages in two cohorts can depend on each other, for example through a
/// development dependency. Handing such a release back would make the two
/// cohorts bump each other forever.
fn only_follows(
	scope: &CohortPropagationScope<'_>,
	change_signals: &[ChangeSignal],
	source: &str,
	dependent: &str,
) -> bool {
	let mut signals = change_signals
		.iter()
		.filter(|signal| signal.package_id == source)
		.peekable();

	signals.peek().is_some()
		&& signals.all(|signal| {
			!signal.caused_by.is_empty()
				&& signal
					.caused_by
					.iter()
					.all(|cause| cause == dependent || cause == scope.label(dependent))
		})
}

type ExplicitVersionResolution = (
	BTreeMap<String, Version>,
	BTreeMap<String, Version>,
	Vec<String>,
);

type PropagationSuppression = BTreeMap<String, BTreeSet<String>>;

fn resolve_explicit_versions(
	package_by_id: &BTreeMap<&str, &PackageRecord>,
	group_by_id: &BTreeMap<&str, &VersionGroup>,
	change_signals: &[ChangeSignal],
	strict_version_conflicts: bool,
) -> MonochangeResult<ExplicitVersionResolution> {
	let mut package_inputs = BTreeMap::<String, Vec<ExplicitVersionInput>>::new();
	let mut group_inputs = BTreeMap::<String, Vec<ExplicitVersionInput>>::new();
	let mut warnings = Vec::new();

	for signal in change_signals {
		let Some(version) = signal.explicit_version.clone() else {
			continue;
		};
		let input = ExplicitVersionInput {
			package_id: signal.package_id.clone(),
			source_path: signal.source_path.clone(),
			version,
		};

		if let Some(group_id) = package_by_id
			.get(signal.package_id.as_str())
			.and_then(|package| package.version_group_id.as_ref())
		{
			group_inputs
				.entry(group_id.clone())
				.or_default()
				.push(input);
		} else {
			package_inputs
				.entry(signal.package_id.clone())
				.or_default()
				.push(input);
		}
	}

	let package_versions = package_inputs
		.into_iter()
		.map(|(package_id, inputs)| {
			let package = package_by_id.get(package_id.as_str()).ok_or_else(|| {
				MonochangeError::Config(format!(
					"changeset references package `{package_id}` which was not found in the workspace"
				))
			})?;
			let owner = format!("package `{package_id}`");
			resolve_explicit_version_choice(
				&owner,
				&inputs,
				package.current_version.as_ref(),
				strict_version_conflicts,
				&mut warnings,
			)
			.map(|version| (package_id, version))
		})
		.collect::<MonochangeResult<BTreeMap<_, _>>>()?;

	let group_versions = group_inputs
		.into_iter()
		.map(|(group_id, inputs)| {
			let group = group_by_id.get(group_id.as_str()).ok_or_else(|| {
				MonochangeError::Config(format!(
					"changeset references group `{group_id}` which was not found in the workspace configuration"
				))
			})?;
			let current_version = group
				.members
				.iter()
				.filter_map(|member| package_by_id.get(member.as_str()))
				.filter_map(|package| package.current_version.as_ref())
				.max();
			let owner = format!(
				"group `{group_id}` (packages: {})",
				group.members.join(", ")
			);
			resolve_explicit_version_choice(
				&owner,
				&inputs,
				current_version,
				strict_version_conflicts,
				&mut warnings,
			)
			.map(|version| (group_id, version))
		})
		.collect::<MonochangeResult<BTreeMap<_, _>>>()?;

	Ok((package_versions, group_versions, warnings))
}

fn resolve_explicit_version_choice(
	owner: &str,
	inputs: &[ExplicitVersionInput],
	current_version: Option<&Version>,
	strict_version_conflicts: bool,
	warnings: &mut Vec<String>,
) -> MonochangeResult<Version> {
	let chosen_version = inputs
		.iter()
		.map(|input| input.version.clone())
		.max()
		.ok_or_else(|| {
			MonochangeError::Config(format!("no explicit version inputs found for {owner}"))
		})?;
	let distinct_versions = inputs
		.iter()
		.map(|input| input.version.clone())
		.collect::<BTreeSet<_>>();

	if distinct_versions.len() > 1 {
		let details = inputs
			.iter()
			.map(|input| {
				format!(
					"{} @ {} [{}]",
					input.version,
					input.source_path.display(),
					input.package_id
				)
			})
			.collect::<Vec<_>>()
			.join(", ");
		let message = format!(
			"conflicting explicit versions for {owner}; using highest version `{chosen_version}` from: {details}"
		);

		if strict_version_conflicts {
			return Err(MonochangeError::Config(message));
		}

		warnings.push(message);
	}

	if let Some(current_version) = current_version
		&& chosen_version <= *current_version
	{
		return Err(MonochangeError::Config(format!(
			"explicit version `{chosen_version}` for {owner} must be greater than current version `{current_version}`"
		)));
	}
	Ok(chosen_version)
}

#[derive(Debug, Clone)]
struct ExplicitVersionInput {
	package_id: String,
	source_path: PathBuf,
	version: Version,
}

fn build_propagation_suppression(
	change_signals: &[ChangeSignal],
	package_by_id: &BTreeMap<&str, &PackageRecord>,
	group_by_id: &BTreeMap<&str, &VersionGroup>,
) -> PropagationSuppression {
	let mut suppression = BTreeMap::<String, BTreeSet<String>>::new();

	for signal in change_signals
		.iter()
		.filter(|signal| !signal.caused_by.is_empty())
	{
		let resolved = resolve_caused_by_sources(&signal.caused_by, package_by_id, group_by_id);

		if resolved.is_empty() {
			continue;
		}

		suppression
			.entry(signal.package_id.clone())
			.or_default()
			.extend(resolved);
	}

	suppression
}

fn resolved_upstream_sources(
	signal: &ChangeSignal,
	package_by_id: &BTreeMap<&str, &PackageRecord>,
	group_by_id: &BTreeMap<&str, &VersionGroup>,
) -> BTreeSet<String> {
	if signal.caused_by.is_empty() {
		return BTreeSet::from([signal.package_id.clone()]);
	}

	let resolved = resolve_caused_by_sources(&signal.caused_by, package_by_id, group_by_id);

	if resolved.is_empty() {
		return BTreeSet::from([signal.package_id.clone()]);
	}

	resolved
}

fn resolve_caused_by_sources(
	caused_by: &[String],
	package_by_id: &BTreeMap<&str, &PackageRecord>,
	group_by_id: &BTreeMap<&str, &VersionGroup>,
) -> BTreeSet<String> {
	let mut resolved = BTreeSet::new();

	for reference in caused_by {
		if package_by_id.contains_key(reference.as_str()) {
			resolved.insert(reference.clone());
			continue;
		}

		if let Some(group) = group_by_id.get(reference.as_str()) {
			resolved.extend(group.members.iter().cloned());
		}
	}

	resolved
}

fn propagation_is_suppressed(
	dependent_id: &str,
	upstream_sources: &BTreeSet<String>,
	propagation_suppression: &PropagationSuppression,
) -> bool {
	propagation_suppression
		.get(dependent_id)
		.is_some_and(|suppressed_sources| {
			suppressed_sources
				.iter()
				.any(|source| upstream_sources.contains(source))
		})
}

fn apply_decision<'a>(
	states: &mut BTreeMap<&'a str, DecisionState>,
	queue: &mut VecDeque<&'a str>,
	package_id: &'a str,
	new_severity: BumpSeverity,
	trigger_type: &'static str,
	reason: &str,
	upstream_sources: &BTreeSet<String>,
) {
	let Some(state) = states.get_mut(package_id) else {
		return;
	};

	if new_severity > state.severity {
		state.severity = new_severity;
		queue.push_back(package_id);
	}

	if trigger_priority(trigger_type) > trigger_priority(state.trigger_type) {
		state.trigger_type = trigger_type;
	}

	if !state.reasons.contains(reason) {
		state.reasons.insert(reason.to_string());
	}
	for source in upstream_sources {
		if !state.upstream_sources.contains(source.as_str()) {
			state.upstream_sources.insert(source.clone());
		}
	}
}

fn trigger_priority(trigger_type: &str) -> u8 {
	match trigger_type {
		"direct-change" => 3,
		"version-group-synchronization" => 2,
		"transitive-dependency" => 1,
		_ => 0,
	}
}

fn cap_member_bump(group: &VersionGroup, member: &str, bump: BumpSeverity) -> BumpSeverity {
	bump.min(
		group
			.member_max_bumps
			.get(member)
			.copied()
			.unwrap_or(BumpSeverity::Major),
	)
}

fn planned_group(
	group: &VersionGroup,
	package_by_id: &BTreeMap<&str, &PackageRecord>,
	states: &BTreeMap<&str, DecisionState>,
	explicit_group_versions: &BTreeMap<String, Version>,
) -> Option<PlannedVersionGroup> {
	let recommended_bump = group
		.members
		.iter()
		.filter_map(|member| {
			states
				.get(member.as_str())
				.map(|state| cap_member_bump(group, member, state.severity))
		})
		.max()
		.unwrap_or(BumpSeverity::None);

	if !recommended_bump.is_release() {
		return None;
	}

	let base_version = group
		.members
		.iter()
		.filter_map(|member| package_by_id.get(member.as_str()))
		.filter_map(|package| package.current_version.clone())
		.max();
	let planned_version = explicit_group_versions
		.get(&group.group_id)
		.cloned()
		.or_else(|| {
			base_version
				.as_ref()
				.map(|version| recommended_bump.apply_to_version(version))
		});

	Some(PlannedVersionGroup {
		group_id: group.group_id.clone(),
		display_name: group.display_name.clone(),
		members: group.members.clone(),
		mismatch_detected: group.mismatch_detected,
		planned_version,
		recommended_bump,
	})
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
