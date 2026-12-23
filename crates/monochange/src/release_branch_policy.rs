use std::fmt::Write as _;
use std::path::Path;

use glob::Pattern;
use monochange_config::LoadedWorkspaceConfiguration;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PrereleaseConfiguration;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ReleaseRecord;
use monochange_core::SourceConfiguration;
use monochange_core::cohort::CohortSelector;
use monochange_core::release_record_tag_names;
use monochange_hosting::cut::resolve_cohort_cut_branches;
use monochange_hosting::cut::resolve_cut_branches;
use serde::Serialize;

use crate::cohort;
use crate::git_support;
use crate::release_artifacts::build_release_manifest_from_record;
use crate::release_record::discover_release_record_at_commit_any_cohort;

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct ReleaseBranchVerificationReport {
	pub ref_name: String,
	pub commit: String,
	pub allowed_branches: Vec<String>,
	pub matched_branch: String,
}

pub(crate) async fn verify_release_ref_for_tags(
	root: &Path,
	source: Option<&SourceConfiguration>,
	prerelease: &PrereleaseConfiguration,
	ref_name: &str,
) -> MonochangeResult<Option<ReleaseBranchVerificationReport>> {
	let Some(source) = source else {
		return Ok(None);
	};

	if !source.releases.enforce_for_tags {
		return Ok(None);
	}

	let policy = effective_release_branch_policy(&source.releases, prerelease);
	verify_release_ref(root, &policy, ref_name).await.map(Some)
}

