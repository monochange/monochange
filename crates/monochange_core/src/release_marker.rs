//! Hidden marker naming the pull requests of one provider release.
//!
//! In a workspace with `[cohort.*]`, a published release covers only the
//! changes of one cohort. The release body then carries this marker, so a
//! reader of the release can tell which pull requests it contains without
//! asking the provider.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;

use crate::cohort::DEFAULT_COHORT_ID;
use crate::cohort::validate_cohort_id;

/// Opening delimiter of the release marker.
pub const RELEASE_META_START: &str = "<!-- monochange:release-meta";

/// Closing delimiter of the release marker.
pub const RELEASE_META_END: &str = "-->";

/// Most pull requests one marker may list.
pub const MAX_RELEASE_PULL_REQUESTS: usize = 5_000;

/// Longest marker JSON, in bytes, that is written or read.
const MAX_JSON_BYTES: usize = 64 * 1024;

/// The cohort and pull requests of one provider release.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseMarker {
	/// Cohort identifier (`"default"` or a named cohort id).
	pub cohort: String,
	/// Pull request numbers in the repository that owns the release.
	pub pull_requests: BTreeSet<u64>,
}

/// A release body has a marker that cannot be trusted.
///
/// The release belongs to a cohort, but its pull requests are unknown. Never
/// treat it like a release without a marker.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Error)]
#[error("invalid release marker: {0}")]
pub struct InvalidReleaseMarker(&'static str);

impl ReleaseMarker {
	/// Render the marker as one line.
	///
	/// A list that exceeds the limits of [`ReleaseMarker::parse`] is left out
	/// entirely. Readers then reject the marker instead of trusting an
	/// incomplete list.
	#[must_use]
	pub fn render(&self) -> String {
		let Self {
			cohort,
			pull_requests,
		} = self;
		let complete = serde_json::json!({ "cohort": cohort, "pull_requests": pull_requests });
		let mut json = complete.to_string();

		if pull_requests.len() > MAX_RELEASE_PULL_REQUESTS || json.len() > MAX_JSON_BYTES {
			json = serde_json::json!({ "cohort": cohort }).to_string();
		}

		format!("{RELEASE_META_START} {json} {RELEASE_META_END}")
	}

	/// Read the marker of a release body, or `None` when it has none.
	///
	/// The body is untrusted: anyone who can edit the release, or whose text
	/// ends up in its notes, can write a marker.
	///
	/// # Errors
	///
	/// Returns [`InvalidReleaseMarker`] when the body has more than one marker
	/// or an incomplete one, or when the marker is too long, lists too many
	/// pull requests, or has an invalid cohort id or pull request number.
	pub fn parse(body: &str) -> Result<Option<Self>, InvalidReleaseMarker> {
		let Some((_, rest)) = body.split_once(RELEASE_META_START) else {
			return Ok(None);
		};

		if rest.contains(RELEASE_META_START) {
			return Err(InvalidReleaseMarker("the body has more than one"));
		}

		let (json, _) = rest
			.split_once(RELEASE_META_END)
			.ok_or(InvalidReleaseMarker("it has no end"))?;

		if json.len() > MAX_JSON_BYTES {
			return Err(InvalidReleaseMarker("it is too long"));
		}

		let marker = serde_json::from_str::<Self>(json).map_err(|_| {
			InvalidReleaseMarker("it needs a cohort and a list of pull request numbers")
		})?;

		if marker.cohort != DEFAULT_COHORT_ID && validate_cohort_id(&marker.cohort).is_err() {
			return Err(InvalidReleaseMarker("its cohort id is not valid"));
		}

		if marker.pull_requests.len() > MAX_RELEASE_PULL_REQUESTS {
			return Err(InvalidReleaseMarker("it lists too many pull requests"));
		}

		if marker.pull_requests.contains(&0) {
			return Err(InvalidReleaseMarker("0 is not a pull request number"));
		}

		Ok(Some(marker))
	}
}

/// Whether `body` holds one release marker and nothing else, as when the
/// provider writes the release notes itself.
#[must_use]
pub fn is_only_release_marker(body: &str) -> bool {
	body.strip_prefix(RELEASE_META_START)
		.and_then(|rest| rest.strip_suffix(RELEASE_META_END))
		.is_some_and(|json| !json.contains(RELEASE_META_END))
}

#[cfg(test)]
#[path = "__tests__/release_marker_tests.rs"]
mod tests;
