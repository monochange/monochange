//! Serves the website's leptoskit RPC operations.
//!
//! One [`Server`] answers `POST /api/<name>` for every `#[rpc::action]` in
//! this binary. [`Callers`] verifies a workflow's credentials from its
//! headers, so a refused caller's body is never read, and gives operations
//! the app state, the request's headers, and the caller it verified.
//!
//! leptoskit answers a failure with its own `Kind|message` text. Released
//! CLIs, feedback clients, and native apps decode the bodies these operations
//! have always answered with, so [`failure_bodies`] rewrites each
//! failure as the [`FailureBody`] its callers read.

#[cfg(test)]
#[path = "__tests__/operations_tests.rs"]
mod tests;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::middleware::from_fn;
use axum::response::IntoResponse;
use axum::response::Response;
use leptoskit_config::RpcConfig;
use leptoskit_db::Context;
use leptoskit_rpc as rpc;
use leptoskit_rpc::FnError;
use leptoskit_rpc::server::Call;
use leptoskit_rpc::server::Guard;
use leptoskit_rpc::server::Server;
use leptoskit_rpc::server::TOO_LARGE;
use monochange_app_api::AppState;
use monochange_app_api::ci_decide;
use monochange_app_api::ci_decide::CI_DECIDE_MAX_BODY_BYTES;
use monochange_app_api::release_api;
use monochange_app_api::sessions::Principal;
use serde_json::json;

use crate::server_fns::client_handoff;
use crate::server_fns::feedback_sdk;
use crate::server_fns::feedback_sdk::QueryProject;
use crate::server_fns::hosted;
use crate::server_fns::reads;

/// Where the operations are served, as `leptoskit.toml`'s `[rpc].path` says.
pub(crate) const RPC_PATH: &str = "/api";

type Pending<'a, T> = std::pin::Pin<Box<dyn Future<Output = rpc::Result<T>> + Send + 'a>>;

/// The routes of every RPC operation, answering failures as [`FailureBody`]s.
pub fn router(state: &Arc<AppState>) -> Router {
	let config = RpcConfig {
		path: RPC_PATH.to_owned(),
		..RpcConfig::default()
	};

	Server::new(state.db.clone())
		.rpc_config(&config)
		.identify(Callers(Arc::clone(state)))
		.guard(OwnOperations)
		.router()
		.layer(from_fn(reads::form_arguments))
		.layer(from_fn(failure_bodies))
}

/// Tells operations who is calling, from the request's headers alone.
struct Callers(Arc<AppState>);

impl Callers {
	async fn context(&self, request: &Parts) -> rpc::Result<Context> {
		let Self(state) = self;
		let path = request.uri.path();
		let mut context = Context::new()
			.with(Arc::clone(state))
			.with(request.headers.clone());

		if let Some(project) = request.extensions.get::<QueryProject>() {
			context = context.with(*project);
		}

		if let Some(principal) = request.extensions.get::<Principal>() {
			context = context.with(principal.clone());
		}

		if hosted::is_ci_decide_path(path) {
			let caller = ci_decide::authenticate(state, &request.headers)
				.await
				.map_err(hosted::decide_failure)?;
			context = context.with(caller);
		} else if hosted::is_machine_path(path) {
			let caller = release_api::authenticate(state, &request.headers)
				.await
				.map_err(hosted::release_failure)?;
			context = context.with(caller);
		}

		Ok(context)
	}
}

impl rpc::Identify for Callers {
	fn identify<'a>(&'a self, request: &'a Parts) -> Pending<'a, rpc::Identity> {
		Box::pin(async move { self.context(request).await.map(rpc::Identity::new) })
	}
}

/// Refuses leptoskit's built-in `rpc.*` operations. They read its job and
/// inbox tables, which this app doesn't have.
struct OwnOperations;

impl Guard for OwnOperations {
	fn check<'a>(&'a self, call: &'a Call<'a>) -> Pending<'a, ()> {
		let known = if call.name.starts_with("rpc.") {
			Err(rpc::Error::not_found("no such operation"))
		} else {
			Ok(())
		};
		Box::pin(std::future::ready(known))
	}
}

/// Whether `path` is the route of the operation called `name`.
pub(crate) fn serves(path: &str, name: &str) -> bool {
	path.strip_prefix(RPC_PATH)
		.and_then(|route| route.strip_prefix('/'))
		== Some(name)
}

/// The app state an operation runs with.
pub(crate) fn state(cx: &rpc::ActionCx) -> rpc::Result<&Arc<AppState>> {
	cx.get()
		.ok_or_else(|| rpc::Error::server("the operation runs without the app state"))
}

/// The headers of the request that called an operation.
pub(crate) fn headers(cx: &rpc::ActionCx) -> rpc::Result<&HeaderMap> {
	cx.get()
		.ok_or_else(|| rpc::Error::server("the operation runs without a request"))
}

