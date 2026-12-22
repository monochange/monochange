//! Writes one cohort's release makes on behalf of other cohorts: hand-off
//! changesets and dependency constraints that no longer admit a new version.
//!
//! Nothing here touches disk. Every function returns the updates to apply with
//! the rest of the release, so previews stay read-only and a failure leaves the
//! workspace unchanged.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_core::BumpSeverity;
use monochange_core::DiscoveryReport;
use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::ReleasePlan;
use monochange_core::VersionStrategy;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::CrossCohortBumps;
use monochange_graph::CohortHandoff;
use semver::Version;
use semver::VersionReq;
use toml_edit::DocumentMut;

use crate::FileUpdate;
use crate::prepared_release_cache::content_hash;
use crate::sync;
use crate::versioned_files::released_versions_by_record_id;
use crate::workspace_ops::package_config_id;
use crate::workspace_ops::push_change_target_markdown;

/// Updates to manifests this release's cohort does not own.
#[derive(Debug, Default)]
pub(crate) struct ExternalConstraintUpdates {
	pub(crate) updates: Vec<FileUpdate>,
	pub(crate) warnings: Vec<String>,
}

/// Return the `cross_cohort_bumps` policy of the consuming cohort `cohort_id`.
fn consumer_policy(loaded: &LoadedWorkspaceConfiguration, cohort_id: &str) -> CrossCohortBumps {
	loaded
		.cohorts
		.iter()
		.find(|cohort| cohort.id == cohort_id)
		.map(|cohort| cohort.cross_cohort_bumps)
		.unwrap_or_default()
}

/// Stable versions `plan` releases, keyed by package record id.
///
/// Prereleases never reach other cohorts: a stable package must not be moved
/// to a prerelease dependency.
fn stable_released_versions(plan: &ReleasePlan) -> BTreeMap<String, Version> {
	released_versions_by_record_id(plan)
		.into_iter()
		.filter_map(|(package_id, version)| Some((package_id, Version::parse(&version).ok()?)))
		.filter(|(_, version)| version.pre.is_empty())
		.collect()
}

/// Render the hand-off changesets for the bumps that stopped at a cohort
/// boundary, sorted by path.
///
/// Each released package gets one changeset per consuming cohort, so every file
/// targets a single cohort. The file name is a hash of the contents: preparing
/// the same release again produces the same files, and a later release never
/// overwrites a note that is still pending.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a changeset target cannot be rendered.
pub(crate) fn build_handoff_changesets(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	packages: &[PackageRecord],
	plan: &ReleasePlan,
	handoffs: &[CohortHandoff],
) -> MonochangeResult<Vec<FileUpdate>> {
	let config_ids = packages
		.iter()
		.map(|package| (package.id.as_str(), package_config_id(package)))
		.collect::<BTreeMap<_, _>>();
	let released_versions = stable_released_versions(plan);
	let mut targets = BTreeMap::<(&str, &str), (&Version, BTreeSet<&str>)>::new();

	for handoff in handoffs {
		let (Some(version), Some(source), Some(dependent)) = (
			released_versions.get(&handoff.source_package_id),
			config_ids.get(handoff.source_package_id.as_str()),
			config_ids.get(handoff.dependent_package_id.as_str()),
		) else {
			continue;
		};

		targets
			.entry((source, loaded.cohort_for_package(dependent)))
			.or_insert_with(|| (version, BTreeSet::new()))
			.1
			.insert(dependent);
	}

	let mut updates = targets
		.into_iter()
		.map(|((source, _), (version, dependents))| {
			let mut contents = String::from("---\n");

			for dependent in dependents {
				push_change_target_markdown(
					&mut contents,
					&loaded.configuration,
					dependent,
					BumpSeverity::Patch,
					None,
					None,
					&[source.to_string()],
				)?;
			}

			let summary = format!("---\n\n# Updated `{source}` to {version}\n");
			contents.push_str(&summary);
			let hash = content_hash(contents.as_bytes());

			Ok(FileUpdate {
				path: root.join(format!(".changeset/handoff-{hash:016x}.md")),
				content: contents.into_bytes(),
			})
		})
		.collect::<MonochangeResult<Vec<_>>>()?;
	updates.sort_by(|left, right| left.path.cmp(&right.path));

	Ok(updates)
}

