use std::collections::BTreeSet;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageType;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::local_cache_path;
use monochange_core::cohort::prerelease_state_path;
use monochange_core::git::git_command_output;
use monochange_core::git::git_error_detail;
use monochange_core::git::git_head_commit;
use monochange_core::root_relative;
use monochange_hosting::cohort::CohortFingerprint;
use serde::Deserialize;
use serde::Serialize;
use serde::ser::SerializeSeq;

use crate::PreparedFileDiff;
use crate::PreparedRelease;
use crate::PreparedReleaseExecution;
use crate::StepPhaseTiming;
use crate::resolve_config_path;

/// Version of the prepared-release artifact wire format.
///
/// `input_fingerprint` was added as an optional, additive field, so version 1
/// artifacts written by older binaries still deserialize. The implicit cache
/// rejects one that carries no fingerprint because it cannot prove its plan
/// still matches the workspace inputs; an explicitly supplied artifact keeps
/// loading.
const PREPARED_RELEASE_ARTIFACT_SCHEMA_VERSION: u32 = 1;
const PREPARED_RELEASE_CACHE_FILE_NAME: &str = "prepared-release-cache.json";
const CONFIGURATION_SNAPSHOT_ERROR: &str =
	"failed to serialize workspace configuration for prepared release caching";
const INPUT_FINGERPRINT_DOMAIN: &[u8] = b"monochange.preparedRelease.inputs.v1";
const CONFIG_FILE_NAME: &str = "monochange.toml";
const CHANGESET_DIR_NAME: &str = ".changeset";
const CHANGESET_EXTENSION: &str = "md";
const RELEASE_RECORDS_DIR_NAME: &str = ".monochange/releases";

const RELEASE_RECORD_FILE_NAME: &str = "release.json";
const FNV_OFFSET_BASIS: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct LoadedPreparedReleaseExecution {
	pub(crate) execution: PreparedReleaseExecution,
	pub(crate) originating_command: Option<String>,
	pub(crate) cut_base_commit: Option<String>,
	pub(crate) cohort: Option<String>,
	pub(crate) message: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
struct PreparedReleaseArtifact {
	schema_version: u32,
	/// Producer identity used when later commands validate the release record.
	#[serde(default)]
	originating_command: Option<String>,
	/// Resolved cut base commit (`M*`) when prepared under `strategy = "cut"`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	cut_base_commit: Option<String>,
	/// Named cohort that produced this artifact (`None` for the `default` cohort).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	cohort: Option<String>,
	configuration_snapshot: String,
	/// Content fingerprint over every input the plan was computed from.
	///
	/// Optional so artifacts written before input fingerprinting still
	/// deserialize: the implicit cache rejects one without a fingerprint because
	/// it cannot prove its plan still matches the workspace inputs, while an
	/// explicit `--prepared-release <PATH>` keeps loading.
	#[serde(default)]
	input_fingerprint: Option<String>,
	head_commit: String,
	worktree_status: Vec<String>,
	tracked_paths: Vec<PreparedReleaseTrackedPath>,
	prepared_release: PreparedRelease,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	handoff_changesets: Vec<PathBuf>,
	/// Raw JSON, so an artifact with a fingerprint of another version still
	/// loads. The release request then gets a marker without one.
	#[serde(default)]
	cohort_fingerprint: Option<serde_json::Value>,
	#[serde(default)]
	file_diffs: Vec<PersistedPreparedFileDiff>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct PreparedReleaseArtifactRef<'a> {
	schema_version: u32,
	originating_command: &'a str,
	#[serde(skip_serializing_if = "Option::is_none")]
	cut_base_commit: Option<&'a str>,
	#[serde(skip_serializing_if = "Option::is_none")]
	cohort: Option<&'a str>,
	configuration_snapshot: String,
	input_fingerprint: String,
	head_commit: String,
	worktree_status: Vec<String>,
	tracked_paths: Vec<PreparedReleaseTrackedPath>,
	prepared_release: &'a PreparedRelease,
	#[serde(skip_serializing_if = "<[PathBuf]>::is_empty")]
	handoff_changesets: &'a [PathBuf],
	#[serde(skip_serializing_if = "Option::is_none")]
	cohort_fingerprint: Option<&'a CohortFingerprint>,
	file_diffs: PreparedFileDiffsRef<'a>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
struct PreparedReleaseTrackedPath {
	path: PathBuf,
	state: PreparedReleaseTrackedPathState,
	hash: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PreparedReleaseTrackedPathState {
	File,
	Deleted,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
struct PersistedPreparedFileDiff {
	path: PathBuf,
	diff: String,
	display_diff: String,
}

struct PreparedFileDiffsRef<'a>(&'a [PreparedFileDiff]);

impl Serialize for PreparedFileDiffsRef<'_> {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;

		for file_diff in self.0 {
			sequence.serialize_element(&PreparedFileDiffRef {
				path: file_diff.path.as_path(),
				diff: file_diff.diff.as_str(),
				display_diff: file_diff.display_diff.as_str(),
			})?;
		}

		sequence.end()
	}
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct PreparedFileDiffRef<'a> {
	path: &'a Path,
	diff: &'a str,
	display_diff: &'a str,
}

pub(crate) fn prepared_release_cache_path(root: &Path, cohort: &CohortSelector) -> PathBuf {
	local_cache_path(root, PREPARED_RELEASE_CACHE_FILE_NAME, cohort)
}

/// Remove the cached prepared release of `cohort`, if there is one.
pub(crate) fn discard_prepared_release_cache(
	root: &Path,
	cohort: &CohortSelector,
) -> MonochangeResult<()> {
	let path = prepared_release_cache_path(root, cohort);

	match fs::remove_file(&path) {
		Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
			Err(MonochangeError::Io(format!(
				"failed to remove prepared release artifact {}: {error}",
				path.display()
			)))
		}
		_ => Ok(()),
	}
}

