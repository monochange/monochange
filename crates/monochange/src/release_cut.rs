//! Frozen release cut helpers: unsynced tag discovery, changelog carry-forward,
//! sticky status banner computation, and conflict-free post-release sync (`SyncRelease`).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use monochange_changelog::changelog_contains_version;
use monochange_changelog::insert_changelog_section;
use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::build_changeset_load_context_with_cohorts;
use monochange_config::load_changeset_contents_with_context;
use monochange_core::BumpSeverity;
use monochange_core::CommitMessage;
use monochange_core::DependencySyncChange;
use monochange_core::DiscoveryReport;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackagePathMatch;
use monochange_core::PackagePathMatcher;
use monochange_core::PackageRecord;
use monochange_core::PlannedVersionGroup;
use monochange_core::ReleaseDecision;
use monochange_core::ReleasePlan;
use monochange_core::ReleaseRecord;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceConfiguration;
use monochange_core::SyncMode;
use monochange_core::VersionFormat;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::prerelease_state_relative_path;
use monochange_core::git::git_command_output;
use monochange_core::git::git_error_detail;
use monochange_core::git::read_git_texts;
use monochange_core::relative_to_root;
use monochange_core::versioning::chain_label_inputs;
use monochange_hosting::cut::CutMetadata;
use monochange_hosting::cut::CutStatusBanner;
use monochange_hosting::cut::render_cut_or_sync_title;
use monochange_hosting::cut::render_cut_status_banner;
use serde::Deserialize;
use serde::Serialize;

use crate::FileUpdate;
use crate::OutputFormat;
use crate::changeset_policy::configuration_package_records;
use crate::changeset_policy::is_changeset_markdown_path;
use crate::cohort::changeset_cohorts;
use crate::cohort_handoff::build_cargo_workspace_updates;
use crate::cohort_handoff::build_external_constraint_updates;
use crate::cohort_handoff::validate_canonical_handoff_path;
use crate::cohort_handoff::validate_handoff_content_hash;
use crate::git_support::git_added_changesets_between;
use crate::git_support::git_changeset_blobs_between;
use crate::git_support::git_commit_count_between;
use crate::git_support::git_commit_paths;
use crate::git_support::git_count_commits_touching;
use crate::git_support::git_create_bridge_commit;
use crate::git_support::git_head_commit;
use crate::git_support::git_merged_tags;
use crate::git_support::git_stage_all;
use crate::git_support::git_stage_paths;
use crate::release_artifacts::ReleasePaths;
use crate::release_artifacts::build_manifest_updates_parallel;
use crate::release_artifacts::load_sorted_tags;
use crate::sync::apply_sync_changes;
use crate::sync::dependency_constraints;
use crate::sync::read_manifest;
use crate::sync::sync_context_error;
use crate::sync::workspace_go_module_paths;
use crate::untagged_cut::UntaggedCut;
use crate::versioned_files::build_versioned_file_updates_with_base_updates;
use crate::versioning_state::PublishedCounters;
use crate::versioning_state::ResolvedReleaseValues;
use crate::versioning_state::plan_published_counter_files;
use crate::workspace_ops::build_dependency_sync_updates;
use crate::workspace_ops::build_dependency_sync_updates_for_configuration;
use crate::workspace_ops::discover_release_workspace;
use crate::workspace_ops::load_prerelease_state;
use crate::workspace_ops::merge_file_updates;
use crate::workspace_ops::normalized_consumed_handoff_paths;
use crate::workspace_ops::package_config_id;
use crate::workspace_ops::release_timestamp_from_datetime;
use crate::workspace_ops::text_contents_by_path;
use crate::workspace_ops::values_from_record;

/// A published release tag discovered outside `HEAD`'s synced history.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct PublishedReleaseRecord {
	pub tag_name: String,
	pub commit: String,
	pub record_path: PathBuf,
	pub record: ReleaseRecord,
	pub cohort: Option<String>,
	pub handoff_changesets: Vec<String>,
}

/// One release replayed by `SyncRelease` in a workspace with release cohorts.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct SyncedCohortRelease {
	/// Tag of the release, omitted when an untagged commit was synced by name.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub tag: Option<String>,
	pub cohort: String,
	pub commit: String,
}

impl SyncedCohortRelease {
	fn label(&self) -> String {
		self.tag
			.clone()
			.unwrap_or_else(|| crate::short_commit_sha(&self.commit))
	}
}

/// Structured output returned by `SyncRelease`.
#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct SyncReleaseReport {
	pub mode: SyncMode,
	pub status: String,
	pub dry_run: bool,
	pub cut_id: Option<String>,
	pub synced_tags: Vec<String>,
	pub synced_commits: Vec<String>,
	pub deleted_changesets: Vec<PathBuf>,
	pub updated_changelogs: Vec<PathBuf>,
	pub synced_record_paths: Vec<PathBuf>,
	pub updated_manifests: Vec<PathBuf>,
	pub changed_files: Vec<PathBuf>,
	/// Counter files that now hold the values the synced releases stamped.
	/// Omitted when no counter changed.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub updated_counters: Vec<PathBuf>,
	/// The synced releases, in the order of `synced_tags`. This and the fields
	/// below are empty, and omitted, without release cohorts.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub releases: Vec<SyncedCohortRelease>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub created_handoff_changesets: Vec<PathBuf>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub updated_prerelease_states: Vec<PathBuf>,
}

impl SyncReleaseReport {
	/// Names of the synced releases for titles and text.
	fn release_labels(&self) -> Vec<String> {
		if self.releases.is_empty() {
			return self.synced_tags.clone();
		}

		self.releases
			.iter()
			.map(SyncedCohortRelease::label)
			.collect()
	}
}

/// Verified identity of an explicitly numbered open cut pull request
/// (`--refresh --pull-request <number>`), used to recheck live GitHub state
/// before later writing steps mutate branches or pull requests.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct VerifiedNumberedCutTarget {
	pub number: u64,
	pub head_branch: String,
	pub base_branch: String,
	pub head_sha: Option<String>,
	pub metadata: monochange_hosting::cut::CohortCutMetadata,
}

/// Ephemeral cut execution state threaded across `PrepareRelease`,
/// `CommitRelease`, and `OpenReleaseRequest` within one CLI command run.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub(crate) struct CutExecutionContext {
	/// Cohort that owns the cached cut lookup and sticky banner state.
	pub cohort: Option<CohortSelector>,
	/// Resolved base commit (`M*`) on `[source.pull_requests].base` for this cut.
	pub cut_base_commit: Option<String>,
	/// Whether an active open cut PR lookup has already been attempted in this run.
	pub active_cut_pr_checked: bool,
	/// Active open cut PR discovered before preparing, if any.
	pub active_cut_pr: Option<monochange_core::ActiveCutPullRequest>,
	/// Explicitly numbered open cut PR verified for a `--refresh --pull-request`
	/// run, so later steps can reuse cohort scope and recheck the live PR before
	/// writing.
	pub numbered_refresh_target: Option<VerifiedNumberedCutTarget>,
	/// When sticky mode skips re-cutting, holds the precomputed body update for
	/// `OpenReleaseRequest` to patch onto `active_cut_pr`.
	pub sticky_banner_body: Option<String>,
	/// Merged cut that still needs its tag, when this run skips the release
	/// because of it.
	pub untagged_cut: Option<UntaggedCut>,
}

impl CutExecutionContext {
	/// Retain cached cut state only when it belongs to `cohort`, clearing any
	/// lookup or sticky banner state from a different cohort selection.
	pub(crate) fn scope_to_cohort(&mut self, cohort: &CohortSelector) {
		if self.cohort.as_ref() != Some(cohort) {
			self.reset_for_cohort(cohort);
		}
	}

	/// Whether this run leaves the branches of the release as they are, because a
	/// cut is open or because one is merged but not tagged.
	pub(crate) fn skips_release(&self) -> bool {
		self.sticky_banner_body.is_some() || self.untagged_cut.is_some()
	}

	/// Reset all cached cut lookup and sticky state for a fresh step targeting
	/// `cohort`.
	pub(crate) fn reset_for_cohort(&mut self, cohort: &CohortSelector) {
		*self = Self {
			cohort: Some(cohort.clone()),
			..Self::default()
		};
	}
}

/// Collect published release tags whose release commits have not yet been synced onto `HEAD`.
///
/// Uses a single `git tag --merged HEAD` call to skip every tag already reachable
/// from `HEAD`, then checks unmerged tags for durable `ReleaseRecord` commits and
/// skips any record already written to `.monochange/releases/<hash>/release.json`
/// on disk (which marks linear `semantic_pr` / `bookkeeping_only` syncs as done).
pub(crate) async fn collect_unsynced_published_releases(
	root: &Path,
	sorted_tags: &[String],
) -> MonochangeResult<Vec<PublishedReleaseRecord>> {
	collect_unsynced_published_releases_for_cohort(root, sorted_tags, &CohortSelector::Default)
		.await
}

/// Collect published release tags matching `cohort` whose release commits have
/// not yet been synced onto `HEAD`.
pub(crate) async fn collect_unsynced_published_releases_for_cohort(
	root: &Path,
	sorted_tags: &[String],
	cohort: &CohortSelector,
) -> MonochangeResult<Vec<PublishedReleaseRecord>> {
	collect_unsynced_published_releases_with_scope(root, sorted_tags, Some(cohort)).await
}

