//! Release cohorts whose release request is out of date after a change
//! (`monochange cohorts affected`).
//!
//! A rolling release request only needs a new run when its pending changesets
//! change, when a file its release writes changes, when planning would read
//! something else from another cohort's manifest, or when it would list other
//! unreleased upstream cohorts. The files come from the same dry-run planner
//! that prepares the release, and the upstream cohorts from `cohort_fence`. A
//! change that cannot be traced to a cohort selects every cohort it could
//! concern: an extra run costs time, while a missed one leaves a stale release
//! request open.
//!
//! Nothing here writes files, refreshes git's index, or uses the network.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Output;

use glob::Pattern;
use monochange_config::LoadedChangesetFile;
use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::OVERRIDES_CONFIG_PATH;
use monochange_config::build_changeset_load_context_with_cohorts;
use monochange_config::load_changeset_contents_with_context;
use monochange_core::DiscoveryReport;
use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::prerelease_state_relative_path;
use monochange_core::git::git_command;
use monochange_core::git::git_stderr_trimmed;
use monochange_core::git::git_stdout_trimmed;
use monochange_core::root_relative;
use serde::Serialize;
use serde_json::Value;

use crate::OutputFormat;
use crate::PreparedReleaseExecution;
use crate::changeset_policy::configuration_package_records;
use crate::cohort::CohortListEntry;
use crate::cohort::WaitingHandoff;
use crate::cohort::changeset_cohorts;
use crate::cohort::cohort_list_report;
use crate::cohort::load_pending_changesets;
use crate::cohort::waiting_handoffs;
use crate::cohort_fence::owner_id;
use crate::cohort_fence::releasing_owners;
use crate::cohort_fence::required_owners;
use crate::git_support::git_checked_out_branch;
use crate::git_support::git_is_ancestor;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;
use crate::workspace_ops::collect_unsynced_published_releases_for_plan;
use crate::workspace_ops::discover_release_workspace;
use crate::workspace_ops::package_config_id;
use crate::workspace_ops::preview_cohort_release_read_only;

const CARGO_MANIFEST: &str = "Cargo.toml";
pub(crate) const CONFIG_PATH: &str = "monochange.toml";
const CHANGESET_DIR: &str = ".changeset";
pub(crate) const RELEASE_RECORD_DIR: &str = ".monochange/releases/";

/// Structured output of `monochange cohorts affected`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct AffectedCohortsReport {
	/// The revision the workspace was compared with.
	pub(crate) since: SinceRevision,
	/// Ids of the affected cohorts, ready to use as a CI job matrix.
	pub(crate) affected: Vec<String>,
	/// Every cohort, in the order of `monochange cohorts list`.
	pub(crate) cohorts: Vec<AffectedCohortEntry>,
	/// Handoffs that wait for the sync, as in `monochange cohorts list`.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub(crate) waiting_handoffs: Vec<WaitingHandoff>,
}

/// The `--since` value and the commit it resolved to.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct SinceRevision {
	#[serde(rename = "ref")]
	pub(crate) reference: String,
	pub(crate) commit: String,
}

/// One cohort and why its release request is out of date.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct AffectedCohortEntry {
	#[serde(flatten)]
	pub(crate) cohort: CohortListEntry,
	pub(crate) affected: bool,
	/// Empty when the cohort is not affected.
	pub(crate) reasons: Vec<AffectedReason>,
}

/// Why a cohort is affected.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct AffectedReason {
	pub(crate) kind: AffectedReasonKind,
	/// Changed paths behind this reason, relative to the workspace root.
	pub(crate) paths: Vec<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub(crate) message: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AffectedReasonKind {
	/// The monochange configuration changed.
	Configuration,
	/// `--since` is not an ancestor of the checked-out commit.
	History,
	/// A changeset of the cohort was added, edited, removed, or retargeted.
	Changesets,
	/// The cohort's prerelease state or release records changed.
	ReleaseState,
	/// A file the cohort's release writes changed.
	ReleaseFiles,
	/// The unreleased changes of the upstream cohorts that the release request
	/// lists changed.
	UpstreamChangesets,
	/// Another cohort's manifest changed in a way this release reads.
	Dependencies,
	/// The cohort's release could not be planned.
	Planning,
}

impl AffectedReasonKind {
	fn label(self) -> &'static str {
		match self {
			Self::Configuration => "configuration",
			Self::History => "history",
			Self::Changesets => "changesets",
			Self::ReleaseState => "release state",
			Self::ReleaseFiles => "release files",
			Self::UpstreamChangesets => "upstream changesets",
			Self::Dependencies => "dependencies",
			Self::Planning => "planning",
		}
	}
}

impl AffectedReason {
	/// Build a reason from the paths behind it, or `None` without any.
	fn from_paths<'a>(
		kind: AffectedReasonKind,
		paths: impl IntoIterator<Item = &'a String>,
	) -> Option<Self> {
		let paths = paths.into_iter().cloned().collect::<Vec<_>>();

		(!paths.is_empty()).then_some(Self {
			kind,
			paths,
			message: None,
		})
	}
}