pub(crate) fn resolve_prepared_release_artifact_path_for_cohort(
	root: &Path,
	explicit_path: Option<&Path>,
	cohort: &CohortSelector,
) -> PathBuf {
	explicit_path.map_or_else(
		|| prepared_release_cache_path(root, cohort),
		|path| resolve_config_path(root, path),
	)
}

pub(crate) async fn load_prepared_release_execution_for_cohort(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	explicit_path: Option<&Path>,
	cohort: &CohortSelector,
	current_dry_run: bool,
	build_file_diffs: bool,
) -> MonochangeResult<Option<LoadedPreparedReleaseExecution>> {
	let artifact_path =
		resolve_prepared_release_artifact_path_for_cohort(root, explicit_path, cohort);

	if !artifact_path.exists() {
		return Ok(None);
	}

	// Load and validate the artifact
	let artifact = read_prepared_release_artifact(&artifact_path)?;
	validate_prepared_release_artifact(
		root,
		configuration,
		&artifact_path,
		&artifact,
		cohort,
		current_dry_run,
		build_file_diffs,
		explicit_path,
	)
	.await?;

	// Transform persisted diffs into runtime format
	let load_started_at = Instant::now();
	let file_diffs = artifact
		.file_diffs
		.into_iter()
		.map(|file_diff| {
			PreparedFileDiff {
				path: file_diff.path,
				diff: file_diff.diff,
				display_diff: file_diff.display_diff,
			}
		})
		.collect();

	let execution = PreparedReleaseExecution {
		prepared_release: artifact.prepared_release,
		handoff_changesets: artifact.handoff_changesets,
		cohort_fingerprint: artifact
			.cohort_fingerprint
			.and_then(|fingerprint| serde_json::from_value(fingerprint).ok()),
		file_diffs,
		phase_timings: vec![StepPhaseTiming {
			label: "load prepared release artifact".to_string(),
			duration: load_started_at.elapsed(),
		}],
		warnings: Vec::new(),
	};
	let message = format!(
		"reused prepared release artifact `{}`",
		root_relative(root, &artifact_path).display()
	);

	Ok(Some(LoadedPreparedReleaseExecution {
		execution,
		originating_command: artifact.originating_command,
		cut_base_commit: artifact.cut_base_commit,
		cohort: artifact.cohort,
		message,
	}))
}

pub(crate) async fn maybe_load_prepared_release_execution(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	explicit_path: Option<&Path>,
	current_dry_run: bool,
	build_file_diffs: bool,
) -> MonochangeResult<Option<LoadedPreparedReleaseExecution>> {
	maybe_load_prepared_release_execution_for_cohort(
		root,
		configuration,
		explicit_path,
		&CohortSelector::Default,
		current_dry_run,
		build_file_diffs,
	)
	.await
}

