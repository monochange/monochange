#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeGitlabCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_gitlab` turns `monochange` release manifests into GitLab automation requests.
//!
//! Reach for this crate when you want to preview or publish GitLab releases and merge requests using the same structured release data that powers changelog files and release manifests.
//!
//! ## Why use it?
//!
//! - derive GitLab release payloads and merge-request bodies from `monochange`'s structured release manifest
//! - keep GitLab automation aligned with changelog rendering and release targets
//! - reuse one publishing path for dry-run previews and real repository updates
//!
//! ## Best for
//!
//! - building GitLab release automation on top of prepared monochange release state
//! - previewing would-be GitLab releases and merge requests in CI before publishing
//! - self-hosted GitLab instances that need the same release workflow as GitHub
//!
//! ## Public entry points
//!
//! - `build_release_requests(source, manifest)` builds release payloads from prepared release state
//! - `build_release_pull_request_request(source, manifest)` builds a merge-request payload for the release
//! - `validate_source_configuration(source)` validates GitLab-specific source config
//! - `source_capabilities()` returns provider feature flags
//! <!-- {/monochangeGitlabCrateDocs} -->
use std::env;
use std::path::Path;
use std::path::PathBuf;

use monochange_core::CommitMessage;
use monochange_core::HostedSourceAdapter;
use monochange_core::HostedSourceFeatures;
use monochange_core::HostingCapabilities;
use monochange_core::HostingProviderKind;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PreparedChangeset;
use monochange_core::ProviderReleaseNotesSource;
use monochange_core::ReleaseManifest;
use monochange_core::SourceCapabilities;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceChangeRequestOperation;
use monochange_core::SourceChangeRequestOutcome;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::SourceReleaseOperation;
use monochange_core::SourceReleaseOutcome;
use monochange_core::SourceReleaseRequest;
use monochange_core::git::git_head_commit;
use monochange_hosting::build_http_client;
use monochange_hosting::cohort::CohortCloseOutcome;
use monochange_hosting::cohort::CohortCloseRequest;
use monochange_hosting::cohort::find_in_json_pages;
use monochange_hosting::get_optional_json;
use monochange_hosting::git_checkout_branch;
use monochange_hosting::git_commit_paths;
use monochange_hosting::git_push_branch;
use monochange_hosting::git_stage_paths;
use monochange_hosting::patch_json;
use monochange_hosting::post_json;
use monochange_hosting::put_json;
use monochange_hosting::release_body;
use monochange_hosting::release_pull_request_body_for_source;
use monochange_hosting::release_pull_request_branch;
use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use serde::Deserialize;
use serde::Serialize;
use urlencoding::encode;

/// Return the hosted-source capabilities supported by the GitLab provider.
#[must_use]
pub const fn source_capabilities() -> SourceCapabilities {
	SourceCapabilities {
		draft_releases: false,
		prereleases: false,
		generated_release_notes: false,
		auto_merge_change_requests: false,
		released_issue_comments: false,
		requires_host: false,
	}
}

/// Shared GitLab hosted-source adapter instance used by the workspace.
pub static HOSTED_SOURCE_ADAPTER: GitLabHostedSourceAdapter = GitLabHostedSourceAdapter;

/// Hosted-source adapter for GitLab repositories.
pub struct GitLabHostedSourceAdapter;

#[async_trait::async_trait]
impl HostedSourceAdapter for GitLabHostedSourceAdapter {
	fn provider(&self) -> SourceProvider {
		SourceProvider::GitLab
	}

	fn tag_url(&self, source: &SourceConfiguration, tag_name: &str) -> String {
		tag_url(source, tag_name)
	}

	fn compare_url(
		&self,
		source: &SourceConfiguration,
		previous_tag: &str,
		current_tag: &str,
	) -> String {
		compare_url(source, previous_tag, current_tag)
	}

	fn build_release_requests(
		&self,
		source: &SourceConfiguration,
		manifest: &ReleaseManifest,
	) -> Vec<SourceReleaseRequest> {
		build_release_requests(source, manifest)
	}