/// Collect published release tags across every cohort (named and `default`)
/// whose release commits have not yet been synced onto `HEAD`.
///
/// Performs a single scan over `sorted_tags`, deduplicates alias tags pointing
/// to the same release commit, skips merged/on-disk-synced/sync commits without
/// falling back to ancestor release commits, and preserves each record's cohort
/// identity and `handoff_changesets`.
pub(crate) async fn collect_unsynced_published_releases_all_cohorts(
	root: &Path,
	sorted_tags: &[String],
) -> MonochangeResult<Vec<PublishedReleaseRecord>> {
	collect_unsynced_published_releases_with_scope(root, sorted_tags, None).await
}

async fn probe_unsynced_release_commit(
	root: &Path,
	tag: &str,
	commit_sha: &str,
	cohort: Option<&CohortSelector>,
) -> MonochangeResult<Option<monochange_core::cohort::CohortReleaseRecordDiscovery>> {
	match cohort {
		Some(cohort) => {
			crate::release_record::discover_release_record_at_commit(root, tag, commit_sha, cohort)
				.await
		}
		None => {
			crate::release_record::discover_release_record_at_commit_any_cohort(
				root, tag, commit_sha,
			)
			.await
		}
	}
}

fn resolve_unsynced_probe_result(
	result: MonochangeResult<Option<monochange_core::cohort::CohortReleaseRecordDiscovery>>,
	strict_errors: bool,
) -> MonochangeResult<Option<monochange_core::cohort::CohortReleaseRecordDiscovery>> {
	match result {
		Ok(discovery) => Ok(discovery),
		Err(error) if strict_errors => Err(error),
		Err(_) => Ok(None),
	}
}

async fn collect_unsynced_published_releases_with_scope(
	root: &Path,
	sorted_tags: &[String],
	cohort: Option<&CohortSelector>,
) -> MonochangeResult<Vec<PublishedReleaseRecord>> {
	if sorted_tags.is_empty() {
		return Ok(Vec::new());
	}

	let strict_errors = cohort.is_none();
	let (merged_tags, tag_commits) = tokio::try_join!(
		git_merged_tags(root, "HEAD"),
		crate::git_support::load_tag_commit_map(root),
	)?;
	let synced_commits_on_disk = load_synced_from_commits_on_disk(root);
	let mut seen_commits = BTreeSet::new();
	let mut candidates = Vec::new();

	for tag in sorted_tags {
		if merged_tags.contains(tag) {
			continue;
		}

		let Some(commit_sha) = tag_commits.get(tag) else {
			continue;
		};

		if synced_commits_on_disk.contains(commit_sha) {
			continue;
		}

		if !seen_commits.insert(commit_sha.clone()) {
			continue;
		}

		candidates.push((tag.clone(), commit_sha.clone()));
	}

	let mut discoveries = Vec::with_capacity(candidates.len());
	if candidates.len() <= 1 {
		for (tag, commit_sha) in candidates {
			let res = probe_unsynced_release_commit(root, &tag, &commit_sha, cohort).await;
			if let Some(discovery) = resolve_unsynced_probe_result(res, strict_errors)? {
				discoveries.push((tag, discovery));
			}
		}
	} else {
		let mut join_set = tokio::task::JoinSet::new();
		let mut candidate_iter = candidates.into_iter().enumerate();
		const MAX_CONCURRENT_PROBES: usize = 8;

		for (index, (tag, commit_sha)) in candidate_iter.by_ref().take(MAX_CONCURRENT_PROBES) {
			let root_owned = root.to_path_buf();
			let cohort_owned = cohort.cloned();
			join_set.spawn(async move {
				let res = probe_unsynced_release_commit(
					&root_owned,
					&tag,
					&commit_sha,
					cohort_owned.as_ref(),
				)
				.await;
				(index, tag, res)
			});
		}

		let mut probe_results = Vec::new();
		while let Some(joined) = join_set.join_next().await {
			if let Some((index, (tag, commit_sha))) = candidate_iter.next() {
				let root_owned = root.to_path_buf();
				let cohort_owned = cohort.cloned();
				join_set.spawn(async move {
					let res = probe_unsynced_release_commit(
						&root_owned,
						&tag,
						&commit_sha,
						cohort_owned.as_ref(),
					)
					.await;
					(index, tag, res)
				});
			}

			match joined {
				Ok((index, tag, res)) => probe_results.push((index, tag, res)),
				Err(error) if strict_errors => {
					return Err(MonochangeError::Io(format!(
						"failed to join release record probe task: {error}"
					)));
				}
				Err(_) => {}
			}
		}

		probe_results.sort_by_key(|(index, ..)| *index);
		for (_, tag, res) in probe_results {
			if let Some(discovery) = resolve_unsynced_probe_result(res, strict_errors)? {
				discoveries.push((tag, discovery));
			}
		}
	}

	let mut unsynced = Vec::new();
	for (tag, discovery) in discoveries {
		if discovery.record.record.synced_from_commit.is_some()
			|| synced_commits_on_disk.contains(&discovery.record_commit)
		{
			continue;
		}

		let mut published = published_release_record_from_discovery(root, tag, discovery)?;

		// A floating tag such as `latest` can sort before the release's own tag.
		if cohort.is_none()
			&& let Some(tag) = own_release_tag(&published, &tag_commits)
		{
			published.tag_name = tag;
		}

		unsynced.push(published);
	}

	sort_published_release_records(&mut unsynced);

	Ok(unsynced)
}

/// Return the tag that names `published`: its primary target's tag, or else the
/// first target's tag, that points at the release commit.
fn own_release_tag(
	published: &PublishedReleaseRecord,
	tag_commits: &std::collections::HashMap<String, String>,
) -> Option<String> {
	let targets = &published.record.release_targets;
	let primary = targets
		.iter()
		.filter(|target| target.version_format == VersionFormat::Primary);

	primary
		.chain(targets)
		.map(|target| &target.tag_name)
		.find(|tag| tag_commits.get(*tag) == Some(&published.commit))
		.cloned()
}

fn published_release_record_from_discovery(
	root: &Path,
	tag_name: String,
	discovery: monochange_core::cohort::CohortReleaseRecordDiscovery,
) -> MonochangeResult<PublishedReleaseRecord> {
	let monochange_core::cohort::CohortReleaseRecord {
		record,
		cohort,
		handoff_changesets,
	} = discovery.record;
	let record_paths = match cohort.as_deref() {
		Some(cohort_id) => {
			let record_cohort = CohortSelector::named(cohort_id).map_err(|error| {
				MonochangeError::Discovery(format!(
					"release record in commit {} has invalid cohort id: {error}",
					crate::short_commit_sha(&discovery.record_commit)
				))
			})?;
			ReleasePaths::from_record_for_cohort(root, &record, &record_cohort)
		}
		None => ReleasePaths::from_record(root, &record),
	};
	let record_relative =
		repository_relative_path(root, &record_paths.relative, "read a release record")?;

	Ok(PublishedReleaseRecord {
		tag_name,
		commit: discovery.record_commit,
		record_path: record_relative,
		record,
		cohort,
		handoff_changesets,
	})
}

/// Order tags of one owner by version, and other tags by name.
fn tag_order(release: &PublishedReleaseRecord) -> (&str, Option<semver::Version>) {
	let tag = release.tag_name.as_str();
	let target = release
		.record
		.release_targets
		.iter()
		.find(|target| target.tag_name == tag);

	target
		.and_then(|target| {
			let (owner, _) = tag.split_once(&target.version)?;
			let version = semver::Version::parse(&target.version).ok()?;

			Some((owner, Some(version)))
		})
		.unwrap_or((tag, None))
}

/// Sort `releases` from oldest to newest.
fn sort_published_release_records(releases: &mut [PublishedReleaseRecord]) {
	releases.sort_by(|left, right| {
		left.record
			.created_at
			.cmp(&right.record.created_at)
			.then_with(|| tag_order(left).cmp(&tag_order(right)))
			.then_with(|| left.tag_name.cmp(&right.tag_name))
			.then_with(|| left.commit.cmp(&right.commit))
	});
}

async fn resolve_explicit_default_sync_release(
	root: &Path,
	from_ref: &str,
) -> MonochangeResult<PublishedReleaseRecord> {
	let discovery = crate::release_record::discover_release_record_for_cohort(
		root,
		from_ref,
		&CohortSelector::Default,
	)
	.await?;

	if discovery.distance != 0 {
		return Err(MonochangeError::Config(format!(
			"ref `{from_ref}` resolves to commit {}, but the nearest release record is in ancestor {} at distance {}; `sync-release` requires a release commit or tag",
			crate::short_commit_sha(&discovery.resolved_commit),
			crate::short_commit_sha(&discovery.record_commit),
			discovery.distance
		)));
	}

	if discovery.record.record.synced_from_commit.is_some() {
		return Err(MonochangeError::Config(format!(
			"ref `{from_ref}` is already a synced bookkeeping record commit"
		)));
	}

	published_release_record_from_discovery(root, from_ref.to_string(), discovery)
}

