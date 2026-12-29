use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::future::Future;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::time::Duration;
use std::time::Instant;

use chrono::Utc;
#[cfg(feature = "cargo")]
use monochange_cargo::CargoAdapter;
use monochange_config::apply_version_groups;
use monochange_config::load_changeset_contents_with_context;
use monochange_config::load_workspace_configuration;
use monochange_core::BumpSeverity;
use monochange_core::DiscoveryReport;
use monochange_core::Ecosystem;
use monochange_core::EcosystemRegistry;
use monochange_core::LockfileCommandDefinition;
use monochange_core::LockfileCommandExecution;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::PackageType;
use monochange_core::PlannedVersionGroup;
use monochange_core::PrereleaseBase;
use monochange_core::PrereleaseConfiguration;
use monochange_core::PrereleaseNumbering;
use monochange_core::ReleaseDecision;
use monochange_core::ReleaseManifestTarget;
use monochange_core::ReleaseOwnerKind;
use monochange_core::ReleasePlan;
use monochange_core::ReleaseRecord;
use monochange_core::SourceConfiguration;
use monochange_core::VersionStrategy;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::PRERELEASE_STATE_SCHEMA_VERSION;
use monochange_core::cohort::prerelease_state_path;
use monochange_core::cohort::prerelease_state_relative_path;
#[cfg(feature = "dart")]
use monochange_dart::DartAdapter;
use monochange_deno::DenoAdapter;
use monochange_go::GoAdapter;
#[cfg(feature = "npm")]
use monochange_npm::NpmAdapter;
use monochange_python::PythonAdapter;
use semver::Prerelease;
use semver::Version;
use serde::Deserialize;
use serde::Serialize;
use serde_json::json;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use typed_builder::TypedBuilder;

use crate::changesets::SourceAnalysis;
use crate::cohort_fingerprint::CapturedInputs;
use crate::cohort_fingerprint::ReleaseInputs;
use crate::cohort_handoff::build_cargo_workspace_updates;
use crate::cohort_handoff::build_external_constraint_updates;
use crate::cohort_handoff::build_handoff_changesets;
use crate::cohort_handoff::keep_inherited_workspace_versions;
use crate::interactive;
use crate::release_artifacts::resolve_release_datetime;
use crate::release_record::discover_release_record_for_cohort;
use crate::versioned_files::released_versions_by_record_id;
use crate::versioning_state::PackageValues;
use crate::versioning_state::PublishedCounters;
use crate::versioning_state::ResolveContext;
use crate::versioning_state::ResolvedReleaseValues;
use crate::versioning_state::apply_counter_write_backs;
use crate::versioning_state::resolve_release_values;
use crate::*;

/// Result of initializing a workspace with `monochange init`.
///
/// Contains the paths to generated configuration and workflow files.
pub(crate) struct InitWorkspaceResult {
	/// Path to the generated monochange.toml configuration file
	pub config_path: PathBuf,
	/// Paths to any generated workflow files (e.g., GitHub Actions)
	pub workflow_paths: Vec<PathBuf>,
}

impl InitWorkspaceResult {
	/// Returns a human-readable summary of what was written, plus the first
	/// commands to run from the new workspace.
	pub fn summary(&self) -> String {
		let mut lines = vec![format!("wrote {}", self.config_path.display())];

		for path in &self.workflow_paths {
			lines.push(format!("wrote {}", path.display()));
		}

		lines.push(String::new());
		lines.push("next steps:".to_string());
		lines.push("  monochange step validate   — check the generated configuration".to_string());
		lines.push("  monochange discover       — list the packages monochange found".to_string());
		lines.push(
			"  monochange create         — record a change (add --interactive for prompts)"
				.to_string(),
		);
		lines.push(
			"  monochange preview        — preview the next release without writing files"
				.to_string(),
		);

		lines.join("\n")
	}
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct PrereleaseState {
	schema_version: u32,
	channel: String,
	numbering: PrereleaseNumbering,
	base: PrereleaseBase,
	created_at: String,
	updated_at: String,
	#[serde(default)]
	packages: BTreeMap<String, PrereleaseStateEntry>,
	#[serde(default)]
	groups: BTreeMap<String, PrereleaseStateEntry>,
	/// Workspace-relative changeset paths already covered by a prerelease.
	///
	/// Prerelease release notes describe only what is new since the previous
	/// prerelease, so a changeset recorded here is omitted from later notes even
	/// while `keep_changesets` leaves the file in the working tree.
	#[serde(default)]
	release_note_changesets: BTreeSet<String>,
	/// Workspace-relative changeset paths whose stable package targets have
	/// already been released while a sibling prerelease target kept the file on
	/// disk.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	settled_changeset_targets: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PrereleaseStateEntry {
	#[serde(rename = "original_stable_version")]
	original_stable: Version,
	#[serde(rename = "planned_stable_version")]
	planned_stable: Version,
	#[serde(rename = "latest_prerelease_version")]
	latest_prerelease: Version,
	/// Per-entry channel when selective prerelease mode or a custom channel is used.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	channel: Option<String>,
	/// Workspace-relative changeset paths already covered by this entry's
	/// active prerelease series.
	#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
	release_note_changesets: BTreeSet<String>,
}

impl PrereleaseStateEntry {
	fn effective_channel<'a>(&'a self, state: &'a PrereleaseState) -> &'a str {
		self.channel.as_deref().unwrap_or(state.channel.as_str())
	}

