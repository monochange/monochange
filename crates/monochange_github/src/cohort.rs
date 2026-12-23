//! Read-only lookup of a rolling cohort's release pull request.

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::cohort::CohortSelector;
use monochange_core::git::git_commit_message_text;
use monochange_hosting::cohort::parse_cohort_fingerprint;
use serde_json::Value;
use serde_json::json;

use crate::format_github_api_error;
use crate::github_client_from_env;

/// Asking for two pull requests and two commits is enough to tell exactly one
/// from more than one.
const COHORT_PULL_REQUEST_QUERY: &str = "query($owner: String!, $repo: String!, $head: String!, $base: String!) { \
	repository(owner: $owner, name: $repo) { \
		nameWithOwner \
		pullRequests(first: 2, states: OPEN, headRefName: $head, baseRefName: $base) { \
			nodes { \
				number state isDraft isCrossRepository title body \
				headRefName headRefOid headRepository { nameWithOwner } \
				baseRefName baseRef { target { oid } } \
				mergeable mergeStateStatus \
				autoMergeRequest { mergeMethod } \
				labels(first: 100) { nodes { name } } \
				commits(first: 2) { nodes { commit { oid message } } } \
			} \
		} \
	} \
}";

/// Find the open release pull request that publishing `request` would leave as
/// it is, so a rolling cohort can skip the update.
///
/// `request` must be the release request of `cohort`, rendered from the current
/// base branch, and must carry the cohort's fingerprint. Pass the commit it was
/// rendered from as `base_sha` to also require that GitHub's base branch has
/// not moved since.
///
/// Returns the pull request number only when all of these hold:
///
/// - It is the only open pull request between the two branches, is not a draft,
///   and both branches are in the requested repository.
/// - Its title and body, including the fingerprint, equal the request's. It has
///   the requested labels, and auto-merge is on exactly when requested.
/// - Its head is a single commit with the requested message.
/// - GitHub reports it as mergeable and its merge state as `CLEAN` or
///   `UNSTABLE`. Pull requests that are behind, conflicting, blocked, or not
///   evaluated yet do not qualify.
///
/// Returns `None` when any of this is false or missing from the response. The
/// pull request must then be updated as usual.
///
/// The files in the head commit are not compared. A commit that was amended by
/// hand but kept its message is not detected.
///
/// This sends at most one GraphQL query, apart from retries, and never writes.
///
/// # Errors
///
/// Returns an error when no GitHub token is available or GitHub rejects the
/// query. An error says nothing about the pull request, so treat it like `None`
/// or report it.
#[must_use = "the pull request must be updated unless a number is returned"]
pub async fn find_current_cohort_pull_request(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	cohort: &CohortSelector,
	base_sha: Option<&str>,
) -> MonochangeResult<Option<u64>> {
	if !is_comparable(source, request, cohort) {
		return Ok(None);
	}

	let client = github_client_from_env(source).await?;
	let data = client
		.graphql::<Value>(&json!({
			"query": COHORT_PULL_REQUEST_QUERY,
			"variables": {
				"owner": request.owner,
				"repo": request.repo,
				"head": request.head_branch,
				"base": request.base_branch,
			},
		}))
		.await
		.map_err(|error| {
			MonochangeError::Config(format_github_api_error("POST", "/graphql", &error))
		})?;

	Ok(current_pull_request(&data, request, base_sha))
}

/// Check that `request` is a complete rolling request of `cohort` in the
/// configured GitHub repository.
fn is_comparable(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	cohort: &CohortSelector,
) -> bool {
	let repository = format!("{}/{}", source.owner, source.repo);

	source.provider == SourceProvider::GitHub
		&& request.provider == SourceProvider::GitHub
		&& !source.pull_requests.strategy.is_cut()
		&& request.repository.eq_ignore_ascii_case(&repository)
		&& repository.eq_ignore_ascii_case(&format!("{}/{}", request.owner, request.repo))
		&& request.body_truncation.is_none()
		&& parse_cohort_fingerprint(&request.body, cohort).is_some()
}

/// Return the number of the one pull request in `data` that matches `request`.
fn current_pull_request(
	data: &Value,
	request: &SourceChangeRequest,
	base_sha: Option<&str>,
) -> Option<u64> {
	let [pull] = nodes(data, "/repository/pullRequests/nodes")? else {
		return None;
	};
	let [commit] = nodes(pull, "/commits/nodes")? else {
		return None;
	};
	let labels = nodes(pull, "/labels/nodes")?;
	let text = |path: &str| pull.pointer(path)?.as_str();
	let is_repository = |name: Option<&Value>| {
		name.and_then(Value::as_str)
			.is_some_and(|name| name.eq_ignore_ascii_case(&request.repository))
	};

	let is_expected_pull_request = is_repository(data.pointer("/repository/nameWithOwner"))
		&& is_repository(pull.pointer("/headRepository/nameWithOwner"))
		&& pull.get("isCrossRepository")? == false
		&& pull.get("isDraft")? == false
		&& text("/state")? == "OPEN"
		&& text("/headRefName")? == request.head_branch
		&& text("/baseRefName")? == request.base_branch
		&& base_sha.is_none_or(|sha| text("/baseRef/target/oid") == Some(sha));

	// The request's body has the cohort's fingerprint, so an equal body has the
	// same one.
	let has_expected_details = text("/title")? == request.title
		&& text("/body")? == request.body
		&& request.labels.iter().all(|label| {
			labels
				.iter()
				.any(|existing| existing.get("name").is_some_and(|name| name == label))
		});

	// monochange always enables auto-merge with the squash method.
	let auto_merge = if request.auto_merge {
		json!({ "mergeMethod": "SQUASH" })
	} else {
		Value::Null
	};

	// Git ends commit messages with a newline that the request does not have.
	let message = git_commit_message_text(&request.commit_message);
	let has_expected_commit = commit.pointer("/commit/oid")?.as_str()? == text("/headRefOid")?
		&& commit.pointer("/commit/message")?.as_str()?.trim_end() == message.trim_end();

	// `mergeable` only rules out conflicts. The merge state also covers branch
	// rules, such as requiring an up-to-date branch.
	let is_mergeable = text("/mergeable")? == "MERGEABLE"
		&& matches!(text("/mergeStateStatus")?, "CLEAN" | "UNSTABLE");

	if is_expected_pull_request
		&& has_expected_details
		&& *pull.get("autoMergeRequest")? == auto_merge
		&& has_expected_commit
		&& is_mergeable
	{
		return pull.get("number")?.as_u64();
	}

	None
}

fn nodes<'a>(value: &'a Value, path: &str) -> Option<&'a [Value]> {
	value.pointer(path)?.as_array().map(Vec::as_slice)
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
