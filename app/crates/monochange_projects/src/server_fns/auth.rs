//! Authentication server functions with database integration.

#[cfg(test)]
#[path = "__tests__/auth_tests.rs"]
mod tests;

use leptos::prelude::*;
use leptos::server;
pub use monochange_shared::SessionUser;
#[cfg(not(target_arch = "wasm32"))]
use serde::Deserialize;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default, Deserialize)]
struct GitHubUserTokenResponse {
	access_token: Option<String>,
	#[serde(default, deserialize_with = "lenient_seconds")]
	expires_in: Option<i64>,
	refresh_token: Option<String>,
	#[serde(default, deserialize_with = "lenient_seconds")]
	refresh_token_expires_in: Option<i64>,
	error: Option<String>,
	error_description: Option<String>,
}

/// Accept lifetimes as JSON numbers or as the strings a form-encoded reply carries.
#[cfg(not(target_arch = "wasm32"))]
fn lenient_seconds<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
	D: serde::Deserializer<'de>,
{
	#[derive(Deserialize)]
	#[serde(untagged)]
	enum Seconds {
		Number(i64),
		Text(String),
	}

	match Option::<Seconds>::deserialize(deserializer)? {
		None => Ok(None),
		Some(Seconds::Number(seconds)) => Ok(Some(seconds)),
		Some(Seconds::Text(seconds)) => seconds.parse().map(Some).map_err(serde::de::Error::custom),
	}
}

/// Read GitHub's token endpoint reply, keeping GitHub's own explanation when it
/// carries no token.
#[cfg(not(target_arch = "wasm32"))]
async fn read_token_response(
	response: reqwest::Response,
) -> Result<GitHubUserToken, server_fn::ServerFnError> {
	let status = response.status().as_u16();
	let content_type = response
		.headers()
		.get(reqwest::header::CONTENT_TYPE)
		.and_then(|value| value.to_str().ok())
		.unwrap_or_default()
		.to_owned();
	let body = response
		.text()
		.await
		.map_err(|error| server_fn::ServerFnError::new(format!("Token response: {error}")))?;

	parse_token_response(status, &content_type, &body)
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_token_response(
	status: u16,
	content_type: &str,
	body: &str,
) -> Result<GitHubUserToken, server_fn::ServerFnError> {
	let parsed = serde_json::from_str::<GitHubUserTokenResponse>(body).or_else(|error| {
		if !content_type.contains("x-www-form-urlencoded") {
			return Err(error);
		}

		let fields = url::form_urlencoded::parse(body.as_bytes())
			.map(|(key, value)| {
				(
					key.into_owned(),
					serde_json::Value::String(value.into_owned()),
				)
			})
			.collect::<serde_json::Map<_, _>>();
		serde_json::from_value(serde_json::Value::Object(fields))
	});
	let Ok(parsed) = parsed else {
		let content_type = if content_type.is_empty() {
			"no content type"
		} else {
			content_type
		};
		tracing::warn!(status, content_type, body = %describe_body(body), "unreadable GitHub token response");
		return Err(server_fn::ServerFnError::new(format!(
			"GitHub returned an unreadable token response (HTTP {status}, {content_type}): {}",
			describe_body(body),
		)));
	};

	parsed.into_token()
}

/// A short, single-line summary of an unexpected response body.
#[cfg(not(target_arch = "wasm32"))]
fn describe_body(body: &str) -> String {
	const LIMIT: usize = 200;

	let title = body
		.split_once("<title>")
		.and_then(|(_, rest)| rest.split_once("</title>"))
		.map_or(body, |(title, _)| title);
	let summary = title.split_whitespace().collect::<Vec<_>>().join(" ");

	if summary.is_empty() {
		return "empty body".to_owned();
	}

	match summary.char_indices().nth(LIMIT) {
		Some((end, _)) => format!("{}…", &summary[..end]),
		None => summary,
	}
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct GitHubUserToken {
	access_token: String,
	access_token_expires_at: Option<i64>,
	refresh_token: Option<String>,
	refresh_token_expires_at: Option<i64>,
}

#[cfg(not(target_arch = "wasm32"))]
type StoredGitHubUserToken = (String, Option<String>, Option<i64>, Option<i64>);

#[cfg(not(target_arch = "wasm32"))]
impl GitHubUserTokenResponse {
	fn into_token(self) -> Result<GitHubUserToken, server_fn::ServerFnError> {
		let Some(access_token) = self.access_token.filter(|token| !token.is_empty()) else {
			let message = match (self.error, self.error_description) {
				(Some(error), Some(description)) => {
					format!("GitHub rejected the sign-in: {description} ({error})")
				}
				(Some(error), None) => format!("GitHub rejected the sign-in: {error}"),
				(None, _) => "GitHub did not return an access token".to_owned(),
			};
			return Err(server_fn::ServerFnError::new(message));
		};
		let now = chrono::Utc::now().timestamp();
		let access_token_expires_at = self.expires_in.map(|seconds| now + seconds);
		let refresh_token = self.refresh_token.filter(|token| !token.is_empty());
		let refresh_token_expires_at = self.refresh_token_expires_in.map(|seconds| now + seconds);

		if access_token_expires_at.is_some()
			&& (refresh_token.is_none() || refresh_token_expires_at.is_none())
		{
			return Err(server_fn::ServerFnError::new(
				"GitHub returned an expiring token without refresh credentials",
			));
		}

		Ok(GitHubUserToken {
			access_token,
			access_token_expires_at,
			refresh_token,
			refresh_token_expires_at,
		})
	}
}

#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "auth")
)]
#[server(endpoint = "get_session")]
pub async fn get_session() -> Result<Option<SessionUser>, server_fn::ServerFnError> {
	let principal = super::principal().await?;

	match principal {
		// A forged or expired cookie is an error; no credentials and a stale
		// session read the same: not signed in, never an error page.
		monochange_app_api::sessions::Principal::Anonymous
		| monochange_app_api::sessions::Principal::Stale => Ok(None),
		monochange_app_api::sessions::Principal::Invalid => {
			Err(server_fn::ServerFnError::new("Invalid session"))
		}
		_ => Ok(principal.session_user()),
	}
}

