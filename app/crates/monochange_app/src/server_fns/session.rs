//! Browser-only session management and the device-token gate.
//!
//! `connect_request`, `list_client_sessions`, `revoke_client_session`, and
//! `sign_out_everywhere` require the browser's host-only cookie. Native and
//! extension tokens can read the shared project surface but cannot mint
//! tokens, manage devices, or exchange OAuth.

#[cfg(test)]
#[path = "__tests__/session_tests.rs"]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use leptos::prelude::*;
use leptos::server;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app_api::AppState;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app_api::client_auth;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app_api::sessions::Principal;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app_db::client_sessions;
#[cfg(not(target_arch = "wasm32"))]
use monochange_shared::ClientKind;
use monochange_shared::ClientSessionInfo;
use monochange_shared::ConnectPreview;
#[cfg(not(target_arch = "wasm32"))]
use monochange_shared::is_valid_code_challenge;
#[cfg(not(target_arch = "wasm32"))]
use monochange_shared::is_valid_state;

/// The consent preview for a browser handoff, or `None` when the client,
/// redirect, challenge, or state is not acceptable.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "connect_request")]
pub async fn connect_request(
	client: String,
	redirect_uri: String,
	code_challenge: String,
	state: String,
) -> Result<Option<ConnectPreview>, server_fn::ServerFnError> {
	let user = require_browser().await?;
	let state_context = expect_context::<Arc<AppState>>();
	let client_kind = ClientKind::parse(&client)
		.ok_or_else(|| server_fn::ServerFnError::new("Unsupported client"))?;

	if !client_auth::redirect_allowed(&state_context, client_kind, &redirect_uri)
		|| !is_valid_code_challenge(&code_challenge)
		|| !is_valid_state(&state)
	{
		return Ok(None);
	}

	// Registered callbacks have no query or fragment. Only the authority builds
	// this URL, so the view never combines a stale preview with a changed query.
	let denial_query = url::form_urlencoded::Serializer::new(String::new())
		.append_pair("error", "access_denied")
		.append_pair("state", &state)
		.finish();
	Ok(Some(ConnectPreview {
		denial_url: format!("{redirect_uri}?{denial_query}"),
		user: user.session_user(),
		client: client_kind,
	}))
}