async fn resolve_explicit_cohort_sync_release(
	root: &Path,
	from_ref: &str,
) -> MonochangeResult<PublishedReleaseRecord> {
	let resolved_commit = crate::git_support::resolve_git_commit_ref(root, from_ref).await?;
	let Some(discovery) = crate::release_record::discover_release_record_at_commit_any_cohort(
		root,
		from_ref,
		&resolved_commit,
	)
	.await?
	else {
		let ancestor =
			crate::release_record::discover_newest_release_record(root, from_ref).await?;
		return Err(MonochangeError::Config(format!(
			"ref `{from_ref}` resolves to commit {}, but the nearest release record is in ancestor {} at distance {}; `sync-release` requires a release commit or tag",
			crate::short_commit_sha(&ancestor.resolved_commit),
			crate::short_commit_sha(&ancestor.record_commit),
			ancestor.distance
		)));
	};

	if discovery.record.record.synced_from_commit.is_some() {
		return Err(MonochangeError::Config(format!(
			"ref `{from_ref}` is already a synced bookkeeping record commit"
		)));
	}

	published_release_record_from_discovery(root, from_ref.to_string(), discovery)
}

pub(crate) async fn is_release_commit_already_synced(
	root: &Path,
	commit: &str,
) -> MonochangeResult<bool> {
	if load_synced_from_commits_on_disk(root).contains(commit) {
		return Ok(true);
	}

	crate::git_support::git_is_ancestor(root, commit, "HEAD").await
}

#[derive(Deserialize)]
struct SyncedFromCommitProjection {
	#[serde(default)]
	synced_from_commit: Option<String>,
}

#[derive(Deserialize)]
struct DeletedChangesetsProjection {
	#[serde(default)]
	deleted_changesets: Vec<PathBuf>,
}

fn load_synced_from_commits_on_disk(root: &Path) -> std::collections::HashSet<String> {
	let releases_dir = root.join(".monochange/releases");
	let Ok(entries) = fs::read_dir(&releases_dir) else {
		return std::collections::HashSet::new();
	};
	let mut synced = std::collections::HashSet::new();
	for entry in entries.flatten() {
		let record_path = entry.path().join("release.json");
		let Ok(text) = fs::read_to_string(&record_path) else {
			continue;
		};
		if let Ok(parsed) = serde_json::from_str::<SyncedFromCommitProjection>(&text)
			&& let Some(sha) = parsed.synced_from_commit
		{
			synced.insert(sha);
		}
	}
	synced
}

/// Collect root-relative changeset paths recorded in `deleted_changesets` of
/// durable `.monochange/releases/*/release.json` files already on disk (`main`).
///
/// A consuming cohort records the handoffs it released in its durable release
/// record. Reading those paths prevents a handoff from being planned a second
/// time when a stale branch brings its file back.
///
/// Missing `.monochange/releases` directories, entries without a `release.json`,
/// and older records omitting `deleted_changesets` are allowed. Present
/// `release.json` files that cannot be read or parsed return an actionable error
/// rather than silently treating them as unconsumed.
pub(crate) fn durable_consumed_changeset_paths_on_disk(
	root: &Path,
) -> MonochangeResult<BTreeSet<PathBuf>> {
	let releases_dir = root.join(".monochange/releases");
	let entries = match fs::read_dir(&releases_dir) {
		Ok(entries) => entries,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
		Err(error) => {
			return Err(MonochangeError::Io(format!(
				"failed to read durable release records directory {}: {error}",
				releases_dir.display(),
			)));
		}
	};
	let mut consumed = BTreeSet::new();
	for entry in entries {
		let entry = entry.map_err(|error| {
			MonochangeError::Io(format!(
				"failed to inspect durable release records directory {}: {error}",
				releases_dir.display(),
			))
		})?;
		let record_path = entry.path().join("release.json");
		let text = match fs::read_to_string(&record_path) {
			Ok(text) => text,
			Err(error)
				if matches!(
					error.kind(),
					std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
				) =>
			{
				continue;
			}
			Err(error) => {
				return Err(MonochangeError::Io(format!(
					"failed to read durable release record {}: {error}",
					record_path.display(),
				)));
			}
		};
		let parsed =
			serde_json::from_str::<DeletedChangesetsProjection>(&text).map_err(|error| {
				MonochangeError::Config(format!(
					"failed to parse durable release record {}: {error}",
					record_path.display(),
				))
			})?;
		for path in parsed.deleted_changesets {
			if let Ok(relative) = repository_relative_path(
				root,
				&path,
				"consume a changeset from a durable release record",
			) {
				consumed.insert(relative);
			}
		}
	}
	Ok(consumed)
}

/// Read the exact raw UTF-8 blob for `relative_path` at `commit` without
/// trimming trailing newlines, verifying that the tree entry is a regular file
/// blob (never a symlink or tree) and that `relative_path` stays inside `root`.
pub(crate) async fn read_unsynced_handoff_blob(
	root: &Path,
	commit: &str,
	relative_path: &Path,
) -> MonochangeResult<String> {
	let safe_relative =
		repository_relative_path(root, relative_path, "read an unsynced handoff changeset")?;
	let git_path = safe_relative.to_string_lossy().replace('\\', "/");

	let ls_tree = git_command_output(root, &["ls-tree", "-z", commit, "--", &git_path])
		.await
		.map_err(|error| {
			MonochangeError::Discovery(format!(
				"failed to inspect handoff changeset `{git_path}` at commit {}: {error}",
				crate::short_commit_sha(commit),
			))
		})?;

	if !ls_tree.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"failed to inspect handoff changeset `{git_path}` at commit {}: {}",
			crate::short_commit_sha(commit),
			git_error_detail(&ls_tree),
		)));
	}

	let stdout = String::from_utf8(ls_tree.stdout).map_err(|error| {
		MonochangeError::Discovery(format!(
			"invalid git ls-tree output for `{git_path}` at commit {}: {error}",
			crate::short_commit_sha(commit),
		))
	})?;
	let entries = stdout
		.split('\0')
		.filter(|entry| !entry.is_empty())
		.collect::<Vec<_>>();
	let [entry] = entries.as_slice() else {
		return Err(MonochangeError::Discovery(format!(
			"unsynced handoff changeset `{git_path}` was not found at release commit {}",
			crate::short_commit_sha(commit),
		)));
	};
	let Some((header, entry_path)) = entry.split_once('\t') else {
		return Err(MonochangeError::Discovery(format!(
			"unexpected git ls-tree entry for `{git_path}` at commit {}",
			crate::short_commit_sha(commit),
		)));
	};
	let mut header_parts = header.split_whitespace();
	let (Some(mode), Some(object_type), Some(oid), None) = (
		header_parts.next(),
		header_parts.next(),
		header_parts.next(),
		header_parts.next(),
	) else {
		return Err(MonochangeError::Discovery(format!(
			"unexpected git ls-tree header `{header}` for `{git_path}` at commit {}",
			crate::short_commit_sha(commit),
		)));
	};

	if entry_path != git_path || object_type != "blob" || !matches!(mode, "100644" | "100755") {
		return Err(MonochangeError::Config(format!(
			"refusing to read unsynced handoff changeset `{git_path}` at commit {}: expected a regular file blob, found `{mode} {object_type}`",
			crate::short_commit_sha(commit),
		)));
	}

	let cat_file = git_command_output(root, &["cat-file", "blob", oid])
		.await
		.map_err(|error| {
			MonochangeError::Discovery(format!(
				"failed to read handoff changeset blob `{git_path}` at commit {}: {error}",
				crate::short_commit_sha(commit),
			))
		})?;

	if !cat_file.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"failed to read handoff changeset blob `{git_path}` at commit {}: {}",
			crate::short_commit_sha(commit),
			git_error_detail(&cat_file),
		)));
	}

	String::from_utf8(cat_file.stdout).map_err(|error| {
		MonochangeError::Config(format!(
			"unsynced handoff changeset `{git_path}` at commit {} is not valid UTF-8: {error}",
			crate::short_commit_sha(commit),
		))
	})
}

/// Collect root-relative paths of changesets already consumed by unsynced published releases.
///
/// Only `deleted_changesets` are consumed; `handoff_changesets` were created by
/// an upstream release for a downstream cohort to consume later and are not
/// treated as deleted changesets.
#[must_use]
pub(crate) fn unsynced_consumed_changeset_paths(
	root: &Path,
	unsynced: &[PublishedReleaseRecord],
) -> BTreeSet<PathBuf> {
	let mut paths = BTreeSet::new();

	for published in unsynced {
		for path in &published.record.deleted_changesets {
			if let Ok(relative) =
				repository_relative_path(root, path, "consume a changeset from a release record")
			{
				paths.insert(relative);
			}
		}
	}

	paths
}

