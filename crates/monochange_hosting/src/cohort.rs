//! Release cohort behavior shared by every hosted source provider.
//!
//! Each cohort owns one rolling release pull request. The helpers here name its
//! head branch, mark its body, list the unreleased upstream cohorts it depends
//! on, decide whether an open pull request may be closed
//! for an empty cohort, and choose which provider release carries the `Latest`
//! badge, so provider adapters only translate the result into API calls.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::SourceReleaseRequest;
use monochange_core::cohort::CohortSelector;
use reqwest::Client;
use reqwest::header::HeaderMap;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::get_json;
use crate::release_pull_request_branch;

/// Opening delimiter of the machine-readable cohort marker in a release pull
/// request body.
pub const COHORT_META_START: &str = "<!-- monochange:cohort-meta";

/// Closing delimiter of the machine-readable cohort marker.
pub const COHORT_META_END: &str = "-->";

const PREPARED_RELEASE_HEADING: &str = "## Prepared release\n\n";

/// Machine-readable marker identifying which cohort manages a pull request.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CohortMetadata {
	/// Cohort identifier (`"default"` or a named cohort id).
	pub cohort: String,
}

/// Build the rolling head branch of one cohort's release pull request.
///
/// Named cohorts always use `{branch_prefix}/{cohort}`, whatever command opened
/// the request. The default cohort keeps the command-derived branch from
/// [`release_pull_request_branch`].
#[must_use]
pub fn cohort_release_branch(
	branch_prefix: &str,
	command: &str,
	cohort: &CohortSelector,
) -> String {
	match cohort.as_named() {
		Some(id) => format!("{}/{id}", branch_prefix.trim_end_matches('/')),
		None => release_pull_request_branch(branch_prefix, command),
	}
}

/// Render the hidden marker that identifies the managing cohort.
#[must_use]
pub fn render_cohort_metadata(cohort: &CohortSelector) -> String {
	let encoded = serde_json::json!({ "cohort": cohort.id() });

	format!("{COHORT_META_START} {encoded} {COHORT_META_END}")
}

/// Parse the cohort marker from a pull request body.
///
/// The last marker wins: monochange writes its own at the end, after any
/// release notes that could quote one.
#[must_use]
pub fn parse_cohort_metadata(body: &str) -> Option<CohortMetadata> {
	let (_, rest) = body.rsplit_once(COHORT_META_START)?;
	let (json, _) = rest.split_once(COHORT_META_END)?;

	serde_json::from_str(json.trim()).ok()
}

/// Line naming `cohort` at the top of its release pull request body.
fn cohort_body_header(cohort: &CohortSelector) -> String {
	format!("- cohort: `{cohort}`\n")
}

/// Trailing block that identifies `cohort` as the body's manager.
fn cohort_body_marker(cohort: &CohortSelector) -> String {
	format!("\n\n{}", render_cohort_metadata(cohort))
}

/// Characters the cohort header and marker need in any body layout.
///
/// Bodies without the standard heading separate the header with one more
/// newline, so that layout decides the size.
fn reserved_body_chars(cohort: &CohortSelector) -> usize {
	let header = cohort_body_header(cohort);
	let marker = cohort_body_marker(cohort);

	header.chars().count() + 1 + marker.chars().count()
}

/// Check that the body limit leaves room for `cohort`'s header and marker.
///
/// Without an intact marker monochange could no longer recognize the pull
/// request as its own, so call this before writing anything.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] naming the smallest usable limit.
pub fn verify_cohort_body_limit(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
) -> MonochangeResult<()> {
	let reserved = reserved_body_chars(cohort);

	match body_limit(source) {
		Some(limit) if limit < reserved => {
			let scope = cohort.as_named().map_or_else(
				|| "`[source.pull_requests]`".to_string(),
				|id| format!("`[cohort.{id}.pull_requests]` or `[source.pull_requests]`"),
			);

			Err(MonochangeError::Config(format!(
				"`max_body_chars = {limit}` cannot hold the release request header and marker of cohort `{cohort}`, which need {reserved} characters; raise `max_body_chars` under {scope}"
			)))
		}

		_ => Ok(()),
	}
}

/// Other cohorts whose unreleased changes affect a release, with the packages
/// and groups that have them.
pub type PendingUpstreamCohorts = BTreeMap<String, BTreeSet<String>>;

