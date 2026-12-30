#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeGithubCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_github` turns `monochange` release manifests into GitHub automation requests.
//!
//! Reach for this crate when you want to preview or publish GitHub releases and release pull requests using the same structured release data that powers changelog files and release manifests.
//!
//! ## Why use it?
//!
//! - derive GitHub release payloads and release-PR bodies from `monochange`'s structured release manifest
//! - keep GitHub automation aligned with changelog rendering and release targets
//! - reuse one publishing path for dry-run previews and real repository updates
//!
//! ## Best for
//!
//! - building GitHub release automation on top of prepared monochange release state
//! - previewing would-be GitHub releases and release PRs in CI before publishing
//! - converting grouped or package release targets into repository automation payloads
//!
//! ## Public entry points
//!
//! - `build_release_requests(config, manifest)` converts a release manifest into GitHub release requests
//! - `publish_release_requests(requests)` publishes requests through the GitHub API via `octocrab`
//! - `build_release_pull_request_request(config, manifest)` converts a release manifest into a GitHub release-PR request
//! - `publish_release_pull_request(root, request, tracked_paths)` creates or updates a release PR through `git` and the GitHub API
//!
//! ## Example
//!
//! ```rust
//! use monochange_core::ProviderMergeRequestSettings;
//! use monochange_core::ProviderReleaseSettings;
//! use monochange_core::SourceConfiguration;
//! use monochange_core::SourceProvider;
//! use monochange_core::ReleaseManifest;
//! use monochange_core::ReleaseManifestPlan;
//! use monochange_core::ReleaseManifestTarget;
//! use monochange_core::ReleaseOwnerKind;
//! use monochange_core::VersionFormat;
//! use monochange_github::build_release_requests;
//!
//! let manifest = ReleaseManifest {
//!     command: "release".to_string(),
//!     dry_run: true,
//!     version: Some("1.2.0".to_string()),
//!     group_version: Some("1.2.0".to_string()),
//!     release_targets: vec![ReleaseManifestTarget {
//!         id: "sdk".to_string(),
//!         kind: ReleaseOwnerKind::Group,
//!         version: "1.2.0".to_string(),
//!         tag: true,
//!         release: true,
//!         version_format: VersionFormat::Primary,
//!         tag_name: "v1.2.0".to_string(),
//!         members: vec!["core".to_string(), "app".to_string()],
//!         rendered_title: "1.2.0 (2026-04-06)".to_string(),
//!         rendered_changelog_title: "[1.2.0](https://example.com) (2026-04-06)".to_string(),
//!         floating_tags: Vec::new(),
//!     }],
//!     released_packages: vec!["workflow-core".to_string(), "workflow-app".to_string()],
//!     package_publications: Vec::new(),
//!     changed_files: Vec::new(),
//!     changesets: Vec::new(),
//!     changelogs: Vec::new(),
//!     deleted_changesets: Vec::new(),
//!     values: std::collections::BTreeMap::new(),
//!     labels: std::collections::BTreeMap::new(),
//!     label_inputs: monochange_core::versioning::LabelInputs::default(),
//!     plan: ReleaseManifestPlan {
//!         workspace_root: std::path::PathBuf::from("."),
//!         decisions: Vec::new(),
//!         groups: Vec::new(),
//!         warnings: Vec::new(),
//!         unresolved_items: Vec::new(),
//!         compatibility_evidence: Vec::new(),
//!     },
//! };
//! let github = SourceConfiguration {
//!     provider: SourceProvider::GitHub,
//!     owner: "monochange".to_string(),
//!     repo: "monochange".to_string(),
//!     host: None,
//!     api_url: None,
//!     releases: ProviderReleaseSettings::default(),
//!     pull_requests: ProviderMergeRequestSettings::default(),
//! };
//!
//! let requests = build_release_requests(&github, &manifest);
//!
//! assert_eq!(requests.len(), 1);
//! assert_eq!(requests[0].tag_name, "v1.2.0");
//! assert_eq!(requests[0].repository, "monochange/monochange");
//! ```
//! <!-- {/monochangeGithubCrateDocs} -->
mod body;
mod cohort;
mod cut;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
pub use cohort::find_current_cohort_pull_request;
pub use cohort::find_current_hosted_cohort_pull_request;
pub use cut::ActiveCohortCutPullRequest;
pub use cut::find_active_cohort_cut_pull_request;
pub use cut::find_active_cohort_cut_pull_request_by_number;
use monochange_core::ActiveCutPullRequest;
use monochange_core::CommitMessage;
use monochange_core::DiscoveryPathFilter;
use monochange_core::GITHUB_PULL_REQUEST_BODY_LIMIT;
use monochange_core::HostedActorRef;
use monochange_core::HostedActorSourceKind;
use monochange_core::HostedIssueCommentOperation;
use monochange_core::HostedIssueCommentOutcome;
use monochange_core::HostedIssueCommentPlan;
use monochange_core::HostedIssueRef;
use monochange_core::HostedIssueRelationshipKind;
use monochange_core::HostedReviewRequestKind;
use monochange_core::HostedReviewRequestRef;
use monochange_core::HostedSourceAdapter;
use monochange_core::HostedSourceFeatures;
use monochange_core::HostingCapabilities;
use monochange_core::HostingProviderKind;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PreparedChangeset;
use monochange_core::ProviderReleaseNotesSource;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseManifestChangelog;
use monochange_core::ReleaseManifestTarget;
use monochange_core::RetargetOperation;
use monochange_core::RetargetProviderOperation;
use monochange_core::RetargetProviderResult;
use monochange_core::RetargetTagResult;
use monochange_core::SourceCapabilities;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceChangeRequestOperation;
use monochange_core::SourceChangeRequestOutcome;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::SourceReleaseOperation;
use monochange_core::SourceReleaseOutcome;
use monochange_core::SourceReleaseRequest;
use monochange_core::SyncMode;
use monochange_core::git::git_checkout_branch_command;
use monochange_core::git::git_command_output;
use monochange_core::git::git_current_branch;
use monochange_core::git::git_error_detail;
use monochange_core::git::git_head_commit;
use monochange_core::git::git_push_branch_command;
use monochange_core::git::git_stage_all_command;
use monochange_core::git::git_stage_paths_command;
use monochange_core::git::run_command;
use monochange_core::git::run_git_commit_message;
use monochange_core::release_marker::is_only_release_marker;
use monochange_hosting::PROVIDER_HTTP_CONNECT_TIMEOUT;
use monochange_hosting::cohort::CohortCloseOutcome;
use monochange_hosting::cohort::CohortCloseRequest;
use monochange_hosting::cohort::LatestReleasePolicy;
use monochange_hosting::ensure_rustls_provider;
use monochange_hosting::minimal_release_body;
use monochange_hosting::release_pull_request_body_for_source;
use monochange_hosting::release_pull_request_branch;
use monochange_hosting::retry::RetryNotice;
use monochange_hosting::retry::RetryReason;
use monochange_hosting::retry::warn_retry;
use regex::Regex;
use reqwest::Method;
use reqwest::header::ACCEPT;
use reqwest::header::AUTHORIZATION;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderName;
use reqwest::header::HeaderValue;
use reqwest::header::USER_AGENT;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use urlencoding::encode;

pub type GitHubReleaseRequest = SourceReleaseRequest;
pub type GitHubReleaseOperation = SourceReleaseOperation;
pub type GitHubReleaseOutcome = SourceReleaseOutcome;
pub type GitHubPullRequestRequest = SourceChangeRequest;
pub type GitHubPullRequestOperation = SourceChangeRequestOperation;
pub type GitHubPullRequestOutcome = SourceChangeRequestOutcome;

type GitHubVerifiedCommitAttempt = Result<String, String>;

/// Return the hosted-source capabilities supported by the GitHub provider.
#[must_use]
pub const fn source_capabilities() -> SourceCapabilities {
	SourceCapabilities {
		draft_releases: true,
		prereleases: true,
		generated_release_notes: true,
		auto_merge_change_requests: true,
		released_issue_comments: true,
		requires_host: false,
	}
}

/// Validate that a source configuration is compatible with the GitHub provider.
#[must_use = "the validation result must be checked"]
pub fn validate_source_configuration(source: &SourceConfiguration) -> MonochangeResult<()> {
	if source.releases.generate_notes
		&& matches!(
			source.releases.source,
			ProviderReleaseNotesSource::Monochange
		) {
		return Err(MonochangeError::Config(
			"[source.releases].generate_notes cannot be true when `source = \"monochange\"`; choose one release-note source"
				.to_string(),
		));
	}

	Ok(())
}

/// Shared issue-comment planning type for GitHub issue release comments.
pub type GitHubIssueCommentPlan = HostedIssueCommentPlan;
/// Shared issue-comment operation type for GitHub issue release comments.
pub type GitHubIssueCommentOperation = HostedIssueCommentOperation;
/// Shared issue-comment outcome type for GitHub issue release comments.
pub type GitHubIssueCommentOutcome = HostedIssueCommentOutcome;

/// Shared GitHub hosted-source adapter instance used by the workspace.
pub static HOSTED_SOURCE_ADAPTER: GitHubHostedSourceAdapter = GitHubHostedSourceAdapter;

/// Hosted-source adapter for GitHub repositories.
pub struct GitHubHostedSourceAdapter;

#[async_trait::async_trait]
impl HostedSourceAdapter for GitHubHostedSourceAdapter {
	fn provider(&self) -> SourceProvider {
		SourceProvider::GitHub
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
			batched_changeset_context_lookup: true,
			released_issue_comments: true,
			release_retarget_sync: true,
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
		enrich_changeset_context(source, changesets).await;
	}

	fn plan_released_issue_comments(
		&self,
		source: &SourceConfiguration,
		manifest: &ReleaseManifest,
	) -> Vec<HostedIssueCommentPlan> {
		plan_released_issue_comments(source, manifest)
	}

	async fn comment_released_issues(
		&self,
		source: &SourceConfiguration,
		manifest: &ReleaseManifest,
	) -> MonochangeResult<Vec<HostedIssueCommentOutcome>> {
		comment_released_issues(source, manifest).await
	}

	async fn comment_released_issues_with_plans(
		&self,
		source: &SourceConfiguration,
		plans: &[HostedIssueCommentPlan],
	) -> MonochangeResult<Vec<HostedIssueCommentOutcome>> {
		comment_released_issues_with_plans(source, plans).await
	}

	async fn sync_retargeted_releases(
		&self,
		source: &SourceConfiguration,
		tag_results: &[RetargetTagResult],
		dry_run: bool,
	) -> MonochangeResult<Vec<RetargetProviderResult>> {
		sync_retargeted_releases(source, tag_results, dry_run).await
	}
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct GitHubRelatedReviewRequest {
	review_request: HostedReviewRequestRef,
	issues: Vec<HostedIssueRef>,
}

#[derive(Debug, Serialize)]
struct GitHubReleasePayload<'a> {
	tag_name: &'a str,
	name: &'a str,
	body: Option<&'a str>,
	draft: bool,
	prerelease: bool,
	generate_release_notes: bool,
	/// GitHub expects the strings `"true"` and `"false"`; omitted keeps its
	/// default of moving the `Latest` badge to every published release.
	#[serde(skip_serializing_if = "Option::is_none")]
	make_latest: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct GitHubPullRequestPayload<'a> {
	title: &'a str,
	head: &'a str,
	base: &'a str,
	body: &'a str,
	draft: bool,
}

#[derive(Debug, Serialize)]
struct GitHubPullRequestUpdatePayload<'a> {
	title: &'a str,
	body: &'a str,
	base: &'a str,
}

#[derive(Debug, Serialize)]
struct GitHubLabelsPayload<'a> {
	labels: &'a [String],
}

#[derive(Debug, Serialize)]
struct GitHubCreateCommitPayload {
	message: String,
	tree: String,
	parents: Vec<String>,
}

#[derive(Debug, Serialize)]
struct GitHubUpdateRefPayload<'a> {
	sha: &'a str,
	force: bool,
}

#[derive(Debug, Deserialize)]
struct GitHubGitCommitResponse {
	sha: String,
	message: String,
	tree: GitHubGitCommitTree,
	parents: Vec<GitHubGitCommitParent>,
	verification: GitHubGitCommitVerification,
}

#[derive(Debug, Deserialize)]
struct GitHubGitCommitTree {
	sha: String,
}

#[derive(Debug, Deserialize)]
struct GitHubGitCommitParent {
	sha: String,
}

#[derive(Debug, Deserialize)]
struct GitHubGitCommitVerification {
	verified: bool,
	reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubGitRefResponse {
	object: GitHubGitRefObject,
}

#[derive(Debug, Deserialize)]
struct GitHubGitRefObject {
	sha: String,
}

#[derive(Debug, Serialize)]
struct GitHubCreateBlobPayload {
	content: String,
	encoding: &'static str,
}

#[derive(Debug, Deserialize)]
struct GitHubCreateBlobResponse {
	sha: String,
}

#[derive(Debug, Serialize)]
struct GitHubCreateTreePayload<'a> {
	#[serde(skip_serializing_if = "Option::is_none")]
	base_tree: Option<&'a str>,
	tree: Vec<GitHubCreateTreeEntry>,
}

#[derive(Debug, Serialize)]
struct GitHubCreateTreeEntry {
	path: String,
	mode: &'static str,
	#[serde(rename = "type")]
	entry_type: &'static str,
	#[serde(flatten)]
	source: GitHubTreeEntrySource,
}

/// Where a tree entry's blob comes from.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum GitHubTreeEntrySource {
	/// An existing blob. `None` serializes as `"sha": null`, which GitHub
	/// requires to delete the path.
	Sha { sha: Option<String> },
	/// UTF-8 text that GitHub stores as a new blob while creating the tree,
	/// so the file needs no separate blob request.
	Content { content: String },
}

impl GitHubTreeEntrySource {
	/// Bytes of inline content this entry adds to a tree request.
	fn inline_len(&self) -> usize {
		match self {
			Self::Sha { .. } => 0,
			Self::Content { content } => content.len(),
		}
	}
}

#[derive(Debug, Deserialize)]
struct GitHubCreateTreeResponse {
	sha: String,
}

#[derive(Debug, Deserialize)]
struct GitHubExistingPullRequestLabel {
	name: String,
}

#[derive(Debug, Deserialize)]
struct GitHubExistingPullRequestBase {
	#[serde(rename = "ref")]
	ref_name: String,
}

#[derive(Debug, Deserialize)]
struct GitHubExistingPullRequestHead {
	#[serde(rename = "ref", default)]
	ref_name: String,
	sha: Option<String>,
	/// Repository holding the head branch; `null` once a fork is deleted.
	#[serde(default)]
	repo: Option<GitHubExistingPullRequestRepository>,
}

#[derive(Debug, Deserialize)]
struct GitHubExistingPullRequestRepository {
	full_name: String,
}

