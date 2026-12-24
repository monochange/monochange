//! Keeps a cohort from releasing against upstream changes that are not out yet.
//!
//! The release pull request lists upstream cohorts with pending changesets, and
//! publish readiness checks that every version required from another cohort is on
//! its registry. Only the readiness check uses the network.

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::LoadedChangesetFile;
use monochange_config::LoadedWorkspaceConfiguration;
use monochange_core::ChangesetTargetKind;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use monochange_core::RegistryKind;
use monochange_core::cohort::CohortSelector;
use monochange_hosting::cohort::PendingUpstreamCohorts;
use monochange_publish::Client;
use monochange_publish::RegistryEndpoints;
use monochange_publish::go_proxy_version_exists;
use monochange_publish::registry_display_name;
use monochange_publish::registry_installable_versions;
use monochange_publish::resolve_registry_kind;
use serde::Deserialize;
use serde::Serialize;

use crate::changesets::discover_changeset_paths;
use crate::changesets::load_diagnostic_changesets_with_cohorts;
use crate::cohort_constraints::Availability;
use crate::cohort_constraints::published_range;
use crate::cohort_constraints::range_availability;
use crate::cohort_dependencies::published_dependencies;
use crate::publish_readiness::PublishFindingKind;
use crate::publish_readiness::PublishOrderFinding;
use crate::root_relative;
use crate::workspace_ops::package_config_id;

/// What readiness does when a version required from another cohort is not
/// confirmed to be on its registry.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CrossCohortDependencyCheck {
	#[default]
	Warn,
	Block,
}

impl CrossCohortDependencyCheck {
	/// Parse the `cross_cohort_dependencies` step input.
	///
	/// # Errors
	///
	/// Returns [`MonochangeError::Config`] for any value but `warn` and `block`.
	pub(crate) fn parse(input: Option<&str>) -> MonochangeResult<Self> {
		match input {
			None | Some("warn") => Ok(Self::Warn),
			Some("block") => Ok(Self::Block),
			Some(other) => {
				Err(MonochangeError::Config(format!(
					"unsupported `cross_cohort_dependencies` value `{other}`; expected `warn` or `block`"
				)))
			}
		}
	}
}

/// Find the other cohorts whose pending changesets affect `released_packages`.
///
/// A change affects a release when it is in a package that a released package
/// depends on, directly or through other packages. Packages of one group count
/// together, because they always release together. `released_packages` holds
/// package record ids. `excluded_changesets` are not unreleased changes: the
/// handoff changesets this very release writes, which must not be reported back
/// to it, and the changesets that published cuts already released.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a changeset or manifest cannot be read.
pub(crate) fn pending_upstream_cohorts(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	packages: &[PackageRecord],
	released_packages: &BTreeSet<&str>,
	cohort: &CohortSelector,
	excluded_changesets: &[PathBuf],
) -> MonochangeResult<PendingUpstreamCohorts> {
	let pending_owners = pending_owners(root, loaded, cohort, excluded_changesets)?;
	let mut upstreams = PendingUpstreamCohorts::new();

	if pending_owners.is_empty() {
		return Ok(upstreams);
	}

	let required_owners = required_owners(loaded, packages, released_packages)?;

	for owner in pending_owners {
		if required_owners.contains(owner.as_str()) {
			upstreams
				.entry(loaded.cohort_for_owner(&owner).to_string())
				.or_default()
				.insert(owner);
		}
	}

	Ok(upstreams)
}

/// Return the groups and ungrouped packages that a release of
/// `released_packages` needs, directly or through other packages, including the
/// released ones.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a manifest cannot be read.
pub(crate) fn required_owners<'a>(
	loaded: &'a LoadedWorkspaceConfiguration,
	packages: &'a [PackageRecord],
	released_packages: &BTreeSet<&str>,
) -> MonochangeResult<BTreeSet<&'a str>> {
	let mut queue = Vec::new();
	let mut visited = BTreeSet::new();

	for package in packages {
		let owner = owner_id(loaded, package);

		if released_packages.contains(package.id.as_str()) && visited.insert(owner) {
			queue.push(owner);
		}
	}

	while let Some(owner) = queue.pop() {
		for package in packages {
			if owner_id(loaded, package) != owner {
				continue;
			}

			for dependency in published_dependencies(package, packages)? {
				let upstream = owner_id(loaded, dependency.upstream);

				if visited.insert(upstream) {
					queue.push(upstream);
				}
			}
		}
	}

	Ok(visited)
}

/// Return the group that releases `package`, or the package itself.
pub(crate) fn owner_id<'a>(
	loaded: &'a LoadedWorkspaceConfiguration,
	package: &'a PackageRecord,
) -> &'a str {
	config_owner_id(loaded, package_config_id(package))
}

fn config_owner_id<'a>(loaded: &'a LoadedWorkspaceConfiguration, package_id: &'a str) -> &'a str {
	loaded
		.configuration
		.group_for_package(package_id)
		.map_or(package_id, |group| group.id.as_str())
}

