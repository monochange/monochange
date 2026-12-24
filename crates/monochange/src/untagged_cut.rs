//! Finds frozen release cuts that are merged but not tagged yet.
//!
//! Between the merge of a cut pull request and its release tag, the release
//! commit exists only on the frozen base branch. Planning reads tags, so it still
//! counts the changesets as unreleased and would cut the same version again.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseRecordError;
use monochange_core::SourceConfiguration;
use monochange_core::cohort::CohortReleaseRecord;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::parse_cohort_release_record_json;
use monochange_core::cohort::render_cohort_template;
use monochange_core::git::git_command;
use monochange_core::git::git_error_detail;
use monochange_core::git::read_git_texts;
use monochange_core::release_record_tag_names;
use serde::Serialize;

use crate::git_support;
use crate::git_support::run_git_capture;
use crate::hosted_sources;
use crate::release_artifacts::build_release_manifest_from_record;
use crate::release_cut::is_release_commit_already_synced;
use crate::short_commit_sha;

const RECORD_DIRECTORY: &str = ".monochange/releases";

/// Branches and tags of `origin`, read with one request.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub(crate) struct RemoteRefs {
	branches: BTreeMap<String, String>,
	tags: BTreeSet<String>,
}

impl RemoteRefs {
	/// The commit of `branch`, if it existed.
	pub(crate) fn branch(&self, branch: &str) -> Option<&str> {
		self.branches.get(branch).map(String::as_str)
	}

	fn parse(listing: &str) -> Self {
		let mut refs = Self::default();

		for (commit, name) in listing.lines().filter_map(|line| line.split_once('\t')) {
			if let Some(branch) = name.strip_prefix("refs/heads/") {
				refs.branches.insert(branch.to_string(), commit.to_string());
			} else if let Some(tag) = name.strip_prefix("refs/tags/") {
				refs.tags.insert(tag.trim_end_matches("^{}").to_string());
			}
		}

		refs
	}
}

/// A merged frozen cut whose release has no tag on `origin`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct UntaggedCut {
	/// Frozen base branch that the cut was merged into.
	pub branch: String,
	/// Release commit on that branch.
	pub commit: String,
	/// Named cohort that owns the cut.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub cohort: Option<String>,
	/// Tags that the release still needs.
	pub tags: Vec<String>,
	/// Command that tags the release.
	pub next_command: String,
}

impl UntaggedCut {
	/// Explain what is wrong and how to continue.
	pub(crate) fn message(&self) -> String {
		let cohort = self
			.cohort
			.as_ref()
			.map(|cohort| format!(" of cohort `{cohort}`"))
			.unwrap_or_default();

		format!(
			"the release cut{cohort} on `{}` is merged but not tagged (release commit {}), so a new cut would repeat or overwrite it. Fetch `{}`, run `{}`, and publish the release before cutting again. To drop this release instead, delete `{}` on `origin`",
			self.branch, self.commit, self.branch, self.next_command, self.branch,
		)
	}
}

/// Read the branches and tags of `origin`.
///
/// # Errors
///
/// Returns an error when `origin` is missing or cannot be read. That never means
/// that there is no merged cut.
pub(crate) async fn read_remote_refs(
	root: &Path,
	source: &SourceConfiguration,
) -> MonochangeResult<RemoteRefs> {
	let listing = run_remote_git(
		root,
		source,
		&["ls-remote", "--heads", "--tags", "origin"],
		"failed to check `origin` for merged release cuts",
	)
	.await?;

	Ok(RemoteRefs::parse(&listing))
}

