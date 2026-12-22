//! Coming back from GitHub: a finished sign-in continues where it started, and
//! a failed one says why.

#![allow(clippy::disallowed_methods)]

use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::COOKIE;
use axum::http::header::LOCATION;
use axum::http::header::SET_COOKIE;
use httpmock::Method::GET;
use httpmock::Method::POST;
use httpmock::MockServer;
use rstest::rstest;
use tower::ServiceExt;

use super::*;
use crate::site::tests::open;
use crate::site::tests::workspace_state;

/// What `path` answers to the browser that holds the pending sign-in `cookie`.
async fn come_back(state: &Arc<AppState>, path: &str, cookie: &str) -> Response {
	let request = Request::builder()
		.uri(path)
		.header(COOKIE, cookie)
		.body(Body::empty())
		.unwrap();

	crate::site::router(state).oneshot(request).await.unwrap()
}

/// The `Set-Cookie` values of `response`.
fn cookies(response: &Response) -> Vec<&str> {
	response
		.headers()
		.get_all(SET_COOKIE)
		.iter()
		.map(|value| value.to_str().unwrap())
		.collect()
}

async fn html(response: Response) -> String {
	let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();

	String::from_utf8(bytes.to_vec()).unwrap()
}

/// A deployment whose sign-in goes to `github`.
async fn signing_in(github: &MockServer) -> Arc<AppState> {
	let mut state = (*workspace_state(None).await).clone();
	state.github_oauth_origin = github.base_url();
	state.github_api_origin = github.base_url();

	Arc::new(state)
}

#[rstest]
#[case(None, "/dashboard")]
#[case(Some("/p/acme/web"), "/p/acme/web")]
#[tokio::test]
async fn a_finished_sign_in_continues_where_it_started(
	#[case] next: Option<&str>,
	#[case] expected: &str,
) {
	let github = MockServer::start_async().await;
	github
		.mock_async(|when, then| {
			when.method(POST).path("/login/oauth/access_token");
			then.json_body(serde_json::json!({"access_token": "new-access"}));
		})
		.await;
	github
		.mock_async(|when, then| {
			when.method(GET).path("/user");
			then.json_body(serde_json::json!({"id": 101, "login": "alice", "avatar_url": null}));
		})
		.await;
	let state = signing_in(&github).await;
	let pending = match next {
		Some(next) => oauth::login_state_returning(&state.jwt_secret, next),
		None => oauth::login_state(&state.jwt_secret),
	}
	.unwrap();
	let path = format!("/auth/callback?code=good&state={}", pending.state);
	let response = come_back(&state, &path, &pending.cookie.to_string()).await;

	assert_eq!(response.status(), StatusCode::SEE_OTHER);
	assert_eq!(response.headers()[LOCATION], expected);
	let cookies = cookies(&response);
	assert!(
		cookies.iter().any(|cookie| {
			cookie.starts_with(oauth::OAUTH_COOKIE_NAME) && cookie.contains("Max-Age=0")
		}),
		"{cookies:?}"
	);
	assert!(
		cookies.iter().any(|cookie| {
			cookie.starts_with(oauth::SESSION_COOKIE_NAME) && !cookie.contains("Max-Age=0")
		}),
		"{cookies:?}"
	);
}

#[tokio::test]
async fn a_code_that_github_rejects_spends_the_sign_in() {
	let github = MockServer::start_async().await;
	github
		.mock_async(|when, then| {
			when.method(POST).path("/login/oauth/access_token");
			then.json_body(serde_json::json!({
				"error": "bad_verification_code",
				"error_description": "The code is <expired>.",
			}));
		})
		.await;
	let state = signing_in(&github).await;
	let pending = oauth::login_state(&state.jwt_secret).unwrap();
	let path = format!("/auth/callback?code=old&state={}", pending.state);
	let response = come_back(&state, &path, &pending.cookie.to_string()).await;
	let cookies = cookies(&response);

	assert_eq!(cookies.len(), 1, "{cookies:?}");
	assert!(cookies[0].starts_with(oauth::OAUTH_COOKIE_NAME));
	assert!(cookies[0].contains("Max-Age=0"), "{cookies:?}");
	let html = html(response).await;
	assert!(html.contains("Sign-in didn't finish."), "{html}");
	assert!(html.contains("The code is &lt;expired&gt;."), "{html}");
	assert!(
		html.contains("<a href=\"/login\" class=\"button button-brand\">Try again</a>"),
		"{html}"
	);
}

#[rstest]
#[case("/auth/callback", "No authorization code received")]
#[case("/auth/callback?code=&state=any", "No authorization code received")]
#[case("/auth/callback?code=stolen", "Invalid or expired OAuth state")]
#[case(
	"/auth/callback?code=stolen&state=another",
	"Invalid or expired OAuth state"
)]
#[tokio::test]
async fn a_visit_without_a_pending_sign_in_says_why(#[case] path: &str, #[case] reason: &str) {
	let state = workspace_state(None).await;
	let page = open(
		&state,
		path,
		monochange_app_api::sessions::Principal::Anonymous,
	)
	.await;

	assert!(page.html.contains(reason), "{}", page.html);
	assert!(!page.headers.contains_key(SET_COOKIE));
	assert!(page.html.contains("<title>Signing in — monochange</title>"));
}