/// Paths that differ between a commit and the working tree.
#[derive(Debug, Default)]
struct WorkspaceChanges {
	/// Blob id each path had at the commit, or `None` when it did not exist.
	previous_blobs: BTreeMap<String, Option<String>>,
}

/// Contents a changed path had at the compared commit.
#[derive(Debug, Eq, PartialEq)]
enum PreviousContents {
	Absent,
	Text(String),
	/// Not text, or not available in a partial clone.
	Unreadable,
}

impl WorkspaceChanges {
	/// Compare `commit` with the working tree, including untracked files.
	async fn since(root: &Path, commit: &str) -> MonochangeResult<Self> {
		let committed = read_only_git_stdout(
			root,
			&[
				"diff-tree",
				"-r",
				"-z",
				"--raw",
				"--no-renames",
				"--no-abbrev",
				"--relative",
				commit,
				"HEAD",
			],
			"failed to compare the workspace with an earlier commit",
		)
		.await?;
		let prefix = read_only_git_stdout(
			root,
			&["rev-parse", "--show-prefix"],
			"failed to locate the workspace in its git repository",
		)
		.await?;
		let uncommitted = read_only_git_stdout(
			root,
			&[
				"status",
				"--porcelain=v2",
				"-z",
				"--untracked-files=all",
				"--no-renames",
				"--ignore-submodules=dirty",
				"--",
				".",
			],
			"failed to list uncommitted workspace changes",
		)
		.await?;
		let mut previous_blobs = parse_raw_diff(&committed);

		// A path without a committed change has the same blob at both commits.
		for (path, blob) in parse_status(&uncommitted) {
			let Some(path) = path.strip_prefix(prefix.trim_end()) else {
				continue;
			};
			previous_blobs.entry(path.to_string()).or_insert(blob);
		}

		Ok(Self { previous_blobs })
	}

	fn paths(&self) -> impl Iterator<Item = &String> {
		self.previous_blobs.keys()
	}

	fn contains(&self, path: &str) -> bool {
		self.previous_blobs.contains_key(path)
	}

	/// Read what `path` contained at the compared commit.
	async fn previous_contents(&self, root: &Path, path: &str) -> PreviousContents {
		let Some(Some(blob)) = self.previous_blobs.get(path) else {
			return PreviousContents::Absent;
		};

		read_only_git(root, &["cat-file", "blob", blob])
			.await
			.ok()
			.filter(|output| output.status.success())
			.and_then(|output| String::from_utf8(output.stdout).ok())
			.map_or(PreviousContents::Unreadable, PreviousContents::Text)
	}
}

/// Parse `:<mode> <mode> <blob> <blob> <status>` and path pairs.
fn parse_raw_diff(output: &str) -> BTreeMap<String, Option<String>> {
	let mut fields = output.split_terminator('\0');
	let mut changes = BTreeMap::new();

	while let (Some(header), Some(path)) = (fields.next(), fields.next()) {
		let blob = header.split(' ').nth(2).and_then(existing_blob);
		changes.insert(path.to_string(), blob);
	}

	changes
}

/// Parse `git status --porcelain=v2 -z` entries into paths and their `HEAD`
/// blobs.
fn parse_status(output: &str) -> Vec<(&str, Option<String>)> {
	output
		.split_terminator('\0')
		.filter_map(|entry| {
			// Number of fields before the path, and the field with the blob the
			// checked-out commit holds. Unmerged entries list three stages.
			let (path_index, blob_index) = match entry.split_once(' ')?.0 {
				"1" => (8, Some(6)),
				"u" => (10, Some(8)),
				"?" => (1, None),
				_ => return None,
			};
			let fields = entry.splitn(path_index + 1, ' ').collect::<Vec<_>>();
			let blob = blob_index
				.and_then(|index: usize| fields.get(index))
				.and_then(|blob| existing_blob(blob));

			Some((*fields.get(path_index)?, blob))
		})
		.collect()
}

/// Git writes an all-zero blob id for a side that does not exist.
fn existing_blob(blob: &str) -> Option<String> {
	(!is_zero_object_id(blob)).then(|| blob.to_string())
}

fn is_zero_object_id(value: &str) -> bool {
	matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte == b'0')
}

/// Run git without locks, background helpers, or downloads.
///
/// `GIT_OPTIONAL_LOCKS=0` keeps `git status` from saving a refreshed index,
/// and `GIT_NO_LAZY_FETCH=1` keeps a partial clone from fetching blobs.
async fn read_only_git(root: &Path, args: &[&str]) -> MonochangeResult<Output> {
	let mut command = git_command(root);
	command
		.env("GIT_OPTIONAL_LOCKS", "0")
		.env("GIT_NO_LAZY_FETCH", "1")
		.args(["-c", "core.fsmonitor=false"])
		.args(args);

	tokio::process::Command::from(command)
		.output()
		.await
		.map_err(|error| MonochangeError::Io(format!("failed to run git: {error}")))
}

async fn read_only_git_stdout(
	root: &Path,
	args: &[&str],
	error_message: &str,
) -> MonochangeResult<String> {
	let output = read_only_git(root, args).await?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"{error_message}: {}",
			git_stderr_trimmed(&output)
		)));
	}

	Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Resolve `--since` to a commit.