#[derive(Debug, Deserialize)]
struct GitHubExistingPullRequest {
	number: u64,
	html_url: Option<String>,
	node_id: String,
	title: String,
	body: Option<String>,
	base: GitHubExistingPullRequestBase,
	head: GitHubExistingPullRequestHead,
	#[serde(default)]
	labels: Vec<GitHubExistingPullRequestLabel>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlGreenCommitData {
	repository: Option<GitHubGraphqlGreenCommitRepository>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlGreenCommitRepository {
	#[serde(rename = "ref")]
	git_ref: Option<GitHubGraphqlGreenCommitRef>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlGreenCommitRef {
	target: Option<GitHubGraphqlGreenCommitTarget>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlGreenCommitTarget {
	history: Option<GitHubGraphqlGreenCommitHistory>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlGreenCommitHistory {
	#[serde(default)]
	nodes: Vec<GitHubGraphqlGreenCommitNode>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlGreenCommitNode {
	oid: String,
	#[serde(rename = "statusCheckRollup")]
	status_check_rollup: Option<GitHubGraphqlStatusCheckRollup>,
}

#[derive(Debug, Deserialize)]
struct GitHubGraphqlStatusCheckRollup {
	state: String,
}

#[derive(Debug, Serialize)]
struct GitHubPullRequestBodyUpdatePayload<'a> {
	body: &'a str,
}

#[derive(Debug, Serialize)]
struct GitHubPullRequestStatePayload {
	state: &'static str,
}

#[derive(Debug, Serialize)]
struct GitHubIssueCommentBodyPayload<'a> {
	body: &'a str,
}

#[derive(Debug, Deserialize)]
struct GitHubExistingRelease {
	id: u64,
	html_url: Option<String>,
	target_commitish: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseResponse {
	html_url: Option<String>,
}

#[derive(Debug, Serialize)]
struct GitHubReleaseRetargetPayload<'a> {
	target_commitish: &'a str,
}

#[derive(Debug, Deserialize)]
struct GitHubPullRequestResponse {
	number: u64,
	html_url: Option<String>,
	node_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphqlEnableAutoMergeResponse {
	enable_pull_request_auto_merge: Option<GraphqlPullRequestMutation>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphqlPullRequestMutation {
	pull_request: Option<GraphqlPullRequestNode>,
}

#[derive(Debug, Deserialize)]
struct GraphqlPullRequestNode {
	#[serde(rename = "number")]
	_number: u64,
}

#[derive(Debug, Deserialize)]
struct GitHubIssueCommentResponse {
	html_url: Option<String>,
	body: Option<String>,
}

/// Return the hosting metadata features available from GitHub changeset context.
#[must_use]
pub fn github_hosting_capabilities() -> HostingCapabilities {
	HostingCapabilities {
		commit_web_urls: true,
		actor_profiles: true,
		review_request_lookup: true,
		related_issues: true,
		issue_comments: true,
	}
}

/// Return the GitHub web base URL for building browser links.
#[must_use]
pub fn github_web_base_url() -> String {
	env::var("GITHUB_SERVER_URL").unwrap_or_else(|_| "https://github.com".to_string())
}

/// Extract the host name used for rendered GitHub links.
#[must_use]
pub fn github_host() -> Option<String> {
	let base_url = github_web_base_url();
	let without_scheme = base_url
		.trim_start_matches("https://")
		.trim_start_matches("http://");
	let host = without_scheme.split('/').next().unwrap_or_default().trim();

	if host.is_empty() {
		None
	} else {
		Some(host.to_string())
	}
}

/// Build a web URL for a commit on the configured GitHub repository.
#[must_use]
pub fn github_commit_url(source: &SourceConfiguration, sha: &str) -> String {
	format!(
		"{}/{}/{}/commit/{}",
		github_web_base_url().trim_end_matches('/'),
		source.owner,
		source.repo,
		sha
	)
}

/// Build a web URL for a pull request on the configured GitHub repository.
#[must_use]
pub fn github_pull_request_url(source: &SourceConfiguration, number: u64) -> String {
	format!(
		"{}/{}/{}/pull/{}",
		github_web_base_url().trim_end_matches('/'),
		source.owner,
		source.repo,
		number
	)
}

/// Build a web URL for an issue on the configured GitHub repository.
#[must_use]
pub fn github_issue_url(source: &SourceConfiguration, number: u64) -> String {
	format!(
		"{}/{}/{}/issues/{}",
		github_web_base_url().trim_end_matches('/'),
		source.owner,
		source.repo,
		number
	)
}

/// URL to a specific tag on the GitHub repository.
#[must_use]
pub fn tag_url(source: &SourceConfiguration, tag_name: &str) -> String {
	let base = github_web_base_url();
	let base = source.host.as_deref().unwrap_or(base.trim_end_matches('/'));
	format!(
		"{}/{}/{}/releases/tag/{tag_name}",
		base.trim_end_matches('/'),
		source.owner,
		source.repo
	)
}

/// URL comparing two tags on the GitHub repository.
#[must_use]
pub fn compare_url(source: &SourceConfiguration, previous_tag: &str, current_tag: &str) -> String {
	let base = github_web_base_url();
	let base = source.host.as_deref().unwrap_or(base.trim_end_matches('/'));
	format!(
		"{}/{}/{}/compare/{previous_tag}...{current_tag}",
		base.trim_end_matches('/'),
		source.owner,
		source.repo
	)
}

fn apply_github_changeset_annotations(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	let host = github_host();
	let capabilities = github_hosting_capabilities();

	for changeset in changesets.iter_mut() {
		let Some(context) = changeset.context.as_mut() else {
			continue;
		};
		context.provider = HostingProviderKind::GitHub;
		context.host.clone_from(&host);
		context.capabilities = capabilities.clone();

		for revision in [&mut context.introduced, &mut context.last_updated] {
			let Some(revision) = revision.as_mut() else {
				continue;
			};

			if let Some(commit) = revision.commit.as_mut() {
				commit.provider = HostingProviderKind::GitHub;
				commit.host.clone_from(&host);
				commit.url = Some(github_commit_url(source, &commit.sha));
			}

			if let Some(actor) = revision.actor.as_mut() {
				actor.provider = HostingProviderKind::GitHub;
				actor.host.clone_from(&host);
			}
		}
	}
}

/// Apply GitHub URLs and provider metadata without making remote API calls.
///
/// Performance note:
/// `monochange release --dry-run` should stay local and fast. The old path always went
/// on to look up PRs and related issues for every changeset commit whenever a
/// GitHub token was present, which turned a local preview into tens of seconds
/// of serialized network traffic. The dry-run release path now uses this helper
/// so the changelog context still gets stable GitHub commit links while the
/// expensive hosted lookups remain reserved for commands that truly need them.
pub fn annotate_changeset_context(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	apply_github_changeset_annotations(source, changesets);
}

/// Enrich changeset context with remote GitHub review-request and issue data.
#[tracing::instrument(skip_all)]
pub async fn enrich_changeset_context(
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	apply_github_changeset_annotations(source, changesets);

	let Ok(token) = env::var("GITHUB_TOKEN").or_else(|_| env::var("GH_TOKEN")) else {
		tracing::debug!("skipping GitHub enrichment: no GITHUB_TOKEN or GH_TOKEN found");

		return;
	};
	let api_base_url = env::var("GITHUB_API_URL").ok();
	let Ok(client) =
		build_github_client_with_retries(&token, api_base_url.as_deref(), GitHubRetries::Immediate)
	else {
		return;
	};
	enrich_changeset_context_with_client(&client, source, changesets).await;
}

/// Convert releasable targets into provider-specific GitHub release requests.
#[must_use]
pub fn build_release_requests(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> Vec<GitHubReleaseRequest> {
	manifest
		.release_targets
		.iter()
		.filter(|target| target.release)
		.map(|target| {
			GitHubReleaseRequest {
				provider: SourceProvider::GitHub,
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

				body: release_body(source, manifest, target)
					.map(|body| body::bounded_release_body(source, manifest, target, &body)),
				draft: source.releases.draft,
				prerelease: source.releases.prerelease
					|| monochange_core::is_prerelease_version(&target.version),
				generate_release_notes: source.releases.generate_notes,
			}
		})
		.collect()
}

/// Build the release pull request request for the configured GitHub repository.
#[must_use]
pub fn build_release_pull_request_request(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> GitHubPullRequestRequest {
	let repository = format!("{}/{}", source.owner, source.repo);
	let mut bounded_source = source.clone();
	bounded_source.pull_requests.max_body_chars = Some(
		source
			.pull_requests
			.max_body_chars
			.unwrap_or(65_536)
			.min(65_536),
	);
	let rendered = release_pull_request_body_for_source(&bounded_source, manifest);
	GitHubPullRequestRequest {
		provider: SourceProvider::GitHub,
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

async fn enrich_changeset_context_with_client(
	client: &GitHubClient,
	source: &SourceConfiguration,
	changesets: &mut [PreparedChangeset],
) {
	let host = github_host();
	let capabilities = github_hosting_capabilities();

	for changeset in changesets.iter_mut() {
		let Some(context) = changeset.context.as_mut() else {
			continue;
		};
		context.provider = HostingProviderKind::GitHub;
		context.host.clone_from(&host);
		context.capabilities = capabilities.clone();

		for revision in [&mut context.introduced, &mut context.last_updated] {
			let Some(revision) = revision.as_mut() else {
				continue;
			};

			if let Some(commit) = revision.commit.as_mut() {
				commit.provider = HostingProviderKind::GitHub;
				commit.host.clone_from(&host);
				commit.url = Some(github_commit_url(source, &commit.sha));
			}

			if let Some(actor) = revision.actor.as_mut() {
				actor.provider = HostingProviderKind::GitHub;
				actor.host.clone_from(&host);
			}
		}
	}

	let review_request_lookup_shas = collect_review_request_lookup_shas(changesets);
	let review_requests_by_sha =
		load_review_requests_for_commits_with_client(client, source, &review_request_lookup_shas)
			.await
			.unwrap_or_else(|error| {
				tracing::warn!(commits = review_request_lookup_shas.len(), %error, "could not load GitHub review requests; continuing with commit annotations only");
				BTreeMap::new()
			});

	let candidate_issues = review_requests_by_sha
		.values()
		.flatten()
		.flat_map(|review_request| review_request.issues.iter())
		.filter_map(|issue| issue_number_from_id(&issue.id))
		.collect::<BTreeSet<_>>();
	let resolved_issues = resolve_issue_references_with_client(client, source, &candidate_issues)
		.await
		.map_err(|error| {
			tracing::warn!(references = candidate_issues.len(), %error, "failed to resolve GitHub issue references; keeping only closing-keyword references");
		})
		.ok();

	for changeset in changesets.iter_mut() {
		let Some(context) = changeset.context.as_mut() else {
			continue;
		};

		let mut issues_by_id = BTreeMap::<String, HostedIssueRef>::new();
		let mut issues_attributed = false;

		for revision in [&mut context.introduced, &mut context.last_updated] {
			let Some(revision) = revision.as_mut() else {
				continue;
			};

			let Some(commit) = revision.commit.as_ref() else {
				continue;
			};

			if let Some(related_review_request) = review_requests_by_sha
				.get(&commit.sha)
				.and_then(Clone::clone)
			{
				// Related issues come from the review request that introduced the
				// changeset. A later review request that only edited the file
				// (a reformat, a revert, a mass edit) must not stamp its own
				// references on every changeset it touched.
				if !issues_attributed {
					issues_attributed = true;
					for issue in related_review_request.issues {
						let Some(issue) = resolve_issue_reference(issue, resolved_issues.as_ref())
						else {
							continue;
						};
						issues_by_id.entry(issue.id.clone()).or_insert(issue);
					}
				}

				revision.review_request = Some(related_review_request.review_request.clone());

				if let Some(author) = related_review_request.review_request.author.clone() {
					revision.actor = Some(author);
				}
			}

			if let Some(actor) = revision.actor.as_mut() {
				actor.provider = HostingProviderKind::GitHub;
				actor.host.clone_from(&host);
			}
		}

		context.related_issues = issues_by_id.into_values().collect();
	}
}

/// An issue that GitHub confirmed exists in the release repository.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedIssue {
	title: Option<String>,
	url: Option<String>,
}

/// Keep `issue` only when GitHub resolved its number to an issue.
///
/// Issues and pull requests share one number space, so `#N` alone does not
/// say which one it is. When resolution failed, only references the author
/// claimed with a closing keyword are kept, without a title.
fn resolve_issue_reference(
	mut issue: HostedIssueRef,
	resolved_issues: Option<&BTreeMap<u64, ResolvedIssue>>,
) -> Option<HostedIssueRef> {
	let Some(resolved_issues) = resolved_issues else {
		return (issue.relationship == HostedIssueRelationshipKind::ClosedByReviewRequest)
			.then_some(issue);
	};
	let resolved = resolved_issues.get(&issue_number_from_id(&issue.id)?)?;

	issue.title.clone_from(&resolved.title);
	if resolved.url.is_some() {
		issue.url.clone_from(&resolved.url);
	}

	Some(issue)
}

fn issue_number_from_id(id: &str) -> Option<u64> {
	id.strip_prefix('#')?.parse().ok()
}

/// Ask GitHub which of `numbers` are issues, as opposed to pull requests or
/// numbers that do not exist in the repository.
async fn resolve_issue_references_with_client(
	client: &GitHubClient,
	source: &SourceConfiguration,
	numbers: &BTreeSet<u64>,
) -> MonochangeResult<BTreeMap<u64, ResolvedIssue>> {
	let mut resolved = BTreeMap::new();
	let numbers = numbers.iter().copied().collect::<Vec<_>>();

	for chunk in numbers.chunks(ISSUE_RESOLUTION_BATCH_SIZE) {
		let query = build_issue_resolution_query(&source.owner, &source.repo, chunk);
		// Posted directly rather than through `Octocrab::graphql`, which turns
		// the partial success GitHub returns for an unknown number (a `null`
		// node plus an `errors` entry) into a failure for the whole batch.
		let response = client
			.post::<_, serde_json::Value>("/graphql", Some(&json!({ "query": query })))
			.await
			.map_err(|error| {
				MonochangeError::Config(format!(
					"failed to resolve {} GitHub issue reference(s): {error}",
					chunk.len()
				))
			})?;
		resolved.extend(parse_issue_resolution_response(&response, chunk)?);
	}

	Ok(resolved)
}

const ISSUE_RESOLUTION_BATCH_SIZE: usize = 100;

fn build_issue_resolution_query(owner: &str, repo: &str, numbers: &[u64]) -> String {
	let mut query = format!("query {{ repository(owner: \"{owner}\", name: \"{repo}\") {{");

	for number in numbers {
		let _ = write!(
			query,
			" issue_{number}: issueOrPullRequest(number: {number}) {{ __typename ... on Issue {{ title url }} }}"
		);
	}

	query.push_str(" } }");
	query
}

/// Read the issue nodes out of an issue-resolution response.
///
/// GitHub answers an unknown number with a `null` node and an entry in
/// `errors`, so a missing node only drops that number.
fn parse_issue_resolution_response(
	response: &serde_json::Value,
	numbers: &[u64],
) -> MonochangeResult<BTreeMap<u64, ResolvedIssue>> {
	let repository = response
		.get("repository")
		.or_else(|| response.get("data").and_then(|data| data.get("repository")))
		.and_then(serde_json::Value::as_object)
		.ok_or_else(|| {
			MonochangeError::Config(
				"GitHub issue-reference lookup returned no repository payload".to_string(),
			)
		})?;

	Ok(numbers
		.iter()
		.filter_map(|number| {
			let node = repository.get(&format!("issue_{number}"))?;
			if node.get("__typename").and_then(serde_json::Value::as_str) != Some("Issue") {
				return None;
			}
			let text = |field: &str| {
				node.get(field)
					.and_then(serde_json::Value::as_str)
					.map(str::to_string)
			};
			Some((
				*number,
				ResolvedIssue {
					title: text("title"),
					url: text("url"),
				},
			))
		})
		.collect())
}

fn collect_review_request_lookup_shas(changesets: &[PreparedChangeset]) -> Vec<String> {
	let mut shas = changesets
		.iter()
		.filter_map(|changeset| changeset.context.as_ref())
		.flat_map(|context| [&context.introduced, &context.last_updated])
		.filter_map(|revision| revision.as_ref())
		.filter_map(|revision| revision.commit.as_ref())
		.map(|commit| commit.sha.clone())
		.collect::<Vec<_>>();

	shas.sort();
	shas.dedup();

	shas
}

// patch-coverage:ignore-start -- GitHub review-request batching requires live Octocrab API calls; empty-input and parsing paths are covered.
async fn load_review_requests_for_commits_with_client(
	client: &GitHubClient,
	source: &SourceConfiguration,
	shas: &[String],
) -> MonochangeResult<BTreeMap<String, Option<GitHubRelatedReviewRequest>>> {
	if shas.is_empty() {
		return Ok(BTreeMap::new());
	}

	tracing::info!(
		commits = shas.len(),
		requests = 1,
		"loading GitHub review requests"
	);

	let review_requests_by_sha =
		load_review_request_batch_with_client(client, source, shas).await?;

	let review_requests_found = review_requests_by_sha
		.values()
		.filter(|review_request| review_request.is_some())
		.count();

	tracing::debug!(
		commits = shas.len(),
		review_requests = review_requests_found,
		"resolved GitHub review requests"
	);

	Ok(review_requests_by_sha)
}
// patch-coverage:ignore-end
async fn load_review_request_batch_with_client(
	client: &GitHubClient,
	source: &SourceConfiguration,
	shas: &[String],
) -> MonochangeResult<BTreeMap<String, Option<GitHubRelatedReviewRequest>>> {
	let query = build_review_request_batch_query(&source.owner, &source.repo, shas);

	let response = client
		.graphql::<serde_json::Value>(&json!({ "query": query }))
		.await
		.map_err(|error| {
			// A provider failure, not a configuration problem: keep GitHub's
			// status and message without a `config error:` prefix.
			MonochangeError::Diagnostic(format_github_api_error("POST", "/graphql", &error))
		})?;

	let repository = response
		.get("repository")
		.or_else(|| response.get("data").and_then(|data| data.get("repository")))
		.and_then(serde_json::Value::as_object)
		.ok_or_else(|| {
			MonochangeError::Config(
				"GitHub review-request lookup returned no repository payload".to_string(),
			)
		})?;

	let mut review_requests_by_sha = BTreeMap::<String, Option<GitHubRelatedReviewRequest>>::new();

	for (index, sha) in shas.iter().enumerate() {
		let alias = format!("commit_{index}");
		let review_request = repository
			.get(&alias)
			.and_then(|commit| {
				commit
					.get("associatedPullRequests")
					.and_then(|pull_requests| pull_requests.get("nodes"))
					.and_then(serde_json::Value::as_array)
					.and_then(|pull_requests| pull_requests.first())
			})
			.and_then(|pull_request| parse_review_request_from_graphql(source, pull_request));
		review_requests_by_sha.insert(sha.clone(), review_request);
	}

	Ok(review_requests_by_sha)
}

fn build_review_request_batch_query(owner: &str, repo: &str, shas: &[String]) -> String {
	let mut query = format!("query {{ repository(owner: \"{owner}\", name: \"{repo}\") {{");

	for (index, sha) in shas.iter().enumerate() {
		let alias = format!("commit_{index}");
		let _ = write!(
			query,
			" {alias}: object(expression: \"{sha}\") {{ ... on Commit {{ associatedPullRequests(first: 1) {{ nodes {{ number title url body author {{ login url }} }} }} }} }}"
		);
	}

	query.push_str(" } }");
	query
}

fn parse_review_request_from_graphql(
	source: &SourceConfiguration,
	pull_request: &serde_json::Value,
) -> Option<GitHubRelatedReviewRequest> {
	let number = pull_request.get("number")?.as_u64()?;
	let title = pull_request
		.get("title")
		.and_then(serde_json::Value::as_str)?
		.to_string();
	let body = pull_request
		.get("body")
		.and_then(serde_json::Value::as_str)
		.map(str::to_string);
	let author = pull_request
		.get("author")
		.and_then(serde_json::Value::as_object)
		.map(|author| {
			HostedActorRef {
				provider: HostingProviderKind::GitHub,
				host: github_host(),
				id: None,
				login: author
					.get("login")
					.and_then(serde_json::Value::as_str)
					.map(str::to_string),
				display_name: author
					.get("login")
					.and_then(serde_json::Value::as_str)
					.map(str::to_string),
				url: author
					.get("url")
					.and_then(serde_json::Value::as_str)
					.map(str::to_string),
				source: HostedActorSourceKind::ReviewRequestAuthor,
			}
		});
	let review_request = HostedReviewRequestRef {
		provider: HostingProviderKind::GitHub,
		host: github_host(),
		kind: HostedReviewRequestKind::PullRequest,
		id: format!("#{number}"),
		title: Some(title),
		url: pull_request
			.get("url")
			.and_then(serde_json::Value::as_str)
			.map(str::to_string)
			.or_else(|| Some(github_pull_request_url(source, number))),
		author,
	};
	let repository = format!("{}/{}", source.owner, source.repo);
	let mut issues_by_id = BTreeMap::<String, HostedIssueRef>::new();

	for issue_number in body
		.as_deref()
		.map(|text| extract_closing_issue_numbers(text, Some(&repository)))
		.unwrap_or_default()
	{
		issues_by_id.insert(
			format!("#{issue_number}"),
			HostedIssueRef {
				provider: HostingProviderKind::GitHub,
				host: github_host(),
				id: format!("#{issue_number}"),
				title: None,
				url: Some(github_issue_url(source, issue_number)),
				relationship: HostedIssueRelationshipKind::ClosedByReviewRequest,
			},
		);
	}

	for issue_number in body
		.as_deref()
		.map(|text| extract_issue_numbers(text, Some(&repository)))
		.unwrap_or_default()
	{
		issues_by_id
			.entry(format!("#{issue_number}"))
			.or_insert_with(|| {
				HostedIssueRef {
					provider: HostingProviderKind::GitHub,
					host: github_host(),
					id: format!("#{issue_number}"),
					title: None,
					url: Some(github_issue_url(source, issue_number)),
					relationship: HostedIssueRelationshipKind::ReferencedByReviewRequest,
				}
			});
	}
	Some(GitHubRelatedReviewRequest {
		review_request,
		issues: issues_by_id.into_values().collect(),
	})
}

fn issue_reference_regex() -> &'static Regex {
	static ISSUE_REFERENCE_RE: OnceLock<Regex> = OnceLock::new();
	ISSUE_REFERENCE_RE.get_or_init(|| {
		Regex::new(r"(?P<repo>[\w.-]+(?:/[\w.-]+)?)?#(?P<number>\d+)\b")
			.unwrap_or_else(|error| panic!("issue reference regex should compile: {error}"))
	})
}

fn closing_issue_reference_regex() -> &'static Regex {
	static CLOSING_ISSUE_REFERENCE_RE: OnceLock<Regex> = OnceLock::new();
	CLOSING_ISSUE_REFERENCE_RE.get_or_init(|| {
		Regex::new(r"(?i-u)\b(?:close|closes|closed|fix|fixes|fixed|resolve|resolves|resolved)\b[:\s]*(?P<refs>(?:[\w.-]+/[\w.-]+)?#\d+(?:\s*(?:,|and)\s*(?:[\w.-]+/[\w.-]+)?#\d+)*)")
		.unwrap_or_else(|error| panic!("closing issue regex should compile: {error}"))
	})
}

fn extract_closing_issue_numbers(text: &str, repository: Option<&str>) -> BTreeSet<u64> {
	let mut issue_numbers = BTreeSet::new();

	for captures in closing_issue_reference_regex().captures_iter(&strip_markdown_code(text)) {
		let Some(references) = captures.name("refs") else {
			continue;
		};
		issue_numbers.extend(extract_issue_numbers(references.as_str(), repository));
	}

	issue_numbers
}

/// Remove fenced code blocks and inline code spans, which hold logs, colours,
/// and examples rather than references.
fn strip_markdown_code(text: &str) -> String {
	static INLINE_CODE_RE: OnceLock<Regex> = OnceLock::new();
	let inline_code = INLINE_CODE_RE.get_or_init(|| {
		Regex::new(r"`[^`\n]*`")
			.unwrap_or_else(|error| panic!("inline code regex should compile: {error}"))
	});
	let mut fence: Option<&str> = None;
	let mut prose = String::with_capacity(text.len());

	for line in text.lines() {
		let trimmed = line.trim_start();
		let marker = ["```", "~~~"]
			.into_iter()
			.find(|marker| trimmed.starts_with(marker));

		match (fence, marker) {
			(None, Some(marker)) => fence = Some(marker),
			(Some(open), Some(marker)) if open == marker => fence = None,
			(None, None) => {
				// A space keeps `foo`#1 from gluing `foo` onto the reference as a prefix.
				prose.push_str(&inline_code.replace_all(line, " "));
				prose.push('\n');
			}
			_ => {}
		}
	}

	prose
}

/// Extract issue numbers from text, skipping cross-repository references.
///
/// GitHub supports `owner/repo#123` shorthand for issues in other repositories.
/// Only references without a repository prefix — or with a prefix that matches
/// the configured repository — belong to the release repository, so prefixed
/// references for other repositories are ignored. That includes the `repo#N`
/// shorthand people write for a sibling repository, and anything inside
/// fenced code blocks or inline code spans.
fn extract_issue_numbers(text: &str, repository: Option<&str>) -> BTreeSet<u64> {
	issue_reference_regex()
		.captures_iter(&strip_markdown_code(text))
		.filter(|captures| {
			captures
				.name("repo")
				.is_none_or(|repo| Some(repo.as_str()) == repository)
		})
		.filter_map(|captures| captures.name("number"))
		.filter_map(|number| number.as_str().parse::<u64>().ok())
		.collect()
}

/// Plan release comments for issues that are linked to the manifest's review requests.
///
/// Only issues referenced through closing keywords are marked for closure:
/// the author explicitly claimed them as resolved. Mere mentions stay open,
/// and closure of the closing-keyword issues is attempted regardless of the
/// merge-time state, because GitHub only links the first issue of a
/// comma-separated `Closes` list — later entries are never auto-closed.
#[must_use]
pub fn plan_released_issue_comments(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> Vec<GitHubIssueCommentPlan> {
	let release_tags = manifest
		.release_targets
		.iter()
		.filter(|target| target.release)
		.map(|target| target.tag_name.clone())
		.collect::<Vec<_>>();

	if release_tags.is_empty() {
		return Vec::new();
	}

	let marker = release_comment_marker(&release_tags);
	let body = release_issue_comment_body(&release_tags, &marker);
	let mut plans_by_issue = BTreeMap::<String, GitHubIssueCommentPlan>::new();

	for issue in manifest
		.changesets
		.iter()
		.filter_map(|changeset| changeset.context.as_ref())
		.flat_map(|context| context.related_issues.iter())
	{
		plans_by_issue.entry(issue.id.clone()).or_insert_with(|| {
			GitHubIssueCommentPlan {
				repository: format!("{}/{}", source.owner, source.repo),
				issue_id: issue.id.clone(),
				issue_url: issue.url.clone(),
				body: body.clone(),
				close: issue.relationship == HostedIssueRelationshipKind::ClosedByReviewRequest,
			}
		});
	}
	plans_by_issue.into_values().collect()
}

/// Create release comments on linked GitHub issues when they have not been posted yet.
#[tracing::instrument(skip_all)]
#[must_use = "the comment result must be checked"]
#[allow(clippy::let_and_return, tail_expr_drop_order)]
pub async fn comment_released_issues(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> MonochangeResult<Vec<GitHubIssueCommentOutcome>> {
	let plans = plan_released_issue_comments(source, manifest);

	if plans.is_empty() {
		return Ok(Vec::new());
	}

	comment_released_issues_with_plans(source, &plans).await
}

/// Create release comments for exactly the given plans, honoring each plan's
/// `close` flag so CLI-level toggles such as `--auto-close-issues` apply.
#[tracing::instrument(skip_all)]
#[must_use = "the comment result must be checked"]
#[allow(clippy::let_and_return, tail_expr_drop_order)]
pub async fn comment_released_issues_with_plans(
	source: &SourceConfiguration,
	plans: &[GitHubIssueCommentPlan],
) -> MonochangeResult<Vec<GitHubIssueCommentOutcome>> {
	if plans.is_empty() {
		return Ok(Vec::new());
	}

	let client = github_client_from_env(source).await?;
	comment_released_issues_with_client(&client, source, plans).await
}

async fn comment_released_issues_with_client(
	client: &GitHubClient,
	source: &SourceConfiguration,
	plans: &[GitHubIssueCommentPlan],
) -> MonochangeResult<Vec<GitHubIssueCommentOutcome>> {
	let mut outcomes = Vec::with_capacity(plans.len());

	for plan in plans {
		let issue_number = plan
			.issue_id
			.trim_start_matches('#')
			.parse::<u64>()
			.map_err(|error| {
				MonochangeError::Config(format!(
					"invalid issue id `{}` for release comment: {error}",
					plan.issue_id
				))
			})?;
		let path = format!(
			"/repos/{}/{}/issues/{}/comments",
			source.owner, source.repo, issue_number
		);
		let Some(existing_comments) =
			get_optional_json::<Vec<GitHubIssueCommentResponse>>(client, &path).await?
		else {
			// The issue does not exist (deleted or private). Skip it instead of
			// failing the release automation for an unresolvable reference.
			outcomes.push(GitHubIssueCommentOutcome {
				repository: plan.repository.clone(),
				issue_id: plan.issue_id.clone(),
				operation: GitHubIssueCommentOperation::SkippedMissing,
				url: plan.issue_url.clone(),
			});
			continue;
		};
		if existing_comments.iter().any(|comment| {
			comment
				.body
				.as_deref()
				.is_some_and(|body| body.contains(&plan.body))
		}) {
			outcomes.push(GitHubIssueCommentOutcome {
				repository: plan.repository.clone(),
				issue_id: plan.issue_id.clone(),
				operation: GitHubIssueCommentOperation::SkippedExisting,
				url: plan.issue_url.clone(),
			});

			if plan.close {
				close_issue(client, source, issue_number).await?;
			}

			continue;
		}

		let response = post_json::<_, GitHubIssueCommentResponse>(
			client,
			&path,
			&json!({ "body": plan.body }),
		)
		.await?;

		if plan.close {
			close_issue(client, source, issue_number).await?;
		}

		outcomes.push(GitHubIssueCommentOutcome {
			repository: plan.repository.clone(),
			issue_id: plan.issue_id.clone(),
			operation: if plan.close {
				GitHubIssueCommentOperation::Closed
			} else {
				GitHubIssueCommentOperation::Created
			},

			url: response.html_url.or_else(|| plan.issue_url.clone()),
		});
	}

	Ok(outcomes)
}

/// Close a GitHub issue so release automation can finish what the review
/// request claimed. Closing an already-closed issue is a no-op on the API, so
/// this is safe to attempt for every release run.
async fn close_issue(
	client: &GitHubClient,
	source: &SourceConfiguration,
	issue_number: u64,
) -> MonochangeResult<()> {
	let issue_path = format!(
		"/repos/{}/{}/issues/{}",
		source.owner, source.repo, issue_number
	);
	let _: serde_json::Value =
		patch_json(client, &issue_path, &json!({ "state": "closed" })).await?;
	Ok(())
}

fn release_comment_marker(release_tags: &[String]) -> String {
	format!("<!-- monochange:released-in:{} -->", release_tags.join("|"))
}

fn release_issue_comment_body(release_tags: &[String], marker: &str) -> String {
	if let Some(release_tag) = release_tags.first().filter(|_| release_tags.len() == 1) {
		format!("Released in {release_tag}.\n\n{marker}")
	} else {
		format!("Released in {}.\n\n{marker}", release_tags.join(", "))
	}
}

/// Publish or update all planned GitHub releases for a manifest.
#[tracing::instrument(skip_all)]
#[must_use = "the publish result must be checked"]
#[allow(clippy::let_and_return)]
pub async fn publish_release_requests(
	source: &SourceConfiguration,
	requests: &[GitHubReleaseRequest],
) -> MonochangeResult<Vec<GitHubReleaseOutcome>> {
	let client = github_client_from_env(source).await?;
	let result = publish_release_requests_with_client(&client, requests).await;
	result
}

/// Publish or update one cohort's GitHub releases, setting `make_latest`
/// explicitly on every release from `policy`.
///
/// # Errors
///
/// Returns an error when no GitHub token is available or GitHub rejects a
/// request.
#[tracing::instrument(skip_all)]
#[must_use = "the publish result must be checked"]
pub async fn publish_release_requests_with_latest_policy(
	source: &SourceConfiguration,
	requests: &[GitHubReleaseRequest],
	policy: &LatestReleasePolicy,
) -> MonochangeResult<Vec<GitHubReleaseOutcome>> {
	let client = github_client_from_env(source).await?;
	let mut outcomes = Vec::with_capacity(requests.len());

	for request in requests {
		let make_latest = policy.marks_latest(request);
		outcomes
			.push(publish_release_request_with_client(&client, request, Some(make_latest)).await?);
	}

	Ok(outcomes)
}

/// Close the open release pull request of a cohort with nothing to release.
///
/// Only a pull request from the cohort's exact head branch in this repository,
/// targeting the release base and marked as managed by the cohort, is closed.
///
/// # Errors
///
/// Returns an error when no GitHub token is available or GitHub rejects a
/// request.
#[must_use = "the close result must be checked"]
pub async fn close_cohort_pull_request(
	source: &SourceConfiguration,
	request: &CohortCloseRequest,
) -> MonochangeResult<CohortCloseOutcome> {
	let client = github_client_from_env(source).await?;
	let path = open_pull_requests_path(
		&request.owner,
		&request.repo,
		&request.head_branch,
		&request.base_branch,
	);
	let pulls: Vec<GitHubExistingPullRequest> = get_json(&client, &path).await?;
	let Some(pull) = pulls.into_iter().find(|pull| {
		request.matches_branches(&pull.head.ref_name, &pull.base.ref_name)
			&& pull
				.head
				.repo
				.as_ref()
				.is_some_and(|repo| request.is_repository(&repo.full_name))
	}) else {
		return Ok(CohortCloseOutcome::not_found());
	};

	if !request.manages(pull.body.as_deref().unwrap_or_default()) {
		return Ok(CohortCloseOutcome::unmanaged(pull.number, pull.html_url));
	}

	let _: serde_json::Value = patch_json(
		&client,
		&format!(
			"/repos/{}/{}/pulls/{}",
			request.owner, request.repo, pull.number
		),
		&GitHubPullRequestStatePayload { state: "closed" },
	)
	.await?;

	Ok(CohortCloseOutcome::closed(pull.number, pull.html_url))
}

/// Commit, push, and publish the release pull request against GitHub.
#[tracing::instrument(skip_all)]
#[must_use = "the pull request result must be checked"]
#[allow(clippy::let_and_return, tail_expr_drop_order)]
pub async fn publish_release_pull_request(
	source: &SourceConfiguration,
	root: &Path,
	request: &GitHubPullRequestRequest,
	tracked_paths: &[PathBuf],
	no_verify: bool,
	stage_all: bool,
) -> MonochangeResult<GitHubPullRequestOutcome> {
	let lookup_source = source.clone();
	let lookup_request = request.clone();
	let existing_pull_request =
		tokio::spawn(
			async move { lookup_existing_pull_request(&lookup_source, &lookup_request).await },
		);
	git_checkout_branch(root, &request.head_branch).await?;
	git_stage_paths(root, tracked_paths, stage_all).await?;
	git_commit_paths(root, &request.commit_message, no_verify).await?;
	let mut head_commit = git_head_commit(root).await?;
	let existing = join_existing_pull_request_lookup(existing_pull_request).await?;
	let head_matches_existing = existing
		.as_ref()
		.and_then(|pull_request| pull_request.head.sha.as_deref())
		== Some(head_commit.as_str());

	if !head_matches_existing {
		git_push_branch(root, &request.head_branch, no_verify).await?;
		// Commits created through GitHub's Git Database API from GitHub Actions can be
		// marked verified by GitHub. Keep the pushed git commit as the fallback if the
		// API commit cannot be created, verified, or moved onto the release branch.
		head_commit = maybe_replace_release_pull_request_commit_with_verified_github_commit(
			source,
			request,
			&head_commit,
			root,
			tracked_paths,
		)
		.await
		.unwrap_or_else(|warning| {
			tracing::warn!(reason = %warning, commit = %head_commit, "could not create a verified release commit through the GitHub API; falling back to a regular git commit");
			head_commit.clone()
		});
	}

	let client = github_client_from_env(source).await?;
	publish_release_pull_request_with_existing_pull_request(
		&client,
		request,
		existing.as_ref(),
		&head_commit,
		auto_merge_method(source, request),
	)
	.await
}

/// Publish or update a pull request whose head branch has already been committed
/// and pushed locally (used for frozen cut PRs and multi-parent sync PRs).
#[must_use = "the pull request result must be checked"]
pub async fn publish_pushed_pull_request(
	source: &SourceConfiguration,
	request: &GitHubPullRequestRequest,
	head_commit: &str,
) -> MonochangeResult<GitHubPullRequestOutcome> {
	let client = github_client_from_env(source).await?;
	let existing = lookup_existing_pull_request_with_client(&client, request).await?;
	publish_release_pull_request_with_existing_pull_request(
		&client,
		request,
		existing.as_ref(),
		head_commit,
		auto_merge_method(source, request),
	)
	.await
}

/// Inspect recent commits on `base_branch` and return the newest commit whose
/// combined commit statuses and GitHub check runs are all green.
///
/// Returns `Ok(None)` when the tip commit has no statuses or check runs configured
/// so callers can cleanly fall back to `base_branch` HEAD. Returns an error when
/// checks exist on recent commits but none are green.
pub async fn lookup_latest_green_commit(
	source: &SourceConfiguration,
	base_branch: &str,
) -> MonochangeResult<Option<String>> {
	let client = github_client_from_env(source).await?;
	let query = "query($owner: String!, $repo: String!, $branch: String!) { \
		repository(owner: $owner, name: $repo) { \
			ref(qualifiedName: $branch) { \
				target { \
					... on Commit { \
						history(first: 20) { \
							nodes { \
								oid \
								statusCheckRollup { state } \
							} \
						} \
					} \
				} \
			} \
		} \
	}";
	let qualified_branch = if base_branch.starts_with("refs/") {
		base_branch.to_string()
	} else {
		format!("refs/heads/{base_branch}")
	};
	let response: GitHubGraphqlGreenCommitData = client
		.graphql(&json!({
			"query": query,
			"variables": {
				"owner": source.owner,
				"repo": source.repo,
				"branch": qualified_branch,
			}
		}))
		.await
		.map_err(|error| {
			MonochangeError::Config(format_github_api_error("POST", "/graphql", &error))
		})?;

	let commits = response
		.repository
		.and_then(|repo| repo.git_ref)
		.and_then(|git_ref| git_ref.target)
		.and_then(|target| target.history)
		.map(|history| history.nodes)
		.unwrap_or_default();

	if commits.is_empty() {
		return Ok(None);
	}

	let mut saw_any_checks = false;

	for commit in &commits {
		let Some(rollup) = commit.status_check_rollup.as_ref() else {
			continue;
		};

		saw_any_checks = true;
		if rollup.state.eq_ignore_ascii_case("SUCCESS") {
			return Ok(Some(commit.oid.clone()));
		}
	}

	if !saw_any_checks {
		return Ok(None);
	}

	Err(MonochangeError::Config(format!(
		"no green commit found among the last {} commits on `{base_branch}`; pass `--from <sha>` or set `[source.pull_requests.cut].source_commit = \"head\"` to cut explicitly",
		commits.len()
	)))
}

/// Find an active open cut pull request whose head branch starts with `head_prefix`
/// and whose body carries monochange's cut metadata marker.
///
/// Walks pages of open pull requests until a match is found or a short page
/// shows there are no more results.
///
/// This does not tell release cohorts apart. Use
/// [`find_active_cohort_cut_pull_request`] when the workspace can have them.
pub async fn find_active_cut_pull_request(
	source: &SourceConfiguration,
	head_prefix: &str,
) -> MonochangeResult<Option<ActiveCutPullRequest>> {
	const PAGE_SIZE: usize = 100;

	let client = github_client_from_env(source).await?;
	let prefix = head_prefix.trim_end_matches('/');
	let mut page = 1_u32;

	loop {
		let path = format!(
			"/repos/{}/{}/pulls?state=open&per_page={PAGE_SIZE}&page={page}",
			source.owner, source.repo
		);
		let pulls: Vec<GitHubExistingPullRequest> = get_json(&client, &path).await?;
		let has_next_page = pulls.len() >= PAGE_SIZE;

		for pull in pulls {
			let matches_head = pull.head.ref_name == prefix
				|| pull
					.head
					.ref_name
					.strip_prefix(prefix)
					.is_some_and(|rest| rest.starts_with('/'));
			let body = pull.body.unwrap_or_default();

			if matches_head && body.contains(monochange_hosting::cut::CUT_META_START) {
				return Ok(Some(ActiveCutPullRequest {
					number: pull.number,
					head_branch: pull.head.ref_name,
					base_branch: pull.base.ref_name,
					title: pull.title,
					body,
					url: pull.html_url.unwrap_or_default(),
					head_sha: pull.head.sha,
				}));
			}
		}

		if !has_next_page {
			return Ok(None);
		}

		page += 1;
	}
}

/// Patch only the body of an open cut pull request (used for sticky status banner
/// updates without mutating branches or triggering CI).
pub async fn update_pull_request_body(
	source: &SourceConfiguration,
	pr_number: u64,
	head_branch: &str,
	body: &str,
) -> MonochangeResult<GitHubPullRequestOutcome> {
	let client = github_client_from_env(source).await?;
	let response: GitHubPullRequestResponse = patch_json(
		&client,
		&format!("/repos/{}/{}/pulls/{pr_number}", source.owner, source.repo),
		&GitHubPullRequestBodyUpdatePayload { body },
	)
	.await?;

	Ok(GitHubPullRequestOutcome {
		provider: SourceProvider::GitHub,
		repository: format!("{}/{}", source.owner, source.repo),
		number: response.number,
		head_branch: head_branch.to_string(),
		operation: GitHubPullRequestOperation::Updated,
		url: response.html_url,
	})
}

/// Post a pointer comment on a superseded cut PR and close it.
pub async fn supersede_pull_request(
	source: &SourceConfiguration,
	old_pr_number: u64,
	new_pr_number: u64,
	new_pr_url: &str,
) -> MonochangeResult<()> {
	let client = github_client_from_env(source).await?;
	let comment = format!("Superseded by #{new_pr_number} ({new_pr_url}) after `/refresh`.");
	let _: serde_json::Value = post_json(
		&client,
		&format!(
			"/repos/{}/{}/issues/{old_pr_number}/comments",
			source.owner, source.repo
		),
		&GitHubIssueCommentBodyPayload { body: &comment },
	)
	.await?;
	let _: serde_json::Value = patch_json(
		&client,
		&format!(
			"/repos/{}/{}/pulls/{old_pr_number}",
			source.owner, source.repo
		),
		&GitHubPullRequestStatePayload { state: "closed" },
	)
	.await?;
	Ok(())
}

/// Delete a branch ref on GitHub (used when `retention = "delete"` cleans up a
/// published cut branch). Returns `Ok(false)` when the ref is already gone.
pub async fn delete_branch_ref(
	source: &SourceConfiguration,
	branch: &str,
) -> MonochangeResult<bool> {
	let client = github_client_from_env(source).await?;
	let path = format!(
		"/repos/{}/{}/git/refs/heads/{branch}",
		source.owner, source.repo
	);

	match client.delete_raw(&path).await {
		Ok(response) => {
			let status = response.status();
			if status.is_success() {
				Ok(true)
			} else if status.as_u16() == 404 || status.as_u16() == 422 {
				Ok(false)
			} else {
				Err(MonochangeError::Config(format!(
					"DELETE {path} failed with HTTP {}",
					status.as_u16()
				)))
			}
		}
		Err(GitHubClientError::GitHub { status_code, .. })
			if matches!(status_code.as_u16(), 404 | 422) =>
		{
			Ok(false)
		}
		Err(error) => {
			Err(MonochangeError::Config(format_github_api_error(
				"DELETE", &path, &error,
			)))
		}
	}
}

async fn maybe_replace_release_pull_request_commit_with_verified_github_commit(
	source: &SourceConfiguration,
	request: &GitHubPullRequestRequest,
	fallback_commit: &str,
	root: &Path,
	tracked_paths: &[PathBuf],
) -> GitHubVerifiedCommitAttempt {
	if !github_actions_release_commit_verification_enabled(source) {
		return Ok(fallback_commit.to_string());
	}

	let commit_client = github_commit_client_from_env(source).map_err(|error| error.to_string())?;
	let verified_commit = create_verified_github_commit_for_release_pull_request(
		&commit_client,
		request,
		fallback_commit,
		root,
		tracked_paths,
	)
	.await?;
	update_github_branch_ref_to_verified_commit(
		&commit_client,
		request,
		fallback_commit,
		&verified_commit,
	)
	.await?;
	Ok(verified_commit)
}

fn github_actions_release_commit_verification_enabled(source: &SourceConfiguration) -> bool {
	if !source.pull_requests.verified_commits {
		return false;
	}

	if env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
		return false;
	}

	let repository = format!("{}/{}", source.owner, source.repo);
	env::var("GITHUB_REPOSITORY").is_ok_and(|value| value.eq_ignore_ascii_case(&repository))
}

async fn create_verified_github_commit_for_release_pull_request(
	client: &GitHubClient,
	request: &GitHubPullRequestRequest,
	fallback_commit: &str,
	root: &Path,
	tracked_paths: &[PathBuf],
) -> GitHubVerifiedCommitAttempt {
	let commit_path = format!(
		"/repos/{}/{}/git/commits/{}",
		request.owner, request.repo, fallback_commit
	);
	let original: GitHubGitCommitResponse = get_json(client, &commit_path)
		.await
		.map_err(|error| error.to_string())?;

	// Get the first parent's tree SHA to use as base_tree
	let base_tree = match original.parents.first() {
		Some(parent) => {
			let parent_path = format!(
				"/repos/{}/{}/git/commits/{}",
				request.owner, request.repo, parent.sha
			);
			let parent_commit: GitHubGitCommitResponse = get_json(client, &parent_path)
				.await
				.map_err(|error| error.to_string())?;
			Some(parent_commit.tree.sha)
		}
		None => None,
	};

	let mut tree_entries = Vec::with_capacity(tracked_paths.len());

	for path in tracked_paths {
		let absolute_path = root.join(path);
		let relative_path = path.to_string_lossy().to_string();

		if !absolute_path.exists() {
			// File was deleted
			tree_entries.push(GitHubCreateTreeEntry {
				path: relative_path,
				mode: "100644",
				entry_type: "blob",
				source: GitHubTreeEntrySource::Sha { sha: None },
			});
			continue;
		}

		let metadata = fs::symlink_metadata(&absolute_path)
			.map_err(|e| format!("failed to read metadata for {}: {}", path.display(), e))?;

		if metadata.is_dir() {
			// Directories are handled implicitly by their children
			continue;
		}

		let (content, mode) = if metadata.is_symlink() {
			let target = fs::read_link(&absolute_path)
				.map_err(|e| format!("failed to read symlink {}: {}", path.display(), e))?;
			let content = target.to_string_lossy().to_string();
			(content, "120000")
		} else {
			let content = fs::read_to_string(&absolute_path)
				.map_err(|e| format!("failed to read file {}: {}", path.display(), e))?;
			let mode = git_blob_mode(&metadata);
			(content, mode)
		};

		// Inline contents let GitHub create every blob within the single tree
		// request instead of one rate-limited blob request per file.
		tree_entries.push(GitHubCreateTreeEntry {
			path: relative_path,
			mode,
			entry_type: "blob",
			source: GitHubTreeEntrySource::Content { content },
		});
	}

	// Create tree
	let tree_sha = if tree_entries.is_empty() {
		// No changes — reuse base tree
		base_tree.ok_or_else(|| "no base tree available for empty commit".to_string())?
	} else {
		let tree_payload = GitHubCreateTreePayload {
			base_tree: base_tree.as_deref(),
			tree: tree_entries,
		};
		let tree_path = format!("/repos/{}/{}/git/trees", request.owner, request.repo);
		let tree: GitHubCreateTreeResponse = post_json(client, &tree_path, &tree_payload)
			.await
			.map_err(|error| error.to_string())?;
		tree.sha
	};

	let commit_payload = GitHubCreateCommitPayload {
		message: original.message,
		tree: tree_sha,
		parents: original.parents.into_iter().map(|p| p.sha).collect(),
	};
	let create_path = format!("/repos/{}/{}/git/commits", request.owner, request.repo);
	let commit: GitHubGitCommitResponse = post_json(client, &create_path, &commit_payload)
		.await
		.map_err(|error| error.to_string())?;

	if commit.verification.verified {
		tracing::info!(
			commit = %commit.sha,
			reason = ?commit.verification.reason,
			"created verified GitHub release pull request commit"
		);

		return Ok(commit.sha);
	}

	Err(format!(
		"GitHub Git Database API created commit {} without verification ({})",
		commit.sha,
		commit
			.verification
			.reason
			.unwrap_or_else(|| "unknown reason".to_string())
	))
}

async fn update_github_branch_ref_to_verified_commit(
	client: &GitHubClient,
	request: &GitHubPullRequestRequest,
	fallback_commit: &str,
	verified_commit: &str,
) -> GitHubVerifiedCommitAttempt {
	let get_ref_path = github_head_ref_get_path(request);
	let current: GitHubGitRefResponse = get_json(client, &get_ref_path)
		.await
		.map_err(|error| error.to_string())?;

	if current.object.sha != fallback_commit {
		return Err(format!(
			"release branch {} moved from {} to {}; refusing to replace it with verified commit {}",
			request.head_branch, fallback_commit, current.object.sha, verified_commit
		));
	}

	let payload = GitHubUpdateRefPayload {
		sha: verified_commit,
		force: true,
	};
	let update_ref_path = github_head_ref_update_path(request);
	let updated: GitHubGitRefResponse = patch_json(client, &update_ref_path, &payload)
		.await
		.map_err(|error| error.to_string())?;

	if updated.object.sha != verified_commit {
		return Err(format!(
			"GitHub returned {} after updating {}, expected {}",
			updated.object.sha, request.head_branch, verified_commit
		));
	}

	Ok(updated.object.sha)
}

fn github_head_ref_get_path(request: &GitHubPullRequestRequest) -> String {
	format!(
		"/repos/{}/{}/git/ref/heads/{}",
		request.owner, request.repo, request.head_branch
	)
}

fn github_head_ref_update_path(request: &GitHubPullRequestRequest) -> String {
	format!(
		"/repos/{}/{}/git/refs/heads/{}",
		request.owner, request.repo, request.head_branch
	)
}

/// One file of a release tree that [`create_release_tree`] uploads.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ReleaseTreeFile {
	/// Repository-relative path with forward slashes.
	pub path: String,
	/// File contents, or `None` to delete the path.
	pub content: Option<Vec<u8>>,
	/// Git file mode: `100644`, `100755`, or `120000` for a symlink.
	pub mode: &'static str,
}

/// The outcome of building a release tree with the workflow's own token.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum ReleaseTree {
	/// The tree GitHub created on top of the base commit's tree.
	Created(String),
	/// The workflow token cannot write git objects; the reason says why.
	Unavailable(String),
}

/// Read release files for [`create_release_tree`].
///
/// A missing path is a deletion and directories are skipped. Symlinks keep
/// their target as content, and the executable bit picks the file mode, so
/// the tree matches what `git add` would stage.
pub fn read_release_tree_files(
	root: &Path,
	paths: &[PathBuf],
) -> MonochangeResult<Vec<ReleaseTreeFile>> {
	let mut files = Vec::with_capacity(paths.len());

	for path in paths {
		let path = path.strip_prefix(root).unwrap_or(path);
		let absolute_path = root.join(path);
		let relative_path = path.to_string_lossy().replace('\\', "/");
		let read_error = |error: std::io::Error| {
			MonochangeError::Io(format!("read release file `{}`: {error}", path.display()))
		};
		let Ok(metadata) = fs::symlink_metadata(&absolute_path) else {
			files.push(ReleaseTreeFile {
				path: relative_path,
				content: None,
				mode: "100644",
			});
			continue;
		};

		if metadata.is_dir() {
			continue;
		}

		let (content, mode) = if metadata.is_symlink() {
			let target = fs::read_link(&absolute_path).map_err(read_error)?;
			(target.to_string_lossy().into_owned().into_bytes(), "120000")
		} else {
			(
				fs::read(&absolute_path).map_err(read_error)?,
				git_blob_mode(&metadata),
			)
		};

		files.push(ReleaseTreeFile {
			path: relative_path,
			content: Some(content),
			mode,
		});
	}

	Ok(files)
}

/// Inline text bytes sent in one tree request before the rest of the release
/// is layered on in a further tree request chained through `base_tree`.
const RELEASE_TREE_INLINE_BYTES_PER_REQUEST: usize = 4 * 1024 * 1024;

/// Waits before retrying a git object write that GitHub rate limited without
/// saying how long to wait.
///
/// GitHub asks clients to wait at least a minute after a secondary rate limit
/// that carries no `retry-after` header, and to back off exponentially while
/// the limit persists; requests sent while limited can get an integration
/// banned. See
/// <https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#exceeding-the-rate-limit>.
const RELEASE_TREE_RATE_LIMIT_RETRY_DELAYS: [Duration; 3] = [
	Duration::from_secs(60),
	Duration::from_secs(120),
	Duration::from_secs(240),
];

/// The longest single wait a rate-limited git object write accepts. A
/// `retry-after` or `x-ratelimit-reset` further out than this ends the
/// retries, so a release job does not sleep for most of an hour.
const RELEASE_TREE_RATE_LIMIT_MAX_WAIT: Duration = Duration::from_secs(5 * 60);

/// Waits before resending a git object write that never got an answer, or that
/// GitHub answered with a server error.
///
/// Git objects are named after their content, so a write GitHub finished
/// before the connection dropped only returns the same object again.
const RELEASE_TREE_FAILURE_RETRY_DELAYS: [Duration; 3] = [
	Duration::from_secs(2),
	Duration::from_secs(10),
	Duration::from_secs(30),
];

/// How [`create_release_tree`] batches and retries its git object writes.
struct ReleaseTreeLimits<'a> {
	inline_bytes_per_request: usize,
	rate_limit_retry_delays: &'a [Duration],
	rate_limit_max_wait: Duration,
	failure_retry_delays: &'a [Duration],
}

/// Create a tree on top of `base_commit` holding the release files, with the
/// workflow's `GITHUB_TOKEN` (or `GH_TOKEN`).
///
/// UTF-8 files travel inline in the tree request, so GitHub creates their
/// blobs server-side and a release touching hundreds of files stays within
/// GitHub's secondary rate limit for content creation. Only non-UTF-8 files
/// are uploaded as individual blobs. Very large releases are split across a
/// few tree requests that each build on the previous tree.
///
/// Blobs and trees carry no author and pushing them triggers nothing, so the
/// monochange GitHub App can then create the release commit from this tree
/// without receiving any file contents. Returns
/// [`ReleaseTree::Unavailable`] instead of an error when no token is set, the
/// token lacks `contents: write`, or GitHub keeps rate limiting the writes
/// after a bounded backoff, so callers can fall back to sending the contents.
pub async fn create_release_tree(
	api_url: Option<&str>,
	owner: &str,
	repo: &str,
	base_commit: &str,
	files: &[ReleaseTreeFile],
) -> MonochangeResult<ReleaseTree> {
	create_release_tree_with_limits(
		api_url,
		owner,
		repo,
		base_commit,
		files,
		&ReleaseTreeLimits {
			inline_bytes_per_request: RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
			rate_limit_retry_delays: &RELEASE_TREE_RATE_LIMIT_RETRY_DELAYS,
			rate_limit_max_wait: RELEASE_TREE_RATE_LIMIT_MAX_WAIT,
			failure_retry_delays: &RELEASE_TREE_FAILURE_RETRY_DELAYS,
		},
	)
	.await
}

async fn create_release_tree_with_limits(
	api_url: Option<&str>,
	owner: &str,
	repo: &str,
	base_commit: &str,
	files: &[ReleaseTreeFile],
	limits: &ReleaseTreeLimits<'_>,
) -> MonochangeResult<ReleaseTree> {
	let Ok(token) = env::var("GITHUB_TOKEN").or_else(|_| env::var("GH_TOKEN")) else {
		return Ok(ReleaseTree::Unavailable(
			"neither GITHUB_TOKEN nor GH_TOKEN is set".to_string(),
		));
	};
	let env_api_url = env::var("GITHUB_API_URL").ok();
	let client = build_github_client_with_retries(
		&token,
		api_url.or(env_api_url.as_deref()),
		GitHubRetries::Immediate,
	)?;
	let repository = format!("{owner}/{repo}");
	let commit_path = format!("/repos/{owner}/{repo}/git/commits/{base_commit}");
	let base: GitHubGitCommitResponse = get_json(&client, &commit_path).await?;
	let blob_path = format!("/repos/{owner}/{repo}/git/blobs");
	let mut entries = Vec::with_capacity(files.len());

	for file in files {
		let source = match &file.content {
			None => GitHubTreeEntrySource::Sha { sha: None },
			Some(content) => {
				if let Ok(text) = std::str::from_utf8(content) {
					GitHubTreeEntrySource::Content {
						content: text.to_string(),
					}
				} else {
					let payload = GitHubCreateBlobPayload {
						content: base64::engine::general_purpose::STANDARD.encode(content),
						encoding: "base64",
					};
					let write = write_git_object::<_, GitHubCreateBlobResponse>(
						&client,
						&repository,
						&blob_path,
						&payload,
						limits,
					)
					.await?;

					match write {
						GitObjectWrite::Created(blob) => {
							GitHubTreeEntrySource::Sha {
								sha: Some(blob.sha),
							}
						}
						GitObjectWrite::Refused(reason) => {
							return Ok(ReleaseTree::Unavailable(reason));
						}
					}
				}
			}
		};

		entries.push(GitHubCreateTreeEntry {
			path: file.path.clone(),
			mode: file.mode,
			entry_type: "blob",
			source,
		});
	}

	let tree_path = format!("/repos/{owner}/{repo}/git/trees");
	let mut tree = base.tree.sha;

	for chunk in release_tree_chunks(entries, limits.inline_bytes_per_request) {
		let payload = GitHubCreateTreePayload {
			base_tree: Some(&tree),
			tree: chunk,
		};
		let write = write_git_object::<_, GitHubCreateTreeResponse>(
			&client,
			&repository,
			&tree_path,
			&payload,
			limits,
		)
		.await?;

		tree = match write {
			GitObjectWrite::Created(created) => created.sha,
			GitObjectWrite::Refused(reason) => return Ok(ReleaseTree::Unavailable(reason)),
		};
	}

	Ok(ReleaseTree::Created(tree))
}

/// Split tree entries into requests carrying at most `inline_bytes` of
/// inline content each; an entry larger than the budget gets its own request.
fn release_tree_chunks(
	entries: Vec<GitHubCreateTreeEntry>,
	inline_bytes: usize,
) -> Vec<Vec<GitHubCreateTreeEntry>> {
	let mut chunks = Vec::new();
	let mut chunk: Vec<GitHubCreateTreeEntry> = Vec::new();
	let mut chunk_bytes = 0;

	for entry in entries {
		let entry_bytes = entry.path.len() + entry.source.inline_len();

		if !chunk.is_empty() && chunk_bytes + entry_bytes > inline_bytes {
			chunks.push(std::mem::take(&mut chunk));
			chunk_bytes = 0;
		}

		chunk_bytes += entry_bytes;
		chunk.push(entry);
	}

	if !chunk.is_empty() {
		chunks.push(chunk);
	}

	chunks
}

/// The result of a git object write that did not fail outright.
enum GitObjectWrite<T> {
	Created(T),
	/// GitHub refused the write in a way the hosted fallback can work around.
	Refused(String),
}

/// POST a git object, backing off while GitHub rate limits the write.
///
/// A rate-limited write is retried once per entry of
/// `limits.rate_limit_retry_delays`. Each retry waits as long as GitHub's
/// `retry-after` header (or `x-ratelimit-reset`, when no requests remain)
/// asks, and the configured delay when GitHub gives no hint. If GitHub still
/// rate limits the write, asks for a wait longer than
/// `limits.rate_limit_max_wait`, or the token lacks `contents: write`, the
/// write is [`GitObjectWrite::Refused`] with a reason naming the actual cause.
///
/// A write that times out, loses its connection, or gets a `5xx` answer is
/// resent once per entry of `limits.failure_retry_delays` before it fails.
async fn write_git_object<Body, Response>(
	client: &GitHubClient,
	repository: &str,
	path: &str,
	body: &Body,
	limits: &ReleaseTreeLimits<'_>,
) -> MonochangeResult<GitObjectWrite<Response>>
where
	Body: Serialize + ?Sized,
	Response: DeserializeOwned,
{
	let api_error = |error: &GitHubClientError| {
		MonochangeError::Config(format_github_api_error("POST", path, error))
	};
	let operation = format!("POST {path}");
	let mut delays = limits.rate_limit_retry_delays.iter();
	let mut failure_delays = limits.failure_retry_delays.iter();

	loop {
		let sent = client.post_raw(path, Some(body)).await;
		let failure = match &sent {
			Ok(response) if response.status().is_server_error() => {
				Some(format!("HTTP {}", response.status().as_u16()))
			}
			Ok(_) => None,
			Err(error) => Some(error.to_string()),
		};

		if let Some(failure) = failure
			&& let Some(&delay) = failure_delays.next()
		{
			warn_retry(&RetryNotice {
				service: "GitHub",
				operation: &operation,
				reason: RetryReason::Failed(&failure),
				wait: delay,
				retry: limits.failure_retry_delays.len() - failure_delays.len(),
				max_retries: limits.failure_retry_delays.len(),
			});
			tokio::time::sleep(delay).await;
			continue;
		}

		let response = sent.map_err(|error| api_error(&error))?;
		let header = |name: &str| {
			response
				.headers()
				.get(name)
				.and_then(|value| value.to_str().ok())
		};
		let requested_wait = github_rate_limit_wait(
			header("retry-after"),
			header("x-ratelimit-remaining"),
			header("x-ratelimit-reset"),
			unix_now_seconds(),
		);

		let error = match map_github_response::<Response>(response).await {
			Ok(parsed) => return Ok(GitObjectWrite::Created(parsed)),
			Err(error) => error,
		};

		let (status, message) = github_error_status(&error);

		if is_github_rate_limit(status, message) {
			let Some(&fallback) = delays.next() else {
				return Ok(GitObjectWrite::Refused(format!(
					"GitHub kept rate limiting git object writes in {repository} after {} retries (status {status}: {})",
					limits.rate_limit_retry_delays.len(),
					message
				)));
			};
			let delay = requested_wait.unwrap_or(fallback);

			if delay > limits.rate_limit_max_wait {
				return Ok(GitObjectWrite::Refused(format!(
					"GitHub rate limited git object writes in {repository} and asked for a {}s wait, longer than the {}s monochange allows (status {status}: {})",
					delay.as_secs(),
					limits.rate_limit_max_wait.as_secs(),
					message
				)));
			}

			warn_retry(&RetryNotice {
				service: "GitHub",
				operation: &operation,
				reason: RetryReason::RateLimited,
				wait: delay,
				retry: limits.rate_limit_retry_delays.len() - delays.len(),
				max_retries: limits.rate_limit_retry_delays.len(),
			});
			tokio::time::sleep(delay).await;
			continue;
		}

		if status == 403 {
			return Ok(GitObjectWrite::Refused(format!(
				"the token cannot create git objects in {repository} ({message}); grant the job `contents: write`"
			)));
		}

		return Err(api_error(&error));
	}
}

/// The HTTP status and message of a GitHub API error, or `(0, "")` for an
/// error that never got a GitHub response.
fn github_error_status(error: &GitHubClientError) -> (u16, &str) {
	match error {
		GitHubClientError::GitHub {
			status_code,
			message,
			..
		} => (status_code.as_u16(), message.as_str()),
		GitHubClientError::Other(_) => (0, ""),
	}
}

/// How long GitHub asked a rate-limited client to wait, from the response's
/// `retry-after`, `x-ratelimit-remaining`, and `x-ratelimit-reset` headers.
///
/// `retry-after` wins. Otherwise, when no requests remain, the wait lasts
/// until `x-ratelimit-reset` (a UNIX timestamp), and at least one second.
/// `None` means GitHub gave no usable hint.
fn github_rate_limit_wait(
	retry_after: Option<&str>,
	remaining: Option<&str>,
	reset: Option<&str>,
	now_unix_seconds: u64,
) -> Option<Duration> {
	let parse = |value: Option<&str>| value?.trim().parse::<u64>().ok();

	if let Some(seconds) = parse(retry_after) {
		return Some(Duration::from_secs(seconds));
	}

	if parse(remaining) != Some(0) {
		return None;
	}

	let reset = parse(reset)?;
	Some(Duration::from_secs(
		reset.saturating_sub(now_unix_seconds).max(1),
	))
}

fn unix_now_seconds() -> u64 {
	std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map_or(0, |elapsed| elapsed.as_secs())
}

/// Whether GitHub answered with a primary or secondary rate limit rather
/// than a permission error. Both arrive as `403` (or `429`) and octocrab's
/// error drops the headers, so the message is what tells them apart.
fn is_github_rate_limit(status: u16, message: &str) -> bool {
	status == 429 || (status == 403 && message.to_ascii_lowercase().contains("rate limit"))
}

/// Sync existing GitHub releases so retargeted tags point at the new commits.
#[tracing::instrument(skip_all)]
#[must_use = "the sync result must be checked"]
#[allow(clippy::let_and_return, tail_expr_drop_order)]
pub async fn sync_retargeted_releases(
	source: &SourceConfiguration,
	tag_updates: &[RetargetTagResult],
	dry_run: bool,
) -> MonochangeResult<Vec<RetargetProviderResult>> {
	let client = github_client_from_env(source).await?;
	sync_retargeted_releases_with_client(&client, source, tag_updates, dry_run).await
}

async fn publish_release_requests_with_client(
	client: &GitHubClient,
	requests: &[GitHubReleaseRequest],
) -> MonochangeResult<Vec<GitHubReleaseOutcome>> {
	let mut outcomes = Vec::with_capacity(requests.len());

	for request in requests {
		outcomes.push(publish_release_request_with_client(client, request, None).await?);
	}

	Ok(outcomes)
}

async fn publish_release_request_with_client(
	client: &GitHubClient,
	request: &GitHubReleaseRequest,
	make_latest: Option<bool>,
) -> MonochangeResult<GitHubReleaseOutcome> {
	tracing::info!(tag = %request.tag_name, repository = %request.repository, "publishing GitHub release");
	let payload = GitHubReleasePayload {
		tag_name: &request.tag_name,
		name: &request.name,
		body: request.body.as_deref(),
		draft: request.draft,
		prerelease: request.prerelease,
		generate_release_notes: request.generate_release_notes,

		make_latest: make_latest.map(|latest| if latest { "true" } else { "false" }),
	};
	let existing = lookup_existing_release_with_client(client, request).await?;

	let (operation, response) = match existing {
		Some(existing) => {
			// GitHub generates notes only for a new release. A body without
			// notes of its own would erase them, so leave the body as it is.
			let payload = GitHubReleasePayload {
				body: payload.body.filter(|body| !is_only_release_marker(body)),
				..payload
			};

			(
				GitHubReleaseOperation::Updated,
				patch_json::<_, GitHubReleaseResponse>(
					client,
					&format!(
						"/repos/{}/{}/releases/{}",
						request.owner, request.repo, existing.id
					),
					&payload,
				)
				.await?,
			)
		}
		None => {
			(
				GitHubReleaseOperation::Created,
				post_json::<_, GitHubReleaseResponse>(
					client,
					&format!("/repos/{}/{}/releases", request.owner, request.repo),
					&payload,
				)
				.await?,
			)
		}
	};

	Ok(GitHubReleaseOutcome {
		provider: SourceProvider::GitHub,
		repository: request.repository.clone(),
		tag_name: request.tag_name.clone(),
		operation,
		url: response.html_url,
	})
}

#[cfg_attr(not(test), allow(dead_code))]
async fn publish_release_pull_request_with_client(
	client: &GitHubClient,
	request: &GitHubPullRequestRequest,
) -> MonochangeResult<GitHubPullRequestOutcome> {
	let existing = lookup_existing_pull_request_with_client(client, request).await?;
	publish_release_pull_request_with_existing_pull_request(
		client,
		request,
		existing.as_ref(),
		"",
		"SQUASH",
	)
	.await
}

async fn publish_release_pull_request_with_existing_pull_request(
	client: &GitHubClient,
	request: &GitHubPullRequestRequest,
	existing: Option<&GitHubExistingPullRequest>,
	head_commit: &str,
	merge_method: &str,
) -> MonochangeResult<GitHubPullRequestOutcome> {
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

	let (operation, pull_request) = match existing {
		Some(existing_pull_request) if content_matches => {
			(
				if head_matches_existing && labels_match && !request.auto_merge {
					GitHubPullRequestOperation::Skipped
				} else {
					GitHubPullRequestOperation::Updated
				},
				GitHubPullRequestResponse {
					number: existing_pull_request.number,
					html_url: existing_pull_request.html_url.clone(),
					node_id: existing_pull_request.node_id.clone(),
				},
			)
		}

		Some(existing_pull_request) => {
			(
				GitHubPullRequestOperation::Updated,
				sync_existing_pull_request_metadata(client, request, existing_pull_request).await?,
			)
		}
		None => {
			(
				GitHubPullRequestOperation::Created,
				post_json::<_, GitHubPullRequestResponse>(
					client,
					&format!("/repos/{}/{}/pulls", request.owner, request.repo),
					&GitHubPullRequestPayload {
						title: &request.title,
						head: &request.head_branch,
						base: &request.base_branch,
						body: &request.body,
						draft: false,
					},
				)
				.await?,
			)
		}
	};

	if !request.labels.is_empty() && !labels_match {
		let _: serde_json::Value = post_json(
			client,
			&format!(
				"/repos/{}/{}/issues/{}/labels",
				request.owner, request.repo, pull_request.number
			),
			&GitHubLabelsPayload {
				labels: &request.labels,
			},
		)
		.await?;
	}

	if request.auto_merge {
		enable_pull_request_auto_merge_with_client(client, &pull_request.node_id, merge_method)
			.await?;
	}

	Ok(GitHubPullRequestOutcome {
		provider: SourceProvider::GitHub,
		repository: request.repository.clone(),
		number: pull_request.number,
		head_branch: request.head_branch.clone(),
		operation,
		url: pull_request.html_url,
	})
}

async fn sync_retargeted_releases_with_client(
	client: &GitHubClient,
	source: &SourceConfiguration,
	tag_updates: &[RetargetTagResult],
	dry_run: bool,
) -> MonochangeResult<Vec<RetargetProviderResult>> {
	let mut results = Vec::with_capacity(tag_updates.len());

	for update in tag_updates {
		if dry_run {
			results.push(RetargetProviderResult {
				provider: SourceProvider::GitHub,
				tag_name: update.tag_name.clone(),
				target_commit: update.to_commit.clone(),
				operation: RetargetProviderOperation::Planned,
				url: None,
				message: None,
			});
			continue;
		}

		let path = format!(
			"/repos/{}/{}/releases/tags/{}",
			source.owner, source.repo, update.tag_name
		);
		let Some(existing) = get_optional_json::<GitHubExistingRelease>(client, &path).await?
		else {
			return Err(MonochangeError::Config(format!(
				"GitHub release for tag `{}` could not be found",
				update.tag_name
			)));
		};

		if existing.target_commitish.as_deref() == Some(update.to_commit.as_str())
			|| update.operation == RetargetOperation::AlreadyUpToDate
		{
			results.push(RetargetProviderResult {
				provider: SourceProvider::GitHub,
				tag_name: update.tag_name.clone(),
				target_commit: update.to_commit.clone(),
				operation: RetargetProviderOperation::AlreadyAligned,
				url: existing.html_url,
				message: None,
			});
			continue;
		}
		let response = patch_json::<_, GitHubReleaseResponse>(
			client,
			&format!(
				"/repos/{}/{}/releases/{}",
				source.owner, source.repo, existing.id
			),
			&GitHubReleaseRetargetPayload {
				target_commitish: &update.to_commit,
			},
		)
		.await?;
		results.push(RetargetProviderResult {
			provider: SourceProvider::GitHub,
			tag_name: update.tag_name.clone(),
			target_commit: update.to_commit.clone(),
			operation: RetargetProviderOperation::Synced,
			url: response.html_url,
			message: None,
		});
	}

	Ok(results)
}

async fn sync_existing_pull_request_metadata(
	client: &GitHubClient,
	request: &GitHubPullRequestRequest,
	existing: &GitHubExistingPullRequest,
) -> MonochangeResult<GitHubPullRequestResponse> {
	patch_json::<_, GitHubPullRequestResponse>(
		client,
		&format!(
			"/repos/{}/{}/pulls/{}",
			request.owner, request.repo, existing.number
		),
		&GitHubPullRequestUpdatePayload {
			title: &request.title,
			body: &request.body,
			base: &request.base_branch,
		},
	)
	.await
}

async fn lookup_existing_release_with_client(
	client: &GitHubClient,
	request: &GitHubReleaseRequest,
) -> MonochangeResult<Option<GitHubExistingRelease>> {
	get_optional_json(
		client,
		&format!(
			"/repos/{}/{}/releases/tags/{}",
			request.owner,
			request.repo,
			encode(&request.tag_name)
		),
	)
	.await
}

async fn lookup_existing_pull_request_with_client(
	client: &GitHubClient,
	request: &GitHubPullRequestRequest,
) -> MonochangeResult<Option<GitHubExistingPullRequest>> {
	let path = open_pull_requests_path(
		&request.owner,
		&request.repo,
		&request.head_branch,
		&request.base_branch,
	);
	let pull_requests = get_json::<Vec<GitHubExistingPullRequest>>(client, &path).await?;
	let repository = format!("{}/{}", request.owner, request.repo);
	Ok(pull_requests.into_iter().find(|pull| {
		pull.head
			.repo
			.as_ref()
			.is_none_or(|repo| repo.full_name.eq_ignore_ascii_case(&repository))
	}))
}

/// List open pull requests from `head_branch` into `base_branch`.
///
/// GitHub filters `head` by owner, not repository, so a fork under the same
/// owner can still appear in the result.
fn open_pull_requests_path(
	owner: &str,
	repo: &str,
	head_branch: &str,
	base_branch: &str,
) -> String {
	format!(
		"/repos/{owner}/{repo}/pulls?state=open&head={}:{}&base={}&per_page=100",
		encode(owner),
		encode(head_branch),
		encode(base_branch)
	)
}

#[allow(clippy::let_and_return)]
async fn lookup_existing_pull_request(
	source: &SourceConfiguration,
	request: &GitHubPullRequestRequest,
) -> MonochangeResult<Option<GitHubExistingPullRequest>> {
	let client = github_client_from_env(source).await?;
	lookup_existing_pull_request_with_client(&client, request).await
}

/// Choose how GitHub's auto-merge merges `request`.
///
/// A `merge_pr` sync connects the release commits to the base branch through
/// the extra parents of its commit, which a squash would drop.
fn auto_merge_method(
	source: &SourceConfiguration,
	request: &GitHubPullRequestRequest,
) -> &'static str {
	let sync = &source.pull_requests.sync;

	if sync.mode == SyncMode::MergePr && request.head_branch == sync.branch {
		return "MERGE";
	}

	"SQUASH"
}

async fn enable_pull_request_auto_merge_with_client(
	client: &GitHubClient,
	node_id: &str,
	merge_method: &str,
) -> MonochangeResult<()> {
	let response = client
		.graphql::<GraphqlEnableAutoMergeResponse>(&json!({
			"query": "mutation($pullRequestId: ID!, $mergeMethod: PullRequestMergeMethod!) { enablePullRequestAutoMerge(input: { pullRequestId: $pullRequestId, mergeMethod: $mergeMethod }) { pullRequest { number } } }",
			"variables": {
				"pullRequestId": node_id,
				"mergeMethod": merge_method,
			},
		}))
		.await
		.map_err(|error| {
			MonochangeError::Config(format!(
				"failed to enable GitHub pull request auto merge: {error}"
			))
		})?;

	if response
		.enable_pull_request_auto_merge
		.and_then(|payload| payload.pull_request)
		.is_none()
	{
		return Err(MonochangeError::Config(
			"GitHub pull request auto merge returned no pull request payload".to_string(),
		));
	}
	Ok(())
}

/// Resolve a GitHub API token, preferring environment variables and falling
/// back to the authenticated GitHub CLI credential when neither is set.
///
/// Precedence: `GITHUB_TOKEN` > `GH_TOKEN` > `gh auth token`.
async fn resolve_github_token() -> Result<String, String> {
	if let Ok(token) = env::var("GITHUB_TOKEN") {
		return Ok(token);
	}

	if let Ok(token) = env::var("GH_TOKEN") {
		return Ok(token);
	}

	github_cli_token().await
}

/// Retrieve the active GitHub CLI credential via `gh auth token`.
///
/// Successful lookups are cached per `PATH` value for the lifetime of the
/// process so multi-call GitHub workflows avoid paying repeated `gh` subprocess
/// startups while tests that override `PATH` remain isolated.
async fn github_cli_token() -> Result<String, String> {
	static CLI_TOKEN_CACHE: OnceLock<
		std::sync::Mutex<std::collections::HashMap<Option<std::ffi::OsString>, String>>,
	> = OnceLock::new();
	let path_key = env::var_os("PATH");
	if let Some(cached) = CLI_TOKEN_CACHE
		.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
		.lock()
		.ok()
		.and_then(|cache| cache.get(&path_key).cloned())
	{
		return Ok(cached);
	}

	let output = tokio::process::Command::new("gh")
		.args(["auth", "token"])
		.stdin(std::process::Stdio::null())
		.stderr(std::process::Stdio::piped())
		.output()
		.await
		.map_err(|error| format!("failed to run `gh auth token`: {error}"))?;

	if !output.status.success() {
		let stderr = String::from_utf8_lossy(&output.stderr);
		let stderr = stderr.trim();
		let suffix = if stderr.is_empty() {
			String::new()
		} else {
			format!(": {stderr}")
		};

		return Err(format!(
			"`gh auth token` exited with status {}{}",
			output.status.code().unwrap_or(-1),
			suffix,
		));
	}

	let token = String::from_utf8_lossy(&output.stdout).trim().to_string();

	if token.is_empty() {
		return Err("`gh auth token` returned an empty token".to_string());
	}

	if let Ok(mut cache) = CLI_TOKEN_CACHE
		.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
		.lock()
	{
		cache.insert(path_key, token.clone());
	}

	Ok(token)
}

async fn github_client_from_env(source: &SourceConfiguration) -> MonochangeResult<GitHubClient> {
	let token = resolve_github_token().await.map_err(|error| {
		MonochangeError::Config(format!(
			"set `GITHUB_TOKEN` (or `GH_TOKEN`) before running GitHub automation, or sign in with `gh auth login`: {error}"
		))
	})?;
	let env_api_url = env::var("GITHUB_API_URL").ok();
	let api_url = source.api_url.as_deref().or(env_api_url.as_deref());
	build_github_client(&token, api_url)
}

/// Client specifically for Git Database API operations that create blobs, trees,
/// commits, and update refs. In GitHub Actions, this must use `GITHUB_TOKEN`
/// (not a PAT) for GitHub to auto-sign commits with the web-flow GPG key.
fn github_commit_client_from_env(source: &SourceConfiguration) -> MonochangeResult<GitHubClient> {
	let token = env::var("GITHUB_COMMIT_TOKEN")
		.or_else(|_| env::var("GITHUB_TOKEN"))
		.map_err(|_| {
			MonochangeError::Config(
				"set `GITHUB_COMMIT_TOKEN` (or `GITHUB_TOKEN`) for GitHub commit verification"
					.to_string(),
			)
		})?;
	let env_api_url = env::var("GITHUB_API_URL").ok();
	let api_url = source.api_url.as_deref().or(env_api_url.as_deref());
	build_github_client(&token, api_url)
}

/// How long a GitHub API response may stay silent before the request fails.
///
/// GitHub ends API requests that run longer than ten seconds itself, so this
/// only trips on a stalled connection, which would otherwise hang the command.
const GITHUB_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// How many times a GitHub API request is retried after a rate limit, a `5xx`
/// status, or a dropped connection.
const GITHUB_MAX_RETRIES: usize = 3;

/// The wait after a `429` that names no wait. GitHub asks for at least a
/// minute; see
/// <https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#exceeding-the-rate-limit>.
const GITHUB_MIN_RATE_LIMIT_WAIT_SECONDS: u64 = 60;

/// How a GitHub client retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GitHubRetries {
	/// Wait as long as GitHub's rate-limit headers ask, announcing each wait
	/// as a warning so the command does not look hung.
	WaitForRateLimits,
	/// Retry `429`s, `5xx`s, and dropped connections at once, a few times.
	///
	/// For callers that handle rate limits themselves
	/// ([`create_release_tree`]) or would rather skip the work than wait
	/// (changeset enrichment, which runs under its own timeout).
	Immediate,
}

const DEFAULT_GITHUB_API_BASE_URL: &str = "https://api.github.com";

#[derive(Debug)]
enum GitHubClientError {
	GitHub {
		status_code: http::StatusCode,
		message: String,
		documentation_url: Option<String>,
		errors: Option<Vec<serde_json::Value>>,
	},
	Other(String),
}

impl std::fmt::Display for GitHubClientError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::GitHub {
				status_code,
				message,
				..
			} => write!(f, "status {}: {message}", status_code.as_u16()),
			Self::Other(message) => f.write_str(message),
		}
	}
}