/// Return the packages and groups outside `cohort` that have a pending
/// changeset that releases them.
fn pending_owners(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	excluded_changesets: &[PathBuf],
) -> MonochangeResult<BTreeSet<String>> {
	let mut paths = discover_changeset_paths(root, true)?;
	paths.retain(|path| !excluded_changesets.contains(&root_relative(root, path)));
	let changesets = load_diagnostic_changesets_with_cohorts(
		root,
		&loaded.configuration,
		&loaded.cohorts,
		&paths,
	)?;
	let mut owners = changesets
		.iter()
		.flat_map(|changeset| releasing_owners(loaded, changeset))
		.collect::<BTreeSet<_>>();
	owners.retain(|owner| loaded.cohort_for_owner(owner) != cohort.id());

	Ok(owners)
}

/// Return the packages and groups that `changeset` releases.
pub(crate) fn releasing_owners(
	loaded: &LoadedWorkspaceConfiguration,
	changeset: &LoadedChangesetFile,
) -> Vec<String> {
	changeset
		.targets
		.iter()
		.filter(|target| {
			target.explicit_version.is_some()
				|| target
					.bump
					.is_none_or(monochange_core::BumpSeverity::is_release)
		})
		.map(|target| {
			match target.kind {
				ChangesetTargetKind::Group => target.id.as_str(),
				ChangesetTargetKind::Package => config_owner_id(loaded, &target.id),
			}
			.to_string()
		})
		.collect()
}

/// One distinct version requirement that crosses cohorts.
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
struct UpstreamRequirement {
	consumer: String,
	upstream: String,
	constraint: Option<String>,
}

/// The versions a registry serves, or why it did not answer. `None` means that
/// monochange cannot list them.
type PublishedVersions = Result<Option<BTreeSet<String>>, String>;

/// Registry answers for this run, kept so each package is requested once.
struct Registry<'a> {
	client: &'a Client,
	endpoints: &'a RegistryEndpoints,
	answers: Vec<(RegistryKind, String, PublishedVersions)>,
}

impl Registry<'_> {
	/// Return whether `registry` serves a version of `upstream` in `range`.
	async fn availability(
		&mut self,
		registry: RegistryKind,
		upstream: &PackageRecord,
		range: &str,
	) -> Result<Availability, String> {
		// Go resolves the exact version in a `require` line, even when a newer
		// one is selected in the end, so each version is its own lookup.
		let is_go = registry == RegistryKind::GoProxy;
		let module = upstream
			.metadata
			.get("module_path")
			.unwrap_or(&upstream.name);
		let subject = if is_go {
			format!("{module}@{range}")
		} else {
			upstream.name.clone()
		};
		let known = self
			.answers
			.iter()
			.position(|(kind, known, _)| *kind == registry && *known == subject);
		let index = if let Some(index) = known {
			index
		} else {
			let versions = if is_go {
				go_proxy_version_exists(self.client, self.endpoints, module, range)
					.await
					.map(|exists| {
						let mut versions = BTreeSet::new();

						if exists {
							versions.insert(range.to_string());
						}

						Some(versions)
					})
			} else {
				registry_installable_versions(self.client, self.endpoints, registry, &subject).await
			};
			self.answers.push((
				registry,
				subject,
				versions.map_err(|error| error.to_string()),
			));

			self.answers.len() - 1
		};

		match self.answers.get(index).map(|(_, _, versions)| versions) {
			Some(Ok(Some(versions))) => Ok(range_availability(upstream.ecosystem, range, versions)),
			Some(Err(error)) => Err(error.clone()),
			_ => Ok(Availability::Unknown),
		}
	}
}

/// Check that the registries serve every version that `consumers` require from
/// packages in other cohorts.
///
/// Returns one finding per requirement that is missing or could not be
/// confirmed, and one per consumer that depends on a package this blocks. They
/// block when `check` is
/// [`CrossCohortDependencyCheck::Block`], so an outage never passes for a
/// published version. `connect` runs only when there is something to look up.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a manifest cannot be read or `connect` fails.
pub(crate) async fn check_upstream_versions(
	loaded: &LoadedWorkspaceConfiguration,
	packages: &[PackageRecord],
	consumers: &BTreeSet<&str>,
	check: CrossCohortDependencyCheck,
	connect: impl FnOnce() -> MonochangeResult<(Client, RegistryEndpoints)>,
) -> MonochangeResult<Vec<PublishOrderFinding>> {
	let packages_by_id = monochange_publish::packages_by_config_id(packages);
	let mut requirements = Vec::new();
	let mut dependents = Vec::new();

	for consumer in consumers {
		let Some(package) = packages_by_id.get(consumer) else {
			continue;
		};

		for dependency in published_dependencies(package, packages)? {
			let upstream = package_config_id(dependency.upstream);

			if loaded.cohort_for_package(upstream) == loaded.cohort_for_package(consumer) {
				dependents.push((upstream, *consumer));
				continue;
			}

			let requirement = UpstreamRequirement {
				consumer: (*consumer).to_string(),
				upstream: upstream.to_string(),
				constraint: dependency.constraint,
			};
			let position = requirements
				.binary_search_by(|(known, _): &(UpstreamRequirement, _)| known.cmp(&requirement));

			if let Err(position) = position {
				requirements.insert(position, (requirement, dependency.upstream));
			}
		}
	}

	if requirements.is_empty() {
		return Ok(Vec::new());
	}

	let (client, endpoints) = connect()?;
	let mut registry = Registry {
		client: &client,
		endpoints: &endpoints,
		answers: Vec::new(),
	};
	let mut findings = Vec::new();

	for (requirement, upstream) in &requirements {
		let Some((kind, message)) =
			requirement_problem(loaded, upstream, requirement, &mut registry).await
		else {
			continue;
		};

		findings.push(PublishOrderFinding {
			package: Some(requirement.consumer.clone()),
			message,
			blocking: check == CrossCohortDependencyCheck::Block,
			kind: Some(kind),
		});
	}

	if check == CrossCohortDependencyCheck::Block {
		findings.extend(blocked_dependent_findings(&findings, &dependents));
	}

	Ok(findings)
}

