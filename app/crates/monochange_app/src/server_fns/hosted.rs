//! Hosted workflow operations for CI: the monochange CLI's RPC.
//!
//! The release commit, release pull request, workflow dispatch, and CI job
//! decision operations a workflow asks monochange.dev to perform through the
//! monochange GitHub App. They are leptoskit RPC actions, served at
//! `/api/<name>` with JSON arguments and results, so generated clients and
//! the CLI share one described contract.
//!
//! Their callers are workflows, not browser sessions, and
//! [`operations`](super::operations) verifies them before a body is read:
//!
//! - The hosted release operations (`hosted_release_commit`,
//!   `hosted_release_request`, `hosted_workflow_dispatch`) accept a GitHub
//!   Actions OIDC token (audience `MONOCHANGE_OIDC_AUDIENCE`) or
//!   `MONOCHANGE_TOKEN`, run as the [`Caller`] it proves, and answer failures
//!   with a `{"status", "message"}` JSON body. The REST routes
//!   (`/api/release-commits`, `/api/release-requests`,
//!   `/api/workflow-dispatches`) stay for older CLIs and run the same cores.
//! - [`hosted_ci_decide`] accepts a GitHub Actions OIDC token with fixed
//!   audience `https://monochange.dev` only (never `MONOCHANGE_TOKEN` and
//!   never `MONOCHANGE_OIDC_AUDIENCE`), checks that the repository has an
//!   active monochange GitHub App installation, and enforces the 60 requests
//!   per hour per-repository rate limit. It runs as a distinct
//!   [`CiDecideCaller`] and answers failures with a
//!   `{"status", "error", "message"}` JSON body.

#[cfg(test)]
#[path = "__tests__/hosted_tests.rs"]
mod tests;

use axum::Json;
use axum::http::StatusCode;
use leptoskit_rpc as rpc;
use leptoskit_rpc::Operation;
use monochange_app_api::ci_decide;
use monochange_app_api::ci_decide::CiDecideCaller;
use monochange_app_api::ci_decide::CiDecideError;
use monochange_app_api::ci_decide::CiDecideRequest;
use monochange_app_api::ci_decide::CiDecideResponse;
use monochange_app_api::release_api;
use monochange_app_api::release_api::ApiError;
use monochange_app_api::release_api::Caller;
use monochange_app_api::workflow_api;
use monochange_core::HostedCommitRequest;
use monochange_core::HostedCommitResponse;
// The operation's own argument struct is `HostedReleaseRequest`.
use monochange_core::HostedReleaseRequest as ReleaseRequestPayload;
use monochange_core::HostedReleaseResponse;
use monochange_core::HostedWorkflowDispatchRequest;
use monochange_core::HostedWorkflowDispatchResponse;

use super::operations;

/// A hosted release operation's failure, with the REST routes' status.
pub(crate) fn release_failure((status, Json(error)): (StatusCode, Json<ApiError>)) -> rpc::Error {
	operations::refused(status, "release_refused", error.message)
}

/// A [`hosted_ci_decide`] failure, with its stable machine-readable code.
pub(crate) fn decide_failure(error: CiDecideError) -> rpc::Error {
	operations::refused(error.status_code(), error.error, error.message)
}

/// The workflow a hosted release operation runs as.
fn release_caller(cx: &rpc::ActionCx) -> rpc::Result<&Caller> {
	cx.get().ok_or_else(|| {
		operations::refused(
			StatusCode::UNAUTHORIZED,
			"unauthenticated",
			"the request was not authenticated as a workflow",
		)
	})
}

/// The workflow [`hosted_ci_decide`] runs as.
fn decide_caller(cx: &rpc::ActionCx) -> rpc::Result<&CiDecideCaller> {
	cx.get().ok_or_else(|| {
		operations::refused(
			StatusCode::UNAUTHORIZED,
			"invalid_token",
			"the request was not authenticated as a CI decide workflow",
		)
	})
}

/// Create a release commit on the release branch through the monochange
/// GitHub App, so GitHub signs it as the bot.
///
/// The workflow sends the release files, or a tree it created itself, and
/// the server checks the paths, the caller's access to the repository, and
/// that the release and base branches have not moved.
///
/// # Arguments
///
/// * `request` - The release commit the workflow prepared.
///
/// # Errors
///
/// `400` for an invalid request, `401` for a missing or rejected token, `403`
/// when the token may not act on the repository, `404` when the repository
/// has no monochange GitHub App installation, `409` when a branch moved,
/// `413` when the body is too large, `422` when the tree changes workflows,
/// `503` when the deployment has no GitHub App, and `502` for GitHub failures.
#[rpc::api(tag = "hosted")]
#[rpc::action(max_body = 8MiB)]
pub async fn hosted_release_commit(
	cx: &rpc::ActionCx,
	request: HostedCommitRequest,
) -> rpc::Result<HostedCommitResponse> {
	let state = operations::state(cx)?;
	let caller = release_caller(cx)?;
	release_api::release_commit(state, caller, request)
		.await
		.map_err(release_failure)
}