/// Restore `[workspace.package].version` where packages of another cohort
/// inherit it.
///
/// The Cargo adapter moves that version along whenever every released package
/// shares one version, which would release the inheriting packages by accident.
/// Updates left without a change are dropped.
///
/// # Errors
///
/// Returns [`MonochangeError`] if an updated root manifest cannot be parsed.
pub(crate) fn keep_inherited_workspace_versions<'a>(
	root: &Path,
	external_packages: impl Iterator<Item = &'a PackageRecord>,
	updates: &mut Vec<FileUpdate>,
) -> MonochangeResult<()> {
	let inherited_versions = external_packages
		.filter(|package| package.metadata.contains_key("uses_workspace_version"))
		.filter_map(|package| {
			let version = package.current_version.as_ref()?.to_string();

			Some((
				root.join(&package.workspace_root).join("Cargo.toml"),
				version,
			))
		})
		.collect::<BTreeMap<_, _>>();

	for update in updates.iter_mut() {
		let path = root.join(&update.path);
		let Some(version) = inherited_versions.get(&path) else {
			continue;
		};
		let restored = monochange_cargo::update_versioned_file_text(
			&String::from_utf8_lossy(&update.content),
			monochange_cargo::CargoVersionedFileKind::Manifest,
			&[],
			None,
			Some(version),
			&BTreeMap::new(),
			&BTreeMap::new(),
		)
		.map_err(|error| {
			MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
		})?;

		update.content = restored.into_bytes();
	}

	updates.retain(|update| {
		let path = root.join(&update.path);

		!inherited_versions.contains_key(&path)
			|| std::fs::read(&path).map_or(true, |contents| contents != update.content)
	});

	Ok(())
}

/// Update dependency constraints outside the releasing cohort that no longer
/// admit a released version.
///
/// Constraints that still admit the new version stay as they are, so a
/// compatible release leaves the other cohorts' manifests untouched. Only
/// cohorts with the `handoff` policy are written; for the others a warning
/// names the constraint. Cargo's `[workspace.dependencies]` entry belongs to
/// the released package, so it is kept valid whatever the consumers' policies.
///
/// `base_updates` are the pending updates to the releasing cohort's own files.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a consuming manifest cannot be read, parsed,
/// or updated.
pub(crate) fn build_external_constraint_updates(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	discovery: &DiscoveryReport,
	plan: &ReleasePlan,
	cohort: &CohortSelector,
	base_updates: &[FileUpdate],
) -> MonochangeResult<ExternalConstraintUpdates> {
	let released_versions = stable_released_versions(plan);
	let package_by_id = discovery
		.packages
		.iter()
		.map(|package| (package.id.as_str(), package))
		.collect::<BTreeMap<_, _>>();
	let mut contents_by_path = base_updates
		.iter()
		.filter_map(|update| {
			let contents = String::from_utf8(update.content.clone()).ok()?;

			Some((root.join(&update.path), contents))
		})
		.collect::<BTreeMap<_, _>>();
	let mut updated_paths = BTreeSet::new();
	let mut warnings = Vec::new();
	let edges = discovery
		.dependencies
		.iter()
		.map(|edge| (edge.from_package_id.as_str(), edge.to_package_id.as_str()))
		.collect::<BTreeSet<_>>();

	for (consumer_id, source_id) in edges {
		let (Some(version), Some(&consumer), Some(&source)) = (
			released_versions.get(source_id),
			package_by_id.get(consumer_id),
			package_by_id.get(source_id),
		) else {
			continue;
		};
		let consumer_cohort = loaded.cohort_for_package(package_config_id(consumer));

		if consumer_cohort == cohort.id() {
			continue;
		}

		let Some(file) = outdated_constraints(root, consumer, source, version, &contents_by_path)?
		else {
			continue;
		};

		if consumer_policy(loaded, consumer_cohort) != CrossCohortBumps::Handoff {
			let constraints = file
				.changes
				.iter()
				.map(|change| format!("`{}`", change.old_value))
				.collect::<BTreeSet<_>>()
				.into_iter()
				.collect::<Vec<_>>()
				.join(", ");
			warnings.push(format!(
				"`{}` (cohort `{consumer_cohort}`) requires `{}` {constraints}, which excludes the new version {version}; update the constraint by hand, because `[cohort.{consumer_cohort}].cross_cohort_bumps` is not `handoff`",
				package_config_id(consumer),
				package_config_id(source),
			));
			continue;
		}

		let updated = sync::apply_sync_changes(&file.contents, &file.changes, file.ecosystem)?;
		contents_by_path.insert(file.manifest_path.clone(), updated);
		updated_paths.insert(file.manifest_path);
	}

	for (package_id, version) in &released_versions {
		let Some(package) = package_by_id
			.get(package_id.as_str())
			.filter(|package| package.ecosystem == Ecosystem::Cargo)
		else {
			continue;
		};
		let path = package.workspace_root.join("Cargo.toml");
		let contents = match contents_by_path.get(&path) {
			Some(contents) => contents.clone(),
			None if path.is_file() => sync::read_manifest(&path)?,
			None => continue,
		};

		if let Some(updated) = update_cargo_workspace_dependency(&contents, package, version)
			.map_err(|error| {
				MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
			})? {
			contents_by_path.insert(path.clone(), updated);
			updated_paths.insert(path);
		}
	}

	let updates = updated_paths
		.into_iter()
		.filter_map(|path: PathBuf| {
			let content = contents_by_path.remove(&path)?.into_bytes();

			Some(FileUpdate { path, content })
		})
		.collect();

	Ok(ExternalConstraintUpdates { updates, warnings })
}

