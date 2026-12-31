//! Project-scoped authentication and origin checks for every mutation.

use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use monochange_app_feedback::FeedbackService;
use monochange_app_feedback::RuleBasedTriage;
use monochange_app_feedback::ServiceError;
use monochange_app_feedback::embedded::ClientSurface;
use monochange_app_feedback::embedded::EmbeddedError;
use monochange_app_feedback::embedded::FeedbackSession;

use super::ApiFailure;
use super::fingerprint;
use super::now;
use crate::AppState;
use crate::feedback::ProjectScope;
use crate::feedback::{self};

pub(super) fn bearer(
	headers: &HeaderMap,
	kind: &str,
	project: i32,
) -> Result<String, EmbeddedError> {
	let token = headers
		.get("authorization")
		.and_then(|value| value.to_str().ok())
		.and_then(|value| value.strip_prefix("Bearer "))
		.filter(|value| value.len() <= 200)
		.ok_or(EmbeddedError::Unauthorized)?;

	if !token.starts_with(&format!("{kind}.{project}.")) {
		return Err(EmbeddedError::Unauthorized);
	}

	Ok(fingerprint(token))
}

pub(super) async fn scope(state: &AppState, project: i32) -> Result<ProjectScope, ApiFailure> {
	let linked: Option<i64> = monochange_app_db::sql::query("SELECT (SELECT COUNT(*) FROM project_repositories r WHERE r.project_id = p.id) FROM projects p WHERE p.id = ?1")
		.bind(project).first(&state.db).await.map_err(|_| ApiFailure::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "feedback is temporarily unavailable"))?;
	feedback::project_scope(state, project, linked.ok_or(EmbeddedError::Unauthorized)?)
		.await
		.map_err(Into::into)
}

pub(super) fn session(
	service: &FeedbackService<RuleBasedTriage>,
	digest: &str,
	headers: &HeaderMap,
	time: i64,
) -> Result<FeedbackSession, EmbeddedError> {
	let session = service.embedded().session(digest, time)?;
	let integration = service.embedded().integration(&session.integration)?;

	match session.surface {
		ClientSurface::Web => {
			// Same-origin GETs omit Origin. Only the hosted frame may use Fetch Metadata.
			if integration.id == super::iframe::INTEGRATION
				&& !headers.contains_key("origin")
				&& headers
					.get("sec-fetch-site")
					.is_some_and(|value| value == "same-origin")
			{
				return Ok(session);
			}
			let origin = headers
				.get("origin")
				.and_then(|value| value.to_str().ok())
				.ok_or(EmbeddedError::Unauthorized)?;
			if !integration.origins.iter().any(|allowed| allowed == origin) {
				return Err(EmbeddedError::Unauthorized);
			}
		}
		ClientSurface::Mobile | ClientSurface::Desktop => {
			if headers.contains_key("origin") || headers.contains_key("sec-fetch-site") {
				return Err(EmbeddedError::Unauthorized);
			}
		}
	}

	Ok(session)
}

pub(super) async fn mutate<R>(
	state: &AppState,
	scope: &ProjectScope,
	headers: &HeaderMap,
	action: &str,
	maximum: u32,
	mut operation: impl FnMut(
		&mut FeedbackService<RuleBasedTriage>,
		&FeedbackSession,
	) -> Result<R, ServiceError>,
) -> Result<R, ApiFailure> {
	let digest = bearer(headers, "mcfs", scope.project_id)?;
	let time = now();
	feedback::update(state, scope, |service| {
		let session = session(service, &digest, headers, time)?;
		service
			.embedded_mut()
			.quota(&format!("project:{action}"), maximum * 100, 3600, time)?;
		service.embedded_mut().quota(
			&format!("app:{}:{action}", session.integration),
			maximum * 20,
			3600,
			time,
		)?;
		service.embedded_mut().quota(
			&format!("user:{}:{action}", session.subject),
			maximum,
			3600,
			time,
		)?;
		operation(service, &session)
	})
	.await
	.map_err(Into::into)
}

