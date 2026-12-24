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

use monochange_config::ChangesetLoadContext;
use monochange_config::LoadedChangesetFile;
use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::load_changeset_contents_with_context;
use monochange_core::BumpSeverity;
use monochange_core::ChangesetTargetKind;
use monochange_core::DiscoveryReport;
use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::ReleasePlan;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::CrossCohortBumps;
use monochange_graph::CohortHandoff;
use monochange_graph::handoff_changeset_file_name;
use semver::Version;

use crate::FileUpdate;
use crate::cohort_constraints::review_constraints;
use crate::cohort_constraints::update_cargo_workspace_dependencies;
use crate::prepared_release_cache::content_hash;
use crate::sync;
use crate::versioned_files::released_versions_by_record_id;
use crate::workspace_ops::map_from_entries;
use crate::workspace_ops::merge_file_updates;
use crate::workspace_ops::package_config_id;
use crate::workspace_ops::packages_by_id;
use crate::workspace_ops::push_change_target_markdown;
use crate::workspace_ops::text_contents_by_path;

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
	let versions = released_versions_by_record_id(plan)
		.into_iter()
		.filter_map(|(package_id, version)| Some((package_id, Version::parse(&version).ok()?)))
		.filter(|(_, version)| version.pre.is_empty());

	map_from_entries(versions)
}

/// Render the hand-off changesets for the bumps that stopped at a cohort
/// boundary, sorted by path.
///
/// Each released package gets one changeset per consuming cohort, so every file
/// targets a single cohort. When cohorts depend on each other in a cycle,
/// `caused_by` also lists the releases that led to this one, and causes with
/// different histories get their own file. The file name is a hash of the
/// contents: preparing the same release again produces the same files, and a
/// later release never overwrites a note that is still pending.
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
	let config_ids = map_from_entries(
		packages
			.iter()
			.map(|package| (package.id.as_str(), package_config_id(package))),
	);
	let released_versions = stable_released_versions(plan);
	let mut targets = BTreeMap::<(Vec<&str>, &str), (&Version, BTreeSet<&str>)>::new();

	for handoff in handoffs {
		let (Some(version), Some(source), Some(dependent)) = (
			released_versions.get(&handoff.source_package_id),
			config_ids.get(handoff.source_package_id.as_str()),
			config_ids.get(handoff.dependent_package_id.as_str()),
		) else {
			continue;
		};

		let ancestors = handoff
			.ancestor_package_ids
			.iter()
			.filter_map(|package_id| config_ids.get(package_id.as_str()));
		let caused_by = std::iter::once(source).chain(ancestors).copied().collect();

		targets
			.entry((caused_by, loaded.cohort_for_package(dependent)))
			.or_insert_with(|| (version, BTreeSet::new()))
			.1
			.insert(dependent);
	}

	let updates = targets
		.into_iter()
		.map(|((caused_by, _), (version, dependents))| {
			let source = caused_by.first().copied().unwrap_or_default();
			let caused_by = caused_by
				.iter()
				.map(ToString::to_string)
				.collect::<Vec<_>>();
			let (file_name, contents) = render_handoff_changeset_markdown(
				&loaded.configuration,
				&dependents,
				&caused_by,
				source,
				version,
			)?;

			Ok(FileUpdate {
				path: root.join(".changeset").join(file_name),
				content: contents.into_bytes(),
			})
		})
		.collect::<MonochangeResult<Vec<_>>>()?;

	// Merging orders the updates by path.
	Ok(merge_file_updates(updates, Vec::new()))
}

/// Render the canonical filename and markdown contents for a generated handoff
/// changeset.
///
/// Both handoff generation and unsynced handoff blob validation use this
/// helper so recorded blobs must match the exact canonical generator output.
pub(crate) fn render_handoff_changeset_markdown(
	configuration: &WorkspaceConfiguration,
	dependents: &BTreeSet<&str>,
	caused_by: &[String],
	source: &str,
	version: &Version,
) -> MonochangeResult<(String, String)> {
	let mut contents = String::from("---\n");

	for dependent in dependents {
		push_change_target_markdown(
			&mut contents,
			configuration,
			dependent,
			BumpSeverity::Patch,
			None,
			None,
			caused_by,
		)?;
	}

	let summary = format!("---\n\n# Updated `{source}` to {version}\n");
	contents.push_str(&summary);
	let file_name = handoff_changeset_file_name(content_hash(contents.as_bytes()));

	Ok((file_name, contents))
}

/// Return `true` when `relative` is a canonical `.changeset/handoff-<16 hex>.md`
/// path directly inside `.changeset/`.
#[must_use]
pub(crate) fn is_canonical_handoff_relative_path(relative: &Path) -> bool {
	relative
		.to_str()
		.is_some_and(|raw| parse_canonical_handoff_file_name(raw).is_some())
}