/// Carry forward rendered changelog sections from unsynced published releases so a
/// newly cut release keeps chronological changelog continuity even before `main` syncs.
pub(crate) fn carry_forward_unsynced_changelogs(
	root: &Path,
	unsynced: &[PublishedReleaseRecord],
	changelog_updates: &[monochange_changelog::ChangelogUpdate],
	changelog_file_updates: &mut Vec<FileUpdate>,
) -> MonochangeResult<()> {
	if unsynced.is_empty() {
		return Ok(());
	}

	// Build the base text (disk + unsynced releases oldest-to-newest) for every
	// changelog path touched by any unsynced release.
	let mut carried_by_path = BTreeMap::<PathBuf, String>::new();

	for published in unsynced {
		for entry in &published.record.changelogs {
			if entry.rendered.trim().is_empty() {
				continue;
			}

			let relative = repository_relative_path(root, &entry.path, "read a synced changelog")?;
			let full_path = root.join(relative);
			let version = record_version_for_owner(&published.record, &entry.owner_id);
			let current = match carried_by_path.get(&full_path) {
				Some(existing) => existing.clone(),
				None => read_file_or_empty(&full_path)?,
			};

			if version
				.as_deref()
				.is_some_and(|version| changelog_contains_version(&current, version))
			{
				carried_by_path.entry(full_path).or_insert(current);
				continue;
			}

			let updated = insert_changelog_section(&current, &entry.rendered, None);
			carried_by_path.insert(full_path, updated);
		}
	}

	if carried_by_path.is_empty() {
		return Ok(());
	}

	// Re-apply the current release's newly rendered section on top of the carried
	// base so the resulting file reads: [new release] -> [unsynced releases] -> [disk].
	let mut new_rendered_by_path = BTreeMap::new();

	for update in changelog_updates {
		let relative =
			repository_relative_path(root, &update.file.path, "carry a changelog forward")?;
		new_rendered_by_path.insert(root.join(relative), update);
	}

	let mut updated_paths = BTreeSet::new();

	for file_update in changelog_file_updates.iter_mut() {
		let relative =
			repository_relative_path(root, &file_update.path, "carry a changelog forward")?;
		let full_path = root.join(relative);

		if let Some(carried_base) = carried_by_path.get(&full_path)
			&& let Some(new_update) = new_rendered_by_path.get(&full_path)
		{
			let merged = insert_changelog_section(carried_base, &new_update.rendered, None);
			file_update.content = merged.into_bytes();
			updated_paths.insert(full_path);
		}
	}

	// Also include carried-forward changelogs for targets that were part of an
	// unsynced release but are not changing in the current release.
	for (full_path, carried_text) in carried_by_path {
		if updated_paths.contains(&full_path) {
			continue;
		}

		let disk_text = read_file_or_empty(&full_path)?;

		if carried_text != disk_text {
			changelog_file_updates.push(FileUpdate {
				path: full_path,
				content: carried_text.into_bytes(),
			});
		}
	}

	Ok(())
}

/// Inspect unsynced published tags for the most recent release record's
/// versioning inputs matching `cohort`.
pub(crate) async fn latest_unsynced_release_versioning(
	root: &Path,
	sorted_tags: &[String],
	cohort: &CohortSelector,
) -> Option<(
	Option<monochange_core::versioning::LabelInputs>,
	Option<String>,
	String,
)> {
	let unsynced = collect_unsynced_published_releases_for_cohort(root, sorted_tags, cohort)
		.await
		.ok()?;
	let latest = unsynced.into_iter().next_back()?;
	let record = latest.record;
	let inputs = (!record.label_inputs.is_empty()).then_some(record.label_inputs);
	let version = record
		.release_targets
		.first()
		.map(|target| target.version.clone())
		.or(record.version);
	Some((inputs, version, record.created_at))
}

/// Compute and render the sticky status banner for an open cut PR relative to `base_ref`.
pub(crate) async fn compute_cut_status_banner(
	root: &Path,
	metadata: &CutMetadata,
	base_ref: &str,
	refresh_command: &str,
	preloaded_unsynced_consumed: Option<&BTreeSet<PathBuf>>,
) -> MonochangeResult<String> {
	let (commits_behind, added) = tokio::try_join!(
		git_commit_count_between(root, &metadata.cut_base_commit, base_ref),
		git_added_changesets_between(root, &metadata.cut_base_commit, base_ref),
	)?;
	let pending_changesets = if added.is_empty() {
		Vec::new()
	} else if let Some(unsynced_consumed) = preloaded_unsynced_consumed {
		added
			.into_iter()
			.filter(|path| !unsynced_consumed.contains(&PathBuf::from(path)))
			.collect()
	} else {
		let sorted_tags = load_sorted_tags(root).await;
		let unsynced = collect_unsynced_published_releases(root, &sorted_tags).await?;
		let consumed = unsynced_consumed_changeset_paths(root, &unsynced);
		added
			.into_iter()
			.filter(|path| !consumed.contains(&PathBuf::from(path)))
			.collect()
	};

	Ok(render_status_banner(
		metadata,
		commits_behind,
		pending_changesets,
		refresh_command,
	))
}

/// Compute and render the sticky status banner for `cohort`'s open cut PR
/// relative to `base_ref`.
///
/// The banner lists the cohort's pending changesets. It counts the commits that
/// touch one of them or a path owned by one of the cohort's packages. Changesets
/// are read from `base_ref`, so uncommitted edits do not matter. Without declared
/// cohorts this is [`compute_cut_status_banner`].
///
/// # Errors
///
/// Returns an error if git cannot compare the cut with `base_ref`, or if a
/// pending changeset cannot be read or parsed and its cohort is unknown.
pub(crate) async fn compute_cohort_cut_status_banner(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	metadata: &CutMetadata,
	base_ref: &str,
	refresh_command: &str,
) -> MonochangeResult<String> {
	if !loaded.has_cohorts() {
		return compute_cut_status_banner(root, metadata, base_ref, refresh_command, None).await;
	}

	let cut_base_commit = &metadata.cut_base_commit;
	let pending_changesets =
		pending_cohort_changesets(root, loaded, cohort, cut_base_commit, base_ref).await?;
	let package_matchers = loaded
		.configuration
		.packages
		.iter()
		.filter(|package| loaded.cohort_for_package(&package.id) == cohort.id())
		.map(|package| {
			PackagePathMatcher::new(
				&package.id,
				&package.path,
				&package.additional_paths,
				&package.ignored_paths,
			)
		})
		.collect::<Vec<_>>();

	// A package at the repository root also matches `.changeset`, but a changeset
	// belongs to the cohort of its targets.
	let commits_behind = git_count_commits_touching(root, cut_base_commit, base_ref, |path| {
		if is_changeset_markdown_path(path) {
			return pending_changesets.iter().any(|pending| pending == path);
		}

		package_matchers
			.iter()
			.any(|matcher| matcher.classify(Path::new(path)) == PackagePathMatch::Touched)
	})
	.await?;

	Ok(render_status_banner(
		metadata,
		commits_behind,
		pending_changesets,
		refresh_command,
	))
}

/// List `cohort`'s changesets that `base_ref` adds or modifies since the cut and
/// that no unsynced published release consumed.
async fn pending_cohort_changesets(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	cut_base_commit: &str,
	base_ref: &str,
) -> MonochangeResult<Vec<String>> {
	let mut changesets = git_changeset_blobs_between(root, cut_base_commit, base_ref).await?;

	if changesets.is_empty() {
		return Ok(Vec::new());
	}

	let sorted_tags = load_sorted_tags(root).await;
	let unsynced = collect_unsynced_published_releases_all_cohorts(root, &sorted_tags).await?;
	let consumed = unsynced_consumed_changeset_paths(root, &unsynced);
	changesets.retain(|(path, _)| !consumed.contains(Path::new(path)));

	if changesets.is_empty() {
		return Ok(Vec::new());
	}

	let (paths, blobs): (Vec<_>, Vec<_>) = changesets.into_iter().unzip();
	let git_root = root.to_path_buf();
	let texts = tokio::task::spawn_blocking(move || read_git_texts(&git_root, &blobs, u64::MAX))
		.await
		.map_err(|error| {
			MonochangeError::Io(format!("failed to join git cat-file task: {error}"))
		})??;

	let packages = configuration_package_records(&loaded.configuration);
	let context = build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&packages,
		&loaded.cohorts,
	);
	let mut pending = Vec::new();

	for (path, text) in paths.into_iter().zip(texts) {
		let contents = text.ok_or_else(|| {
			MonochangeError::Discovery(format!(
				"failed to read changeset `{path}` at `{base_ref}` as text"
			))
		})?;
		let changeset =
			load_changeset_contents_with_context(&root.join(&path), &contents, &context)?;

		if changeset_cohorts(loaded, &changeset).contains(cohort.id()) {
			pending.push(path);
		}
	}

	Ok(pending)
}

fn render_status_banner(
	metadata: &CutMetadata,
	commits_behind: usize,
	pending_changesets: Vec<String>,
	refresh_command: &str,
) -> String {
	render_cut_status_banner(&CutStatusBanner {
		cut_id: metadata.cut_id.clone(),
		cut_base_commit: metadata.cut_base_commit.clone(),
		base_branch: metadata.base_branch.clone(),
		commits_behind,
		pending_changesets,
		refresh_command: refresh_command.to_string(),
	})
}