async fn resolve_since(root: &Path, reference: &str) -> MonochangeResult<SinceRevision> {
	let reference = reference.trim();

	// Git would read a leading dash as one of its own options.
	if reference.is_empty() || reference.starts_with('-') {
		return Err(MonochangeError::Config(format!(
			"invalid `--since` value `{reference}`; pass a commit, branch, or tag, such as `--since origin/main`"
		)));
	}

	if is_zero_object_id(reference) {
		return Err(MonochangeError::Config(
			"`--since` is an all-zero commit, which CI providers send when a branch has no previous commit; use `monochange cohorts list --format json` to select every cohort instead"
				.to_string(),
		));
	}

	let revision = format!("{reference}^{{commit}}");
	let output = read_only_git(root, &["rev-parse", "--verify", "--quiet", &revision]).await?;
	let commit = git_stdout_trimmed(&output);

	// `^main` also parses, but names an exclusion instead of a commit.
	let is_commit = !commit.is_empty() && commit.bytes().all(|byte| byte.is_ascii_hexdigit());

	if !output.status.success() || !is_commit {
		let detail = git_stderr_trimmed(&output);
		let detail = if detail.is_empty() {
			String::new()
		} else {
			format!(" ({detail})")
		};

		return Err(MonochangeError::Config(format!(
			"could not resolve `--since` ref `{reference}` to a commit{detail}; fetch it first, for example with `fetch-depth: 0` in `actions/checkout`, or pass a commit, branch, or tag that exists in this clone"
		)));
	}

	Ok(SinceRevision {
		reference: reference.to_string(),
		commit,
	})
}

/// Find the cohorts whose release request is out of date.
///
/// # Errors
///
/// Returns an error if `reference` is not a commit, git cannot compare it with
/// the workspace, or a pending changeset is invalid.
pub(crate) async fn build_affected_cohorts_report(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	reference: &str,
) -> MonochangeResult<AffectedCohortsReport> {
	let since = resolve_since(root, reference).await?;
	let pending = load_pending_changesets(root, loaded).await?;
	let list = cohort_list_report(root, loaded, &pending);
	let changes = WorkspaceChanges::since(root, &since.commit).await?;
	let changesets = ChangedChangesets::load(root, loaded, &changes, &pending).await;
	let mut shared_reasons = Vec::new();

	shared_reasons.extend(AffectedReason::from_paths(
		AffectedReasonKind::Configuration,
		changes
			.paths()
			.filter(|path| matches!(path.as_str(), CONFIG_PATH | OVERRIDES_CONFIG_PATH)),
	));

	if !git_is_ancestor(root, &since.commit, "HEAD").await? {
		shared_reasons.push(AffectedReason {
			kind: AffectedReasonKind::History,
			paths: Vec::new(),
			message: Some(format!(
				"`{}` is not an ancestor of the checked-out commit",
				since.reference
			)),
		});
	}

	shared_reasons.extend(
		AffectedReason::from_paths(AffectedReasonKind::Changesets, &changesets.unattributed).map(
			|reason| {
				AffectedReason {
					message: Some(
						"the previous version could not be read, so its cohort is unknown"
							.to_string(),
					),
					..reason
				}
			},
		),
	);

	let mut cohorts = Vec::with_capacity(list.cohorts.len());

	for cohort in list.cohorts {
		let reasons = if shared_reasons.is_empty() {
			Box::pin(cohort_reasons(
				root,
				loaded,
				&cohort.id,
				&changes,
				&changesets,
			))
			.await?
		} else {
			shared_reasons.clone()
		};

		cohorts.push(AffectedCohortEntry {
			cohort,
			affected: !reasons.is_empty(),
			reasons,
		});
	}

	let unsynced = collect_unsynced_published_releases_for_plan(root, loaded).await?;

	Ok(AffectedCohortsReport {
		since,
		affected: cohorts
			.iter()
			.filter(|entry| entry.affected)
			.map(|entry| entry.cohort.id.clone())
			.collect(),
		cohorts,
		waiting_handoffs: waiting_handoffs(root, loaded, &unsynced).await?,
	})
}

/// Changed changesets, grouped by the cohorts they belong or belonged to.
#[derive(Debug, Default)]
struct ChangedChangesets {
	by_cohort: BTreeMap<String, BTreeSet<String>>,
	/// Changesets whose previous cohort is unknown.
	unattributed: BTreeSet<String>,
	/// Every changeset path at the compared commit with a package or group that
	/// it released.
	previous_owners: Vec<(String, String)>,
	/// Like `previous_owners`, for the working tree.
	current_owners: Vec<(String, String)>,
}