pub(crate) async fn maybe_load_prepared_release_execution_for_cohort(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	explicit_path: Option<&Path>,
	cohort: &CohortSelector,
	current_dry_run: bool,
	build_file_diffs: bool,
) -> MonochangeResult<Option<LoadedPreparedReleaseExecution>> {
	match load_prepared_release_execution_for_cohort(
		root,
		configuration,
		explicit_path,
		cohort,
		current_dry_run,
		build_file_diffs,
	)
	.await
	{
		Ok(Some(loaded)) => Ok(Some(loaded)),
		Ok(None) => Ok(None),

		Err(error) if is_cohort_mismatch_error(&error) => Err(error),

		Err(error) if explicit_path.is_none() => {
			tracing::debug!(%error, "ignoring stale prepared release artifact");
			Ok(None)
		}

		Err(error) => Err(error),
	}
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn save_prepared_release_execution_for_cohort(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	prepared_release: &PreparedRelease,
	handoff_changesets: &[PathBuf],
	cohort_fingerprint: Option<&CohortFingerprint>,
	file_diffs: &[PreparedFileDiff],
	explicit_path: Option<&Path>,
	cohort: &CohortSelector,
	originating_command: &str,
	cut_base_commit: Option<&str>,
) -> MonochangeResult<()> {
	let artifact_path =
		resolve_prepared_release_artifact_path_for_cohort(root, explicit_path, cohort);

	if let Some(parent) = artifact_path.parent() {
		fs::create_dir_all(parent).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to create prepared release artifact directory {}: {error}",
				parent.display()
			))
		})?;
	}

	let configuration_snapshot = configuration_snapshot(configuration)?;
	let package_specs: Vec<(PackageType, PathBuf)> = configuration
		.packages
		.iter()
		.map(|package| (package.package_type, package.path.clone()))
		.collect();
	let fp_root = root.to_path_buf();
	let fp_cohort = cohort.clone();
	let fp_handle = tokio::task::spawn_blocking(move || {
		prepared_release_input_fingerprint_for_specs(&fp_root, &package_specs, &fp_cohort)
	});

	let (ignore_res, head_res, status_res, tracked_res) = tokio::join!(
		ensure_monochange_artifact_ignored(root, &artifact_path),
		git_head_commit(root),
		git_status_snapshot(root, Some(&artifact_path)),
		tracked_path_snapshots(root, prepared_release),
	);
	ignore_res?;
	let head_commit = head_res?;
	let worktree_status = status_res?;
	let tracked_paths = tracked_res?;
	let input_fingerprint = fp_handle.await.map_err(|error| {
		MonochangeError::Io(format!("prepared release fingerprint task failed: {error}"))
	})??;

	let artifact = PreparedReleaseArtifactRef {
		schema_version: PREPARED_RELEASE_ARTIFACT_SCHEMA_VERSION,
		originating_command,
		cut_base_commit,
		cohort: cohort.as_named(),
		configuration_snapshot,
		input_fingerprint,
		head_commit,
		worktree_status,
		tracked_paths,
		prepared_release,
		handoff_changesets,
		cohort_fingerprint,
		file_diffs: PreparedFileDiffsRef(file_diffs),
	};
	let bytes = serde_json::to_vec(&artifact)
		.map_err(|error| prepared_release_artifact_write_error(&artifact_path, &error))?;
	fs::write(&artifact_path, bytes)
		.map_err(|error| prepared_release_artifact_io_error(&artifact_path, &error))
}

fn prepared_release_artifact_io_error(
	path: &Path,
	error: impl std::fmt::Display,
) -> MonochangeError {
	MonochangeError::Io(format!(
		"failed to write prepared release artifact {}: {error}",
		path.display()
	))
}

fn prepared_release_artifact_write_error(
	path: &Path,
	error: &serde_json::Error,
) -> MonochangeError {
	if error.is_io() {
		prepared_release_artifact_io_error(path, error)
	} else {
		MonochangeError::Config(format!(
			"failed to serialize prepared release artifact: {error}"
		))
	}
}

fn read_prepared_release_artifact(path: &Path) -> MonochangeResult<PreparedReleaseArtifact> {
	let contents = fs::read_to_string(path).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read prepared release artifact {}: {error}",
			path.display()
		))
	})?;
	serde_json::from_str(&contents).map_err(|error| {
		MonochangeError::Config(format!(
			"failed to parse prepared release artifact {}: {error}",
			path.display()
		))
	})
}

