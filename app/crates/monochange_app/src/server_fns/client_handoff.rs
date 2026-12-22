//! Client sign-in for native guests and the browser extension as RPC.
//!
//! After the browser approves a connection at `/connect/approve`, the native
//! guest or extension exchanges the one-time code for its own opaque session
//! with [`client_session_token`], and signs out with
//! [`client_session_revoke`]. Both are leptoskit RPC actions at
//! `/api/<name>` with JSON arguments and results, beside the product reads
//! the shared `ApiClient` already calls as server functions.
//!
//! They keep the REST routes' guarantees: [`no_store`] marks every answer,
//! and bodies stop at `HANDOFF_BODY_LIMIT`. Failures answer with the REST
//! statuses and a `{"status", "error"}` JSON body. The REST routes
//! (`/api/client-sessions/token`, `/api/client-sessions/revoke`) stay for
//! clients released before these operations and run the same cores.

#[cfg(test)]
#[path = "__tests__/client_handoff_tests.rs"]
mod tests;

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use leptoskit_rpc as rpc;
use leptoskit_rpc::Operation;
use monochange_app_api::client_auth;
use monochange_app_api::client_auth::HandoffError;
use monochange_shared::ClientSession;
use monochange_shared::ClientTokenRequest;

use super::operations;

/// A sign-in failure, with the REST routes' status and message.
fn handoff_failure(error: &HandoffError) -> rpc::Error {
	operations::refused(error.status(), "handoff_refused", error.message())
}

/// Exchange a one-time connection code for this client's opaque session.
///
/// The code is burned before anything else is checked, so a wrong verifier,
/// client, or redirect cannot leave it reusable. A web page's `Origin` is
/// refused without burning it. No `Authorization` header is needed.
///
/// # Arguments
///
/// - `request`: the client kind, one-time code, PKCE verifier, and the
///   redirect URI the code was issued to.
#[rpc::api(tag = "client-session")]
#[rpc::action(max_body = 4KiB)]
pub async fn client_session_token(
	cx: &rpc::ActionCx,
	request: ClientTokenRequest,
) -> rpc::Result<ClientSession> {
	client_auth::exchange_code(operations::state(cx)?, operations::headers(cx)?, request)
		.await
		.map_err(|error| handoff_failure(&error))
}

/// Revoke the client session named by the request's bearer. Any
/// well-formed bearer succeeds, so repeating it reveals nothing.
#[rpc::api(tag = "client-session")]
#[rpc::action(max_body = 4KiB)]
pub async fn client_session_revoke(cx: &rpc::ActionCx) -> rpc::Result<()> {
	client_auth::revoke_bearer(operations::state(cx)?, operations::headers(cx)?)
		.await
		.map_err(|error| handoff_failure(&error))
}

/// Whether `path` is one of the client sign-in operations.
#[must_use]
pub fn is_handoff_path(path: &str) -> bool {
	operations::serves(path, ClientSessionToken::NAME) || is_revoke_path(path)
}

/// Whether `path` is the revoke operation, the one sign-in call a client
/// session itself may make.
#[must_use]
pub fn is_revoke_path(path: &str) -> bool {
	operations::serves(path, ClientSessionRevoke::NAME)
}

/// Mark every answer of the sign-in operations, failures included,
/// `no-store`.
pub async fn no_store(request: Request, next: Next) -> Response {
	let is_handoff = is_handoff_path(request.uri().path());
	let mut response = next.run(request).await;
	if is_handoff {
		response
			.headers_mut()
			.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
	}
	response
}
