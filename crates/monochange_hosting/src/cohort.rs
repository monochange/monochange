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

/// Version prefix of the digests in a [`CohortFingerprint`].
///
/// Change it whenever the digested inputs or their encoding change, so digests
/// of different versions never compare equal.
const FINGERPRINT_VERSION: &str = "v1:";

const PREPARED_RELEASE_HEADING: &str = "## Prepared release\n\n";

/// Machine-readable marker identifying which cohort manages a pull request.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CohortMetadata {
	/// Cohort identifier (`"default"` or a named cohort id).
	pub cohort: String,
}

/// Digests of the inputs one cohort's release request was built from.
///
/// Two equal fingerprints mean that preparing the release again would read the
/// same inputs. Each digest is `v1:` followed by a lowercase SHA-256, so it
/// never exposes file contents or paths. Deserializing rejects anything else,
/// including digests of another version.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "UncheckedFingerprint")]
pub struct CohortFingerprint {
	changesets: String,
	writes: String,
}

#[derive(Deserialize)]
struct UncheckedFingerprint {
	changesets: String,
	writes: String,
}

impl TryFrom<UncheckedFingerprint> for CohortFingerprint {
	type Error = &'static str;

	fn try_from(fingerprint: UncheckedFingerprint) -> Result<Self, Self::Error> {
		let UncheckedFingerprint { changesets, writes } = fingerprint;

		if !is_fingerprint_digest(&changesets) || !is_fingerprint_digest(&writes) {
			return Err("unsupported release cohort fingerprint");
		}

		Ok(Self { changesets, writes })
	}
}

impl CohortFingerprint {
	/// Build a fingerprint from the SHA-256 of the cohort's changesets and the
	/// SHA-256 of everything else its release reads or overwrites.
	#[must_use]
	pub fn new(changesets: &[u8; 32], writes: &[u8; 32]) -> Self {
		Self {
			changesets: fingerprint_digest(changesets),
			writes: fingerprint_digest(writes),
		}
	}

	/// Replace the digest of [`CohortFingerprint::writes`].
	#[must_use]
	pub fn with_writes(self, writes: &[u8; 32]) -> Self {
		Self {
			writes: fingerprint_digest(writes),
			..self
		}
	}

	/// Digest of the cohort's changesets.
	#[must_use]
	pub fn changesets(&self) -> &str {
		&self.changesets
	}

	/// Digest of everything else the release reads or overwrites.
	#[must_use]
	pub fn writes(&self) -> &str {
		&self.writes
	}
}

fn fingerprint_digest(sha256: &[u8; 32]) -> String {
	let mut digest = FINGERPRINT_VERSION.to_string();

	for byte in sha256 {
		let _ = write!(digest, "{byte:02x}");
	}

	digest
}

fn is_fingerprint_digest(value: &str) -> bool {
	value.strip_prefix(FINGERPRINT_VERSION).is_some_and(|hex| {
		hex.len() == 64
			&& hex
				.bytes()
				.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
	})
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

/// Render the managing cohort's marker with the fingerprint of its release.
///
/// [`parse_cohort_metadata`] reads this marker like the one from
/// [`render_cohort_metadata`].
#[must_use]
pub fn render_cohort_metadata_with_fingerprint(
	cohort: &CohortSelector,
	fingerprint: &CohortFingerprint,
) -> String {
	let id = serde_json::json!(cohort.id());
	let CohortFingerprint { changesets, writes } = fingerprint;

	format!(
		r#"{COHORT_META_START} {{"cohort":{id},"changesets":"{changesets}","writes":"{writes}"}} {COHORT_META_END}"#
	)
}

/// Return the JSON inside the last cohort marker of a pull request body.
///
/// The last marker wins: monochange writes its own at the end, after any
/// release notes that could quote one.
fn last_marker_json(body: &str) -> Option<&str> {
	let (_, rest) = body.rsplit_once(COHORT_META_START)?;
	let (json, _) = rest.split_once(COHORT_META_END)?;

	Some(json.trim())
}

/// Parse the cohort marker from a pull request body.
///
/// The last marker wins: monochange writes its own at the end, after any
/// release notes that could quote one.
#[must_use]
pub fn parse_cohort_metadata(body: &str) -> Option<CohortMetadata> {
	serde_json::from_str(last_marker_json(body)?).ok()
}

/// Parse the fingerprint of `cohort`'s release from a pull request body.
///
/// Only the last marker counts, as in [`parse_cohort_metadata`]. Returns `None`
/// when it belongs to another cohort, has no fingerprint, or has one of another
/// version. The release request must then be treated as out of date.
#[must_use]
pub fn parse_cohort_fingerprint(body: &str, cohort: &CohortSelector) -> Option<CohortFingerprint> {
	let json = last_marker_json(body)?;
	let metadata = serde_json::from_str::<CohortMetadata>(json).ok()?;

	if metadata.cohort != cohort.id() {
		return None;
	}

	serde_json::from_str(json).ok()
}

/// Line naming `cohort` at the top of its release pull request body.
fn cohort_body_header(cohort: &CohortSelector) -> String {
	format!("- cohort: `{cohort}`\n")
}

/// Whether `build` returns a custom body or a standard prepared-release body.
///
/// Custom builders keep the worst-case reservation because their body may need
/// the extra newline of the nonstandard layout. Prepared-release builders know
/// the provider rendered the standard heading, so they reserve only that
/// layout and never add the nonstandard newline, even when truncation removes
/// the heading.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum CohortBodyKind {
	Custom,
	Prepared,
}