#[derive(Debug, Clone)]
struct GitHubClient {
	http: reqwest::Client,
	base_uri: String,
	retries: GitHubRetries,
}

#[derive(Debug, Deserialize)]
struct GitHubApiErrorPayload {
	#[serde(default)]
	message: Option<String>,
	#[serde(default)]
	documentation_url: Option<String>,
	#[serde(default)]
	errors: Option<Vec<serde_json::Value>>,
}

impl GitHubClient {
	fn url_for(&self, path: &str) -> String {
		if path.starts_with("http://") || path.starts_with("https://") {
			return path.to_string();
		}
		if path.starts_with('/') {
			format!("{}{path}", self.base_uri)
		} else {
			format!("{}/{path}", self.base_uri)
		}
	}

	async fn send_once(
		&self,
		method: Method,
		path: &str,
		body_bytes: Option<&[u8]>,
	) -> Result<reqwest::Response, GitHubClientError> {
		let mut builder = self.http.request(method, self.url_for(path));
		if let Some(bytes) = body_bytes {
			builder = builder
				.header(CONTENT_TYPE, "application/json")
				.body(bytes.to_vec());
		}
		builder
			.send()
			.await
			.map_err(|error| GitHubClientError::Other(error.to_string()))
	}

	async fn send_with_retries(
		&self,
		method: Method,
		path: &str,
		body_bytes: Option<&[u8]>,
	) -> Result<reqwest::Response, GitHubClientError> {
		for attempt in 0..=GITHUB_MAX_RETRIES {
			let result = self.send_once(method.clone(), path, body_bytes).await;
			let retries_remaining = GITHUB_MAX_RETRIES.saturating_sub(attempt + 1);
			let can_retry = attempt < GITHUB_MAX_RETRIES;

			let response = match result {
				Ok(response) => response,
				Err(error) if can_retry => {
					if matches!(self.retries, GitHubRetries::WaitForRateLimits) {
						GitHubRetryNotices::announce(
							method.as_str(),
							path,
							RetryReason::Failed(&error.to_string()),
							Duration::ZERO,
							retries_remaining,
						);
					}
					continue;
				}
				Err(error) => return Err(error),
			};

			let status = response.status();
			if status.is_success() || !can_retry {
				return Ok(response);
			}

			match self.retries {
				GitHubRetries::WaitForRateLimits => {
					if status.is_server_error() {
						GitHubRetryNotices::retry_after_error(
							method.as_str(),
							path,
							status,
							retries_remaining,
						);
						continue;
					}

					let header = |name: &str| {
						response
							.headers()
							.get(name)
							.and_then(|value| value.to_str().ok())
					};
					let retry_after = header("retry-after");
					let remaining = header("x-ratelimit-remaining");
					let reset = header("x-ratelimit-reset");
					let is_rate_limited = status.as_u16() == 429
						|| (status.as_u16() == 403
							&& (retry_after.is_some() || remaining.map(str::trim) == Some("0")));

					if is_rate_limited {
						let wait = github_rate_limit_wait(
							retry_after,
							remaining,
							reset,
							unix_now_seconds(),
						)
						.unwrap_or(Duration::from_secs(GITHUB_MIN_RATE_LIMIT_WAIT_SECONDS));
						GitHubRetryNotices::rate_limited(
							method.as_str(),
							path,
							status,
							retries_remaining,
							wait.as_secs(),
						);
						tokio::time::sleep(wait).await;
						continue;
					}
				}
				GitHubRetries::Immediate => {
					if status.is_server_error() || status.as_u16() == 429 {
						continue;
					}
				}
			}

			return Ok(response);
		}

		Err(GitHubClientError::Other(
			"GitHub request exhausted retry attempts".to_string(),
		))
	}