	fn build_release_pull_request_request(
		&self,
		source: &SourceConfiguration,
		manifest: &ReleaseManifest,
	) -> SourceChangeRequest {
		build_release_pull_request_request(source, manifest)
	}

	fn features(&self) -> HostedSourceFeatures {
		HostedSourceFeatures {
			batched_changeset_context_lookup: false,
			released_issue_comments: false,
			release_retarget_sync: false,
		}
	}

	fn annotate_changeset_context(
		&self,
		source: &SourceConfiguration,
		changesets: &mut [PreparedChangeset],
	) {
		annotate_changeset_context(source, changesets);
	}

	async fn enrich_changeset_context(
		&self,
		source: &SourceConfiguration,
		changesets: &mut [PreparedChangeset],
	) {
		enrich_changeset_context(source, changesets);
	}
}

/// Return the hosting metadata features available from GitLab changeset context.
#[must_use]
pub const fn gitlab_hosting_capabilities() -> HostingCapabilities {
	HostingCapabilities {
		commit_web_urls: true,
		actor_profiles: false,
		review_request_lookup: false,
		related_issues: false,
		issue_comments: false,
	}
}

/// Extract the host name used for rendered GitLab links.
#[must_use]
pub fn gitlab_host_name(source: &SourceConfiguration) -> Option<String> {
	let host = gitlab_host(source)
		.trim_start_matches("https://")
		.trim_start_matches("http://")
		.split('/')
		.next()
		.unwrap_or_default()
		.trim();

	if host.is_empty() {
		None
	} else {
		Some(host.to_string())
	}
}

/// Build a web URL for a commit on the configured GitLab repository.
#[must_use]
pub fn gitlab_commit_url(source: &SourceConfiguration, sha: &str) -> String {
	format!(
		"{}/{}/{}/-/commit/{sha}",
		gitlab_host(source).trim_end_matches('/'),
		source.owner,
		source.repo
	)
}

/// Apply GitLab provider metadata and commit URLs to prepared changesets.
pub fn annotate_changeset_context(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	let host = gitlab_host_name(source);
	let capabilities = gitlab_hosting_capabilities();

	for changeset in changesets {
		let Some(context) = changeset.context.as_mut() else {
			continue;
		};

		context.provider = HostingProviderKind::GitLab;
		context.host.clone_from(&host);
		context.capabilities = capabilities.clone();

		for revision in [&mut context.introduced, &mut context.last_updated] {
			let Some(revision) = revision.as_mut() else {
				continue;
			};

			if let Some(commit) = revision.commit.as_mut() {
				commit.provider = HostingProviderKind::GitLab;
				commit.host.clone_from(&host);
				commit.url = Some(gitlab_commit_url(source, &commit.sha));
			}

			if let Some(actor) = revision.actor.as_mut() {
				actor.provider = HostingProviderKind::GitLab;
				actor.host.clone_from(&host);
			}
		}
	}
}

/// Enrich changeset context for GitLab-backed workspaces.
///
/// GitLab currently exposes only local annotations, so this delegates to
/// [`annotate_changeset_context`].
#[tracing::instrument(skip_all)]
pub fn enrich_changeset_context(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	annotate_changeset_context(source, changesets);
}

/// Validate that a source configuration is compatible with the GitLab provider.
#[must_use = "the validation result must be checked"]
pub fn validate_source_configuration(source: &SourceConfiguration) -> MonochangeResult<()> {
	if source.releases.draft {
		return Err(MonochangeError::Config(
			"[source.releases].draft is not supported for `provider = \"gitlab\"`".to_string(),
		));
	}

	if source.releases.prerelease {
		return Err(MonochangeError::Config(
			"[source.releases].prerelease is not supported for `provider = \"gitlab\"`".to_string(),
		));
	}

	if source.releases.generate_notes
		|| matches!(
			source.releases.source,
			ProviderReleaseNotesSource::GitHubGenerated
		) {
		return Err(MonochangeError::Config(
			"provider-generated release notes are not supported for `provider = \"gitlab\"`; use `source = \"monochange\"`"
				.to_string(),
		));
	}

	if source.pull_requests.auto_merge {
		return Err(MonochangeError::Config(
			"[source.pull_requests].auto_merge is not supported for `provider = \"gitlab\"`"
				.to_string(),
		));
	}

	Ok(())
}