impl ChangedChangesets {
	async fn load(
		root: &Path,
		loaded: &LoadedWorkspaceConfiguration,
		changes: &WorkspaceChanges,
		pending: &[LoadedChangesetFile],
	) -> Self {
		let mut changesets = Self::default();

		for changeset in pending {
			let path = path_key(root, &changeset.path);
			let is_changed = changes.contains(&path);

			for owner in releasing_owners(loaded, changeset) {
				if !is_changed {
					changesets
						.previous_owners
						.push((path.clone(), owner.clone()));
				}

				changesets.current_owners.push((path.clone(), owner));
			}

			if is_changed {
				changesets.insert(loaded, changeset, &path);
			}
		}

		for path in changes.paths().filter(|path| is_changeset_path(path)) {
			let previous = match changes.previous_contents(root, path).await {
				PreviousContents::Absent => continue,
				PreviousContents::Text(contents) => {
					previous_changeset(root, loaded, path, &contents)
				}
				PreviousContents::Unreadable => None,
			};

			let Some(previous) = previous else {
				changesets.unattributed.insert(path.clone());
				continue;
			};

			for owner in releasing_owners(loaded, &previous) {
				changesets.previous_owners.push((path.clone(), owner));
			}

			changesets.insert(loaded, &previous, path);
		}

		changesets
	}

	fn insert(
		&mut self,
		loaded: &LoadedWorkspaceConfiguration,
		changeset: &LoadedChangesetFile,
		path: &str,
	) {
		for cohort in changeset_cohorts(loaded, changeset) {
			self.by_cohort
				.entry(cohort)
				.or_default()
				.insert(path.to_string());
		}
	}
}

/// Refuse to prepare `cohort` while the working tree lacks some of its committed
/// changesets.
///
/// An earlier run in the same checkout deletes the changesets it releases. When
/// its prepared release no longer applies, planning again would find none or only
/// newer ones, and close or replace the release request that needs the others.
/// A changeset whose cohort cannot be read stops every cohort.
///
/// # Errors
///
/// Returns an error if a changeset is missing, or if git cannot compare the
/// working tree with `HEAD`.
pub(crate) async fn ensure_committed_changesets_exist(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> MonochangeResult<()> {
	// Git reports a broken branch like one without commits, except when it reads
	// which branch is checked out.
	let head = read_only_git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).await?;

	if head.status.code() == Some(1) && git_checked_out_branch(root).await?.is_some() {
		return Ok(());
	}

	let changes = WorkspaceChanges::since(root, "HEAD").await?;
	let changesets = ChangedChangesets::load(root, loaded, &changes, &[]).await;
	let missing = changesets
		.by_cohort
		.get(cohort.id())
		.into_iter()
		.flatten()
		.chain(&changesets.unattributed)
		.filter(|path| !root.join(path).exists())
		.map(|path| format!("`{path}`"))
		.collect::<Vec<_>>();

	if missing.is_empty() {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"cannot prepare cohort `{cohort}`: this checkout lacks committed changesets, probably because an earlier release run deleted them: {}. Releasing without them could close or overwrite a release request that needs them. Use a fresh checkout, or restore every file that the earlier run changed (see `git status`), not only the changesets. To drop a changeset from the release, commit its deletion first",
		missing.join(", ")
	)))
}

/// Changesets are the markdown files directly inside `.changeset`.
fn is_changeset_path(path: &str) -> bool {
	let path = Path::new(path);

	path.parent() == Some(Path::new(CHANGESET_DIR))
		&& path.extension().is_some_and(|extension| extension == "md")
}

/// Read an earlier version of a changeset, or return `None` when it cannot be
/// parsed.
///
/// The current configuration applies, because any configuration change already
/// selects every cohort.
fn previous_changeset(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	path: &str,
	contents: &str,
) -> Option<LoadedChangesetFile> {
	let packages = configuration_package_records(&loaded.configuration);
	let context = build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&packages,
		&loaded.cohorts,
	);

	load_changeset_contents_with_context(&root.join(path), contents, &context).ok()
}

/// Explain why the release request of `cohort_id` is out of date.
///
/// The release is only planned when the cohort's own changesets and release
/// state are unchanged, because planning reads the whole workspace.
async fn cohort_reasons(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort_id: &str,
	changes: &WorkspaceChanges,
	changesets: &ChangedChangesets,
) -> MonochangeResult<Vec<AffectedReason>> {
	let cohort = if cohort_id == DEFAULT_COHORT_ID {
		CohortSelector::Default
	} else {
		CohortSelector::named(cohort_id)
			.map_err(|error| MonochangeError::Config(error.to_string()))?
	};
	let state_path = path_key(root, &prerelease_state_relative_path(&cohort));
	let direct_reasons = [
		AffectedReason::from_paths(
			AffectedReasonKind::Changesets,
			changesets.by_cohort.get(cohort_id).into_iter().flatten(),
		),
		AffectedReason::from_paths(
			AffectedReasonKind::ReleaseState,
			changes
				.paths()
				.filter(|path| **path == state_path || is_release_record_of(path, &cohort)),
		),
	]
	.into_iter()
	.flatten()
	.collect::<Vec<_>>();

	if !direct_reasons.is_empty() || changes.previous_blobs.is_empty() {
		return Ok(direct_reasons);
	}

	// The release job repeats an error where the cohort's owners see it, so a
	// broken cohort does not hide the others.
	let reasons = release_reasons(root, loaded, &cohort, changes, changesets)
		.await
		.unwrap_or_else(|error| {
			vec![AffectedReason {
				kind: AffectedReasonKind::Planning,
				paths: Vec::new(),
				message: Some(error.to_string()),
			}]
		});

	Ok(reasons)
}