const COHORT_MISMATCH_PREFIX: &str = "prepared release artifact cohort mismatch:";

fn is_cohort_mismatch_error(error: &MonochangeError) -> bool {
	matches!(error, MonochangeError::Config(message) if message.starts_with(COHORT_MISMATCH_PREFIX))
}

#[allow(clippy::too_many_arguments)]
async fn validate_prepared_release_artifact(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	artifact_path: &Path,
	artifact: &PreparedReleaseArtifact,
	expected_cohort: &CohortSelector,
	current_dry_run: bool,
	build_file_diffs: bool,
	explicit_path: Option<&Path>,
) -> MonochangeResult<()> {
	if artifact.schema_version != PREPARED_RELEASE_ARTIFACT_SCHEMA_VERSION {
		return Err(stale_artifact_error(
			artifact_path,
			format!(
				"schema version {} does not match supported version {}",
				artifact.schema_version, PREPARED_RELEASE_ARTIFACT_SCHEMA_VERSION
			),
		));
	}

	if !expected_cohort.matches_record_cohort(artifact.cohort.as_deref()) {
		let actual = artifact
			.cohort
			.as_deref()
			.unwrap_or(monochange_core::cohort::DEFAULT_COHORT_ID);
		return Err(MonochangeError::Config(format!(
			"{COHORT_MISMATCH_PREFIX} `{}` belongs to cohort `{actual}`, which does not match requested cohort `{}`",
			artifact_path.display(),
			expected_cohort.id()
		)));
	}

	if !current_dry_run && artifact.prepared_release.dry_run {
		return Err(stale_artifact_error(
			artifact_path,
			"dry-run artifacts cannot drive non-dry-run follow-up commands",
		));
	}

	if build_file_diffs && artifact.file_diffs.is_empty() {
		return Err(stale_artifact_error(
			artifact_path,
			"diff previews were not captured in the saved prepared release",
		));
	}

	if configuration_snapshot(configuration)? != artifact.configuration_snapshot {
		return Err(stale_artifact_error(
			artifact_path,
			"workspace configuration changed",
		));
	}

	// Content-based invalidation: the plan depends on the bytes of the pending
	// changesets, the changeset set, the relevant manifests, and the workspace
	// configuration. Git status cannot see an edit to an untracked or already
	// dirty file, so hash the inputs directly.
	//
	// An explicit `--prepared-release <PATH>` is a deliberate user override, so
	// it bypasses this check and loads even when its fingerprint is missing (an
	// artifact written by an older binary) or no longer matches.
	let expected_fingerprint = if explicit_path.is_none() {
		let Some(saved) = artifact.input_fingerprint.as_deref() else {
			return Err(stale_artifact_error(
				artifact_path,
				"the saved prepared release predates input fingerprinting and cannot prove its plan is current",
			));
		};
		Some(saved)
	} else {
		None
	};

	let current_head = git_head_commit(root).await?;

	if current_head != artifact.head_commit {
		return Err(stale_artifact_error(
			artifact_path,
			format!(
				"HEAD changed from {} to {}",
				artifact.head_commit, current_head
			),
		));
	}

	if let Some(saved) = expected_fingerprint {
		// Implicit cache lookups discard the error detail on any staleness, so
		// run the cheap existence check before spawning git/hashing tasks, then
		// overlap git status, tracked-path hashing, and input fingerprinting so
		// warm cache hits on large workspaces do not serialize I/O.
		if !tracked_paths_existence_matches(root, &artifact.tracked_paths) {
			return Err(stale_artifact_error(
				artifact_path,
				"workspace content drifted from the saved prepared release",
			));
		}

		let package_specs: Vec<(PackageType, PathBuf)> = configuration
			.packages
			.iter()
			.map(|package| (package.package_type, package.path.clone()))
			.collect();
		let fp_root = root.to_path_buf();
		let fp_cohort = expected_cohort.clone();
		let fp_handle = tokio::task::spawn_blocking(move || {
			prepared_release_input_fingerprint_for_specs(&fp_root, &package_specs, &fp_cohort)
		});
		let (status_res, tracked_res, fp_res) = tokio::join!(
			git_status_snapshot(root, Some(artifact_path)),
			tracked_path_snapshots(root, &artifact.prepared_release),
			fp_handle,
		);

		let current_tracked_paths = tracked_res?;
		if current_tracked_paths != artifact.tracked_paths {
			return Err(stale_artifact_error(
				artifact_path,
				"workspace content drifted from the saved prepared release",
			));
		}

		let current = fp_res.map_err(|error| {
			MonochangeError::Io(format!("prepared release fingerprint task failed: {error}"))
		})??;
		if saved != current {
			return Err(stale_artifact_error(
				artifact_path,
				"workspace inputs changed since the saved prepared release",
			));
		}

		let current_status = status_res?;
		if current_status != artifact.worktree_status {
			return Err(stale_artifact_error(
				artifact_path,
				"workspace status no longer matches the saved prepared release",
			));
		}

		return Ok(());
	}

	let (status_res, tracked_res) = tokio::join!(
		git_status_snapshot(root, Some(artifact_path)),
		tracked_path_snapshots(root, &artifact.prepared_release),
	);

	let current_status = status_res?;

	if current_status != artifact.worktree_status {
		return Err(stale_artifact_error(
			artifact_path,
			"workspace status no longer matches the saved prepared release",
		));
	}

	let current_tracked_paths = tracked_res?;

	if current_tracked_paths != artifact.tracked_paths {
		return Err(stale_artifact_error(
			artifact_path,
			"workspace content drifted from the saved prepared release",
		));
	}

	Ok(())
}