/// Render the unreleased upstream cohorts in at most `available` characters.
///
/// Names are dropped before the warning itself: first the owners, then the
/// cohorts. Only a limit too small for any wording leaves it out.
fn render_pending_upstreams(upstreams: &PendingUpstreamCohorts, available: usize) -> String {
	const HEADING: &str = "- unreleased changes in upstream cohorts";
	const ADVICE: &str = "release them first if this release needs their changes";

	if upstreams.is_empty() {
		return String::new();
	}

	let mut detailed = format!("{HEADING} ({ADVICE}):\n");
	let mut cohorts = Vec::with_capacity(upstreams.len());

	for (cohort, owners) in upstreams {
		let owners = owners
			.iter()
			.map(|owner| format!("`{owner}`"))
			.collect::<Vec<_>>();
		let _ = writeln!(detailed, "  - `{cohort}`: {}", owners.join(", "));
		cohorts.push(format!("`{cohort}`"));
	}

	[
		detailed,
		format!("{HEADING}: {}\n", cohorts.join(", ")),
		format!("{HEADING}: {}\n", cohorts.len()),
	]
	.into_iter()
	.find(|text| text.chars().count() <= available)
	.unwrap_or_default()
}

/// Build a release pull request whose body names `cohort` and carries its
/// marker, without exceeding the provider's body limit.
///
/// `build` renders the request for the source it receives and must respect that
/// source's body limit, which is reduced by the space the cohort text needs.
/// Use [`build_cohort_change_request_with_upstreams`] to also list the upstream
/// cohorts that still have unreleased changes.
///
/// # Errors
///
/// Returns the same error as [`verify_cohort_body_limit`], before calling
/// `build`.
pub fn build_cohort_change_request(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	build: impl FnOnce(&SourceConfiguration) -> SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequest> {
	build_cohort_change_request_with_upstreams(
		source,
		cohort,
		&PendingUpstreamCohorts::new(),
		build,
	)
}

/// Build a cohort's release pull request like [`build_cohort_change_request`],
/// and list `upstreams` below the cohort's name.
///
/// The list is shortened when the body limit cannot hold it, so it never
/// displaces the marker. An empty map adds nothing.
///
/// `build` renders the request for the source it receives and must respect that
/// source's body limit, which is reduced by the space the cohort text needs.
///
/// # Errors
///
/// Returns the same error as [`verify_cohort_body_limit`], before calling
/// `build`.
pub fn build_cohort_change_request_with_upstreams(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	upstreams: &PendingUpstreamCohorts,
	build: impl FnOnce(&SourceConfiguration) -> SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequest> {
	verify_cohort_body_limit(source, cohort)?;

	let mut reserved = reserved_body_chars(cohort);
	let available = body_limit(source).map_or(usize::MAX, |limit| limit - reserved);
	let pending = render_pending_upstreams(upstreams, available);
	reserved += pending.chars().count();
	let mut bounded = source.clone();
	bounded.pull_requests.max_body_chars =
		body_limit(source).map(|limit| limit.saturating_sub(reserved));

	let mut request = build(&bounded);
	let header = format!("{}{pending}", cohort_body_header(cohort));
	let marker = cohort_body_marker(cohort);

	request.body = match request.body.strip_prefix(PREPARED_RELEASE_HEADING) {
		Some(rest) => format!("{PREPARED_RELEASE_HEADING}{header}{rest}{marker}"),
		None => format!("{header}\n{}{marker}", request.body),
	};

	if let Some(truncation) = request.body_truncation.as_mut() {
		truncation.max_chars += reserved;
		truncation.original_chars += reserved;
	}

	Ok(request)
}

/// GitHub rejects longer bodies whatever the configuration says; other
/// providers may be self-hosted with a raised limit.
fn body_limit(source: &SourceConfiguration) -> Option<usize> {
	let configured = source
		.pull_requests
		.effective_max_body_chars(source.provider);

	match source.provider {
		SourceProvider::GitHub => configured.min(source.provider.default_max_body_chars()),
		_ => configured,
	}
}

/// Identifies the one release pull request an empty cohort may close.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CohortCloseRequest {
	/// Repository owner that must own both branches.
	pub owner: String,
	/// Repository name that must hold both branches.
	pub repo: String,
	/// Base branch the pull request must target.
	pub base_branch: String,
	/// Exact head branch the pull request must use.
	pub head_branch: String,
	/// Cohort the pull request body must be marked with.
	pub cohort: CohortSelector,
}

impl CohortCloseRequest {
	/// Describe `cohort`'s release pull request on `head_branch`.
	#[must_use]
	pub fn new(source: &SourceConfiguration, head_branch: &str, cohort: &CohortSelector) -> Self {
		Self {
			owner: source.owner.clone(),
			repo: source.repo.clone(),
			base_branch: source.pull_requests.base.clone(),
			head_branch: head_branch.to_string(),
			cohort: cohort.clone(),
		}
	}

	/// Return `true` when `full_name` names this repository.
	///
	/// Hosts treat owner and repository names case-insensitively.
	#[must_use]
	pub fn is_repository(&self, full_name: &str) -> bool {
		full_name.eq_ignore_ascii_case(&format!("{}/{}", self.owner, self.repo))
	}

	/// Return `true` when a pull request uses exactly the expected branches.
	#[must_use]
	pub fn matches_branches(&self, head_branch: &str, base_branch: &str) -> bool {
		head_branch == self.head_branch && base_branch == self.base_branch
	}

	/// Return `true` when `body` is marked as managed by this cohort.
	#[must_use]
	pub fn manages(&self, body: &str) -> bool {
		parse_cohort_metadata(body).is_some_and(|metadata| metadata.cohort == self.cohort.id())
	}
}

/// What happened to an empty cohort's release pull request.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CohortCloseOperation {
	/// The cohort's managed pull request was closed.
	Closed,
	/// The cohort has no open release pull request.
	NotFound,
	/// A pull request uses the cohort's branch but lacks its marker, so it was
	/// left open.
	Unmanaged,
}

