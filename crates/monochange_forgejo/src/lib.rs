#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
//! <!-- {=monochangeForgejoCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_forgejo` turns `monochange` release manifests into Forgejo automation requests.
//!
//! Reach for this crate when you want to preview or publish Forgejo releases and release pull requests using the same structured release data that powers changelog files and release manifests.
//!
//! ## Why use it?
//!
//! - derive Forgejo release payloads and release-PR bodies from `monochange`'s structured release manifest
//! - keep Forgejo automation aligned with changelog rendering and release targets
//! - reuse one publishing path for dry-run previews and real repository updates
//!
//! ## Best for
//!
//! - building Forgejo release automation on top of prepared monochange release state
//! - previewing would-be Forgejo releases and release PRs in CI before publishing
//! - self-hosted Forgejo instances that need the same release workflow as GitHub or GitLab
//!
//! ## Public entry points
//!
//! - `build_release_requests(source, manifest)` builds release payloads from prepared release state
//! - `build_release_pull_request_request(source, manifest)` builds a pull-request payload for the release
//! - `validate_source_configuration(source)` validates Forgejo-specific source config
//! - `source_capabilities()` returns provider feature flags
//! <!-- {/monochangeForgejoCrateDocs} -->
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
use monochange_hosting::release_body;
use monochange_hosting::release_pull_request_body_for_source;
use monochange_hosting::release_pull_request_branch;
use reqwest::Client;
use reqwest::header::AUTHORIZATION;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use serde::Deserialize;
use serde::Serialize;
use urlencoding::encode;

/// Return the hosted-source capabilities supported by the Forgejo provider.
#[must_use]
pub const fn source_capabilities() -> SourceCapabilities {
	SourceCapabilities {
		draft_releases: true,
		prereleases: true,
		generated_release_notes: false,
		auto_merge_change_requests: false,
		released_issue_comments: false,
		requires_host: true,
	}
}

/// Shared Forgejo hosted-source adapter instance used by the workspace.
pub static HOSTED_SOURCE_ADAPTER: ForgejoHostedSourceAdapter = ForgejoHostedSourceAdapter;

/// Hosted-source adapter for Forgejo repositories.
pub struct ForgejoHostedSourceAdapter;

#[async_trait::async_trait]
impl HostedSourceAdapter for ForgejoHostedSourceAdapter {
	fn provider(&self) -> SourceProvider {
		SourceProvider::Forgejo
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

/// Return the hosting metadata features available from Forgejo changeset context.
#[must_use]
pub const fn forgejo_hosting_capabilities() -> HostingCapabilities {
	HostingCapabilities {
		commit_web_urls: true,
		actor_profiles: false,
		review_request_lookup: false,
		related_issues: false,
		issue_comments: false,
	}
}

/// Extract the host name used for rendered Forgejo links.
#[must_use]
pub fn forgejo_host_name(source: &SourceConfiguration) -> Option<String> {
	let host = forgejo_host(source)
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

/// Build a web URL for a commit on the configured Forgejo repository.
#[must_use]
pub fn forgejo_commit_url(source: &SourceConfiguration, sha: &str) -> String {
	format!(
		"{}/{}/{}/commit/{sha}",
		forgejo_host(source).trim_end_matches('/'),
		source.owner,
		source.repo
	)
}

/// Apply Forgejo provider metadata and commit URLs to prepared changesets.
pub fn annotate_changeset_context(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	let host = forgejo_host_name(source);
	let capabilities = forgejo_hosting_capabilities();

	for changeset in changesets {
		let Some(context) = changeset.context.as_mut() else {
			continue;
		};

		context.provider = HostingProviderKind::Forgejo;
		context.host.clone_from(&host);
		context.capabilities = capabilities.clone();

		for revision in [&mut context.introduced, &mut context.last_updated] {
			let Some(revision) = revision.as_mut() else {
				continue;
			};

			if let Some(commit) = revision.commit.as_mut() {
				commit.provider = HostingProviderKind::Forgejo;
				commit.host.clone_from(&host);
				commit.url = Some(forgejo_commit_url(source, &commit.sha));
			}

			if let Some(actor) = revision.actor.as_mut() {
				actor.provider = HostingProviderKind::Forgejo;
				actor.host.clone_from(&host);
			}
		}
	}
}

/// Enrich changeset context for Forgejo-backed workspaces.
///
/// Forgejo currently exposes only local annotations, so this delegates to
/// [`annotate_changeset_context`].
#[tracing::instrument(skip_all)]
pub fn enrich_changeset_context(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	annotate_changeset_context(source, changesets);
}

/// Validate that a source configuration is compatible with the Forgejo provider.
#[must_use = "the validation result must be checked"]
pub fn validate_source_configuration(source: &SourceConfiguration) -> MonochangeResult<()> {
	if source.host.as_deref().is_none_or(str::is_empty) {
		return Err(MonochangeError::Config(
			"[source].host must be set for `provider = \"forgejo\"`".to_string(),
		));
	}

	if source.releases.generate_notes
		|| matches!(
			source.releases.source,
			ProviderReleaseNotesSource::GitHubGenerated
		) {
		return Err(MonochangeError::Config(
			"provider-generated release notes are not supported for `provider = \"forgejo\"`; use `source = \"monochange\"`"
				.to_string(),
		));
	}

	if source.pull_requests.auto_merge {
		return Err(MonochangeError::Config(
			"[source.pull_requests].auto_merge is not supported for `provider = \"forgejo\"`"
				.to_string(),
		));
	}

	Ok(())
}

#[derive(Debug, Serialize)]
struct ForgejoReleasePayload<'a> {
	tag_name: &'a str,
	name: &'a str,
	body: Option<&'a str>,
	draft: bool,
	prerelease: bool,
	target_commitish: &'a str,
}

#[derive(Debug, Serialize)]
struct ForgejoPullRequestPayload<'a> {
	title: &'a str,
	head: &'a str,
	base: &'a str,
	body: &'a str,
}

#[derive(Debug, Serialize)]
struct ForgejoPullRequestUpdatePayload<'a> {
	title: &'a str,
	body: &'a str,
	base: &'a str,
}

