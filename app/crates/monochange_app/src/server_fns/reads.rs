//! The product reads of the native apps and the browser extension.
//!
//! leptoskit RPC actions at `/api/<name>` with JSON results, for whoever the
//! request's credentials name. The shared `ApiClient` calls all of them but
//! [`organization_overview`]. Released clients send their arguments as a form,
//! so [`form_arguments`] turns those into the JSON the RPC server takes, and
//! show the body of a failure, so failures keep the
//! [`read_failure`] body. The docs search is called the same way.
//!
//! Without credentials there is nothing to read: a read answers with `null` or
//! an empty list instead of a failure.

#[cfg(test)]
#[path = "__tests__/reads_tests.rs"]
mod tests;

use axum::body::Body;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use leptoskit_rpc as rpc;
use monochange_app_api::sessions::Principal;
use monochange_projects::server_fns::Refusal;
use monochange_shared::OrganizationSummary;
use monochange_shared::ProjectDetails;
use monochange_shared::SessionUser;
use monochange_shared::WebsiteRelease;
use monochange_shared::api::READ_PATHS;
use monochange_shared::api::read_failure;

use super::book;
use super::operations;
use super::organizations;
use super::releases;

/// Far more than an organization's and a project's name need.
const MAX_FORM_BYTES: usize = 16 * 1024;

/// A read that failed, with the message its caller shows.
fn failed(message: impl Into<String>) -> rpc::Error {
	operations::refused(StatusCode::INTERNAL_SERVER_ERROR, "read_failed", message)
}

#[allow(clippy::needless_pass_by_value)] // the shape `map_err` takes
fn refused(refusal: Refusal) -> rpc::Error {
	failed(refusal.to_string())
}

/// Whoever the request's credentials name.
fn principal(cx: &rpc::ActionCx) -> rpc::Result<&Principal> {
	cx.get()
		.ok_or_else(|| rpc::Error::server("the operation runs without a principal"))
}

/// The account that the request's credentials name, or `None` without any.
fn account(cx: &rpc::ActionCx) -> rpc::Result<Option<i32>> {
	match principal(cx)? {
		Principal::Invalid | Principal::Stale => Err(failed("Invalid session")),
		principal => Ok(principal.user_id()),
	}
}

/// The signed-in account, or `null` without one.
///
/// # Errors
///
/// `500` for a credential that is forged or expired.
#[rpc::api(tag = "auth")]
#[rpc::action(max_body = 16KiB)]
#[allow(clippy::unused_async)] // actions are async
pub async fn get_session(cx: &rpc::ActionCx) -> rpc::Result<Option<SessionUser>> {
	match principal(cx)? {
		Principal::Invalid => Err(failed("Invalid session")),
		principal => Ok(principal.session_user()),
	}
}

/// Every organization the account can manage, with its projects.
///
/// # Errors
///
/// `500` when GitHub or the database can't be read.
#[rpc::api(tag = "organizations")]
#[rpc::action(max_body = 16KiB)]
pub async fn list_organizations(cx: &rpc::ActionCx) -> rpc::Result<Vec<OrganizationSummary>> {
	let Some(user_id) = account(cx)? else {
		return Ok(Vec::new());
	};

	organizations::list_organizations(operations::state(cx)?, user_id)
		.await
		.map_err(refused)
}

/// One organization the account can manage, or `null` when it can't.
///
/// # Arguments
///
/// * `organization` - The organization's login.
///
/// # Errors
///
/// `500` when GitHub or the database can't be read.
#[rpc::api(tag = "organizations")]
#[rpc::action(max_body = 16KiB)]
pub async fn organization_overview(
	cx: &rpc::ActionCx,
	organization: String,
) -> rpc::Result<Option<OrganizationSummary>> {
	let Some(user_id) = account(cx)? else {
		return Ok(None);
	};

	organizations::organization_overview(operations::state(cx)?, user_id, &organization)
		.await
		.map_err(refused)
}

/// One project the account maintains, or `null` when it doesn't.
///
/// # Arguments
///
/// * `organization` - The organization's login.
/// * `project` - The project's name in its address.
///
/// # Errors
///
/// `500` when GitHub or the database can't be read.
#[rpc::api(tag = "organizations")]
#[rpc::action(max_body = 16KiB)]
pub async fn project_overview(
	cx: &rpc::ActionCx,
	organization: String,
	project: String,
) -> rpc::Result<Option<ProjectDetails>> {
	let Some(user_id) = account(cx)? else {
		return Ok(None);
	};

	organizations::project_overview(operations::state(cx)?, user_id, &organization, &project)
		.await
		.map_err(refused)
}

/// The website's release notes, newest first.
///
/// # Errors
///
/// `500` when the notes can't be read.
#[rpc::api(tag = "releases")]
#[rpc::action(max_body = 16KiB)]
pub async fn get_website_releases(_cx: &rpc::ActionCx) -> rpc::Result<Vec<WebsiteRelease>> {
	releases::website_releases().await.map_err(failed)
}

/// Whether `path` is one of the product reads.
#[must_use]
pub fn is_read_path(path: &str) -> bool {
	READ_PATHS.contains(&path)
}

/// Whether the callers of the operation at `path` send its arguments as a form
/// and read a failure as plain text.
pub(crate) fn takes_form(path: &str) -> bool {
	is_read_path(path) || book::is_search_path(path)
}

/// Turns the form that released clients send with a read into the JSON
/// arguments the RPC server takes.
pub async fn form_arguments(request: Request, next: Next) -> Response {
	let is_form = takes_form(request.uri().path())
		&& request
			.headers()
			.get(header::CONTENT_TYPE)
			.and_then(|value| value.to_str().ok())
			.is_some_and(|value| value.starts_with("application/x-www-form-urlencoded"));

	if !is_form {
		return next.run(request).await;
	}

	let (mut parts, body) = request.into_parts();
	let Ok(form) = to_bytes(body, MAX_FORM_BYTES).await else {
		return failure(StatusCode::PAYLOAD_TOO_LARGE, "The request is too large.");
	};
	let arguments: serde_json::Map<_, _> = url::form_urlencoded::parse(&form)
		.map(|(name, value)| (name.into_owned(), value.into_owned().into()))
		.collect();
	let arguments = serde_json::Value::Object(arguments).to_string();

	parts.headers.remove(header::CONTENT_LENGTH);
	parts.headers.insert(
		header::CONTENT_TYPE,
		HeaderValue::from_static("application/json"),
	);
	next.run(Request::from_parts(parts, Body::from(arguments)))
		.await
}

/// A read that is answered with `message` before it runs.
pub(crate) fn failure(status: StatusCode, message: &str) -> Response {
	(status, read_failure(message)).into_response()
}