/// The browser user's own client sessions, without bearer tokens.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "list_client_sessions")]
pub async fn list_client_sessions() -> Result<Vec<ClientSessionInfo>, server_fn::ServerFnError> {
	let state = expect_context::<Arc<AppState>>();
	let user = require_browser().await?;

	let sessions = client_sessions::list_sessions(&state.db, user.user_id)
		.await
		.map_err(|_| server_fn::ServerFnError::new("Session list unavailable"))?;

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

/// Revoke one of the browser user's own client sessions.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "revoke_client_session")]
pub async fn revoke_client_session(id: String) -> Result<(), server_fn::ServerFnError> {
	let state = expect_context::<Arc<AppState>>();
	let user = require_browser().await?;
	require_same_origin().await?;

	client_sessions::revoke_session_by_id(&state.db, user.user_id, &id)
		.await
		.map_err(|_| server_fn::ServerFnError::new("Session revocation unavailable"))?;

	Ok(())
}

/// Increment the user's epoch, revoke every client grant and session, and
/// clear the browser cookie. The current browser session stops resolving.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "sign_out_everywhere")]
pub async fn sign_out_everywhere() -> Result<(), server_fn::ServerFnError> {
	use leptos_axum::ResponseOptions;

	let state = expect_context::<Arc<AppState>>();
	let user = require_browser().await?;
	require_same_origin().await?;

	client_sessions::revoke_all_for_user(&state.db, user.user_id)
		.await
		.map_err(|_| server_fn::ServerFnError::new("Sign-out unavailable"))?;

	let response = expect_context::<ResponseOptions>();
	let cookie = monochange_app_api::oauth::session_cookie(String::new());
	response.append_header(
		axum::http::header::SET_COOKIE,
		axum::http::HeaderValue::from_str(&cookie.encoded().to_string())
			.map_err(|error| server_fn::ServerFnError::new(format!("Cookie: {error}")))?,
	);

	Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
async fn require_browser()
-> Result<monochange_app_api::sessions::BrowserPrincipal, server_fn::ServerFnError> {
	match super::principal().await? {
		Principal::Browser(user) => Ok(user),
		_ => Err(server_fn::ServerFnError::new("Authentication required")),
	}
}

/// State-changing browser calls must come from the site's own origin.
#[cfg(not(target_arch = "wasm32"))]
async fn require_same_origin() -> Result<(), server_fn::ServerFnError> {
	use leptos_axum::extract;

	let state = expect_context::<Arc<AppState>>();
	let headers: axum::http::HeaderMap = extract().await?;
	let origin = state.site_origin();
	let same_origin = headers
		.get(axum::http::header::ORIGIN)
		.and_then(|value| value.to_str().ok())
		.zip(origin.as_deref())
		.is_some_and(|(origin, expected)| origin == expected);

	if !same_origin {
		return Err(server_fn::ServerFnError::new(
			"Cross-origin request rejected",
		));
	}

	Ok(())
}

/// Server function paths a client token may call. Everything else is
/// browser-only.
#[cfg(not(target_arch = "wasm32"))]
const CLIENT_ALLOWED_PATHS: &[&str] = &[
	<crate::server_fns::auth::GetSession as server_fn::ServerFn>::PATH,
	<crate::server_fns::organizations::ListOrganizations as server_fn::ServerFn>::PATH,
	<crate::server_fns::organizations::OrganizationOverview as server_fn::ServerFn>::PATH,
	<crate::server_fns::organizations::ProjectOverview as server_fn::ServerFn>::PATH,
	<crate::server_fns::releases::GetWebsiteReleases as server_fn::ServerFn>::PATH,
];

/// Reject a client token that targets a browser-only path. Mounted after the
/// principal middleware, which stores the resolved principal in the request.
#[cfg(not(target_arch = "wasm32"))]
pub async fn bearer_gate(
	request: axum::extract::Request,
	next: axum::middleware::Next,
) -> axum::response::Response {
	use axum::http::StatusCode;

	let path = request.uri().path().to_owned();

	// Hosted release operations carry a workflow's OIDC token or
	// MONOCHANGE_TOKEN, and SDK and worker operations a feedback credential,
	// not a client session; their own gates and handlers verify them.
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
	let is_server_fn = !is_handoff && server_fn_paths().contains(path.as_str());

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

#[cfg(not(target_arch = "wasm32"))]
fn server_fn_paths() -> &'static std::collections::HashSet<&'static str> {
	static PATHS: std::sync::LazyLock<std::collections::HashSet<&'static str>> =
		std::sync::LazyLock::new(|| {
			server_fn::axum::server_fn_paths()
				.map(|(path, _)| path)
				.collect()
		});
	&PATHS
}

#[cfg(not(target_arch = "wasm32"))]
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

/// Switch browser accounts without losing a pending client consent request.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "switch_connect_account")]
pub async fn switch_connect_account(next: String) -> Result<(), server_fn::ServerFnError> {
	require_browser().await?;
	require_same_origin().await?;
	if !crate::typed_routes::is_connect_return(&next) {
		return Err(server_fn::ServerFnError::new("Invalid consent return path"));
	}
	super::auth::logout().await?;
	leptos_axum::redirect(&next, false);
	Ok(())
}

/// List Cloud grants separately from read-only device credentials.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "list_cloud_grants")]
pub async fn list_cloud_grants() -> Result<Vec<(String, String, String)>, server_fn::ServerFnError>
{
	let user = require_browser().await?;
	let state = expect_context::<Arc<AppState>>();
	let sessions = client_sessions::list_sessions(&state.db, user.user_id)
		.await
		.map_err(|_| server_fn::ServerFnError::new("Connection list unavailable"))?;
	Ok(sessions
		.into_iter()
		.filter_map(|session| {
			let (access, source) = crate::cloud::connection(&session.client)?;
			let expires = chrono::DateTime::from_timestamp(session.expires_at, 0)?;
			(session.session_epoch == user.epoch && expires > chrono::Utc::now()).then(|| {
				(
					session.id,
					format!("{source} · {}", access.title()),
					expires.format("%d %b %Y %H:%M UTC").to_string(),
				)
			})
		})
		.collect())
}

/// Issue an opaque, revocable token for clients with bearer-header support.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "session")
)]
#[server(endpoint = "create_cloud_token")]
pub async fn create_cloud_token(scope: String) -> Result<String, server_fn::ServerFnError> {
	use leptoskit_mcp::AccessLevels;
	let user = require_browser().await?;
	require_same_origin().await?;
	let state = expect_context::<Arc<AppState>>();
	let access = crate::cloud::Access::from_scope(&scope)
		.ok_or_else(|| server_fn::ServerFnError::new("Invalid Cloud access level"))?;
	let response = expect_context::<leptos_axum::ResponseOptions>();
	response.insert_header(
		axum::http::header::CACHE_CONTROL,
		axum::http::HeaderValue::from_static("no-store"),
	);
	crate::cloud::issue(&state, user.user_id, user.epoch, access, None)
		.await
		.map_err(|_| server_fn::ServerFnError::new("Could not create a Cloud token"))
}
