use std::collections::BTreeMap;
use std::path::Path;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ReleaseRecordDiscovery;
use monochange_core::RetargetOperation;
use monochange_core::RetargetPlan;
use monochange_core::RetargetProviderOperation;
use monochange_core::RetargetProviderResult;
use monochange_core::RetargetResult;
use monochange_core::RetargetTagResult;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::cohort::CohortReleaseRecord;
use monochange_core::cohort::CohortReleaseRecordDiscovery;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::parse_cohort_release_record_json;
use monochange_core::release_record_release_tag_names;
use monochange_core::release_record_tag_names;
use serde::Serialize;

use crate::OutputFormat;
use crate::git_support::find_first_parent_release_record_commits;
use crate::git_support::find_first_parent_release_record_commits_limited;
use crate::git_support::first_parent_commit_distance;
use crate::git_support::git_is_ancestor;
use crate::git_support::load_tag_commit_map;
use crate::git_support::push_git_tags;
use crate::git_support::push_git_tags_without_force;
use crate::git_support::read_git_file_at_commit;
use crate::git_support::resolve_git_commit_ref;
use crate::git_support::resolve_git_tag_commit;
use crate::git_support::update_git_tags_batch;
use crate::hosted_sources;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;

pub(crate) async fn render_release_record_discovery(
	root: &Path,
	from: &str,
	format: OutputFormat,
) -> MonochangeResult<String> {
	let discovery = discover_newest_release_record(root, from).await?;

	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(&discovery, "release record discovery")
		}
		OutputFormat::Markdown | OutputFormat::Text => {
			Ok(text_release_record_discovery(&discovery.into_legacy()))
		}
	}
}

#[tracing::instrument(skip_all, fields(from))]
/// Discover the durable release record associated with a tag or commit-ish for
/// the default cohort.
///
/// The lookup resolves `from`, walks first-parent ancestry, and returns the
/// newest commit containing a `.monochange/releases/<id>/release.json` record
/// for the default cohort (a record with no `cohort` field).
pub async fn discover_release_record(
	root: &Path,
	from: &str,
) -> MonochangeResult<ReleaseRecordDiscovery> {
	discover_release_record_for_cohort(root, from, &CohortSelector::Default)
		.await
		.map(CohortReleaseRecordDiscovery::into_legacy)
}

#[tracing::instrument(skip_all, fields(from, cohort = %cohort))]
/// Discover the durable release record associated with a tag or commit-ish for
/// `cohort`.
///
/// The lookup resolves `from`, walks first-parent ancestry, reads every
/// `.monochange/releases/<id>/release.json` file in each candidate commit, and
/// returns the first commit containing a record matching `cohort`, preserving
/// its cohort metadata (`cohort`, `handoff_changesets`).
///
/// # Errors
///
/// Returns an error if `from` cannot be resolved, if a candidate commit holds
/// more than one conflicting record matching `cohort` (coalesced sync commits
/// whose matching records all carry distinct non-empty `synced_from_commit`
/// SHAs resolve deterministically to the first git path in cohort scope), if a
/// record uses an unsupported schema version, or if no matching record exists
/// in first-parent ancestry.
pub async fn discover_release_record_for_cohort(
	root: &Path,
	from: &str,
	cohort: &CohortSelector,
) -> MonochangeResult<CohortReleaseRecordDiscovery> {
	discover_release_record_in_scope(root, from, Some(cohort)).await
}

/// Discover the newest durable release record associated with a tag or
/// commit-ish, whichever cohort produced it.
///
/// Tagging and publishing act on the release that was just merged, so the
/// record itself names the cohort. Workspaces without release cohorts only hold
/// default-cohort records and resolve exactly as [`discover_release_record`]. A
/// commit that also holds named-cohort records resolves to its default-cohort
/// record.
///
/// # Errors
///
/// Returns the same errors as [`discover_release_record_for_cohort`], and an
/// error when one commit holds release records for several named cohorts and
/// none for the default cohort.
pub(crate) async fn discover_newest_release_record(
	root: &Path,
	from: &str,
) -> MonochangeResult<CohortReleaseRecordDiscovery> {
	discover_release_record_in_scope(root, from, None).await
}

