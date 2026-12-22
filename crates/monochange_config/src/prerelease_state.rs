//! Ownership checks for committed prerelease state files.
//!
//! The implicit `default` cohort records prerelease state in
//! `.monochange/prerelease-state.json`, and every named cohort records its own
//! `.monochange/prerelease-state/<cohort>.json`. Planning reads only the
//! selected cohort's file, so an entry left in another file would silently
//! restart that owner's series. These checks report such entries instead.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageType;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::COHORT_PRERELEASE_STATE_DIR;
use monochange_core::cohort::CohortDefinition;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::PRERELEASE_STATE_PATH;
use monochange_core::cohort::PRERELEASE_STATE_SCHEMA_VERSION;
use serde::Deserialize;

use super::LoadedWorkspaceConfiguration;
use super::cohort::cohort_for_owner;
use super::cohort::cohort_for_package;
use super::relative_directory_is;

const MOVE_GUIDANCE: &str = "To continue each series, move the entries without changing their versions: copy the source file when the destination does not exist yet, otherwise merge the entries and the `release_note_changesets` lists; then keep only each cohort's own `packages`, `groups`, and `settled_changeset_targets` in its file, and delete a file that has no entries left";

/// The parts of a prerelease state file that name release owners.
#[derive(Debug, Deserialize)]
struct PrereleaseStateOwners {
	schema_version: u32,
	#[serde(default)]
	packages: BTreeMap<String, serde_json::Value>,
	#[serde(default)]
	groups: BTreeMap<String, serde_json::Value>,
	#[serde(default)]
	settled_changeset_targets: BTreeMap<String, BTreeSet<String>>,
}

/// One committed prerelease state file and the cohort its location stands for.
#[derive(Debug)]
struct PrereleaseStateFile {
	/// Cohort id taken from the file location; not necessarily a declared one.
	cohort: String,
	/// Workspace-relative path, always with forward slashes.
	path: String,
}

impl PrereleaseStateFile {
	fn is_declared(&self, cohorts: &[CohortDefinition]) -> bool {
		if self.cohort == DEFAULT_COHORT_ID {
			return self.path == PRERELEASE_STATE_PATH;
		}

		cohorts.iter().any(|cohort| cohort.id == self.cohort)
	}
}

/// Fail when committed prerelease state cannot be attributed to the cohort
/// whose file it is recorded in.
///
/// With `selected`, only problems that could change that cohort's plan are
/// reported, so one cohort's misplaced entries never block another. Without it,
/// every problem is reported, including files that belong to no declared cohort.
/// A file that cannot be read or parsed always fails, because it could hold the
/// selected cohort's entries.
///
/// Workspaces that declare no `[cohort.*]` table and have no
/// `.monochange/prerelease-state/` directory are never inspected.
///
/// # Errors
///
/// Returns [`MonochangeError::Io`] when a state file cannot be read and
/// [`MonochangeError::Diagnostic`] when one is malformed, uses an unsupported
/// schema version, or records an owner that belongs to another cohort.
#[must_use = "the prerelease state check result must be checked"]
pub fn validate_prerelease_state_ownership(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	selected: Option<&CohortSelector>,
) -> MonochangeResult<()> {
	check_state_ownership(
		root,
		&loaded.configuration,
		&loaded.cohorts,
		selected.map(CohortSelector::id),
	)
}

/// [`validate_prerelease_state_ownership`] for callers that only borrow the
/// configuration and its declared cohorts.
pub(super) fn check_state_ownership(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	cohorts: &[CohortDefinition],
	selected: Option<&str>,
) -> MonochangeResult<()> {
	let mut files = cohort_state_files(root)?;

	if files.is_empty() && cohorts.is_empty() {
		return Ok(());
	}

	if root.join(PRERELEASE_STATE_PATH).exists() {
		files.insert(
			0,
			PrereleaseStateFile {
				cohort: DEFAULT_COHORT_ID.to_string(),
				path: PRERELEASE_STATE_PATH.to_string(),
			},
		);
	}

	// Entries recorded in a file that belongs to another cohort.
	let mut misplaced = Vec::new();
	// Files that belong to no declared cohort and protect no configured owner.
	let mut orphaned = Vec::new();

	for file in &files {
		let owners = read_state_owners(root, &file.path)?;
		let declared = file.is_declared(cohorts);
		let mut reported = Vec::new();
		let mut has_misplaced = false;
		let mut check_owner = |kind: &str, id: &str, owner_cohort: &str| {
			if declared && owner_cohort == file.cohort {
				return;
			}

			has_misplaced = true;
			let concerns_selected = selected.is_none_or(|selected| {
				selected == owner_cohort || (declared && selected == file.cohort)
			});

			if concerns_selected {
				reported.push(format!(
					"`{}` records {kind} `{id}`, which belongs to cohort `{owner_cohort}`; move it to `{}`",
					file.path,
					state_path_for(owner_cohort)
				));
			}
		};

		// Owners that are no longer configured are skipped: planning already
		// drops their entries, and they have no series left to protect.
		let settled = owners.settled_changeset_targets.values().flatten();

		for record_id in owners.packages.keys().chain(settled) {
			if let Some(id) = configured_package_id(configuration, record_id) {
				check_owner(
					"package",
					id,
					cohort_for_package(configuration, cohorts, id),
				);
			}
		}

		for id in owners.groups.keys() {
			if configuration.group_by_id(id).is_some() {
				check_owner("group", id, cohort_for_owner(cohorts, id));
			}
		}

		if !declared && !has_misplaced && selected.is_none() {
			orphaned.push(format!("`{}`", file.path));
		}

		// A package can be recorded both as an entry and as a settled target.
		reported.sort();
		reported.dedup();
		misplaced.append(&mut reported);
	}

	let mut problems = String::new();

	if !misplaced.is_empty() {
		problems = format!(
			"prerelease state is recorded in the wrong file, so planning would restart a prerelease series:\n- {}\n\n{MOVE_GUIDANCE}",
			misplaced.join("\n- ")
		);
	}

	if !orphaned.is_empty() {
		if !problems.is_empty() {
			problems.push_str("\n\n");
		}

		let section = format!(
			"prerelease state belongs to no declared cohort and records no configured package or group; delete it, or declare the cohort again:\n- {}",
			orphaned.join("\n- ")
		);
		problems.push_str(&section);
	}

	if problems.is_empty() {
		return Ok(());
	}

	Err(MonochangeError::Diagnostic(problems))
}

