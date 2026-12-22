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
use std::path::PathBuf;

use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageType;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::COHORT_PRERELEASE_STATE_DIR;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::PRERELEASE_STATE_PATH;
use monochange_core::cohort::PRERELEASE_STATE_SCHEMA_VERSION;
use serde::Deserialize;

use super::LoadedWorkspaceConfiguration;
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
	fn is_declared(&self, loaded: &LoadedWorkspaceConfiguration) -> bool {
		if self.cohort == DEFAULT_COHORT_ID {
			return self.path == PRERELEASE_STATE_PATH;
		}

		loaded.cohorts.iter().any(|cohort| cohort.id == self.cohort)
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
	let cohort_files = cohort_state_files(root)?;

	if cohort_files.is_empty() && !loaded.has_cohorts() {
		return Ok(());
	}

	let mut problems = StateProblems::default();

	for file in default_state_file(root).into_iter().chain(cohort_files) {
		collect_file_problems(root, loaded, selected, &file, &mut problems)?;
	}

	problems.into_result()
}

/// Problems found while attributing prerelease state files to cohorts.
#[derive(Debug, Default)]
struct StateProblems {
	/// Entries recorded in a file that belongs to another cohort.
	misplaced: Vec<String>,
	/// Files that belong to no declared cohort and protect no configured owner.
	orphaned: Vec<String>,
}

impl StateProblems {
	fn into_result(self) -> MonochangeResult<()> {
		let mut sections = Vec::new();

		if !self.misplaced.is_empty() {
			sections.push(format!(
				"prerelease state is recorded in the wrong file, so planning would restart a prerelease series:\n- {}\n\n{MOVE_GUIDANCE}",
				self.misplaced.join("\n- ")
			));
		}

		if !self.orphaned.is_empty() {
			sections.push(format!(
				"prerelease state belongs to no declared cohort and records no configured package or group; delete it, or declare the cohort again:\n- {}",
				self.orphaned.join("\n- ")
			));
		}

		if sections.is_empty() {
			return Ok(());
		}

		Err(MonochangeError::Diagnostic(sections.join("\n\n")))
	}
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

fn collect_file_problems(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	selected: Option<&CohortSelector>,
	file: &PrereleaseStateFile,
	problems: &mut StateProblems,
) -> MonochangeResult<()> {
	let owners = read_state_owners(root, &file.path)?;
	let declared = file.is_declared(loaded);
	let mut misplaced = false;

	for (label, owner_cohort) in recorded_owners(loaded, &owners) {
		if declared && owner_cohort == file.cohort {
			continue;
		}

		misplaced = true;
		let concerns_selected = selected.is_none_or(|selected| {
			selected.id() == owner_cohort || (declared && selected.id() == file.cohort)
		});

		if concerns_selected {
			problems.misplaced.push(format!(
				"`{}` records {label}, which belongs to cohort `{owner_cohort}`; move it to `{}`",
				file.path,
				state_path_for(owner_cohort)
			));
		}
	}

	if !declared && !misplaced && selected.is_none() {
		problems.orphaned.push(format!("`{}`", file.path));
	}

	Ok(())
}

/// Resolve every recorded owner that is still configured to its cohort.
///
/// Owners that are no longer configured are skipped: planning already drops
/// their entries, and they have no series left to protect.
fn recorded_owners<'a>(
	loaded: &'a LoadedWorkspaceConfiguration,
	owners: &PrereleaseStateOwners,
) -> BTreeMap<String, &'a str> {
	let configuration = &loaded.configuration;
	let packages = owners
		.packages
		.keys()
		.chain(owners.settled_changeset_targets.values().flatten())
		.filter_map(|record_id| configured_package_id(configuration, record_id))
		.map(|id| (format!("package `{id}`"), loaded.cohort_for_package(id)));
	let groups = owners
		.groups
		.keys()
		.filter(|id| configuration.group_by_id(id).is_some())
		.map(|id| (format!("group `{id}`"), loaded.cohort_for_owner(id)));

	packages.chain(groups).collect()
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

fn default_state_file(root: &Path) -> Option<PrereleaseStateFile> {
	root.join(PRERELEASE_STATE_PATH).exists().then(|| {
		PrereleaseStateFile {
			cohort: DEFAULT_COHORT_ID.to_string(),
			path: PRERELEASE_STATE_PATH.to_string(),
		}
	})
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
	let mut paths = entries
		.map(|entry| entry.map(|entry| PathBuf::from(entry.file_name())))
		.collect::<Result<Vec<_>, _>>()
		.map_err(read_error)?;
	paths.retain(|path| {
		path.extension()
			.is_some_and(|extension| extension == "json")
	});
	paths.sort();

	Ok(paths
		.into_iter()
		.map(|path| {
			PrereleaseStateFile {
				cohort: path.with_extension("").to_string_lossy().into_owned(),
				path: format!("{COHORT_PRERELEASE_STATE_DIR}/{}", path.display()),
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