/// Explain why the release that `cohort` would make now differs.
///
/// # Errors
///
/// Returns an error if the release cannot be planned.
async fn release_reasons(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	changes: &WorkspaceChanges,
	changesets: &ChangedChangesets,
) -> MonochangeResult<Vec<AffectedReason>> {
	let cohort_id = cohort.id();
	let execution = preview_cohort_release_read_only(root, loaded, cohort).await?;
	let discovery = discover_release_workspace(root, &loaded.configuration)?;
	let mut release = PlannedRelease::new(root, loaded, cohort_id, &execution, &discovery);

	// Without a release there is no release request to keep current.
	if release.releasing.is_empty() {
		return Ok(Vec::new());
	}

	let former_cargo_roots = release.former_cargo_roots(changes).await;
	release.written_paths.extend(former_cargo_roots);

	let pending = PendingUpstreams::new(
		root,
		loaded,
		cohort_id,
		changesets,
		&execution.handoff_changesets,
	);
	let required_owners = pending.required_owners(&release)?;
	let upstream_changesets = pending.changed_paths(&required_owners);
	let linked_manifests = release.linked_manifests(changes, &required_owners).await;

	Ok([
		AffectedReason::from_paths(
			AffectedReasonKind::ReleaseFiles,
			changes.paths().filter(|path| release.writes(path)),
		),
		AffectedReason::from_paths(AffectedReasonKind::UpstreamChangesets, upstream_changesets),
		AffectedReason::from_paths(AffectedReasonKind::Dependencies, &linked_manifests),
	]
	.into_iter()
	.flatten()
	.collect())
}

/// Return whether `path` is a release record of `cohort`.
///
/// Records live in `<hash>/`, or in `<cohort>-<hash>/` for a named cohort.
pub(crate) fn is_release_record_of(path: &str, cohort: &CohortSelector) -> bool {
	let Some((directory, _)) = path
		.strip_prefix(RELEASE_RECORD_DIR)
		.and_then(|record| record.split_once('/'))
	else {
		return false;
	};
	let hash = match cohort.as_named() {
		Some(id) => {
			directory
				.strip_prefix(id)
				.and_then(|rest| rest.strip_prefix('-'))
		}
		None => Some(directory),
	};

	hash.is_some_and(|hash| hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Packages and groups of other cohorts with a pending changeset, each with the
/// changeset's path, at the compared commit and now.
///
/// The release request lists the ones its release needs, so it only changes
/// when one of them starts or stops being pending.
struct PendingUpstreams<'a> {
	previous: Vec<&'a (String, String)>,
	current: Vec<&'a (String, String)>,
}

impl<'a> PendingUpstreams<'a> {
	/// `own_changesets` are the hand-offs the release writes, which its release
	/// request does not list.
	fn new(
		root: &Path,
		loaded: &LoadedWorkspaceConfiguration,
		cohort_id: &str,
		changesets: &'a ChangedChangesets,
		own_changesets: &[PathBuf],
	) -> Self {
		let own_paths = own_changesets
			.iter()
			.map(|path| path_key(root, path))
			.collect::<Vec<_>>();
		let upstreams = |owners: &'a [(String, String)]| {
			owners
				.iter()
				.filter(|(path, owner)| {
					loaded.cohort_for_owner(owner) != cohort_id && !own_paths.contains(path)
				})
				.collect()
		};

		Self {
			previous: upstreams(&changesets.previous_owners),
			current: upstreams(&changesets.current_owners),
		}
	}

	/// Return the owners that `release` needs, or none when nothing is pending
	/// that its release request could list.
	fn required_owners<'b>(
		&self,
		release: &PlannedRelease<'b>,
	) -> MonochangeResult<BTreeSet<&'b str>> {
		if self.previous.is_empty() && self.current.is_empty() {
			return Ok(BTreeSet::new());
		}

		let released = release
			.releasing
			.iter()
			.map(|package| package.id.as_str())
			.collect();

		required_owners(release.loaded, &release.discovery.packages, &released)
	}

	/// Return the changesets that made one of `required_owners` start or stop
	/// being pending.
	fn changed_paths(&self, required_owners: &BTreeSet<&str>) -> BTreeSet<&'a String> {
		let only_in = |owners: &[&'a (String, String)], others: &[&'a (String, String)]| {
			owners
				.iter()
				.filter(|(_, owner)| {
					required_owners.contains(owner.as_str())
						&& !others.iter().any(|(_, other)| other == owner)
				})
				.map(|(path, _)| path)
				.collect::<Vec<_>>()
		};
		let mut paths = only_in(&self.previous, &self.current);
		paths.extend(only_in(&self.current, &self.previous));

		paths.into_iter().collect()
	}
}

/// The release one cohort would make now, and the files it depends on.
struct PlannedRelease<'a> {
	root: &'a Path,
	loaded: &'a LoadedWorkspaceConfiguration,
	discovery: &'a DiscoveryReport,
	/// Packages the cohort owns.
	members: Vec<&'a PackageRecord>,
	/// Members this release gives a new version.
	releasing: Vec<&'a PackageRecord>,
	written_paths: BTreeSet<String>,
	/// `versioned_files` patterns, which also match files deleted since.
	versioned_patterns: Vec<Pattern>,
}