/// Block the packages that depend on a package in `blocked`, directly or not.
///
/// `dependents` pairs each dependency with a package that needs it. They
/// publish in the same run, so without this a run would skip the blocked
/// package and still publish the ones that need it.
fn blocked_dependent_findings(
	blocked: &[PublishOrderFinding],
	dependents: &[(&str, &str)],
) -> Vec<PublishOrderFinding> {
	let mut queue = Vec::new();
	let mut visited = BTreeSet::new();
	let mut findings = Vec::new();

	for package in blocked
		.iter()
		.filter_map(|finding| finding.package.as_deref())
	{
		visited.insert(package);
		queue.push(package);
	}

	while let Some(blocked) = queue.pop() {
		for (dependency, dependent) in dependents {
			if *dependency != blocked || !visited.insert(*dependent) {
				continue;
			}

			queue.push(*dependent);
			findings.push(PublishOrderFinding {
				package: Some((*dependent).to_string()),
				message: format!(
					"`{dependent}` requires `{dependency}`, which is blocked by a dependency on another cohort; resolve that finding first"
				),
				blocking: true,
				kind: Some(PublishFindingKind::DependencyBlocked),
			});
		}
	}

	findings
}

/// Describe why `requirement` is not confirmed, or return `None` when its
/// version is available.
async fn requirement_problem(
	loaded: &LoadedWorkspaceConfiguration,
	upstream: &PackageRecord,
	requirement: &UpstreamRequirement,
	registry: &mut Registry<'_>,
) -> Option<(PublishFindingKind, String)> {
	let UpstreamRequirement {
		consumer,
		upstream: upstream_id,
		constraint,
	} = requirement;
	let cohort = loaded.cohort_for_package(upstream_id);
	let range = published_range(constraint.as_deref(), upstream.current_version.as_ref());
	let shown_range = range
		.as_deref()
		.or(constraint.as_deref())
		.unwrap_or_default();
	let needs = format!(
		"`{consumer}` (cohort `{}`) requires `{upstream_id}` `{shown_range}` from cohort `{cohort}`",
		loaded.cohort_for_package(consumer),
	);

	if upstream.publish_state == PublishState::Private {
		return Some((
			PublishFindingKind::UpstreamVersionMissing,
			format!(
				"{needs}, but `{upstream_id}` is private and never published; publish it or remove the dependency"
			),
		));
	}

	let configured_registry = loaded
		.configuration
		.package_by_id(upstream_id)
		.and_then(|definition| definition.publish.registry.as_ref());
	let kind = match resolve_registry_kind(configured_registry, upstream.ecosystem) {
		Ok(kind) => kind,
		Err(error) => {
			return Some((
				PublishFindingKind::UpstreamRequirementUnverified,
				format!("{needs}, which monochange cannot verify: {error}; check it by hand"),
			));
		}
	};
	let registry_name = registry_display_name(kind.as_str());
	let availability = match range {
		Some(ref range) => registry.availability(kind, upstream, range).await,
		None => Ok(Availability::Unknown),
	};

	match availability {
		Ok(Availability::Available) => None,

		Ok(Availability::Missing) => {
			Some((
				PublishFindingKind::UpstreamVersionMissing,
				format!(
					"{needs}, but {registry_name} has no matching public version; release and publish cohort `{cohort}` first, then rerun `monochange publish readiness`"
				),
			))
		}

		Ok(Availability::Unknown) => {
			Some((
				PublishFindingKind::UpstreamRequirementUnverified,
				format!(
					"{needs}, which monochange cannot compare with the versions on {registry_name}; use a version range or check it by hand"
				),
			))
		}

		Err(error) => {
			Some((
				PublishFindingKind::UpstreamLookupFailed,
				format!(
					"{needs}, but the lookup on {registry_name} failed, so the version may or may not be published: {error}; rerun `monochange publish readiness` when the registry responds"
				),
			))
		}
	}
}

#[cfg(test)]
#[path = "__tests__/cohort_fence_tests.rs"]
mod tests;