	fn is_changeset_covered(&self, state: &PrereleaseState, rel_path: &str) -> bool {
		if self.channel.is_some() {
			self.release_note_changesets.contains(rel_path)
		} else {
			state.release_note_changesets.contains(rel_path)
		}
	}
}

#[derive(Debug, Clone)]
struct PrereleasePreparedState {
	state_update: FileUpdate,
}

pub(crate) fn package_config_id(package: &PackageRecord) -> &str {
	package
		.metadata
		.get("config_id")
		.map_or(package.name.as_str(), String::as_str)
}

/// Build a map one entry at a time; a later entry replaces an earlier one.
///
/// This equals `collect`, which would compile its own merge sort for every
/// call site and noticeably grow the binary.
pub(crate) fn map_from_entries<K: Ord, V>(entries: impl Iterator<Item = (K, V)>) -> BTreeMap<K, V> {
	let mut map = BTreeMap::new();
	map.extend(entries);

	map
}

/// Index packages by their discovery record id.
pub(crate) fn packages_by_id(packages: &[PackageRecord]) -> BTreeMap<&str, &PackageRecord> {
	map_from_entries(
		packages
			.iter()
			.map(|package| (package.id.as_str(), package)),
	)
}

pub(crate) fn load_prerelease_state(
	root: &Path,
	cohort: &CohortSelector,
) -> MonochangeResult<Option<PrereleaseState>> {
	let path = prerelease_state_path(root, cohort);

	if !path.exists() {
		return Ok(None);
	}

	let contents = fs::read_to_string(&path).map_err(|error| {
		MonochangeError::Io(format!("failed to read {}: {error}", path.display()))
	})?;
	let state = serde_json::from_str::<PrereleaseState>(&contents).map_err(|error| {
		MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
	})?;

	if state.schema_version != PRERELEASE_STATE_SCHEMA_VERSION {
		return Err(MonochangeError::Config(format!(
			"{} uses unsupported schema_version {}",
			path.display(),
			state.schema_version
		)));
	}

	Ok(Some(state))
}

/// Return `true` when any package of `cohort_id` is in prerelease mode.
fn cohort_has_prerelease_owner(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort_id: &str,
) -> bool {
	loaded.configuration.packages.iter().any(|package| {
		loaded.cohort_for_package(&package.id) == cohort_id
			&& loaded
				.configuration
				.effective_package_prerelease(&package.id)
				.enabled
	})
}

fn stable_version(version: &Version) -> Version {
	Version::new(version.major, version.minor, version.patch)
}

fn original_package_version(
	state: Option<&PrereleaseState>,
	package: &PackageRecord,
) -> Option<Version> {
	state
		.and_then(|state| state.packages.get(&package.id))
		.map(|entry| entry.original_stable.clone())
		.or_else(|| package.current_version.as_ref().map(stable_version))
}

fn original_group_version(
	state: Option<&PrereleaseState>,
	group_id: &str,
	packages: &[PackageRecord],
) -> Option<Version> {
	state
		.and_then(|state| state.groups.get(group_id))
		.map(|entry| entry.original_stable.clone())
		.or_else(|| {
			packages
				.iter()
				.filter(|package| package.version_group_id.as_deref() == Some(group_id))
				.filter_map(|package| package.current_version.as_ref().map(stable_version))
				.max()
		})
}

/// Build the planning view of `discovery` accounting for per-package and per-group
/// prerelease baselines, group detachment, and dependency isolation.
///
/// Returns `(planning_discovery, suppressed_stable_on_prerelease_edges)` where each
/// suppressed edge records `(stable_dependent_config_id, prerelease_dependency_record_id,
/// prerelease_dependency_config_id)` so a warning can be emitted if the prerelease
/// dependency actually releases.
fn prepare_discovery_for_prerelease_planning(
	discovery: &DiscoveryReport,
	configuration: &monochange_core::WorkspaceConfiguration,
	state: Option<&PrereleaseState>,
) -> (DiscoveryReport, Vec<(String, String, String)>) {
	let mut adjusted = discovery.clone();
	let mut detached_record_ids = BTreeSet::new();
	let mut active_prerelease_record_ids = BTreeSet::new();
	let mut config_id_by_record_id = BTreeMap::new();

	for package in &mut adjusted.packages {
		let config_id = package_config_id(package).to_string();
		config_id_by_record_id.insert(package.id.clone(), config_id.clone());
		let pkg_cfg = configuration.effective_package_prerelease(&config_id);

		if pkg_cfg.enabled {
			active_prerelease_record_ids.insert(package.id.clone());
			let baseline = match pkg_cfg.base {
				PrereleaseBase::Fixed => pkg_cfg.base_version.clone(),
				PrereleaseBase::Planned | PrereleaseBase::CurrentStable => {
					original_package_version(state, package)
				}
			};
			if let Some(version) = baseline {
				package.current_version = Some(version);
			}
		} else if let Some(entry) = state.and_then(|s| s.packages.get(&package.id)) {
			// Package is graduating from prerelease back to stable: restore its
			// pre-prerelease stable version as the planning baseline.
			package.current_version = Some(entry.original_stable.clone());
		}

		if let Some(group_id) = package.version_group_id.clone()
			&& configuration.is_package_prerelease_detached(&config_id, &group_id)
		{
			detached_record_ids.insert(package.id.clone());
			package.version_group_id = None;
		}
	}

	if !detached_record_ids.is_empty() {
		let versions_by_id = map_from_entries(
			adjusted
				.packages
				.iter()
				.map(|package| (package.id.as_str(), package.current_version.clone())),
		);
		adjusted.version_groups.retain_mut(|group| {
			group
				.members
				.retain(|member| !detached_record_ids.contains(member));
			if group.members.is_empty() {
				return false;
			}
			let distinct_versions = group
				.members
				.iter()
				.filter_map(|member| versions_by_id.get(member.as_str()).and_then(Option::as_ref))
				.map(ToString::to_string)
				.collect::<BTreeSet<_>>();
			group.mismatch_detected = distinct_versions.len() > 1;
			true
		});
	}

	// Never propagate prerelease bumps into stable dependents: a stable package
	// cannot release against an unpublished/prerelease dependency version.
	let mut suppressed_edges = Vec::new();
	if !active_prerelease_record_ids.is_empty() {
		adjusted.dependencies.retain(|edge| {
			let to_is_prerelease = active_prerelease_record_ids.contains(&edge.to_package_id);
			let from_is_prerelease = active_prerelease_record_ids.contains(&edge.from_package_id);
			if to_is_prerelease && !from_is_prerelease {
				let from_config = config_id_by_record_id
					.get(&edge.from_package_id)
					.cloned()
					.unwrap_or_else(|| edge.from_package_id.clone());
				let to_config = config_id_by_record_id
					.get(&edge.to_package_id)
					.cloned()
					.unwrap_or_else(|| edge.to_package_id.clone());
				suppressed_edges.push((from_config, edge.to_package_id.clone(), to_config));
				return false;
			}
			true
		});
	}

	(adjusted, suppressed_edges)
}

fn prerelease_identifier(
	config: &PrereleaseConfiguration,
	stable_base: &Version,
	latest: Option<&Version>,
) -> String {
	let channel = config.channel.to_ascii_lowercase();

	match config.numbering {
		PrereleaseNumbering::Increment => {
			let next = latest
				.and_then(|version| {
					if stable_version(version) != *stable_base {
						return None;
					}

					let (previous_channel, counter) = version.pre.as_str().rsplit_once('.')?;
					// A channel switch starts a fresh sequence, so `alpha.4` must not
					// become `beta.5` when the configured channel changes.
					if !previous_channel.eq_ignore_ascii_case(&channel) {
						return None;
					}

					counter.parse::<u64>().ok()
				})
				.map_or(config.start_number, |value| value + 1);
			format!("{channel}.{next}")
		}
		PrereleaseNumbering::Date => format!("{channel}.{}", Utc::now().format("%Y%m%d")),
		PrereleaseNumbering::Datetime => format!("{channel}.{}", Utc::now().format("%Y%m%d%H%M")),
	}
}

fn append_prerelease(
	base: &Version,
	config: &PrereleaseConfiguration,
	latest: Option<&Version>,
) -> MonochangeResult<Version> {
	let mut version = base.clone();
	version.pre =
		Prerelease::new(&prerelease_identifier(config, base, latest)).map_err(|error| {
			MonochangeError::Config(format!(
				"failed to build prerelease version for `{base}`: {error}"
			))
		})?;
	Ok(version)
}

/// Filter out change signals whose package target was already released stably
/// from a shared changeset file that was kept on disk for a sibling prerelease.
fn filter_settled_change_signals(
	root: &Path,
	signals: Vec<ChangeSignal>,
	previous: Option<&PrereleaseState>,
) -> Vec<ChangeSignal> {
	let Some(state) = previous.filter(|state| !state.settled_changeset_targets.is_empty()) else {
		return signals;
	};
	signals
		.into_iter()
		.filter(|signal| {
			let path = root_relative(root, &signal.source_path)
				.display()
				.to_string();
			!state
				.settled_changeset_targets
				.get(&path)
				.is_some_and(|settled| settled.contains(&signal.package_id))
		})
		.collect()
}

/// Keep only the change signals that should appear in release notes.
///
/// Stable packages always retain all of their signals. Prerelease packages
/// preserve changesets by default, so their notes report only what is new since
/// the previous prerelease on the same channel; switching channels restarts the
/// series and reports all pending changes again.
fn release_note_signals_for_workspace(
	root: &Path,
	signals: Vec<ChangeSignal>,
	discovery: &DiscoveryReport,
	configuration: &monochange_core::WorkspaceConfiguration,
	previous: Option<&PrereleaseState>,
) -> Vec<ChangeSignal> {
	let package_by_id = packages_by_id(&discovery.packages);

	signals
		.into_iter()
		.filter(|signal| {
			let Some(package) = package_by_id.get(signal.package_id.as_str()).copied() else {
				return true;
			};
			let config_id = package_config_id(package);
			let cfg = configuration.effective_package_prerelease(config_id);
			if !cfg.enabled {
				return true;
			}
			if !cfg.release_notes && !cfg.changelog {
				return false;
			}
			let Some(state) = previous else {
				return true;
			};
			let rel_path = root_relative(root, &signal.source_path)
				.display()
				.to_string();
			if let Some(entry) = state.packages.get(&signal.package_id) {
				if !entry
					.effective_channel(state)
					.eq_ignore_ascii_case(&cfg.channel)
				{
					return true;
				}
				return !entry.is_changeset_covered(state, &rel_path);
			}
			if let Some(group_id) = package.version_group_id.as_deref()
				&& let Some(entry) = state.groups.get(group_id)
			{
				if !entry
					.effective_channel(state)
					.eq_ignore_ascii_case(&cfg.channel)
				{
					return true;
				}
				return !entry.is_changeset_covered(state, &rel_path);
			}
			true
		})
		.collect()
}

/// In selective (per-package / per-group) prerelease mode, skip prerelease
/// targets whose pending changesets have already been covered on the same
/// channel and planned stable version, with no newly releasing upstream
/// dependency. This prevents unrelated stable releases or empty CI pushes from
/// repeatedly cutting empty prereleases.
fn prune_unchanged_selective_prereleases(
	root: &Path,
	plan: &mut ReleasePlan,
	planning_discovery: &DiscoveryReport,
	configuration: &monochange_core::WorkspaceConfiguration,
	signals: &[ChangeSignal],
	previous: Option<&PrereleaseState>,
) {
	if configuration.prerelease.enabled {
		return;
	}
	let Some(state) = previous else {
		return;
	};

	let package_by_id = packages_by_id(&planning_discovery.packages);

	// Map each package_id to the workspace-relative changeset paths directly signaling it.
	let mut direct_paths_by_package = BTreeMap::<String, BTreeSet<String>>::new();
	for signal in signals {
		let rel_path = root_relative(root, &signal.source_path)
			.display()
			.to_string();
		direct_paths_by_package
			.entry(signal.package_id.clone())
			.or_default()
			.insert(rel_path);
	}

	// Collect packages that definitely have a fresh trigger in this run (any releasing
	// stable package, or any prerelease package with uncovered signals, channel change,
	// planned-stable change, or no previous state entry).
	let mut fresh_packages = BTreeSet::<String>::new();
	for decision in &plan.decisions {
		if !decision.recommended_bump.is_release() {
			continue;
		}
		let Some(package) = package_by_id.get(decision.package_id.as_str()).copied() else {
			continue;
		};
		let config_id = package_config_id(package);
		let cfg = configuration.effective_package_prerelease(config_id);
		if !cfg.enabled {
			fresh_packages.insert(decision.package_id.clone());
			continue;
		}
		let Some(planned) = decision.planned_version.as_ref() else {
			continue;
		};
		let base = resolve_package_prerelease_base(
			planned,
			&cfg,
			state.packages.get(&decision.package_id),
			package,
		);
		let entry = if let Some(group_id) = decision.group_id.as_deref() {
			state.groups.get(group_id)
		} else {
			state.packages.get(&decision.package_id)
		};
		let Some(prev) = entry else {
			fresh_packages.insert(decision.package_id.clone());
			continue;
		};
		let channel_changed = !prev
			.effective_channel(state)
			.eq_ignore_ascii_case(&cfg.channel);
		let stable_changed = prev.planned_stable != stable_version(&base);
		let has_uncovered_direct_signal = direct_paths_by_package
			.get(&decision.package_id)
			.is_some_and(|paths| {
				paths
					.iter()
					.any(|path| !prev.is_changeset_covered(state, path))
			});
		if channel_changed || stable_changed || has_uncovered_direct_signal {
			fresh_packages.insert(decision.package_id.clone());
		}
	}

	// Any prerelease package whose upstream_sources includes a fresh package also
	// has a new trigger (e.g. a stable dependency just released and propagated to it).
	let mut active_packages = fresh_packages;
	let mut changed = true;
	while changed {
		changed = false;
		for decision in &plan.decisions {
			if !decision.recommended_bump.is_release()
				|| active_packages.contains(&decision.package_id)
			{
				continue;
			}
			if decision
				.upstream_sources
				.iter()
				.any(|source| active_packages.contains(source))
			{
				active_packages.insert(decision.package_id.clone());
				changed = true;
			}
		}
	}

	// Keep any prerelease group that has at least one active member or whose own
	// group-level channel/base changed.
	let mut dropped_groups = BTreeSet::new();
	plan.groups.retain(|group| {
		let group_cfg = configuration.effective_group_prerelease(&group.group_id);
		if !group_cfg.enabled {
			return true;
		}
		let has_active_member = group
			.members
			.iter()
			.any(|member| active_packages.contains(member));
		if has_active_member {
			return true;
		}
		let Some(planned) = group.planned_version.as_ref() else {
			return false;
		};
		let base = resolve_group_prerelease_base(
			planned,
			&group_cfg,
			Some(state),
			&group.group_id,
			&planning_discovery.packages,
		);
		let unchanged = state.groups.get(&group.group_id).is_some_and(|prev| {
			prev.effective_channel(state)
				.eq_ignore_ascii_case(&group_cfg.channel)
				&& prev.planned_stable == stable_version(&base)
		});
		if unchanged {
			dropped_groups.insert(group.group_id.clone());
			false
		} else {
			true
		}
	});

	for decision in &mut plan.decisions {
		if !decision.recommended_bump.is_release() {
			continue;
		}
		let Some(package) = package_by_id.get(decision.package_id.as_str()).copied() else {
			continue;
		};
		let config_id = package_config_id(package);
		let cfg = configuration.effective_package_prerelease(config_id);
		if !cfg.enabled {
			continue;
		}
		let keep = if let Some(group_id) = decision.group_id.as_deref() {
			!dropped_groups.contains(group_id)
		} else {
			active_packages.contains(&decision.package_id)
		};
		if !keep {
			decision.recommended_bump = BumpSeverity::None;
			decision.planned_version = None;
			decision.trigger_type = "none".to_string();
			decision.reasons.clear();
		}
	}
}

fn resolve_group_prerelease_base(
	planned: &Version,
	config: &PrereleaseConfiguration,
	state: Option<&PrereleaseState>,
	group_id: &str,
	packages: &[PackageRecord],
) -> Version {
	match config.base {
		PrereleaseBase::Planned => planned.clone(),
		PrereleaseBase::CurrentStable => {
			original_group_version(state, group_id, packages).unwrap_or_else(|| planned.clone())
		}
		PrereleaseBase::Fixed => {
			config
				.base_version
				.clone()
				.unwrap_or_else(|| planned.clone())
		}
	}
}

fn resolve_package_prerelease_base(
	planned: &Version,
	config: &PrereleaseConfiguration,
	state_entry: Option<&PrereleaseStateEntry>,
	package: &PackageRecord,
) -> Version {
	match config.base {
		PrereleaseBase::Planned => planned.clone(),
		PrereleaseBase::CurrentStable => {
			state_entry
				.map(|entry| entry.original_stable.clone())
				.or_else(|| package.current_version.as_ref().map(stable_version))
				.unwrap_or_else(|| planned.clone())
		}
		PrereleaseBase::Fixed => {
			config
				.base_version
				.clone()
				.unwrap_or_else(|| planned.clone())
		}
	}
}

fn apply_prerelease_versions_to_plan(
	plan: &mut ReleasePlan,
	discovery: &DiscoveryReport,
	state: Option<&PrereleaseState>,
	config: &PrereleaseConfiguration,
) -> MonochangeResult<()> {
	let package_by_id = packages_by_id(&discovery.packages);
	let mut planned_group_versions = BTreeMap::new();

	for group in &mut plan.groups {
		let Some(planned) = group.planned_version.clone() else {
			continue;
		};

		let base = resolve_group_prerelease_base(
			&planned,
			config,
			state,
			&group.group_id,
			&discovery.packages,
		);

		let latest = state
			.and_then(|state| state.groups.get(&group.group_id))
			.map(|entry| &entry.latest_prerelease);
		let prerelease = append_prerelease(&base, config, latest)?;
		planned_group_versions.insert(group.group_id.clone(), prerelease.clone());
		group.planned_version = Some(prerelease);
	}

	for decision in &mut plan.decisions {
		let Some(planned) = decision.planned_version.clone() else {
			continue;
		};

		if let Some(group_id) = decision.group_id.as_ref()
			&& let Some(group_version) = planned_group_versions.get(group_id)
		{
			decision.planned_version = Some(group_version.clone());
			continue;
		}
		let package = package_by_id.get(decision.package_id.as_str()).copied();

		let base = package.map_or_else(
			|| {
				match config.base {
					PrereleaseBase::Fixed => config.base_version.clone().unwrap_or(planned.clone()),
					PrereleaseBase::Planned | PrereleaseBase::CurrentStable => planned.clone(),
				}
			},
			|pkg| {
				resolve_package_prerelease_base(
					&planned,
					config,
					state.and_then(|s| s.packages.get(&decision.package_id)),
					pkg,
				)
			},
		);

		let latest = state
			.and_then(|state| state.packages.get(&decision.package_id))
			.map(|entry| &entry.latest_prerelease);
		decision.planned_version = Some(append_prerelease(&base, config, latest)?);
	}

	Ok(())
}

/// Apply effective per-package and per-group prerelease versions to `plan`.
///
/// Stable packages and groups keep their planned stable versions untouched.
/// Prerelease packages and groups receive prerelease suffixes according to their
/// effective `PrereleaseConfiguration`. When no state entry exists yet, an existing
/// prerelease version in the raw manifest (`raw_discovery`) is used as `latest` so
/// a brand-new package starting at e.g. `0.1.0-alpha.0` advances cleanly to `0.1.0-alpha.1`.
fn apply_workspace_prerelease_versions_to_plan(
	plan: &mut ReleasePlan,
	planning_discovery: &DiscoveryReport,
	raw_discovery: &DiscoveryReport,
	state: Option<&PrereleaseState>,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> MonochangeResult<()> {
	let has_any_target_override = configuration
		.packages
		.iter()
		.any(|package| package.prerelease.is_some())
		|| configuration
			.groups
			.iter()
			.any(|group| group.prerelease.is_some());
	let has_raw_prerelease_without_state = state.is_none()
		&& raw_discovery.packages.iter().any(|pkg| {
			pkg.current_version
				.as_ref()
				.is_some_and(|v| !v.pre.is_empty())
		});
	if configuration.prerelease.enabled
		&& !has_any_target_override
		&& !has_raw_prerelease_without_state
	{
		return apply_prerelease_versions_to_plan(
			plan,
			planning_discovery,
			state,
			&configuration.prerelease,
		);
	}
	let package_by_id = packages_by_id(&planning_discovery.packages);
	let raw_package_by_id = packages_by_id(&raw_discovery.packages);
	let mut planned_group_versions = BTreeMap::new();

	for group in &mut plan.groups {
		let Some(planned) = group.planned_version.clone() else {
			continue;
		};
		let group_cfg = configuration.effective_group_prerelease(&group.group_id);
		if !group_cfg.enabled {
			planned_group_versions.insert(group.group_id.clone(), planned);
			continue;
		}

		let base = resolve_group_prerelease_base(
			&planned,
			&group_cfg,
			state,
			&group.group_id,
			&planning_discovery.packages,
		);
		let raw_latest = group
			.members
			.iter()
			.filter_map(|member| raw_package_by_id.get(member.as_str()).copied())
			.filter_map(|pkg| pkg.current_version.as_ref().filter(|v| !v.pre.is_empty()))
			.max();
		let latest = state
			.and_then(|state| state.groups.get(&group.group_id))
			.map(|entry| &entry.latest_prerelease)
			.or(raw_latest);
		let prerelease = append_prerelease(&base, &group_cfg, latest)?;
		planned_group_versions.insert(group.group_id.clone(), prerelease.clone());
		group.planned_version = Some(prerelease);
	}

	for decision in &mut plan.decisions {
		let Some(planned) = decision.planned_version.clone() else {
			continue;
		};

		if let Some(group_id) = decision.group_id.as_ref()
			&& let Some(group_version) = planned_group_versions.get(group_id)
		{
			decision.planned_version = Some(group_version.clone());
			continue;
		}

		let Some(package) = package_by_id.get(decision.package_id.as_str()).copied() else {
			continue;
		};
		let config_id = package_config_id(package);
		let pkg_cfg = configuration.effective_package_prerelease(config_id);
		if !pkg_cfg.enabled {
			continue;
		}

		let base = resolve_package_prerelease_base(
			&planned,
			&pkg_cfg,
			state.and_then(|s| s.packages.get(&decision.package_id)),
			package,
		);
		let raw_latest = raw_package_by_id
			.get(decision.package_id.as_str())
			.and_then(|pkg| pkg.current_version.as_ref().filter(|v| !v.pre.is_empty()));
		let latest = state
			.and_then(|state| state.packages.get(&decision.package_id))
			.map(|entry| &entry.latest_prerelease)
			.or(raw_latest);
		decision.planned_version = Some(append_prerelease(&base, &pkg_cfg, latest)?);
	}

	Ok(())
}

fn synthesize_no_changeset_prerelease_plan_for_workspace(
	discovery: &DiscoveryReport,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> ReleasePlan {
	let mut plan = synthesize_no_changeset_prerelease_plan(discovery);
	let package_by_id = packages_by_id(&discovery.packages);
	plan.groups.retain(|group| {
		configuration
			.effective_group_prerelease(&group.group_id)
			.enabled
	});
	plan.decisions.retain(|decision| {
		package_by_id
			.get(decision.package_id.as_str())
			.is_some_and(|package| {
				configuration
					.effective_package_prerelease(package_config_id(package))
					.enabled
			})
	});
	plan
}

fn synthesize_no_changeset_prerelease_plan(discovery: &DiscoveryReport) -> ReleasePlan {
	let group_by_package = map_from_entries(discovery.version_groups.iter().flat_map(|group| {
		group
			.members
			.iter()
			.cloned()
			.map(move |member| (member, group.group_id.clone()))
	}));
	let groups = discovery
		.version_groups
		.iter()
		.filter_map(|group| {
			let planned_version = group
				.members
				.iter()
				.filter_map(|member| {
					discovery
						.packages
						.iter()
						.find(|package| package.id == *member)
				})
				.find_map(|package| package.current_version.clone())?;
			Some(PlannedVersionGroup {
				group_id: group.group_id.clone(),
				display_name: group.display_name.clone(),
				members: group.members.clone(),
				mismatch_detected: group.mismatch_detected,
				planned_version: Some(planned_version),
				recommended_bump: BumpSeverity::Patch,
			})
		})
		.collect::<Vec<_>>();
	let decisions = discovery
		.packages
		.iter()
		.filter_map(|package| {
			let planned_version = package.current_version.clone()?;
			Some(ReleaseDecision {
				package_id: package.id.clone(),
				trigger_type: "prerelease".to_string(),
				recommended_bump: BumpSeverity::Patch,
				planned_version: Some(planned_version),
				group_id: group_by_package.get(&package.id).cloned(),
				reasons: vec!["prerelease mode is enabled without changesets".to_string()],
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			})
		})
		.collect::<Vec<_>>();
	ReleasePlan {
		workspace_root: discovery.workspace_root.clone(),
		decisions,
		groups,
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	}
}

fn build_prerelease_state_update(
	root: &Path,
	cohort: &CohortSelector,
	plan: &ReleasePlan,
	discovery: &DiscoveryReport,
	previous: Option<&PrereleaseState>,
	config: &PrereleaseConfiguration,
	changeset_paths: &[PathBuf],
) -> MonochangeResult<PrereleasePreparedState> {
	let now = Utc::now().to_rfc3339();
	let mut state = PrereleaseState {
		schema_version: PRERELEASE_STATE_SCHEMA_VERSION,
		channel: config.channel.to_ascii_lowercase(),
		numbering: config.numbering,
		base: config.base,
		created_at: previous.map_or_else(|| now.clone(), |state| state.created_at.clone()),
		updated_at: now,
		packages: BTreeMap::new(),
		groups: BTreeMap::new(),
		// Switching channel starts a new series, so the first release of the new
		// channel presents every pending change again instead of only the delta since a
		// prerelease on the previous channel.
		release_note_changesets: previous
			.filter(|state| state.channel.eq_ignore_ascii_case(&config.channel))
			.map(|state| state.release_note_changesets.clone())
			.unwrap_or_default(),
		settled_changeset_targets: BTreeMap::new(),
	};
	state.release_note_changesets.extend(
		changeset_paths
			.iter()
			.map(|path| root_relative(root, path).display().to_string()),
	);
	let package_by_id = packages_by_id(&discovery.packages);

	for decision in &plan.decisions {
		let Some(latest) = decision.planned_version.clone() else {
			continue;
		};
		let Some(package) = package_by_id.get(decision.package_id.as_str()).copied() else {
			continue;
		};
		state.packages.insert(
			decision.package_id.clone(),
			PrereleaseStateEntry {
				original_stable: original_package_version(previous, package)
					.unwrap_or_else(|| stable_version(&latest)),
				planned_stable: stable_version(&latest),
				latest_prerelease: latest,
				channel: None,
				release_note_changesets: BTreeSet::new(),
			},
		);
	}

	for group in &plan.groups {
		let Some(latest) = group.planned_version.clone() else {
			continue;
		};
		state.groups.insert(
			group.group_id.clone(),
			PrereleaseStateEntry {
				original_stable: original_group_version(
					previous,
					&group.group_id,
					&discovery.packages,
				)
				.unwrap_or_else(|| stable_version(&latest)),
				planned_stable: stable_version(&latest),
				latest_prerelease: latest,
				channel: None,
				release_note_changesets: BTreeSet::new(),
			},
		);
	}

	// patch-coverage:ignore-start -- PrereleaseState contains only serializable primitives validated before construction.
	let content = serde_json::to_vec_pretty(&state).map_err(|error| {
		MonochangeError::Config(format!("failed to serialize prerelease state: {error}"))
	})?;
	// patch-coverage:ignore-end
	Ok(PrereleasePreparedState {
		state_update: FileUpdate {
			path: prerelease_state_path(root, cohort),
			content,
		},
	})
}

/// Build the updated prerelease state file of `cohort` for a workspace that may
/// mix normal stable packages and per-package/per-group prerelease packages.
///
/// Returns `Ok(None)` when no prerelease entries remain and
/// `prerelease_mode_applies` is `false` (in which case any existing state file
/// should be deleted).
#[allow(clippy::too_many_arguments)]
fn build_workspace_prerelease_state_update(
	root: &Path,
	cohort: &CohortSelector,
	prerelease_mode_applies: bool,
	plan: &ReleasePlan,
	planning_discovery: &DiscoveryReport,
	previous: Option<&PrereleaseState>,
	configuration: &monochange_core::WorkspaceConfiguration,
	changeset_paths: &[PathBuf],
	kept_changeset_paths: &BTreeSet<String>,
	change_signals: &[ChangeSignal],
) -> MonochangeResult<Option<PrereleasePreparedState>> {
	let package_by_id = packages_by_id(&planning_discovery.packages);

	// Fast path: pure workspace-wide prerelease mode with no per-package/per-group
	// overrides delegates to `build_prerelease_state_update` so JSON output stays
	// byte-for-byte identical to schema v1 snapshots.
	let has_any_target_override = configuration
		.packages
		.iter()
		.any(|package| package.prerelease.is_some())
		|| configuration
			.groups
			.iter()
			.any(|group| group.prerelease.is_some());
	if configuration.prerelease.enabled && !has_any_target_override {
		return build_prerelease_state_update(
			root,
			cohort,
			plan,
			planning_discovery,
			previous,
			&configuration.prerelease,
			changeset_paths,
		)
		.map(Some);
	}

	let now = Utc::now().to_rfc3339();
	let top_channel = configuration.prerelease.channel.to_ascii_lowercase();
	let mut state = PrereleaseState {
		schema_version: PRERELEASE_STATE_SCHEMA_VERSION,
		channel: top_channel.clone(),
		numbering: configuration.prerelease.numbering,
		base: configuration.prerelease.base,
		created_at: previous.map_or_else(|| now.clone(), |state| state.created_at.clone()),
		updated_at: now,
		packages: BTreeMap::new(),
		groups: BTreeMap::new(),
		release_note_changesets: BTreeSet::new(),
		settled_changeset_targets: BTreeMap::new(),
	};

	// Carry forward existing entries for prerelease-enabled targets that did not
	// release in this run; drop entries for targets that have graduated/disabled.
	if let Some(prev) = previous {
		for (package_id, entry) in &prev.packages {
			let still_enabled = package_by_id.get(package_id.as_str()).is_some_and(|pkg| {
				configuration
					.effective_package_prerelease(package_config_id(pkg))
					.enabled
			});
			if still_enabled {
				state.packages.insert(package_id.clone(), entry.clone());
			}
		}
		for (group_id, entry) in &prev.groups {
			if configuration.effective_group_prerelease(group_id).enabled {
				state.groups.insert(group_id.clone(), entry.clone());
			}
		}
		// Carry forward settled targets only for changeset files still kept on disk.
		for (rel_path, settled) in &prev.settled_changeset_targets {
			if kept_changeset_paths.contains(rel_path) {
				state
					.settled_changeset_targets
					.insert(rel_path.clone(), settled.clone());
			}
		}
	}

	// Collect workspace-relative changeset paths per package from active signals.
	let mut signal_paths_by_package = BTreeMap::<String, BTreeSet<String>>::new();
	for signal in change_signals {
		let rel_path = root_relative(root, &signal.source_path)
			.display()
			.to_string();
		signal_paths_by_package
			.entry(signal.package_id.clone())
			.or_default()
			.insert(rel_path);
	}

	let releasing_stable_packages = plan
		.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
		.filter(|decision| {
			package_by_id
				.get(decision.package_id.as_str())
				.is_some_and(|pkg| {
					!configuration
						.effective_package_prerelease(package_config_id(pkg))
						.enabled
				})
		})
		.map(|decision| decision.package_id.clone())
		.collect::<BTreeSet<_>>();

	// Record stable targets settled by this run in any kept shared changeset file.
	for signal in change_signals {
		let rel_path = root_relative(root, &signal.source_path)
			.display()
			.to_string();
		if kept_changeset_paths.contains(&rel_path)
			&& releasing_stable_packages.contains(&signal.package_id)
		{
			state
				.settled_changeset_targets
				.entry(rel_path)
				.or_default()
				.insert(signal.package_id.clone());
		}
	}

	for decision in &plan.decisions {
		if !decision.recommended_bump.is_release() {
			continue;
		}
		let Some(latest) = decision.planned_version.clone() else {
			continue;
		};
		let Some(package) = package_by_id.get(decision.package_id.as_str()).copied() else {
			continue;
		};
		let pkg_cfg = configuration.effective_package_prerelease(package_config_id(package));
		if !pkg_cfg.enabled {
			continue;
		}
		let entry_channel = pkg_cfg.channel.to_ascii_lowercase();
		let mut covered = previous
			.and_then(|prev| {
				prev.packages.get(&decision.package_id).and_then(|entry| {
					entry
						.effective_channel(prev)
						.eq_ignore_ascii_case(&entry_channel)
						.then(|| {
							if entry.channel.is_some() {
								entry.release_note_changesets.clone()
							} else {
								prev.release_note_changesets.clone()
							}
						})
				})
			})
			.unwrap_or_default();
		if let Some(paths) = signal_paths_by_package.get(&decision.package_id) {
			covered.extend(paths.iter().cloned());
		}
		state
			.release_note_changesets
			.extend(covered.iter().cloned());
		state.packages.insert(
			decision.package_id.clone(),
			PrereleaseStateEntry {
				original_stable: original_package_version(previous, package)
					.unwrap_or_else(|| stable_version(&latest)),
				planned_stable: stable_version(&latest),
				latest_prerelease: latest,
				channel: Some(entry_channel),
				release_note_changesets: covered,
			},
		);
	}

	for group in &plan.groups {
		if !group.recommended_bump.is_release() {
			continue;
		}
		let Some(latest) = group.planned_version.clone() else {
			continue;
		};
		let group_cfg = configuration.effective_group_prerelease(&group.group_id);
		if !group_cfg.enabled {
			continue;
		}
		let entry_channel = group_cfg.channel.to_ascii_lowercase();
		let mut covered = previous
			.and_then(|prev| {
				prev.groups.get(&group.group_id).and_then(|entry| {
					entry
						.effective_channel(prev)
						.eq_ignore_ascii_case(&entry_channel)
						.then(|| {
							if entry.channel.is_some() {
								entry.release_note_changesets.clone()
							} else {
								prev.release_note_changesets.clone()
							}
						})
				})
			})
			.unwrap_or_default();
		for member in &group.members {
			if let Some(paths) = signal_paths_by_package.get(member) {
				covered.extend(paths.iter().cloned());
			}
		}
		state
			.release_note_changesets
			.extend(covered.iter().cloned());
		state.groups.insert(
			group.group_id.clone(),
			PrereleaseStateEntry {
				original_stable: original_group_version(
					previous,
					&group.group_id,
					&planning_discovery.packages,
				)
				.unwrap_or_else(|| stable_version(&latest)),
				planned_stable: stable_version(&latest),
				latest_prerelease: latest,
				channel: Some(entry_channel),
				release_note_changesets: covered,
			},
		);
	}

	if state.packages.is_empty()
		&& state.groups.is_empty()
		&& state.settled_changeset_targets.is_empty()
		&& !prerelease_mode_applies
	{
		return Ok(None);
	}

	// patch-coverage:ignore-start -- PrereleaseState contains only serializable primitives validated before construction.
	let content = serde_json::to_vec_pretty(&state).map_err(|error| {
		MonochangeError::Config(format!("failed to serialize prerelease state: {error}"))
	})?;
	// patch-coverage:ignore-end
	Ok(Some(PrereleasePreparedState {
		state_update: FileUpdate {
			path: prerelease_state_path(root, cohort),
			content,
		},
	}))
}

/// Initialize a new monochange workspace.
///
/// Generates a starter `monochange.toml` with detected packages and groups.
/// When `provider` is specified, also configures source provider automation
/// and generates workflow files appropriate for that provider.
///
/// # Arguments
///
/// * `root` - Repository root directory
/// * `force` - Overwrite existing configuration if true
/// * `provider` - Optional source provider ("github", "gitlab", "gitea", or "forgejo")
///
/// # Errors
///
/// Returns an error if:
/// * Configuration already exists and force is false
/// * Multiple discovered packages share a directory
/// * Writing configuration or workflow files fails
#[must_use = "the initialization result must be checked"]
pub(crate) fn init_workspace(
	root: &Path,
	force: bool,
	provider: Option<&str>,
) -> MonochangeResult<InitWorkspaceResult> {
	let path = monochange_config::config_path(root);

	if path.exists() && !force {
		return Err(MonochangeError::Config(format!(
			"{} already exists; rerun with --force to overwrite it",
			path.display()
		)));
	}

	let remote = provider.and_then(|_| detect_remote_owner_repo(root));
	let content = render_annotated_init_config(root, provider, remote.as_ref())?;

	fs::write(&path, &content).map_err(|error| {
		MonochangeError::Io(format!("failed to write {}: {error}", path.display()))
	})?;

	let workflow_paths = if provider == Some("github") {
		write_github_workflows(root)?
	} else {
		Vec::new()
	};

	Ok(InitWorkspaceResult {
		config_path: path,
		workflow_paths,
	})
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct RemoteInfo {
	pub owner: String,
	pub repo: String,
}

/// Parse the git remote URL to extract owner and repo.
///
/// Supports SSH (`git@host:owner/repo.git`) and HTTPS
/// (`https://host/owner/repo.git`) formats.
pub(crate) fn detect_remote_owner_repo(root: &Path) -> Option<RemoteInfo> {
	let output = ProcessCommand::new(monochange_core::git::git_binary())
		.current_dir(root)
		.args(["remote", "get-url", "origin"])
		.output()
		.ok()?;

	if !output.status.success() {
		return None;
	}

	let url = String::from_utf8(output.stdout).ok()?.trim().to_string();
	parse_remote_url(&url)
}

pub(crate) fn parse_remote_url(url: &str) -> Option<RemoteInfo> {
	// Extract the "owner/repo" portion from various URL formats.
	let owner_repo = if let Some(rest) = url.strip_prefix("git@") {
		// git@github.com:owner/repo.git
		rest.split_once(':').map(|(_, path)| path.to_string())
	} else if url.starts_with("https://") || url.starts_with("http://") {
		// https://github.com/owner/repo.git
		url.split_once("//")
			.and_then(|(_, rest)| rest.split_once('/'))
			.map(|(_, path)| path.to_string())
	} else if url.starts_with("ssh://") {
		// ssh://git@github.com/owner/repo.git
		url.strip_prefix("ssh://")
			.and_then(|rest| rest.split_once('/'))
			.map(|(_, path)| path.to_string())
	} else {
		None
	}?;

	let owner_repo = owner_repo.strip_suffix(".git").unwrap_or(&owner_repo);
	let (owner, repo) = owner_repo.split_once('/')?;

	if owner.is_empty() || repo.is_empty() || repo.contains('/') {
		return None;
	}

	Some(RemoteInfo {
		owner: owner.to_string(),
		repo: repo.to_string(),
	})
}

const CHANGESET_POLICY_WORKFLOW: &str = include_str!("templates/changeset-policy.yml");
const RELEASE_WORKFLOW: &str = include_str!("templates/release.yml");

fn write_github_workflows(root: &Path) -> MonochangeResult<Vec<PathBuf>> {
	let workflows_dir = root.join(".github/workflows");
	fs::create_dir_all(&workflows_dir).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create {}: {error}",
			workflows_dir.display()
		))
	})?;