impl<'a> PlannedRelease<'a> {
	fn new(
		root: &'a Path,
		loaded: &'a LoadedWorkspaceConfiguration,
		cohort_id: &str,
		execution: &PreparedReleaseExecution,
		discovery: &'a DiscoveryReport,
	) -> Self {
		let configuration = &loaded.configuration;
		let released_ids = execution
			.prepared_release
			.plan
			.decisions
			.iter()
			.filter(|decision| decision.recommended_bump.is_release())
			.map(|decision| decision.package_id.as_str())
			.collect::<BTreeSet<_>>();
		let members = discovery
			.packages
			.iter()
			.filter(|package| loaded.cohort_for_package(package_config_id(package)) == cohort_id)
			.collect::<Vec<_>>();
		let releasing = members
			.iter()
			.copied()
			.filter(|package| released_ids.contains(package.id.as_str()))
			.collect::<Vec<_>>();
		let written_paths = release_input_paths(
			root,
			configuration,
			&members,
			&releasing,
			&execution.prepared_release.changed_files,
		);
		let member_files = configuration
			.packages
			.iter()
			.filter(|package| loaded.cohort_for_package(&package.id) == cohort_id)
			.flat_map(|package| &package.versioned_files);
		let group_files = configuration
			.groups
			.iter()
			.filter(|group| loaded.cohort_for_owner(&group.id) == cohort_id)
			.flat_map(|group| &group.versioned_files);
		let versioned_patterns = member_files
			.chain(group_files)
			.filter_map(|file| Pattern::new(file.path.trim_start_matches("./")).ok())
			.collect();

		Self {
			root,
			loaded,
			discovery,
			members,
			releasing,
			written_paths,
			versioned_patterns,
		}
	}

	/// List the changed manifests that were the workspace root of a releasing
	/// Cargo package at the compared commit.
	///
	/// Discovery only finds the current root. When the manifest was deleted, is
	/// invalid, or lost its `[workspace]` table, discovery falls back to an outer
	/// workspace or to the package itself.
	async fn former_cargo_roots(&self, changes: &WorkspaceChanges) -> BTreeSet<String> {
		let mut roots = BTreeSet::new();
		let mut checked = BTreeSet::new();
		let may_have_lost_root = changes.paths().any(|path| {
			Path::new(path).ends_with(CARGO_MANIFEST) && !self.written_paths.contains(path)
		});

		if !may_have_lost_root {
			return roots;
		}

		for package in &self.releasing {
			if package.ecosystem != Ecosystem::Cargo {
				continue;
			}

			let manifest = path_key(self.root, &package.manifest_path);

			// Like discovery, stop at the nearest workspace.
			for directory in Path::new(&manifest).ancestors().skip(1) {
				let path = path_key(self.root, &directory.join(CARGO_MANIFEST));

				if checked.insert(path.clone())
					&& was_cargo_workspace(self.root, changes, &path).await
				{
					roots.insert(path.clone());
				}

				if roots.contains(&path) {
					break;
				}
			}
		}

		roots.retain(|path| changes.contains(path));
		roots
	}

	/// Return whether the release writes `path`, or did before it was deleted.
	fn writes(&self, path: &str) -> bool {
		if self.written_paths.contains(path) {
			return true;
		}

		let deleted = !self.root.join(path).exists();

		deleted
			&& self
				.versioned_patterns
				.iter()
				.any(|pattern| pattern.matches(path))
			|| self
				.releasing
				.iter()
				.any(|package| self.refreshes_lockfile(package, Path::new(path), deleted))
	}

	/// Return whether releasing `package` rewrites the lockfile at `path`.
	///
	/// Previews already list the lockfiles monochange rewrites itself. They
	/// cannot list a deleted one, or one that `lockfile_commands` refreshes.
	fn refreshes_lockfile(&self, package: &PackageRecord, path: &Path, deleted: bool) -> bool {
		let commands = &self
			.loaded
			.configuration
			.ecosystem_settings(package.ecosystem)
			.lockfile_commands;
		let is_lockfile = path
			.file_name()
			.and_then(|name| name.to_str())
			.is_some_and(|name| lockfile_names(package.ecosystem).contains(&name));

		if !is_lockfile || (commands.is_empty() && !deleted) {
			return false;
		}

		let directory = path.parent().unwrap_or(Path::new(""));
		let covers_package =
			root_relative(self.root, &package.manifest_path).starts_with(directory);

		covers_package
			|| commands.iter().any(|command| {
				command
					.cwd
					.as_ref()
					.is_some_and(|cwd| root_relative(self.root, &self.root.join(cwd)) == directory)
			})
	}

