//! Hidden marker in the published GitHub releases of a workspace with cohorts.
//!
//! Each cohort publishes on its own, so one release no longer contains every
//! merged pull request. The marker names the ones it contains, which lets the
//! hosted app mark only their feedback as shipped.

use std::collections::BTreeSet;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_core::HostedReviewRequestKind;
use monochange_core::HostedReviewRequestRef;
use monochange_core::PreparedChangeset;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseManifestTarget;
use monochange_core::SourceConfiguration;
use monochange_core::SourceReleaseRequest;
use monochange_core::cohort::CohortSelector;
use monochange_core::release_marker::ReleaseMarker;

use crate::hosted_sources::supports_release_marker;
use crate::release_artifacts::build_source_release_requests;

/// Longest release body GitHub accepts, in characters.
const MAX_BODY_CHARS: usize = 125_000;

/// Blank line between the release notes and the marker.
const SEPARATOR: &str = "\n\n";

/// Build the provider releases of `cohort`, each with its marker at the end.
///
/// Without `[cohort.*]`, and on providers other than GitHub, the requests are
/// those of [`build_source_release_requests`].
pub(crate) fn build_cohort_release_requests(
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
) -> Vec<SourceReleaseRequest> {
	if !loaded.has_cohorts() || !supports_release_marker(source.provider) {
		return build_source_release_requests(source, manifest);
	}

	let markers = manifest
		.release_targets
		.iter()
		.filter(|target| target.release)
		.map(|target| {
			let marker = ReleaseMarker {
				cohort: cohort.id().to_string(),
				pull_requests: released_pull_requests(source, manifest, target),
			};

			(target, marker.render())
		})
		.collect::<Vec<_>>();

	// Shorten the notes, never the marker: without it, the app would treat the
	// release as one that contains every merged pull request.
	let reserved = markers
		.iter()
		.map(|(_, marker)| SEPARATOR.len() + marker.len())
		.max()
		.unwrap_or_default();
	let limit = source.releases.max_body_chars.unwrap_or(MAX_BODY_CHARS);
	let mut source = source.clone();
	source.releases.max_body_chars = Some(limit.min(MAX_BODY_CHARS).saturating_sub(reserved));
	let mut requests = build_source_release_requests(&source, manifest);

	for request in &mut requests {
		let marker = markers.iter().find(|(target, _)| {
			target.id == request.target_id && target.kind == request.target_kind
		});

		if let Some((_, marker)) = marker {
			let notes = request.body.as_deref().unwrap_or_default().trim_end();
			let separator = if notes.is_empty() { "" } else { SEPARATOR };
			request.body = Some(format!("{notes}{separator}{marker}"));
		}
	}

	requests
}

/// Pull requests whose changesets are part of the release of `target`.
fn released_pull_requests(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
	target: &ReleaseManifestTarget,
) -> BTreeSet<u64> {
	manifest
		.changesets
		.iter()
		.filter(|changeset| is_released_with(manifest, target, changeset))
		.filter_map(|changeset| changeset.context.as_ref())
		.flat_map(|context| [&context.introduced, &context.last_updated])
		.filter_map(|revision| revision.as_ref()?.review_request.as_ref())
		.filter_map(|review_request| pull_request_number(source, review_request))
		.collect()
}

/// Whether the release of `target` contains `changeset`.
///
/// A changeset whose owners were all released without a provider release
/// belongs to every release of the cohort. No other release could name it.
fn is_released_with(
	manifest: &ReleaseManifest,
	target: &ReleaseManifestTarget,
	changeset: &PreparedChangeset,
) -> bool {
	let owns = |owner: &ReleaseManifestTarget| {
		changeset
			.targets
			.iter()
			.any(|target| target.id == owner.id || owner.members.contains(&target.id))
	};
	let mut owners = manifest
		.release_targets
		.iter()
		.filter(|owner| owns(owner))
		.peekable();

	owns(target) || (owners.peek().is_some() && owners.all(|owner| !owner.release))
}

/// Number of a pull request in the released repository.
///
/// GitHub can associate a commit with a pull request of another repository in
/// the same fork network, whose number means something else here.
fn pull_request_number(
	source: &SourceConfiguration,
	review_request: &HostedReviewRequestRef,
) -> Option<u64> {
	if review_request.kind != HostedReviewRequestKind::PullRequest {
		return None;
	}

	let number = review_request.id.strip_prefix('#')?.parse::<u64>().ok()?;
	let path = format!("/{}/{}/pull/{number}", source.owner, source.repo).to_ascii_lowercase();
	let is_released_repository = review_request
		.url
		.as_ref()
		.is_none_or(|url| url.to_ascii_lowercase().ends_with(&path));

	(number > 0 && is_released_repository).then_some(number)
}

#[cfg(test)]
#[path = "__tests__/cohort_release_marker_tests.rs"]
mod tests;