	let mut paths = Vec::new();
	for (name, content) in [
		("changeset-policy.yml", CHANGESET_POLICY_WORKFLOW),
		("release.yml", RELEASE_WORKFLOW),
	] {
		let path = workflows_dir.join(name);
		fs::write(&path, content).map_err(|error| {
			MonochangeError::Io(format!("failed to write {}: {error}", path.display()))
		})?;
		paths.push(path);
	}

	Ok(paths)
}

fn write_toml_array_items<I, S>(rendered: &mut String, values: I)
where
	I: IntoIterator<Item = S>,
	S: AsRef<str>,
{
	let mut first = true;

	for value in values {
		if first {
			first = false;
		} else {
			rendered.push_str(", ");
		}

		rendered.push_str(&render_toml_string(value.as_ref()));
	}
}

fn render_toml_string(value: &str) -> String {
	toml::Value::String(value.to_string()).to_string()
}

/// Render `value` as a TOML table key.
///
/// Returns the value unchanged when it is a legal TOML bare key
/// (`A-Za-z0-9_-`) and a double-quoted, escaped string otherwise, so ids like
/// `@acme/sdk` render as `[package."@acme/sdk"]` instead of invalid TOML.
fn render_toml_key(value: &str) -> String {
	let is_bare_key = !value.is_empty()
		&& value.chars().all(|character| {
			character.is_ascii_alphanumeric() || character == '_' || character == '-'
		});

	if is_bare_key {
		value.to_string()
	} else {
		render_toml_string(value)
	}
}

/// The minijinja template for `monochange init`, loaded at compile time.
///
/// SYNC: when configuration options are added, removed, or changed in
/// `monochange_core` or `monochange_config`, update `monochange.toml.template`
/// to document the new options.  See the `product-rules.md` agent rule
/// "keep init template in sync".
const INIT_TEMPLATE: &str = include_str!("monochange.toml.template");

/// Render a fully annotated `monochange.toml` from the init template with
/// discovered packages injected as context.
fn render_annotated_init_config(
	root: &Path,
	provider: Option<&str>,
	remote: Option<&RemoteInfo>,
) -> MonochangeResult<String> {
	let packages = discover_packages(root)?;
	let package_names = packages
		.iter()
		.map(|package| package.name.as_str())
		.collect::<BTreeSet<_>>();
	let mut template_packages = Vec::new();
	let mut package_ids = Vec::<String>::new();
	let mut package_paths = BTreeMap::new();

	for package in &packages {
		let manifest_dir = package.manifest_path.parent().unwrap_or(root).to_path_buf();
		let relative_dir = root_relative(root, &manifest_dir);

		if let Some(previous) = package_paths.insert(relative_dir.clone(), package) {
			return Err(MonochangeError::Config(format!(
				"cannot initialize multiple package owners at `{}`: `{}` ({}) and `{}` ({}). Move the packages into separate directories or create monochange.toml manually with one package owner for this path",
				relative_dir.display(),
				previous.name,
				previous.ecosystem.as_str(),
				package.name,
				package.ecosystem.as_str(),
			)));
		}

		let mut id = package.name.clone();

		if package_ids.contains(&id) {
			let base = format!("{}-{}", package.name, package.ecosystem.as_str());
			let mut suffix = 2;
			id.clone_from(&base);

			// Reserve native names even when their packages are discovered later.
			while package_ids.contains(&id) || package_names.contains(id.as_str()) {
				id = format!("{base}-{suffix}");
				suffix += 1;
			}
		}

		package_ids.push(id.clone());

		let pkg_type = package_type_for_ecosystem(package.ecosystem);
		let changelog = detect_default_changelog(root, &manifest_dir);

		let type_str = pkg_type.as_str();

		let mut entry = BTreeMap::new();
		entry.insert("id", json!(id));
		entry.insert("toml_key", json!(render_toml_key(&id)));
		entry.insert("path", json!(relative_dir.display().to_string()));
		entry.insert("type", json!(type_str));

		if let Some(cl) = changelog {
			entry.insert("changelog", json!(cl.display().to_string()));
		}

		template_packages.push(json!(entry));
	}

	let has_cargo = packages.iter().any(|p| p.ecosystem == Ecosystem::Cargo);
	let has_npm = packages.iter().any(|p| p.ecosystem == Ecosystem::Npm);
	let has_deno = packages.iter().any(|p| p.ecosystem == Ecosystem::Deno);
	let has_dart = packages.iter().any(|p| p.ecosystem == Ecosystem::Dart);
	let has_python = packages.iter().any(|p| p.ecosystem == Ecosystem::Python);
	let has_go = packages.iter().any(|p| p.ecosystem == Ecosystem::Go);
	let has_swift = packages.iter().any(|p| p.ecosystem == Ecosystem::Swift);
	let has_cocoapods = packages.iter().any(|p| p.ecosystem == Ecosystem::CocoaPods);
	let has_gradle = packages.iter().any(|p| p.ecosystem == Ecosystem::Gradle);

	let mut package_ids_toml = String::new();
	write_toml_array_items(&mut package_ids_toml, package_ids.iter());

	let context = json!({
		"packages": template_packages,
		"has_group": package_ids.len() > 1,
		"package_ids_toml": package_ids_toml,
		"has_cargo": has_cargo,
		"has_npm": has_npm,
		"has_deno": has_deno,
		"has_dart": has_dart,
		"has_python": has_python,
		"has_go": has_go,
		"has_swift": has_swift,
		"has_cocoapods": has_cocoapods,
		"has_gradle": has_gradle,
		"provider": provider.unwrap_or(""),
		"owner": remote.map_or("your-org", |r| r.owner.as_str()),
		"repo": remote.map_or("your-repo", |r| r.repo.as_str()),
	});

	let jinja_context = minijinja::Value::from_serialize(&context);
	let rendered = render_jinja_template(INIT_TEMPLATE, &jinja_context)?;

	// Collapse runs of 3+ blank lines down to 2 (one visual blank line)
	let mut collapsed = String::with_capacity(rendered.len());
	let mut consecutive_blanks = 0u32;

	for line in rendered.lines() {
		if line.trim().is_empty() {
			consecutive_blanks += 1;

			if consecutive_blanks <= 2 {
				collapsed.push('\n');
			}
		} else {
			consecutive_blanks = 0;
			collapsed.push_str(line);
			collapsed.push('\n');
		}
	}

	Ok(collapsed.trim_start().to_string())
}

// patch-coverage:ignore-start -- the signature line carries a zero-count llvm-cov region; the body below is exercised.
pub(crate) fn build_ecosystem_registry() -> EcosystemRegistry {
	// patch-coverage:ignore-end
	let mut registry = EcosystemRegistry::new();
	#[cfg(feature = "cargo")]
	registry.push_adapter(Box::new(CargoAdapter));
	#[cfg(feature = "npm")]
	registry.push_adapter(Box::new(NpmAdapter));
	#[cfg(feature = "deno")]
	registry.push_adapter(Box::new(DenoAdapter));
	#[cfg(feature = "dart")]
	registry.push_adapter(Box::new(DartAdapter));
	#[cfg(feature = "python")]
	registry.push_adapter(Box::new(PythonAdapter));
	#[cfg(feature = "go")]
	registry.push_adapter(Box::new(GoAdapter));
	#[cfg(feature = "swift")]
	registry.push_adapter(Box::new(monochange_swift::SwiftAdapter));
	#[cfg(feature = "cocoapods")]
	registry.push_adapter(Box::new(monochange_cocoapods::CocoaPodsAdapter));
	#[cfg(feature = "gradle")]
	registry.push_adapter(Box::new(monochange_gradle::GradleAdapter));
	registry
}

fn discover_packages(root: &Path) -> MonochangeResult<Vec<PackageRecord>> {
	let result = build_ecosystem_registry().discover_all(root)?;
	let mut packages = result.packages;

	normalize_package_ids(root, &mut packages);
	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);

	Ok(packages)
}

fn normalize_package_ids(root: &Path, packages: &mut [PackageRecord]) {
	for package in packages {
		let Some(relative_manifest) = relative_to_root(root, &package.manifest_path) else {
			continue;
		};
		package.id = format!(
			"{}:{}",
			package.ecosystem.as_str(),
			relative_manifest.display()
		);
	}
}

fn detect_default_changelog(root: &Path, manifest_dir: &Path) -> Option<PathBuf> {
	let candidates = [
		manifest_dir.join("CHANGELOG.md"),
		manifest_dir.join("changelog.md"),
	];

	for candidate in candidates {
		if candidate.exists() {
			return Some(root_relative(root, &candidate));
		}
	}

	None
}

#[allow(clippy::match_same_arms)]
fn package_type_for_ecosystem(ecosystem: Ecosystem) -> PackageType {
	match ecosystem {
		Ecosystem::Cargo => PackageType::Cargo,
		Ecosystem::Npm => PackageType::Npm,
		Ecosystem::Deno => PackageType::Deno,
		Ecosystem::Dart => PackageType::Dart,
		Ecosystem::Python => PackageType::Python,
		Ecosystem::Go => PackageType::Go,
		Ecosystem::Swift => PackageType::Swift,
		Ecosystem::CocoaPods => PackageType::CocoaPods,
		Ecosystem::Gradle => PackageType::Gradle,
		_ => PackageType::Cargo,
	}
}

#[test]
fn package_type_for_ecosystem_maps_python() {
	assert_eq!(
		package_type_for_ecosystem(Ecosystem::Python),
		PackageType::Python
	);
	assert_eq!(PackageType::Python.as_str(), "python");
	assert_eq!(package_type_for_ecosystem(Ecosystem::Go), PackageType::Go);
	assert_eq!(PackageType::Go.as_str(), "go");
}

#[test]
fn render_annotated_init_config_includes_go_package_type() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	fs::write(
		root.join("go.mod"),
		"module github.com/example/app\n\ngo 1.22\n",
	)
	.unwrap_or_else(|error| panic!("write go.mod: {error}"));

	let rendered = render_annotated_init_config(root, None, None)
		.unwrap_or_else(|error| panic!("render init config: {error}"));

	assert!(rendered.contains("type = \"go\""));
}

#[test]
fn render_annotated_init_config_includes_python_package_type() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	fs::write(
		root.join("pyproject.toml"),
		"[project]\nname = \"python-app\"\nversion = \"1.0.0\"\n",
	)
	.unwrap_or_else(|error| panic!("write pyproject: {error}"));

	let rendered = render_annotated_init_config(root, None, None)
		.unwrap_or_else(|error| panic!("render init config: {error}"));
	assert!(rendered.contains("type = \"python\""), "{rendered}");
}

// patch-coverage:ignore-start -- lockfile command availability matrix depends on optional ecosystem features and is covered by release tests.
pub(crate) fn build_lockfile_command_executions(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	packages: &[PackageRecord],
	plan: &ReleasePlan,
) -> MonochangeResult<(Vec<LockfileCommandExecution>, Vec<String>)> {
	let released_versions = released_versions_by_record_id(plan);
	#[cfg(feature = "cargo")]
	let warnings =
		incomplete_cargo_lockfile_warnings(root, configuration, packages, &released_versions);
	#[cfg(not(feature = "cargo"))]
	let warnings = Vec::new();
	#[cfg(feature = "cargo")]
	let cargo_executions = resolve_lockfile_command_executions(
		root,
		&configuration.cargo.lockfile_commands,
		packages.iter().any(|package| {
			package.ecosystem == Ecosystem::Cargo && released_versions.contains_key(&package.id)
		}),
	)?;
	#[cfg(feature = "npm")]
	let npm_executions = resolve_lockfile_command_executions(
		root,
		&configuration.npm.lockfile_commands,
		packages.iter().any(|package| {
			package.ecosystem == Ecosystem::Npm && released_versions.contains_key(&package.id)
		}),
	)?;
	#[cfg(feature = "deno")]
	let deno_executions = resolve_lockfile_command_executions(
		root,
		&configuration.deno.lockfile_commands,
		packages.iter().any(|package| {
			package.ecosystem == Ecosystem::Deno && released_versions.contains_key(&package.id)
		}),
	)?;
	#[cfg(feature = "dart")]
	let dart_executions = resolve_lockfile_command_executions(
		root,
		&configuration.dart.lockfile_commands,
		packages.iter().any(|package| {
			matches!(package.ecosystem, Ecosystem::Dart)
				&& released_versions.contains_key(&package.id)
		}),
	)?;
	#[cfg(feature = "python")]
	let python_executions = resolve_lockfile_command_executions(
		root,
		&configuration.python.lockfile_commands,
		packages.iter().any(|package| {
			package.ecosystem == Ecosystem::Python && released_versions.contains_key(&package.id)
		}),
	)?;
	#[cfg(feature = "go")]
	let go_executions = resolve_lockfile_command_executions(
		root,
		&configuration.go.lockfile_commands,
		packages.iter().any(|package| {
			package.ecosystem == Ecosystem::Go && released_versions.contains_key(&package.id)
		}),
	)?;
	let mut executions = Vec::new();
	#[cfg(feature = "cargo")]
	executions.extend(cargo_executions);
	#[cfg(feature = "npm")]
	executions.extend(npm_executions);
	#[cfg(feature = "deno")]
	executions.extend(deno_executions);
	#[cfg(feature = "dart")]
	executions.extend(dart_executions);
	#[cfg(feature = "python")]
	executions.extend(python_executions);
	#[cfg(feature = "go")]
	executions.extend(go_executions);

	for (ecosystem, settings) in [
		(Ecosystem::Swift, &configuration.swift),
		(Ecosystem::CocoaPods, &configuration.cocoapods),
		(Ecosystem::Gradle, &configuration.gradle),
	] {
		executions.extend(resolve_lockfile_command_executions(
			root,
			&settings.lockfile_commands,
			packages.iter().any(|package| {
				package.ecosystem == ecosystem && released_versions.contains_key(&package.id)
			}),
		)?);
	}

	Ok((dedup_lockfile_command_executions(executions), warnings))
}
// patch-coverage:ignore-end
#[cfg(feature = "cargo")]
fn incomplete_cargo_lockfile_warnings(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	packages: &[PackageRecord],
	released_versions: &BTreeMap<String, String>,
) -> Vec<String> {
	if !configuration.cargo.lockfile_commands.is_empty() {
		return Vec::new();
	}

	let released_packages = packages
		.iter()
		.filter(|package| {
			package.ecosystem == Ecosystem::Cargo && released_versions.contains_key(&package.id)
		})
		.collect::<Vec<_>>();

	if released_packages.is_empty() {
		return Vec::new();
	}

	let mut packages_by_lockfile: BTreeMap<PathBuf, Vec<&PackageRecord>> = BTreeMap::new();
	let mut released_lockfiles: BTreeSet<PathBuf> = BTreeSet::new();

	for package in packages
		.iter()
		.filter(|package| package.ecosystem == Ecosystem::Cargo)
	{
		let is_released = released_versions.contains_key(&package.id);
		for lockfile in monochange_cargo::discover_lockfiles(package) {
			if is_released {
				released_lockfiles.insert(lockfile.clone());
			}
			packages_by_lockfile
				.entry(lockfile)
				.or_default()
				.push(package);
		}
	}

	let mut warned_lockfiles = BTreeSet::new();
	let mut warnings = Vec::new();

	for lockfile in released_lockfiles {
		let shared_packages = packages_by_lockfile
			.get(&lockfile)
			.map_or(&[][..], Vec::as_slice);

		if !monochange_cargo::lockfile_requires_command_refresh(&lockfile, shared_packages) {
			continue;
		}

		let relative_lockfile = root_relative(root, &lockfile);

		if warned_lockfiles.insert(relative_lockfile.clone()) {
			warnings.push(format!(
				"`{}` still looks incomplete after monochange rewrote it directly; run `cargo generate-lockfile`, `cargo check`, or configure `[ecosystems.cargo].lockfile_commands` if you want cargo to refresh it automatically",
				relative_lockfile.display(),
			));
		}
	}

	warnings
}

fn resolve_lockfile_command_executions(
	root: &Path,
	configured_commands: &[LockfileCommandDefinition],
	has_released_packages: bool,
) -> MonochangeResult<Vec<LockfileCommandExecution>> {
	if !has_released_packages || configured_commands.is_empty() {
		return Ok(Vec::new());
	}

	configured_commands
		.iter()
		.map(|command| {
			let cwd = command
				.cwd
				.as_ref()
				.map_or_else(|| root.to_path_buf(), |cwd| resolve_config_path(root, cwd));
			Ok(LockfileCommandExecution {
				command: command.command.clone(),
				cwd,
				shell: command.shell.clone(),
			})
		})
		.collect()
}

fn dedup_lockfile_command_executions(
	executions: Vec<LockfileCommandExecution>,
) -> Vec<LockfileCommandExecution> {
	let mut seen = BTreeSet::new();
	let mut deduped = Vec::new();

	for execution in executions {
		let key = format!(
			"{}::{:?}::{}",
			execution.cwd.display(),
			execution.shell,
			execution.command,
		);

		if seen.insert(key) {
			deduped.push(execution);
		}
	}

	deduped
}