	async fn get<T, P, Q>(&self, path: P, _query: Option<&Q>) -> Result<T, GitHubClientError>
	where
		T: DeserializeOwned,
		P: AsRef<str>,
		Q: Serialize + ?Sized,
	{
		let response = self
			.send_with_retries(Method::GET, path.as_ref(), None)
			.await?;
		map_github_response(response).await
	}

	async fn post<B, T>(&self, path: &str, body: Option<&B>) -> Result<T, GitHubClientError>
	where
		B: Serialize + ?Sized,
		T: DeserializeOwned,
	{
		let body_bytes = serialize_optional_body(body)?;
		let response = self
			.send_with_retries(Method::POST, path, body_bytes.as_deref())
			.await?;
		map_github_response(response).await
	}

	async fn patch<B, T>(&self, path: &str, body: Option<&B>) -> Result<T, GitHubClientError>
	where
		B: Serialize + ?Sized,
		T: DeserializeOwned,
	{
		let body_bytes = serialize_optional_body(body)?;
		let response = self
			.send_with_retries(Method::PATCH, path, body_bytes.as_deref())
			.await?;
		map_github_response(response).await
	}

	async fn post_raw<B>(
		&self,
		path: &str,
		body: Option<&B>,
	) -> Result<reqwest::Response, GitHubClientError>
	where
		B: Serialize + ?Sized,
	{
		let body_bytes = serialize_optional_body(body)?;
		self.send_once(Method::POST, path, body_bytes.as_deref())
			.await
	}