fn tracked_paths_existence_matches(root: &Path, expected: &[PreparedReleaseTrackedPath]) -> bool {
	expected.iter().all(|entry| {
		let exists = resolve_config_path(root, &entry.path).exists();
		match entry.state {
			PreparedReleaseTrackedPathState::File => exists,
			PreparedReleaseTrackedPathState::Deleted => !exists,
		}
	})
}

fn stale_artifact_error(path: &Path, detail: impl AsRef<str>) -> MonochangeError {
	MonochangeError::Config(format!(
		"prepared release artifact `{}` is stale: {}",
		path.display(),
		detail.as_ref()
	))
}

fn fast_root_relative(root: &Path, path: &Path) -> PathBuf {
	if let Ok(stripped) = path.strip_prefix(root) {
		return if stripped.as_os_str().is_empty() {
			PathBuf::from(".")
		} else {
			stripped.to_path_buf()
		};
	}

	root_relative(root, path)
}

/// Fingerprint every workspace input the release plan is computed from.
///
/// The plan reads the pending changeset bytes, the changeset set, package
/// manifests (including workspace-level manifests that supply inherited
/// versions), the workspace configuration, prerelease state, release records,
/// and the detected change frame. Git status is not a substitute: an untracked
/// or already-dirty file keeps the same status line when its bytes change, so a
/// severity or body edit would otherwise be served from a stale plan.
///
/// # Why the change frame is part of the fingerprint
///
/// Semantic `SemVer` evidence is computed from the change frame, which differs by
/// branch: a feature branch compares against the default branch while the
/// default branch itself analyzes the working directory. After a fast-forward
/// merge the commits, changesets, and HEAD are identical on both branches, so
/// without the frame in the fingerprint the default branch would silently reuse
/// the feature branch's evidence-raised plan.
///
/// Paths are workspace-relative so the fingerprint does not depend on where the
/// checkout lives, and each record is length-delimited so adjacent files cannot
/// collide.
fn prepared_release_input_fingerprint_for_specs(
	root: &Path,
	package_specs: &[(PackageType, PathBuf)],
	cohort: &CohortSelector,
) -> MonochangeResult<String> {
	use rayon::prelude::*;

	let mut inputs = BTreeSet::new();
	insert_existing_file(&mut inputs, root.join(CONFIG_FILE_NAME));
	insert_existing_file(&mut inputs, monochange_config::overrides_config_path(root));
	insert_existing_file(&mut inputs, prerelease_state_path(root, cohort));
	insert_changeset_inputs(&mut inputs, root);

	let mut visited_dirs: HashSet<(&'static str, PathBuf)> = HashSet::new();
	for (package_type, package_path) in package_specs {
		insert_package_manifest_inputs(
			&mut inputs,
			&mut visited_dirs,
			root,
			*package_type,
			package_path,
		);
	}

	insert_release_record_inputs(&mut inputs, root);

	let frame = monochange_analysis::ChangeFrame::detect(root)
		.map_or_else(|_| "unknown".to_string(), |frame| frame.revision_range());
	let sorted_inputs: Vec<PathBuf> = inputs.into_iter().collect();
	let hashed_inputs: Vec<(String, usize, u64)> = sorted_inputs
		.par_iter()
		.map(|path| {
			let relative = fast_root_relative(root, path)
				.to_string_lossy()
				.replace('\\', "/");
			let contents = fs::read(path).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to read prepared release input {}: {error}",
					path.display()
				))
			})?;
			let file_hash = content_hash(&contents);
			Ok((relative, contents.len(), file_hash))
		})
		.collect::<MonochangeResult<Vec<_>>>()?;

	let mut hash = FNV_OFFSET_BASIS;
	hash = update_input_fingerprint_hash(hash, INPUT_FINGERPRINT_DOMAIN);
	hash = update_input_fingerprint_hash(hash, b"\0");

	if let Some(cohort_id) = cohort.as_named() {
		hash = update_input_fingerprint_hash(hash, b"cohort");
		hash = update_input_fingerprint_hash(hash, b"\0");
		hash = update_input_fingerprint_hash(hash, cohort_id.as_bytes());
		hash = update_input_fingerprint_hash(hash, b"\0");
	}

	hash = update_input_fingerprint_hash(hash, b"change-frame");
	hash = update_input_fingerprint_hash(hash, b"\0");
	hash = update_input_fingerprint_hash(hash, frame.as_bytes());
	hash = update_input_fingerprint_hash(hash, b"\0");

	for (relative, len, file_hash) in &hashed_inputs {
		hash = update_input_fingerprint_hash(hash, relative.as_bytes());
		hash = update_input_fingerprint_hash(hash, b"\0");
		hash = update_input_fingerprint_hash(hash, &len.to_le_bytes());
		hash = update_input_fingerprint_hash(hash, b"\0");
		hash = update_input_fingerprint_hash(hash, &file_hash.to_le_bytes());
		hash = update_input_fingerprint_hash(hash, b"\0");
	}

	Ok(format!("fnv1a64:{hash:016x}"))
}