/// Execute `SyncRelease`: replay published cut release bookkeeping onto the current branch.
pub(crate) async fn execute_sync_release(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	from: Option<&str>,
	mode_override: Option<SyncMode>,
	dry_run: bool,
) -> MonochangeResult<SyncReleaseReport> {
	let configuration = &loaded.configuration;
	let sync_settings = configuration
		.source
		.as_ref()
		.map(|source| source.pull_requests.sync.clone())
		.unwrap_or_default();
	let mode = mode_override.unwrap_or(sync_settings.mode);

	if mode == SyncMode::None {
		return Ok(SyncReleaseReport {
			mode,
			status: "skipped".to_string(),
			dry_run,
			..SyncReleaseReport::default()
		});
	}

	let sorted_tags = load_sorted_tags(root).await;
	let mut releases = if loaded.has_cohorts() {
		collect_unsynced_published_releases_all_cohorts(root, &sorted_tags).await?
	} else {
		collect_unsynced_published_releases(root, &sorted_tags).await?
	};

	if let Some(from_ref) = from.map(str::trim).filter(|value| !value.is_empty()) {
		let explicit_release = if loaded.has_cohorts() {
			resolve_explicit_cohort_sync_release(root, from_ref).await?
		} else {
			resolve_explicit_default_sync_release(root, from_ref).await?
		};
		let already_present = releases
			.iter()
			.any(|release| release.commit == explicit_release.commit);
		let skip_already_synced = !already_present
			&& loaded.has_cohorts()
			&& is_release_commit_already_synced(root, &explicit_release.commit).await?;

		if !already_present && !skip_already_synced {
			releases.push(explicit_release);
			sort_published_release_records(&mut releases);
		}
	}

	if releases.is_empty() {
		return Ok(SyncReleaseReport {
			mode,
			status: "up_to_date".to_string(),
			dry_run,
			..SyncReleaseReport::default()
		});
	}

	// Plan and validate every record-derived mutation before touching disk, so a
	// bad path in a later record cannot leave earlier changesets or changelogs
	// half-applied.
	let mut deleted_changesets = Vec::new();
	let mut updated_changelogs = Vec::new();
	let mut synced_record_paths = Vec::new();
	let mut updated_manifests = Vec::new();
	let mut changed_files_set = BTreeSet::new();

	let mut deletion_targets = Vec::new();
	let mut seen_deletions = BTreeSet::new();
	for published in &releases {
		for path in &published.record.deleted_changesets {
			let relative = repository_relative_path(root, path, "remove a synced changeset")?;

			if !seen_deletions.insert(relative.clone()) {
				continue;
			}

			let absolute = root.join(&relative);

			if absolute.is_file() {
				deletion_targets.push((relative, absolute));
			}
		}
	}

	// Replay rendered changelog sections in chronological order (oldest -> newest).
	let mut changelog_buffers = BTreeMap::<PathBuf, (String, bool)>::new();
	for published in &releases {
		for entry in &published.record.changelogs {
			if entry.rendered.trim().is_empty() {
				continue;
			}

			let relative = repository_relative_path(root, &entry.path, "sync a changelog")?;

			// A prerelease can record notes that it never wrote to the changelog.
			// `updated_changelogs` lists such a file too; `changed_files` does not.
			if loaded.has_cohorts() && !release_changed_file(root, &published.record, &relative) {
				continue;
			}

			let absolute = root.join(&relative);
			let version = record_version_for_owner(&published.record, &entry.owner_id);
			let (current, dirty) = match changelog_buffers.remove(&relative) {
				Some(state) => state,
				None => (read_file_or_empty(&absolute)?, false),
			};

			if version
				.as_deref()
				.is_some_and(|version| changelog_contains_version(&current, version))
			{
				changelog_buffers.insert(relative, (current, dirty));
				continue;
			}

			let next = insert_changelog_section(&current, &entry.rendered, None);
			changelog_buffers.insert(relative, (next, true));
		}
	}

	let changelog_writes = changelog_buffers
		.into_iter()
		.filter(|(_, (_, dirty))| *dirty)
		.collect::<BTreeMap<_, _>>();

	let mut synced_record_writes = Vec::with_capacity(releases.len());
	for published in &releases {
		let relative = repository_relative_path(
			root,
			&published.record_path,
			"write a synced release record",
		)?;
		let mut synced_record = published.record.clone();
		synced_record.synced_from_commit = Some(published.commit.clone());
		let durable_record = monochange_core::cohort::CohortReleaseRecord {
			record: synced_record,
			cohort: published.cohort.clone(),
			handoff_changesets: published.handoff_changesets.clone(),
		};
		let serialized =
			crate::release_artifacts::serialize_durable_cohort_release_record(&durable_record)?;
		synced_record_writes.push((relative, serialized));
	}

	let mut manifest_writes = Vec::new();
	if matches!(mode, SyncMode::SemanticPr | SyncMode::MergePr) {
		for update in plan_synced_manifest_versions(root, loaded, &releases)? {
			let relative = repository_relative_path(root, &update.path, "sync a manifest")?;
			manifest_writes.push((relative, update));
		}
	}

	// The next release continues from these, so every mode brings them back.
	let mut counter_writes = Vec::new();
	let published_counters = PublishedCounters::from_records(
		&configuration.packages,
		releases.iter().map(|published| &published.record),
	);
	for (path, contents) in
		plan_published_counter_files(root, &configuration.packages, &published_counters)?
	{
		counter_writes.push((
			repository_relative_path(root, &path, "sync a counter file")?,
			contents,
		));
	}

	let mut handoff_writes = BTreeMap::new();
	let mut prerelease_state_writes = BTreeMap::new();
	if loaded.has_cohorts() {
		handoff_writes = plan_synced_handoffs(root, &releases).await?;
		prerelease_state_writes = plan_synced_prerelease_states(root, &releases).await?;
	}

	// Every path is now validated. Apply every other file, then write the
	// durable synced record last so a failure during the updates still retries
	// on the next sync run.
	for (relative, absolute) in deletion_targets {
		if !dry_run {
			fs::remove_file(&absolute).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to remove synced changeset {}: {error}",
					absolute.display()
				))
			})?;
		}

		deleted_changesets.push(relative.clone());
		changed_files_set.insert(relative);
	}

	for (relative, (content, _)) in changelog_writes {
		if !dry_run {
			let absolute = root.join(&relative);

			if let Some(parent) = absolute.parent() {
				fs::create_dir_all(parent).map_err(|error| {
					MonochangeError::Io(format!(
						"failed to create changelog directory {}: {error}",
						parent.display()
					))
				})?;
			}

			fs::write(&absolute, content).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to write synced changelog {}: {error}",
					absolute.display()
				))
			})?;
		}

		updated_changelogs.push(relative.clone());
		changed_files_set.insert(relative);
	}

	for (relative, update) in manifest_writes {
		if !dry_run {
			if let Some(parent) = update.path.parent() {
				fs::create_dir_all(parent).map_err(|error| {
					MonochangeError::Io(format!(
						"failed to create parent directory {}: {error}",
						parent.display()
					))
				})?;
			}

			fs::write(&update.path, &update.content).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to write synced manifest {}: {error}",
					update.path.display()
				))
			})?;
		}

		updated_manifests.push(relative.clone());
		changed_files_set.insert(relative);
	}

	let mut updated_counters = Vec::new();
	for (relative, contents) in counter_writes {
		if !dry_run {
			write_synced_file(root, &relative, &contents)?;
		}

		updated_counters.push(relative.clone());
		changed_files_set.insert(relative);
	}

	let mut created_handoff_changesets = Vec::new();
	for (relative, handoff) in handoff_writes {
		if !dry_run {
			write_synced_file(root, &relative, &handoff.contents)?;
		}

		created_handoff_changesets.push(relative.clone());
		changed_files_set.insert(relative);
	}

	let mut updated_prerelease_states = Vec::new();
	for (relative, contents) in prerelease_state_writes {
		if !dry_run {
			match contents {
				Some(contents) => write_synced_file(root, &relative, &contents)?,
				None => remove_synced_file(root, &relative)?,
			}
		}

		updated_prerelease_states.push(relative.clone());
		changed_files_set.insert(relative);
	}

	// The durable `synced_from_commit` marker is written only after manifest
	// operations succeed, so an interrupted semantic sync re-collects the same
	// tag and can finish the remaining manifest work on retry.
	for (relative, serialized) in synced_record_writes {
		if !dry_run {
			let absolute = root.join(&relative);

			if let Some(parent) = absolute.parent() {
				fs::create_dir_all(parent).map_err(|error| {
					MonochangeError::Io(format!(
						"failed to create release record dir {}: {error}",
						parent.display()
					))
				})?;
			}

			fs::write(&absolute, format!("{serialized}\n")).map_err(|error| {
				MonochangeError::Io(format!(
					"failed to write synced release record {}: {error}",
					absolute.display()
				))
			})?;
		}

		synced_record_paths.push(relative.clone());
		changed_files_set.insert(relative);
	}

	let mut synced_releases = Vec::new();
	if loaded.has_cohorts() {
		synced_releases.extend(releases.iter().map(|published| {
			SyncedCohortRelease {
				tag: sorted_tags
					.contains(&published.tag_name)
					.then(|| published.tag_name.clone()),
				cohort: published
					.cohort
					.clone()
					.unwrap_or_else(|| DEFAULT_COHORT_ID.to_string()),
				commit: published.commit.clone(),
			}
		}));
	}

	let synced_tags = releases
		.iter()
		.map(|published| published.tag_name.clone())
		.collect::<Vec<_>>();
	let synced_commits = releases
		.iter()
		.map(|published| published.commit.clone())
		.collect::<Vec<_>>();
	let cut_id = synced_tags.last().cloned();

	Ok(SyncReleaseReport {
		mode,
		status: if dry_run {
			"dry_run".to_string()
		} else {
			"completed".to_string()
		},
		dry_run,
		cut_id,
		synced_tags,
		synced_commits,
		deleted_changesets,
		updated_changelogs,
		synced_record_paths,
		updated_manifests,
		changed_files: changed_files_set.into_iter().collect(),
		updated_counters,
		releases: synced_releases,
		created_handoff_changesets,
		updated_prerelease_states,
	})
}