	async fn delete_raw(&self, path: &str) -> Result<reqwest::Response, GitHubClientError> {
		self.send_with_retries(Method::DELETE, path, None).await
	}

	async fn graphql<T>(&self, payload: &impl Serialize) -> Result<T, GitHubClientError>
	where
		T: DeserializeOwned,
	{
		let response: serde_json::Value = self.post("/graphql", Some(payload)).await?;
		if let Some(errors) = response
			.get("errors")
			.and_then(serde_json::Value::as_array)
			.filter(|errors| !errors.is_empty())
		{
			let detail = errors
				.iter()
				.map(|error| {
					error
						.get("message")
						.and_then(serde_json::Value::as_str)
						.map_or_else(|| error.to_string(), ToString::to_string)
				})
				.collect::<Vec<_>>()
				.join("; ");
			return Err(GitHubClientError::Other(format!("GraphQL error: {detail}")));
		}

		let target = response.get("data").cloned().unwrap_or(response);
		serde_json::from_value(target).map_err(|error| GitHubClientError::Other(error.to_string()))
	}
}

fn serialize_optional_body<B: Serialize + ?Sized>(
	body: Option<&B>,
) -> Result<Option<Vec<u8>>, GitHubClientError> {
	body.map(|value| {
		serde_json::to_vec(value).map_err(|error| GitHubClientError::Other(error.to_string()))
	})
	.transpose()
}

