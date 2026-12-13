//! Hosted workflow operations for CI: the monochange CLI's RPC.
//!
//! The release commit, release pull request, workflow dispatch, and CI job
//! decision operations a workflow asks monochange.dev to perform through the
//! monochange GitHub App. They are leptoskit RPC operations, published at
//! `/api/<endpoint>` with JSON arguments and results, so generated clients
//! and the CLI share one described contract.
//!
//! Their callers are workflows, not browser sessions.
//!
//! - The hosted release operations (`hosted_release_commit`,
//!   `hosted_release_request`, `hosted_workflow_dispatch`) accept a GitHub
//!   Actions OIDC token (audience `MONOCHANGE_OIDC_AUDIENCE`) or
//!   `MONOCHANGE_TOKEN`, verify it in [`machine_gate`] before the body is
//!   read, pass a [`Caller`] to the operation, and answer failures with a
//!   [`HostedRpcError`] JSON body. The REST routes (`/api/release-commits`,
//!   `/api/release-requests`, `/api/workflow-dispatches`) stay for older CLIs
//!   and run the same cores.
//! - [`hosted_ci_decide`] accepts a GitHub Actions OIDC token with fixed
//!   audience `https://monochange.dev` only (never `MONOCHANGE_TOKEN` and
//!   never `MONOCHANGE_OIDC_AUDIENCE`), checks that the repository has an
//!   active monochange GitHub App installation, and enforces the 60 requests
//!   per hour per-repository rate limit in [`machine_gate`] before any body
//!   byte is read. It passes a distinct [`CiDecideCaller`] to the operation,
//!   caps the body at 256 KiB, and answers failures with a
//!   [`HostedCiDecideError`] JSON body (`{"status", "error", "message"}`).

#[cfg(test)]
#[path = "__tests__/hosted_tests.rs"]
mod tests;

use std::sync::Arc;

use axum::Extension;
use axum::extract::DefaultBodyLimit;
use axum::extract::Request;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use leptos::prelude::expect_context;
use leptos::server;
use monochange_app_api::AppState;
use monochange_app_api::RELEASE_COMMIT_BODY_LIMIT;
use monochange_app_api::RELEASE_REQUEST_BODY_LIMIT;
use monochange_app_api::ci_decide;
use monochange_app_api::ci_decide::CI_DECIDE_MAX_BODY_BYTES;
use monochange_app_api::ci_decide::CiDecideCaller;
use monochange_app_api::ci_decide::CiDecideError;
use monochange_app_api::ci_decide::CiDecideRequest;
use monochange_app_api::ci_decide::CiDecideResponse;
use monochange_app_api::release_api;
use monochange_app_api::release_api::ApiError;
use monochange_app_api::release_api::Caller;
use monochange_app_api::workflow_api;
use monochange_app_api::workflow_api::WORKFLOW_DISPATCH_BODY_LIMIT;
use monochange_core::HostedCommitRequest;
use monochange_core::HostedCommitResponse;
// The operation's own argument struct is `HostedReleaseRequest`.
use monochange_core::HostedReleaseRequest as ReleaseRequestPayload;
use monochange_core::HostedReleaseResponse;
use monochange_core::HostedWorkflowDispatchRequest;
use monochange_core::HostedWorkflowDispatchResponse;
use monochange_rpc_macros::api;
use serde::Deserialize;
use serde::Serialize;
use server_fn::ServerFn;
use server_fn::codec::Json;
use server_fn::codec::JsonEncoding;
use server_fn::error::FromServerFnError;
use server_fn::error::ServerFnErrorErr;

/// Exact prefix `server_fn` uses when axum's `DefaultBodyLimit` rejects an
/// oversized request body. Matching this prefix rather than a bare substring
/// prevents untrusted serde field names from being misclassified as `413`.
const BODY_LIMIT_ERROR_PREFIX: &str = "request body exceeds the size limit";

/// A hosted operation's failure: the HTTP status it answered with and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedRpcError {
	/// The HTTP status, such as `401` or `409`.
	pub status: u16,
	/// What went wrong, for the person reading the workflow log.
	pub message: String,
}

impl HostedRpcError {
	fn new(status: StatusCode, message: impl Into<String>) -> Self {
		Self {
			status: status.as_u16(),
			message: message.into(),
		}
	}
}

impl std::fmt::Display for HostedRpcError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "HTTP {}: {}", self.status, self.message)
	}
}

impl From<(StatusCode, axum::Json<ApiError>)> for HostedRpcError {
	fn from((status, axum::Json(error)): (StatusCode, axum::Json<ApiError>)) -> Self {
		Self::new(status, error.message)
	}
}

impl FromServerFnError for HostedRpcError {
	type Encoder = JsonEncoding;

	fn from_server_fn_error(value: ServerFnErrorErr) -> Self {
		Self::new(framework_status(&value), value.to_string())
	}