/// A handoff changeset that the next sync brings to the base branch.
#[derive(Debug)]
pub(crate) struct SyncedHandoff {
	/// Tag of the release that wrote the handoff.
	pub(crate) release: String,
	pub(crate) contents: String,
}

/// Plan the handoff changesets that the synced releases left for other cohorts.
///
/// Planning only reads handoffs from the base branch, so the sync is what makes
/// them pending. Handoffs that a collected release or a record on the base
/// branch consumed stay deleted.
pub(crate) async fn plan_synced_handoffs(
	root: &Path,
	releases: &[PublishedReleaseRecord],
) -> MonochangeResult<BTreeMap<PathBuf, SyncedHandoff>> {
	let mut writes = BTreeMap::new();

	if releases
		.iter()
		.all(|published| published.handoff_changesets.is_empty())
	{
		return Ok(writes);
	}

	let consumed = normalized_consumed_handoff_paths(
		root,
		&unsynced_consumed_changeset_paths(root, releases),
		&durable_consumed_changeset_paths_on_disk(root)?,
	);

	for published in releases {
		for raw_path in &published.handoff_changesets {
			let (relative, file_name) =
				validate_canonical_handoff_path(raw_path, &published.tag_name, &published.commit)?;

			if consumed.contains(&relative) {
				continue;
			}

			let contents = read_unsynced_handoff_blob(root, &published.commit, &relative).await?;
			validate_handoff_content_hash(&relative, &file_name, &contents)?;
			let absolute = root.join(&relative);

			if !absolute.is_file() {
				let release = published.tag_name.clone();
				writes.insert(relative, SyncedHandoff { release, contents });
				continue;
			}

			if read_file_or_empty(&absolute)? != contents {
				return Err(MonochangeError::Config(format!(
					"conflicting handoff changeset `{}`: working-tree file differs from blob recorded in unsynced release `{}` ({})",
					relative.display(),
					published.tag_name,
					crate::short_commit_sha(&published.commit),
				)));
			}
		}
	}

	Ok(writes)
}

/// Plan the prerelease state of every cohort whose synced releases changed it.
/// `None` removes the state of a series that ended.
///
/// The cohort's newest release decides, even when only an older one changed the
/// file: a stable release cut before the prerelease was synced has no state to
/// delete, but still ends the series.
async fn plan_synced_prerelease_states(
	root: &Path,
	releases: &[PublishedReleaseRecord],
) -> MonochangeResult<BTreeMap<PathBuf, Option<String>>> {
	let mut newest_releases = BTreeMap::new();
	let mut changed_states = BTreeSet::new();
	let mut writes = BTreeMap::new();

	for published in releases {
		let cohort = parse_cohort(published.cohort.as_deref().unwrap_or(DEFAULT_COHORT_ID))?;
		let relative = prerelease_state_relative_path(&cohort);

		if release_changed_file(root, &published.record, &relative) {
			changed_states.insert(relative.clone());
		}

		newest_releases.insert(relative, published);
	}

	for (relative, published) in newest_releases {
		if !changed_states.contains(&relative) || has_newer_record_on_disk(root, published) {
			continue;
		}

		repository_relative_path(root, &relative, "sync a prerelease state")?;
		let git_root = root.to_path_buf();
		let object = format!(
			"{}:{}",
			published.commit,
			relative.to_string_lossy().replace('\\', "/")
		);
		let contents =
			tokio::task::spawn_blocking(move || read_git_texts(&git_root, &[object], u64::MAX))
				.await
				.map_err(|error| {
					MonochangeError::Io(format!("failed to join git cat-file task: {error}"))
				})??
				.pop()
				.flatten();
		let absolute = root.join(&relative);
		let current = absolute
			.is_file()
			.then(|| read_file_or_empty(&absolute))
			.transpose()?;

		if contents != current {
			writes.insert(relative, contents);
		}
	}

	Ok(writes)
}

/// Whether the release commit changed `relative`. Joining `root` also matches
/// the absolute paths in older records.
fn release_changed_file(root: &Path, record: &ReleaseRecord, relative: &Path) -> bool {
	let path = root.join(relative);

	record
		.changed_files
		.iter()
		.any(|changed| root.join(changed) == path)
}

fn parse_cohort(id: &str) -> MonochangeResult<CohortSelector> {
	CohortSelector::parse(id).map_err(|error| MonochangeError::Config(error.to_string()))
}

/// Whether the base branch already has a later release record of the same
/// cohort, as when a release is tagged late. Its state must not come back.
fn has_newer_record_on_disk(root: &Path, published: &PublishedReleaseRecord) -> bool {
	#[derive(Deserialize)]
	struct RecordProjection {
		created_at: String,
		#[serde(default)]
		cohort: Option<String>,
	}

	fs::read_dir(root.join(".monochange/releases"))
		.into_iter()
		.flatten()
		.flatten()
		.filter_map(|entry| fs::read_to_string(entry.path().join("release.json")).ok())
		.filter_map(|text| serde_json::from_str::<RecordProjection>(&text).ok())
		.any(|record| {
			record.cohort == published.cohort && record.created_at > published.record.created_at
		})
}

fn write_synced_file(root: &Path, relative: &Path, contents: &str) -> MonochangeResult<()> {
	let absolute = root.join(relative);
	let write = || {
		if let Some(parent) = absolute.parent() {
			fs::create_dir_all(parent)?;
		}

		fs::write(&absolute, contents)
	};

	write().map_err(|error| {
		MonochangeError::Io(format!(
			"failed to write synced file {}: {error}",
			absolute.display()
		))
	})
}

fn remove_synced_file(root: &Path, relative: &Path) -> MonochangeResult<()> {
	let absolute = root.join(relative);

	fs::remove_file(&absolute).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to remove synced file {}: {error}",
			absolute.display()
		))
	})
}

/// Plan the version of every package, and of every group, that `releases`
/// published but that `packages` do not have yet.
///
/// The versions come from the release records. A newer version in `packages`
/// stays as it is, and versions that only live in tags are left out.
pub(crate) fn plan_published_versions(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	packages: &[PackageRecord],
	releases: &[PublishedReleaseRecord],
) -> ReleasePlan {
	let configuration = &loaded.configuration;
	// Resolve highest released version per target id / package id across coalesced releases.
	let mut target_versions = BTreeMap::<String, semver::Version>::new();
	for published in releases {
		for target in &published.record.release_targets {
			let Ok(version) = semver::Version::parse(&target.version) else {
				continue;
			};

			insert_higher_version(&mut target_versions, &target.id, &version);

			for member in &target.members {
				insert_higher_version(&mut target_versions, member, &version);
			}
		}

		for (id, version_str) in &published.record.versions {
			if let Ok(version) = semver::Version::parse(version_str) {
				insert_higher_version(&mut target_versions, id, &version);
			}
		}
	}

	let mut decisions = Vec::new();

	for package in packages {
		let config_id = package
			.metadata
			.get("config_id")
			.cloned()
			.unwrap_or_else(|| package.id.clone());
		let mut released_version = target_versions.get(&config_id);

		// Another cohort can own a release target with this package's name.
		if !loaded.has_cohorts() {
			released_version = released_version
				.or_else(|| target_versions.get(&package.name))
				.or_else(|| target_versions.get(&package.id));
		}

		let Some(released_version) = released_version else {
			continue;
		};

		// Skip packages opting into tag-only versions (e.g. versionless `0.0.0-dev`
		// packages mixed into a polyglot repo).
		if configuration
			.effective_release_identity(&config_id)
			.is_some_and(|identity| identity.version_source.reads_from_tags())
		{
			continue;
		}

		let needs_update = package
			.current_version
			.as_ref()
			.is_none_or(|current| released_version > current);

		if !needs_update {
			continue;
		}

		let group_id = configuration
			.groups
			.iter()
			.find(|group| group.packages.iter().any(|member| member == &config_id))
			.map(|group| group.id.clone());

		decisions.push(ReleaseDecision {
			package_id: package.id.clone(),
			trigger_type: "sync".to_string(),
			recommended_bump: BumpSeverity::Patch,
			planned_version: Some(released_version.clone()),
			group_id,
			reasons: vec![format!("sync published version {released_version}")],
			upstream_sources: Vec::new(),
			warnings: Vec::new(),
		});
	}

	let groups = configuration
		.groups
		.iter()
		.filter_map(|group| {
			let version = target_versions.get(&group.id)?;
			let is_outdated = decisions.iter().any(|decision| {
				decision.group_id.as_ref() == Some(&group.id)
					&& decision.planned_version.as_ref() == Some(version)
			});
			let has_newer_member = packages.iter().any(|package| {
				group
					.packages
					.iter()
					.any(|id| id == package_config_id(package))
					&& package.current_version.as_ref() > Some(version)
			});

			(is_outdated && !has_newer_member).then(|| {
				PlannedVersionGroup {
					group_id: group.id.clone(),
					display_name: group.id.clone(),
					// The decisions already name the members to update.
					members: Vec::new(),
					mismatch_detected: false,
					planned_version: Some(version.clone()),
					recommended_bump: BumpSeverity::Patch,
				}
			})
		})
		.collect();

	ReleasePlan {
		workspace_root: root.to_path_buf(),
		decisions,
		groups,
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	}
}