#[must_use = "the validation result must be checked"]
#[cfg(feature = "cargo")]
pub(crate) fn validate_cargo_workspace_version_groups_with_config(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> MonochangeResult<()> {
	if configuration.packages.is_empty() {
		return Ok(());
	}

	let cargo_paths: Vec<PathBuf> = configuration
		.packages
		.iter()
		.filter(|package| package.package_type == PackageType::Cargo)
		.map(|package| root.join(&package.path))
		.collect();

	if cargo_paths.len() < 2 {
		return Ok(());
	}

	let mut packages: Vec<PackageRecord> =
		monochange_cargo::load_configured_cargo_packages(root, &cargo_paths)?
			.into_iter()
			.flatten()
			.collect();

	if packages.len() < 2 {
		return Ok(());
	}

	apply_version_groups(&mut packages, configuration)?;

	monochange_cargo::validate_workspace_version_groups(&packages)
}

/// Discover all supported packages, dependency edges, and configured groups.
#[tracing::instrument(skip_all)]
#[must_use = "the discovery result must be checked"]
pub fn discover_workspace(root: &Path) -> MonochangeResult<DiscoveryReport> {
	let configuration = load_workspace_configuration(root)?;
	discover_workspace_with_configuration(root, &configuration)
}

/// Discover all packages for an already-loaded workspace configuration.
///
/// Sharing one configuration load across discovery and follow-up passes (such
/// as `versions sync` tag seeding) keeps command dispatch from paying for
/// repeated configuration parsing.
pub(crate) fn discover_workspace_with_configuration(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> MonochangeResult<DiscoveryReport> {
	let discovery =
		build_ecosystem_registry().discover_all_for_configuration(root, configuration)?;
	let mut warnings = discovery.warnings;
	let mut packages = monochange_core::filter_discovered_packages_by_ecosystem_settings(
		root,
		configuration,
		discovery.packages,
		&mut warnings,
	);
	normalize_package_ids(root, &mut packages);
	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);

	let (version_groups, version_group_warnings) =
		apply_version_groups(&mut packages, configuration)?;
	warnings.extend(version_group_warnings);
	let dependencies = materialize_dependency_edges(&packages);
	tracing::info!(
		packages = packages.len(),
		warnings = warnings.len(),
		"workspace discovery complete"
	);

	Ok(DiscoveryReport {
		workspace_root: root.to_path_buf(),
		packages,
		dependencies,
		version_groups,
		warnings,
	})
}

/// Discover just the packages that release planning actually needs.
///
/// Performance note:
/// the generic discovery command intentionally walks the full repository so
/// `monochange discover` can surface every supported package it finds. That behavior is
/// expensive in monochange's own repo because fixtures contain many extra
/// manifests across multiple ecosystems. Release planning already has explicit
/// package definitions, so re-running whole-repo discovery turned `monochange release
/// --dry-run` into mostly filesystem scanning.
///
/// This helper keeps the broad `discover_workspace()` behavior for discovery-
/// oriented commands while giving release planning a path that parses only the
/// configured package manifests. The comment is intentionally explicit so future
/// refactors do not “simplify” the code back to a full repo walk.
pub(crate) fn discover_release_workspace(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> MonochangeResult<DiscoveryReport> {
	if configuration.packages.is_empty() {
		return discover_workspace(root);
	}

	let registry = build_ecosystem_registry();
	let mut packages = Vec::with_capacity(configuration.packages.len());
	let mut by_ecosystem: BTreeMap<Ecosystem, Vec<(&monochange_core::PackageDefinition, PathBuf)>> =
		BTreeMap::new();

	for package_definition in &configuration.packages {
		let path = root.join(&package_definition.path);
		if package_definition.package_type == PackageType::GitHubActions {
			packages.push(load_configured_github_actions_package(
				root,
				&path,
				package_definition,
			)?);
			continue;
		}
		by_ecosystem
			.entry(package_definition.package_type.into())
			.or_default()
			.push((package_definition, path));
	}

	for (ecosystem, entries) in by_ecosystem {
		let paths: Vec<PathBuf> = entries.iter().map(|(_, path)| path.clone()).collect();
		let loaded = registry.load_configured_batch(root, &paths, ecosystem)?;
		for ((package_definition, _), record) in entries.into_iter().zip(loaded) {
			let record = record.ok_or_else(|| {
				MonochangeError::Discovery(format!(
					"configured package `{}` at {} could not be discovered",
					package_definition.id,
					package_definition.path.display()
				))
			})?;
			packages.push(record);
		}
	}

	normalize_package_ids(root, &mut packages);
	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);
	let (version_groups, warnings) = apply_version_groups(&mut packages, configuration)?;
	let dependencies = materialize_dependency_edges(&packages);
	Ok(DiscoveryReport {
		workspace_root: root.to_path_buf(),
		packages,
		dependencies,
		version_groups,
		warnings,
	})
}

// patch-coverage:ignore-start -- the github_actions loader is exercised through
// unit tests and the github_actions_release integration suite; llvm-cov
// attributes the function-exit region to a blank line after the return.
/// Load the package record for a configured `type = "github_actions"` package.
///
/// GitHub Actions releases are tag-and-release only: an `action.yml` carries no
/// version field, so the record synthesizes a manifest id from the action
/// manifest (or the package directory when none exists) and leaves
/// `current_version` to the tag-based seeding pass.
fn load_configured_github_actions_package(
	root: &Path,
	package_path: &Path,
	package_definition: &monochange_core::PackageDefinition,
) -> MonochangeResult<PackageRecord> {
	if !package_path.is_dir() {
		return Err(MonochangeError::Discovery(format!(
			"configured package `{}` at {} does not exist",
			package_definition.id,
			package_definition.path.display()
		)));
	}

	let manifest_path = ["action.yml", "action.yaml"]
		.iter()
		.map(|name| package_path.join(name))
		.find(|path| path.is_file())
		.unwrap_or_else(|| package_path.join("action.yml"));
	let name = package_definition.id.clone();
	let mut record = PackageRecord::new(
		monochange_core::Ecosystem::Go,
		&name,
		monochange_core::normalize_path(&manifest_path),
		monochange_core::normalize_path(root),
		None,
		monochange_core::PublishState::Public,
	);
	record
		.metadata
		.insert("config_id".to_string(), package_definition.id.clone());
	Ok(record)
}
// patch-coverage:ignore-end
/// Return `true` when the global `[source.pull_requests]` strategy is `cut`.
fn source_uses_cut_strategy(configuration: &monochange_core::WorkspaceConfiguration) -> bool {
	configuration
		.source
		.as_ref()
		.is_some_and(|source| source.pull_requests.strategy.is_cut())
}

/// Return `true` when `owner_id`'s cohort releases with the frozen `cut`
/// strategy.
fn owner_uses_cut_strategy(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	owner_id: &str,
) -> bool {
	let cohort_id = loaded.cohort_for_owner(owner_id);

	if let Some(cohort) = loaded
		.resolved_cohorts
		.iter()
		.find(|cohort| cohort.id == cohort_id)
	{
		return cohort.pull_requests.strategy.is_cut();
	}

	if let Some(overridden) = loaded
		.cohorts
		.iter()
		.find(|cohort| cohort.id == cohort_id)
		.and_then(|cohort| cohort.pull_requests.strategy)
	{
		return overridden.is_cut();
	}

	source_uses_cut_strategy(&loaded.configuration)
}

/// Seed release baselines for packages whose versions live in git tags.
///
/// Tag-versioned ecosystems (currently Go) and `version_source = "tag"`
/// packages carry no version in their manifest, so without this pass release
/// planning would silently drop them: their `current_version` stays `None` and
/// no release target is built. The baseline is the highest existing tag
/// matching the release owner's tag format — the same tags `tag-release`
/// creates — falling back to the configured `initial_version` when no tag
/// exists yet.
pub(crate) fn workspace_needs_tag_seeding(
	configuration: &monochange_core::WorkspaceConfiguration,
	discovery: &DiscoveryReport,
) -> bool {
	source_uses_cut_strategy(configuration)
		|| discovery
			.packages
			.iter()
			.any(|package| package_reads_version_from_tags(package, configuration))
}

fn workspace_needs_tag_seeding_with_loaded(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	discovery: &DiscoveryReport,
) -> bool {
	if !loaded.has_cohorts() {
		return workspace_needs_tag_seeding(&loaded.configuration, discovery);
	}

	discovery.packages.iter().any(|package| {
		let config_id = tag_seed_config_id(package);
		let identity = loaded.configuration.effective_release_identity(config_id);
		let reads_from_tags = identity
			.as_ref()
			.is_some_and(|identity| identity.version_source.reads_from_tags())
			|| package.ecosystem.versions_from_tags();

		reads_from_tags
			|| identity.is_some_and(|identity| {
				identity.tag && owner_uses_cut_strategy(loaded, &identity.owner_id)
			})
	})
}

async fn seed_versions_from_release_tags(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	unsynced: &[release_cut::PublishedReleaseRecord],
	discovery: &mut DiscoveryReport,
) {
	if !workspace_needs_tag_seeding_with_loaded(loaded, discovery) {
		return;
	}

	let sorted_tags = load_sorted_tags(root).await;
	seed_cohort_versions_from_tag_list(loaded, cohort, unsynced, &sorted_tags, discovery);
}

/// Seed the versions that a release of `cohort` starts from.
///
/// The cohort continues from its newest tag. Another cohort only counts with the
/// version that is checked out: a published cut that is not synced yet would
/// otherwise raise dependency constraints to a version the workspace does not
/// have.
fn seed_cohort_versions_from_tag_list(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	unsynced: &[release_cut::PublishedReleaseRecord],
	sorted_tags: &[String],
	discovery: &mut DiscoveryReport,
) {
	let is_selected =
		|owner_id: &str| !loaded.has_cohorts() || loaded.cohort_for_owner(owner_id) == cohort.id();
	let unsynced_tags = unsynced
		.iter()
		.flat_map(|published| &published.record.release_targets)
		.map(|target| target.tag_name.as_str())
		.collect::<BTreeSet<_>>();
	let synced_tags = sorted_tags
		.iter()
		.filter(|tag| !unsynced_tags.contains(tag.as_str()))
		.cloned()
		.collect::<Vec<_>>();

	seed_versions_from_tag_list_with_owner_strategy(
		&loaded.configuration,
		discovery,
		|owner_id| {
			if is_selected(owner_id) {
				sorted_tags
			} else {
				&synced_tags
			}
		},
		|owner_id| is_selected(owner_id) && owner_uses_cut_strategy(loaded, owner_id),
	);
}

/// Load release tags sorted by version (newest first) without an async runtime.
///
/// Commands like `monochange versions sync` run outside the async release
/// pipeline, so they need a blocking variant of `load_sorted_tags`.
pub(crate) fn load_sorted_tags_sync(root: &Path) -> Vec<String> {
	if has_no_git_tags_fast(root) {
		return Vec::new();
	}

	let output = monochange_core::git::git_command(root)
		.args(["tag", "--list", "--sort=-v:refname"])
		.output();
	sorted_tags_from_git_output(output)
}

/// Turn a `git tag` result into the sorted tag list.
///
/// Split from `load_sorted_tags_sync` so both failure shapes — a command that
/// could not run at all, and a command that ran and failed — are reachable from
/// a test without needing to make `git` disappear from the machine.
fn sorted_tags_from_git_output(output: std::io::Result<std::process::Output>) -> Vec<String> {
	let Ok(output) = output else {
		return Vec::new();
	};

	if !output.status.success() {
		return Vec::new();
	}

	parse_sorted_tag_lines(&output.stdout)
}

/// Release config id for tag-based version seeding.
fn tag_seed_config_id(package: &PackageRecord) -> &str {
	package
		.metadata
		.get("config_id")
		.map_or(package.id.as_str(), String::as_str)
}

/// Whether release planning resolves `package`'s baseline from git tags.
fn package_reads_version_from_tags(
	package: &PackageRecord,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> bool {
	let config_id = tag_seed_config_id(package);
	configuration
		.effective_release_identity(config_id)
		.is_some_and(|identity| identity.version_source.reads_from_tags())
		|| package.ecosystem.versions_from_tags()
}

/// Seed tag-resolved versions into `discovery` using the global source
/// strategy for configuration-only callers such as `monochange versions sync`.
pub(crate) fn seed_versions_from_tag_list(
	configuration: &monochange_core::WorkspaceConfiguration,
	discovery: &mut DiscoveryReport,
	sorted_tags: &[String],
) {
	let global_cut_strategy = source_uses_cut_strategy(configuration);
	seed_versions_from_tag_list_with_owner_strategy(
		configuration,
		discovery,
		|_| sorted_tags,
		|_| global_cut_strategy,
	);
}

/// Seed tag-resolved versions into `discovery` for tag-versioned packages and
/// cut owners whose `main` branch has not yet synced a recently published
/// release tag. `sorted_tags` returns the tags to consider for a release owner.
fn seed_versions_from_tag_list_with_owner_strategy<'a>(
	configuration: &monochange_core::WorkspaceConfiguration,
	discovery: &mut DiscoveryReport,
	sorted_tags: impl Fn(&str) -> &'a [String],
	owner_uses_cut: impl Fn(&str) -> bool,
) {
	for package in &mut discovery.packages {
		let config_id = tag_seed_config_id(package);
		let identity = configuration.effective_release_identity(config_id);
		let reads_from_tags = identity
			.as_ref()
			.is_some_and(|identity| identity.version_source.reads_from_tags())
			|| package.ecosystem.versions_from_tags();
		let Some(package_definition) = configuration.package_by_id(config_id) else {
			continue;
		};
		let Some(identity) = identity else {
			continue;
		};
		let seeds_from_cut = owner_uses_cut(&identity.owner_id);

		if !reads_from_tags && !seeds_from_cut {
			continue;
		}

		if !identity.tag {
			continue;
		}

		let ecosystem = if identity.owner_kind == ReleaseOwnerKind::Group {
			"group"
		} else {
			package_definition.package_type.as_str()
		};

		let Some((_, version)) = latest_release_tag_in(
			sorted_tags(&identity.owner_id),
			&identity.owner_id,
			ecosystem,
			&identity.version_format,
		) else {
			if !reads_from_tags {
				continue;
			}

			if let Some(initial_version) = identity.initial_version.as_ref() {
				package.current_version = Some(initial_version.clone());
				continue;
			}

			if package.current_version.is_none() {
				let pattern = resolved_release_tag_template(
					&identity.owner_id,
					ecosystem,
					&identity.version_format,
				)
				.replace("{{ version }}", "<version>");
				discovery.warnings.push(format!(
					"no release tag matching `{pattern}` found for package `{config_id}`; tag an initial release or set `initial_version` so the version baseline can be resolved"
				));
			}

			continue;
		};

		if reads_from_tags
			|| package
				.current_version
				.as_ref()
				.is_none_or(|current| &version > current)
		{
			package.current_version = Some(version);
		}
	}
}

/// Parameters for creating a `.changeset/*.md` file through the library API.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct AddChangeFileRequest<'a> {
	pub package_refs: &'a [String],
	pub bump: BumpSeverity,
	pub reason: &'a str,
	#[builder(default)]
	pub version: Option<&'a str>,
	#[builder(default)]
	pub change_type: Option<&'a str>,
	#[builder(default)]
	pub caused_by: &'a [String],
	#[builder(default)]
	pub details: Option<&'a str>,
	#[builder(default)]
	pub output: Option<&'a Path>,
}

/// A rendered changeset file that has not been written to disk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlannedChangeFile {
	/// Path the changeset would be written to, relative resolution included.
	pub path: PathBuf,
	/// Rendered changeset markdown content.
	pub content: String,
}

/// Plan one or more changeset markdown files for one or more package or group
/// ids without writing anything to disk.
///
/// When release cohorts are configured and the selected targets span multiple
/// cohorts, this automatically splits the targets into one changeset file per
/// cohort so invariant 5 (one cohort per changeset) is preserved.
pub fn plan_change_files(
	root: &Path,
	request: AddChangeFileRequest<'_>,
) -> MonochangeResult<Vec<PlannedChangeFile>> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root)?;
	let configuration = &loaded.configuration;
	let all_configured = request.package_refs.iter().all(|package_ref| {
		configuration
			.groups
			.iter()
			.any(|group| group.id == *package_ref)
			|| configuration
				.packages
				.iter()
				.any(|package| package.id == *package_ref)
	});
	let discovered_packages = if all_configured {
		Vec::new()
	} else {
		discover_workspace_with_configuration(root, configuration)?.packages
	};
	let packages = canonical_change_packages(
		root,
		request.package_refs,
		configuration,
		&discovered_packages,
	)?;

	if let Some(version) = request.version {
		Version::parse(version).map_err(|error| {
			MonochangeError::Config(format!(
				"invalid explicit version `{version}` passed to `change`: {error}"
			))
		})?;
	}

	let grouped_by_cohort = if loaded.has_cohorts() {
		let mut by_cohort = BTreeMap::<String, Vec<String>>::new();

		for package in &packages {
			let cohort_id = loaded.cohort_for_target(package);
			by_cohort
				.entry(cohort_id.to_string())
				.or_default()
				.push(package.clone());
		}

		by_cohort
	} else {
		BTreeMap::from([(
			monochange_core::cohort::DEFAULT_COHORT_ID.to_string(),
			packages.clone(),
		)])
	};

	if grouped_by_cohort.len() <= 1 {
		let output_path = request
			.output
			.map_or_else(|| default_change_path(root, &packages), Path::to_path_buf);
		let content = render_changeset_markdown(
			configuration,
			&packages,
			request.bump,
			request.version,
			request.reason,
			request.change_type,
			request.caused_by,
			request.details,
		)?;

		return Ok(vec![PlannedChangeFile {
			path: output_path,
			content,
		}]);
	}

	let mut planned = Vec::with_capacity(grouped_by_cohort.len());
	let mut used_paths = BTreeSet::new();

	for (cohort_id, cohort_packages) in grouped_by_cohort {
		let output_path = match request.output {
			Some(base_output) => split_change_output_path(base_output, &cohort_id),
			None => default_change_path_for_cohort(root, &cohort_packages, &cohort_id, &used_paths),
		};

		used_paths.insert(output_path.clone());
		let content = render_changeset_markdown(
			configuration,
			&cohort_packages,
			request.bump,
			request.version,
			request.reason,
			request.change_type,
			request.caused_by,
			request.details,
		)?;
		planned.push(PlannedChangeFile {
			path: output_path,
			content,
		});
	}

	Ok(planned)
}

/// Plan a changeset markdown file for one or more package or group ids
/// without writing anything to disk.
///
/// Runs the same validation and rendering as [`add_change_file`] so a planned
/// file is guaranteed to be writable when the write is performed later.
pub fn plan_change_file(
	root: &Path,
	request: AddChangeFileRequest<'_>,
) -> MonochangeResult<PlannedChangeFile> {
	let mut planned = plan_change_files(root, request)?;

	if planned.len() == 1 {
		return Ok(planned.remove(0));
	}

	Err(MonochangeError::Config(format!(
		"selected targets span {} release cohorts and require multiple changeset files; use `plan_change_files` or pass targets from a single cohort",
		planned.len()
	)))
}

fn write_planned_change_file(planned: &PlannedChangeFile) -> MonochangeResult<()> {
	// patch-coverage:ignore-start -- the create and write failures are exercised by
	// the change-file failure tests; llvm-cov attributes a zero-count region to the
	// `if let` fall-through that no execution can reach.
	if let Some(parent) = planned.path.parent() {
		let created = fs::create_dir_all(parent).map_err(|error| {
			MonochangeError::Io(format!("failed to create {}: {error}", parent.display()))
		});
		created?;
	}

	// patch-coverage:ignore-end
	fs::write(&planned.path, &planned.content).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to write {}: {error}",
			planned.path.display()
		))
	})
}

/// Create one or more changeset markdown files, automatically splitting across
/// release cohorts when targets belong to different cohorts.
pub fn add_change_files(
	root: &Path,
	request: AddChangeFileRequest<'_>,
) -> MonochangeResult<Vec<PathBuf>> {
	let planned_files = plan_change_files(root, request)?;
	let mut paths = Vec::with_capacity(planned_files.len());

	for planned in planned_files {
		write_planned_change_file(&planned)?;
		paths.push(planned.path);
	}

	Ok(paths)
}

/// Create a changeset markdown file for one or more package or group ids.
pub fn add_change_file(
	root: &Path,
	request: AddChangeFileRequest<'_>,
) -> MonochangeResult<PathBuf> {
	let planned = plan_change_file(root, request)?;
	write_planned_change_file(&planned)?;
	Ok(planned.path)
}

fn clone_interactive_target(
	target: &interactive::InteractiveTarget,
) -> interactive::InteractiveTarget {
	interactive::InteractiveTarget {
		id: target.id.clone(),
		bump: target.bump,
		version: target.version.clone(),
		change_type: target.change_type.clone(),
	}
}

/// Plan one or more interactive changeset markdown files without writing
/// anything to disk, automatically splitting across release cohorts when
/// targets span multiple cohorts.
pub(crate) fn plan_interactive_change_files(
	root: &Path,
	result: &interactive::InteractiveChangeResult,
	output: Option<&Path>,
) -> MonochangeResult<Vec<PlannedChangeFile>> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root)?;
	let configuration = &loaded.configuration;

	let grouped_by_cohort = if loaded.has_cohorts() {
		let mut by_cohort = BTreeMap::<String, Vec<interactive::InteractiveTarget>>::new();

		for target in &result.targets {
			let cohort_id = loaded.cohort_for_target(&target.id);
			by_cohort
				.entry(cohort_id.to_string())
				.or_default()
				.push(clone_interactive_target(target));
		}

		by_cohort
	} else {
		BTreeMap::from([(
			monochange_core::cohort::DEFAULT_COHORT_ID.to_string(),
			result
				.targets
				.iter()
				.map(clone_interactive_target)
				.collect(),
		)])
	};

	if grouped_by_cohort.len() <= 1 {
		let output_path = output.map_or_else(
			|| {
				default_change_path_for_ref(
					root,
					result.targets.first().map(|target| target.id.as_str()),
				)
			},
			Path::to_path_buf,
		);
		let content = render_interactive_changeset_markdown(configuration, result)?;

		return Ok(vec![PlannedChangeFile {
			path: output_path,
			content,
		}]);
	}

	let mut planned = Vec::with_capacity(grouped_by_cohort.len());
	let mut used_paths = BTreeSet::new();

	for (cohort_id, targets) in grouped_by_cohort {
		let target_ids: Vec<String> = targets.iter().map(|target| target.id.clone()).collect();

		let output_path = match output {
			Some(base_output) => split_change_output_path(base_output, &cohort_id),
			None => default_change_path_for_cohort(root, &target_ids, &cohort_id, &used_paths),
		};

		used_paths.insert(output_path.clone());
		let cohort_result = interactive::InteractiveChangeResult {
			targets,
			reason: result.reason.clone(),
			details: result.details.clone(),
			caused_by: result.caused_by.clone(),
		};
		let content = render_interactive_changeset_markdown(configuration, &cohort_result)?;
		planned.push(PlannedChangeFile {
			path: output_path,
			content,
		});
	}

	Ok(planned)
}

