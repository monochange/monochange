//! The public pages through their router, as visitors reach them.

#![allow(clippy::disallowed_methods)]

use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use monochange_app_api::AppSecrets;
use monochange_app_api::sessions::Principal;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use monochange_shared::routing::is_public_ssr_path;
use rstest::rstest;
use tower::ServiceExt;

use super::*;

/// `page` as the document a signed-out visitor receives at `path`.
pub(crate) fn document(page: Page, path: &str) -> String {
	page.document(
		&shell(),
		&Visit {
			uri: path.parse().unwrap(),
			account: Account::SignedOut,
			asset_root: monochange_projects::site::AssetRoot::default(),
		},
	)
}

async fn state(oauth_origin: &str) -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "site-test-signing-key",
		"token_encryption_key": "site-test-token-encryption-key",
		"github_client_id": "site-test-client",
		"github_client_secret": "site-test-client-secret"
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_oauth_origin = oauth_origin.to_owned();
	Arc::new(state)
}

async fn get(path: &str, principal: Option<Principal>) -> (axum::http::response::Parts, String) {
	let mut request = Request::builder().uri(path).body(Body::empty()).unwrap();

	if let Some(principal) = principal {
		request.extensions_mut().insert(principal);
	}

	let response = router(&state("https://github.test").await)
		.oneshot(request)
		.await
		.unwrap();
	let (parts, body) = response.into_parts();
	let bytes = to_bytes(body, 4_000_000).await.unwrap();
	(parts, String::from_utf8(bytes.to_vec()).unwrap())
}

#[rstest]
#[case("/", "<title>monochange — Release planning for monorepos</title>")]
#[case("/install", "<title>Install — monochange</title>")]
#[case("/pricing", "<title>It's free — monochange</title>")]
#[case("/changelog", "<title>What's new — monochange</title>")]
#[case("/login", "<title>Sign in — monochange</title>")]
#[case("/book/guide/02-setup", " — monochange docs</title>")]
#[tokio::test]
async fn every_public_page_is_one_document_without_wasm(#[case] path: &str, #[case] title: &str) {
	let (parts, html) = get(path, None).await;

	assert_eq!(parts.status, StatusCode::OK);
	assert!(html.contains(title), "{html}");
	assert!(html.contains(&format!(
		"<link rel=\"canonical\" href=\"https://monochange.dev{path}\">"
	)));
	assert!(html.contains("<meta name=\"description\""), "{html}");
	assert!(html.ends_with("</html>"), "{html}");
	assert!(!html.contains(".wasm"), "{html}");
	assert!(!html.contains("modulepreload"), "{html}");
}

#[tokio::test]
async fn every_public_route_of_the_generated_map_has_its_page() {
	for path in crate::typed_routes::http_paths() {
		let (parts, _) = get(&path.replace("{*chapter}", "guide/02-setup"), None).await;
		let expected = if is_public_ssr_path(&path) {
			StatusCode::OK
		} else {
			StatusCode::NOT_FOUND
		};

		assert_eq!(parts.status, expected, "{path}");
	}
}

#[rstest]
#[case("/install/", "/install")]
#[case("/login/?next=%2Fprojects", "/login?next=%2Fprojects")]
#[case("/book/", "/book")]
#[tokio::test]
async fn a_trailing_slash_redirects_to_the_page(#[case] path: &str, #[case] page: &str) {
	let (parts, _) = get(path, None).await;

	assert_eq!(parts.status, StatusCode::PERMANENT_REDIRECT);
	assert_eq!(parts.headers[LOCATION], page);
}

#[tokio::test]
async fn sign_in_sets_its_cookie_with_the_page() {
	let (parts, html) = get("/login?next=%2Fp%2Facme%2Fweb", None).await;
	let cookie = parts.headers[SET_COOKIE].to_str().unwrap();

	assert!(cookie.starts_with(monochange_app_api::oauth::OAUTH_COOKIE_NAME));
	assert!(
		html.contains(
			"href=\"https://github.test/login/oauth/authorize?client_id=site-test-client&amp;"
		),
		"{html}"
	);
	assert!(html.contains("Your voice,"), "{html}");
}

#[tokio::test]
async fn sign_in_says_when_github_is_not_available() {
	let response = router(&state("not an address").await)
		.oneshot(
			Request::builder()
				.uri("/login")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();

	assert_eq!(response.status(), StatusCode::OK);
	assert!(!response.headers().contains_key(SET_COOKIE));
	let html = to_bytes(response.into_body(), 1_000_000).await.unwrap();
	assert!(String::from_utf8_lossy(&html).contains("GitHub sign-in is unavailable right now."));
}

#[tokio::test]
async fn an_unknown_chapter_is_not_found() {
	let (parts, html) = get("/book/no-such-chapter", None).await;

	assert_eq!(parts.status, StatusCode::NOT_FOUND);
	assert!(html.contains("Chapter not found"), "{html}");
}

#[tokio::test]
async fn an_invalid_session_offers_to_sign_in_again() {
	let (_, html) = get("/pricing", Some(Principal::Invalid)).await;
	assert!(html.contains(">Sign in again</a>"), "{html}");
	let (_, html) = get("/pricing", Some(Principal::Stale)).await;
	assert!(html.contains(">Sign in</a>"), "{html}");
}