/// Collect the values that `releases` rendered into versioned files. The newest
/// release decides the date.
pub(crate) fn published_release_values(
	releases: &[PublishedReleaseRecord],
) -> ResolvedReleaseValues {
	let mut published = ResolvedReleaseValues::default();

	for release in releases {
		let values = values_from_record(&release.record);
		published.packages.extend(values.packages);

		published.label_inputs = values.label_inputs;

		// A release that declares no values does not record its date context. It
		// rendered with the context of a first release at that time.
		if published.label_inputs.is_empty()
			&& let Ok(created_at) = chrono::DateTime::parse_from_rfc3339(&release.record.created_at)
		{
			published.label_inputs = chain_label_inputs(
				None,
				release_timestamp_from_datetime(created_at.naive_utc()),
			);
		}
	}

	published
}

/// Plan manifest and configured versioned-file updates for any packages whose
/// released version in `releases` is newer than the current manifest version on
/// disk. Callers validate every returned path before applying any update.
fn plan_synced_manifest_versions(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	releases: &[PublishedReleaseRecord],
) -> MonochangeResult<Vec<FileUpdate>> {
	let configuration = &loaded.configuration;
	let discovery = discover_release_workspace(root, configuration)?;
	let plan = plan_published_versions(root, loaded, &discovery.packages, releases);

	// A release can raise constraints of packages whose version is only in tags.
	if plan.decisions.is_empty() && !loaded.has_cohorts() {
		return Ok(Vec::new());
	}

	let manifest_updates = if loaded.has_cohorts() {
		build_cohort_manifest_updates(root, loaded, &discovery, &plan, releases)?
	} else {
		let manifest_updates = build_manifest_updates_parallel(&discovery.packages, &plan)?;
		let dependency_sync_updates =
			build_dependency_sync_updates(root, &discovery, &plan, &manifest_updates)?;
		merge_file_updates(manifest_updates, dependency_sync_updates)
	};
	let versioned_file_updates = build_versioned_file_updates_with_base_updates(
		root,
		configuration,
		&discovery.packages,
		&plan,
		&manifest_updates,
		&published_release_values(releases),
	)?;
	let all_updates = merge_file_updates(manifest_updates, versioned_file_updates);

	Ok(all_updates)
}

/// Build the manifest updates of every released cohort in one pass.
///
/// Like the release itself, each cohort updates its own manifests, and those of
/// other cohorts only where a constraint excludes the new version. Updates to a
/// shared Cargo workspace root build on each other.
fn build_cohort_manifest_updates(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	discovery: &DiscoveryReport,
	plan: &ReleasePlan,
	releases: &[PublishedReleaseRecord],
) -> MonochangeResult<Vec<FileUpdate>> {
	let mut released_cohorts = Vec::new();
	let mut updates = Vec::new();

	for cohort in loaded.valid_concrete_cohort_ids() {
		let mut discovery = discovery.clone();
		discovery
			.packages
			.retain(|package| loaded.cohort_for_package(package_config_id(package)) == cohort);
		let mut plan = plan.clone();
		plan.decisions.retain(|decision| {
			discovery
				.packages
				.iter()
				.any(|package| package.id == decision.package_id)
		});

		if plan.decisions.is_empty() {
			continue;
		}

		let own_manifests = discovery
			.packages
			.iter()
			.map(|package| root.join(&package.manifest_path))
			.collect::<BTreeSet<_>>();
		updates.extend(
			build_manifest_updates_parallel(&discovery.packages, &plan)?
				.into_iter()
				.filter(|update| own_manifests.contains(&root.join(&update.path))),
		);
		released_cohorts.push((cohort, discovery, plan));
	}

	let workspace_updates =
		build_cargo_workspace_updates(root, &discovery.packages, plan, &updates)?;
	updates = merge_file_updates(updates, workspace_updates);
	let released_constraints =
		build_released_constraint_updates(root, loaded, discovery, releases, &updates)?;
	updates = merge_file_updates(updates, released_constraints);

	for (cohort, cohort_discovery, plan) in &released_cohorts {
		let cohort = parse_cohort(cohort)?;
		let state = load_prerelease_state(root, &cohort)?;
		let dependency_updates = build_dependency_sync_updates_for_configuration(
			root,
			&loaded.configuration,
			cohort_discovery,
			plan,
			&updates,
			true,
			state.as_ref(),
		)?;
		updates = merge_file_updates(updates, dependency_updates);
		let external =
			build_external_constraint_updates(root, loaded, discovery, plan, &cohort, &updates)?;
		updates = merge_file_updates(updates, external.updates);
	}

	// A package that inherits its version has nothing to change in its manifest.
	updates.retain(|update| {
		fs::read(root.join(&update.path)).map_or(true, |contents| contents != update.content)
	});

	Ok(updates)
}

/// Replay the constraints on other cohorts' packages that each release changed
/// in its own manifests.
///
/// The release commit is compared with its parent. A constraint that the base
/// branch changed since the release was cut stays as it is.
fn build_released_constraint_updates(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	discovery: &DiscoveryReport,
	releases: &[PublishedReleaseRecord],
	base_updates: &[FileUpdate],
) -> MonochangeResult<Vec<FileUpdate>> {
	let contents_by_path = text_contents_by_path(root, base_updates);
	let go_module_paths = workspace_go_module_paths(discovery);
	let cohort_of = |package: &PackageRecord| loaded.cohort_for_package(package_config_id(package));
	let mut updates = Vec::new();

	for package in &discovery.packages {
		let cohort = cohort_of(package);
		let external_names = discovery
			.packages
			.iter()
			.filter(|other| other.ecosystem == package.ecosystem && cohort_of(other) != cohort)
			.map(|other| other.name.clone())
			.collect::<BTreeSet<_>>();
		let relative = repository_relative_path(root, &package.manifest_path, "sync a manifest")?;
		let relative = relative.to_string_lossy().replace('\\', "/");
		// Oldest release first: its parent, then the release itself.
		let objects = releases
			.iter()
			.filter(|published| published.cohort.as_deref().unwrap_or(DEFAULT_COHORT_ID) == cohort)
			.flat_map(|PublishedReleaseRecord { commit, .. }| {
				[
					format!("{commit}^:{relative}"),
					format!("{commit}:{relative}"),
				]
			})
			.collect::<Vec<_>>();

		if external_names.is_empty() || objects.is_empty() {
			continue;
		}

		let path = root.join(&package.manifest_path);
		let contents = contents_by_path
			.get(&path)
			.cloned()
			.map_or_else(|| read_manifest(&path), Ok)?;
		let constraints = |contents: &str| {
			dependency_constraints(
				contents,
				package.ecosystem,
				&external_names,
				&go_module_paths,
			)
			.map_err(|error| sync_context_error("detect", package.ecosystem, &path, &error))
		};
		let current = constraints(&contents)?;
		let mut replayed = BTreeMap::<String, BTreeSet<String>>::new();

		for texts in read_git_texts(root, &objects, u64::MAX)?.chunks_exact(2) {
			let [Some(before), Some(after)] = texts else {
				continue;
			};
			let before = constraints(before)?;

			for (name, released) in constraints(after)? {
				let previous = before.get(&name);
				let changed = previous.is_some_and(|previous| *previous != released);

				// A later release can start from `main` or from the earlier one.
				if changed && (current.get(&name) == previous || replayed.get(&name) == previous) {
					replayed.insert(name, released);
				}
			}
		}

		// A release writes the same constraint in every section.
		let changes = replayed
			.into_iter()
			.filter(|(_, released)| released.len() == 1)
			.flat_map(|(name, released)| {
				released.into_iter().map(move |new_value| {
					DependencySyncChange {
						dependency_name: name.clone(),
						section: String::new(),
						old_value: String::new(),
						new_value,
					}
				})
			})
			.collect::<Vec<_>>();

		if !changes.is_empty() {
			let content = apply_sync_changes(&contents, &changes, package.ecosystem)?.into_bytes();
			updates.push(FileUpdate { path, content });
		}
	}

	Ok(updates)
}

fn insert_higher_version(
	map: &mut BTreeMap<String, semver::Version>,
	key: &str,
	candidate: &semver::Version,
) {
	match map.get(key) {
		Some(existing) if existing >= candidate => {}
		_ => {
			map.insert(key.to_string(), candidate.clone());
		}
	}
}

/// Longest sync title in bytes. GitHub allows 256 characters, and GitLab, Gitea,
/// and Forgejo allow 255.
const MAX_SYNC_TITLE_BYTES: usize = 255;

/// Render the sync title with every label in place of the cut id, so a title for
/// one release is the same as without cohorts.
///
/// When the title is too long, it keeps the first labels that fit and counts the
/// others. The request body always lists all of them.
fn render_cohort_sync_title(template: &str, base: &str, labels: &[String]) -> String {
	let render = |shown: usize| {
		let list = |labels: &[String]| {
			let list = labels
				.iter()
				.take(shown)
				.map(String::as_str)
				.collect::<Vec<_>>()
				.join(", ");

			if shown < labels.len() {
				return format!("{list} and {} more", labels.len() - shown);
			}

			list
		};
		let versions = labels
			.iter()
			.map(|label| label.strip_prefix('v').unwrap_or(label).to_string())
			.collect::<Vec<_>>();

		render_cut_or_sync_title(template, &list(labels), base, Some(&list(&versions)))
	};

	(2..=labels.len())
		.rev()
		.map(render)
		.find(|title| title.len() <= MAX_SYNC_TITLE_BYTES)
		.unwrap_or_else(|| render(1))
}

