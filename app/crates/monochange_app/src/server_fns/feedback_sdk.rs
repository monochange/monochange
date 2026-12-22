//! The embedded feedback SDK and connected workers: their RPC.
//!
//! `@monochange/feedback`, its React Native and Flutter clients, and
//! `@monochange/feedback-worker` call these leptoskit RPC operations. Each
//! takes the numeric `project` as an argument and authenticates with the
//! same credentials as the REST routes under `/api/v1/feedback/{project}`:
//! the integration credential (`mcfi.`) for sessions, a session token
//! (`mcfs.`) for the widget, a pairing code (`mcfp.`) or worker token
//! (`mcfw.`) for workers, sent as `Authorization: Bearer`.
//!
//! Browsers call cross-origin, so the project must also be in the query,
//! `POST /api/feedback_sdk_submit?project=42`: a CORS preflight carries no
//! body, and [`sdk_gate`] answers it, and every request with an `Origin`,
//! only for origins the project's web integrations register. An operation
//! refuses a body whose `project` differs from the query's. Every answer is
//! `Cache-Control: no-store`, and a `429` carries `Retry-After`.
//!
//! Failures answer with their HTTP status and a `{"status", "code",
//! "message"}` JSON body: a stable code such as `unauthorized`, `not_found`,
//! `conflict`, `rate_limited`, `invalid_input`, `origin_denied`, or
//! `unavailable`, and why. The hosted frame's
//! session exchange, `feedback_iframe_session`, is a first-party browser
//! call authenticated by the website's session cookie.

#[cfg(test)]
#[path = "__tests__/feedback_sdk_tests.rs"]
mod tests;

use std::sync::Arc;

use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use leptoskit_rpc as rpc;
use leptoskit_rpc::Operation;
use monochange_app_api::AppState;
use monochange_app_api::embedded_api::ApiFailure;
use monochange_app_api::embedded_api::rpc as embedded;
use monochange_app_api::embedded_api::rpc::Call;
use monochange_app_api::embedded_api::rpc::DraftInput;
use monochange_app_api::embedded_api::rpc::Heartbeat;
use monochange_app_api::embedded_api::rpc::IframeSessionInput;
use monochange_app_api::embedded_api::rpc::MessageInput;
use monochange_app_api::embedded_api::rpc::ReplyInput;
use monochange_app_api::embedded_api::rpc::SessionInput;
use monochange_app_api::embedded_api::rpc::SubmitInput;
use monochange_app_api::embedded_api::rpc::SuggestInput;
use monochange_app_api::embedded_api::rpc::WorkerResult;
use serde_json::Value;

use super::operations;

/// A feedback failure, with the REST routes' status and code.
fn feedback_failure(failure: ApiFailure) -> rpc::Error {
	operations::refused(failure.status, failure.code, failure.message)
}

/// The project a browser request named in its `?project=` query, which
/// [`sdk_gate`] checked the request's `Origin` against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryProject(pub i32);

/// Run `operation` for `project` with this request's headers.
async fn with_call<F>(
	cx: &rpc::ActionCx,
	project: i32,
	operation: impl FnOnce(Call) -> F,
) -> rpc::Result<Value>
where
	F: Future<Output = Result<Value, ApiFailure>>,
{
	if cx
		.get::<QueryProject>()
		.is_some_and(|QueryProject(query)| *query != project)
	{
		return Err(operations::refused(
			StatusCode::BAD_REQUEST,
			"invalid_input",
			"the `project` argument must match the `?project=` query",
		));
	}

	operation(Call {
		state: operations::state(cx)?.as_ref().clone(),
		project,
		headers: operations::headers(cx)?.clone(),
	})
	.await
	.map_err(feedback_failure)
}

/// Issue a ten-minute widget session for the host app's signed-in user.
///
/// Called by the host app's backend with its integration credential, never
/// from a browser.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `input` - The host's stable user id and the widget's surface.
///
/// # Errors
///
/// `400` when called from a browser or with an invalid user id, `401` for
/// an invalid integration credential, `429` past the session quotas.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_session(
	cx: &rpc::ActionCx,
	project: i32,
	input: SessionInput,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::session(call, input)).await
}