#[derive(Debug, Serialize)]
struct ForgejoLabelsPayload<'a> {
	labels: &'a [String],
}

#[derive(Debug, Deserialize)]
struct ForgejoReleaseResponse {
	html_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ForgejoPullRequestResponse {
	number: u64,
	html_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ForgejoExistingPullRequestLabel {
	name: String,
}

#[derive(Debug, Deserialize)]
struct ForgejoExistingPullRequestBase {
	#[serde(rename = "ref")]
	ref_name: String,
}

#[derive(Debug, Deserialize)]
struct ForgejoExistingPullRequestHead {
	#[serde(rename = "ref", default)]
	ref_name: Option<String>,
	sha: Option<String>,
	/// Repository holding the head branch; `null` once a fork is deleted.
	#[serde(default)]
	repo: Option<ForgejoExistingPullRequestRepository>,
}

#[derive(Debug, Deserialize)]
struct ForgejoExistingPullRequestRepository {
	full_name: String,
}

#[derive(Debug, Serialize)]
struct ForgejoPullRequestStatePayload<'a> {
	state: &'a str,
}

#[derive(Debug, Deserialize)]
struct ForgejoExistingPullRequest {
	number: u64,
	html_url: Option<String>,
	title: String,
	body: Option<String>,
	base: ForgejoExistingPullRequestBase,
	head: ForgejoExistingPullRequestHead,
	#[serde(default)]
	labels: Vec<ForgejoExistingPullRequestLabel>,
}

fn forgejo_host(source: &SourceConfiguration) -> &str {
	source
		.host
		.as_deref()
		.unwrap_or("https://forgejo.com")
		.trim_end_matches('/')
}

/// Build the public release URL for a tag on the configured Forgejo repository.
#[must_use]
pub fn tag_url(source: &SourceConfiguration, tag_name: &str) -> String {
	let host = forgejo_host(source);
	format!(
		"{host}/{}/{}/releases/tag/{tag_name}",
		source.owner, source.repo
	)
}

/// Build the comparison URL between two tags on the configured Forgejo repository.
#[must_use]
pub fn compare_url(source: &SourceConfiguration, previous_tag: &str, current_tag: &str) -> String {
	let host = forgejo_host(source);
	format!(
		"{host}/{}/{}/compare/{previous_tag}...{current_tag}",
		source.owner, source.repo
	)
}

/// Convert releasable targets into provider-specific Forgejo release requests.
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
				provider: SourceProvider::Forgejo,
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
				prerelease: source.releases.prerelease
					|| monochange_core::is_prerelease_version(&target.version),
				generate_release_notes: source.releases.generate_notes,
			}
		})
		.collect()
}