/// Build the [`SourceChangeRequest`] for `OpenSyncRequest`.
#[must_use]
pub(crate) fn build_sync_change_request(
	source: &SourceConfiguration,
	report: &SyncReleaseReport,
) -> SourceChangeRequest {
	let sync = &source.pull_requests.sync;
	let base = &source.pull_requests.base;
	let labels = report.release_labels();
	let title = if report.releases.is_empty() {
		let cut_id = report.cut_id.as_deref().unwrap_or("release");
		render_cut_or_sync_title(&sync.title, cut_id, base, None)
	} else {
		render_cohort_sync_title(&sync.title, base, &labels)
	};
	let mut body_lines = vec![
		format!(
			"Synchronizes published release bookkeeping for {} onto `{base}`.",
			labels
				.iter()
				.map(|label| format!("`{label}`"))
				.collect::<Vec<_>>()
				.join(", "),
		),
		String::new(),
		format!("- Sync mode: `{}`", sync_mode_label(report.mode)),
		format!("- Deleted changesets: {}", report.deleted_changesets.len()),
		format!("- Updated changelogs: {}", report.updated_changelogs.len()),
		format!(
			"- Synced release records: {}",
			report.synced_record_paths.len()
		),
		format!("- Updated manifests: {}", report.updated_manifests.len()),
	];

	if !report.updated_counters.is_empty() {
		body_lines.push(format!(
			"- Updated counter files: {}",
			report.updated_counters.len()
		));
	}

	if !report.releases.is_empty() {
		body_lines.extend([
			format!(
				"- Created handoff changesets: {}",
				report.created_handoff_changesets.len()
			),
			format!(
				"- Updated prerelease states: {}",
				report.updated_prerelease_states.len()
			),
			"- Synced releases:".to_string(),
		]);
		body_lines.extend(report.releases.iter().map(|release| {
			format!(
				"  - `{}` (cohort `{}`, commit `{}`)",
				release.label(),
				release.cohort,
				crate::short_commit_sha(&release.commit),
			)
		}));
	} else if !report.synced_commits.is_empty() {
		body_lines.push(format!(
			"- Tagged release commits: {}",
			report
				.synced_commits
				.iter()
				.map(|commit| format!("`{}`", crate::short_commit_sha(commit)))
				.collect::<Vec<_>>()
				.join(", ")
		));
	}

	let body = body_lines.join("\n");

	SourceChangeRequest {
		provider: source.provider,
		repository: format!("{}/{}", source.owner, source.repo),
		owner: source.owner.clone(),
		repo: source.repo.clone(),
		base_branch: source.pull_requests.base.clone(),
		head_branch: sync.branch.clone(),
		title: title.clone(),
		body: body.clone(),
		labels: sync.labels.clone(),
		auto_merge: sync.auto_merge,
		commit_message: CommitMessage {
			subject: title,
			body: Some(body),
		},
		body_truncation: None,
	}
}

/// Commit synced bookkeeping locally, creating a multi-parent bridge commit
/// `(HEAD, C_rel_1, ...)` when `report.mode == SyncMode::MergePr`.
pub(crate) async fn commit_sync_release_local(
	root: &Path,
	report: &SyncReleaseReport,
	message: &CommitMessage,
	no_verify: bool,
	stage_all: bool,
) -> MonochangeResult<String> {
	for path in &report.changed_files {
		repository_relative_path(root, path, "stage a synced release path")?;
	}

	if stage_all {
		git_stage_all(root).await?;
	} else {
		git_stage_paths(root, &report.changed_files).await?;
	}

	if report.mode == SyncMode::MergePr && !report.synced_commits.is_empty() {
		let head = git_head_commit(root).await?;
		let mut parents = Vec::with_capacity(1 + report.synced_commits.len());
		parents.push(head.as_str());

		for commit in &report.synced_commits {
			parents.push(commit.as_str());
		}

		return git_create_bridge_commit(root, &parents, message).await;
	}

	git_commit_paths(root, message, no_verify).await?;
	git_head_commit(root).await
}

/// Render a [`SyncReleaseReport`] in text, markdown, or JSON format.
pub(crate) fn render_sync_release_report(
	report: &SyncReleaseReport,
	format: OutputFormat,
) -> MonochangeResult<String> {
	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(report, "sync release report")
		}
		OutputFormat::Text | OutputFormat::Markdown => {
			let mut lines = vec![format!(
				"Sync release ({}, mode: {}): {}",
				report.status,
				sync_mode_label(report.mode),
				if report.synced_tags.is_empty() {
					"none".to_string()
				} else {
					report.release_labels().join(", ")
				}
			)];
			lines.push(format!(
				"- deleted changesets: {}",
				report.deleted_changesets.len()
			));
			lines.push(format!(
				"- updated changelogs: {}",
				report.updated_changelogs.len()
			));
			lines.push(format!(
				"- synced release records: {}",
				report.synced_record_paths.len()
			));
			lines.push(format!(
				"- updated manifests: {}",
				report.updated_manifests.len()
			));

			if !report.updated_counters.is_empty() {
				lines.push(format!(
					"- updated counter files: {}",
					report.updated_counters.len()
				));
			}

			if !report.releases.is_empty() {
				lines.push(format!(
					"- created handoff changesets: {}",
					report.created_handoff_changesets.len()
				));
				lines.push(format!(
					"- updated prerelease states: {}",
					report.updated_prerelease_states.len()
				));
				lines.extend(report.releases.iter().map(|release| {
					format!(
						"- release: {} (cohort {}, commit {})",
						release.label(),
						release.cohort,
						crate::short_commit_sha(&release.commit),
					)
				}));
			}

			Ok(lines.join("\n"))
		}
	}
}

fn sync_mode_label(mode: SyncMode) -> &'static str {
	match mode {
		SyncMode::BookkeepingOnly => "bookkeeping_only",
		SyncMode::MergePr => "merge_pr",
		SyncMode::None => "none",
		_ => "semantic_pr",
	}
}

fn record_version_for_owner(record: &ReleaseRecord, owner_id: &str) -> Option<String> {
	record
		.release_targets
		.iter()
		.find(|target| target.id == owner_id)
		.map(|target| target.version.clone())
		.or_else(|| record.versions.get(owner_id).cloned())
		.or_else(|| record.version.clone())
}

/// Resolve a record-derived path to a repository-relative path.
///
/// Release records written by older monochange versions may store absolute
/// paths under the workspace root. Both layouts are honored; anything outside
/// the repository, including paths that escape through `..` or a symbolic
/// link, is rejected before callers read, remove, write, or stage it.
fn repository_relative_path(root: &Path, path: &Path, action: &str) -> MonochangeResult<PathBuf> {
	if path.as_os_str().is_empty() {
		return Err(outside_repository_error(root, path, action));
	}

	let relative = if path.is_absolute() {
		if let Ok(relative) = path.strip_prefix(root) {
			relative.to_path_buf()
		} else if let Some(relative) = relative_to_root(root, path) {
			relative
		} else {
			return Err(outside_repository_error(root, path, action));
		}
	} else {
		path.to_path_buf()
	};

	let has_only_normal_components = relative
		.components()
		.all(|component| matches!(component, Component::Normal(_) | Component::CurDir));

	if relative.as_os_str().is_empty() || !has_only_normal_components {
		return Err(outside_repository_error(root, path, action));
	}

	ensure_no_symlink_escapes_root(root, &relative, path, action)?;
	Ok(relative)
}

fn outside_repository_error(root: &Path, path: &Path, action: &str) -> MonochangeError {
	MonochangeError::Config(format!(
		"refusing to {action} `{}` because it is outside repository root `{}`",
		path.display(),
		root.display()
	))
}

/// Reject a path when any existing component below `root` is a symbolic link
/// that resolves outside the canonical repository root.
fn ensure_no_symlink_escapes_root(
	root: &Path,
	relative: &Path,
	original: &Path,
	action: &str,
) -> MonochangeResult<()> {
	let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
	let mut current = root.to_path_buf();

	for component in relative.components() {
		let Component::Normal(name) = component else {
			continue;
		};

		current.push(name);

		match fs::symlink_metadata(&current) {
			Ok(metadata) if metadata.file_type().is_symlink() => {
				let resolved = fs::canonicalize(&current).map_err(|error| {
					MonochangeError::Config(format!(
						"refusing to {action} `{}` because symbolic link `{}` does not resolve inside repository root `{}`: {error}",
						original.display(),
						current.display(),
						root.display()
					))
				})?;

				if !resolved.starts_with(&canonical_root) {
					return Err(MonochangeError::Config(format!(
						"refusing to {action} `{}` because symbolic link `{}` resolves outside repository root `{}`",
						original.display(),
						current.display(),
						root.display()
					)));
				}

				current = resolved;
			}
			Ok(_) => {}
			Err(error)
				if matches!(
					error.kind(),
					std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
				) =>
			{
				break;
			}
			Err(error) => {
				return Err(MonochangeError::Io(format!(
					"failed to inspect repository path {}: {error}",
					current.display()
				)));
			}
		}
	}

	Ok(())
}

fn read_file_or_empty(path: &Path) -> MonochangeResult<String> {
	if !path.is_file() {
		return Ok(String::new());
	}

	fs::read_to_string(path)
		.map_err(|error| MonochangeError::Io(format!("failed to read {}: {error}", path.display())))
}

#[cfg(test)]
#[path = "__tests__/release_cut_tests.rs"]
mod tests;