#[derive(Debug, Serialize)]
struct GitLabReleaseCreatePayload<'a> {
	name: &'a str,
	tag_name: &'a str,
	description: Option<&'a str>,
	#[serde(rename = "ref")]
	ref_: &'a str,
}

#[derive(Debug, Serialize)]
struct GitLabReleaseUpdatePayload<'a> {
	name: &'a str,
	description: Option<&'a str>,
}

#[derive(Debug, Serialize)]
struct GitLabMergeRequestPayload<'a> {
	title: &'a str,
	source_branch: &'a str,
	target_branch: &'a str,
	description: &'a str,
	labels: &'a str,
}

#[derive(Debug, Serialize)]
struct GitLabMergeRequestUpdatePayload<'a> {
	title: &'a str,
	target_branch: &'a str,
	description: &'a str,
	labels: &'a str,
}

#[derive(Debug, Deserialize)]
struct GitLabReleaseResponse {
	web_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitLabMergeRequestResponse {
	iid: u64,
	web_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitLabExistingMergeRequest {
	iid: u64,
	web_url: Option<String>,
	title: String,
	description: Option<String>,
	target_branch: String,
	#[serde(default)]
	source_branch: Option<String>,
	/// Project holding the source branch; differs from `target_project_id` for
	/// merge requests opened from a fork.
	#[serde(default)]
	source_project_id: Option<u64>,
	#[serde(default)]
	target_project_id: Option<u64>,
	#[serde(default)]
	labels: Vec<String>,
	sha: Option<String>,
}

#[derive(Debug, Serialize)]
struct GitLabMergeRequestStatePayload<'a> {
	state_event: &'a str,
}

fn gitlab_host(source: &SourceConfiguration) -> &str {
	source
		.host
		.as_deref()
		.unwrap_or("https://gitlab.com")
		.trim_end_matches('/')
}

/// Build the public release URL for a tag on the configured GitLab repository.
#[must_use]
pub fn tag_url(source: &SourceConfiguration, tag_name: &str) -> String {
	let host = gitlab_host(source);
	format!(
		"{host}/{}/{}/-/releases/{tag_name}",
		source.owner, source.repo
	)
}

/// Build the comparison URL between two tags on the configured GitLab repository.
#[must_use]
pub fn compare_url(source: &SourceConfiguration, previous_tag: &str, current_tag: &str) -> String {
	let host = gitlab_host(source);
	format!(
		"{host}/{}/{}/-/compare/{previous_tag}...{current_tag}",
		source.owner, source.repo
	)
}

/// Convert releasable targets into provider-specific GitLab release requests.
#[must_use]
pub fn build_release_requests(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> Vec<SourceReleaseRequest> {
	manifest
		.release_targets
		.iter()
		.filter(|target| target.release)
		.map(|target| {
			SourceReleaseRequest {
				provider: SourceProvider::GitLab,
				repository: format!("{}/{}", source.owner, source.repo),
				owner: source.owner.clone(),
				repo: source.repo.clone(),
				target_id: target.id.clone(),
				target_kind: target.kind,
				tag_name: target.tag_name.clone(),
				name: if target.rendered_title.is_empty() {
					target.tag_name.clone()
				} else {
					target.rendered_title.clone()
				},

				body: release_body(source, manifest, target),
				draft: source.releases.draft,
				prerelease: source.releases.prerelease,
				generate_release_notes: source.releases.generate_notes,
			}
		})
		.collect()
}

/// Build the release merge request request for the configured GitLab repository.
#[must_use]
pub fn build_release_pull_request_request(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> SourceChangeRequest {
	let repository = format!("{}/{}", source.owner, source.repo);
	let rendered = release_pull_request_body_for_source(source, manifest);
	SourceChangeRequest {
		provider: SourceProvider::GitLab,
		repository: repository.clone(),
		owner: source.owner.clone(),
		repo: source.repo.clone(),
		base_branch: source.pull_requests.base.clone(),
		head_branch: release_pull_request_branch(
			&source.pull_requests.branch_prefix,
			&manifest.command,
		),
		title: source.pull_requests.title.clone(),
		body: rendered.body,
		labels: source.pull_requests.labels.clone(),
		auto_merge: source.pull_requests.auto_merge,
		commit_message: CommitMessage {
			subject: source.pull_requests.effective_commit_subject(),
			body: None,
		},
		body_truncation: rendered.truncation,
	}
}

/// Publish or update all planned GitLab releases for a manifest.
#[tracing::instrument(skip_all)]
#[must_use = "the publish result must be checked"]
pub async fn publish_release_requests(
	source: &SourceConfiguration,
	requests: &[SourceReleaseRequest],
) -> MonochangeResult<Vec<SourceReleaseOutcome>> {
	let client = build_http_client("GitLab")?;
	let token = gitlab_token()?;
	let headers = auth_headers(&token)?;
	let api_base = gitlab_api_base(source)?;
	let mut outcomes = Vec::with_capacity(requests.len());

	for request in requests {
		outcomes
			.push(publish_release_request(&client, &headers, &api_base, source, request).await?);
	}

	Ok(outcomes)
}

/// Commit, push, and publish the release merge request against GitLab.
#[must_use = "the pull request result must be checked"]
pub async fn publish_release_pull_request(
	source: &SourceConfiguration,
	root: &Path,
	request: &SourceChangeRequest,
	tracked_paths: &[PathBuf],
	no_verify: bool,
	stage_all: bool,
) -> MonochangeResult<SourceChangeRequestOutcome> {
	let lookup_source = source.clone();
	let lookup_request = request.clone();
	let existing_merge_request = tokio::task::spawn(async move {
		let client = build_http_client("GitLab")?;
		let token = gitlab_token()?;
		let headers = auth_headers(&token)?;
		let api_base = gitlab_api_base(&lookup_source)?;
		lookup_existing_merge_request(&client, &headers, &api_base, &lookup_request).await
	});
	git_checkout_branch(
		root,
		&request.head_branch,
		"prepare release merge request branch",
	)
	.await?;
	git_stage_paths(
		root,
		tracked_paths,
		"stage release merge request files",
		stage_all,
	)
	.await?;
	git_commit_paths(
		root,
		&request.commit_message,
		"commit release merge request changes",
		no_verify,
	)
	.await?;
	let head_commit = git_head_commit(root).await?;
	let existing = join_existing_merge_request_lookup(existing_merge_request).await?;
	let head_matches_existing =
		existing.as_ref().and_then(|mr| mr.sha.as_deref()) == Some(head_commit.as_str());

	if !head_matches_existing {
		git_push_branch(
			root,
			&request.head_branch,
			"push release merge request branch",
			no_verify,
		)
		.await?;
	}

	let client = build_http_client("GitLab")?;
	let token = gitlab_token()?;
	let headers = auth_headers(&token)?;
	let api_base = gitlab_api_base(source)?;
	publish_merge_request_with_existing(
		&client,
		&headers,
		&api_base,
		request,
		existing.as_ref(),
		&head_commit,
	)
	.await
}

/// Close the open release merge request of a cohort with nothing to release.
///
/// Only a merge request from the cohort's exact source branch in this project,
/// targeting the release base and marked as managed by the cohort, is closed.
///
/// # Errors
///
/// Returns an error when no GitLab token is set or GitLab rejects a request.
#[must_use = "the close result must be checked"]
pub async fn close_cohort_merge_request(
	source: &SourceConfiguration,
	request: &CohortCloseRequest,
) -> MonochangeResult<CohortCloseOutcome> {
	let client = build_http_client("GitLab")?;
	let token = gitlab_token()?;
	let headers = auth_headers(&token)?;
	let api_base = gitlab_api_base(source)?;
	let list_url = open_merge_requests_url(
		&api_base,
		&request.owner,
		&request.repo,
		&request.head_branch,
		&request.base_branch,
	);
	let Some(merge_request) = find_in_json_pages(
		&client,
		&headers,
		&list_url,
		"GitLab",
		|merge_request: &GitLabExistingMergeRequest| {
			let head = merge_request.source_branch.as_deref().unwrap_or_default();

			request.matches_branches(head, &merge_request.target_branch)
				&& merge_request.source_project_id.is_some()
				&& merge_request.source_project_id == merge_request.target_project_id
		},
	)
	.await?
	else {
		return Ok(CohortCloseOutcome::not_found());
	};

	if !request.manages(merge_request.description.as_deref().unwrap_or_default()) {
		return Ok(CohortCloseOutcome::unmanaged(
			merge_request.iid,
			merge_request.web_url,
		));
	}

	let project_id = encode(&format!("{}/{}", request.owner, request.repo)).into_owned();
	let url = format!(
		"{api_base}/projects/{project_id}/merge_requests/{}",
		merge_request.iid
	);
	let payload = GitLabMergeRequestStatePayload {
		state_event: "close",
	};
	let _: serde::de::IgnoredAny = put_json(&client, &headers, &url, &payload, "GitLab").await?;

	Ok(CohortCloseOutcome::closed(
		merge_request.iid,
		merge_request.web_url,
	))
}

async fn publish_release_request(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	source: &SourceConfiguration,
	request: &SourceReleaseRequest,
) -> MonochangeResult<SourceReleaseOutcome> {
	let project_id = encode(&format!("{}/{}", request.owner, request.repo)).into_owned();
	let lookup_url = format!(
		"{api_base}/projects/{project_id}/releases/{}",
		encode(&request.tag_name)
	);
	let create_url = format!("{api_base}/projects/{project_id}/releases");
	let update_url = format!(
		"{api_base}/projects/{project_id}/releases/{}",
		encode(&request.tag_name)
	);
	let existing =
		get_optional_json::<GitLabReleaseResponse>(client, headers, &lookup_url, "GitLab").await?;
	let response: GitLabReleaseResponse = if existing.is_some() {
		patch_json(
			client,
			headers,
			&update_url,
			&GitLabReleaseUpdatePayload {
				name: &request.name,
				description: request.body.as_deref(),
			},
			"GitLab",
		)
		.await?
	} else {
		post_json(
			client,
			headers,
			&create_url,
			&GitLabReleaseCreatePayload {
				name: &request.name,
				tag_name: &request.tag_name,
				description: request.body.as_deref(),
				ref_: &source.pull_requests.base,
			},
			"GitLab",
		)
		.await?
	};

	Ok(SourceReleaseOutcome {
		provider: SourceProvider::GitLab,
		repository: request.repository.clone(),
		tag_name: request.tag_name.clone(),
		operation: if existing.is_some() {
			SourceReleaseOperation::Updated
		} else {
			SourceReleaseOperation::Created
		},

		url: response.web_url,
	})
}

#[cfg_attr(not(test), allow(dead_code))]
async fn publish_merge_request(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	request: &SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequestOutcome> {
	let existing = lookup_existing_merge_request(client, headers, api_base, request).await?;
	publish_merge_request_with_existing(client, headers, api_base, request, existing.as_ref(), "")
		.await
}

async fn publish_merge_request_with_existing(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	request: &SourceChangeRequest,
	existing: Option<&GitLabExistingMergeRequest>,
	head_commit: &str,
) -> MonochangeResult<SourceChangeRequestOutcome> {
	let labels = request.labels.join(",");
	let labels_match = existing.is_some_and(|merge_request| {
		let mut existing_labels = merge_request.labels.clone();
		existing_labels.sort();
		existing_labels.dedup();
		let mut requested_labels = request.labels.clone();
		requested_labels.sort();
		requested_labels.dedup();
		existing_labels == requested_labels
	});
	let content_matches = existing.is_some_and(|merge_request| {
		merge_request.title == request.title
			&& merge_request.description.as_deref().unwrap_or_default() == request.body
			&& merge_request.target_branch == request.base_branch
	});
	let head_matches_existing =
		existing.and_then(|merge_request| merge_request.sha.as_deref()) == Some(head_commit);
	let project_id = encode(&format!("{}/{}", request.owner, request.repo)).into_owned();
	let create_url = format!("{api_base}/projects/{project_id}/merge_requests");

	let response: GitLabMergeRequestResponse = match existing {
		Some(existing_mr) if content_matches && labels_match => {
			GitLabMergeRequestResponse {
				iid: existing_mr.iid,
				web_url: existing_mr.web_url.clone(),
			}
		}

		Some(existing_mr) => {
			let update_url = format!(
				"{api_base}/projects/{project_id}/merge_requests/{}",
				existing_mr.iid
			);
			let update_payload = GitLabMergeRequestUpdatePayload {
				title: &request.title,
				target_branch: &request.base_branch,
				description: &request.body,
				labels: &labels,
			};

			put_json(client, headers, &update_url, &update_payload, "GitLab").await?
		}
		None => {
			let payload = GitLabMergeRequestPayload {
				title: &request.title,
				source_branch: &request.head_branch,
				target_branch: &request.base_branch,
				description: &request.body,
				labels: &labels,
			};

			post_json(client, headers, &create_url, &payload, "GitLab").await?
		}
	};

	let outcome = SourceChangeRequestOutcome {
		provider: SourceProvider::GitLab,
		repository: request.repository.clone(),
		number: response.iid,
		head_branch: request.head_branch.clone(),

		operation: match existing {
			None => SourceChangeRequestOperation::Created,

			Some(_) if content_matches && labels_match && head_matches_existing => {
				SourceChangeRequestOperation::Skipped
			}

			Some(_) => SourceChangeRequestOperation::Updated,
		},

		url: response.web_url,
	};

	Ok(outcome)
}

async fn lookup_existing_merge_request(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	request: &SourceChangeRequest,
) -> MonochangeResult<Option<GitLabExistingMergeRequest>> {
	let list_url = open_merge_requests_url(
		api_base,
		&request.owner,
		&request.repo,
		&request.head_branch,
		&request.base_branch,
	);

	// A fork can open a merge request from a branch with the same name.
	find_in_json_pages(
		client,
		headers,
		&list_url,
		"GitLab",
		|merge_request: &GitLabExistingMergeRequest| {
			merge_request.source_project_id == merge_request.target_project_id
		},
	)
	.await
}

/// List open merge requests from `head_branch` into `base_branch`, including
/// those opened from forks.
fn open_merge_requests_url(
	api_base: &str,
	owner: &str,
	repo: &str,
	head_branch: &str,
	base_branch: &str,
) -> String {
	let project_id = encode(&format!("{owner}/{repo}")).into_owned();

	format!(
		"{api_base}/projects/{project_id}/merge_requests?state=opened&source_branch={}&target_branch={}&per_page=100",
		encode(head_branch),
		encode(base_branch),
	)
}

async fn join_existing_merge_request_lookup(
	handle: tokio::task::JoinHandle<MonochangeResult<Option<GitLabExistingMergeRequest>>>,
) -> MonochangeResult<Option<GitLabExistingMergeRequest>> {
	handle.await.map_err(|_| {
		MonochangeError::Config("failed to join GitLab merge request lookup task".to_string())
	})?
}

fn gitlab_token() -> MonochangeResult<String> {
	env::var("GITLAB_TOKEN")
		.or_else(|_| env::var("GL_TOKEN"))
		.map_err(|_| {
			MonochangeError::Config(
				"set `GITLAB_TOKEN` (or `GL_TOKEN`) before running GitLab automation".to_string(),
			)
		})
}

#[allow(clippy::unnecessary_wraps)]
fn gitlab_api_base(source: &SourceConfiguration) -> MonochangeResult<String> {
	if let Some(api_url) = &source.api_url {
		return Ok(api_url.trim_end_matches('/').to_string());
	}

	let host = source
		.host
		.as_deref()
		.unwrap_or("https://gitlab.com")
		.trim_end_matches('/');
	Ok(format!("{host}/api/v4"))
}

fn auth_headers(token: &str) -> MonochangeResult<HeaderMap> {
	let mut headers = HeaderMap::new();
	headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
	headers.insert(
		"PRIVATE-TOKEN",
		HeaderValue::from_str(token).map_err(|error| {
			MonochangeError::Config(format!("invalid GitLab token header value: {error}"))
		})?,
	);
	Ok(headers)
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