pub(crate) fn add_interactive_change_files(
	root: &Path,
	result: &interactive::InteractiveChangeResult,
	output: Option<&Path>,
) -> MonochangeResult<Vec<PathBuf>> {
	let planned_files = plan_interactive_change_files(root, result, output)?;
	let mut paths = Vec::with_capacity(planned_files.len());

	for planned in planned_files {
		write_planned_change_file(&planned)?;
		paths.push(planned.path);
	}

	Ok(paths)
}

pub(crate) fn change_type_default_bump(
	configuration: &monochange_core::WorkspaceConfiguration,
	_target_id: &str,
	change_type: &str,
) -> Option<BumpSeverity> {
	let changelog = &configuration.changelog;
	changelog.types.get(change_type).map(|typ| typ.bump)
}

fn is_plain_changeset_target_key(target_id: &str) -> bool {
	target_id
		.chars()
		.all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
}

fn push_double_quoted_yaml_string(rendered: &mut String, value: &str) {
	rendered.push('"');

	for character in value.chars() {
		match character {
			'\\' => rendered.push_str("\\\\"),
			'"' => rendered.push_str("\\\""),
			_ => rendered.push(character),
		}
	}

	rendered.push('"');
}

fn push_changeset_target_key(rendered: &mut String, target_id: &str) {
	if is_plain_changeset_target_key(target_id) {
		rendered.push_str(target_id);
	} else {
		push_double_quoted_yaml_string(rendered, target_id);
	}
}

fn push_caused_by_list(rendered: &mut String, caused_by: &[String]) {
	for (index, reference) in caused_by.iter().enumerate() {
		if index > 0 {
			rendered.push_str(", ");
		}

		push_double_quoted_yaml_string(rendered, reference);
	}
}

fn push_caused_by_line(rendered: &mut String, caused_by: &[String]) {
	rendered.push_str("  caused_by: [");
	push_caused_by_list(rendered, caused_by);
	rendered.push_str("]\n");
}

fn push_target_object_start(rendered: &mut String, target_id: &str) {
	push_changeset_target_key(rendered, target_id);
	rendered.push_str(":\n");
}

pub(crate) fn push_change_target_markdown(
	rendered: &mut String,
	configuration: &monochange_core::WorkspaceConfiguration,
	target_id: &str,
	bump: BumpSeverity,
	version: Option<&str>,
	change_type: Option<&str>,
	caused_by: &[String],
) -> MonochangeResult<()> {
	if change_type.is_none()
		&& version.is_none()
		&& bump == BumpSeverity::None
		&& caused_by.is_empty()
	{
		return Err(MonochangeError::Config(format!(
			"target `{target_id}` must not use a `none` bump without also declaring `type`, `version`, or `caused_by`"
		)));
	}

	let forced_object_syntax = !caused_by.is_empty();

	// Handle explicit change type
	if let Some(change_type) = change_type.filter(|value| !value.trim().is_empty()) {
		let default_bump = change_type_default_bump(configuration, target_id, change_type)
			.ok_or_else(|| {
				MonochangeError::Config(format!(
					"target `{target_id}` uses unknown change type `{change_type}`"
				))
			})?;

		if !forced_object_syntax && version.is_none() && bump == default_bump {
			push_changeset_target_key(rendered, target_id);
			rendered.push_str(": ");
			rendered.push_str(change_type);
			rendered.push('\n');

			return Ok(());
		}

		push_target_object_start(rendered, target_id);

		if bump != BumpSeverity::None {
			let _ = writeln!(rendered, "  bump: {bump}");
		}

		let _ = writeln!(rendered, "  type: {change_type}");

		if let Some(version) = version {
			let _ = writeln!(rendered, "  version: \"{version}\"");
		}

		if forced_object_syntax {
			push_caused_by_line(rendered, caused_by);
		}

		return Ok(());
	}

	if let Some(version) = version {
		push_target_object_start(rendered, target_id);

		if bump != BumpSeverity::None {
			let _ = writeln!(rendered, "  bump: {bump}");
		}

		let _ = writeln!(rendered, "  version: \"{version}\"");

		if forced_object_syntax {
			push_caused_by_line(rendered, caused_by);
		}

		return Ok(());
	}

	if forced_object_syntax {
		push_target_object_start(rendered, target_id);
		let _ = writeln!(rendered, "  bump: {bump}");
		push_caused_by_line(rendered, caused_by);

		return Ok(());
	}

	push_changeset_target_key(rendered, target_id);
	rendered.push_str(": ");
	let _ = writeln!(rendered, "{bump}");

	Ok(())
}

pub(crate) fn render_interactive_changeset_markdown(
	configuration: &monochange_core::WorkspaceConfiguration,
	result: &interactive::InteractiveChangeResult,
) -> MonochangeResult<String> {
	let mut rendered = String::from("---\n");

	for target in &result.targets {
		push_change_target_markdown(
			&mut rendered,
			configuration,
			&target.id,
			target.bump,
			target.version.as_deref(),
			target.change_type.as_deref(),
			&result.caused_by,
		)?;
	}

	rendered.push_str("---\n\n# ");
	rendered.push_str(&result.reason);
	rendered.push('\n');

	if let Some(details) = result
		.details
		.as_deref()
		.map(str::trim)
		.filter(|value| !value.is_empty())
	{
		rendered.push('\n');
		rendered.push_str(details);
		rendered.push('\n');
	}

	Ok(rendered)
}

/// Build a release plan from a single changeset file.
#[must_use = "the release plan result must be checked"]
pub fn plan_release(root: &Path, changes_path: &Path) -> MonochangeResult<ReleasePlan> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root)?;
	let discovery = discover_workspace_with_configuration(root, &loaded.configuration)?;
	let context = monochange_config::build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&discovery.packages,
		&loaded.cohorts,
	);
	let change_signals =
		monochange_config::load_changeset_file_with_context(changes_path, &context)?.signals;
	build_release_plan_from_signals_for_cohort(
		&loaded,
		&discovery,
		&change_signals,
		SourceAnalysis::Run,
	)
	.map(|(plan, _)| plan)
}

#[tracing::instrument(skip_all)]
fn materialize_lockfile_command_updates(
	root: &Path,
	base_updates: &[FileUpdate],
	lockfile_commands: &[LockfileCommandExecution],
) -> MonochangeResult<Vec<FileUpdate>> {
	// Snapshot lockfile-adjacent files before running commands so we can
	// detect what the commands changed.
	let lockfile_dirs: Vec<PathBuf> = lockfile_commands
		.iter()
		.map(|cmd| cmd.cwd.clone())
		.collect();
	let mut before_snapshots = BTreeMap::new();

	for dir in &lockfile_dirs {
		let full_dir = root.join(dir);

		if full_dir.is_dir() {
			snapshot_directory_files(root, &full_dir, &mut before_snapshots)?;
		}
	}

	// Apply version updates in-place so lockfile commands see updated manifests.
	apply_file_updates(base_updates)?;

	// Run lockfile commands in the real workspace.
	for command in lockfile_commands {
		run_lockfile_command_in_place(root, command)?;
	}

	// Snapshot the same directories after commands ran.
	let mut after_snapshots = BTreeMap::new();

	for dir in &lockfile_dirs {
		let full_dir = root.join(dir);

		if full_dir.is_dir() {
			snapshot_directory_files(root, &full_dir, &mut after_snapshots)?;
		}
	}

	// Collect all updates: base updates + any lockfile changes.
	let mut all_updates = base_updates.to_vec();

	for (relative_path, after_content) in &after_snapshots {
		let before = before_snapshots.get(relative_path);

		if before != Some(after_content) {
			all_updates.push(FileUpdate {
				path: root.join(relative_path),
				content: after_content.clone(),
			});
		}
	}

	all_updates.sort_by(|a, b| a.path.cmp(&b.path));
	all_updates.dedup_by(|a, b| a.path == b.path);
	Ok(all_updates)
}

fn snapshot_directory_files(
	root: &Path,
	dir: &Path,
	snapshots: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> MonochangeResult<()> {
	let entries = fs::read_dir(dir).map_err(|error| {
		MonochangeError::Io(format!("failed to read {}: {error}", dir.display()))
	})?;

	for entry in entries {
		let entry = entry
			.map_err(|error| MonochangeError::Io(format!("directory entry error: {error}")))?;
		let path = entry.path();

		if path.is_file() {
			let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
			let content = fs::read(&path).map_err(|error| {
				MonochangeError::Io(format!("failed to read {}: {error}", path.display()))
			})?;
			snapshots.insert(relative, content);
		}
	}

	Ok(())
}

/// Run a lockfile command directly in the workspace (no temp copy).
fn run_lockfile_command_in_place(
	root: &Path,
	command: &LockfileCommandExecution,
) -> MonochangeResult<()> {
	let cwd = root.join(&command.cwd);
	let output = if let Some(shell_binary) = command.shell.shell_binary() {
		ProcessCommand::new(shell_binary)
			.arg("-c")
			.arg(&command.command)
			.current_dir(&cwd)
			.output()
	} else {
		let parts = shlex::split(&command.command).ok_or_else(|| {
			MonochangeError::Config(format!("failed to parse command `{}`", command.command))
		})?;
		let Some((program, args)) = parts.split_first() else {
			return Err(MonochangeError::Config(
				"lockfile command must not be empty".to_string(),
			));
		};
		ProcessCommand::new(program)
			.args(args)
			.current_dir(&cwd)
			.output()
	};

	let output = output.map_err(|error| {
		MonochangeError::Io(format!(
			"failed to run lockfile command `{}` in {}: {error}",
			command.command,
			root_relative(root, &command.cwd).display(),
		))
	})?;

	if output.status.success() {
		return Ok(());
	}

	let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
	let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

	let details = match (stdout.is_empty(), stderr.is_empty()) {
		(true, true) => output.status.to_string(),
		(false, true) => format!("{}\nstdout:\n{stdout}", output.status),
		(true, false) => format!("{}\nstderr:\n{stderr}", output.status),
		(false, false) => {
			format!("{}\nstdout:\n{stdout}\n\nstderr:\n{stderr}", output.status)
		}
	};

	Err(MonochangeError::Config(format!(
		"lockfile command `{}` failed in {}: {details}",
		command.command,
		root_relative(root, &command.cwd).display(),
	)))
}

/// Prepare a release for a specific release cohort, update versioned files,
/// and return the structured result.
#[must_use = "the prepared release result must be checked"]
pub async fn prepare_release_for_cohort(
	root: &Path,
	cohort: &CohortSelector,
	dry_run: bool,
) -> MonochangeResult<PreparedRelease> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root)?;
	Box::pin(prepare_release_execution_with_loaded_for_cohort(
		root, &loaded, cohort, dry_run, false, false,
	))
	.await
	.map(|execution| execution.prepared_release)
}

/// Prepare a release, update versioned files, and return the structured result.
#[must_use = "the prepared release result must be checked"]
pub async fn prepare_release(root: &Path, dry_run: bool) -> MonochangeResult<PreparedRelease> {
	// The public API returns structured release state, not rendered diffs.
	// Building unified diffs for large lockfiles can dominate wall time, so skip
	// that work here unless a caller explicitly asks for the richer execution
	// report via `prepare_release_execution`.
	Box::pin(prepare_release_execution_with_file_diffs(
		root, dry_run, false, false,
	))
	.await
	.map(|execution| execution.prepared_release)
}

pub(crate) async fn prepare_release_execution_with_file_diffs(
	root: &Path,
	dry_run: bool,
	build_file_diffs: bool,
	allow_empty_changesets: bool,
) -> MonochangeResult<PreparedReleaseExecution> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root)?;

	prepare_release_execution_with_loaded_for_cohort(
		root,
		&loaded,
		&CohortSelector::Default,
		dry_run,
		build_file_diffs,
		allow_empty_changesets,
	)
	.await
}

/// Prepare a release using an already-loaded workspace configuration.
///
/// CLI command execution loads the workspace configuration once for command
/// dispatch; passing it through here avoids a second full configuration load
/// (including repeated workspace glob expansion and package validation) during
/// release planning.
#[tracing::instrument(skip_all, fields(dry_run, build_file_diffs))]
pub(crate) async fn prepare_release_execution_with_configuration(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	dry_run: bool,
	build_file_diffs: bool,
	allow_empty_changesets: bool,
) -> MonochangeResult<PreparedReleaseExecution> {
	let cohorts = monochange_config::load_declared_cohorts(root)?;
	let loaded = monochange_config::LoadedWorkspaceConfiguration {
		configuration: configuration.clone(),
		cohorts,
		resolved_cohorts: Vec::new(),
	};

	let result = Box::pin(prepare_release_execution_with_loaded_for_cohort(
		root,
		&loaded,
		&CohortSelector::Default,
		dry_run,
		build_file_diffs,
		allow_empty_changesets,
	))
	.await;
	drop(loaded);
	result
}

#[tracing::instrument(skip_all, fields(dry_run, build_file_diffs, cohort = cohort.id()))]
pub(crate) async fn prepare_release_execution_with_loaded_for_cohort(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	dry_run: bool,
	build_file_diffs: bool,
	allow_empty_changesets: bool,
) -> MonochangeResult<PreparedReleaseExecution> {
	Box::pin(prepare_cohort_release_execution(
		root,
		loaded,
		cohort,
		dry_run,
		build_file_diffs,
		allow_empty_changesets,
		SourceAnalysis::Run,
	))
	.await
}