/// Fail when cohort prerelease state remains although prerelease mode is off
/// for every package and group.
pub(super) fn reject_stale_cohort_state(root: &Path) -> MonochangeResult<()> {
	let Some(file) = cohort_state_files(root)?.into_iter().next() else {
		return Ok(());
	};

	Err(MonochangeError::Diagnostic(format!(
		"prerelease state exists at {} but prerelease mode is disabled; prepare the next stable release of cohort `{}` to graduate it, or enable prerelease mode for its members",
		root.join(&file.path).display(),
		file.cohort
	)))
}

/// Find the configured package behind a discovery record id such as
/// `cargo:crates/api/Cargo.toml`.
fn configured_package_id<'a>(
	configuration: &'a WorkspaceConfiguration,
	record_id: &str,
) -> Option<&'a str> {
	let (ecosystem, manifest) = record_id.split_once(':')?;
	let manifest = Path::new(manifest);
	// GitHub Actions packages are recorded under the Go ecosystem, so the
	// manifest name tells an action apart from a Go module in one directory.
	let is_action = manifest.file_stem().is_some_and(|stem| stem == "action");

	configuration
		.packages
		.iter()
		.find(|package| {
			Ecosystem::from(package.package_type).as_str() == ecosystem
				&& (package.package_type == PackageType::GitHubActions) == is_action
				&& relative_directory_is(&package.path, manifest.parent())
		})
		.map(|package| package.id.as_str())
}

fn read_state_owners(root: &Path, relative: &str) -> MonochangeResult<PrereleaseStateOwners> {
	let path = root.join(relative);
	let contents = fs::read_to_string(&path).map_err(|error| {
		MonochangeError::Io(format!("failed to read {}: {error}", path.display()))
	})?;
	let owners = serde_json::from_str::<PrereleaseStateOwners>(&contents).map_err(|error| {
		MonochangeError::Diagnostic(format!(
			"failed to parse {}: {error}; restore the file from git history, because planning cannot tell which prerelease series it records",
			path.display()
		))
	})?;

	if owners.schema_version != PRERELEASE_STATE_SCHEMA_VERSION {
		return Err(MonochangeError::Diagnostic(format!(
			"{} uses unsupported schema_version {}",
			path.display(),
			owners.schema_version
		)));
	}

	Ok(owners)
}

/// List `.monochange/prerelease-state/*.json` in a stable order.
fn cohort_state_files(root: &Path) -> MonochangeResult<Vec<PrereleaseStateFile>> {
	let directory = root.join(COHORT_PRERELEASE_STATE_DIR);
	let read_error = |error: std::io::Error| {
		MonochangeError::Io(format!("failed to read {}: {error}", directory.display()))
	};
	let entries = match fs::read_dir(&directory) {
		Ok(entries) => entries,
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
		Err(error) => return Err(read_error(error)),
	};
	let mut names = Vec::new();

	for entry in entries {
		let name = entry.map_err(read_error)?.file_name();
		let name = name.to_string_lossy().into_owned();

		if Path::new(&name)
			.extension()
			.is_some_and(|extension| extension == "json")
		{
			names.push(name);
		}
	}

	names.sort();

	Ok(names
		.into_iter()
		.map(|name| {
			PrereleaseStateFile {
				cohort: name.strip_suffix(".json").unwrap_or(&name).to_string(),
				path: format!("{COHORT_PRERELEASE_STATE_DIR}/{name}"),
			}
		})
		.collect())
}

fn state_path_for(cohort: &str) -> String {
	if cohort == DEFAULT_COHORT_ID {
		return PRERELEASE_STATE_PATH.to_string();
	}

	format!("{COHORT_PRERELEASE_STATE_DIR}/{cohort}.json")
}

#[cfg(test)]
#[path = "__tests__/prerelease_state_tests.rs"]
mod tests;
