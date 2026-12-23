//! Handing bumps from one release cohort to the cohorts that depend on it.
//!
//! A bump that reaches a package in another cohort becomes a changeset for that
//! cohort instead of a release. Cohorts can depend on each other in a cycle, for
//! example through development dependencies, so every bump carries the releases
//! that led to it. A bump is never handed to a package it came from, while a
//! change that did not come from that package still is.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::path::Path;

use monochange_core::ChangeSignal;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ReleasePlan;
use monochange_core::VersionGroup;
use monochange_core::cohort::CrossCohortBumps;

use crate::CohortPropagationScope;
use crate::NormalizedGraph;

/// A propagated bump that stopped at a cohort boundary and is handed to the
/// consuming cohort instead of releasing the dependent package now.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
#[non_exhaustive]
pub struct CohortHandoff {
	/// Record id of the package releasing in the planned cohort.
	pub source_package_id: String,
	/// Record id of the package in another cohort that depends on it.
	pub dependent_package_id: String,
	/// Sorted record ids of the packages whose releases led to this one and
	/// that a later handoff could reach again.
	///
	/// List them after the source in the `caused_by` of the generated
	/// changeset, so the next plan does not hand the bump back to them.
	pub ancestor_package_ids: Vec<String>,
}

/// Release plan of one cohort plus the bumps it hands to other cohorts.
#[derive(Debug, Clone, Eq, PartialEq)]
#[non_exhaustive]
pub struct CohortReleasePlan {
	/// Release plan that never bumps a package outside the source cohorts.
	pub plan: ReleasePlan,
	/// Sorted, duplicate-free handoffs to consuming cohorts. A dependency is
	/// repeated with different ancestors when independent changes led to it.
	pub handoffs: Vec<CohortHandoff>,
}

const CHANGESET_PREFIX: &str = "handoff-";

/// Return the file name of the generated handoff changeset whose contents hash
/// to `content_hash`.
///
/// Planning recognizes generated changesets by this name: their `caused_by`
/// lists one chain of releases, while an authored `caused_by` lists separate
/// causes.
#[must_use]
pub fn handoff_changeset_file_name(content_hash: u64) -> String {
	format!("{CHANGESET_PREFIX}{content_hash:016x}.md")
}

pub(crate) fn is_handoff_changeset(path: &Path) -> bool {
	path.file_name()
		.and_then(|name| name.to_str())
		.and_then(|name| name.strip_prefix(CHANGESET_PREFIX)?.strip_suffix(".md"))
		.is_some_and(|hash| {
			hash.len() == 16 && hash.chars().all(|character| character.is_ascii_hexdigit())
		})
}

/// The releases that led to a bump. A package's own change has none.
///
/// Keyed by release unit, because the members of a version group release
/// together. The value names the member that was involved.
type Cause<'a> = BTreeMap<&'a str, &'a str>;

/// Build a map one entry at a time; a later entry replaces an earlier one.
///
/// This equals `collect`, which would compile its own merge sort for every
/// call site and noticeably grow the binary.
pub(crate) fn map_from_entries<K: Ord, V>(entries: impl Iterator<Item = (K, V)>) -> BTreeMap<K, V> {
	let mut map = BTreeMap::new();
	map.extend(entries);

	map
}

/// Add `cause` unless a known cause already covers it.
///
/// A cause with fewer releases is handed to at least the same packages, so only
/// the smallest ones are kept.
fn insert_cause<'a>(causes: &mut Vec<Cause<'a>>, cause: Cause<'a>) -> bool {
	let covers = |smaller: &Cause<'_>, larger: &Cause<'_>| {
		smaller.keys().all(|unit| larger.contains_key(unit))
	};

	if causes.iter().any(|known| covers(known, &cause)) {
		return false;
	}

	causes.retain(|known| !covers(&cause, known));
	causes.push(cause);

	true
}

/// Bumps applied while planning: each package and the packages it bumped.
pub(crate) type Propagations<'a> = BTreeMap<&'a str, BTreeSet<&'a str>>;

/// Release units and the causes of every bump in one plan.
struct BumpCauses<'a> {
	group_by_package: BTreeMap<&'a str, &'a VersionGroup>,
	causes: BTreeMap<&'a str, Vec<Cause<'a>>>,
}