fn parse_canonical_handoff_file_name(raw_path: &str) -> Option<&str> {
	let hash = raw_path
		.strip_prefix(".changeset/handoff-")?
		.strip_suffix(".md")?;

	if hash.len() == 16
		&& hash
			.bytes()
			.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
	{
		raw_path.strip_prefix(".changeset/")
	} else {
		None
	}
}

/// Validate that `raw_path` recorded in an unsynced release record is a safe
/// canonical `.changeset/handoff-<16 lowercase hex>.md` path with no traversal,
/// subdirectories, absolute prefix, or arbitrary filenames.
///
/// Returns `(relative_path, file_name)`.
pub(crate) fn validate_canonical_handoff_path(
	raw_path: &str,
	tag_name: &str,
	commit: &str,
) -> MonochangeResult<(PathBuf, String)> {
	let Some(file_name) = parse_canonical_handoff_file_name(raw_path) else {
		return Err(MonochangeError::Config(format!(
			"unsynced release `{tag_name}` ({}) lists invalid handoff changeset path `{raw_path}`; expected canonical `.changeset/handoff-<16 lowercase hex>.md`",
			crate::short_commit_sha(commit),
		)));
	};

	Ok((PathBuf::from(raw_path), file_name.to_string()))
}

/// Check that `file_name` is the hash of the handoff changeset's `contents`.
pub(crate) fn validate_handoff_content_hash(
	relative_path: &Path,
	file_name: &str,
	contents: &str,
) -> MonochangeResult<()> {
	let expected_hash_file_name = handoff_changeset_file_name(content_hash(contents.as_bytes()));

	if expected_hash_file_name != file_name {
		return Err(MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` content hash does not match its filename (expected `{expected_hash_file_name}`)",
			relative_path.display(),
		)));
	}

	Ok(())
}

/// Validate a handoff blob read from an unsynced release commit against the
/// canonical handoff generator and the workspace changeset parser.
///
/// Rejects filename hash mismatches, non-canonical markdown, non-patch or
/// prerelease handoffs, missing/inconsistent `caused_by`, extra body details,
/// unknown targets, and cross-cohort targets.
pub(crate) fn validate_generated_handoff_changeset(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	relative_path: &Path,
	file_name: &str,
	contents: &str,
	changeset_context: &ChangesetLoadContext<'_>,
) -> MonochangeResult<LoadedChangesetFile> {
	validate_handoff_content_hash(relative_path, file_name, contents)?;

	let virtual_path = root.join(relative_path);
	let loaded = load_changeset_contents_with_context(&virtual_path, contents, changeset_context)?;

	let Some(first_target) = loaded.targets.first() else {
		return Err(MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` does not match canonical generated handoff format",
			relative_path.display(),
		)));
	};
	if loaded.details.is_some() {
		return Err(MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` does not match canonical generated handoff format",
			relative_path.display(),
		)));
	}

	let first_caused_by = &first_target.caused_by;
	let Some(source) = first_caused_by.first().map(String::as_str) else {
		return Err(MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` is missing `caused_by` metadata",
			relative_path.display(),
		)));
	};

	let mut dependents = BTreeSet::new();

	for target in &loaded.targets {
		if target.kind != ChangesetTargetKind::Package
			|| target.bump != Some(BumpSeverity::Patch)
			|| target.explicit_version.is_some()
			|| target.change_type.is_some()
			|| !target.evidence_refs.is_empty()
			|| target.caused_by != *first_caused_by
		{
			return Err(MonochangeError::Config(format!(
				"unsynced handoff changeset `{}` contains non-canonical target metadata for `{}`",
				relative_path.display(),
				target.id,
			)));
		}

		dependents.insert(target.id.as_str());
	}

	let expected_summary_prefix = format!("Updated `{source}` to ");
	let version_str = loaded
		.summary
		.as_deref()
		.and_then(|summary| summary.strip_prefix(&expected_summary_prefix))
		.ok_or_else(|| {
			MonochangeError::Config(format!(
				"unsynced handoff changeset `{}` does not match canonical summary `# Updated `{source}` to <version>`",
				relative_path.display(),
			))
		})?;
	let version = Version::parse(version_str).map_err(|error| {
		MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` has invalid release version `{version_str}`: {error}",
			relative_path.display(),
		))
	})?;

	if !version.pre.is_empty() {
		return Err(MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` must not reference prerelease version `{version}`",
			relative_path.display(),
		)));
	}

	let (_, rendered_contents) = render_handoff_changeset_markdown(
		configuration,
		&dependents,
		first_caused_by,
		source,
		&version,
	)?;

	if rendered_contents != contents {
		return Err(MonochangeError::Config(format!(
			"unsynced handoff changeset `{}` does not match canonical generated handoff contents",
			relative_path.display(),
		)));
	}

	Ok(loaded)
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
	let inherited_versions = map_from_entries(
		external_packages
			.filter(|package| package.metadata.contains_key("uses_workspace_version"))
			.filter_map(|package| {
				let version = package.current_version.as_ref()?.to_string();

				Some((
					root.join(&package.workspace_root).join("Cargo.toml"),
					version,
				))
			}),
	);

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