/// Start signing in with GitHub: the authorization URL to send the visitor to,
/// and the `Set-Cookie` value that ties GitHub's answer to this browser.
/// Sign-in returns to `next` afterwards when it is a path on this site, and to
/// the dashboard otherwise.
#[cfg(not(target_arch = "wasm32"))]
pub fn begin_sign_in(
	state: &monochange_app_api::AppState,
	next: Option<&str>,
) -> Result<(String, String), Box<dyn std::error::Error + Send + Sync>> {
	let pending = match next {
		Some(next) => monochange_app_api::oauth::login_state_returning(&state.jwt_secret, next),
		None => monochange_app_api::oauth::login_state(&state.jwt_secret),
	}?;
	let mut url = url::Url::parse(&format!(
		"{}/login/oauth/authorize",
		state.github_oauth_origin.trim_end_matches('/'),
	))?;
	{
		let mut query = url.query_pairs_mut();
		query
			.append_pair("client_id", &state.github_client_id)
			.append_pair("redirect_uri", &state.github_callback_url)
			.append_pair("state", &pending.state);

		if let Some(challenge) = pending.code_challenge {
			query
				.append_pair("code_challenge", &challenge)
				.append_pair("code_challenge_method", "S256");
		}
	}

	Ok((url.into(), pending.cookie.encoded().to_string()))
}