/// Outcome of closing an empty cohort's release pull request.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct CohortCloseOutcome {
	/// What monochange did.
	pub operation: CohortCloseOperation,
	/// Pull request number, when a pull request uses the cohort's branch.
	pub number: Option<u64>,
	/// Pull request URL, when the provider reports one.
	pub url: Option<String>,
}

impl CohortCloseOutcome {
	/// The cohort has no open release pull request.
	#[must_use]
	pub const fn not_found() -> Self {
		Self {
			operation: CohortCloseOperation::NotFound,
			number: None,
			url: None,
		}
	}

	/// Pull request `number` uses the cohort's branch but was left open.
	#[must_use]
	pub const fn unmanaged(number: u64, url: Option<String>) -> Self {
		Self {
			operation: CohortCloseOperation::Unmanaged,
			number: Some(number),
			url,
		}
	}

	/// Pull request `number` was closed.
	#[must_use]
	pub const fn closed(number: u64, url: Option<String>) -> Self {
		Self {
			operation: CohortCloseOperation::Closed,
			number: Some(number),
			url,
		}
	}
}

/// Decides which provider releases of one cohort become the repository's
/// `Latest` release.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LatestReleasePolicy {
	/// Whether the released cohort owns the `Latest` badge.
	pub cohort_is_latest: bool,
	/// The cohort's `version_format = "primary"` owner, when it has one. Only
	/// that owner's release takes the badge, so releasing several packages
	/// together does not leave it on whichever was published last.
	pub primary_owner: Option<String>,
}

impl LatestReleasePolicy {
	/// Return whether `request` becomes the `Latest` release.
	///
	/// Drafts and prereleases never do; GitHub rejects marking them.
	#[must_use]
	pub fn marks_latest(&self, request: &SourceReleaseRequest) -> bool {
		self.cohort_is_latest
			&& !request.draft
			&& !request.prerelease
			&& self
				.primary_owner
				.as_ref()
				.is_none_or(|owner| *owner == request.target_id)
	}
}

/// Walk a paginated JSON list until `matches` accepts an item.
///
/// `list_url` must already carry a query string. Pages are read until one is
/// empty, because servers may cap pages below the requested size, or until a
/// page repeats, because some servers ignore `page`.
///
/// # Errors
///
/// Returns an error when a page cannot be fetched or decoded.
pub async fn find_in_json_pages<T: DeserializeOwned>(
	client: &Client,
	headers: &HeaderMap,
	list_url: &str,
	provider: &str,
	matches: impl Fn(&T) -> bool,
) -> MonochangeResult<Option<T>> {
	let mut previous = Vec::new();
	let mut page = 1_u32;

	loop {
		let url = format!("{list_url}&page={page}");
		let items: Vec<serde_json::Value> = get_json(client, headers, &url, provider).await?;

		if items.is_empty() || items == previous {
			return Ok(None);
		}

		for item in &items {
			let decoded = T::deserialize(item).map_err(|error| {
				MonochangeError::Config(format!("{provider} API GET `{url}` failed: {error}"))
			})?;

			if matches(&decoded) {
				return Ok(Some(decoded));
			}
		}

		previous = items;
		page += 1;
	}
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