/// Find a cut of `cohort` that is merged into its frozen base branch but not
/// tagged.
///
/// Every branch that can be one of the cohort's frozen bases is checked, because
/// a newer changeset can move the next cut to another version and branch. The
/// release records in the tip of a branch decide, so neither the pull request nor
/// the depth of the local history matters. Commits that the checkout does not
/// have are fetched.
///
/// A branch without its own release record is an abandoned cut. A release is done
/// when it is tagged on `origin`, or when `HEAD` contains or has synced it.
///
/// # Errors
///
/// Returns an error when a branch cannot be read, or when a release is tagged on
/// `origin` but the checkout does not have the tag, because planning would then
/// repeat that release.
pub(crate) async fn find_untagged_cut(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	source: &SourceConfiguration,
	refs: &RemoteRefs,
) -> MonochangeResult<Option<UntaggedCut>> {
	let candidates = refs
		.branches
		.iter()
		.filter(|(branch, _)| can_be_cut_base(source, cohort, branch))
		.collect::<Vec<_>>();
	fetch_missing_commits(root, source, &candidates).await?;
	let local_tags = git_support::load_tag_commit_map(root).await?;

	for (branch, tip) in candidates {
		for (path, record) in release_records_at(root, tip).await? {
			let is_own_release = cohort.matches_record(&record)
				&& record.record.synced_from_commit.is_none()
				&& cut_base_branch(loaded, cohort, source, &record).as_ref() == Some(branch);

			if !is_own_release {
				continue;
			}

			let tags = release_record_tag_names(&record.record);
			let published = tags.iter().find(|tag| refs.tags.contains(*tag));

			if published.is_some_and(|tag| local_tags.contains_key(tag)) {
				continue;
			}

			let commit = run_git_capture(
				root,
				&[
					"log",
					"-1",
					"--first-parent",
					"--format=%H",
					tip,
					"--",
					&path,
				],
				&format!("failed to find the release commit of `{branch}`"),
			)
			.await?;

			if is_release_commit_already_synced(root, &commit).await? {
				continue;
			}

			if let Some(tag) = published {
				return Err(missing_tag_error(tag));
			}

			return Ok(Some(UntaggedCut {
				branch: branch.clone(),
				next_command: format!("monochange step tag-release --from {commit}"),
				commit,
				cohort: record.cohort,
				tags,
			}));
		}
	}

	Ok(None)
}

/// Check that `manifest` does not repeat a release that was tagged after this
/// checkout was made.
///
/// Its frozen base can be deleted already, so [`find_untagged_cut`] alone cannot
/// notice this.
///
/// # Errors
///
/// Returns an error when a tag of `manifest` exists on `origin` but not locally.
pub(crate) async fn ensure_release_is_unpublished(
	root: &Path,
	refs: &RemoteRefs,
	manifest: &ReleaseManifest,
) -> MonochangeResult<()> {
	let local_tags = git_support::load_tag_commit_map(root).await?;

	match manifest
		.release_targets
		.iter()
		.filter(|target| target.tag)
		.map(|target| &target.tag_name)
		.find(|tag| refs.tags.contains(*tag) && !local_tags.contains_key(*tag))
	{
		Some(tag) => Err(missing_tag_error(tag)),
		None => Ok(()),
	}
}

fn missing_tag_error(tag: &str) -> MonochangeError {
	MonochangeError::Config(format!(
		"release tag `{tag}` exists on `origin` but not in this checkout, so a new cut would repeat that release; run `git fetch --tags origin` and start the release again"
	))
}

/// Whether `branch` can come from the cohort's `cut.branch_template`.
///
/// Only text that branch normalization never changes is compared, so this can
/// accept too many branches, but not too few.
fn can_be_cut_base(source: &SourceConfiguration, cohort: &CohortSelector, branch: &str) -> bool {
	let settings = &source.pull_requests;
	let template = render_cohort_template(&settings.cut.branch_template, cohort.id());
	let is_stable = |character: &char| {
		character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '/')
	};
	let prefix = template
		.trim_start_matches('/')
		.replace("//", "/")
		.chars()
		.take_while(is_stable)
		.collect::<String>();

	branch != settings.base && branch.starts_with(&prefix)
}

/// The frozen base branch that monochange gives the release in `record`.
fn cut_base_branch(
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	source: &SourceConfiguration,
	record: &CohortReleaseRecord,
) -> Option<String> {
	let manifest = build_release_manifest_from_record(&record.record);

	let branches = if loaded.has_cohorts() {
		monochange_hosting::cut::resolve_cohort_cut_branches(source, &manifest, cohort).ok()?
	} else {
		monochange_hosting::cut::resolve_cut_branches(source, &manifest)
	};

	Some(branches.cut_base_branch)
}