#[derive(Debug, Clone, Copy)]
enum CommitRecordSelection<'a> {
	/// Match only records belonging to a specific cohort.
	Cohort(&'a CohortSelector),
	/// Match any cohort, keeping default-cohort records when both default and
	/// named cohort records appear in the same commit.
	AnyPreferDefault,
	/// Match any cohort without silently preferring one cohort over another.
	AnyStrict,
}

async fn discover_release_record_in_scope(
	root: &Path,
	from: &str,
	cohort: Option<&CohortSelector>,
) -> MonochangeResult<CohortReleaseRecordDiscovery> {
	let resolved_commit = resolve_git_commit_ref(root, from).await?;
	let selection = match cohort {
		Some(cohort) => CommitRecordSelection::Cohort(cohort),
		None => CommitRecordSelection::AnyPreferDefault,
	};

	// Fast path: ask git for only the newest matching commit so large histories
	// stop scanning as soon as the latest release record is reached. Fall back
	// to the full history scan only if that candidate does not contain a valid
	// matching release record.
	let first_candidates =
		find_first_parent_release_record_commits_limited(root, &resolved_commit, Some(1)).await?;
	if let Some(discovery) = try_resolve_release_record_candidates(
		root,
		from,
		&resolved_commit,
		first_candidates,
		selection,
	)
	.await?
	{
		return Ok(discovery);
	}

	let candidates = find_first_parent_release_record_commits(root, &resolved_commit).await?;
	if let Some(discovery) =
		try_resolve_release_record_candidates(root, from, &resolved_commit, candidates, selection)
			.await?
	{
		return Ok(discovery);
	}

	let message = match cohort.and_then(CohortSelector::as_named) {
		None => {
			format!("no monochange release record found in first-parent ancestry from `{from}`")
		}
		Some(id) => {
			format!(
				"no monochange release record for cohort `{id}` found in first-parent ancestry from `{from}`"
			)
		}
	};

	Err(MonochangeError::Discovery(message))
}

async fn select_release_record_from_commit(
	root: &Path,
	commit: &str,
	files: &[String],
	selection: CommitRecordSelection<'_>,
) -> MonochangeResult<Option<CohortReleaseRecord>> {
	let mut matches: Vec<(&str, CohortReleaseRecord)> = Vec::new();

	for record_path in files {
		let json_text = read_git_file_at_commit(root, commit, record_path).await?;

		match parse_cohort_release_record_json(&json_text) {
			Ok(record) => {
				let matches_scope = match selection {
					CommitRecordSelection::Cohort(cohort) => cohort.matches_record(&record),
					CommitRecordSelection::AnyPreferDefault | CommitRecordSelection::AnyStrict => {
						true
					}
				};
				if matches_scope {
					matches.push((record_path.as_str(), record));
				}
			}
			Err(monochange_core::ReleaseRecordError::UnsupportedSchemaVersionValue(version)) => {
				return Err(MonochangeError::Discovery(format!(
					"release record in commit {} uses unsupported schema_version {} (upgrade monochange to read this record)",
					crate::short_commit_sha(commit),
					version
				)));
			}
			Err(_) => {}
		}
	}

	// Without a requested cohort, `discover_newest_release_record` keeps a
	// default-cohort record in the commit when present, as it did before
	// release cohorts could be discovered. Strict all-cohort lookups never
	// silently prefer one cohort over another.
	if matches!(selection, CommitRecordSelection::AnyPreferDefault)
		&& matches
			.iter()
			.any(|(_, record)| CohortSelector::Default.matches_record(record))
	{
		matches.retain(|(_, record)| CohortSelector::Default.matches_record(record));
	}

	if matches.len() > 1 && !is_coalesced_synced_record_set(&matches) {
		let mut matching_paths = matches.iter().map(|(path, _)| *path).collect::<Vec<_>>();
		matching_paths.sort_unstable();
		let mut cohorts = matches
			.iter()
			.map(|(_, record)| record.cohort.as_deref().unwrap_or(DEFAULT_COHORT_ID))
			.collect::<Vec<_>>();
		cohorts.sort_unstable();
		cohorts.dedup();
		let conflict = if let [cohort] = cohorts.as_slice() {
			format!("multiple release records matching cohort `{cohort}`")
		} else {
			"release records for more than one cohort".to_string()
		};

		return Err(MonochangeError::Discovery(format!(
			"commit {} contains {conflict}: {}",
			crate::short_commit_sha(commit),
			matching_paths.join(", ")
		)));
	}

	Ok(matches.into_iter().next().map(|(_, record)| record))
}