/// Plan the edits to `consumer`'s manifest for constraints on `source` that
/// exclude `version`, or `None` when every constraint still admits it.
fn outdated_constraints(
	root: &Path,
	consumer: &PackageRecord,
	source: &PackageRecord,
	version: &Version,
	contents_by_path: &BTreeMap<PathBuf, String>,
) -> MonochangeResult<Option<sync::VersionSyncPlanFile>> {
	let discovery = DiscoveryReport {
		workspace_root: root.to_path_buf(),
		packages: vec![consumer.clone(), source.clone()],
		dependencies: Vec::new(),
		version_groups: Vec::new(),
		warnings: Vec::new(),
	};
	let versions = BTreeMap::from([(source.name.clone(), version.to_string())]);
	let plan = sync::plan_discovered_workspace_versions_with_overrides(
		root,
		VersionStrategy::Default,
		&discovery,
		&versions,
		contents_by_path,
	)?;
	let manifest_path = root.join(&consumer.manifest_path);

	Ok(plan
		.files
		.into_iter()
		.find(|file| file.manifest_path == manifest_path)
		.filter(|file| {
			file.changes
				.iter()
				.any(|change| constraint_excludes(consumer.ecosystem, &change.old_value, version))
		}))
}

/// Point the `[workspace.dependencies]` entry for `package` at `version` when
/// it excludes that version.
fn update_cargo_workspace_dependency(
	contents: &str,
	package: &PackageRecord,
	version: &Version,
) -> Result<Option<String>, toml_edit::TomlError> {
	let document = contents.parse::<DocumentMut>()?;
	let excludes_version = document
		.get("workspace")
		.and_then(|workspace| workspace.get("dependencies"))
		.and_then(|dependencies| dependencies.get(&package.name))
		.and_then(|entry| entry.as_str().or_else(|| entry.get("version")?.as_str()))
		.is_some_and(|constraint| constraint_excludes(Ecosystem::Cargo, constraint, version));

	if !excludes_version {
		return Ok(None);
	}

	monochange_cargo::update_versioned_file_text(
		contents,
		monochange_cargo::CargoVersionedFileKind::Manifest,
		&[],
		None,
		None,
		&BTreeMap::from([(package.name.clone(), version.to_string())]),
		&BTreeMap::new(),
	)
	.map(Some)
}

/// Return `true` when `constraint` is a version range that excludes `version`.
///
/// References without a readable range, such as paths, URLs, and tags, are never
/// reported: rewriting one to a version could point the package somewhere else.
fn constraint_excludes(ecosystem: Ecosystem, constraint: &str, version: &Version) -> bool {
	let ranges = match ecosystem {
		Ecosystem::Cargo => VersionReq::parse(constraint).map(|range| vec![range]).ok(),
		// A `require` line is a minimum within one major version.
		Ecosystem::Go => {
			VersionReq::parse(constraint.trim_start_matches('v'))
				.map(|range| vec![range])
				.ok()
		}
		_ => {
			constraint
				.split("||")
				.map(|range| parse_range(ecosystem, range))
				.collect::<Option<Vec<_>>>()
		}
	};

	ranges.is_some_and(|ranges| ranges.iter().all(|range| !range.matches(version)))
}

/// Parse one npm, Deno, Dart, or Python range, where whitespace or commas join
/// comparators and a version without an operator is exact.
fn parse_range(ecosystem: Ecosystem, range: &str) -> Option<VersionReq> {
	let mut comparators = Vec::new();
	let mut operator = String::new();

	for token in range
		.split(|character: char| character.is_whitespace() || character == ',')
		.filter(|token| !token.is_empty())
	{
		operator.push_str(token);

		// Allow `>= 1.0.0` as well as `>=1.0.0`.
		if !token.contains(|character: char| character.is_ascii_alphanumeric() || character == '*')
		{
			continue;
		}

		comparators.push(parse_comparator(ecosystem, &std::mem::take(&mut operator))?);
	}

	operator.is_empty().then(|| {
		VersionReq {
			comparators: comparators.into_iter().flatten().collect(),
		}
	})
}

fn parse_comparator(ecosystem: Ecosystem, token: &str) -> Option<Vec<semver::Comparator>> {
	let normalized = match token {
		// Python's compatible release: `~=1.4.2` allows `1.4.*` and `~=1.4`
		// allows `1.*`, also below 1.0.
		_ if ecosystem == Ecosystem::Python && token.starts_with("~=") => {
			let version = token.trim_start_matches("~=");

			match version.split('.').collect::<Vec<_>>().as_slice() {
				[major, _] => format!(">={version}, <{}", major.parse::<u64>().ok()? + 1),
				_ => format!("~{version}"),
			}
		}
		_ if token.starts_with("==") => format!("={}", token.trim_start_matches('=')),
		_ if token.starts_with(|character: char| character.is_ascii_digit()) => format!("={token}"),
		_ => token.to_string(),
	};
	let range = VersionReq::parse(&normalized).ok()?;

	Some(range.comparators)
}

#[cfg(test)]
#[path = "__tests__/cohort_handoff_tests.rs"]
mod tests;