pub(crate) fn is_configured_cohort(
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> bool {
	if !loaded_cohorts.has_cohorts() {
		return cohort.is_default();
	}

	match cohort.as_named() {
		None => true,
		Some(id) => {
			loaded_cohorts
				.cohorts
				.iter()
				.any(|definition| definition.id == id)
		}
	}
}

pub(crate) fn validate_configured_cohort(
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> MonochangeResult<()> {
	if is_configured_cohort(loaded_cohorts, cohort) {
		return Ok(());
	}

	if !loaded_cohorts.has_cohorts() {
		return Err(MonochangeError::Config(format!(
			"unknown release cohort `{cohort}`: this workspace does not declare any release cohorts"
		)));
	}

	let valid_list = loaded_cohorts.valid_concrete_cohort_ids().join(", ");
	Err(MonochangeError::Config(format!(
		"unknown release cohort `{cohort}`; configured cohorts are: {valid_list}"
	)))
}

pub(crate) fn parse_configured_record_cohort(
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	raw_cohort: Option<&str>,
) -> MonochangeResult<CohortSelector> {
	let cohort = match raw_cohort {
		None => CohortSelector::Default,
		Some(raw) => {
			CohortSelector::named(raw).map_err(|error| {
				MonochangeError::Config(format!("invalid release record cohort: {error}"))
			})?
		}
	};

	validate_configured_cohort(loaded_cohorts, &cohort)?;
	Ok(cohort)
}

pub(crate) async fn verify_release_ref_for_publish(
	root: &Path,
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	expected_cohort: Option<&CohortSelector>,
	prerelease: &PrereleaseConfiguration,
	ref_name: &str,
) -> MonochangeResult<Option<ReleaseBranchVerificationReport>> {
	if let Some(cohort) = expected_cohort {
		validate_configured_cohort(loaded_cohorts, cohort)?;
	}

	let Some(source) = loaded_cohorts.configuration.source.as_ref() else {
		return Ok(None);
	};

	if !source.releases.enforce_for_publish {
		return Ok(None);
	}

	let policy = effective_release_branch_policy(&source.releases, prerelease);
	match verify_release_ref(root, &policy, ref_name).await {
		Ok(report) => Ok(Some(report)),
		Err(primary_error)
			if loaded_cohorts.has_cohorts()
				|| (source.pull_requests.strategy.is_cut()
					&& matches!(
						source.pull_requests.cut.retention,
						monochange_core::CutBranchRetention::Delete
					)) =>
		{
			if let Some(report) = verify_deleted_cut_branch_parent(
				root,
				loaded_cohorts,
				source,
				expected_cohort,
				&policy,
				ref_name,
			)
			.await?
			{
				return Ok(Some(report));
			}

			Err(primary_error)
		}
		Err(error) => Err(error),
	}
}

/// Require an explicit `PublishPackages` ref to select the current checkout
/// before a real publish. `from` selects the release record only and never
/// checks out source, so a historical ref on a newer checkout must fail closed
/// instead of combining that record with the current working-tree manifests.
pub(crate) async fn verify_explicit_publish_from_matches_checkout(
	root: &Path,
	from: &str,
) -> MonochangeResult<()> {
	let selected_commit = git_support::resolve_git_commit_ref(root, from).await?;
	let head_commit = git_support::resolve_git_commit_ref(root, "HEAD").await?;

	if selected_commit != head_commit {
		return Err(MonochangeError::Config(format!(
			"cannot run a real publish with explicit `from = \"{from}\"`: it selects commit {} while the current checkout is at {}; `from` selects the release record and does not check out source. Check out the selected revision first, omit `from` to publish from HEAD, or use `--dry-run` to preview the historical release.",
			crate::short_commit_sha(&selected_commit),
			crate::short_commit_sha(&head_commit),
		)));
	}

	Ok(())
}

fn resolve_deleted_cut_target(
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	source: &SourceConfiguration,
	expected_cohort: Option<&CohortSelector>,
	raw_record_cohort: Option<&str>,
) -> Option<(CohortSelector, SourceConfiguration, bool)> {
	if loaded_cohorts.has_cohorts() {
		let record_cohort =
			parse_configured_record_cohort(loaded_cohorts, raw_record_cohort).ok()?;
		if let Some(expected) = expected_cohort
			&& expected != &record_cohort
		{
			return None;
		}
		let effective_source = cohort::effective_source(loaded_cohorts, &record_cohort)?;
		return Some((record_cohort, effective_source, true));
	}

	if raw_record_cohort.is_some() || expected_cohort.is_some_and(|cohort| !cohort.is_default()) {
		return None;
	}

	Some((CohortSelector::Default, source.clone(), false))
}

async fn verify_cut_base_commit_ancestry(
	root: &Path,
	record: &ReleaseRecord,
	commit: &str,
	base_branch: &String,
) -> MonochangeResult<bool> {
	let Some(recorded_cut_base) = record.cut_base_commit.as_deref() else {
		return Ok(false);
	};
	let Ok(cut_base_commit) = git_support::resolve_git_commit_ref(root, recorded_cut_base).await
	else {
		return Ok(false);
	};
	if cut_base_commit == commit
		|| !git_support::git_is_ancestor(root, &cut_base_commit, commit).await?
	{
		return Ok(false);
	}

	let base_refs = candidate_release_branch_refs(root, std::slice::from_ref(base_branch)).await?;
	for branch_ref in &base_refs {
		if git_support::git_is_ancestor(root, &cut_base_commit, &branch_ref.ref_name).await? {
			return Ok(true);
		}
	}

	Ok(false)
}

/// Verify that `ref_name` directly carries an unambiguous, non-sync cut
/// release record attributable to `cohort` and `expected_cut_base_branch`
/// before a real configured-cohort `PublishRelease` deletes a cut branch.
pub(crate) async fn verify_cut_cleanup_evidence_for_cohort(
	root: &Path,
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	expected_cut_base_branch: &str,
	ref_name: &str,
) -> MonochangeResult<bool> {
	let Ok(commit) = git_support::resolve_git_commit_ref(root, ref_name).await else {
		return Ok(false);
	};
	let Ok(Some(discovery)) =
		discover_release_record_at_commit_any_cohort(root, ref_name, &commit).await
	else {
		return Ok(false);
	};

	let record = &discovery.record.record;
	if record.synced_from_commit.is_some() {
		return Ok(false);
	}

	let Ok(record_cohort) =
		parse_configured_record_cohort(loaded_cohorts, discovery.record.cohort.as_deref())
	else {
		return Ok(false);
	};
	if &record_cohort != cohort {
		return Ok(false);
	}

	if !verify_cut_base_commit_ancestry(root, record, &commit, &source.pull_requests.base).await? {
		return Ok(false);
	}

	let record_manifest = build_release_manifest_from_record(record);
	let Ok(cut) = resolve_cohort_cut_branches(source, &record_manifest, cohort) else {
		return Ok(false);
	};

	Ok(cut.cut_base_branch == expected_cut_base_branch)
}

/// When a temporary cut branch (`release/vX.Y.Z` or `release/<cohort>/...`)
/// has already been deleted after publishing (`retention = "delete"`), a manual
/// publish retry against the release tag still passes only when the commit's
/// own release metadata proves it was the published cut:
///
/// - a single non-sync release record exists at exactly this commit for a
///   configured cohort (matching `expected_cohort` when supplied) whose
///   effective pull request strategy is `cut` with `retention = "delete"`, and
///   declares a release tag that points at this same commit;
/// - the recorded `cut_base_commit` is a strict ancestor of the release commit
///   and is reachable from `[source.pull_requests].base`;
/// - the cut branch derived from the cohort's effective `cut.branch_template`
///   matches one of the configured `[source.releases].branches` patterns.
///
/// Anything else fails closed so the primary branch-policy rejection stands.
async fn verify_deleted_cut_branch_parent(
	root: &Path,
	loaded_cohorts: &LoadedWorkspaceConfiguration,
	source: &SourceConfiguration,
	expected_cohort: Option<&CohortSelector>,
	policy: &ProviderReleaseSettings,
	ref_name: &str,
) -> MonochangeResult<Option<ReleaseBranchVerificationReport>> {
	let patterns = compile_release_branch_patterns(&policy.branches)?;
	let commit = git_support::resolve_git_commit_ref(root, ref_name).await?;
	let Ok(Some(discovery)) =
		discover_release_record_at_commit_any_cohort(root, ref_name, &commit).await
	else {
		return Ok(None);
	};

	let record = &discovery.record.record;
	if record.synced_from_commit.is_some() {
		return Ok(None);
	}

	let Some((record_cohort, effective_source, use_cohort_cut_branches)) =
		resolve_deleted_cut_target(
			loaded_cohorts,
			source,
			expected_cohort,
			discovery.record.cohort.as_deref(),
		)
	else {
		return Ok(None);
	};

	if !effective_source.pull_requests.strategy.is_cut()
		|| effective_source.pull_requests.cut.retention
			!= monochange_core::CutBranchRetention::Delete
	{
		return Ok(None);
	}

	if !release_record_is_published_at(root, record, &commit).await? {
		return Ok(None);
	}

	if !verify_cut_base_commit_ancestry(root, record, &commit, &effective_source.pull_requests.base)
		.await?
	{
		return Ok(None);
	}

	let cut_manifest = build_release_manifest_from_record(record);
	let cut = if use_cohort_cut_branches {
		resolve_cohort_cut_branches(&effective_source, &cut_manifest, &record_cohort)?
	} else {
		resolve_cut_branches(&effective_source, &cut_manifest)
	};

	if cut.cut_base_branch.is_empty()
		|| !branch_matches(&patterns, &cut.cut_base_branch, &cut.cut_base_branch)
	{
		return Ok(None);
	}

	Ok(Some(ReleaseBranchVerificationReport {
		ref_name: ref_name.to_string(),
		commit,
		allowed_branches: policy.branches.clone(),
		matched_branch: format!("{} (deleted cut branch)", cut.cut_base_branch),
	}))
}

/// Whether a release tag declared by `record` resolves to exactly `commit`.
async fn release_record_is_published_at(
	root: &Path,
	record: &ReleaseRecord,
	commit: &str,
) -> MonochangeResult<bool> {
	let mut published = false;

	for tag_name in release_record_tag_names(record) {
		let Ok(tag_commit) = git_support::resolve_git_tag_commit(root, &tag_name).await else {
			continue;
		};

		if tag_commit != commit {
			return Ok(false);
		}

		published = true;
	}

	Ok(published)
}

pub(crate) async fn verify_release_ref_for_commit(
	root: &Path,
	source: Option<&SourceConfiguration>,
	ref_name: &str,
) -> MonochangeResult<Option<ReleaseBranchVerificationReport>> {
	let Some(source) = source else {
		return Ok(None);
	};

	if !source.releases.enforce_for_commit {
		return Ok(None);
	}

	verify_release_ref(root, &source.releases, ref_name)
		.await
		.map(Some)
}

/// Build a `PrereleaseConfiguration` view suitable for branch-policy checks.
///
/// When workspace-wide `[prerelease]` is enabled, its branch override replaces
/// `[source.releases].branches` (existing behavior). When only selective
/// package/group prereleases are enabled and declare `branches`, those patterns
/// are unioned with `[source.releases].branches` so both stable and prerelease
/// branches are accepted.
pub(crate) fn effective_prerelease_for_branch_policy(
	configuration: &monochange_core::WorkspaceConfiguration,
) -> PrereleaseConfiguration {
	if configuration.prerelease.enabled {
		return configuration.prerelease.clone();
	}
	let extra_branches = configuration.active_prerelease_branches();
	if extra_branches.is_empty() {
		return configuration.prerelease.clone();
	}
	let mut merged = configuration
		.source
		.as_ref()
		.map(|source| source.releases.branches.clone())
		.unwrap_or_default();
	for branch in extra_branches {
		if !merged.contains(&branch) {
			merged.push(branch);
		}
	}
	PrereleaseConfiguration {
		enabled: true,
		branches: merged,
		..configuration.prerelease.clone()
	}
}

fn effective_release_branch_policy(
	stable: &ProviderReleaseSettings,
	prerelease: &PrereleaseConfiguration,
) -> ProviderReleaseSettings {
	let mut policy = stable.clone();

	if prerelease.enabled && !prerelease.branches.is_empty() {
		policy.branches.clone_from(&prerelease.branches);
	}

	policy
}

pub(crate) async fn verify_release_ref(
	root: &Path,
	policy: &ProviderReleaseSettings,
	ref_name: &str,
) -> MonochangeResult<ReleaseBranchVerificationReport> {
	if policy.branches.is_empty() {
		return Err(MonochangeError::Config(
			"[source.releases].branches must contain at least one release branch pattern"
				.to_string(),
		));
	}

	let commit = git_support::resolve_git_commit_ref(root, ref_name).await?;
	let branch_refs = candidate_release_branch_refs(root, &policy.branches).await?;
	let containing_refs = git_support::run_git_capture(
		root,
		&[
			"for-each-ref",
			"--contains",
			&commit,
			"--format=%(refname)",
			"refs/heads",
			"refs/remotes",
		],
		"failed to list branches containing release commit",
	)
	.await?
	.lines()
	.map(str::to_string)
	.collect::<std::collections::HashSet<_>>();

	for branch_ref in &branch_refs {
		if containing_refs.contains(&branch_ref.ref_name) {
			return Ok(ReleaseBranchVerificationReport {
				ref_name: ref_name.to_string(),
				commit,
				allowed_branches: policy.branches.clone(),
				matched_branch: branch_ref.display_name.clone(),
			});
		}
	}

	let mut message = String::new();
	let _ = write!(
		message,
		"release ref `{ref_name}` resolves to commit {}, which is not reachable from any configured release branch pattern [",
		crate::short_commit_sha(&commit)
	);
	write_comma_separated(&mut message, policy.branches.iter().map(String::as_str));
	message.push_str("]; matching branch refs: ");
	write_branch_ref_names(&mut message, &branch_refs);

	Err(MonochangeError::Config(message))
}

fn write_branch_ref_names(output: &mut String, branch_refs: &[BranchRef]) {
	if branch_refs.is_empty() {
		output.push_str("none found");

		return;
	}

	write_comma_separated(
		output,
		branch_refs
			.iter()
			.map(|branch| branch.display_name.as_str()),
	);
}

fn write_comma_separated<'a>(output: &mut String, values: impl IntoIterator<Item = &'a str>) {
	let mut is_first = true;

	for value in values {
		if is_first {
			is_first = false;
		} else {
			output.push_str(", ");
		}

		output.push_str(value);
	}
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct BranchRef {
	ref_name: String,
	display_name: String,
}

async fn candidate_release_branch_refs(
	root: &Path,
	patterns: &[String],
) -> MonochangeResult<Vec<BranchRef>> {
	let compiled = compile_release_branch_patterns(patterns)?;

	let output = git_support::run_git_capture(
		root,
		&[
			"for-each-ref",
			"--format=%(refname)",
			"refs/heads",
			"refs/remotes",
		],
		"failed to list git branches for release branch verification",
	)
	.await?;

	let mut branches = Vec::new();

	for (ref_name, display_name) in output
		.lines()
		.filter(|line| !line.trim().is_empty())
		.filter_map(|ref_name| {
			display_branch_name(ref_name).map(|display_name| (ref_name, display_name))
		}) {
		if branch_matches(&compiled, ref_name, &display_name) {
			branches.push(BranchRef {
				ref_name: ref_name.to_string(),
				display_name,
			});
		}
	}

	Ok(branches)
}

fn compile_release_branch_patterns(patterns: &[String]) -> MonochangeResult<Vec<Pattern>> {
	patterns
		.iter()
		.map(|pattern| {
			Pattern::new(pattern).map_err(|error| {
				MonochangeError::Config(format!(
					"invalid [source.releases].branches pattern `{pattern}`: {error}"
				))
			})
		})
		.collect()
}

fn display_branch_name(ref_name: &str) -> Option<String> {
	if let Some(local) = ref_name.strip_prefix("refs/heads/") {
		return Some(local.to_string());
	}

	let remote = ref_name.strip_prefix("refs/remotes/")?;

	if remote.ends_with("/HEAD") {
		return None;
	}

	Some(remote.to_string())
}

fn branch_matches(patterns: &[Pattern], ref_name: &str, display_name: &str) -> bool {
	let remote_stripped = display_name.split_once('/').map(|(_, branch)| branch);
	patterns.iter().any(|pattern| {
		pattern.matches(display_name)
			|| remote_stripped.is_some_and(|branch| pattern.matches(branch))
			|| pattern.matches(ref_name)
	})
}

#[cfg(test)]
#[path = "__tests__/release_branch_policy_tests.rs"]
mod tests;