/// Suggest existing requests similar to a draft.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `input` - The draft text.
///
/// # Errors
///
/// `401` for an invalid session, `429` past the assistant quota.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_suggestions(
	cx: &rpc::ActionCx,
	project: i32,
	input: SuggestInput,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::suggestions(call, input)).await
}

/// Start a draft conversation with the feedback assistant.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `input` - The kind of feedback, the first message, and page context.
///
/// # Errors
///
/// `401` for an invalid session, `429` past the assistant quota.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_create_conversation(
	cx: &rpc::ActionCx,
	project: i32,
	input: DraftInput,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| {
		embedded::create_conversation(call, input)
	})
	.await
}

/// Read one of the user's draft conversations.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The conversation id.
///
/// # Errors
///
/// `401` for an invalid session, `404` for another user's conversation.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_conversation(
	cx: &rpc::ActionCx,
	project: i32,
	id: String,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::conversation(call, id)).await
}

/// Add the user's next message to a draft conversation.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The conversation id.
/// * `input` - The message and the conversation version it answers.
///
/// # Errors
///
/// `401` for an invalid session, `409` when the version is stale.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_conversation_message(
	cx: &rpc::ActionCx,
	project: i32,
	id: String,
	input: MessageInput,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| {
		embedded::conversation_message(call, id, input)
	})
	.await
}

/// Submit a draft conversation as a feedback item. Send an
/// `Idempotency-Key` header: a retried submission returns the first receipt.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `input` - The conversation and the version being submitted.
///
/// # Errors
///
/// `400` without an `Idempotency-Key`, `401` for an invalid session, `409`
/// when the version is stale.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_submit(
	cx: &rpc::ActionCx,
	project: i32,
	input: SubmitInput,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::submit(call, input)).await
}

/// Read a feedback item: the user's own, or one on the public roadmap.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The feedback item id.
///
/// # Errors
///
/// `401` for an invalid session, `404` for an item the user may not see.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_item(cx: &rpc::ActionCx, project: i32, id: String) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::item(call, id)).await
}

/// Reply on a feedback item.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The feedback item id.
/// * `input` - The reply.
///
/// # Errors
///
/// `401` for an invalid session, `404` for an item the user may not see.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_reply(
	cx: &rpc::ActionCx,
	project: i32,
	id: String,
	input: ReplyInput,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::reply(call, id, input)).await
}

/// Vote for a public roadmap item, or take the vote back.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The feedback item id.
/// * `voted` - `true` to vote, `false` to take the vote back.
///
/// # Errors
///
/// `401` for an invalid session, `404` for an item not on the roadmap.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_sdk_vote(
	cx: &rpc::ActionCx,
	project: i32,
	id: String,
	voted: bool,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::vote(call, id, voted)).await
}

/// Pair a worker using its one-time pairing code as the bearer.
///
/// # Arguments
///
/// * `project` - The monochange project id.
///
/// # Errors
///
/// `401` for an invalid or expired pairing code, or a browser caller.
#[rpc::api(tag = "feedback-worker")]
#[rpc::action]
pub async fn feedback_worker_pair(cx: &rpc::ActionCx, project: i32) -> rpc::Result<Value> {
	with_call(cx, project, embedded::worker_pair).await
}

/// Claim the next planning or implementation job for this worker.
///
/// # Arguments
///
/// * `project` - The monochange project id.
///
/// # Errors
///
/// `401` for an invalid worker token.
#[rpc::api(tag = "feedback-worker")]
#[rpc::action]
pub async fn feedback_worker_claim(cx: &rpc::ActionCx, project: i32) -> rpc::Result<Value> {
	with_call(cx, project, embedded::worker_claim).await
}

/// Extend the worker's lease on a job, and learn whether to cancel it.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The job id.
/// * `input` - The lease the claim returned.
///
/// # Errors
///
/// `401` for an invalid worker token or lease.
#[rpc::api(tag = "feedback-worker")]
#[rpc::action]
pub async fn feedback_worker_heartbeat(
	cx: &rpc::ActionCx,
	project: i32,
	id: String,
	input: Heartbeat,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::job_heartbeat(call, id, input)).await
}