	fn status_code(&self) -> StatusCode {
		StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
	}
}

/// A `hosted_ci_decide` failure: HTTP status, stable machine-readable error
/// code, and fixed server-authored message.
///
/// Framework deserialization, body-limit, and server errors always map into the
/// documented status/code set (`413 request_too_large`, `422 invalid_request`,
/// `502 provider_failed`) and never echo request content, serde diagnostics, or
/// upstream provider bodies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedCiDecideError {
	/// The HTTP status, such as `401`, `422`, `429`, or `502`.
	pub status: u16,
	/// Stable machine-readable code (`invalid_token`,
	/// `repository_not_installed`, `no_model_configured`, `request_too_large`,
	/// `invalid_request`, `rate_limited`, or `provider_failed`).
	pub error: String,
	/// Fixed server-authored explanation.
	pub message: String,
}

impl HostedCiDecideError {
	fn new(status: StatusCode, error: &'static str, message: impl Into<String>) -> Self {
		Self {
			status: status.as_u16(),
			error: error.to_owned(),
			message: message.into(),
		}
	}
}

impl std::fmt::Display for HostedCiDecideError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "HTTP {} {}: {}", self.status, self.error, self.message)
	}
}

impl From<CiDecideError> for HostedCiDecideError {
	fn from(error: CiDecideError) -> Self {
		Self {
			status: error.status,
			error: error.error,
			message: error.message,
		}
	}
}

impl FromServerFnError for HostedCiDecideError {
	type Encoder = JsonEncoding;

	fn from_server_fn_error(value: ServerFnErrorErr) -> Self {
		match value {
			ServerFnErrorErr::Deserialization(message)
				if message.starts_with(BODY_LIMIT_ERROR_PREFIX) =>
			{
				Self::new(
					StatusCode::PAYLOAD_TOO_LARGE,
					"request_too_large",
					format!("request body exceeds the {CI_DECIDE_MAX_BODY_BYTES}-byte limit"),
				)
			}
			ServerFnErrorErr::Args(_)
			| ServerFnErrorErr::MissingArg(_)
			| ServerFnErrorErr::Deserialization(_)
			| ServerFnErrorErr::Request(_) => {
				Self::new(
					StatusCode::UNPROCESSABLE_ENTITY,
					"invalid_request",
					"request body is not valid JSON matching the decide schema",
				)
			}
			_ => {
				Self::new(
					StatusCode::BAD_GATEWAY,
					"provider_failed",
					"provider request failed",
				)
			}
		}
	}

	fn status_code(&self) -> StatusCode {
		StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_GATEWAY)
	}
}