	/// List the changed manifests of other cohorts' packages that the release
	/// reads.
	///
	/// It reads their dependencies on the releasing packages. For a package in
	/// `required_owners` every dependency matters, because it can lead to
	/// another upstream cohort that the release request lists.
	async fn linked_manifests(
		&self,
		changes: &WorkspaceChanges,
		required_owners: &BTreeSet<&str>,
	) -> BTreeSet<String> {
		let is_member = |id: &str| self.members.iter().any(|member| member.id == id);
		let mut manifests = BTreeSet::new();

		for package in &self.discovery.packages {
			let path = path_key(self.root, &package.manifest_path);

			if !changes.contains(&path) || is_member(&package.id) {
				continue;
			}

			let consumed =
				self.discovery.dependencies.iter().any(|edge| {
					edge.to_package_id == package.id && is_member(&edge.from_package_id)
				});
			let provided = if required_owners.contains(owner_id(self.loaded, package)) {
				let packages = self.discovery.packages.iter();
				packages.map(|package| package.name.as_str()).collect()
			} else {
				let releasing = self.releasing.iter();
				releasing
					.map(|package| package.name.as_str())
					.collect::<Vec<_>>()
			};

			if reads_changed_manifest(self.root, changes, &path, consumed, &provided).await {
				manifests.insert(path);
			}
		}

		manifests
	}
}

/// List the files whose contents decide what a release writes: the ones it
/// plans to write, and the manifests and value files behind them.
///
/// `members` are the packages the cohort owns, and `releasing` those among them
/// that get a new version.
pub(crate) fn release_input_paths(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	members: &[&PackageRecord],
	releasing: &[&PackageRecord],
	planned_paths: &[PathBuf],
) -> BTreeSet<String> {
	let mut paths = planned_paths
		.iter()
		.map(|path| path_key(root, path))
		.collect::<BTreeSet<_>>();

	// A member that stopped depending on another one leaves the release, so
	// its manifest matters although this plan no longer writes it.
	paths.extend(
		members
			.iter()
			.map(|package| path_key(root, &package.manifest_path)),
	);

	for package in releasing {
		// The root manifest may hold the version or the constraints that
		// this release updates.
		if package.ecosystem == Ecosystem::Cargo {
			paths.insert(path_key(root, &package.workspace_root.join(CARGO_MANIFEST)));
		}

		let values = configuration
			.package_by_id(package_config_id(package))
			.into_iter()
			.flat_map(|definition| definition.values.values());

		for path in values
			.flat_map(|value| [&value.file, &value.hash])
			.flatten()
		{
			paths.insert(path_key(root, path));
		}
	}

	paths
}

/// Lockfiles that a release of each ecosystem can refresh.
pub(crate) fn lockfile_names(ecosystem: Ecosystem) -> &'static [&'static str] {
	match ecosystem {
		Ecosystem::Cargo => &["Cargo.lock"],
		Ecosystem::Npm => {
			&[
				"package-lock.json",
				"npm-shrinkwrap.json",
				"pnpm-lock.yaml",
				"yarn.lock",
				"bun.lock",
				"bun.lockb",
			]
		}
		Ecosystem::Deno => &["deno.lock"],
		Ecosystem::Dart => &["pubspec.lock"],
		Ecosystem::Python => &["uv.lock", "poetry.lock", "pdm.lock", "Pipfile.lock"],
		Ecosystem::Go => &["go.sum", "go.work.sum"],
		Ecosystem::Swift => &["Package.resolved"],
		Ecosystem::CocoaPods => &["Podfile.lock"],
		_ => &["gradle.lockfile"],
	}
}

/// Return whether a release reads what changed in another cohort's manifest.
///
/// Planning reads two things from it: the version, when a member depends on
/// the package (`consumed`), and its dependencies on the packages being
/// released (`provided`), which decide hand-offs and constraint updates.
async fn reads_changed_manifest(
	root: &Path,
	changes: &WorkspaceChanges,
	path: &str,
	consumed: bool,
	provided: &[&str],
) -> bool {
	let PreviousContents::Text(before) = changes.previous_contents(root, path).await else {
		return true;
	};
	let Ok(after) = fs::read_to_string(root.join(path)) else {
		return true;
	};

	if consumed && version_changed(path, &before, &after) {
		return true;
	}

	let before_manifest = parse_manifest(path, &before);
	let after_manifest = parse_manifest(path, &after);

	provided.iter().any(|name| {
		package_references(before_manifest.as_ref(), &before, name)
			!= package_references(after_manifest.as_ref(), &after, name)
	})
}

/// Return whether the manifest at `path` declared a Cargo workspace at the
/// compared commit. A version that git cannot provide counts as one.
async fn was_cargo_workspace(root: &Path, changes: &WorkspaceChanges, path: &str) -> bool {
	let contents = if changes.contains(path) {
		changes.previous_contents(root, path).await
	} else {
		fs::read_to_string(root.join(path)).map_or(PreviousContents::Absent, PreviousContents::Text)
	};

	match contents {
		PreviousContents::Absent => false,
		PreviousContents::Text(contents) => {
			parse_manifest(path, &contents)
				.is_some_and(|manifest| manifest.get("workspace").is_some())
		}
		PreviousContents::Unreadable => true,
	}
}