/// Characters the cohort header and marker need in the nonstandard layout.
///
/// Bodies without the standard heading separate the header with one more
/// newline, so that layout decides the size. A standard prepared-release
/// heading needs one character fewer.
fn reserved_body_chars(cohort: &CohortSelector) -> usize {
	reserved_body_chars_for(CohortBodyKind::Custom, cohort)
}

fn reserved_body_chars_for(kind: CohortBodyKind, cohort: &CohortSelector) -> usize {
	let header = cohort_body_header(cohort);
	let marker = render_cohort_metadata(cohort);
	let extra_newlines = match kind {
		CohortBodyKind::Custom => 3,
		CohortBodyKind::Prepared => 2,
	};

	// The extra newline before the body, and the blank line before the marker.
	header.chars().count() + extra_newlines + marker.chars().count()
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
	verify_cohort_body_limit_with_reserved(source, cohort, reserved_body_chars(cohort))
}

fn verify_cohort_body_limit_with_reserved(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	reserved: usize,
) -> MonochangeResult<()> {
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
	build_cohort_change_request_with_fingerprint(source, cohort, upstreams, None, build)
}

/// Build a cohort's release pull request like
/// [`build_cohort_change_request_with_upstreams`], and record `fingerprint` in
/// its marker.
///
/// The marker only names the cohort without a fingerprint, or when the body
/// limit cannot hold one next to the cohort's name and upstream cohorts.
///
/// `build` renders the request for the source it receives and must respect that
/// source's body limit, which is reduced by the space the cohort text needs.
///
/// # Errors
///
/// Returns the same error as [`verify_cohort_body_limit`], before calling
/// `build`.
pub fn build_cohort_change_request_with_fingerprint(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	upstreams: &PendingUpstreamCohorts,
	fingerprint: Option<&CohortFingerprint>,
	build: impl FnOnce(&SourceConfiguration) -> SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequest> {
	build_cohort_change_request_for_kind(
		CohortBodyKind::Custom,
		source,
		cohort,
		upstreams,
		fingerprint,
		build,
	)
}

/// Build a cohort's release pull request from a standard prepared release body.
///
/// `build` must return a body rendered by the standard provider release
/// renderer, such as [`crate::release_pull_request_body_for_source`], which
/// starts with the `## Prepared release` heading before any limit truncates it.
/// The body limit then reserves only the standard header layout, so an
/// exact-fit prepared request stays untruncated and a body whose heading is
/// lost still uses the same overhead. Custom body builders should keep using
/// [`build_cohort_change_request_with_fingerprint`], which reserves room for
/// the nonstandard layout instead.
///
/// The marker only names the cohort without a fingerprint, or when the body
/// limit cannot hold one next to the cohort's name and upstream cohorts.
///
/// `source` must be the cohort's effective source, and `build` must respect the
/// body limit on the source it receives, which is reduced by the space the
/// cohort text needs.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] before calling `build` when the body
/// limit cannot hold the cohort's release request header and marker.
pub fn build_prepared_cohort_change_request_with_fingerprint(
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	upstreams: &PendingUpstreamCohorts,
	fingerprint: Option<&CohortFingerprint>,
	build: impl FnOnce(&SourceConfiguration) -> SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequest> {
	build_cohort_change_request_for_kind(
		CohortBodyKind::Prepared,
		source,
		cohort,
		upstreams,
		fingerprint,
		build,
	)
}

fn build_cohort_change_request_for_kind(
	kind: CohortBodyKind,
	source: &SourceConfiguration,
	cohort: &CohortSelector,
	upstreams: &PendingUpstreamCohorts,
	fingerprint: Option<&CohortFingerprint>,
	build: impl FnOnce(&SourceConfiguration) -> SourceChangeRequest,
) -> MonochangeResult<SourceChangeRequest> {
	let base_reserved = reserved_body_chars_for(kind, cohort);
	verify_cohort_body_limit_with_reserved(source, cohort, base_reserved)?;

	let limit = body_limit(source);
	let limit_chars = limit.unwrap_or(usize::MAX);
	let mut reserved = base_reserved;
	let pending = render_pending_upstreams(upstreams, limit_chars - reserved);
	reserved += pending.chars().count();
	let mut marker = render_cohort_metadata(cohort);

	if let Some(fingerprint) = fingerprint {
		let detailed = render_cohort_metadata_with_fingerprint(cohort, fingerprint);
		let with_fingerprint = reserved - marker.chars().count() + detailed.chars().count();

		if with_fingerprint <= limit_chars {
			reserved = with_fingerprint;
			marker = detailed;
		}
	}

	let header = format!("{}{pending}", cohort_body_header(cohort));
	let mut bounded = source.clone();
	bounded.pull_requests.max_body_chars = limit.map(|limit| limit.saturating_sub(reserved));

	let mut request = build(&bounded);
	let returned_standard = request
		.body
		.strip_prefix(PREPARED_RELEASE_HEADING)
		.is_some();
	let actual_reserved = match (kind, returned_standard) {
		(CohortBodyKind::Custom, true) => reserved - 1,
		_ => reserved,
	};

	request.body = match request.body.strip_prefix(PREPARED_RELEASE_HEADING) {
		Some(rest) => format!("{PREPARED_RELEASE_HEADING}{header}{rest}\n\n{marker}"),
		None if kind == CohortBodyKind::Prepared => format!("{header}{}\n\n{marker}", request.body),
		None => format!("{header}\n{}\n\n{marker}", request.body),
	};

	if let Some(truncation) = request.body_truncation.as_mut() {
		truncation.max_chars += reserved;
		truncation.original_chars += actual_reserved;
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