/// Read every release record in the tree of `commit`, with its path.
async fn release_records_at(
	root: &Path,
	commit: &str,
) -> MonochangeResult<Vec<(String, CohortReleaseRecord)>> {
	let error = format!(
		"failed to read the release records in commit {}",
		short_commit_sha(commit)
	);
	let listing = run_git_capture(
		root,
		&[
			"ls-tree",
			"-r",
			"-z",
			"--name-only",
			commit,
			"--",
			RECORD_DIRECTORY,
		],
		&error,
	)
	.await?;
	let paths = listing
		.split('\0')
		.filter(|path| path.ends_with("/release.json"))
		.map(ToString::to_string)
		.collect::<Vec<_>>();
	let objects = paths
		.iter()
		.map(|path| format!("{commit}:{path}"))
		.collect::<Vec<_>>();
	let texts = read_git_texts(root, &objects, u64::MAX)?;
	let mut records = Vec::new();

	for (path, text) in paths.into_iter().zip(texts) {
		let text = text
			.ok_or_else(|| MonochangeError::Discovery(format!("{error}: cannot read `{path}`")))?;

		match parse_cohort_release_record_json(&text) {
			Ok(record) => records.push((path, record)),
			Err(ReleaseRecordError::UnsupportedSchemaVersionValue(version)) => {
				return Err(MonochangeError::Discovery(format!(
					"{error}: `{path}` uses unsupported schema_version {version} (upgrade monochange to read this record)"
				)));
			}
			// Other lookups ignore records that monochange did not write, too.
			Err(_) => {}
		}
	}

	Ok(records)
}

/// Fetch the branch tips that a shallow or single-branch clone does not have.
async fn fetch_missing_commits(
	root: &Path,
	source: &SourceConfiguration,
	branches: &[(&String, &String)],
) -> MonochangeResult<()> {
	let mut missing = Vec::new();

	for (branch, tip) in branches {
		if git_support::git_rev_parse_commit(root, tip).await.is_err() {
			missing.push(format!("refs/heads/{branch}"));
		}
	}

	if missing.is_empty() {
		return Ok(());
	}

	let mut args = vec!["fetch", "--quiet", "--no-tags", "origin"];
	args.extend(missing.iter().map(String::as_str));

	run_remote_git(
		root,
		source,
		&args,
		"failed to fetch the frozen release branches from `origin`",
	)
	.await
	.map(|_| ())
}

/// Run a read-only git command against `origin`.
async fn run_remote_git(
	root: &Path,
	source: &SourceConfiguration,
	args: &[&str],
	error_message: &str,
) -> MonochangeResult<String> {
	let mut command = git_command(root);

	if let Some(helper) = workflow_credential_helper(source) {
		command.args(["-c", &helper]);
	}

	command.args(args).env("GIT_TERMINAL_PROMPT", "0");
	let output = tokio::process::Command::from(command)
		.stdin(std::process::Stdio::null())
		.output()
		.await
		.map_err(|error| MonochangeError::Discovery(format!("{error_message}: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"{error_message}: {}",
			git_error_detail(&output)
		)));
	}

	Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Let git answer a login request of GitHub with the workflow's own token.
///
/// Workflows with the hosted backend check out with `persist-credentials: false`,
/// so git alone cannot read a private repository. The token stays in the
/// environment and is only offered to the workflow's GitHub server.
fn workflow_credential_helper(source: &SourceConfiguration) -> Option<String> {
	let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());

	if !hosted_sources::supports_workflow_token(source.provider) || !is_set("GITHUB_ACTIONS") {
		return None;
	}

	let token = ["GITHUB_TOKEN", "GH_TOKEN"]
		.into_iter()
		.find(|name| is_set(name))?;
	let server =
		std::env::var("GITHUB_SERVER_URL").unwrap_or_else(|_| "https://github.com".to_string());

	Some(format!(
		"credential.{server}.helper=!f() {{ test \"$1\" = get && printf 'username=x-access-token\\npassword=%s\\n' \"${token}\"; }}; f"
	))
}

#[cfg(test)]
#[path = "__tests__/untagged_cut_tests.rs"]
mod tests;