/// The status of a failure the server function framework reports itself:
/// `413` for a body over the limit, `400` for arguments that don't decode,
/// and `500` otherwise.
pub(crate) fn framework_status(error: &ServerFnErrorErr) -> StatusCode {
	match error {
		ServerFnErrorErr::Deserialization(message) if message.contains("size limit") => {
			StatusCode::PAYLOAD_TOO_LARGE
		}
		ServerFnErrorErr::Args(_)
		| ServerFnErrorErr::MissingArg(_)
		| ServerFnErrorErr::Deserialization(_) => StatusCode::BAD_REQUEST,
		_ => StatusCode::INTERNAL_SERVER_ERROR,
	}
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
#[api(crate = "leptoskit_rpc", tag = "hosted")]
#[server(endpoint = "hosted_release_commit", input = Json, output = Json)]
pub async fn hosted_release_commit(
	request: HostedCommitRequest,
) -> Result<HostedCommitResponse, HostedRpcError> {
	let (state, caller) = machine_context().await?;
	release_api::release_commit(&state, &caller, request)
		.await
		.map_err(HostedRpcError::from)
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
#[api(crate = "leptoskit_rpc", tag = "hosted")]
#[server(endpoint = "hosted_release_request", input = Json, output = Json)]
pub async fn hosted_release_request(
	request: ReleaseRequestPayload,
) -> Result<HostedReleaseResponse, HostedRpcError> {
	let (state, caller) = machine_context().await?;
	release_api::release_request(&state, &caller, request)
		.await
		.map_err(HostedRpcError::from)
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
#[api(crate = "leptoskit_rpc", tag = "hosted")]
#[server(endpoint = "hosted_workflow_dispatch", input = Json, output = Json)]
pub async fn hosted_workflow_dispatch(
	request: HostedWorkflowDispatchRequest,
) -> Result<HostedWorkflowDispatchResponse, HostedRpcError> {
	let (state, caller) = machine_context().await?;
	workflow_api::workflow_dispatch(&state, &caller, request)
		.await
		.map_err(HostedRpcError::from)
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
#[api(crate = "leptoskit_rpc", tag = "hosted")]
#[server(endpoint = "hosted_ci_decide", input = Json, output = Json)]
pub async fn hosted_ci_decide(
	request: CiDecideRequest,
) -> Result<CiDecideResponse, HostedCiDecideError> {
	let (state, caller) = ci_decide_context().await?;
	ci_decide::decide(&state, &caller, request)
		.await
		.map_err(HostedCiDecideError::from)
}

/// The app state and the hosted release caller [`machine_gate`] verified.
async fn machine_context() -> Result<(Arc<AppState>, Caller), HostedRpcError> {
	let state = expect_context::<Arc<AppState>>();
	let Extension(caller) = leptos_axum::extract::<Extension<Caller>>()
		.await
		.map_err(|_| {
			HostedRpcError::new(
				StatusCode::UNAUTHORIZED,
				"the request was not authenticated as a workflow",
			)
		})?;

	Ok((state, caller))
}

/// The app state and the CI decide caller [`machine_gate`] verified.
async fn ci_decide_context() -> Result<(Arc<AppState>, CiDecideCaller), HostedCiDecideError> {
	let state = expect_context::<Arc<AppState>>();
	let Extension(caller) = leptos_axum::extract::<Extension<CiDecideCaller>>()
		.await
		.map_err(|_| {
			HostedCiDecideError::new(
				StatusCode::UNAUTHORIZED,
				"invalid_token",
				"the request was not authenticated as a CI decide workflow",
			)
		})?;

	Ok((state, caller))
}

/// The hosted release operations' paths and the largest body each accepts.
fn release_machine_paths() -> [(&'static str, usize); 3] {
	[
		(HostedReleaseCommit::PATH, RELEASE_COMMIT_BODY_LIMIT),
		(HostedReleaseRequest::PATH, RELEASE_REQUEST_BODY_LIMIT),
		(HostedWorkflowDispatch::PATH, WORKFLOW_DISPATCH_BODY_LIMIT),
	]
}

/// The registered HTTP path for [`hosted_ci_decide`].
#[must_use]
pub const fn hosted_ci_decide_path() -> &'static str {
	HostedCiDecide::PATH
}

/// Whether `path` is [`hosted_ci_decide`].
#[must_use]
pub fn is_ci_decide_path(path: &str) -> bool {
	path == HostedCiDecide::PATH
}

/// Whether `path` is a hosted workflow operation, authenticated by
/// [`machine_gate`] rather than by a browser session or client token.
#[must_use]
pub fn is_machine_path(path: &str) -> bool {
	is_ci_decide_path(path)
		|| release_machine_paths()
			.iter()
			.any(|(machine_path, _)| *machine_path == path)
}

/// Authenticate a hosted operation's workflow before its body is read.
///
/// Requests to other paths pass through untouched.
///
/// - For [`hosted_ci_decide`], verifies the GitHub Actions OIDC token against
///   `https://monochange.dev`, confirms the repository is installed, and
///   enforces the 60 requests / hour per-repository quota before reading any
///   body byte, then inserts a [`CiDecideCaller`] and caps the body at 256 KiB.
/// - For hosted release operations, verifies the OIDC token or
///   `MONOCHANGE_TOKEN` before reading any body byte, then inserts a
///   [`Caller`] and sets the operation's body limit.
pub async fn machine_gate(
	State(state): State<Arc<AppState>>,
	mut request: Request,
	next: Next,
) -> Response {
	let path = request.uri().path().to_owned();

	if is_ci_decide_path(&path) {
		let caller = match ci_decide::authenticate(&state, request.headers()).await {
			Ok(caller) => caller,
			Err(rejection) => return rejection_response(&HostedCiDecideError::from(rejection)),
		};
		request.extensions_mut().insert(caller);
		return run_with_body_limit(next, request, CI_DECIDE_MAX_BODY_BYTES).await;
	}

	let Some((_, limit)) = release_machine_paths()
		.into_iter()
		.find(|(machine_path, _)| *machine_path == path)
	else {
		return next.run(request).await;
	};

	let caller = match release_api::authenticate(&state, request.headers()).await {
		Ok(caller) => caller,
		Err(rejection) => return rejection_response(&HostedRpcError::from(rejection)),
	};

	request.extensions_mut().insert(caller);
	run_with_body_limit(next, request, limit).await
}

async fn run_with_body_limit(next: Next, request: Request, limit: usize) -> Response {
	// `DefaultBodyLimit` only stores the limit in the request's extensions,
	// where the server function's body reader finds it.
	let service = tower::ServiceBuilder::new()
		.layer(DefaultBodyLimit::max(limit))
		.service(next);
	tower::ServiceExt::oneshot(service, request)
		.await
		.unwrap_or_else(|never| match never {})
}

pub(crate) fn rejection_response<E: FromServerFnError>(error: &E) -> Response {
	let parts = error.ser();
	let mut response = (
		[(axum::http::header::CONTENT_TYPE, parts.content_type)],
		axum::body::Body::from(parts.body),
	)
		.into_response();
	*response.status_mut() = parts.status_code;
	response
}
