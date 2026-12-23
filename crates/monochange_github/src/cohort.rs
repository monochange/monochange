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
				baseRefName baseRef { \
					target { oid } \
					branchProtectionRule { requiresStrictStatusChecks } \
					refUpdateRule { pattern } \
					rules(first: 100) { \
						pageInfo { hasNextPage } \
						nodes { type parameters { \
							... on RequiredStatusChecksParameters { strictRequiredStatusChecksPolicy } \
						} } \
					} \
				} \
				mergeable mergeStateStatus \
				autoMergeRequest { mergeMethod } \
				labels(first: 100) { nodes { name } } \
				commits(first: 2) { nodes { commit { oid message } } } \
			} \
		} \
	} \
}";

/// Start of the line that the hosted monochange app adds after a body.
const HOSTED_APP_FOOTER_PREFIX: &str = "\n\n<!-- monochange-release-pr:v1:";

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
/// - GitHub reports it as mergeable and its merge state as `CLEAN`, `UNSTABLE`,
///   or `BLOCKED`, for example by a required check that is still running. Pull
///   requests that are behind, conflicting, or not evaluated yet do not qualify.
/// - No branch protection rule or ruleset requires the pull request to be up to
///   date with its base branch, and the token can see enough to tell.
///
/// Returns `None` when any of this is false or missing from the response. The
/// pull request must then be updated as usual.
///
/// The files in the head commit are not compared. A commit that was amended by
/// hand but kept its message is not detected.
///
/// The hosted monochange app adds a line to the body, so use
/// [`find_current_hosted_cohort_pull_request`] for the requests it publishes.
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
	find_pull_request(source, request, cohort, base_sha, is_same_body).await
}

/// Like [`find_current_cohort_pull_request`], for a `request` that the hosted
/// monochange app publishes.
///
/// The app ends each body with one line that has its signature. The open pull
/// request's body may be the request's, or the request's followed by exactly one
/// such line. Every other condition is the same.
///
/// The signature is not verified, because only the app has the key. A match
/// therefore does not prove that the app opened the pull request. The app checks
/// that itself before it updates one.
///
/// # Errors
///
/// Returns the same errors as [`find_current_cohort_pull_request`].
#[must_use = "the pull request must be updated unless a number is returned"]
pub async fn find_current_hosted_cohort_pull_request(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	cohort: &CohortSelector,
	base_sha: Option<&str>,
) -> MonochangeResult<Option<u64>> {
	find_pull_request(source, request, cohort, base_sha, is_same_hosted_body).await
}

/// Look up the pull request of `request`, comparing the open and the requested
/// body with `is_expected_body`.
async fn find_pull_request(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	cohort: &CohortSelector,
	base_sha: Option<&str>,
	is_expected_body: fn(&str, &str) -> bool,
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

	Ok(current_pull_request(
		&data,
		request,
		base_sha,
		is_expected_body,
	))
}

fn is_same_body(open: &str, requested: &str) -> bool {
	open == requested
}

/// Compare bodies, ignoring one line that the hosted app added to `open`.
fn is_same_hosted_body(open: &str, requested: &str) -> bool {
	open.strip_prefix(requested)
		.is_some_and(|rest| rest.is_empty() || is_hosted_app_footer(rest))
}

/// Check that `text` is exactly what the hosted app adds after a body. This only
/// checks the format, not the signature.
fn is_hosted_app_footer(text: &str) -> bool {
	text.strip_prefix(HOSTED_APP_FOOTER_PREFIX)
		.and_then(|text| text.strip_suffix(" -->"))
		.is_some_and(|signature| {
			signature.len() == 64
				&& signature
					.bytes()
					.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
		})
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
	is_expected_body: fn(&str, &str) -> bool,
) -> Option<u64> {
	let [pull] = nodes(data, "/repository/pullRequests/nodes")? else {
		return None;
	};
	let [commit] = nodes(pull, "/commits/nodes")? else {
		return None;
	};
	let labels = nodes(pull, "/labels/nodes")?;
	let base = pull.get("baseRef")?;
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

	// The request's body has the cohort's fingerprint, so an expected body has
	// the same one.
	let has_expected_details = text("/title")? == request.title
		&& is_expected_body(text("/body")?, &request.body)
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

	// `mergeable` only rules out conflicts. `BLOCKED` can also hide that the pull
	// request is behind, so the rules of the base branch have to rule that out.
	let is_mergeable = text("/mergeable")? == "MERGEABLE"
		&& matches!(text("/mergeStateStatus")?, "CLEAN" | "UNSTABLE" | "BLOCKED")
		&& allows_outdated_heads(base)?;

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

/// Check that no rule of the `base` branch requires pull requests to be up to
/// date with it.
///
/// Returns `None` when part of the answer is missing, and `false` when a rule
/// cannot be read.
fn allows_outdated_heads(base: &Value) -> Option<bool> {
	let protection = base.get("branchProtectionRule")?;
	let enforced = base.get("refUpdateRule")?;

	// GitHub documents `refUpdateRule` as the part of branch protection that
	// non-admins can see. If only that is present, there is a rule whose details
	// this token cannot read.
	let protection_allows = if protection.is_null() {
		enforced.is_null()
	} else {
		protection.get("requiresStrictStatusChecks")? == false
	};

	let has_every_rule = base.pointer("/rules/pageInfo/hasNextPage")? == false;
	let rulesets_allow = nodes(base, "/rules/nodes")?.iter().all(|rule| {
		match rule.get("type").and_then(Value::as_str) {
			Some("REQUIRED_STATUS_CHECKS") => {
				rule.pointer("/parameters/strictRequiredStatusChecksPolicy")
					.is_some_and(|strict| strict == false)
			}
			Some("UNKNOWN") | None => false,
			Some(_) => true,
		}
	});

	Some(protection_allows && has_every_rule && rulesets_allow)
}

fn nodes<'a>(value: &'a Value, path: &str) -> Option<&'a [Value]> {
	value.pointer(path)?.as_array().map(Vec::as_slice)
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