/// Return a job's plan, file changes, failure, or cancellation.
///
/// # Arguments
///
/// * `project` - The monochange project id.
/// * `id` - The job id.
/// * `input` - The lease and the outcome.
///
/// # Errors
///
/// `401` for an invalid worker token or lease, `409` when the job moved on.
#[rpc::api(tag = "feedback-worker")]
#[rpc::action]
pub async fn feedback_worker_result(
	cx: &rpc::ActionCx,
	project: i32,
	id: String,
	input: WorkerResult,
) -> rpc::Result<Value> {
	with_call(cx, project, |call| embedded::job_result(call, id, input)).await
}

/// Exchange the signed-in website session for a hosted feedback frame
/// session. Only the website's own pages may call it.
///
/// # Arguments
///
/// * `input` - The organization and project slugs of the portal.
///
/// # Errors
///
/// `401` from another origin or without a website session, `404` for an
/// unknown project.
#[rpc::api(tag = "feedback-sdk")]
#[rpc::action]
pub async fn feedback_iframe_session(
	cx: &rpc::ActionCx,
	input: IframeSessionInput,
) -> rpc::Result<Value> {
	embedded::iframe_session(operations::state(cx)?, operations::headers(cx)?, input)
		.await
		.map_err(feedback_failure)
}

/// The operations [`sdk_gate`] serves cross-origin. The frame session is
/// first-party and stays out.
const SDK_OPERATIONS: [&str; 13] = [
	FeedbackSdkSession::NAME,
	FeedbackSdkSuggestions::NAME,
	FeedbackSdkCreateConversation::NAME,
	FeedbackSdkConversation::NAME,
	FeedbackSdkConversationMessage::NAME,
	FeedbackSdkSubmit::NAME,
	FeedbackSdkItem::NAME,
	FeedbackSdkReply::NAME,
	FeedbackSdkVote::NAME,
	FeedbackWorkerPair::NAME,
	FeedbackWorkerClaim::NAME,
	FeedbackWorkerHeartbeat::NAME,
	FeedbackWorkerResult::NAME,
];

/// Whether `path` is an SDK or worker operation, authenticated by its own
/// feedback credential rather than a website session or client token.
#[must_use]
pub fn is_sdk_path(path: &str) -> bool {
	SDK_OPERATIONS
		.iter()
		.any(|name| operations::serves(path, name))
}

/// Whether `path` is the hosted frame's session exchange, called with the
/// website's own session.
#[must_use]
pub fn is_iframe_session_path(path: &str) -> bool {
	operations::serves(path, FeedbackIframeSession::NAME)
}

fn query_project(request: &Request) -> Option<i32> {
	request
		.uri()
		.query()?
		.split('&')
		.find_map(|pair| pair.strip_prefix("project="))
		.and_then(|value| value.parse().ok())
}

/// Apply the embedded feedback CORS rules to the SDK and worker operations.
///
/// Other paths pass through. A request with an `Origin` (and its preflight)
/// is refused unless the `?project=` query names a project whose web
/// integrations register that origin; requests without one, from host
/// backends and workers, carry no CORS headers. The query project travels to
/// the operation, which refuses a different `project` argument.
pub async fn sdk_gate(
	State(state): State<Arc<AppState>>,
	mut request: Request,
	next: Next,
) -> Response {
	if !is_sdk_path(request.uri().path()) {
		return next.run(request).await;
	}

	let project = query_project(&request);
	if let Some(project) = project {
		request.extensions_mut().insert(QueryProject(project));
	}

	let mut response =
		monochange_app_api::embedded_api::cors_for_project(&state, project, request, next).await;
	let status = response.status();
	no_store(response.headers_mut(), status);
	response
}

fn no_store(headers: &mut HeaderMap, status: StatusCode) {
	headers.insert("cache-control", HeaderValue::from_static("no-store"));
	if status == StatusCode::TOO_MANY_REQUESTS {
		headers.insert("retry-after", HeaderValue::from_static("60"));
	}
}