// Leptos server functions must be async.
#[allow(clippy::unused_async)]
/// The GitHub authorization URL. Sign-in returns to `next` afterwards when it
/// is a path on this site, and to the dashboard otherwise.
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "auth")
)]
#[server(endpoint = "get_login_url")]
pub async fn get_login_url(next: Option<String>) -> Result<String, server_fn::ServerFnError> {
	use std::sync::Arc;

	use leptos_axum::ResponseOptions;

	let state: Arc<monochange_app_api::AppState> = expect_context();
	let (url, cookie) = begin_sign_in(&state, next.as_deref())
		.map_err(|error| server_fn::ServerFnError::new(format!("OAuth sign-in: {error}")))?;
	let resp = expect_context::<ResponseOptions>();
	resp.append_header(
		axum::http::header::SET_COOKIE,
		axum::http::HeaderValue::from_str(&cookie)
			.map_err(|error| server_fn::ServerFnError::new(format!("Cookie: {error}")))?,
	);

	Ok(url)
}

#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "auth")
)]
#[server(endpoint = "exchange_code")]
pub async fn exchange_code(
	code: String,
	state_param: String,
) -> Result<SessionUser, server_fn::ServerFnError> {
	use std::sync::Arc;

	use axum_extra::extract::cookie::CookieJar;
	use leptos_axum::ResponseOptions;
	use leptos_axum::extract;

	let state: Arc<monochange_app_api::AppState> = expect_context();
	let jar: CookieJar = extract().await?;
	let verified =
		monochange_app_api::oauth::verify_login_state(&state.jwt_secret, &jar, &state_param)
			.map_err(|_| server_fn::ServerFnError::new("Invalid or expired OAuth state"))?;
	let _exchange_slot = state
		.oauth_exchange_slots
		.try_acquire()
		.map_err(|_| server_fn::ServerFnError::new("Sign-in is busy. Try again shortly."))?;
	let consumed =
		monochange_app_db::oauth::consume_state(&state.db, &state_param, verified.expires_at)
			.await
			.map_err(|error| {
				tracing::error!(error = %monochange_app_db::describe(&error), "failed to consume OAuth state");
				server_fn::ServerFnError::new(
					"Sign-in is temporarily unavailable. Try again shortly.",
				)
			})?;

	if !consumed {
		return Err(server_fn::ServerFnError::new(
			"Invalid or expired OAuth state",
		));
	}

	let return_to = verified
		.return_to
		.unwrap_or_else(|| "/dashboard".to_owned());
	let resp = expect_context::<ResponseOptions>();
	let cookie = monochange_app_api::oauth::clear_login_state();
	resp.append_header(
		axum::http::header::SET_COOKIE,
		axum::http::HeaderValue::from_str(&cookie.encoded().to_string())
			.map_err(|error| server_fn::ServerFnError::new(format!("Cookie: {error}")))?,
	);

	let mut token_form = vec![
		("client_id", state.github_client_id.clone()),
		("client_secret", state.github_client_secret.clone()),
		("code", code),
		("redirect_uri", state.github_callback_url.clone()),
	];

	if let Some(verifier) = verified.code_verifier {
		token_form.push(("code_verifier", verifier));
	}

	let token_response = state
		.http
		.post(format!(
			"{}/login/oauth/access_token",
			state.github_oauth_origin.trim_end_matches('/'),
		))
		.header("Accept", "application/json")
		.form(&token_form)
		.timeout(std::time::Duration::from_secs(10))
		.send()
		.await
		.map_err(|e| server_fn::ServerFnError::new(format!("Token: {e}")))?;
	let token_response = read_token_response(token_response).await?;

	let gh_user: serde_json::Value = state
		.http
		.get(format!("{}/user", state.github_api_origin))
		.header(
			"Authorization",
			format!("Bearer {}", token_response.access_token),
		)
		.header("User-Agent", "monochange-app")
		.send()
		.await
		.map_err(|e| server_fn::ServerFnError::new(format!("User: {e}")))?
		.json()
		.await
		.map_err(|e| server_fn::ServerFnError::new(format!("Parse: {e}")))?;

	let github_id = gh_user["id"]
		.as_i64()
		.filter(|id| *id > 0)
		.ok_or_else(|| server_fn::ServerFnError::new("Invalid GitHub user"))?;
	let login = gh_user["login"]
		.as_str()
		.filter(|login| !login.is_empty())
		.ok_or_else(|| server_fn::ServerFnError::new("Invalid GitHub user"))?
		.to_string();
	let avatar = gh_user["avatar_url"].as_str().map(String::from);

	// OAuth and installation webhooks can arrive together for the same user.
	let (user_id, plan_tier, session_epoch): (i32, String, i64) = monochange_app_db::sql::query(
		"INSERT INTO users (
			github_id, github_login, github_avatar_url, github_access_token,
			github_refresh_token, github_access_token_expires_at,
			github_refresh_token_expires_at
		 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(github_id) DO UPDATE SET
		 github_login = excluded.github_login, github_avatar_url = excluded.github_avatar_url,
		 github_access_token = excluded.github_access_token,
		 github_refresh_token = excluded.github_refresh_token,
		 github_access_token_expires_at = excluded.github_access_token_expires_at,
		 github_refresh_token_expires_at = excluded.github_refresh_token_expires_at,
		 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') RETURNING id, plan_tier, session_epoch",
	)
	.bind(github_id)
	.bind(&login)
	.bind(&avatar)
	.bind(state.token_vault.seal(&token_response.access_token))
	.bind(
		token_response
			.refresh_token
			.as_ref()
			.map(|token| state.token_vault.seal(token)),
	)
	.bind(token_response.access_token_expires_at)
	.bind(token_response.refresh_token_expires_at)
	.one(&state.db)
	.await
	.map_err(|error| database_error("Save user", &error))?;

	// JWT
	let token = monochange_app_api::create_token(
		&state.jwt_secret,
		user_id,
		github_id,
		&login,
		session_epoch,
	)
	.map_err(|e| server_fn::ServerFnError::new(format!("JWT: {e}")))?;

	// Cookie
	let cookie = monochange_app_api::oauth::session_cookie(token);

	resp.append_header(
		axum::http::header::SET_COOKIE,
		axum::http::HeaderValue::from_str(&cookie.encoded().to_string())
			.map_err(|error| server_fn::ServerFnError::new(format!("Cookie: {error}")))?,
	);

	leptos_axum::redirect(&return_to, false);
	Ok(SessionUser {
		github_id,
		github_login: login,
		github_avatar_url: avatar,
		plan_tier,
	})
}