fn insert_changeset_inputs(inputs: &mut BTreeSet<PathBuf>, root: &Path) {
	let changeset_dir = root.join(CHANGESET_DIR_NAME);
	let Ok(entries) = fs::read_dir(&changeset_dir) else {
		// A workspace without a changeset directory plans nothing to release, so
		// there are no changeset inputs to fingerprint.
		return;
	};

	for entry in entries.flatten() {
		let path = entry.path();

		if path.extension().and_then(|value| value.to_str()) == Some(CHANGESET_EXTENSION) {
			inputs.insert(path);
		}
	}
}

fn insert_package_manifest_inputs(
	inputs: &mut BTreeSet<PathBuf>,
	visited_dirs: &mut HashSet<(&'static str, PathBuf)>,
	root: &Path,
	package_type: PackageType,
	package_path: &Path,
) {
	let package_root = root.join(package_path);
	let manifest_names = package_manifest_names(package_type);

	// Package manifests and every ancestor manifest up to the repository root:
	// workspace manifests carry inherited versions and dependency constraints
	// that release planning reads through the package record.
	let mut directory = Some(package_root.as_path());

	while let Some(current) = directory {
		if !current.starts_with(root) {
			break;
		}

		if !visited_dirs.insert((package_type.as_str(), current.to_path_buf())) {
			break;
		}

		for manifest_name in &manifest_names {
			insert_existing_file(inputs, current.join(manifest_name));
		}

		if current == root {
			break;
		}

		directory = current.parent();
	}
}

fn insert_release_record_inputs(inputs: &mut BTreeSet<PathBuf>, root: &Path) {
	let releases_dir = root.join(RELEASE_RECORDS_DIR_NAME);
	let Ok(entries) = fs::read_dir(&releases_dir) else {
		return;
	};

	for entry in entries.flatten() {
		insert_existing_file(inputs, entry.path().join(RELEASE_RECORD_FILE_NAME));
	}
}

fn insert_existing_file(inputs: &mut BTreeSet<PathBuf>, path: PathBuf) {
	if path.is_file() {
		inputs.insert(path);
	}
}

/// Manifest file names whose bytes feed release planning for `package_type`.
///
/// Deno and GitHub Actions accept more than one manifest name, so they cannot
/// be derived from [`PackageType::manifest_file_name`] alone. Every other
/// ecosystem delegates to that method, which keeps the two lists from drifting.
fn package_manifest_names(package_type: PackageType) -> Vec<&'static str> {
	match package_type {
		PackageType::Deno => vec!["deno.json", "deno.jsonc"],
		PackageType::GitHubActions => vec!["action.yml", "action.yaml"],
		_ => package_type.manifest_file_name().into_iter().collect(),
	}
}