/// A failure an operation answers with its own status and code.
pub(crate) fn refused(
	status: StatusCode,
	code: impl Into<String>,
	message: impl Into<String>,
) -> rpc::Error {
	rpc::Error::Refused {
		code: code.into(),
		message: message.into(),
		status: status.as_u16(),
	}
}

/// The body an operation's callers read a failure from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureBody {
	/// `{"status", "message"}`, for the CLI's hosted release operations.
	Release,
	/// `{"status", "error", "message"}`, for `hosted_ci_decide`, where
	/// `error` is a stable code. leptoskit's own failures get fixed messages,
	/// so an answer never echoes the request or a provider.
	CiDecide,
	/// `{"status", "code", "message"}`, for the feedback clients.
	Feedback,
	/// `{"status", "error"}`, for client sign-in, where `error` is the
	/// message.
	SignIn,
	/// Plain text that names no code, for the product reads and the docs
	/// search.
	Read,
}

impl FailureBody {
	/// The body the operation at `path` fails with, or `None` when `path`
	/// isn't an operation of ours.
	pub(crate) fn of(path: &str) -> Option<Self> {
		if hosted::is_ci_decide_path(path) {
			Some(Self::CiDecide)
		} else if hosted::is_machine_path(path) {
			Some(Self::Release)
		} else if feedback_sdk::is_sdk_path(path) || feedback_sdk::is_iframe_session_path(path) {
			Some(Self::Feedback)
		} else if client_handoff::is_handoff_path(path) {
			Some(Self::SignIn)
		} else if reads::takes_form(path) {
			Some(Self::Read)
		} else {
			None
		}
	}

	/// A failure as this body. `code` is left out where the body has none.
	pub(crate) fn respond(self, status: StatusCode, code: &str, message: &str) -> Response {
		let number = status.as_u16();
		let body = match self {
			Self::Release => json!({ "status": number, "message": message }),
			Self::CiDecide => json!({ "status": number, "error": code, "message": message }),
			Self::Feedback => json!({ "status": number, "code": code, "message": message }),
			Self::SignIn => json!({ "status": number, "error": message }),
			Self::Read => return reads::failure(status, message),
		};
		(status, Json(body)).into_response()
	}

	/// Answers `error`, which leptoskit answered with `status`.
	fn answer(self, status: StatusCode, error: &FnError) -> Response {
		let (status, code, message) = match error {
			FnError::Refused { code, message, .. } if code != TOO_LARGE => {
				(status, code.as_str(), message.clone())
			}
			_ => self.framework(status, error.message()),
		};
		self.respond(status, code, &message)
	}

	/// The status, code, and message of a failure leptoskit reports itself:
	/// arguments that are too large or don't decode, or a broken server.
	fn framework(self, status: StatusCode, message: &str) -> (StatusCode, &'static str, String) {
		let too_large = status == StatusCode::PAYLOAD_TOO_LARGE;
		match self {
			Self::CiDecide if too_large => {
				(
					status,
					"request_too_large",
					format!("request body exceeds the {CI_DECIDE_MAX_BODY_BYTES}-byte limit"),
				)
			}
			Self::CiDecide if status.is_client_error() => {
				(
					StatusCode::UNPROCESSABLE_ENTITY,
					"invalid_request",
					"request body is not valid JSON matching the decide schema".to_owned(),
				)
			}
			Self::CiDecide => {
				(
					StatusCode::BAD_GATEWAY,
					"provider_failed",
					"provider request failed".to_owned(),
				)
			}
			Self::SignIn if status.is_client_error() => {
				(
					status,
					"invalid_input",
					"invalid handoff request".to_owned(),
				)
			}
			Self::SignIn => (status, "unavailable", "handoff unavailable".to_owned()),
			Self::Release | Self::Feedback | Self::Read if status.is_client_error() => {
				(status, "invalid_input", message.to_owned())
			}
			Self::Release | Self::Feedback | Self::Read => {
				(status, "unavailable", message.to_owned())
			}
		}
	}
}

/// Rewrites leptoskit's plain-text failures as the bodies its callers read.
async fn failure_bodies(request: Request, next: Next) -> Response {
	let shape = FailureBody::of(request.uri().path());
	let response = next.run(request).await;
	let is_failure = !response.status().is_success()
		&& response
			.headers()
			.get(header::CONTENT_TYPE)
			.is_some_and(|value| value == "text/plain");

	let Some(shape) = shape.filter(|_| is_failure) else {
		return response;
	};

	let (mut parts, body) = response.into_parts();
	// The server wrote this body itself, whole, so it can't fail to read.
	let text = to_bytes(body, usize::MAX).await.unwrap_or_default();
	let error = FnError::from_wire(&String::from_utf8_lossy(&text));
	let mut response = shape.answer(parts.status, &error);

	parts.headers.remove(header::CONTENT_TYPE);
	parts.headers.remove(header::CONTENT_LENGTH);
	response.headers_mut().extend(parts.headers);
	response
}