async fn read_github_response_text(
	response: reqwest::Response,
) -> Result<String, GitHubClientError> {
	let status = response.status();
	let body = response
		.bytes()
		.await
		.map_err(|error| GitHubClientError::Other(error.to_string()))?;

	if !status.is_success() {
		let parsed = std::str::from_utf8(&body)
			.ok()
			.and_then(|text| serde_json::from_str::<GitHubApiErrorPayload>(text).ok());
		let fallback = || {
			let text = String::from_utf8_lossy(&body).trim().to_string();
			if text.is_empty() {
				status
					.canonical_reason()
					.unwrap_or("request failed")
					.to_string()
			} else {
				text
			}
		};
		let (message, documentation_url, errors) = match parsed {
			Some(payload) => {
				(
					payload.message.unwrap_or_else(fallback),
					payload.documentation_url,
					payload.errors,
				)
			}
			None => (fallback(), None, None),
		};
		return Err(GitHubClientError::GitHub {
			status_code: status,
			message,
			documentation_url,
			errors,
		});
	}

	String::from_utf8(body.to_vec()).map_err(|error| GitHubClientError::Other(error.to_string()))
}

async fn map_github_response<T: DeserializeOwned>(
	response: reqwest::Response,
) -> Result<T, GitHubClientError> {
	let body = read_github_response_text(response).await?;
	serde_json::from_str(&body).map_err(|error| GitHubClientError::Other(error.to_string()))
}