/// Return whether a manifest's own version changed. A format without a known
/// version field counts as changed.
fn version_changed(path: &str, before: &str, after: &str) -> bool {
	let version = |contents: &str| {
		let manifest = parse_manifest(path, contents)?;

		[
			"/version",
			"/package/version",
			"/project/version",
			"/tool/poetry/version",
		]
		.iter()
		.find_map(|pointer| manifest.pointer(pointer).cloned())
	};

	match (version(before), version(after)) {
		(Some(before), Some(after)) => before != after,
		_ => true,
	}
}

/// Collect every manifest entry that names `package`, whatever its section.
///
/// Comparing these entries shows whether a dependency was added, removed, or
/// changed without knowing each ecosystem's sections. Without a parsed
/// `manifest`, for a format that is not TOML, JSON, or YAML, `contents` is
/// compared by line.
fn package_references(manifest: Option<&Value>, contents: &str, package: &str) -> BTreeSet<String> {
	let package = normalized_name(package);
	let mut references = BTreeSet::new();

	match manifest {
		Some(manifest) => collect_references(manifest, "", &package, &mut references),
		None => {
			references.extend(
				contents
					.lines()
					.filter(|line| normalized_name(line).contains(&package))
					.map(|line| line.trim().to_string()),
			);
		}
	}

	references
}

fn collect_references(
	value: &Value,
	location: &str,
	package: &str,
	references: &mut BTreeSet<String>,
) {
	let mentions = |value: &Value| {
		value
			.as_str()
			.is_some_and(|text| normalized_name(text).contains(package))
	};

	match value {
		Value::Object(entries) => {
			// Cargo renames a dependency with `alias = { package = "name" }`.
			if entries.get("package").is_some_and(mentions) {
				references.insert(format!("{location}={value}"));
			}

			for (key, entry) in entries {
				let location = format!("{location}/{key}");

				if normalized_name(key) == package || mentions(entry) {
					references.insert(format!("{location}={entry}"));
				}

				collect_references(entry, &location, package, references);
			}
		}

		Value::Array(items) => {
			for item in items {
				if mentions(item) {
					references.insert(format!("{location}={item}"));
				}

				collect_references(item, location, package, references);
			}
		}

		_ => {}
	}
}

/// Python treats `my_pkg` and `My-Pkg` as one name. Folding them for every
/// ecosystem can only select more cohorts.
fn normalized_name(name: &str) -> String {
	name.to_ascii_lowercase().replace(['_', '.'], "-")
}

fn parse_manifest(path: &str, contents: &str) -> Option<Value> {
	match Path::new(path).extension()?.to_str()? {
		"toml" => toml::from_str(contents).ok(),
		"json" => serde_json::from_str(contents).ok(),
		"yaml" | "yml" => serde_yaml_ng::from_str(contents).ok(),
		_ => None,
	}
}

/// Workspace-relative path with git's separators.
pub(crate) fn path_key(root: &Path, path: &Path) -> String {
	root_relative(root, &root.join(path))
		.to_string_lossy()
		.replace('\\', "/")
}

/// Render an [`AffectedCohortsReport`] in the requested output format.
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub(crate) fn render_affected_cohorts(
	report: &AffectedCohortsReport,
	format: OutputFormat,
) -> MonochangeResult<String> {
	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(report, "affected release cohorts")
		}
		OutputFormat::Text | OutputFormat::Markdown => Ok(render_affected_cohorts_text(report)),
	}
}

fn render_affected_cohorts_text(report: &AffectedCohortsReport) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());

	text.summary(
		Outcome::Neutral,
		"Affected release cohorts",
		&[
			format!(
				"{} of {}",
				report.affected.len(),
				plural(report.cohorts.len(), "cohort", "cohorts")
			),
			format!("since {}", report.since.reference),
		],
	);

	let mut rows = vec![vec![
		TableCell::new("Cohort", Tone::Heading),
		TableCell::new("Affected", Tone::Heading),
		TableCell::new("Pending", Tone::Heading),
		TableCell::new("Reasons", Tone::Heading),
	]];
	let mut details = Vec::new();

	for entry in &report.cohorts {
		let labels = entry
			.reasons
			.iter()
			.map(|reason| reason.kind.label())
			.collect::<Vec<_>>();
		let (affected, tone) = if entry.affected {
			("yes", Tone::Success)
		} else {
			("no", Tone::Muted)
		};

		rows.push(vec![
			TableCell::new(&entry.cohort.id, Tone::Accent),
			TableCell::new(affected, tone),
			TableCell::new(
				entry.cohort.pending_changesets.count.to_string(),
				Tone::Value,
			),
			TableCell::new(labels.join(", "), Tone::Plain),
		]);

		for reason in &entry.reasons {
			let explanation = reason
				.message
				.iter()
				.chain(&reason.paths)
				.map(String::as_str)
				.collect::<Vec<_>>()
				.join(", ");
			details.push(format!(
				"{}, {}: {explanation}",
				entry.cohort.id,
				reason.kind.label()
			));
		}
	}

	text.section("Cohorts", Some(report.cohorts.len()));
	text.table(&rows);

	if !details.is_empty() {
		text.section("Reasons", None);
		text.list(details, usize::MAX);
	}

	text.render()
}

#[cfg(test)]
#[path = "__tests__/cohort_affected_tests.rs"]
mod tests;