/// Build the release pull request request for the configured Forgejo repository.
#[must_use]
pub fn build_release_pull_request_request(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> SourceChangeRequest {
	let repository = format!("{}/{}", source.owner, source.repo);
	let rendered = release_pull_request_body_for_source(source, manifest);
	SourceChangeRequest {
		provider: SourceProvider::Forgejo,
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

/// Publish or update all planned Forgejo releases for a manifest.
#[tracing::instrument(skip_all)]
#[must_use = "the publish result must be checked"]
pub async fn publish_release_requests(
	source: &SourceConfiguration,
	requests: &[SourceReleaseRequest],
) -> MonochangeResult<Vec<SourceReleaseOutcome>> {
	let client = build_http_client("Forgejo")?;
	let token = forgejo_token()?;
	let headers = auth_headers(&token)?;
	let api_base = forgejo_api_base(source)?;
	let mut outcomes = Vec::with_capacity(requests.len());

	for request in requests {
		outcomes
			.push(publish_release_request(&client, &headers, &api_base, source, request).await?);
	}

	Ok(outcomes)
}

/// Commit, push, and publish the release pull request against Forgejo.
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
	let existing_pull_request = tokio::spawn(async move {
		let client = build_http_client("Forgejo")?;
		let token = forgejo_token()?;
		let headers = auth_headers(&token)?;
		let api_base = forgejo_api_base(&lookup_source)?;
		lookup_existing_pull_request(&client, &headers, &api_base, &lookup_request).await
	});
	git_checkout_branch(
		root,
		&request.head_branch,
		"prepare release pull request branch",
	)
	.await?;
	git_stage_paths(
		root,
		tracked_paths,
		"stage release pull request files",
		stage_all,
	)
	.await?;
	git_commit_paths(
		root,
		&request.commit_message,
		"commit release pull request changes",
		no_verify,
	)
	.await?;
	let head_commit = git_head_commit(root).await?;
	let existing = join_existing_pull_request_lookup(existing_pull_request).await?;
	let head_matches_existing = existing
		.as_ref()
		.and_then(|pull_request| pull_request.head.sha.as_deref())
		== Some(head_commit.as_str());

	if !head_matches_existing {
		git_push_branch(
			root,
			&request.head_branch,
			"push release pull request branch",
			no_verify,
		)
		.await?;
	}

	let client = build_http_client("Forgejo")?;
	let token = forgejo_token()?;
	let headers = auth_headers(&token)?;
	let api_base = forgejo_api_base(source)?;
	publish_pull_request_with_existing(
		&client,
		&headers,
		&api_base,
		request,
		existing.as_ref(),
		&head_commit,
	)
	.await
}

/// Close the open release pull request of a cohort with nothing to release.
///
/// Only a pull request from the cohort's exact head branch in this repository,
/// targeting the release base and marked as managed by the cohort, is closed.
///
/// # Errors
///
/// Returns an error when `FORGEJO_TOKEN` is unset or Forgejo rejects a request.
#[must_use = "the close result must be checked"]
pub async fn close_cohort_pull_request(
	source: &SourceConfiguration,
	request: &CohortCloseRequest,
) -> MonochangeResult<CohortCloseOutcome> {
	let client = build_http_client("Forgejo")?;
	let token = forgejo_token()?;
	let headers = auth_headers(&token)?;
	let api_base = forgejo_api_base(source)?;
	let list_url = open_pull_requests_url(
		&api_base,
		&request.owner,
		&request.repo,
		&request.head_branch,
		&request.base_branch,
	);
	let Some(pull) = find_in_json_pages(
		&client,
		&headers,
		&list_url,
		"Forgejo",
		|pull: &ForgejoExistingPullRequest| {
			let head = pull.head.ref_name.as_deref().unwrap_or_default();

			request.matches_branches(head, &pull.base.ref_name)
				&& pull
					.head
					.repo
					.as_ref()
					.is_some_and(|repo| request.is_repository(&repo.full_name))
		},
	)
	.await?
	else {
		return Ok(CohortCloseOutcome::not_found());
	};

	if !request.manages(pull.body.as_deref().unwrap_or_default()) {
		return Ok(CohortCloseOutcome::unmanaged(pull.number, pull.html_url));
	}

	let url = format!(
		"{api_base}/repos/{}/{}/pulls/{}",
		request.owner, request.repo, pull.number
	);
	let payload = ForgejoPullRequestStatePayload { state: "closed" };
	let _: serde::de::IgnoredAny = patch_json(&client, &headers, &url, &payload, "Forgejo").await?;

	Ok(CohortCloseOutcome::closed(pull.number, pull.html_url))
}

async fn publish_release_request(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	source: &SourceConfiguration,
	request: &SourceReleaseRequest,
) -> MonochangeResult<SourceReleaseOutcome> {
	let lookup_url = format!(
		"{api_base}/repos/{}/{}/releases/tags/{}",
		request.owner,
		request.repo,
		encode(&request.tag_name)
	);
	let existing =
		get_optional_json::<ForgejoReleaseResponse>(client, headers, &lookup_url, "Forgejo")
			.await?;
	let response: ForgejoReleaseResponse = if existing.is_some() {
		let update_url = format!(
			"{api_base}/repos/{}/{}/releases/tags/{}",
			request.owner,
			request.repo,
			encode(&request.tag_name)
		);
		patch_json(
			client,
			headers,
			&update_url,
			&ForgejoReleasePayload {
				tag_name: &request.tag_name,
				name: &request.name,
				body: request.body.as_deref(),
				draft: request.draft,
				prerelease: request.prerelease,
				target_commitish: &source.pull_requests.base,
			},
			"Forgejo",
		)
		.await?
	} else {
		let create_url = format!(
			"{api_base}/repos/{}/{}/releases",
			request.owner, request.repo
		);
		post_json(
			client,
			headers,
			&create_url,
			&ForgejoReleasePayload {
				tag_name: &request.tag_name,
				name: &request.name,
				body: request.body.as_deref(),
				draft: request.draft,
				prerelease: request.prerelease,
				target_commitish: &source.pull_requests.base,
			},
			"Forgejo",
		)
		.await?
	};

	Ok(SourceReleaseOutcome {
		provider: SourceProvider::Forgejo,
		repository: request.repository.clone(),
		tag_name: request.tag_name.clone(),
		operation: if existing.is_some() {
			SourceReleaseOperation::Updated
		} else {
			SourceReleaseOperation::Created
		},

		url: response.html_url,
	})
}

#[cfg_attr(not(test), allow(dead_code))]
async fn publish_pull_request(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	request: &SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequestOutcome> {
	let existing = lookup_existing_pull_request(client, headers, api_base, request).await?;
	publish_pull_request_with_existing(client, headers, api_base, request, existing.as_ref(), "")
		.await
}

async fn publish_pull_request_with_existing(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	request: &SourceChangeRequest,
	existing: Option<&ForgejoExistingPullRequest>,
	head_commit: &str,
) -> MonochangeResult<SourceChangeRequestOutcome> {
	let labels_match = existing.is_some_and(|pull_request| {
		request.labels.iter().all(|label| {
			pull_request
				.labels
				.iter()
				.any(|existing_label| existing_label.name == *label)
		})
	});
	let content_matches = existing.is_some_and(|pull_request| {
		pull_request.title == request.title
			&& pull_request.body.as_deref().unwrap_or_default() == request.body
			&& pull_request.base.ref_name == request.base_branch
	});
	let head_matches_existing =
		existing.and_then(|pull_request| pull_request.head.sha.as_deref()) == Some(head_commit);

	let response: ForgejoPullRequestResponse = match existing {
		Some(existing_pr) if content_matches => {
			ForgejoPullRequestResponse {
				number: existing_pr.number,
				html_url: existing_pr.html_url.clone(),
			}
		}

		Some(existing_pr) => {
			let update_url = format!(
				"{api_base}/repos/{}/{}/pulls/{}",
				request.owner, request.repo, existing_pr.number
			);
			let update_payload = ForgejoPullRequestUpdatePayload {
				title: &request.title,
				body: &request.body,
				base: &request.base_branch,
			};

			patch_json(client, headers, &update_url, &update_payload, "Forgejo").await?
		}
		None => {
			let create_url = format!("{api_base}/repos/{}/{}/pulls", request.owner, request.repo);
			let payload = ForgejoPullRequestPayload {
				title: &request.title,
				head: &request.head_branch,
				base: &request.base_branch,
				body: &request.body,
			};

			post_json(client, headers, &create_url, &payload, "Forgejo").await?
		}
	};

	if !request.labels.is_empty() && !labels_match {
		let labels_url = format!(
			"{api_base}/repos/{}/{}/issues/{}/labels",
			request.owner, request.repo, response.number
		);
		let _: serde_json::Value = post_json(
			client,
			headers,
			&labels_url,
			&ForgejoLabelsPayload {
				labels: &request.labels,
			},
			"Forgejo",
		)
		.await?;
	}

	Ok(SourceChangeRequestOutcome {
		provider: SourceProvider::Forgejo,
		repository: request.repository.clone(),
		number: response.number,
		head_branch: request.head_branch.clone(),
		operation: match existing {
			None => SourceChangeRequestOperation::Created,
			Some(_) if content_matches && labels_match && head_matches_existing => {
				SourceChangeRequestOperation::Skipped
			}

			Some(_) => SourceChangeRequestOperation::Updated,
		},

		url: response.html_url,
	})
}

async fn lookup_existing_pull_request(
	client: &Client,
	headers: &HeaderMap,
	api_base: &str,
	request: &SourceChangeRequest,
) -> MonochangeResult<Option<ForgejoExistingPullRequest>> {
	let list_url = open_pull_requests_url(
		api_base,
		&request.owner,
		&request.repo,
		&request.head_branch,
		&request.base_branch,
	);
	let repository = format!("{}/{}", request.owner, request.repo);

	find_in_json_pages(
		client,
		headers,
		&list_url,
		"Forgejo",
		|pull: &ForgejoExistingPullRequest| {
			pull.base.ref_name == request.base_branch
				&& pull
					.head
					.ref_name
					.as_ref()
					.is_none_or(|head| *head == request.head_branch)
				&& pull
					.head
					.repo
					.as_ref()
					.is_none_or(|repo| repo.full_name.eq_ignore_ascii_case(&repository))
		},
	)
	.await
}

/// List open pull requests, narrowed to `head_branch` into `base_branch` on
/// servers that support those filters.
///
/// Forgejo ignores query parameters it does not know, so callers must still check
/// the branches of every result.
fn open_pull_requests_url(
	api_base: &str,
	owner: &str,
	repo: &str,
	head_branch: &str,
	base_branch: &str,
) -> String {
	format!(
		"{api_base}/repos/{owner}/{repo}/pulls?state=open&head={}:{}&base={}&limit=50",
		encode(owner),
		encode(head_branch),
		encode(base_branch),
	)
}

async fn join_existing_pull_request_lookup(
	handle: tokio::task::JoinHandle<MonochangeResult<Option<ForgejoExistingPullRequest>>>,
) -> MonochangeResult<Option<ForgejoExistingPullRequest>> {
	handle.await.map_err(|_| {
		MonochangeError::Config("failed to join Forgejo pull request lookup task".to_string())
	})?
}

fn forgejo_token() -> MonochangeResult<String> {
	env::var("FORGEJO_TOKEN").map_err(|_| {
		MonochangeError::Config("set `FORGEJO_TOKEN` before running Forgejo automation".to_string())
	})
}

fn forgejo_api_base(source: &SourceConfiguration) -> MonochangeResult<String> {
	if let Some(api_url) = &source.api_url {
		return Ok(api_url.trim_end_matches('/').to_string());
	}

	let host = source.host.as_deref().ok_or_else(|| {
		MonochangeError::Config(
			"[source].host must be set for `provider = \"forgejo\"`".to_string(),
		)
	})?;
	Ok(format!("{}/api/v1", host.trim_end_matches('/')))
}

fn auth_headers(token: &str) -> MonochangeResult<HeaderMap> {
	let mut headers = HeaderMap::new();
	headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
	headers.insert(
		AUTHORIZATION,
		HeaderValue::from_str(&format!("token {token}")).map_err(|error| {
			MonochangeError::Config(format!("invalid Forgejo token header value: {error}"))
		})?,
	);
	Ok(headers)
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