fn is_coalesced_synced_record_set(matches: &[(&str, CohortReleaseRecord)]) -> bool {
	let mut seen_synced_commits = std::collections::HashSet::with_capacity(matches.len());

	matches.iter().all(|(_, record)| {
		record
			.record
			.synced_from_commit
			.as_deref()
			.map(str::trim)
			.filter(|sha| !sha.is_empty())
			.is_some_and(|sha| seen_synced_commits.insert(sha))
	})
}

async fn try_resolve_release_record_candidates(
	root: &Path,
	from: &str,
	resolved_commit: &str,
	candidates: Vec<crate::git_support::ReleaseRecordCommitCandidate>,
	selection: CommitRecordSelection<'_>,
) -> MonochangeResult<Option<CohortReleaseRecordDiscovery>> {
	for candidate in candidates {
		tracing::trace!(
			commit = crate::short_commit_sha(&candidate.commit),
			"scanning candidate release record commit"
		);
		let Some(record) =
			select_release_record_from_commit(root, &candidate.commit, &candidate.files, selection)
				.await?
		else {
			continue;
		};
		let distance =
			first_parent_commit_distance(root, &candidate.commit, resolved_commit).await?;
		return Ok(Some(CohortReleaseRecordDiscovery {
			input_ref: from.to_string(),
			resolved_commit: resolved_commit.to_string(),
			record_commit: candidate.commit,
			distance,
			record,
		}));
	}

	Ok(None)
}

/// Discover a durable release record matching `cohort` located directly on
/// `commit_sha` (`distance == 0`) without walking ancestor history.
pub(crate) async fn discover_release_record_at_commit(
	root: &Path,
	input_ref: &str,
	commit_sha: &str,
	cohort: &CohortSelector,
) -> MonochangeResult<Option<CohortReleaseRecordDiscovery>> {
	discover_release_record_at_commit_with_selection(
		root,
		input_ref,
		commit_sha,
		CommitRecordSelection::Cohort(cohort),
	)
	.await
}

/// Discover a durable release record for any cohort located directly on
/// `commit_sha` (`distance == 0`) without walking ancestor history.
///
/// Unlike [`discover_newest_release_record`], ambiguous commits containing
/// non-sync release records for more than one cohort return an error instead of
/// silently preferring the `default` cohort.
pub(crate) async fn discover_release_record_at_commit_any_cohort(
	root: &Path,
	input_ref: &str,
	commit_sha: &str,
) -> MonochangeResult<Option<CohortReleaseRecordDiscovery>> {
	discover_release_record_at_commit_with_selection(
		root,
		input_ref,
		commit_sha,
		CommitRecordSelection::AnyStrict,
	)
	.await
}

async fn discover_release_record_at_commit_with_selection(
	root: &Path,
	input_ref: &str,
	commit_sha: &str,
	selection: CommitRecordSelection<'_>,
) -> MonochangeResult<Option<CohortReleaseRecordDiscovery>> {
	let candidates =
		find_first_parent_release_record_commits_limited(root, commit_sha, Some(1)).await?;
	let Some(candidate) = candidates.into_iter().next() else {
		return Ok(None);
	};
	if candidate.commit != commit_sha {
		return Ok(None);
	}

	let Some(record) =
		select_release_record_from_commit(root, &candidate.commit, &candidate.files, selection)
			.await?
	else {
		return Ok(None);
	};

	Ok(Some(CohortReleaseRecordDiscovery {
		input_ref: input_ref.to_string(),
		resolved_commit: commit_sha.to_string(),
		record_commit: candidate.commit,
		distance: 0,
		record,
	}))
}