/// Hash `bytes` with 64-bit FNV-1a, which is stable across platforms and
/// toolchains.
pub(crate) fn content_hash(bytes: &[u8]) -> u64 {
	update_input_fingerprint_hash(FNV_OFFSET_BASIS, bytes)
}

fn update_input_fingerprint_hash(mut hash: u64, bytes: &[u8]) -> u64 {
	for byte in bytes {
		hash ^= u64::from(*byte);
		hash = hash.wrapping_mul(FNV_PRIME);
	}

	hash
}

fn configuration_snapshot(configuration: &WorkspaceConfiguration) -> MonochangeResult<String> {
	serde_json::to_string(configuration).map_err(|error| configuration_snapshot_error(&error))
}

fn configuration_snapshot_error(error: &serde_json::Error) -> MonochangeError {
	MonochangeError::Config(format!("{CONFIGURATION_SNAPSHOT_ERROR}: {error}"))
}

async fn git_status_snapshot(
	root: &Path,
	excluded_path: Option<&Path>,
) -> MonochangeResult<Vec<String>> {
	let output = git_command_output(
		root,
		&["status", "--short", "--untracked-files=all", "--porcelain"],
	)
	.await
	.map_err(|error| MonochangeError::Io(format!("failed to read git status: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to read git status: {}",
			git_error_detail(&output)
		)));
	}

	let excluded = excluded_path.map(|path| fast_root_relative(root, path));
	let stdout = String::from_utf8_lossy(&output.stdout);
	let mut lines = stdout
		.lines()
		.filter(|line| {
			let Some(excluded) = &excluded else {
				return true;
			};
			status_line_path(line).is_none_or(|path| Path::new(path) != excluded.as_path())
		})
		.map(str::to_string)
		.collect::<Vec<_>>();
	lines.sort();
	Ok(lines)
}

#[allow(clippy::unused_async)]
fn status_line_path(line: &str) -> Option<&str> {
	if line.len() < 4 {
		return None;
	}

	Some(line[3..].trim())
}

#[allow(clippy::unused_async)]
async fn tracked_path_snapshots(
	root: &Path,
	prepared_release: &PreparedRelease,
) -> MonochangeResult<Vec<PreparedReleaseTrackedPath>> {
	let mut tracked_paths = Vec::with_capacity(
		prepared_release.changed_files.len() + prepared_release.deleted_changesets.len(),
	);
	tracked_paths.extend(prepared_release.changed_files.iter());
	tracked_paths.extend(prepared_release.deleted_changesets.iter());
	tracked_paths.sort();
	tracked_paths.dedup();

	let mut snapshots = Vec::with_capacity(tracked_paths.len());
	let mut file_paths = Vec::with_capacity(tracked_paths.len());
	let mut file_snapshot_indices = Vec::with_capacity(tracked_paths.len());

	for path in tracked_paths {
		let absolute_path = resolve_config_path(root, path);

		if absolute_path.exists() {
			let relative_path = fast_root_relative(root, &absolute_path);
			let relative = relative_path.to_string_lossy().into_owned();
			file_paths.push(relative);
			file_snapshot_indices.push(snapshots.len());
			snapshots.push(PreparedReleaseTrackedPath {
				path: path.clone(),
				state: PreparedReleaseTrackedPathState::File,
				hash: None,
			});
		} else {
			snapshots.push(PreparedReleaseTrackedPath {
				path: path.clone(),
				state: PreparedReleaseTrackedPathState::Deleted,
				hash: None,
			});
		}
	}

	let hashes = hash_files_at_paths(root, &file_paths).await?;

	for (snapshot_index, hash) in file_snapshot_indices.into_iter().zip(hashes) {
		if let Some(snapshot) = snapshots.get_mut(snapshot_index) {
			snapshot.hash = Some(hash);
		}
	}

	Ok(snapshots)
}