/// Announces the GitHub client's retries, so a run waiting out a rate limit
/// says so instead of looking hung.
struct GitHubRetryNotices;

impl GitHubRetryNotices {
	fn announce(
		method: &str,
		path: &str,
		reason: RetryReason<'_>,
		wait: Duration,
		retries_remaining: usize,
	) {
		let operation = format!("{method} {path}");
		warn_retry(&RetryNotice {
			service: "GitHub",
			operation: &operation,
			reason,
			wait,
			retry: GITHUB_MAX_RETRIES.saturating_sub(retries_remaining),
			max_retries: GITHUB_MAX_RETRIES,
		});
	}

	fn retry_after_error(
		method: &str,
		path: &str,
		status_code: http::StatusCode,
		retries_remaining: usize,
	) {
		// Only a `5xx` is retried immediately; a non-rate-limit `403` is not retried.
		if status_code.is_server_error() {
			let detail = format!("HTTP {}", status_code.as_u16());
			Self::announce(
				method,
				path,
				RetryReason::Failed(&detail),
				Duration::ZERO,
				retries_remaining,
			);
		}
	}

	fn rate_limited(
		method: &str,
		path: &str,
		_status_code: http::StatusCode,
		retries_remaining: usize,
		waiting_seconds: u64,
	) {
		Self::announce(
			method,
			path,
			RetryReason::RateLimited,
			Duration::from_secs(waiting_seconds),
			retries_remaining,
		);
	}
}

fn build_github_client(token: &str, base_uri: Option<&str>) -> MonochangeResult<GitHubClient> {
	build_github_client_with_retries(token, base_uri, GitHubRetries::WaitForRateLimits)
}

fn build_github_client_with_retries(
	token: &str,
	base_uri: Option<&str>,
	retries: GitHubRetries,
) -> MonochangeResult<GitHubClient> {
	ensure_rustls_provider();
	let resolved_base = match base_uri {
		Some(raw) => {
			let parsed = reqwest::Url::parse(raw).map_err(|error| {
				MonochangeError::Config(format!(
					"failed to configure GitHub base URL `{raw}`: {error}"
				))
			})?;
			parsed.as_str().trim_end_matches('/').to_string()
		}
		None => DEFAULT_GITHUB_API_BASE_URL.to_string(),
	};

	let mut headers = HeaderMap::new();
	headers.insert(
		ACCEPT,
		HeaderValue::from_static("application/vnd.github+json"),
	);
	headers.insert(USER_AGENT, HeaderValue::from_static("monochange"));
	headers.insert(
		HeaderName::from_static("x-github-api-version"),
		HeaderValue::from_static("2022-11-28"),
	);
	let auth_value = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|error| {
		MonochangeError::Config(format!("failed to build GitHub API client: {error}"))
	})?;
	headers.insert(AUTHORIZATION, auth_value);

	let http = reqwest::Client::builder()
		.default_headers(headers)
		.connect_timeout(PROVIDER_HTTP_CONNECT_TIMEOUT)
		.read_timeout(GITHUB_READ_TIMEOUT)
		.build()
		.map_err(|error| {
			MonochangeError::Config(format!("failed to build GitHub API client: {error}"))
		})?;

	Ok(GitHubClient {
		http,
		base_uri: resolved_base,
		retries,
	})
}

fn format_github_api_error(method: &str, path: &str, error: &GitHubClientError) -> String {
	match error {
		GitHubClientError::GitHub {
			status_code,
			message,
			documentation_url,
			errors,
		} => {
			let mut parts = vec![format!("status {}", status_code.as_u16()), message.clone()];
			if let Some(documentation_url) = documentation_url {
				parts.push(format!("documentation: {documentation_url}"));
			}

			let mut rejects_long_body = false;
			if let Some(errors) = errors
				&& !errors.is_empty()
			{
				for error in errors {
					let rendered = error.to_string();
					rejects_long_body |= is_body_too_long_error(&rendered);
					parts.push(format!("details: {rendered}"));
				}
			}
			let message = format!("GitHub API {method} `{path}` failed: {}", parts.join("; "));
			if rejects_long_body {
				return format!("{message}{}", github_body_limit_hint());
			}

			message
		}
		GitHubClientError::Other(message) => {
			format!("GitHub API {method} `{path}` failed: {message}")
		}
	}
}

/// Detect GitHub's rejection of an oversized pull request body.
fn is_body_too_long_error(details: &str) -> bool {
	details.contains("body is too long")
}

/// Point the operator at the setting that bounds the release request body.
fn github_body_limit_hint() -> String {
	format!(
		"; the rendered release pull request body exceeded GitHub's {GITHUB_PULL_REQUEST_BODY_LIMIT} character limit. Set `[source.pull_requests].body_style = \"summary\"` to publish the notes only to the changelog files, or lower `[source.pull_requests].max_body_chars` below the limit to keep the inline notes bounded."
	)
}

async fn get_optional_json<T>(client: &GitHubClient, path: &str) -> MonochangeResult<Option<T>>
where
	T: DeserializeOwned,
{
	match client.get::<T, _, ()>(path, None).await {
		Ok(value) => Ok(Some(value)),

		Err(GitHubClientError::GitHub { status_code, .. }) if status_code.as_u16() == 404 => {
			Ok(None)
		}

		Err(error) => {
			Err(MonochangeError::Config(format_github_api_error(
				"GET", path, &error,
			)))
		}
	}
}

async fn get_json<T>(client: &GitHubClient, path: &str) -> MonochangeResult<T>
where
	T: DeserializeOwned,
{
	match client.get::<T, _, ()>(path, None).await {
		Ok(value) => Ok(value),
		Err(error) => {
			Err(MonochangeError::Config(format_github_api_error(
				"GET", path, &error,
			)))
		}
	}
}

async fn post_json<Body, Response>(
	client: &GitHubClient,
	path: &str,
	body: &Body,
) -> MonochangeResult<Response>
where
	Body: Serialize + ?Sized,
	Response: DeserializeOwned,
{
	client
		.post(path, Some(body))
		.await
		.map_err(|error| MonochangeError::Config(format_github_api_error("POST", path, &error)))
}

async fn patch_json<Body, Response>(
	client: &GitHubClient,
	path: &str,
	body: &Body,
) -> MonochangeResult<Response>
where
	Body: Serialize + ?Sized,
	Response: DeserializeOwned,
{
	client
		.patch(path, Some(body))
		.await
		.map_err(|error| MonochangeError::Config(format_github_api_error("PATCH", path, &error)))
}

async fn join_existing_pull_request_lookup(
	handle: tokio::task::JoinHandle<MonochangeResult<Option<GitHubExistingPullRequest>>>,
) -> MonochangeResult<Option<GitHubExistingPullRequest>> {
	handle.await.map_err(|_| {
		MonochangeError::Config("failed to join GitHub pull request lookup task".to_string())
	})?
}

async fn git_checkout_branch(root: &Path, branch: &str) -> MonochangeResult<()> {
	if matches!(git_current_branch(root).await.as_deref(), Ok(current) if current == branch) {
		return Ok(());
	}

	run_command(
		git_checkout_branch_command(root, branch),
		"prepare release pull request branch",
	)
	.await
}

async fn git_stage_paths(
	root: &Path,
	tracked_paths: &[PathBuf],
	stage_all: bool,
) -> MonochangeResult<()> {
	let stageable_paths = resolve_stageable_release_paths(root, tracked_paths).await?;

	if stageable_paths.is_empty() {
		return Ok(());
	}
	let command = if stage_all {
		git_stage_all_command(root)
	} else {
		git_stage_paths_command(root, &stageable_paths)
	};

	run_command(command, "stage release pull request files").await
}