/// Build a retarget plan for a previously published release.
pub async fn plan_release_retarget(
	root: &Path,
	discovery: &ReleaseRecordDiscovery,
	target: &str,
	force: bool,
	sync_provider: bool,
	dry_run: bool,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<RetargetPlan> {
	let target_commit = resolve_git_commit_ref(root, target).await?;
	let is_descendant = git_is_ancestor(root, &discovery.record_commit, &target_commit).await?;

	if !is_descendant && !force {
		return Err(MonochangeError::Config(format!(
			"target commit {} is not a descendant of release-record commit {}; rerun with --force to override",
			crate::short_commit_sha(&target_commit),
			crate::short_commit_sha(&discovery.record_commit)
		)));
	}

	validate_retarget_provider(discovery, source)?;

	let mut git_tag_updates = Vec::new();
	let tag_names = release_record_tag_names(&discovery.record);
	let tag_commits = if tag_names.is_empty() {
		std::collections::HashMap::new()
	} else {
		load_tag_commit_map(root).await.unwrap_or_default()
	};

	for tag_name in tag_names {
		let from_commit = match tag_commits.get(&tag_name) {
			Some(commit) => commit.clone(),
			None => resolve_git_tag_commit(root, &tag_name).await?,
		};
		git_tag_updates.push(RetargetTagResult {
			tag_name,
			operation: if from_commit == target_commit {
				RetargetOperation::AlreadyUpToDate
			} else {
				RetargetOperation::Planned
			},

			from_commit,
			to_commit: target_commit.clone(),
			message: None,
		});
	}

	let provider = source.map(|configured| configured.provider).or_else(|| {
		discovery
			.record
			.provider
			.as_ref()
			.map(|provider| provider.kind)
	});

	let provider_updates = if sync_provider {
		match provider {
			Some(provider) => {
				let planned_provider_tags = release_record_release_tag_names(&discovery.record)
					.into_iter()
					.map(|tag_name| {
						RetargetTagResult {
							tag_name,
							operation: RetargetOperation::Planned,
							from_commit: discovery.record_commit.clone(),
							to_commit: target_commit.clone(),
							message: None,
						}
					})
					.collect::<Vec<_>>();

				hosted_sources::hosted_source_adapter(provider)
					.plan_retargeted_releases(&planned_provider_tags)
			}
			None => Vec::new(),
		}
	} else {
		Vec::new()
	};

	Ok(RetargetPlan {
		record_commit: discovery.record_commit.clone(),
		target_commit,
		is_descendant,
		force,
		git_tag_updates,
		provider_updates,
		sync_provider,
		dry_run,
	})
}

/// Execute a previously prepared release-retarget plan.
pub async fn execute_release_retarget(
	root: &Path,
	source: Option<&SourceConfiguration>,
	plan: &RetargetPlan,
) -> MonochangeResult<RetargetResult> {
	let mut git_tag_results = plan.git_tag_updates.clone();

	if !plan.dry_run {
		let mut batch_updates: Vec<(&str, &str)> = Vec::new();
		for update in &mut git_tag_results {
			if update.from_commit == update.to_commit {
				update.operation = RetargetOperation::AlreadyUpToDate;
				continue;
			}
			update.operation = RetargetOperation::Moved;
		}
		for update in &git_tag_results {
			if update.operation == RetargetOperation::Moved {
				batch_updates.push((update.tag_name.as_str(), update.to_commit.as_str()));
			}
		}

		if !batch_updates.is_empty() {
			update_git_tags_batch(root, &batch_updates).await?;
		}

		let moved_tags = git_tag_results
			.iter()
			.filter(|update| update.operation == RetargetOperation::Moved)
			.map(|update| update.tag_name.as_str())
			.collect::<Vec<_>>();

		if !moved_tags.is_empty() {
			push_git_tags(root, &moved_tags).await?;
		}
	}

	let provider_results = if !plan.sync_provider {
		Vec::new()
	} else if plan
		.provider_updates
		.iter()
		.any(|result| result.operation == RetargetProviderOperation::Unsupported)
	{
		if plan.dry_run {
			plan.provider_updates.clone()
		} else {
			let provider = plan
				.provider_updates
				.first()
				.map_or(SourceProvider::GitHub, |result| result.provider);

			return Err(MonochangeError::Config(format!(
				"provider sync is not yet supported for {provider} release retargeting"
			)));
		}
	} else if let Some(source) = source {
		sync_retargeted_provider_releases(source, &git_tag_results, plan.dry_run).await?
	} else {
		Vec::new()
	};

	Ok(RetargetResult {
		record_commit: plan.record_commit.clone(),
		target_commit: plan.target_commit.clone(),
		force: plan.force,
		git_tag_results,
		provider_results,
		sync_provider: plan.sync_provider,
		dry_run: plan.dry_run,
	})
}

/// Plan and execute a release retarget operation in one call.
pub async fn retarget_release(
	root: &Path,
	discovery: &ReleaseRecordDiscovery,
	target: &str,
	force: bool,
	sync_provider: bool,
	dry_run: bool,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<RetargetResult> {
	let plan = plan_release_retarget(
		root,
		discovery,
		target,
		force,
		sync_provider,
		dry_run,
		source,
	)
	.await?;
	execute_release_retarget(root, source, &plan).await
}

fn validate_retarget_provider(
	discovery: &ReleaseRecordDiscovery,
	source: Option<&SourceConfiguration>,
) -> MonochangeResult<()> {
	let Some(source) = source else {
		return Ok(());
	};
	let Some(provider) = &discovery.record.provider else {
		return Ok(());
	};

	if provider.kind != source.provider {
		return Err(MonochangeError::Config(format!(
			"release record provider `{}` does not match configured source provider `{}`",
			provider.kind, source.provider
		)));
	}

	if provider.owner != source.owner || provider.repo != source.repo {
		return Err(MonochangeError::Config(format!(
			"release record repository `{}/{}` does not match configured source repository `{}/{}`",
			provider.owner, provider.repo, source.owner, source.repo
		)));
	}

	Ok(())
}

pub(crate) async fn sync_retargeted_provider_releases(
	source: &SourceConfiguration,
	tag_results: &[RetargetTagResult],
	dry_run: bool,
) -> MonochangeResult<Vec<RetargetProviderResult>> {
	hosted_sources::configured_hosted_source_adapter(source)
		.sync_retargeted_releases(source, tag_results, dry_run)
		.await
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReleaseTagOperation {
	Planned,
	Created,
	AlreadyUpToDate,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct ReleaseTagResult {
	pub tag_name: String,
	pub target_commit: String,
	#[serde(default)]
	pub existing_commit: Option<String>,
	pub operation: ReleaseTagOperation,
	/// Floating tag aliases moved alongside this release tag.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub floating_results: Vec<ReleaseFloatingTagResult>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct ReleaseFloatingTagResult {
	pub tag_name: String,
	/// Commit the alias pointed at before this release moved it.
	#[serde(default)]
	pub previous_commit: Option<String>,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct ReleaseTagReport {
	pub from: String,
	pub resolved_from_commit: String,
	pub record_commit: String,
	pub distance: usize,
	pub push: bool,
	pub dry_run: bool,
	pub tag_results: Vec<ReleaseTagResult>,
	pub tags: BTreeMap<String, String>,
	pub status: String,
	/// Named release cohort of the tagged record; omitted for the default cohort.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cohort: Option<String>,
}

pub(crate) async fn render_release_tag_report_for_discovery(
	root: &Path,
	discovery: CohortReleaseRecordDiscovery,
	format: OutputFormat,
	push: bool,
	dry_run: bool,
) -> MonochangeResult<String> {
	let cohort = discovery.record.cohort.clone();
	let mut report = create_release_tags(root, &discovery.into_legacy(), push, dry_run).await?;
	report.cohort = cohort;

	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(&report, "release tag report")
		}
		OutputFormat::Markdown | OutputFormat::Text => Ok(text_release_tag_report(&report)),
	}
}

pub(crate) async fn create_release_tags(
	root: &Path,
	discovery: &ReleaseRecordDiscovery,
	push: bool,
	dry_run: bool,
) -> MonochangeResult<ReleaseTagReport> {
	if discovery.distance != 0 {
		return Err(MonochangeError::Config(format!(
			"resolved ref `{}` points to commit {}, but the nearest monochange release record is in ancestor commit {} at distance {}; `tag-release` only tags a commit that is itself the release commit",
			discovery.input_ref,
			crate::short_commit_sha(&discovery.resolved_commit),
			crate::short_commit_sha(&discovery.record_commit),
			discovery.distance,
		)));
	}

	if let Some(source_commit) = discovery.record.synced_from_commit.as_deref() {
		return Err(MonochangeError::Config(format!(
			"resolved ref `{}` points to synced bookkeeping commit {} (replayed from release commit {}); `tag-release` never tags a synced commit",
			discovery.input_ref,
			crate::short_commit_sha(&discovery.record_commit),
			crate::short_commit_sha(source_commit),
		)));
	}

	let mut tag_targets = discovery
		.record
		.release_targets
		.iter()
		.filter(|target| target.tag)
		.collect::<Vec<_>>();
	tag_targets.sort_by(|left, right| left.tag_name.cmp(&right.tag_name));

	let existing_tags = if tag_targets.is_empty() {
		std::collections::HashMap::new()
	} else {
		load_tag_commit_map(root).await.unwrap_or_default()
	};

	let mut tag_results = Vec::with_capacity(tag_targets.len());

	for target in &tag_targets {
		let existing_commit = existing_tags.get(&target.tag_name).cloned();
		let operation = if existing_commit.as_deref() == Some(discovery.record_commit.as_str()) {
			ReleaseTagOperation::AlreadyUpToDate
		} else {
			ReleaseTagOperation::Planned
		};

		let mut floating_results = Vec::new();

		if !target.floating_tags.is_empty() {
			let Ok(parsed_version) = semver::Version::parse(&target.version) else {
				return Err(MonochangeError::Config(format!(
					"release target `{}` has a non-semver version `{}`; floating tags require semver versions",
					target.id, target.version,
				)));
			};
			// Floating aliases such as `v1` or `latest` must keep pointing at the
			// newest stable release, so a prerelease never repoints them.
			if parsed_version.pre.is_empty() {
				let ecosystem = target.kind.as_str();

				for floating_tag in &target.floating_tags {
					let Ok(rendered) = monochange_core::render_floating_tag(
						&floating_tag.0,
						&parsed_version,
						&target.id,
						ecosystem,
					) else {
						return Err(MonochangeError::Config(format!(
							"release target `{}` has an invalid `floating_tags` template `{}`",
							target.id, floating_tag.0,
						)));
					};

					if rendered == target.tag_name {
						continue;
					}

					let previous_commit = existing_tags.get(&rendered).cloned();
					floating_results.push(ReleaseFloatingTagResult {
						tag_name: rendered,
						previous_commit,
					});
				}
			}
		}

		tag_results.push(ReleaseTagResult {
			tag_name: target.tag_name.clone(),
			target_commit: discovery.record_commit.clone(),
			existing_commit,
			operation,
			floating_results,
		});
	}

	for tag_result in &tag_results {
		if let Some(existing_commit) = &tag_result.existing_commit
			&& existing_commit != &tag_result.target_commit
		{
			return Err(MonochangeError::Config(format!(
				"tag `{}` already points to commit {}; use `monochange step retarget-release` if you need to move an existing release tag",
				tag_result.tag_name,
				crate::short_commit_sha(existing_commit),
			)));
		}
	}

	if !dry_run {
		let mut batch_updates = Vec::<(&str, &str)>::new();
		for tag_result in &tag_results {
			if tag_result.operation == ReleaseTagOperation::AlreadyUpToDate {
				continue;
			}
			batch_updates.push((
				tag_result.tag_name.as_str(),
				tag_result.target_commit.as_str(),
			));
		}
		for tag_result in &tag_results {
			if tag_result.operation == ReleaseTagOperation::AlreadyUpToDate {
				continue;
			}
			for floating_result in &tag_result.floating_results {
				batch_updates.push((
					floating_result.tag_name.as_str(),
					tag_result.target_commit.as_str(),
				));
			}
		}

		if !batch_updates.is_empty() {
			update_git_tags_batch(root, &batch_updates).await?;
			for tag_result in &mut tag_results {
				if tag_result.operation != ReleaseTagOperation::AlreadyUpToDate {
					tag_result.operation = ReleaseTagOperation::Created;
				}
			}
		}

		if push {
			let tags_to_push = tag_results
				.iter()
				.filter(|tag_result| tag_result.operation == ReleaseTagOperation::Created)
				.map(|tag_result| tag_result.tag_name.as_str())
				.collect::<Vec<_>>();

			if !tags_to_push.is_empty() {
				push_git_tags_without_force(root, &tags_to_push).await?;
			}

			let floating_tags_to_push = tag_results
				.iter()
				.flat_map(|tag_result| {
					tag_result
						.floating_results
						.iter()
						.map(|floating| floating.tag_name.as_str())
				})
				.collect::<Vec<_>>();

			if !floating_tags_to_push.is_empty() {
				push_git_tags(root, &floating_tags_to_push).await?;
			}
		}
	}

	let tags = release_tag_map(discovery);

	let status = if dry_run {
		"dry_run"
	} else if tag_results.is_empty() {
		"no_tags_declared"
	} else if tag_results
		.iter()
		.all(|tag_result| tag_result.operation == ReleaseTagOperation::AlreadyUpToDate)
	{
		"already_up_to_date"
	} else {
		"completed"
	};

	Ok(ReleaseTagReport {
		from: discovery.input_ref.clone(),
		resolved_from_commit: discovery.resolved_commit.clone(),
		record_commit: discovery.record_commit.clone(),
		distance: discovery.distance,
		push,
		dry_run,
		tag_results,
		tags,
		status: status.to_string(),
		cohort: None,
	})
}

fn release_tag_map(discovery: &ReleaseRecordDiscovery) -> BTreeMap<String, String> {
	discovery
		.record
		.release_targets
		.iter()
		.filter(|target| target.tag)
		.map(|target| (target.id.clone(), target.tag_name.clone()))
		.collect()
}

pub(crate) fn text_release_tag_report(report: &ReleaseTagReport) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());
	let count = |operation: ReleaseTagOperation| {
		report
			.tag_results
			.iter()
			.filter(|tag_result| tag_result.operation == operation)
			.count()
	};
	let push = if report.push {
		"push enabled"
	} else {
		"push disabled"
	};

	let (outcome, headline) = match report.status.as_str() {
		"dry_run" => {
			(
				Outcome::Neutral,
				format!(
					"Would create {}",
					plural(
						count(ReleaseTagOperation::Planned),
						"release tag",
						"release tags"
					)
				),
			)
		}
		"no_tags_declared" => {
			(
				Outcome::Neutral,
				"The release record declares no tags".to_string(),
			)
		}
		"already_up_to_date" => {
			(
				Outcome::Success,
				"Release tags are already up to date".to_string(),
			)
		}
		_ => {
			(
				Outcome::Success,
				format!(
					"Created {}",
					plural(
						count(ReleaseTagOperation::Created),
						"release tag",
						"release tags"
					)
				),
			)
		}
	};

	let mut details = vec![push.to_string()];

	if report.dry_run {
		details.push("dry-run".to_string());
	}

	text.summary(outcome, &headline, &details);
	text.fields(&[
		(
			"Ref",
			format!(
				"{} → {}",
				report.from,
				crate::short_commit_sha(&report.resolved_from_commit)
			),
		),
		(
			"Record commit",
			format!(
				"{} · {}",
				crate::short_commit_sha(&report.record_commit),
				commits_back(report.distance)
			),
		),
	]);

	if !report.tag_results.is_empty() {
		text.section("Tags", Some(report.tag_results.len()));
		let mut rows = Vec::new();

		for tag_result in &report.tag_results {
			let (label, tone) = match tag_result.operation {
				ReleaseTagOperation::Planned => ("planned", Tone::Accent),
				ReleaseTagOperation::Created => ("created", Tone::Success),
				ReleaseTagOperation::AlreadyUpToDate => ("up to date", Tone::Muted),
			};

			let existing = match &tag_result.existing_commit {
				None => "new tag".to_string(),

				Some(commit) if *commit == tag_result.target_commit => "unchanged".to_string(),
				Some(commit) => format!("was {}", crate::short_commit_sha(commit)),
			};

			rows.push(vec![
				TableCell::new(&tag_result.tag_name, Tone::Heading),
				TableCell::new(label, tone),
				TableCell::new(
					format!("→ {}", crate::short_commit_sha(&tag_result.target_commit)),
					Tone::Value,
				),
				TableCell::new(existing, Tone::Muted),
			]);

			for floating in &tag_result.floating_results {
				let previous = floating.previous_commit.as_ref().map_or_else(
					|| "new alias".to_string(),
					|commit| format!("was {}", crate::short_commit_sha(commit)),
				);
				rows.push(vec![
					TableCell::new(format!("  {}", floating.tag_name), Tone::Plain),
					TableCell::new("alias", Tone::Muted),
					TableCell::new(
						format!("→ {}", crate::short_commit_sha(&tag_result.target_commit)),
						Tone::Value,
					),
					TableCell::new(previous, Tone::Muted),
				]);
			}
		}

		text.table(&rows);
	}

	text.render()
}

pub(crate) fn text_release_record_discovery(discovery: &ReleaseRecordDiscovery) -> String {
	let record = &discovery.record;
	let mut text = TextReport::new(TextTheme::for_stdout());
	let mut details = Vec::new();

	if let Some(version) = &record.version {
		details.push(version.clone());
	}

	details.push(plural(
		record.release_targets.len(),
		"release target",
		"release targets",
	));
	text.summary(Outcome::Success, "Found release record", &details);
	let mut fields = vec![
		(
			"Ref",
			format!(
				"{} → {}",
				discovery.input_ref,
				crate::short_commit_sha(&discovery.resolved_commit)
			),
		),
		(
			"Record commit",
			format!(
				"{} · {}",
				crate::short_commit_sha(&discovery.record_commit),
				commits_back(discovery.distance)
			),
		),
	];

	if let Some(provider) = &record.provider {
		fields.push((
			"Provider",
			format!("{} {}/{}", provider.kind, provider.owner, provider.repo),
		));
	}

	text.fields(&fields);

	if !record.release_targets.is_empty() {
		text.section("Release targets", Some(record.release_targets.len()));
		let rows = record
			.release_targets
			.iter()
			.map(|target| {
				vec![
					TableCell::new(&target.id, Tone::Heading),
					TableCell::new(target.kind.to_string(), Tone::Muted),
					TableCell::new(&target.version, Tone::Value),
					TableCell::new(
						if target.tag {
							format!("tag {}", target.tag_name)
						} else {
							"no tag".to_string()
						},
						Tone::Muted,
					),
				]
			})
			.collect::<Vec<_>>();
		text.table(&rows);
	}

	if !record.versions.is_empty() {
		text.section("Versions", Some(record.versions.len()));
		let rows = record
			.versions
			.iter()
			.map(|(id, version)| vec![TableCell::plain(id), TableCell::new(version, Tone::Value)])
			.collect::<Vec<_>>();
		text.table(&rows);
	}

	if !record.released_packages.is_empty() {
		text.section("Released packages", Some(record.released_packages.len()));
		text.list(record.released_packages.iter().cloned(), usize::MAX);
	}

	text.render()
}

/// How far the release record commit is behind the requested ref.
fn commits_back(distance: usize) -> String {
	match distance {
		0 => "at the requested ref".to_string(),
		distance => format!("{} back", plural(distance, "commit", "commits")),
	}
}

#[cfg(test)]
#[path = "__tests__/release_record_tests.rs"]
mod tests;