async fn hash_files_at_paths(root: &Path, paths: &[String]) -> MonochangeResult<Vec<String>> {
	if paths.is_empty() {
		return Ok(Vec::new());
	}

	if can_hash_git_blobs_directly(root) {
		let root = root.to_path_buf();
		let paths = paths.to_vec();
		return tokio::task::spawn_blocking(move || hash_files_git_blob_parallel(&root, &paths))
			.await
			.map_err(|error| MonochangeError::Io(format!("failed to hash files: {error}")))?;
	}

	let mut args = Vec::with_capacity(paths.len() + 2);
	args.push("hash-object");
	args.push("--");
	args.extend(paths.iter().map(String::as_str));

	let output = git_command_output(root, &args)
		.await
		.map_err(|error| MonochangeError::Io(format!("failed to hash files: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to hash files: {}",
			git_error_detail(&output)
		)));
	}

	parse_hash_object_output(&output.stdout, paths.len())
}

fn can_hash_git_blobs_directly(root: &Path) -> bool {
	if root.join(".gitattributes").exists() {
		return false;
	}
	let git_info_attrs = root.join(".git/info/attributes");
	if git_info_attrs.is_file()
		&& fs::read_to_string(&git_info_attrs).is_ok_and(|content| {
			content.lines().any(|line| {
				let trimmed = line.trim();
				!trimmed.is_empty() && !trimmed.starts_with('#')
			})
		}) {
		return false;
	}
	true
}

fn hash_files_git_blob_parallel(root: &Path, paths: &[String]) -> MonochangeResult<Vec<String>> {
	use rayon::prelude::*;

	paths
		.par_iter()
		.map(|relative| {
			let full_path = root.join(relative);
			let bytes = fs::read(&full_path).map_err(|error| {
				MonochangeError::Io(format!("failed to hash files ({relative}): {error}"))
			})?;
			Ok(git_blob_sha1_hex(&bytes))
		})
		.collect()
}

fn git_blob_sha1_hex(bytes: &[u8]) -> String {
	use std::fmt::Write as _;

	let mut ctx = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
	let header = format!("blob {}\0", bytes.len());
	ctx.update(header.as_bytes());
	ctx.update(bytes);
	let digest = ctx.finish();
	let mut hex = String::with_capacity(40);
	for byte in digest.as_ref() {
		let _ = write!(hex, "{byte:02x}");
	}
	hex
}

fn parse_hash_object_output(stdout: &[u8], expected_count: usize) -> MonochangeResult<Vec<String>> {
	let hashes = String::from_utf8_lossy(stdout)
		.lines()
		.map(str::trim)
		.filter(|hash| !hash.is_empty())
		.map(str::to_string)
		.collect::<Vec<_>>();

	if hashes.len() != expected_count {
		return Err(MonochangeError::Config(format!(
			"failed to hash files: expected {expected_count} hashes, got {}",
			hashes.len()
		)));
	}

	Ok(hashes)
}

pub(crate) async fn ensure_monochange_artifact_ignored(
	root: &Path,
	artifact_path: &Path,
) -> MonochangeResult<()> {
	let monochange_dir = root.join(".monochange");

	if !artifact_path.starts_with(&monochange_dir) {
		return Ok(());
	}

	let git_dir = root.join(".git");
	let exclude_path = if git_dir.is_dir() {
		git_dir.join("info/exclude")
	} else {
		let output = git_command_output(root, &["rev-parse", "--git-path", "info/exclude"])
			.await
			.map_err(|error| {
				MonochangeError::Io(format!("failed to resolve git exclude path: {error}"))
			})?;

		if !output.status.success() {
			// Non-git workspaces can still use the artifact; the ignore rule is only
			// needed to keep git status clean when a repository exists.
			return Ok(());
		}

		let raw_path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
		if raw_path.is_absolute() {
			raw_path
		} else {
			root.join(raw_path)
		}
	};

	if let Some(parent) = exclude_path.parent() {
		fs::create_dir_all(parent).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to create git exclude directory {}: {error}",
				parent.display()
			))
		})?;
	}

	let existing = fs::read_to_string(&exclude_path).unwrap_or_default();

	if existing
		.lines()
		.any(|line| line.trim() == ".monochange/local/")
	{
		return Ok(());
	}

	let mut updated = existing;

	if !updated.is_empty() && !updated.ends_with('\n') {
		updated.push('\n');
	}

	updated.push_str(".monochange/local/\n");
	fs::write(&exclude_path, updated).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to update git exclude file {}: {error}",
			exclude_path.display()
		))
	})
}

#[cfg(test)]
#[path = "__tests__/prepared_release_cache_tests.rs"]
mod tests;