/// Preview the release of `cohort` without writing anything, including to
/// git's own index and object database.
///
/// A cohort with nothing to release returns an execution without released
/// packages. The execution never has a cohort fingerprint, because no release
/// request is rendered from it.
pub(crate) async fn preview_cohort_release_read_only(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> MonochangeResult<PreparedReleaseExecution> {
	Box::pin(prepare_cohort_release_execution(
		root,
		loaded,
		cohort,
		true,
		false,
		true,
		SourceAnalysis::Skip,
	))
	.await
}

async fn prepare_cohort_release_execution(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	dry_run: bool,
	build_file_diffs: bool,
	allow_empty_changesets: bool,
	source_analysis: SourceAnalysis,
) -> MonochangeResult<PreparedReleaseExecution> {
	let configuration = &loaded.configuration;
	let cohorts_configured = loaded.has_cohorts();
	let selected_cohort_id = cohort.id();
	let mut phase_timings = Vec::new();
	record_prepare_phase_timing(
		&mut phase_timings,
		"load workspace configuration",
		Instant::now(),
	);
	let mut discovery =
		measure_prepare_phase(&mut phase_timings, "discover release workspace", || {
			discover_release_workspace(root, configuration)
		})?;
	let unsynced_published_releases =
		collect_unsynced_published_releases_for_plan(root, loaded).await?;
	let checked_out_packages = if unsynced_published_releases.is_empty() {
		Vec::new()
	} else {
		discovery.packages.clone()
	};
	seed_versions_from_release_tags(
		root,
		loaded,
		cohort,
		&unsynced_published_releases,
		&mut discovery,
	)
	.await;
	let previous_prerelease_state =
		measure_prepare_phase(&mut phase_timings, "load prerelease state", || {
			monochange_config::validate_prerelease_state_ownership(root, loaded, Some(cohort))?;
			load_prerelease_state(root, cohort)
		})?;
	let any_prerelease_enabled = configuration.has_any_prerelease_enabled();
	// Workspace-wide prerelease mode keeps a state file even without entries. A
	// cohort whose members all opted out is stable, so its file must go away.
	let prerelease_mode_applies = configuration.prerelease.enabled
		&& (!cohorts_configured || cohort_has_prerelease_owner(loaded, selected_cohort_id));
	let (planning_discovery, suppressed_stable_on_prerelease_edges): (
		std::borrow::Cow<'_, DiscoveryReport>,
		Vec<(String, String, String)>,
	) = if any_prerelease_enabled || previous_prerelease_state.is_some() {
		let (prepared, suppressed) = prepare_discovery_for_prerelease_planning(
			&discovery,
			configuration,
			previous_prerelease_state.as_ref(),
		);
		(std::borrow::Cow::Owned(prepared), suppressed)
	} else {
		(std::borrow::Cow::Borrowed(&discovery), Vec::new())
	};
	let unsynced_consumed =
		release_cut::unsynced_consumed_changeset_paths(root, &unsynced_published_releases);
	let prerelease_allows_empty_changesets = configuration.prerelease.enabled;
	let discovered_changeset_paths =
		measure_prepare_phase(&mut phase_timings, "discover changeset paths", || {
			discover_changeset_paths(
				root,
				allow_empty_changesets || prerelease_allows_empty_changesets || cohorts_configured,
			)
		})?;
	let (stale_released_changeset_paths, disk_changeset_paths) =
		partition_unsynced_changeset_paths(root, discovered_changeset_paths, &unsynced_consumed);
	let all_changeset_paths = if cohorts_configured {
		drop_released_handoffs(root, disk_changeset_paths)?
	} else {
		disk_changeset_paths
	};

	// Build the shared changeset lookup context once with declared cohorts so
	// invariant 5 (one cohort per changeset) is validated for every file.
	let changeset_context = monochange_config::build_changeset_load_context_with_cohorts(
		configuration,
		&discovery.packages,
		&loaded.cohorts,
	);
	let changeset_sources =
		measure_prepare_phase(&mut phase_timings, "read changeset files", || {
			all_changeset_paths
				.iter()
				.map(|path| Ok((path.clone(), read_changeset_source(path)?)))
				.collect::<MonochangeResult<Vec<_>>>()
		})?;

	if all_changeset_paths.is_empty()
		&& !allow_empty_changesets
		&& !prerelease_allows_empty_changesets
	{
		if cohorts_configured {
			return Err(MonochangeError::Config(format!(
				"no releaseable packages were found for cohort `{selected_cohort_id}`"
			)));
		}
		return Err(MonochangeError::Config(
			"no changeset files were found in `.changeset`".to_string(),
		));
	}
	tracing::debug!(count = all_changeset_paths.len(), "discovered changesets");

	if all_changeset_paths.is_empty()
		&& allow_empty_changesets
		&& !prerelease_allows_empty_changesets
	{
		return Ok(empty_prepared_release_execution(
			root,
			Vec::new(),
			dry_run,
			phase_timings,
		));
	}

	let normalized_root = monochange_core::normalize_path(root);
	let fast_relative = |path: &Path| {
		path.strip_prefix(root)
			.or_else(|_| path.strip_prefix(&normalized_root))
			.map_or_else(|_| root_relative(root, path), Path::to_path_buf)
	};
	let mut bg_git_contexts = (!cohorts_configured).then(|| {
		let initial_relative_paths = all_changeset_paths
			.iter()
			.map(|path| fast_relative(path))
			.collect::<Vec<_>>();
		spawn_changeset_contexts_load(root, initial_relative_paths)
	});

	let all_loaded_changesets =
		measure_prepare_phase(&mut phase_timings, "parse changeset files", || {
			use rayon::prelude::*;
			changeset_sources
				.par_iter()
				.map(|(path, contents)| {
					load_changeset_contents_with_context(path, contents, &changeset_context)
				})
				.collect::<MonochangeResult<Vec<_>>>()
		})?;
	let (changeset_paths, loaded_changesets): (
		Vec<PathBuf>,
		Vec<monochange_config::LoadedChangesetFile>,
	) = if cohorts_configured {
		let filtered: Vec<monochange_config::LoadedChangesetFile> = all_loaded_changesets
			.into_iter()
			.filter(|changeset| {
				changeset.targets.first().is_some_and(|target| {
					changeset_context.cohort_for_target(&target.id) == selected_cohort_id
				})
			})
			.collect();
		let paths = filtered.iter().map(|cs| cs.path.clone()).collect();
		(paths, filtered)
	} else {
		(all_changeset_paths, all_loaded_changesets)
	};
	if cohorts_configured && loaded_changesets.is_empty() && !prerelease_allows_empty_changesets {
		if allow_empty_changesets {
			return Ok(empty_prepared_release_execution(
				root,
				Vec::new(),
				dry_run,
				phase_timings,
			));
		}
		return Err(MonochangeError::Config(format!(
			"no releaseable packages were found for cohort `{selected_cohort_id}`"
		)));
	}
	let changeset_relative_paths = changeset_paths
		.iter()
		.map(|path| fast_relative(path))
		.collect::<Vec<_>>();
	if cohorts_configured {
		bg_git_contexts = Some(spawn_changeset_contexts_load(
			root,
			changeset_relative_paths.clone(),
		));
	}

	let changeset_target_packages = loaded_changesets
		.iter()
		.map(|changeset| {
			let packages = changeset
				.signals
				.iter()
				.map(|signal| signal.package_id.clone())
				.collect::<Vec<_>>();
			(changeset.path.clone(), packages)
		})
		.collect::<Vec<_>>();
	let raw_change_signals = loaded_changesets
		.iter()
		.flat_map(|changeset| changeset.signals.clone())
		.collect::<Vec<_>>();
	let change_signals =
		filter_settled_change_signals(root, raw_change_signals, previous_prerelease_state.as_ref());
	let mut deferred_loaded_changesets = Some(loaded_changesets);
	let mut changesets: Option<Vec<PreparedChangeset>> = if configuration.source.is_some() {
		let loaded = deferred_loaded_changesets.take().unwrap_or_default();
		let git_contexts = bg_git_contexts
			.take()
			.and_then(|handle| handle.join().ok())
			.unwrap_or_default();
		let prepared =
			measure_prepare_phase(&mut phase_timings, "build prepared changesets", || {
				Ok(build_prepared_changesets_with_contexts(
					loaded,
					changeset_relative_paths.clone(),
					git_contexts,
				))
			})?;
		Some(prepared)
	} else {
		None
	};
	let background_changeset_context =
		configuration
			.source
			.as_ref()
			.filter(|_| !dry_run)
			.map(|source| {
				assert!(changesets.is_some());
				spawn_source_changeset_context_task(
					source.clone(),
					dry_run,
					changesets.take().unwrap_or_default(),
				)
			});
	// patch-coverage:ignore-start -- dry-run hosted-source annotation is covered through adapter-specific tests.
	if let Some(source) = configuration.source.as_ref().filter(|_| dry_run) {
		apply_source_changeset_context_with_timing(
			&mut phase_timings,
			source,
			dry_run,
			changesets
				.as_mut()
				.unwrap_or_else(|| panic!("changesets should exist for dry-run annotation")),
		)
		.await;
	}

	// patch-coverage:ignore-end
	let (mut plan, handoffs) =
		measure_prepare_phase(&mut phase_timings, "build release plan", || {
			if configuration.prerelease.enabled && change_signals.is_empty() {
				let mut synthesized = synthesize_no_changeset_prerelease_plan_for_workspace(
					&planning_discovery,
					configuration,
				);
				if cohorts_configured {
					let package_by_id = packages_by_id(&planning_discovery.packages);
					synthesized.groups.retain(|group| {
						loaded.cohort_for_owner(&group.group_id) == selected_cohort_id
					});
					synthesized.decisions.retain(|decision| {
						package_by_id
							.get(decision.package_id.as_str())
							.is_some_and(|package| {
								loaded.cohort_for_package(package_config_id(package))
									== selected_cohort_id
							})
					});
				}
				Ok((synthesized, Vec::new()))
			} else {
				build_release_plan_from_signals_for_cohort(
					loaded,
					&planning_discovery,
					&change_signals,
					source_analysis,
				)
			}
		})?;

	if any_prerelease_enabled {
		prune_unchanged_selective_prereleases(
			root,
			&mut plan,
			&planning_discovery,
			configuration,
			&change_signals,
			previous_prerelease_state.as_ref(),
		);
		measure_prepare_phase(&mut phase_timings, "apply prerelease versions", || {
			apply_workspace_prerelease_versions_to_plan(
				&mut plan,
				&planning_discovery,
				&discovery,
				previous_prerelease_state.as_ref(),
				configuration,
			)
		})?;
	}

	// Record warnings when a releasing prerelease package has stable dependents
	// whose dependency bump and version sync were intentionally withheld.
	let releasing_record_ids = plan
		.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
		.map(|decision| decision.package_id.as_str())
		.collect::<BTreeSet<_>>();
	for (stable_dependent, prerelease_record_id, prerelease_config_id) in
		&suppressed_stable_on_prerelease_edges
	{
		if releasing_record_ids.contains(prerelease_record_id.as_str()) {
			plan.warnings.push(format!(
				"stable package `{stable_dependent}` depends on prerelease package `{prerelease_config_id}`; `{stable_dependent}` was not bumped or synced to the prerelease version"
			));
		}
	}

	let released_packages = released_package_names(&discovery.packages, &plan);
	tracing::debug!(
		count = released_packages.len(),
		"identified released packages"
	);

	if released_packages.is_empty() {
		if allow_empty_changesets {
			return Ok(PreparedReleaseExecution {
				prepared_release: PreparedRelease {
					plan,
					changeset_paths,
					changesets: Vec::new(),
					released_packages,
					package_publications: Vec::new(),
					version: None,
					group_version: None,
					release_targets: Vec::new(),
					changed_files: Vec::new(),
					changelogs: Vec::new(),
					updated_changelogs: Vec::new(),
					deleted_changesets: Vec::new(),
					dry_run,
					versioning: ResolvedReleaseValues::default(),
				},
				handoff_changesets: Vec::new(),
				cohort_fingerprint: None,
				file_diffs: Vec::new(),
				phase_timings,
				warnings: Vec::new(),
			});
		}

		if cohorts_configured {
			return Err(MonochangeError::Config(format!(
				"no releaseable packages were found for cohort `{selected_cohort_id}`"
			)));
		}
		return Err(MonochangeError::Config(
			"no releaseable packages were found in discovered changesets".to_string(),
		));
	}

	let package_by_record_id = packages_by_id(&discovery.packages);
	let skip_manifest_record_ids = if any_prerelease_enabled {
		plan.decisions
			.iter()
			.filter(|decision| decision.recommended_bump.is_release())
			.filter(|decision| {
				package_by_record_id
					.get(decision.package_id.as_str())
					.is_some_and(|pkg| {
						let cfg =
							configuration.effective_package_prerelease(package_config_id(pkg));
						cfg.enabled && !cfg.write_manifests
					})
			})
			.map(|decision| decision.package_id.clone())
			.collect::<BTreeSet<_>>()
	} else {
		BTreeSet::new()
	};
	let manifest_plan: std::borrow::Cow<'_, ReleasePlan> = if skip_manifest_record_ids.is_empty() {
		std::borrow::Cow::Borrowed(&plan)
	} else {
		let mut filtered = plan.clone();
		for decision in &mut filtered.decisions {
			if skip_manifest_record_ids.contains(&decision.package_id) {
				decision.recommended_bump = BumpSeverity::None;
				decision.planned_version = None;
			}
		}
		filtered.groups.retain(|group| {
			!group
				.members
				.iter()
				.all(|member| skip_manifest_record_ids.contains(member))
		});
		std::borrow::Cow::Owned(filtered)
	};
	let all_manifests_skipped = manifest_plan
		.decisions
		.iter()
		.all(|decision| !decision.recommended_bump.is_release());
	let in_selected_cohort = |package: &PackageRecord| {
		!cohorts_configured
			|| loaded.cohort_for_package(package_config_id(package)) == selected_cohort_id
	};
	let carried_plan = (!all_manifests_skipped)
		.then(|| {
			plan_carried_versions(
				root,
				loaded,
				cohort,
				&checked_out_packages,
				&unsynced_published_releases,
				&manifest_plan,
			)
		})
		.filter(|carried| !carried.decisions.is_empty());
	let carries_versions = carried_plan.is_some();
	let manifest_plan = match carried_plan {
		Some(carried) => {
			let mut combined = manifest_plan.into_owned();
			combined.decisions.extend(carried.decisions);
			combined.groups.extend(carried.groups);
			std::borrow::Cow::Owned(combined)
		}
		None => manifest_plan,
	};
	// Manifests of other cohorts are only touched when a constraint must change;
	// see `build_external_constraint_updates`.
	let manifest_packages: std::borrow::Cow<'_, [PackageRecord]> = if cohorts_configured {
		discovery
			.packages
			.iter()
			.filter(|package| in_selected_cohort(package))
			.cloned()
			.collect()
	} else {
		std::borrow::Cow::Borrowed(&discovery.packages)
	};

	let ((changelog_targets_result, manifest_updates_result), lockfile_commands_result) =
		rayon::join(
			|| {
				rayon::join(
					|| {
						capture_prepare_phase("resolve changelog targets", || {
							resolve_changelog_targets(configuration, &discovery.packages)
						})
					},
					|| {
						capture_prepare_phase("build manifest updates", || {
							if all_manifests_skipped {
								Ok(Vec::new())
							} else {
								build_manifest_updates_parallel(&manifest_packages, &manifest_plan)
							}
						})
					},
				)
			},
			|| {
				capture_prepare_phase("build lockfile refresh plan", || {
					build_lockfile_command_executions(
						root,
						configuration,
						&discovery.packages,
						&manifest_plan,
					)
				})
			},
		);
	phase_timings.extend([
		changelog_targets_result.1,
		manifest_updates_result.1,
		lockfile_commands_result.1,
	]);
	let changelog_targets = changelog_targets_result.0?;
	let mut manifest_updates = manifest_updates_result.0?;
	// With carried versions, the released packages no longer tell which version
	// the workspace manifest should have.
	if carries_versions {
		let workspace_updates = build_cargo_workspace_updates(
			root,
			&checked_out_packages,
			&manifest_plan,
			&manifest_updates,
		)?;
		manifest_updates = merge_file_updates(manifest_updates, workspace_updates);
	}
	// Resolve declared release values before versioned files render, because a
	// `value_template` can reference any declared counter or calendar part.
	let versioning = measure_async_prepare_phase(
		&mut phase_timings,
		"resolve release values",
		resolve_release_values_for_prepare(root, configuration, &discovery.packages, &plan, cohort),
	)
	.await?;
	// Explicit versioned-file fields and prefixes must take precedence over
	// automatic dependency synchronization before lockfile commands run.
	let mut dependency_sync_updates = measure_prepare_phase(
		&mut phase_timings,
		"sync internal dependency constraints",
		|| {
			if all_manifests_skipped {
				Ok(Vec::new())
			} else {
				build_dependency_sync_updates_for_configuration(
					root,
					configuration,
					&discovery,
					&manifest_plan,
					&manifest_updates,
					cohorts_configured,
					previous_prerelease_state.as_ref(),
				)
			}
		},
	)?;
	if cohorts_configured {
		let external_manifests = discovery
			.packages
			.iter()
			.filter(|package| !in_selected_cohort(package))
			.map(|package| root.join(&package.manifest_path))
			.collect::<BTreeSet<_>>();
		dependency_sync_updates
			.retain(|update| !external_manifests.contains(&root.join(&update.path)));
	}

	let mut manifest_updates = merge_file_updates(manifest_updates, dependency_sync_updates);
	let mut constraint_warnings = Vec::new();

	if cohorts_configured {
		keep_inherited_workspace_versions(
			root,
			discovery
				.packages
				.iter()
				.filter(|package| !in_selected_cohort(package)),
			&mut manifest_updates,
		)?;
		let external = measure_prepare_phase(
			&mut phase_timings,
			"update dependency constraints of other cohorts",
			|| {
				build_external_constraint_updates(
					root,
					loaded,
					&discovery,
					&manifest_plan,
					cohort,
					&manifest_updates,
				)
			},
		)?;
		manifest_updates = merge_file_updates(manifest_updates, external.updates);
		constraint_warnings = external.warnings;
	}

	let mut written_values = std::borrow::Cow::Borrowed(&versioning);
	if carries_versions {
		let mut values = release_cut::published_release_values(&unsynced_published_releases);
		values.packages.extend(versioning.packages.clone());
		if !versioning.label_inputs.is_empty() {
			values.label_inputs = versioning.label_inputs.clone();
		}
		written_values = std::borrow::Cow::Owned(values);
	}
	let versioned_file_updates = if all_manifests_skipped {
		Vec::new()
	} else {
		measure_prepare_phase(&mut phase_timings, "build versioned file updates", || {
			build_versioned_file_updates_with_base_updates(
				root,
				configuration,
				&discovery.packages,
				&manifest_plan,
				&manifest_updates,
				&written_values,
			)
		})?
	};
	let release_targets = measure_async_prepare_phase(
		&mut phase_timings,
		"build release targets",
		build_release_targets(configuration, &discovery.packages, &plan, &changeset_paths),
	)
	.await;
	let (lockfile_commands, mut warnings) = lockfile_commands_result.0?;
	warnings.extend(constraint_warnings);
	warnings
		.extend(waiting_handoff_warnings(root, loaded, cohort, &unsynced_published_releases).await);
	let mut package_publications =
		build_package_publication_targets(configuration, &discovery.packages, &plan);
	if any_prerelease_enabled {
		package_publications.retain(|target| {
			let cfg = configuration.effective_package_prerelease(&target.package);
			!cfg.enabled || cfg.publish_packages
		});
	}
	if let Some(handle) = background_changeset_context {
		changesets = Some(join_source_changeset_context_task(&mut phase_timings, handle).await?);
	}

	let owner_prerelease_cfg = |owner_id: &str, owner_kind: ReleaseOwnerKind| {
		match owner_kind {
			ReleaseOwnerKind::Group => configuration.effective_group_prerelease(owner_id),
			ReleaseOwnerKind::Package => configuration.effective_package_prerelease(owner_id),
		}
	};
	let any_releasing_needs_notes = !any_prerelease_enabled
		|| release_targets.iter().any(|target| {
			let cfg = owner_prerelease_cfg(&target.id, target.kind);
			!cfg.enabled || cfg.release_notes || cfg.changelog
		}) || plan.decisions.iter().any(|decision| {
		decision.recommended_bump.is_release()
			&& package_by_record_id
				.get(decision.package_id.as_str())
				.is_some_and(|pkg| {
					let cfg = configuration.effective_package_prerelease(package_config_id(pkg));
					!cfg.enabled || cfg.release_notes || cfg.changelog
				})
	});
	let needs_changelogs = any_releasing_needs_notes
		&& (!changelog_targets.0.is_empty()
			|| !changelog_targets.1.is_empty()
			|| !configuration.changelog.outputs.is_empty());

	if needs_changelogs && changesets.is_none() {
		let loaded = deferred_loaded_changesets.take().unwrap_or_default();
		let git_contexts = bg_git_contexts
			.take()
			.and_then(|handle| handle.join().ok())
			.unwrap_or_default();
		changesets = Some(measure_prepare_phase(
			&mut phase_timings,
			"build prepared changesets",
			|| {
				Ok(build_prepared_changesets_with_contexts(
					loaded,
					changeset_relative_paths.clone(),
					git_contexts,
				))
			},
		)?);
	}

	let mut changelog_updates = if needs_changelogs {
		let changelog_release_targets = release_targets
			.iter()
			.map(|target| {
				monochange_changelog::ReleaseTarget {
					id: target.id.clone(),
					kind: target.kind,
					version: target.version.clone(),
					tag: target.tag,
					release: target.release,
					version_format: target.version_format.clone(),
					tag_name: target.tag_name.clone(),
					members: target.members.clone(),
					rendered_title: target.rendered_title.clone(),
					rendered_changelog_title: target.rendered_changelog_title.clone(),
				}
			})
			.collect::<Vec<_>>();
		// Prerelease mode reports only the changes added since the previous
		// prerelease. `keep_changesets` leaves earlier changeset files in place, so
		// the delta is what the hosted release notes should describe, while stable
		// packages retain all of their non-settled signals.
		let release_note_signals = if any_prerelease_enabled {
			release_note_signals_for_workspace(
				root,
				change_signals.clone(),
				&planning_discovery,
				configuration,
				previous_prerelease_state.as_ref(),
			)
		} else {
			change_signals.clone()
		};
		let changesets_ref = changesets.as_deref().unwrap_or(&[]);
		measure_prepare_phase(&mut phase_timings, "build changelog updates", || {
			build_changelog_updates(
				ChangelogBuildContext::builder()
					.root(root)
					.configuration(configuration)
					.packages(&discovery.packages)
					.plan(&plan)
					.change_signals(&release_note_signals)
					.changesets(changesets_ref)
					.changelog_targets(&changelog_targets)
					.release_targets(&changelog_release_targets)
					.build(),
			)
		})?
	} else {
		Vec::new()
	};
	if any_prerelease_enabled {
		changelog_updates.retain(|update| {
			let cfg = owner_prerelease_cfg(&update.owner_id, update.owner_kind);
			!cfg.enabled || cfg.release_notes || cfg.changelog
		});
	}
	// Prerelease mode publishes hosted release notes without rewriting changelog
	// files unless `changelog = true`, so the rendered artifacts and the files
	// written to disk are tracked separately per release owner.
	let mut changelog_file_updates = changelog_updates
		.iter()
		.filter(|update| {
			if !any_prerelease_enabled {
				return true;
			}
			let cfg = owner_prerelease_cfg(&update.owner_id, update.owner_kind);
			!cfg.enabled || cfg.changelog
		})
		.map(|update| {
			FileUpdate {
				path: update.file.path.clone(),
				content: update.file.content.clone(),
			}
		})
		.collect::<Vec<_>>();

	let any_writes_changelog_files = !changelog_file_updates.is_empty() || !any_prerelease_enabled;
	if any_writes_changelog_files && !unsynced_published_releases.is_empty() {
		apply_unsynced_changelog_carry_forward(
			root,
			loaded,
			cohort,
			&unsynced_published_releases,
			&changelog_updates,
			&mut changelog_file_updates,
		)?;
	}

	// Determine per-changeset deletion vs preservation:
	// - Keep any changeset that targets at least one prerelease package with
	//   `keep_changesets = true` (or a prerelease package that did not release in
	//   this run).
	// - Delete changesets whose targets are all stable or consumed prereleases.
	let mut kept_changeset_paths = BTreeSet::<String>::new();
	let mut deletable_changeset_paths = Vec::<PathBuf>::new();
	for (path, target_package_ids) in &changeset_target_packages {
		let should_keep = target_package_ids.iter().any(|package_id| {
			package_by_record_id
				.get(package_id.as_str())
				.is_some_and(|pkg| {
					let cfg = configuration.effective_package_prerelease(package_config_id(pkg));
					cfg.enabled
						&& (cfg.keep_changesets
							|| !releasing_record_ids.contains(package_id.as_str()))
				})
		});
		if should_keep {
			kept_changeset_paths.insert(root_relative(root, path).display().to_string());
		} else {
			deletable_changeset_paths.push(path.clone());
		}
	}

	let prerelease_prepared_state = if any_prerelease_enabled || previous_prerelease_state.is_some()
	{
		build_workspace_prerelease_state_update(
			root,
			cohort,
			prerelease_mode_applies,
			&plan,
			&planning_discovery,
			previous_prerelease_state.as_ref(),
			configuration,
			&changeset_paths,
			&kept_changeset_paths,
			&change_signals,
		)?
	} else {
		None
	};

	let prerelease_state_updates = prerelease_prepared_state
		.as_ref()
		.map(|prepared| vec![prepared.state_update.clone()])
		.unwrap_or_default();
	let handoff_updates =
		build_handoff_changesets(root, loaded, &discovery.packages, &plan, &handoffs)?;
	let handoff_changesets = handoff_updates
		.iter()
		.map(|update| fast_relative(&update.path))
		.collect::<Vec<_>>();
	let base_updates = [
		versioned_file_updates.clone(),
		changelog_file_updates.clone(),
		prerelease_state_updates,
		handoff_updates,
	]
	.concat();
	tracing::debug!(
		manifest_updates = manifest_updates.len(),
		lockfile_commands = lockfile_commands.len(),
		"built manifest and lockfile updates"
	);
	// Lockfile commands already write to the workspace, so this is the last
	// point where every input is still unchanged. A read-only preview, the only
	// caller that skips source analysis, renders no release request, so reading
	// the inputs for one would be wasted.
	let captured_inputs = if cohorts_configured && source_analysis == SourceAnalysis::Run {
		let changesets = changeset_sources
			.iter()
			.filter(|(path, _)| changeset_paths.contains(path))
			.map(|(path, contents)| (path.as_path(), contents.as_str()))
			.collect();

		CapturedInputs::capture(&ReleaseInputs {
			root,
			loaded,
			cohort,
			discovery: &discovery,
			plan: &plan,
			changesets,
			planned_paths: base_updates
				.iter()
				.map(|update| update.path.clone())
				.collect(),
		})
	} else {
		None
	};
	let file_updates = if lockfile_commands.is_empty() || dry_run {
		// During dry-run, skip the expensive workspace copy and lockfile
		// command execution. The base updates already contain all version
		// file and changelog changes; lockfile diffs are omitted from the
		// preview but this avoids copying the entire workspace to a temp
		// directory (which can take minutes for large repos).
		base_updates.clone()
	} else {
		materialize_lockfile_command_updates_with_timing(
			&mut phase_timings,
			root,
			&base_updates,
			&lockfile_commands,
		)?
	};

	let mut changed_files = file_updates
		.iter()
		.map(|update| fast_relative(&update.path))
		.collect::<Vec<_>>();
	// Counter files are stamped on disk so the release commit carries the new
	// values and the release diff shows `build: 3 -> 4`.
	if !dry_run {
		let stamped = apply_counter_write_backs(root, &versioning.write_backs()).await?;

		for path in stamped {
			if !changed_files.contains(&path) {
				changed_files.push(path);
			}
		}
	}

	let should_delete_prerelease_state =
		prerelease_prepared_state.is_none() && previous_prerelease_state.is_some();

	// A graduated cohort's release commit must carry the state deletion: state
	// that survives in git would become the next release's planning baseline.
	if should_delete_prerelease_state && cohorts_configured {
		changed_files.push(prerelease_state_relative_path(cohort));
	}

	changed_files.sort();
	changed_files.dedup();
	let cohort_fingerprint =
		captured_inputs.and_then(|inputs| inputs.covering(root, &changed_files));
	let changelogs = changelog_updates
		.iter()
		.map(|update| {
			PreparedChangelog {
				owner_id: update.owner_id.clone(),
				owner_kind: update.owner_kind,
				output: update.output.clone(),
				stream: update.stream.clone(),
				path: fast_relative(&update.file.path),
				format: update.format,
				notes: update.notes.clone(),
				rendered: update.rendered.clone(),
			}
		})
		.collect::<Vec<_>>();
	// `updated_changelogs` records files the release actually rewrites, so a
	// prerelease that only publishes notes does not claim to have changed them.
	let updated_changelogs = changelog_file_updates
		.iter()
		.map(|update| fast_relative(&update.path))
		.collect::<Vec<_>>();
	// Diff rendering is far more expensive than preparing the release itself on
	// large workspaces because unified diffs need to read and compare every
	// changed file, including giant lockfiles. Only pay that cost when a caller
	// explicitly needs human-readable diff previews.
	let file_diffs = if build_file_diffs {
		measure_prepare_phase(&mut phase_timings, "build file diff previews", || {
			build_file_diff_previews(root, &file_updates)
		})?
	} else {
		Vec::new()
	};

	let version = shared_release_version(&plan);
	let group_version = shared_group_version(&plan);
	let mut deleted_changesets = Vec::new();

	if !dry_run {
		let deletable_stale_changeset_paths = select_deletable_stale_changeset_paths(
			root,
			loaded,
			cohort,
			&unsynced_published_releases,
			&stale_released_changeset_paths,
			&changeset_context,
		);
		measure_prepare_phase(&mut phase_timings, "apply release changes", || {
			use rayon::prelude::*;

			let should_apply_files = lockfile_commands.is_empty();
			let should_delete_changesets = !deletable_changeset_paths.is_empty()
				|| !deletable_stale_changeset_paths.is_empty();

			let (apply_res, delete_res) = rayon::join(
				|| {
					if should_apply_files {
						apply_file_updates(&file_updates)
					} else {
						Ok(())
					}
				},
				|| {
					if should_delete_changesets {
						deletable_changeset_paths
							.par_iter()
							.chain(deletable_stale_changeset_paths.par_iter())
							.try_for_each(|path| delete_changeset_file(path))
					} else {
						Ok(())
					}
				},
			);
			apply_res?;
			delete_res?;
			if should_delete_changesets {
				deleted_changesets.extend(
					deletable_changeset_paths
						.iter()
						.map(|path| fast_relative(path)),
				);
				deleted_changesets.extend(
					deletable_stale_changeset_paths
						.iter()
						.map(|path| root_relative(root, path)),
				);
			}
			if should_delete_prerelease_state {
				let path = prerelease_state_path(root, cohort);
				// patch-coverage:ignore-start -- deleting the stable-release cleanup target is covered on the success path; OS-level removal races are not deterministic.
				if path.exists() {
					fs::remove_file(&path).map_err(|error| {
						MonochangeError::Io(format!("failed to delete {}: {error}", path.display()))
					})?;
				}

				// patch-coverage:ignore-end
			}

			Ok(())
		})?;
	}

	let changesets = if let Some(changesets) = changesets {
		changesets
	} else {
		let loaded = deferred_loaded_changesets.take().unwrap_or_default();
		let git_contexts = bg_git_contexts
			.take()
			.and_then(|handle| handle.join().ok())
			.unwrap_or_default();
		measure_prepare_phase(&mut phase_timings, "build prepared changesets", || {
			Ok(build_prepared_changesets_with_contexts(
				loaded,
				changeset_relative_paths,
				git_contexts,
			))
		})?
	};

	tracing::info!(
		changed_files = changed_files.len(),
		dry_run,
		"release preparation complete"
	);

	Ok(PreparedReleaseExecution {
		prepared_release: PreparedRelease {
			plan,
			changeset_paths,
			changesets,
			released_packages,
			package_publications,
			version,
			group_version,
			release_targets,
			changed_files,
			changelogs,
			updated_changelogs,
			deleted_changesets,
			dry_run,
			versioning,
		},
		handoff_changesets,
		cohort_fingerprint,
		file_diffs,
		phase_timings,
		warnings,
	})
}

