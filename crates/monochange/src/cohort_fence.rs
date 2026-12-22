//! Keeps a cohort from releasing against upstream changes that are not out yet.
//!
//! The release pull request lists upstream cohorts with pending changesets, and
//! publish readiness checks that every version required from another cohort is on
//! its registry. Only the readiness check uses the network.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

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
/// package record ids. `own_changesets` are the handoff changesets this very
/// release writes, which must not be reported back to it.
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
	own_changesets: &[PathBuf],
) -> MonochangeResult<PendingUpstreamCohorts> {
	let pending_owners = pending_owners(root, loaded, cohort, own_changesets)?;
	let mut upstreams = PendingUpstreamCohorts::new();

	if pending_owners.is_empty() {
		return Ok(upstreams);
	}

	let owner_id = |package: &PackageRecord| {
		let package_id = package_config_id(package);

		loaded
			.configuration
			.group_for_package(package_id)
			.map_or(package_id, |group| group.id.as_str())
			.to_string()
	};
	let mut packages_by_owner = BTreeMap::<String, Vec<&PackageRecord>>::new();

	for package in packages {
		packages_by_owner
			.entry(owner_id(package))
			.or_default()
			.push(package);
	}

	let mut queue = packages
		.iter()
		.filter(|package| released_packages.contains(package.id.as_str()))
		.map(owner_id)
		.collect::<Vec<_>>();
	let mut visited = queue.iter().cloned().collect::<BTreeSet<_>>();

	while let Some(owner) = queue.pop() {
		if pending_owners.contains(&owner) {
			upstreams
				.entry(loaded.cohort_for_owner(&owner).to_string())
				.or_default()
				.insert(owner.clone());
		}

		for package in packages_by_owner.get(&owner).into_iter().flatten() {
			for dependency in published_dependencies(package, packages)? {
				let upstream = owner_id(dependency.upstream);

				if visited.insert(upstream.clone()) {
					queue.push(upstream);
				}
			}
		}
	}

	Ok(upstreams)
}

/// Return the packages and groups outside `cohort` that have a pending
/// changeset that releases them.
fn pending_owners(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	own_changesets: &[PathBuf],
) -> MonochangeResult<BTreeSet<String>> {
	let paths = discover_changeset_paths(root, true)?
		.into_iter()
		.filter(|path| {
			let relative = root_relative(root, path);

			!own_changesets.contains(&relative)
		})
		.collect::<Vec<_>>();
	let changesets = load_diagnostic_changesets_with_cohorts(
		root,
		&loaded.configuration,
		&loaded.cohorts,
		&paths,
	)?;

	Ok(changesets
		.iter()
		.flat_map(|changeset| &changeset.targets)
		.filter(|target| {
			target.explicit_version.is_some()
				|| target
					.bump
					.is_none_or(monochange_core::BumpSeverity::is_release)
		})
		.map(|target| {
			match target.kind {
				ChangesetTargetKind::Group => target.id.as_str(),
				ChangesetTargetKind::Package => {
					loaded
						.configuration
						.group_for_package(&target.id)
						.map_or(target.id.as_str(), |group| group.id.as_str())
				}
			}
		})
		.filter(|owner| loaded.cohort_for_owner(owner) != cohort.id())
		.map(ToString::to_string)
		.collect())
}

/// One distinct version requirement that crosses cohorts.
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
struct UpstreamRequirement {
	consumer: String,
	upstream: String,
	constraint: Option<String>,
}

/// Outcome of a registry lookup, kept so each package is requested once.
type Lookup<T> = Result<T, String>;

/// Registry answers for this run.
struct Registry<'a> {
	client: &'a Client,
	endpoints: &'a RegistryEndpoints,
	versions: BTreeMap<(RegistryKind, String), Lookup<Option<BTreeSet<String>>>>,
	go_versions: BTreeMap<(String, String), Lookup<bool>>,
}

impl Registry<'_> {
	/// Return whether `registry` serves a version of `upstream` in `range`.
	async fn availability(
		&mut self,
		registry: RegistryKind,
		upstream: &PackageRecord,
		range: &str,
	) -> Lookup<Availability> {
		if registry == RegistryKind::GoProxy {
			return self.go_availability(upstream, range).await;
		}

		let key = (registry, upstream.name.clone());

		let versions = if let Some(versions) = self.versions.get(&key) {
			versions.clone()
		} else {
			let versions = registry_installable_versions(
				self.client,
				self.endpoints,
				registry,
				&upstream.name,
			)
			.await
			.map_err(|error| error.to_string());
			self.versions.insert(key, versions.clone());

			versions
		};

		versions.map(|versions| {
			versions.map_or(Availability::Unknown, |versions| {
				range_availability(upstream.ecosystem, range, &versions)
			})
		})
	}

	/// Go resolves the exact version in a `require` line, even when a newer one
	/// is selected in the end.
	async fn go_availability(
		&mut self,
		upstream: &PackageRecord,
		version: &str,
	) -> Lookup<Availability> {
		let module = upstream
			.metadata
			.get("module_path")
			.unwrap_or(&upstream.name)
			.clone();
		let key = (module, version.to_string());

		let exists = if let Some(exists) = self.go_versions.get(&key) {
			exists.clone()
		} else {
			let exists = go_proxy_version_exists(self.client, self.endpoints, &key.0, version)
				.await
				.map_err(|error| error.to_string());
			self.go_versions.insert(key, exists.clone());

			exists
		};

		exists.map(|exists| {
			if exists {
				Availability::Available
			} else {
				Availability::Missing
			}
		})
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
	let mut requirements = BTreeMap::new();
	let mut dependents = BTreeMap::<String, BTreeSet<String>>::new();

	for consumer in consumers {
		let Some(package) = packages_by_id.get(consumer) else {
			continue;
		};

		for dependency in published_dependencies(package, packages)? {
			let upstream = package_config_id(dependency.upstream);

			if loaded.cohort_for_package(upstream) == loaded.cohort_for_package(consumer) {
				dependents
					.entry(upstream.to_string())
					.or_default()
					.insert((*consumer).to_string());
				continue;
			}

			requirements.insert(
				UpstreamRequirement {
					consumer: (*consumer).to_string(),
					upstream: upstream.to_string(),
					constraint: dependency.constraint,
				},
				dependency.upstream,
			);
		}
	}

	if requirements.is_empty() {
		return Ok(Vec::new());
	}

	let (client, endpoints) = connect()?;
	let mut registry = Registry {
		client: &client,
		endpoints: &endpoints,
		versions: BTreeMap::new(),
		go_versions: BTreeMap::new(),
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
/// They publish in the same run, so without this a run would skip the blocked
/// package and still publish the ones that need it.
fn blocked_dependent_findings(
	blocked: &[PublishOrderFinding],
	dependents: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<PublishOrderFinding> {
	let mut queue = blocked
		.iter()
		.filter_map(|finding| finding.package.clone())
		.collect::<Vec<_>>();
	let mut visited = queue.iter().cloned().collect::<BTreeSet<_>>();
	let mut findings = Vec::new();

	while let Some(dependency) = queue.pop() {
		for dependent in dependents.get(&dependency).into_iter().flatten() {
			if !visited.insert(dependent.clone()) {
				continue;
			}

			queue.push(dependent.clone());
			findings.push(PublishOrderFinding {
				package: Some(dependent.clone()),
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