/// Update the Cargo workspace roots of the packages that `plan` releases for
/// several cohorts at once.
///
/// The Cargo adapter moves `[workspace.package].version` when all released
/// packages share one version, whichever cohort inherits it. Here the version
/// follows only the packages that inherit it, which all belong to one cohort.
///
/// # Errors
///
/// Returns [`MonochangeError`] if a workspace manifest cannot be read or parsed.
pub(crate) fn build_cargo_workspace_updates(
	root: &Path,
	packages: &[PackageRecord],
	plan: &ReleasePlan,
	base_updates: &[FileUpdate],
) -> MonochangeResult<Vec<FileUpdate>> {
	let released_versions = released_versions_by_record_id(plan);
	let contents_by_path = text_contents_by_path(root, base_updates);
	let mut dependencies_by_manifest = BTreeMap::<PathBuf, BTreeMap<String, String>>::new();
	let mut updates = Vec::new();

	for package in packages {
		if package.ecosystem == Ecosystem::Cargo
			&& let Some(version) = released_versions.get(&package.id)
		{
			dependencies_by_manifest
				.entry(root.join(&package.workspace_root).join("Cargo.toml"))
				.or_default()
				.insert(package.name.clone(), version.clone());
		}
	}

	for (path, dependencies) in dependencies_by_manifest {
		let contents = match contents_by_path.get(&path) {
			Some(contents) => contents.clone(),
			None if path.is_file() => sync::read_manifest(&path)?,
			None => continue,
		};
		let inherited_version = packages
			.iter()
			.filter(|package| package.metadata.contains_key("uses_workspace_version"))
			.filter(|package| root.join(&package.workspace_root).join("Cargo.toml") == path)
			.filter_map(|package| {
				released_versions
					.get(&package.id)
					.and_then(|version| Version::parse(version).ok())
					.or_else(|| package.current_version.clone())
			})
			.max()
			.map(|version| version.to_string());
		let new_contents = monochange_cargo::update_versioned_file_text(
			&contents,
			monochange_cargo::CargoVersionedFileKind::Manifest,
			&[],
			None,
			inherited_version.as_deref(),
			&dependencies,
			&BTreeMap::new(),
		)
		.map_err(|error| {
			MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
		})?;

		if new_contents != contents {
			updates.push(FileUpdate {
				path,
				content: new_contents.into_bytes(),
			});
		}
	}

	Ok(updates)
}

/// Update dependency constraints outside the releasing cohort that no longer
/// admit a released version.
///
/// Constraints that still admit the new version stay as they are, so a
/// compatible release leaves the other cohorts' manifests untouched. Only
/// cohorts with the `handoff` policy are written. A warning names every
/// constraint left for a person: those of other policies, those that need more
/// than a new range, and those that cannot be compared. Cargo's
/// `[workspace.dependencies]` entry belongs to the released package, so it is
/// kept valid whatever the consumers' policies.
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
	let package_by_id = packages_by_id(&discovery.packages);
	let mut contents_by_path = text_contents_by_path(root, base_updates);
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

		let path = root.join(&consumer.manifest_path);
		let contents = match contents_by_path.get(&path) {
			Some(contents) => contents.clone(),
			None => sync::read_manifest(&path)?,
		};
		let review = review_constraints(&contents, consumer, source, version).map_err(|error| {
			sync::sync_context_error("update", consumer.ecosystem, &path, &error)
		})?;
		let consumer_label = format!(
			"`{}` (cohort `{consumer_cohort}`) requires `{}`",
			package_config_id(consumer),
			package_config_id(source),
		);

		if !review.unknown.is_empty() {
			warnings.push(format!(
				"{consumer_label} {}, which monochange cannot compare with the new version {version}; check the constraint by hand",
				quoted_list(&review.unknown),
			));
		}

		if review.excluding.is_empty() {
			continue;
		}

		let reason = if consumer_policy(loaded, consumer_cohort) != CrossCohortBumps::Handoff {
			format!("because `[cohort.{consumer_cohort}].cross_cohort_bumps` is not `handoff`")
		} else if let Some(updated) = review.updated {
			contents_by_path.insert(path.clone(), updated);
			updated_paths.insert(path);
			continue;
		} else {
			"because a new major version also changes the import path".to_string()
		};

		warnings.push(format!(
			"{consumer_label} {}, which excludes the new version {version}; update the constraint by hand, {reason}",
			quoted_list(&review.excluding),
		));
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

		if let Some(updated) =
			update_cargo_workspace_dependencies(&contents, &package.name, version).map_err(
				|error| {
					MonochangeError::Config(format!("failed to parse {}: {error}", path.display()))
				},
			)? {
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

fn quoted_list(values: &BTreeSet<String>) -> String {
	values
		.iter()
		.map(|value| format!("`{value}`"))
		.collect::<Vec<_>>()
		.join(", ")
}

#[cfg(test)]
#[path = "__tests__/cohort_handoff_tests.rs"]
mod tests;