/// Plan the versions that `cohort` published but that the checkout does not have,
/// so that the release commit contains every version its manifests require.
///
/// Left out are packages that `manifest_plan` already updates, and prereleases
/// that do not write their version to manifests.
fn plan_carried_versions(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	checked_out_packages: &[PackageRecord],
	unsynced: &[release_cut::PublishedReleaseRecord],
	manifest_plan: &ReleasePlan,
) -> ReleasePlan {
	let packages = checked_out_packages
		.iter()
		.filter(|package| {
			!loaded.has_cohorts()
				|| loaded.cohort_for_package(package_config_id(package)) == cohort.id()
		})
		.cloned()
		.collect::<Vec<_>>();
	let package_by_id = packages_by_id(&packages);
	let released_versions = released_versions_by_record_id(manifest_plan);
	let mut plan = release_cut::plan_published_versions(root, loaded, &packages, unsynced);

	plan.decisions.retain(|decision| {
		let is_unwritten_prerelease = decision
			.planned_version
			.as_ref()
			.is_some_and(|version| !version.pre.is_empty())
			&& package_by_id
				.get(decision.package_id.as_str())
				.is_some_and(|package| {
					!loaded
						.configuration
						.effective_package_prerelease(package_config_id(package))
						.write_manifests
				});

		!is_unwritten_prerelease && !released_versions.contains_key(&decision.package_id)
	});
	plan.groups.retain(|group| {
		plan.decisions
			.iter()
			.any(|decision| decision.group_id.as_ref() == Some(&group.group_id))
	});

	plan
}

/// Return `true` when any cohort in the workspace (including the implicit
/// `default` cohort configured via `[source.pull_requests]`) effectively uses
/// `strategy = "cut"`.
fn workspace_has_effective_cut_cohort(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
) -> bool {
	let base_is_cut = loaded
		.configuration
		.source
		.as_ref()
		.is_some_and(|source| source.pull_requests.strategy.is_cut());

	if !loaded.has_cohorts() {
		return base_is_cut;
	}

	base_is_cut
		|| loaded.cohorts.iter().any(|cohort| {
			cohort
				.pull_requests
				.strategy
				.as_ref()
				.is_some_and(monochange_core::ReleasePullRequestStrategy::is_cut)
		})
}

/// Collect unsynced published release records once per release plan.
///
/// Unconfigured workspaces keep the legacy default-only scan gated on
/// `[source.pull_requests].strategy = "cut"`. Configured cohort workspaces
/// with any effective cut cohort (including implicit `default`) collect across
/// all cohorts in one scan so rolling cohorts also skip already-consumed
/// changesets. All-rolling cohort workspaces skip tag scanning.
pub(crate) async fn collect_unsynced_published_releases_for_plan(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
) -> MonochangeResult<Vec<release_cut::PublishedReleaseRecord>> {
	if !workspace_has_effective_cut_cohort(loaded) {
		return Ok(Vec::new());
	}

	let sorted_tags = load_sorted_tags(root).await;

	if loaded.has_cohorts() {
		release_cut::collect_unsynced_published_releases_all_cohorts(root, &sorted_tags).await
	} else {
		release_cut::collect_unsynced_published_releases(root, &sorted_tags).await
	}
}

/// List the changesets in the working tree that a release already used up,
/// relative to `root`.
///
/// Published cuts released theirs before they were synced back to the base
/// branch. A record on the base branch can also list a handoff whose file came
/// back, which planning ignores as well.
pub(crate) async fn released_changeset_paths(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
) -> MonochangeResult<BTreeSet<PathBuf>> {
	let unsynced = collect_unsynced_published_releases_for_plan(root, loaded).await?;
	let mut released = release_cut::unsynced_consumed_changeset_paths(root, &unsynced);

	if loaded.has_cohorts() {
		released.extend(released_handoffs(
			root,
			&discover_changeset_paths(root, true)?,
		)?);
	}

	Ok(released)
}

/// Normalize a path relative to `root` without leading or interior `./` segments.
fn normalize_workspace_relative_path(root: &Path, path: &Path) -> PathBuf {
	let joined = if path.is_absolute() {
		path.to_path_buf()
	} else {
		root.join(path)
	};
	let relative = relative_to_root(root, &joined)
		.or_else(|| joined.strip_prefix(root).ok().map(Path::to_path_buf))
		.unwrap_or_else(|| path.to_path_buf());
	let mut cleaned = PathBuf::new();

	for component in relative.components() {
		if component != std::path::Component::CurDir {
			cleaned.push(component.as_os_str());
		}
	}

	cleaned
}

/// Normalize the union of changeset paths already consumed by unsynced
/// published releases and by durable release records already on `main`.
pub(crate) fn normalized_consumed_handoff_paths(
	root: &Path,
	unsynced_consumed: &BTreeSet<PathBuf>,
	durable_consumed_on_main: &BTreeSet<PathBuf>,
) -> BTreeSet<PathBuf> {
	unsynced_consumed
		.iter()
		.chain(durable_consumed_on_main.iter())
		.map(|path| normalize_workspace_relative_path(root, path))
		.collect()
}

/// Name every handoff that a release of `cohort` leaves out because the sync has
/// not brought it to the base branch.
///
/// The release does not need them, so a handoff that cannot be read is a warning
/// as well. The sync itself fails on it.
async fn waiting_handoff_warnings(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	unsynced: &[release_cut::PublishedReleaseRecord],
) -> Vec<String> {
	match cohort::waiting_handoffs(root, loaded, unsynced).await {
		Ok(waiting) => {
			waiting
				.iter()
				.filter(|handoff| handoff.cohort == cohort.id())
				.map(|handoff| {
					format!(
						"this release of cohort `{cohort}` leaves out `{}` from `{}`, which waits for the sync pull request; merge that first to release both together",
						handoff.path, handoff.release
					)
				})
				.collect()
		}
		Err(error) => vec![format!("could not read the handoffs that wait for the sync: {error}")],
	}
}

/// Drop the handoffs that a record on the base branch already released.
///
/// A handoff normally leaves `.changeset/` with the release that uses it. A stale
/// branch, such as a sync request that was merged by hand before, can bring the
/// file back.
fn drop_released_handoffs(
	root: &Path,
	changeset_paths: Vec<PathBuf>,
) -> MonochangeResult<Vec<PathBuf>> {
	let released = released_handoffs(root, &changeset_paths)?;

	Ok(changeset_paths
		.into_iter()
		.filter(|path| !released.contains(&normalize_workspace_relative_path(root, path)))
		.collect())
}

/// List the handoffs among `changeset_paths` that a record on the base branch
/// already released, relative to `root`.
fn released_handoffs(
	root: &Path,
	changeset_paths: &[PathBuf],
) -> MonochangeResult<BTreeSet<PathBuf>> {
	let mut handoffs = changeset_paths
		.iter()
		.map(|path| normalize_workspace_relative_path(root, path))
		.filter(|path| cohort_handoff::is_canonical_handoff_relative_path(path))
		.collect::<BTreeSet<_>>();

	if !handoffs.is_empty() {
		let released = release_cut::durable_consumed_changeset_paths_on_disk(root)?;
		handoffs.retain(|path| released.contains(path));
	}

	Ok(handoffs)
}

/// Partition discovered changeset paths into `(stale_released, pending)` using
/// the root-relative paths already consumed by unsynced published releases.
fn partition_unsynced_changeset_paths(
	root: &Path,
	discovered_changeset_paths: Vec<PathBuf>,
	unsynced_consumed: &BTreeSet<PathBuf>,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
	if unsynced_consumed.is_empty() {
		return (Vec::new(), discovered_changeset_paths);
	}

	let normalized_consumed = unsynced_consumed
		.iter()
		.map(|path| normalize_workspace_relative_path(root, path))
		.collect::<BTreeSet<_>>();

	discovered_changeset_paths.into_iter().partition(|path| {
		normalized_consumed.contains(&normalize_workspace_relative_path(root, path))
	})
}

/// Resolve the release version recorded for `(owner_id, owner_kind)` in `record`.
fn record_release_version_for_owner<'a>(
	record: &'a ReleaseRecord,
	owner_id: &str,
	owner_kind: ReleaseOwnerKind,
) -> Option<&'a str> {
	record
		.release_targets
		.iter()
		.find(|target| target.kind == owner_kind && target.id == owner_id)
		.or_else(|| {
			record.release_targets.iter().find(|target| {
				owner_kind == ReleaseOwnerKind::Package
					&& target.kind == ReleaseOwnerKind::Group
					&& target.members.iter().any(|member| member == owner_id)
			})
		})
		.map(|target| target.version.as_str())
		.or_else(|| record.versions.get(owner_id).map(String::as_str))
		.or(record.version.as_deref())
}

/// Resolve the currently configured changelog output path for `entry` when its
/// owner still belongs to `selected_cohort_id` and its output is still enabled.
///
/// Returns `None` when the owner moved to another cohort or was removed, when
/// its default or named changelog output was disabled/removed, when the owner
/// is no longer targeted by the named output, or when a versioned path
/// template cannot be rendered from `record`.
fn configured_cohort_changelog_path_for_entry(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	selected_cohort_id: &str,
	record: &ReleaseRecord,
	entry: &ReleaseManifestChangelog,
) -> Option<PathBuf> {
	let configuration = &loaded.configuration;
	let (default_changelog, owner_path) = match entry.owner_kind {
		ReleaseOwnerKind::Package => {
			let package = configuration.package_by_id(&entry.owner_id)?;
			if loaded.cohort_for_package(&package.id) != selected_cohort_id {
				return None;
			}
			(package.changelog.as_ref(), package.path.as_path())
		}
		ReleaseOwnerKind::Group => {
			let group = configuration.group_by_id(&entry.owner_id)?;
			if loaded.cohort_for_owner(&group.id) != selected_cohort_id {
				return None;
			}
			(group.changelog.as_ref(), Path::new("."))
		}
	};

	if entry.output == DEFAULT_CHANGELOG_OUTPUT {
		if entry.stream != DEFAULT_CHANGELOG_STREAM {
			return None;
		}
		let changelog = default_changelog?;
		return Some(resolve_config_path(root, &changelog.path));
	}

	let output = configuration.changelog.outputs.get(&entry.output)?;
	if output.stream != entry.stream
		|| !output
			.targets
			.iter()
			.any(|target| target == &entry.owner_id)
	{
		return None;
	}

	let owner_path_str = owner_path.to_string_lossy();
	let mut rendered = output
		.path
		.replace("{{ path }}", &owner_path_str)
		.replace("{{path}}", &owner_path_str)
		.replace("{{ id }}", &entry.owner_id)
		.replace("{{id}}", &entry.owner_id);

	if rendered.contains("{{ version }}") || rendered.contains("{{version}}") {
		let version = record_release_version_for_owner(record, &entry.owner_id, entry.owner_kind)?;
		rendered = rendered
			.replace("{{ version }}", version)
			.replace("{{version}}", version);
	}

	if rendered.contains("{{") || rendered.contains("}}") {
		return None;
	}

	Some(resolve_config_path(root, Path::new(&rendered)))
}

/// Filter unsynced published releases and their changelog entries so changelog
/// carry-forward only touches files positively owned by `cohort`.
///
/// Unconfigured workspaces keep every unsynced record unchanged. Configured
/// cohort workspaces carry forward only records from `cohort` whose changelog
/// owner still belongs to `cohort` and whose currently configured output path
/// matches `entry.path`.
fn scope_unsynced_releases_for_changelog_carry_forward<'a>(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	unsynced: &'a [release_cut::PublishedReleaseRecord],
) -> std::borrow::Cow<'a, [release_cut::PublishedReleaseRecord]> {
	if !loaded.has_cohorts() || unsynced.is_empty() {
		return std::borrow::Cow::Borrowed(unsynced);
	}

	let selected_cohort_id = cohort.id();
	let mut scoped = Vec::new();

	for published in unsynced {
		if !cohort.matches_record_cohort(published.cohort.as_deref()) {
			continue;
		}

		let changelogs = published
			.record
			.changelogs
			.iter()
			.filter(|entry| {
				configured_cohort_changelog_path_for_entry(
					root,
					loaded,
					selected_cohort_id,
					&published.record,
					entry,
				)
				.is_some_and(|configured_path| {
					normalize_workspace_relative_path(root, &configured_path)
						== normalize_workspace_relative_path(root, &entry.path)
				})
			})
			.cloned()
			.collect::<Vec<_>>();

		if changelogs.is_empty() {
			continue;
		}

		let mut filtered_published = published.clone();
		filtered_published.record.changelogs = changelogs;
		scoped.push(filtered_published);
	}

	std::borrow::Cow::Owned(scoped)
}

/// Apply changelog carry-forward for `cohort` using only unsynced releases and
/// entries scoped to `cohort`.
fn apply_unsynced_changelog_carry_forward(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	unsynced_published_releases: &[release_cut::PublishedReleaseRecord],
	changelog_updates: &[monochange_changelog::ChangelogUpdate],
	changelog_file_updates: &mut Vec<FileUpdate>,
) -> MonochangeResult<()> {
	let carried_unsynced_releases = scope_unsynced_releases_for_changelog_carry_forward(
		root,
		loaded,
		cohort,
		unsynced_published_releases,
	);

	if carried_unsynced_releases.is_empty() {
		return Ok(());
	}

	release_cut::carry_forward_unsynced_changelogs(
		root,
		&carried_unsynced_releases,
		changelog_updates,
		changelog_file_updates,
	)
}

/// Select the subset of stale already-consumed changeset files that `cohort`
/// may safely delete during release preparation.
///
/// Unconfigured workspaces keep the existing behavior of deleting every stale
/// consumed changeset. Configured cohort workspaces only delete a stale file
/// when:
/// 1. Every unsynced release record that consumed the file belongs to `cohort`,
///    and
/// 2. The file on disk still parses cleanly under the current configuration
///    with non-empty targets that all belong to `cohort`.
///
/// Sibling cohort notes, files whose ownership moved to another cohort, and
/// files that cannot be safely attributed are left on disk for `sync-release`.
fn select_deletable_stale_changeset_paths(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	unsynced_published_releases: &[release_cut::PublishedReleaseRecord],
	stale_released_changeset_paths: &[PathBuf],
	changeset_context: &monochange_config::ChangesetLoadContext<'_>,
) -> Vec<PathBuf> {
	if stale_released_changeset_paths.is_empty() {
		return Vec::new();
	}

	if !loaded.has_cohorts() {
		return stale_released_changeset_paths.to_vec();
	}

	let selected_cohort_id = cohort.id();
	let mut consuming_cohorts_by_path = BTreeMap::<PathBuf, BTreeSet<Option<&str>>>::new();

	for published in unsynced_published_releases {
		let consumed =
			release_cut::unsynced_consumed_changeset_paths(root, std::slice::from_ref(published));
		for relative in consumed {
			consuming_cohorts_by_path
				.entry(normalize_workspace_relative_path(root, &relative))
				.or_default()
				.insert(published.cohort.as_deref());
		}
	}

	let mut deletable = Vec::new();

	for path in stale_released_changeset_paths {
		let relative = normalize_workspace_relative_path(root, path);
		let Some(consumers) = consuming_cohorts_by_path.get(&relative) else {
			continue;
		};

		if consumers.is_empty()
			|| !consumers
				.iter()
				.all(|record_cohort| cohort.matches_record_cohort(*record_cohort))
		{
			continue;
		}

		let full_path = if path.is_absolute() {
			path.clone()
		} else {
			root.join(path)
		};
		let Ok(contents) = read_changeset_source(&full_path) else {
			continue;
		};
		let Ok(loaded_changeset) =
			load_changeset_contents_with_context(&full_path, &contents, changeset_context)
		else {
			continue;
		};

		if !loaded_changeset.targets.is_empty()
			&& loaded_changeset
				.targets
				.iter()
				.all(|target| changeset_context.cohort_for_target(&target.id) == selected_cohort_id)
		{
			deletable.push(path.clone());
		}
	}

	deletable
}