async fn resolve_stageable_release_paths(
	root: &Path,
	tracked_paths: &[PathBuf],
) -> MonochangeResult<Vec<PathBuf>> {
	if tracked_paths.is_empty() {
		return Ok(Vec::new());
	}

	let path_filter = DiscoveryPathFilter::new(root);
	let mut candidates = Vec::with_capacity(tracked_paths.len());

	for path in tracked_paths {
		let relative = root_relative_path(root, path);

		if !relative.starts_with(".monochange/releases")
			&& release_path_is_ignored_by_filter(root, relative, &path_filter)
		{
			continue;
		}

		candidates.push((path, relative.to_string_lossy().replace('\\', "/")));
	}

	if candidates.is_empty() {
		return Ok(Vec::new());
	}

	let candidate_relatives = candidates
		.iter()
		.map(|(_, relative)| relative.as_str())
		.collect::<Vec<_>>();
	let tracked_set = git_tracked_paths_batch(root, &candidate_relatives).await?;

	let mut untracked_existing = Vec::new();
	for (path, relative) in &candidates {
		if !tracked_set.contains(relative) && root.join(path).exists() {
			untracked_existing.push(relative.as_str());
		}
	}

	let ignored_set = if untracked_existing.is_empty() {
		BTreeSet::new()
	} else {
		git_ignored_paths_batch(root, &untracked_existing).await?
	};

	let mut stageable_paths = Vec::with_capacity(candidates.len());
	for (path, relative) in candidates {
		if tracked_set.contains(&relative)
			|| (root.join(path).exists() && !ignored_set.contains(&relative))
		{
			stageable_paths.push(path.clone());
		}
	}

	Ok(stageable_paths)
}

fn root_relative_path<'a>(root: &Path, path: &'a Path) -> &'a Path {
	if path.is_absolute() {
		path.strip_prefix(root).unwrap_or(path)
	} else {
		path
	}
}

fn release_path_is_ignored_by_filter(
	root: &Path,
	relative: &Path,
	path_filter: &DiscoveryPathFilter,
) -> bool {
	!path_filter.allows(&root.join(relative))
}

async fn git_tracked_paths_batch(
	root: &Path,
	paths: &[&str],
) -> MonochangeResult<BTreeSet<String>> {
	let mut args = Vec::with_capacity(paths.len() + 3);
	args.push("ls-files");
	args.push("-z");
	args.push("--");
	args.extend_from_slice(paths);
	let output = git_command_output(root, &args).await.map_err(|error| {
		MonochangeError::Config(format!("failed to inspect tracked git paths: {error}"))
	})?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to inspect tracked git paths: {}",
			git_error_detail(&output)
		)));
	}

	Ok(output
		.stdout
		.split(|byte| *byte == 0)
		.filter(|entry| !entry.is_empty())
		.map(|entry| String::from_utf8_lossy(entry).replace('\\', "/"))
		.collect())
}

async fn git_ignored_paths_batch(
	root: &Path,
	paths: &[&str],
) -> MonochangeResult<BTreeSet<String>> {
	let mut stdin_payload = Vec::new();
	for path in paths {
		stdin_payload.extend_from_slice(path.as_bytes());
		stdin_payload.push(0);
	}

	let root_path = root.to_path_buf();
	let output = tokio::task::spawn_blocking(move || {
		use std::io::Write as _;
		use std::process::Command as ProcessCommand;
		use std::process::Stdio;

		let mut child = ProcessCommand::new("git")
			.current_dir(&root_path)
			.args(["check-ignore", "-z", "--stdin"])
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.stderr(Stdio::piped())
			.spawn()?;
		if let Some(mut stdin) = child.stdin.take() {
			stdin.write_all(&stdin_payload)?;
		}
		child.wait_with_output()
	})
	.await
	.map_err(|error| {
		MonochangeError::Config(format!("failed to join git check-ignore task: {error}"))
	})?
	.map_err(|error| {
		MonochangeError::Config(format!("failed to inspect ignored git paths: {error}"))
	})?;

	match output.status.code() {
		Some(0 | 1) => {
			Ok(output
				.stdout
				.split(|byte| *byte == 0)
				.filter(|entry| !entry.is_empty())
				.map(|entry| String::from_utf8_lossy(entry).replace('\\', "/"))
				.collect())
		}
		_ => {
			Err(MonochangeError::Config(format!(
				"failed to inspect ignored git paths: {}",
				git_error_detail(&output)
			)))
		}
	}
}

async fn git_commit_paths(
	root: &Path,
	message: &CommitMessage,
	no_verify: bool,
) -> MonochangeResult<()> {
	run_git_commit_message(
		root,
		message,
		"commit release pull request changes",
		no_verify,
	)
	.await
}

async fn git_push_branch(root: &Path, branch: &str, no_verify: bool) -> MonochangeResult<()> {
	run_command(
		git_push_branch_command(root, branch, no_verify),
		"push release pull request branch",
	)
	.await
}

fn release_body(
	github: &SourceConfiguration,
	manifest: &ReleaseManifest,
	target: &ReleaseManifestTarget,
) -> Option<String> {
	match github.releases.source {
		ProviderReleaseNotesSource::GitHubGenerated => None,
		ProviderReleaseNotesSource::Monochange => {
			Some(monochange_release_body(
				manifest,
				target,
				&github.releases.changelog_output,
			))
		}
	}
}

fn monochange_release_body(
	manifest: &ReleaseManifest,
	target: &ReleaseManifestTarget,
	output: &str,
) -> String {
	let target_changelog = manifest.changelogs.iter().find(|changelog| {
		changelog.owner_id == target.id
			&& changelog.owner_kind == target.kind
			&& changelog.output == output
	});

	match target_changelog {
		Some(changelog) if changelog_has_release_notes(changelog) => {
			provider_body_from_changelog_rendered(&changelog.rendered)
		}

		_ => minimal_release_body(manifest, target),
	}
}

fn provider_body_from_changelog_rendered(rendered: &str) -> String {
	let mut lines = rendered.lines().collect::<Vec<_>>();

	if lines.first().is_some_and(|first| first.starts_with("## ")) {
		lines.remove(0);

		while lines.first().is_some_and(|line| line.trim().is_empty()) {
			lines.remove(0);
		}
	}

	let mut promoted = Vec::with_capacity(lines.len());

	for line in lines {
		if let Some(rest) = line.strip_prefix("#### ") {
			promoted.push(format!("### {rest}"));
		} else if let Some(rest) = line.strip_prefix("### ") {
			promoted.push(format!("## {rest}"));
		} else {
			promoted.push(line.to_string());
		}
	}

	promoted.join("\n")
}

fn changelog_has_release_notes(changelog: &ReleaseManifestChangelog) -> bool {
	changelog.notes.sections.iter().any(|section| {
		section
			.entries
			.iter()
			.any(|entry| !is_empty_release_note(entry))
	})
}

fn is_empty_release_note(entry: &str) -> bool {
	entry.contains("No group-facing notes were recorded for this release")
		|| entry.contains("No package-specific changes were recorded")
		|| entry.contains("No significant changes")
}

#[cfg(unix)]
fn git_blob_mode(metadata: &fs::Metadata) -> &'static str {
	use std::os::unix::fs::PermissionsExt;

	if metadata.permissions().mode() & 0o100 != 0 {
		"100755"
	} else {
		"100644"
	}
}

#[cfg(not(unix))]
fn git_blob_mode(_metadata: &std::fs::Metadata) -> &'static str {
	"100644"
}

use std::fs;

use monochange_core::TrustedPublishingSettings;
use monochange_publish::PublishRequest;
use serde_json::Value as JsonValue;
use serde_yaml_ng::Value as YamlValue;

pub const GITHUB_ACTIONS_ID_TOKEN_REQUEST_TOKEN: &str = "ACTIONS_ID_TOKEN_REQUEST_TOKEN";
pub const GITHUB_ACTIONS_ID_TOKEN_REQUEST_URL: &str = "ACTIONS_ID_TOKEN_REQUEST_URL";

pub use monochange_core::GitHubTrustContext;

pub fn verify_github_trust_context(
	request: &PublishRequest,
	root: &Path,
	env_map: &BTreeMap<String, String>,
	expected: &GitHubTrustContext,
	actual_repository: Option<&str>,
	actual_workflow: Option<&str>,
	actual_environment: Option<&str>,
) -> MonochangeResult<()> {
	let actual_repository = actual_repository.ok_or_else(|| {
		trusted_publishing_identity_error(
			request,
			"GitHub Actions did not expose `GITHUB_REPOSITORY`".to_string(),
		)
	})?;

	if actual_repository != expected.repository {
		return Err(trusted_publishing_identity_error(
			request,
			format!(
				"expected GitHub repository `{}`, but detected `{actual_repository}`",
				expected.repository
			),
		));
	}

	let actual_workflow = actual_workflow.ok_or_else(|| {
		trusted_publishing_identity_error(
			request,
			"GitHub Actions did not expose `GITHUB_WORKFLOW_REF` with a workflow filename"
				.to_string(),
		)
	})?;

	if actual_workflow != expected.workflow {
		return Err(trusted_publishing_identity_error(
			request,
			format!(
				"expected GitHub workflow `{}`, but detected `{actual_workflow}`",
				expected.workflow
			),
		));
	}

	if let Some(expected_environment) = expected.environment.as_deref() {
		let resolved_environment = actual_environment
			.map(ToString::to_string)
			.or_else(|| resolve_github_job_environment(root, actual_workflow, env_map));

		if resolved_environment.as_deref() != Some(expected_environment) {
			return Err(trusted_publishing_identity_error(
				request,
				format!(
					"expected GitHub environment `{expected_environment}`, but detected `{}`",
					resolved_environment.as_deref().unwrap_or("none")
				),
			));
		}
	}

	if !env_map.contains_key(GITHUB_ACTIONS_ID_TOKEN_REQUEST_URL)
		|| !env_map.contains_key(GITHUB_ACTIONS_ID_TOKEN_REQUEST_TOKEN)
	{
		return Err(trusted_publishing_identity_error(
			request,
			format!(
				"GitHub Actions did not expose `{GITHUB_ACTIONS_ID_TOKEN_REQUEST_URL}` and `{GITHUB_ACTIONS_ID_TOKEN_REQUEST_TOKEN}`; grant `id-token: write` to the publish job"
			),
		));
	}

	Ok(())
}

pub fn trusted_publishing_identity_error(
	request: &PublishRequest,
	reason: impl std::fmt::Display,
) -> MonochangeError {
	MonochangeError::Config(format!(
		"`{}` requires trusted publishing from the configured GitHub Actions OIDC identity, but the current context does not match: {reason}. Run `monochange publish packages` from the configured CI workflow or set `publish.trusted_publishing = false` to opt out.",
		request.package_id,
	))
}

/// Resolve the intended GitHub trusted-publishing identity from configuration.
///
/// Strict readiness verification compares registry-side trusted publishers with
/// the configured publish identity, never with the current runner's
/// `GITHUB_REPOSITORY`, `GITHUB_WORKFLOW_REF`, or `GITHUB_JOB`, because a pull
/// request runner is not the publish run.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] when the repository or workflow cannot
/// be determined from configuration, or the repository is not `owner/repo`.
pub fn resolve_configured_github_trust_context(
	source: Option<&SourceConfiguration>,
	trust: &TrustedPublishingSettings,
) -> MonochangeResult<GitHubTrustContext> {
	let repository = trust
		.repository
		.as_deref()
		.map(str::trim)
		.filter(|repository| !repository.is_empty())
		.map(ToString::to_string)
		.or_else(|| source.map(|source| format!("{}/{}", source.owner, source.repo)))
		.ok_or_else(|| {
			MonochangeError::Config(
				"trusted publishing could not determine the intended GitHub repository from configuration; set `publish.trusted_publishing.repository` or `[source]`"
					.to_string(),
			)
		})?;
	let (owner, repo) = repository
		.split_once('/')
		.filter(|(owner, repo)| {
			!owner.is_empty() && !owner.contains('/') && !repo.is_empty() && !repo.contains('/')
		})
		.ok_or_else(|| {
			MonochangeError::Config(format!(
				"trusted publishing repository `{repository}` is not in `owner/repo` form; set `publish.trusted_publishing.repository`"
			))
		})?;
	let workflow = trust
		.workflow
		.as_deref()
		.map(str::trim)
		.filter(|workflow| !workflow.is_empty())
		.ok_or_else(|| {
			MonochangeError::Config(
				"trusted publishing could not determine the intended GitHub workflow from configuration; set `publish.trusted_publishing.workflow` (strict verification does not use the current runner's GITHUB_WORKFLOW_REF)"
					.to_string(),
			)
		})?;
	let environment = trust
		.environment
		.as_deref()
		.map(str::trim)
		.filter(|environment| !environment.is_empty())
		.map(ToString::to_string);

	Ok(GitHubTrustContext {
		repository: format!("{owner}/{repo}"),
		workflow: workflow.to_string(),
		environment,
	})
}

pub fn resolve_github_trust_context(
	root: &Path,
	source: Option<&SourceConfiguration>,
	trust: &TrustedPublishingSettings,
	env_map: &BTreeMap<String, String>,
) -> MonochangeResult<GitHubTrustContext> {
	let repository = trust
		.repository
		.clone()
		.or_else(|| source.map(|source| format!("{}/{}", source.owner, source.repo)))
		.or_else(|| env_map.get("GITHUB_REPOSITORY").cloned())
		.ok_or_else(|| {
			MonochangeError::Config(
				"trusted publishing could not determine the GitHub repository; set `publish.trusted_publishing.repository`".to_string(),
			)
		})?;

	let workflow = trust
		.workflow
		.clone()
		.or_else(|| {
			env_map
				.get("GITHUB_WORKFLOW_REF")
				.and_then(|value| parse_github_workflow_ref(value))
		})
		.ok_or_else(|| {
			MonochangeError::Config(
				"trusted publishing could not determine the GitHub workflow; set `publish.trusted_publishing.workflow`".to_string(),
			)
		})?;

	let environment = trust
		.environment
		.clone()
		.or_else(|| resolve_github_job_environment(root, &workflow, env_map));

	Ok(GitHubTrustContext {
		repository,
		workflow,
		environment,
	})
}

pub fn parse_github_workflow_ref(value: &str) -> Option<String> {
	let (_, path_and_ref) = value.split_once('/')?;
	let (_, path_and_ref) = path_and_ref.split_once('/')?;
	let (_, path_and_ref) = path_and_ref.split_once('/')?;
	let (workflow_path, _) = path_and_ref.split_once('@')?;
	Path::new(workflow_path)
		.file_name()
		.and_then(|name| name.to_str())
		.map(ToString::to_string)
}

pub fn resolve_github_job_environment(
	root: &Path,
	workflow: &str,
	env_map: &BTreeMap<String, String>,
) -> Option<String> {
	let job_id = env_map.get("GITHUB_JOB")?;
	let workflow_path = root.join(".github/workflows").join(workflow);
	let contents = fs::read_to_string(workflow_path).ok()?;
	let parsed = serde_yaml_ng::from_str::<YamlValue>(&contents).ok()?;
	let jobs = parsed.get("jobs")?;
	let job = jobs.get(job_id.as_str())?;

	match job.get("environment") {
		Some(YamlValue::String(environment)) => Some(environment.clone()),
		Some(YamlValue::Mapping(mapping)) => {
			mapping
				.get(YamlValue::String("name".to_string()))
				.and_then(YamlValue::as_str)
				.map(ToString::to_string)
		}
		_ => None,
	}
}

pub fn trust_list_contains_context(output: &str, context: &GitHubTrustContext) -> bool {
	if let Ok(json) = serde_json::from_str::<JsonValue>(output) {
		let mut required = vec![context.repository.as_str(), context.workflow.as_str()];

		if let Some(environment) = &context.environment {
			required.push(environment.as_str());
		}

		return required
			.into_iter()
			.all(|needle| json_value_contains(&json, needle));
	}

	output.contains(&context.repository)
		&& output.contains(&context.workflow)
		&& context
			.environment
			.as_deref()
			.is_none_or(|environment| output.contains(environment))
}

pub fn json_value_contains(value: &JsonValue, needle: &str) -> bool {
	match value {
		JsonValue::String(text) => text.contains(needle),
		JsonValue::Array(items) => items.iter().any(|item| json_value_contains(item, needle)),
		JsonValue::Object(map) => map.values().any(|value| json_value_contains(value, needle)),
		_ => false,
	}
}

pub fn format_manual_trust_context(context: &GitHubTrustContext) -> String {
	let mut parts = vec![
		format!("repository `{}`", context.repository),
		format!("workflow `{}`", context.workflow),
	];

	if let Some(environment) = &context.environment {
		parts.push(format!("environment `{environment}`"));
	}

	parts.join(", ")
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