/// Open or update the release pull request through the monochange GitHub
/// App, so the pull request's events run the repository's workflows.
///
/// # Arguments
///
/// * `request` - The release pull request the workflow rendered.
///
/// # Errors
///
/// The statuses of `hosted_release_commit`.
#[rpc::api(tag = "hosted")]
#[rpc::action(max_body = 2MiB)]
pub async fn hosted_release_request(
	cx: &rpc::ActionCx,
	request: ReleaseRequestPayload,
) -> rpc::Result<HostedReleaseResponse> {
	let state = operations::state(cx)?;
	let caller = release_caller(cx)?;
	release_api::release_request(state, caller, request)
		.await
		.map_err(release_failure)
}

/// Dispatch a GitHub Actions workflow in a repository of the same monochange
/// GitHub App installation as the calling workflow.
///
/// # Arguments
///
/// * `request` - The workflow, ref, and inputs to dispatch.
///
/// # Errors
///
/// `400` for an invalid request, `401` for a missing or rejected token, `403`
/// when the caller may not dispatch in the target repository, `404` when the
/// repository or workflow is missing, `422` when GitHub rejects the inputs,
/// `503` when the deployment has no GitHub App, and `502` for other GitHub
/// failures.
#[rpc::api(tag = "hosted")]
#[rpc::action(max_body = 64KiB)]
pub async fn hosted_workflow_dispatch(
	cx: &rpc::ActionCx,
	request: HostedWorkflowDispatchRequest,
) -> rpc::Result<HostedWorkflowDispatchResponse> {
	let state = operations::state(cx)?;
	let caller = release_caller(cx)?;
	workflow_api::workflow_dispatch(state, caller, request)
		.await
		.map_err(release_failure)
}

/// Decide which CI jobs should run for a GitHub Actions workflow.
///
/// Uses the repository's configured organization or linked personal AI model
/// key. The workflow sends a GitHub Actions OIDC token with audience
/// `https://monochange.dev` (`MONOCHANGE_TOKEN` and `MONOCHANGE_OIDC_AUDIENCE`
/// are not accepted). The server verifies the token, checks that the
/// monochange GitHub App is installed on the repository, and enforces the
/// 60 requests/hour per-repository limit before reading the body, then calls
/// the configured AI provider server-side so the API key never leaves
/// monochange.dev.
///
/// # Arguments
///
/// * `request` - The protocol version, candidate job ids, and prompt messages.
///
/// # Errors
///
/// `401` (`invalid_token`) for a missing or rejected OIDC token, `403`
/// (`repository_not_installed`) when the repository has no active monochange
/// GitHub App installation, `404` (`no_model_configured`) when no applicable
/// AI model key is configured (an organization key for organization
/// repositories, or a linked personal key for personal repositories), `413`
/// (`request_too_large`) when
/// the body exceeds 256 KiB, `422` (`invalid_request`) when the JSON or fields
/// are invalid, `429` (`rate_limited`) when the per-IP or 60 requests/hour
/// per-repository limit is exceeded, and `502` (`provider_failed`) when lookup,
/// key decryption, or the upstream provider fails (always with fixed
/// server-authored messages and never echoing provider bodies).
#[rpc::api(tag = "hosted")]
#[rpc::action(max_body = 256KiB)]
pub async fn hosted_ci_decide(
	cx: &rpc::ActionCx,
	request: CiDecideRequest,
) -> rpc::Result<CiDecideResponse> {
	let state = operations::state(cx)?;
	let caller = decide_caller(cx)?;
	ci_decide::decide(state, caller, request)
		.await
		.map_err(decide_failure)
}

/// Whether `path` is [`hosted_ci_decide`].
#[must_use]
pub fn is_ci_decide_path(path: &str) -> bool {
	operations::serves(path, HostedCiDecide::NAME)
}

/// Whether `path` is a hosted workflow operation, called by a workflow
/// rather than with a browser session or client token.
#[must_use]
pub fn is_machine_path(path: &str) -> bool {
	[
		HostedReleaseCommit::NAME,
		HostedReleaseRequest::NAME,
		HostedWorkflowDispatch::NAME,
		HostedCiDecide::NAME,
	]
	.iter()
	.any(|name| operations::serves(path, name))
}