/// Return the newest stable version of `package` that a stable manifest may
/// require, or `None` when only a prerelease is known.
///
/// `state` is the releasing cohort's own state. Another cohort's prerelease has
/// no entry there, so constraints on it stay as they are.
fn stable_dependency_version(
	package: &PackageRecord,
	released_versions: &BTreeMap<String, String>,
	state: Option<&PrereleaseState>,
) -> Option<String> {
	let released = released_versions
		.get(&package.id)
		.filter(|version| Version::parse(version).is_ok_and(|version| version.pre.is_empty()));

	if let Some(released) = released {
		return Some(released.clone());
	}

	state
		.and_then(|state| state.packages.get(&package.id))
		.map(|entry| &entry.original_stable)
		.or_else(|| {
			package
				.current_version
				.as_ref()
				.filter(|version| version.pre.is_empty())
		})
		.map(ToString::to_string)
}

pub(crate) fn build_dependency_sync_updates_for_configuration(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	discovery: &DiscoveryReport,
	plan: &ReleasePlan,
	base_updates: &[FileUpdate],
	cohorts_configured: bool,
	state: Option<&PrereleaseState>,
) -> MonochangeResult<Vec<FileUpdate>> {
	let released_versions = released_versions_by_record_id(plan);
	let prerelease_record_ids = discovery
		.packages
		.iter()
		.filter(|package| {
			configuration
				.effective_package_prerelease(package_config_id(package))
				.enabled
		})
		.map(|package| package.id.as_str())
		.collect::<BTreeSet<_>>();
	let has_releasing_prerelease = prerelease_record_ids
		.iter()
		.any(|id| released_versions.contains_key(*id));
	let has_stable_package = discovery
		.packages
		.iter()
		.any(|package| !prerelease_record_ids.contains(package.id.as_str()));
	// Cohorts release separately, so a stable package can release while its
	// dependency is still at a prerelease version from an earlier release.
	let has_pending_prerelease = cohorts_configured
		&& discovery.packages.iter().any(|package| {
			package
				.current_version
				.as_ref()
				.is_some_and(|version| !version.pre.is_empty())
		});

	if !(has_releasing_prerelease || has_pending_prerelease) || !has_stable_package {
		return build_dependency_sync_updates(root, discovery, plan, base_updates);
	}

	let prerelease_manifest_paths = discovery
		.packages
		.iter()
		.filter(|package| prerelease_record_ids.contains(package.id.as_str()))
		.map(|package| package.manifest_path.clone())
		.collect::<BTreeSet<_>>();
	let manifest_contents = text_contents_by_path(root, base_updates);

	// Stable manifests never sync dependency constraints to a prerelease version.
	let stable_version_map = map_from_entries(discovery.packages.iter().filter_map(|package| {
		let version = if cohorts_configured {
			stable_dependency_version(package, &released_versions, state)
		} else if prerelease_record_ids.contains(package.id.as_str()) {
			package
				.current_version
				.as_ref()
				.map(|v| stable_version(v).to_string())
		} else {
			released_versions
				.get(&package.id)
				.cloned()
				.or_else(|| package.current_version.as_ref().map(ToString::to_string))
		};
		version.map(|v| (package.name.clone(), v))
	}));
	let full_version_map = planned_version_map(discovery, &released_versions);

	let stable_sync = sync::plan_discovered_workspace_versions_with_overrides(
		root,
		VersionStrategy::Default,
		discovery,
		&stable_version_map,
		&manifest_contents,
	)?;
	let prerelease_sync = sync::plan_discovered_workspace_versions_with_overrides(
		root,
		VersionStrategy::Default,
		discovery,
		&full_version_map,
		&manifest_contents,
	)?;

	let mut updates = Vec::new();
	for file in stable_sync
		.files
		.iter()
		.filter(|file| !prerelease_manifest_paths.contains(&file.manifest_path))
	{
		let updated_contents =
			sync::apply_sync_changes(&file.contents, &file.changes, file.ecosystem)?;
		updates.push(FileUpdate {
			path: file.manifest_path.clone(),
			content: updated_contents.into_bytes(),
		});
	}
	for file in prerelease_sync
		.files
		.iter()
		.filter(|file| prerelease_manifest_paths.contains(&file.manifest_path))
	{
		let updated_contents =
			sync::apply_sync_changes(&file.contents, &file.changes, file.ecosystem)?;
		updates.push(FileUpdate {
			path: file.manifest_path.clone(),
			content: updated_contents.into_bytes(),
		});
	}
	Ok(updates)
}

/// Version of each package after the release, keyed by native package name.
fn planned_version_map(
	discovery: &DiscoveryReport,
	released_versions: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
	map_from_entries(discovery.packages.iter().filter_map(|package| {
		released_versions
			.get(&package.id)
			.cloned()
			.or_else(|| package.current_version.as_ref().map(ToString::to_string))
			.map(|version| (package.name.clone(), version))
	}))
}

/// Contents of every UTF-8 update, keyed by its path joined to `root`.
pub(crate) fn text_contents_by_path(
	root: &Path,
	updates: &[FileUpdate],
) -> BTreeMap<PathBuf, String> {
	map_from_entries(updates.iter().filter_map(|update| {
		let contents = String::from_utf8(update.content.clone()).ok()?;

		Some((root.join(&update.path), contents))
	}))
}

pub(crate) fn build_dependency_sync_updates(
	root: &Path,
	discovery: &DiscoveryReport,
	plan: &ReleasePlan,
	base_updates: &[FileUpdate],
) -> MonochangeResult<Vec<FileUpdate>> {
	let released_versions = released_versions_by_record_id(plan);
	let version_map = planned_version_map(discovery, &released_versions);
	let manifest_contents = text_contents_by_path(root, base_updates);
	let sync_plan = sync::plan_discovered_workspace_versions_with_overrides(
		root,
		VersionStrategy::Default,
		discovery,
		&version_map,
		&manifest_contents,
	)?;

	sync_plan
		.files
		.iter()
		.map(|file| {
			let updated_contents =
				sync::apply_sync_changes(&file.contents, &file.changes, file.ecosystem)?;
			Ok(FileUpdate {
				path: file.manifest_path.clone(),
				content: updated_contents.into_bytes(),
			})
		})
		.collect()
}

pub(crate) fn merge_file_updates(
	base_updates: Vec<FileUpdate>,
	additional_updates: Vec<FileUpdate>,
) -> Vec<FileUpdate> {
	let mut updates = map_from_entries(
		base_updates
			.into_iter()
			.map(|update| (update.path.clone(), update)),
	);

	for update in additional_updates {
		updates.insert(update.path.clone(), update);
	}

	updates.into_values().collect()
}

fn measure_prepare_phase<T>(
	phase_timings: &mut Vec<StepPhaseTiming>,
	label: impl Into<String>,
	action: impl FnOnce() -> MonochangeResult<T>,
) -> MonochangeResult<T> {
	let label = label.into();
	let started_at = Instant::now();
	let result = action();
	record_prepare_phase_timing(phase_timings, label, started_at);
	result
}

fn empty_prepared_release_execution(
	root: &Path,
	changeset_paths: Vec<PathBuf>,
	dry_run: bool,
	phase_timings: Vec<StepPhaseTiming>,
) -> PreparedReleaseExecution {
	PreparedReleaseExecution {
		prepared_release: PreparedRelease {
			plan: ReleasePlan {
				workspace_root: root.to_path_buf(),
				decisions: Vec::new(),
				groups: Vec::new(),
				warnings: Vec::new(),
				unresolved_items: Vec::new(),
				compatibility_evidence: Vec::new(),
			},
			changeset_paths,
			changesets: Vec::new(),
			released_packages: Vec::new(),
			package_publications: Vec::new(),
			version: None,
			group_version: None,
			release_targets: Vec::new(),
			changed_files: Vec::new(),
			changelogs: Vec::new(),
			updated_changelogs: Vec::new(),
			deleted_changesets: Vec::new(),
			dry_run,
			versioning: ResolvedReleaseValues::default(),
		},
		handoff_changesets: Vec::new(),
		cohort_fingerprint: None,
		file_diffs: Vec::new(),
		phase_timings,
		warnings: Vec::new(),
	}
}

/// Resolve declared release values and display labels for the releasing packages.
///
/// Ordinals chain from the previous release record, and train-scoped counters
/// reset when the identity version differs from the previous release of the
/// same owner.
async fn resolve_release_values_for_prepare(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	packages: &[monochange_core::PackageRecord],
	plan: &ReleasePlan,
	cohort: &CohortSelector,
) -> MonochangeResult<ResolvedReleaseValues> {
	// Declared values are configured per package *config* id, so the released
	// versions must be keyed the same way.
	let released = released_versions_by_config_id(plan, packages);

	if released.is_empty() {
		return Ok(ResolvedReleaseValues::default());
	}

	// Re-preparing a release that already has a record must not advance
	// counters again. The record path is a deterministic function of the
	// release targets and cohort, so this is a direct lookup before touching
	// git history.
	if let Some(frozen) = existing_release_values(root, plan, cohort)? {
		return Ok(frozen);
	}

	let needs_versioning = configuration.packages.iter().any(|package| {
		released.contains_key(&package.id)
			&& (!package.values.is_empty()
				|| package.display_version.is_some()
				|| package
					.versioned_files
					.iter()
					.any(|file| file.value_template.is_some()))
	}) || configuration.groups.iter().any(|group| {
		group
			.versioned_files
			.iter()
			.any(|file| file.value_template.is_some())
	});

	if !needs_versioning {
		return Ok(ResolvedReleaseValues::default());
	}

	let timestamp = release_timestamp_from_datetime(resolve_release_datetime());
	let (previous_inputs, previous_version) = previous_release_versioning(root, cohort).await;
	let sorted_tags = load_sorted_tags(root).await;
	let unsynced =
		release_cut::collect_unsynced_published_releases_for_cohort(root, &sorted_tags, cohort)
			.await?;

	let context = ResolveContext {
		root,
		timestamp,
		previous_inputs: previous_inputs.as_ref(),
		previous_version: previous_version.as_deref(),
		published_counters: PublishedCounters::from_records(
			&configuration.packages,
			unsynced.iter().map(|published| &published.record),
		),
		commit: None,
		commit_timestamp: None,
	};
	resolve_release_values(
		&context,
		&configuration.packages,
		&configuration.version_schemes,
		&released,
	)
	.await
}

/// Map released versions onto package config ids.
///
/// Release plans are keyed by discovery record id (`{ecosystem}:{path}`), while
/// declared values live under the configured package id.
fn released_versions_by_config_id(
	plan: &ReleasePlan,
	packages: &[monochange_core::PackageRecord],
) -> BTreeMap<String, String> {
	let released = released_versions_by_record_id(plan);
	map_from_entries(packages.iter().filter_map(|package| {
		let config_id = package.metadata.get("config_id")?;
		let version = released.get(&package.id)?;
		Some((config_id.clone(), version.clone()))
	}))
}

/// Load the values frozen in an existing release record for this plan.
///
/// Returns `None` when no record exists yet, which is the normal first run.
/// The record path is a deterministic function of the release targets'
/// `(id, kind, version)`, so this is a direct lookup rather than a re-resolve.
fn existing_release_values(
	root: &Path,
	plan: &ReleasePlan,
	cohort: &CohortSelector,
) -> MonochangeResult<Option<ResolvedReleaseValues>> {
	let targets = plan
		.groups
		.iter()
		.filter_map(|group| {
			group.planned_version.as_ref().map(|version| {
				ReleaseManifestTarget {
					id: group.group_id.clone(),
					kind: ReleaseOwnerKind::Group,
					version: version.to_string(),
					tag: false,
					release: false,
					version_format: VersionFormat::default(),
					tag_name: String::new(),
					members: group.members.clone(),
					rendered_title: String::new(),
					rendered_changelog_title: String::new(),
					floating_tags: Vec::new(),
				}
			})
		})
		.chain(plan.decisions.iter().filter_map(|decision| {
			decision.planned_version.as_ref().map(|version| {
				ReleaseManifestTarget {
					id: decision.package_id.clone(),
					kind: ReleaseOwnerKind::Package,
					version: version.to_string(),
					tag: false,
					release: false,
					version_format: VersionFormat::default(),
					tag_name: String::new(),
					members: Vec::new(),
					rendered_title: String::new(),
					rendered_changelog_title: String::new(),
					floating_tags: Vec::new(),
				}
			})
		}))
		.collect::<Vec<_>>();

	if targets.is_empty() {
		return Ok(None);
	}

	let paths = release_record_paths_for_cohort(root, &targets, cohort);

	if !paths.absolute.exists() {
		return Ok(None);
	}

	let contents = fs::read_to_string(&paths.absolute).map_err(|error| {
		MonochangeError::IoSource {
			path: paths.absolute.clone(),
			source: error,
		}
	})?;
	let cohort_record = monochange_core::cohort::parse_cohort_release_record_json(&contents)
		.map_err(|error| {
			MonochangeError::Config(format!(
				"could not read the existing release record at {}: {error}",
				paths.relative.display()
			))
		})?;
	let record = cohort_record.into_record();

	if record.values.is_empty() && record.labels.is_empty() {
		return Ok(None);
	}

	Ok(Some(values_from_record(&record)))
}

/// Rebuild resolved values from a record's frozen value map.
pub(crate) fn values_from_record(record: &ReleaseRecord) -> ResolvedReleaseValues {
	let mut packages: BTreeMap<String, PackageValues> = BTreeMap::new();

	for (key, value) in &record.values {
		if let Some((package_id, value_id)) = key.split_once('.') {
			packages
				.entry(package_id.to_string())
				.or_default()
				.values
				.insert(value_id.to_string(), value.clone());
		}
	}

	for (package_id, label) in &record.labels {
		packages.entry(package_id.clone()).or_default().label = Some(label.clone());
	}

	ResolvedReleaseValues {
		packages,
		label_inputs: record.label_inputs.clone(),
	}
}

/// Read the label inputs and identity version from the previous release record
/// for `cohort`, consulting unsynced published cut release tags when they are
/// newer than `HEAD`.
async fn previous_release_versioning(
	root: &Path,
	cohort: &CohortSelector,
) -> (
	Option<monochange_core::versioning::LabelInputs>,
	Option<String>,
) {
	// The previous release record supplies both the ordinal chaining context
	// and the identity that train-scoped counters compare against.
	let head_record = discover_release_record_for_cohort(root, "HEAD", cohort)
		.await
		.ok()
		.map(|discovery| discovery.record.into_record());
	let sorted_tags = load_sorted_tags(root).await;
	let unsynced =
		release_cut::latest_unsynced_release_versioning(root, &sorted_tags, cohort).await;

	match (head_record, unsynced) {
		(Some(record), Some((unsynced_inputs, unsynced_version, unsynced_created_at)))
			if unsynced_created_at > record.created_at =>
		{
			(unsynced_inputs, unsynced_version)
		}
		(Some(record), _) => {
			let inputs = (!record.label_inputs.is_empty()).then_some(record.label_inputs);
			let version = record
				.release_targets
				.first()
				.map(|target| target.version.clone())
				.or(record.version);
			(inputs, version)
		}
		(None, Some((unsynced_inputs, unsynced_version, _))) => (unsynced_inputs, unsynced_version),
		(None, None) => (None, None),
	}
}

/// Convert a local datetime into the UTC calendar context values use.
pub(crate) fn release_timestamp_from_datetime(
	datetime: chrono::NaiveDateTime,
) -> monochange_core::versioning::ReleaseTimestamp {
	use chrono::Datelike;
	use chrono::Timelike;
	monochange_core::versioning::ReleaseTimestamp::new(
		u16::try_from(datetime.year()).unwrap_or(1970),
		u8::try_from(datetime.month()).unwrap_or(1),
		u8::try_from(datetime.day()).unwrap_or(1),
		u8::try_from(datetime.hour()).unwrap_or(0),
		u8::try_from(datetime.minute()).unwrap_or(0),
		u8::try_from(datetime.second()).unwrap_or(0),
	)
	.unwrap_or_else(|_| {
		// patch-coverage:ignore-start -- chrono yields month 1-12, day 1-31, and time within 23:59:59, all of which `new` accepts, so this cannot fail.
		monochange_core::versioning::ReleaseTimestamp::new(1970, 1, 1, 0, 0, 0).unwrap_or_default()
	})
	// patch-coverage:ignore-end
}

async fn measure_async_prepare_phase<T>(
	phase_timings: &mut Vec<StepPhaseTiming>,
	label: impl Into<String>,
	future: impl Future<Output = T>,
) -> T {
	let label = label.into();
	let started_at = Instant::now();
	let result = future.await;
	record_prepare_phase_timing(phase_timings, label, started_at);
	result
}

fn capture_prepare_phase<T>(
	label: impl Into<String>,
	action: impl FnOnce() -> MonochangeResult<T>,
) -> (MonochangeResult<T>, StepPhaseTiming) {
	let label = label.into();
	let started_at = Instant::now();
	let result = action();
	(
		result,
		StepPhaseTiming {
			label,
			duration: started_at.elapsed(),
		},
	)
}

fn record_prepare_phase_timing(
	phase_timings: &mut Vec<StepPhaseTiming>,
	label: impl Into<String>,
	started_at: Instant,
) {
	phase_timings.push(StepPhaseTiming {
		label: label.into(),
		duration: started_at.elapsed(),
	});
}

fn read_changeset_source(path: &Path) -> MonochangeResult<String> {
	fs::read_to_string(path)
		.map_err(|error| MonochangeError::Io(format!("failed to read {}: {error}", path.display())))
}

fn delete_changeset_file(path: &Path) -> MonochangeResult<()> {
	fs::remove_file(path).map_err(|error| {
		MonochangeError::Io(format!("failed to delete {}: {error}", path.display()))
	})
}

fn changeset_context_phase_label(source: &SourceConfiguration, dry_run: bool) -> String {
	if dry_run {
		format!("annotate changeset context via {}", source.provider)
	} else {
		format!("enrich changeset context via {}", source.provider)
	}
}

async fn apply_source_changeset_context_with_timing(
	phase_timings: &mut Vec<StepPhaseTiming>,
	source: &SourceConfiguration,
	dry_run: bool,
	changesets: &mut [PreparedChangeset],
) {
	let label = changeset_context_phase_label(source, dry_run);
	let started_at = Instant::now();
	apply_source_changeset_context(source, dry_run, changesets).await;
	record_prepare_phase_timing(phase_timings, label, started_at);
}

struct SourceChangesetContextTask {
	handle: JoinHandle<(Vec<PreparedChangeset>, StepPhaseTiming)>,
}

impl SourceChangesetContextTask {
	fn new(handle: JoinHandle<(Vec<PreparedChangeset>, StepPhaseTiming)>) -> Self {
		Self { handle }
	}
}

impl Drop for SourceChangesetContextTask {
	fn drop(&mut self) {
		self.handle.abort();
	}
}

fn spawn_source_changeset_context_task(
	source: SourceConfiguration,
	dry_run: bool,
	mut changesets: Vec<PreparedChangeset>,
) -> SourceChangesetContextTask {
	SourceChangesetContextTask::new(tokio::spawn(async move {
		let label = changeset_context_phase_label(&source, dry_run);
		let started_at = Instant::now();
		apply_source_changeset_context(&source, dry_run, &mut changesets).await;
		(
			changesets,
			StepPhaseTiming {
				label,
				duration: started_at.elapsed(),
			},
		)
	}))
}

async fn join_source_changeset_context_task(
	phase_timings: &mut Vec<StepPhaseTiming>,
	mut task: SourceChangesetContextTask,
) -> MonochangeResult<Vec<PreparedChangeset>> {
	let (changesets, timing) = (&mut task.handle).await.map_err(|_| {
		MonochangeError::Io("background changeset context enrichment panicked".to_string())
	})?;
	phase_timings.push(timing);
	Ok(changesets)
}

async fn apply_source_changeset_context(
	source: &SourceConfiguration,
	dry_run: bool,
	changesets: &mut [PreparedChangeset],
) {
	let adapter = hosted_sources::configured_hosted_source_adapter(source);

	if dry_run {
		adapter.annotate_changeset_context(source, changesets);
	} else {
		run_changeset_context_enrichment_with_timeout(
			source,
			changeset_context_timeout(source),
			adapter.enrich_changeset_context(source, changesets),
		)
		.await;
	}
}

fn changeset_context_timeout(source: &SourceConfiguration) -> Duration {
	Duration::from_secs(source.releases.changeset_context_timeout_seconds)
}

async fn run_changeset_context_enrichment_with_timeout(
	source: &SourceConfiguration,
	timeout_after: Duration,
	enrichment: impl Future<Output = ()>,
) -> bool {
	if timeout(timeout_after, enrichment).await.is_ok() {
		return true;
	}

	let timeout_ms = timeout_after.as_millis();
	tracing::warn!(provider = %source.provider, timeout_ms, "timed out enriching changeset context");
	false
}

fn materialize_lockfile_command_updates_with_timing(
	phase_timings: &mut Vec<StepPhaseTiming>,
	root: &Path,
	base_updates: &[FileUpdate],
	lockfile_commands: &[LockfileCommandExecution],
) -> MonochangeResult<Vec<FileUpdate>> {
	let started_at = Instant::now();
	let result = materialize_lockfile_command_updates(root, base_updates, lockfile_commands);
	record_prepare_phase_timing(
		phase_timings,
		"materialize lockfile command updates",
		started_at,
	);
	result
}

#[cfg(test)]
#[path = "__tests__/workspace_ops_tests.rs"]
mod workspace_ops_tests;