/// Authenticate a read-only client request, enforce all three quota layers
/// (combining persisted counts with in-process read deltas), and return the
/// loaded feedback service without writing `state_json` back to `SQLite`.
pub(super) async fn read_loaded(
	state: &AppState,
	scope: &ProjectScope,
	headers: &HeaderMap,
	action: &str,
	maximum: u32,
) -> Result<(feedback::ProjectFeedback, FeedbackSession), ApiFailure> {
	let digest = bearer(headers, "mcfs", scope.project_id)?;
	let time = now();
	let loaded = feedback::load(state, scope).await?;
	let session = session(&loaded.service, &digest, headers, time)?;

	let project_key = format!("project:{action}");
	let app_key = format!("app:{}:{action}", session.integration);
	let user_key = format!("user:{}:{action}", session.subject);
	let persisted = |key: &str| -> u32 {
		loaded
			.service
			.embedded()
			.quotas
			.get(key)
			.filter(|(expires, _)| *expires > time)
			.map_or(0, |(_, count)| *count)
	};
	let layers = [
		(project_key.as_str(), persisted(&project_key), maximum * 100),
		(app_key.as_str(), persisted(&app_key), maximum * 20),
		(user_key.as_str(), persisted(&user_key), maximum),
	];
	state
		.embedded_read_quotas
		.check_and_record(scope.project_id, &layers, 3600, time)?;

	Ok((loaded, session))
}

/// Run a read-only embedded client handler against a single `feedback::load`
/// with zero database writes.
pub(super) async fn read<R>(
	state: &AppState,
	scope: &ProjectScope,
	headers: &HeaderMap,
	action: &str,
	maximum: u32,
	operation: impl FnOnce(
		&FeedbackService<RuleBasedTriage>,
		&FeedbackSession,
	) -> Result<R, ServiceError>,
) -> Result<R, ApiFailure> {
	let (loaded, session) = read_loaded(state, scope, headers, action, maximum).await?;
	operation(&loaded.service, &session)
		.map_err(crate::feedback::FeedbackError::from)
		.map_err(Into::into)
}

/// Explicit origins only; preflight never grants credentials or bypasses authentication.
pub async fn cors(State(state): State<AppState>, request: Request, next: Next) -> Response {
	let project = request
		.uri()
		.path()
		.split('/')
		.nth(4)
		.and_then(|value| value.parse().ok());
	cors_for_project(&state, project, request, next).await
}

/// [`cors`] for a request whose project is known some other way, such as the
/// `?project=` query of an RPC operation. A browser request (one with an
/// `Origin`) needs a project whose web integrations register that origin.
pub async fn cors_for_project(
	state: &AppState,
	project: Option<i32>,
	request: Request,
	next: Next,
) -> Response {
	let Some(origin) = request.headers().get("origin").cloned() else {
		let mut response = next.run(request).await;
		response
			.headers_mut()
			.insert("cache-control", HeaderValue::from_static("no-store"));

		return response;
	};
	let allowed = if let Some(project) = project {
		let cached = state
			.feedback_origin_cache
			.read()
			.ok()
			.and_then(|cache| cache.get(&project).cloned());
		if let Some(origins) = cached {
			origins
				.iter()
				.any(|allowed| allowed.as_bytes() == origin.as_bytes())
		} else {
			match scope(state, project).await {
				Ok(scope) => {
					if let Ok(loaded) = feedback::load(state, &scope).await {
						let origins: Vec<String> = loaded
							.service
							.embedded()
							.integrations
							.iter()
							.filter(|app| {
								!app.revoked && app.surfaces.contains(&ClientSurface::Web)
							})
							.flat_map(|app| app.origins.iter().cloned())
							.collect();
						let matched = origins
							.iter()
							.any(|allowed| allowed.as_bytes() == origin.as_bytes());
						if let Ok(mut cache) = state.feedback_origin_cache.write() {
							cache.insert(project, origins);
						}
						matched
					} else {
						false
					}
				}
				Err(_) => false,
			}
		}
	} else {
		false
	};

	if !allowed {
		return ApiFailure::new(
			StatusCode::FORBIDDEN,
			"origin_denied",
			"this origin is not registered for feedback",
		)
		.into_response();
	}
	let mut response = if request.method() == Method::OPTIONS {
		StatusCode::NO_CONTENT.into_response()
	} else {
		next.run(request).await
	};

	let headers = response.headers_mut();
	headers.insert("access-control-allow-origin", origin);
	headers.insert(
		"access-control-allow-methods",
		HeaderValue::from_static("GET, POST, PUT, DELETE, OPTIONS"),
	);
	headers.insert(
		"access-control-allow-headers",
		HeaderValue::from_static("Authorization, Content-Type, Idempotency-Key"),
	);
	headers.insert(
		"access-control-expose-headers",
		HeaderValue::from_static("Retry-After"),
	);
	headers.insert("access-control-max-age", HeaderValue::from_static("7200"));

	headers.append("vary", HeaderValue::from_static("Origin"));
	headers.insert("cache-control", HeaderValue::from_static("no-store"));
	response
}