/// Logs what the database reported, and tells the caller only which step failed.
#[cfg(not(target_arch = "wasm32"))]
fn database_error(step: &str, error: &monochange_app_db::DbError) -> server_fn::ServerFnError {
	tracing::error!(error = %monochange_app_db::describe(error), step, "sign-in database error");
	server_fn::ServerFnError::new(format!("{step}: {error}"))
}

#[cfg(not(target_arch = "wasm32"))]
async fn read_stored_github_token(
	state: &monochange_app_api::AppState,
	user_id: i32,
) -> Result<(String, Option<String>, Option<i64>, Option<i64>), server_fn::ServerFnError> {
	let stored: Option<StoredGitHubUserToken> = monochange_app_db::sql::query(
		"SELECT github_access_token, github_refresh_token,
		        github_access_token_expires_at, github_refresh_token_expires_at
		 FROM users WHERE id = ?1",
	)
	.bind(user_id)
	.first(&state.db)
	.await
	.map_err(|error| database_error("DB", &error))?;
	let Some((stored_access_token, stored_refresh_token, access_expires_at, refresh_expires_at)) =
		stored
	else {
		return Err(server_fn::ServerFnError::new("Invalid session"));
	};

	// Rows written before token sealing existed still hold plaintext values;
	// the vault passes those through, and the next refresh writes sealed ones.
	let access_token = state
		.token_vault
		.open(&stored_access_token)
		.map_err(|error| {
			tracing::warn!(%error, "stored GitHub access token could not be unsealed");
			server_fn::ServerFnError::new("please sign in again to verify organization access")
		})?;
	let refresh_token = stored_refresh_token
		.map(|token| state.token_vault.open(&token))
		.transpose()
		.map_err(|error| {
			tracing::warn!(%error, "stored GitHub refresh token could not be unsealed");
			server_fn::ServerFnError::new("please sign in again to verify organization access")
		})?;

	if access_token.trim().is_empty() {
		return Err(server_fn::ServerFnError::new(
			"please sign in again to verify organization access",
		));
	}

	Ok((
		access_token,
		refresh_token,
		access_expires_at,
		refresh_expires_at,
	))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn github_user_access_token(
	state: &monochange_app_api::AppState,
	user_id: i32,
) -> Result<String, server_fn::ServerFnError> {
	// Fast path: check token freshness without serializing all users behind the
	// global refresh mutex.
	let (access_token, _, access_expires_at, _) = read_stored_github_token(state, user_id).await?;
	let now = chrono::Utc::now().timestamp();
	if access_expires_at.is_none_or(|expires_at| expires_at > now + 60) {
		return Ok(access_token);
	}

	// Slow path: serialize refresh-token rotation and re-read in case another
	// request already rotated this user's token while we waited for the lock.
	let _refresh_guard = state.github_token_refresh_lock.lock().await;
	let (access_token, refresh_token, access_expires_at, refresh_expires_at) =
		read_stored_github_token(state, user_id).await?;
	let now = chrono::Utc::now().timestamp();
	if access_expires_at.is_none_or(|expires_at| expires_at > now + 60) {
		return Ok(access_token);
	}

	let refresh_token = refresh_token
		.filter(|token| !token.is_empty())
		.filter(|_| refresh_expires_at.is_some_and(|expires_at| expires_at > now + 60))
		.ok_or_else(|| {
			server_fn::ServerFnError::new("please sign in again to verify organization access")
		})?;
	let token_form = [
		("client_id", state.github_client_id.clone()),
		("client_secret", state.github_client_secret.clone()),
		("grant_type", "refresh_token".to_string()),
		("refresh_token", refresh_token),
	];
	let refreshed = state
		.http
		.post(format!(
			"{}/login/oauth/access_token",
			state.github_oauth_origin.trim_end_matches('/'),
		))
		.header("Accept", "application/json")
		.form(&token_form)
		.send()
		.await
		.map_err(|error| {
			tracing::warn!(%error, "GitHub user token refresh failed");
			server_fn::ServerFnError::new("please sign in again to verify organization access")
		})?;
	let refreshed = read_token_response(refreshed).await.map_err(|error| {
		tracing::warn!(%error, "GitHub user token refresh response was invalid");
		server_fn::ServerFnError::new("please sign in again to verify organization access")
	})?;

	monochange_app_db::sql::query(
		"UPDATE users SET github_access_token = ?1, github_refresh_token = ?2,
		 github_access_token_expires_at = ?3, github_refresh_token_expires_at = ?4,
		 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?5",
	)
	.bind(state.token_vault.seal(&refreshed.access_token))
	.bind(
		refreshed
			.refresh_token
			.as_ref()
			.map(|token| state.token_vault.seal(token)),
	)
	.bind(refreshed.access_token_expires_at)
	.bind(refreshed.refresh_token_expires_at)
	.bind(user_id)
	.execute(&state.db)
	.await
	.map_err(|error| database_error("Save user token", &error))?;

	Ok(refreshed.access_token)
}

// Leptos server functions must be async.
#[allow(clippy::unused_async)]
#[cfg_attr(
	not(target_arch = "wasm32"),
	monochange_rpc_macros::api(crate = "leptoskit_rpc", tag = "auth")
)]
#[server(endpoint = "logout")]
pub async fn logout() -> Result<(), server_fn::ServerFnError> {
	use leptos_axum::ResponseOptions;

	let resp = expect_context::<ResponseOptions>();
	let cookie = monochange_app_api::oauth::session_cookie(String::new());

	resp.append_header(
		axum::http::header::SET_COOKIE,
		axum::http::HeaderValue::from_str(&cookie.encoded().to_string())
			.map_err(|error| server_fn::ServerFnError::new(format!("Cookie: {error}")))?,
	);

	leptos_axum::redirect("/", false);
	Ok(())
}
