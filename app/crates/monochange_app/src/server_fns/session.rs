//! The devices signed in to an account, and the device-token gate.
//!
//! Native and extension tokens can read the shared project surface but cannot
//! mint tokens, manage devices, or exchange OAuth: the pages for those take
//! the browser's host-only cookie, and [`bearer_gate`] keeps tokens away from
//! the browser-only endpoints.

#[cfg(test)]
#[path = "__tests__/session_tests.rs"]
mod tests;

use monochange_app_api::AppState;
use monochange_app_api::client_auth;
use monochange_app_api::sessions::Principal;
use monochange_app_db::client_sessions;
use monochange_projects::server_fns::Refusal;
use monochange_shared::ClientKind;
use monochange_shared::ClientSessionInfo;

/// The devices signed in to the account `user_id`, without their tokens.
///
/// # Errors
/// Refuses when the devices can't be read.
pub async fn list_client_sessions(
	state: &AppState,
	user_id: i32,
) -> Result<Vec<ClientSessionInfo>, Refusal> {
	let sessions = client_sessions::list_sessions(&state.db, user_id)
		.await
		.map_err(|error| unavailable(&error, "Your devices couldn't be loaded."))?;

	Ok(sessions
		.into_iter()
		.filter_map(|session| {
			let client = ClientKind::parse(&session.client)?;
			Some(ClientSessionInfo {
				id: session.id,
				client,
				created_at: session.created_at,
				last_used_at: session.last_used_at,
				expires_at: session.expires_at,
			})
		})
		.collect())
}

/// Signs one device out of the account `user_id`. Another account's device
/// stays signed in.
///
/// # Errors
/// Refuses when the change can't be saved.
pub async fn revoke_client_session(
	state: &AppState,
	user_id: i32,
	id: &str,
) -> Result<(), Refusal> {
	client_sessions::revoke_session_by_id(&state.db, user_id, id)
		.await
		.map(|_| ())
		.map_err(|error| unavailable(&error, "The device couldn't be revoked. Try again."))
}

/// Ends every browser session, device, and pending connection of the account
/// `user_id`. The caller's own session stops working too.
///
/// # Errors
/// Refuses when the change can't be saved.
pub async fn sign_out_everywhere(state: &AppState, user_id: i32) -> Result<(), Refusal> {
	client_sessions::revoke_all_for_user(&state.db, user_id)
		.await
		.map_err(|error| unavailable(&error, "Sign out failed. Please try again."))
}

fn unavailable(error: &monochange_app_db::DbError, message: &str) -> Refusal {
	tracing::error!(error = %monochange_app_db::describe(error), "device session database error");
	Refusal::new(message)
}

/// Server function paths a client token may call. Everything else is
/// browser-only.
const CLIENT_ALLOWED_PATHS: &[&str] = &[
	<crate::server_fns::auth::GetSession as server_fn::ServerFn>::PATH,
	<crate::server_fns::organizations::ListOrganizations as server_fn::ServerFn>::PATH,
	<crate::server_fns::organizations::OrganizationOverview as server_fn::ServerFn>::PATH,
	<crate::server_fns::organizations::ProjectOverview as server_fn::ServerFn>::PATH,
	<crate::server_fns::releases::GetWebsiteReleases as server_fn::ServerFn>::PATH,
];

/// Reject a client token that targets a browser-only path. Mounted after the
/// principal middleware, which stores the resolved principal in the request.
pub async fn bearer_gate(
	request: axum::extract::Request,
	next: axum::middleware::Next,
) -> axum::response::Response {
	use axum::http::StatusCode;

	let path = request.uri().path().to_owned();

	// Hosted release operations carry a workflow's OIDC token or
	// MONOCHANGE_TOKEN, and SDK and worker operations a feedback credential,
	// not a client session; the RPC server and the operations verify them.
	if crate::server_fns::hosted::is_machine_path(&path)
		|| crate::server_fns::feedback_sdk::is_sdk_path(&path)
	{
		return next.run(request).await;
	}

	// The sign-in RPC operations answer like the REST handoff routes: a
	// revoked bearer may still revoke, so they skip the server-function 401.
	let is_handoff = path == client_auth::TOKEN_PATH
		|| path == client_auth::REVOKE_PATH
		|| path == client_auth::APPROVE_PATH
		|| crate::server_fns::client_handoff::is_handoff_path(&path);
	// The hosted feedback frame's operation takes the website session, so a
	// client token may no more call it than a browser-only server function.
	let is_server_fn = !is_handoff
		&& (server_fn_paths().contains(path.as_str())
			|| crate::server_fns::feedback_sdk::is_iframe_session_path(&path));

	if !is_server_fn && !is_handoff {
		return next.run(request).await;
	}

	let Some(principal) = request.extensions().get::<Principal>().cloned() else {
		return gate_rejection(
			StatusCode::INTERNAL_SERVER_ERROR,
			"authorization unavailable",
			is_server_fn,
		);
	};

	// A presented bearer that failed resolution is a rejected credential,
	// not an anonymous request: the read-only surface answers 401 instead
	// of each server function reporting a generic error. The resolver
	// already guaranteed the bearer never fell back to a cookie. A forged
	// cookie (no Authorization header) keeps reaching the server functions
	// so the pinned browser signed-out UX is unchanged.
	if is_server_fn
		&& matches!(principal, Principal::Invalid)
		&& request
			.headers()
			.contains_key(axum::http::header::AUTHORIZATION)
	{
		return gate_rejection(
			StatusCode::UNAUTHORIZED,
			"invalid or expired credentials",
			is_server_fn,
		);
	}

	if !matches!(principal, Principal::Client(_)) {
		return next.run(request).await;
	}

	let allowed = CLIENT_ALLOWED_PATHS.contains(&path.as_str())
		|| path == client_auth::REVOKE_PATH
		|| crate::server_fns::client_handoff::is_revoke_path(&path);
	if allowed {
		return next.run(request).await;
	}

	gate_rejection(
		StatusCode::FORBIDDEN,
		"client credentials cannot use this endpoint",
		is_server_fn,
	)
}

fn server_fn_paths() -> &'static std::collections::HashSet<&'static str> {
	static PATHS: std::sync::LazyLock<std::collections::HashSet<&'static str>> =
		std::sync::LazyLock::new(|| {
			server_fn::axum::server_fn_paths()
				.map(|(path, _)| path)
				.collect()
		});
	&PATHS
}

fn gate_rejection(
	status: axum::http::StatusCode,
	message: &str,
	is_server_fn: bool,
) -> axum::response::Response {
	use axum::response::IntoResponse;
	use server_fn::error::FromServerFnError;

	if is_server_fn {
		let parts = server_fn::ServerFnError::new(message.to_string()).ser();
		let mut response = (
			[(axum::http::header::CONTENT_TYPE, parts.content_type)],
			axum::body::Body::from(parts.body),
		)
			.into_response();
		*response.status_mut() = status;
		response
	} else {
		(status, axum::Json(serde_json::json!({ "error": message }))).into_response()
	}
}