impl<'a> BumpCauses<'a> {
	/// Trace every bump in `propagations` back to the changes in `signals`.
	fn new(
		scope: &'a CohortPropagationScope<'_>,
		version_groups: &'a [VersionGroup],
		signals: &[&'a ChangeSignal],
		propagations: &Propagations<'a>,
	) -> Self {
		let mut traced = Self {
			group_by_package: map_from_entries(
				version_groups
					.iter()
					.flat_map(|group| group.members.iter().map(move |id| (id.as_str(), group))),
			),
			causes: BTreeMap::new(),
		};
		let mut packages_by_reference = BTreeMap::<&str, BTreeSet<&str>>::new();

		for (package_id, label) in scope.package_labels {
			for reference in [package_id, label] {
				packages_by_reference
					.entry(reference)
					.or_default()
					.insert(package_id);
			}
		}

		for group in version_groups {
			packages_by_reference
				.entry(&group.group_id)
				.or_default()
				.extend(group.members.iter().map(String::as_str));
		}

		for signal in signals {
			let causes = traced.signal_causes(signal, &packages_by_reference);
			let known = traced.causes.entry(&signal.package_id).or_default();

			for cause in causes {
				insert_cause(known, cause);
			}
		}

		traced.spread(propagations);

		traced
	}

	/// Members of a version group are one release unit.
	fn unit(&self, package_id: &'a str) -> &'a str {
		self.group_by_package
			.get(package_id)
			.map_or(package_id, |group| group.group_id.as_str())
	}

	fn signal_causes(
		&self,
		signal: &'a ChangeSignal,
		packages_by_reference: &BTreeMap<&'a str, BTreeSet<&'a str>>,
	) -> Vec<Cause<'a>> {
		let references = signal
			.caused_by
			.iter()
			.filter_map(|reference| packages_by_reference.get(reference.as_str()))
			.map(|packages| {
				map_from_entries(
					packages
						.iter()
						.map(|package_id| (self.unit(package_id), *package_id)),
				)
			})
			.collect::<Vec<_>>();

		if references.is_empty() {
			return vec![Cause::new()];
		}

		if is_handoff_changeset(&signal.source_path) {
			return vec![map_from_entries(references.into_iter().flatten())];
		}

		references
	}

	/// Follow the bumps through dependencies and version groups.
	fn spread(&mut self, propagations: &Propagations<'a>) {
		let mut queue = self.causes.keys().copied().collect::<VecDeque<_>>();

		while let Some(source) = queue.pop_front() {
			let Some(dependents) = propagations.get(source) else {
				continue;
			};
			let unit = self.unit(source);
			let passed_on = self
				.causes
				.get(source)
				.into_iter()
				.flatten()
				.map(|cause| {
					let mut cause = cause.clone();
					cause.entry(unit).or_insert(source);
					cause
				})
				.collect::<Vec<_>>();

			for &dependent in dependents {
				let known = self.causes.entry(dependent).or_default();
				let mut changed = false;

				for cause in &passed_on {
					changed |= insert_cause(known, cause.clone());
				}

				if changed {
					queue.push_back(dependent);
				}
			}
		}
	}

	/// The causes of `source`'s release that `dependent` has not seen, reduced
	/// to the packages that `dependent` can lead back to.
	///
	/// Without a cycle nothing is left to remember, so independent causes
	/// become a single handoff.
	fn unseen_by(
		&self,
		source: &'a str,
		dependent: &'a str,
		reachable_units: &BTreeSet<&'a str>,
	) -> Vec<Cause<'a>> {
		let source_unit = self.unit(source);
		let dependent_unit = self.unit(dependent);
		let mut unseen = Vec::new();

		for cause in self.causes.get(source).into_iter().flatten() {
			if cause.contains_key(dependent_unit) {
				continue;
			}

			let relevant = cause
				.iter()
				.filter(|&(unit, _)| *unit != source_unit && reachable_units.contains(unit))
				.map(|(unit, package_id)| (*unit, *package_id));
			insert_cause(&mut unseen, map_from_entries(relevant));
		}

		unseen
	}

	/// Release units that a bump of `package_id` can lead to in any cohort.
	fn reachable_units(
		&self,
		graph: &NormalizedGraph<'a>,
		package_id: &'a str,
	) -> BTreeSet<&'a str> {
		let mut seen = BTreeSet::from([package_id]);
		let mut queue = VecDeque::from([package_id]);

		while let Some(current) = queue.pop_front() {
			let dependents = graph
				.reverse_edges
				.get(current)
				.into_iter()
				.flatten()
				.copied();
			let members = self
				.group_by_package
				.get(current)
				.into_iter()
				.flat_map(|group| group.members.iter().map(String::as_str));

			for next in dependents.chain(members) {
				if seen.insert(next) {
					queue.push_back(next);
				}
			}
		}

		seen.into_iter().map(|id| self.unit(id)).collect()
	}
}

/// Apply each consuming cohort's policy to the bumps that stopped at its
/// boundary.
///
/// `signals` are the changes that bumped a package directly, and `propagates`
/// tells whether a package's planned bump reaches its dependents. Every `error`
/// edge is reported at once, so one run shows everything that blocks the
/// release.
pub(crate) fn resolve_cross_cohort_bumps<'a>(
	scope: &'a CohortPropagationScope<'_>,
	policies: &BTreeMap<String, CrossCohortBumps>,
	graph: &NormalizedGraph<'a>,
	version_groups: &'a [VersionGroup],
	signals: &[&'a ChangeSignal],
	propagations: &Propagations<'a>,
	propagates: impl Fn(&str) -> bool,
) -> MonochangeResult<Vec<CohortHandoff>> {
	let causes = BumpCauses::new(scope, version_groups, signals, propagations);
	let mut reachable_units = BTreeMap::new();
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

			let reachable = reachable_units
				.entry(dependent)
				.or_insert_with(|| causes.reachable_units(graph, dependent));
			let unseen = causes.unseen_by(source, dependent, reachable);

			if unseen.is_empty() {
				continue;
			}

			let consumer = scope.cohort(dependent);

			match policies.get(consumer).copied().unwrap_or_default() {
				CrossCohortBumps::Handoff => {
					handoffs.extend(unseen.into_iter().map(|cause| {
						let ancestors = cause.into_values().collect::<BTreeSet<_>>();

						CohortHandoff {
							source_package_id: source.to_string(),
							dependent_package_id: dependent.to_string(),
							ancestor_package_ids: ancestors
								.into_iter()
								.map(ToString::to_string)
								.collect(),
						}
					}));
				}

				CrossCohortBumps::Ignore => {}

				// A policy this version does not know must not release silently.
				_ => {
					blocked
						.entry(consumer)
						.or_default()
						.push(scope.describe_edge(source, dependent));
				}
			}
		}
	}

	if blocked.is_empty() {
		handoffs.sort();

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
