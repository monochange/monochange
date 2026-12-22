pub mod auth;
pub mod embedded;
pub mod feedback;
pub mod model_keys;
pub mod organizations;
pub mod portal;
pub mod repos;

/// Why an operation didn't happen, in words the person who asked can read.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refusal(String);

#[cfg(not(target_arch = "wasm32"))]
impl Refusal {
	pub fn new(message: impl Into<String>) -> Self {
		Self(message.into())
	}
}

/// The request's resolved principal, from the auth middleware's request
/// extension or, when a server function runs outside that middleware, the
/// request's own credentials.
#[cfg(not(target_arch = "wasm32"))]
pub async fn principal() -> Result<monochange_app_api::sessions::Principal, Refusal> {
	use std::sync::Arc;

	use axum::http::header::AUTHORIZATION;
	use leptos_axum::extract;

	let unreadable = |error: server_fn::error::ServerFnErrorErr| Refusal::new(error.to_string());

	if let Some(axum::Extension(principal)) =
		extract::<Option<axum::Extension<monochange_app_api::sessions::Principal>>>()
			.await
			.map_err(unreadable)?
	{
		return Ok(principal);
	}

	let headers: axum::http::HeaderMap = extract().await.map_err(unreadable)?;
	let cookies = axum_extra::extract::cookie::CookieJar::from_headers(&headers);

	// A request with no credentials is anonymous without touching the state;
	// a presented credential always needs it, and its absence is an error.
	if !headers.contains_key(AUTHORIZATION)
		&& cookies
			.get(monochange_app_api::oauth::SESSION_COOKIE_NAME)
			.is_none()
	{
		return Ok(monochange_app_api::sessions::Principal::Anonymous);
	}

	let state = leptos::prelude::expect_context::<Arc<monochange_app_api::AppState>>();

	monochange_app_api::sessions::resolve_parts(&state, &headers, &cookies)
		.await
		.map_err(|error| {
			tracing::error!(error = %monochange_app_db::describe(&error), "session database error");
			Refusal::new("Session storage is temporarily unavailable.")
		})
}
