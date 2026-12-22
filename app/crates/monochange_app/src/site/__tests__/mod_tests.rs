//! The pages through their router, as visitors reach them, and what the tests
//! of the workspace pages share.

#![allow(clippy::disallowed_methods)]

use axum::body::Body;
use axum::body::to_bytes;
use axum::http::HeaderMap;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::http::header::LOCATION;
use axum::http::header::ORIGIN;
use httpmock::MockServer;
use monochange_app_api::AppSecrets;
use monochange_app_api::feedback;
use monochange_app_api::sessions::Principal;
use monochange_app_feedback::FeedbackKind;
use monochange_app_feedback::FeedbackService;
use monochange_app_feedback::FeedbackSubmission;
use monochange_app_feedback::RuleBasedTriage;
use monochange_app_feedback::ServiceError;
use monochange_app_feedback::SubmitterIdentity;
use monochange_projects::site::Account;
use monochange_projects::site::Page;
use rstest::rstest;
use tower::ServiceExt;

use super::*;
use crate::server_fns::organizations;
use crate::server_fns::organizations::ProjectForm;
pub(crate) use crate::tests::SITE;
pub(crate) use crate::tests::break_table;
pub(crate) use crate::tests::browser;
pub(crate) use crate::tests::connect;
pub(crate) use crate::tests::owns;
pub(crate) use crate::tests::workspace_state;

/// `page` as the document a signed-out visitor receives at `path`.
pub(crate) fn document(page: Page, path: &str) -> String {
	page.document(
		&shell(),
		&Visit {
			uri: path.parse().unwrap(),
			account: Account::SignedOut,
			user_id: None,
			asset_root: monochange_projects::site::AssetRoot::default(),
		},
	)
}

/// A deployment where alice maintains the project `pocketbook`, which brings
/// both of her repositories together.
pub(crate) async fn project_state(github: Option<&MockServer>) -> Arc<AppState> {
	let state = workspace_state(github).await;
	connect(&state, 11, "alice", "User").await;
	let form = ProjectForm {
		name: "Pocketbook".to_owned(),
		description: "Invoicing".to_owned(),
		repositories: vec!["alice/one".to_owned(), "alice/two".to_owned()],
	};
	organizations::create_project(&state, 1, "alice", &form)
		.await
		.unwrap();

	state
}

/// Files feedback on alice's project from outside the site, and returns its id.
pub(crate) async fn receive(state: &AppState, kind: FeedbackKind, description: &str) -> String {
	change_feedback(state, |service| {
		service.receive(FeedbackSubmission {
			kind,
			description: description.to_owned(),
			page: None,
			attachments: Vec::new(),
			submitter: SubmitterIdentity {
				anonymous_id: "v-1".to_owned(),
				email: None,
			},
			app_slug: feedback::PORTAL_APP.to_owned(),
		})
	})
	.await
	.id
}

/// Changes the feedback of alice's project directly.
pub(crate) async fn change_feedback<R>(
	state: &AppState,
	change: impl FnMut(&mut FeedbackService<RuleBasedTriage>) -> Result<R, ServiceError>,
) -> R {
	let public = feedback::public_project(state, "alice", "pocketbook")
		.await
		.unwrap()
		.unwrap();

	feedback::update(state, &public.scope, change)
		.await
		.unwrap()
}

/// Saves a key of alice's and returns its id.
pub(crate) async fn save_key(state: &AppState, label: &str) -> i32 {
	let input = crate::server_fns::model_keys::ModelKeyInput {
		label: label.to_owned(),
		provider: "openrouter".to_owned(),
		base_url: String::new(),
		model: "vendor/model".to_owned(),
		api_key: "test-only-key-1234".to_owned(),
	};

	crate::server_fns::model_keys::create_user_model_key(state, 1, &input)
		.await
		.unwrap()
		.id
}

/// What a page or a form answered.
pub(crate) struct Answer {
	pub(crate) status: StatusCode,
	pub(crate) headers: HeaderMap,
	pub(crate) html: String,
}

impl Answer {
	/// Where it redirects to.
	pub(crate) fn location(&self) -> &str {
		self.headers[LOCATION].to_str().unwrap()
	}

	/// The markup of the element that `start` opens, up to `end`.
	pub(crate) fn part(&self, start: &str, end: &str) -> &str {
		let (_, rest) = self.html.split_once(start).expect(&self.html);

		rest.split_once(end).expect(rest).0
	}
}

async fn answer(state: &Arc<AppState>, mut request: Request<Body>, who: Principal) -> Answer {
	request.extensions_mut().insert(who);
	let response = router(state).oneshot(request).await.unwrap();
	let (parts, body) = response.into_parts();
	let bytes = to_bytes(body, 4_000_000).await.unwrap();

	Answer {
		status: parts.status,
		headers: parts.headers,
		html: String::from_utf8(bytes.to_vec()).unwrap(),
	}
}

/// `path` as `who` sees it.
pub(crate) async fn open(state: &Arc<AppState>, path: &str, who: Principal) -> Answer {
	let request = Request::builder().uri(path).body(Body::empty()).unwrap();

	answer(state, request, who).await
}

/// What a form with `fields` answers when `who` submits it on `origin`.
pub(crate) async fn submit_from(
	state: &Arc<AppState>,
	origin: Option<&str>,
	path: &str,
	fields: &[(&str, &str)],
	who: Principal,
) -> Answer {
	let body = url::form_urlencoded::Serializer::new(String::new())
		.extend_pairs(fields)
		.finish();
	let mut request = Request::builder()
		.method("POST")
		.uri(path)
		.header(CONTENT_TYPE, "application/x-www-form-urlencoded");

	if let Some(origin) = origin {
		request = request.header(ORIGIN, origin);
	}

	answer(state, request.body(Body::from(body)).unwrap(), who).await
}

/// What a form with `fields` answers when `who` submits it on the site.
pub(crate) async fn submit(
	state: &Arc<AppState>,
	path: &str,
	fields: &[(&str, &str)],
	who: Principal,
) -> Answer {
	submit_from(state, Some(SITE), path, fields, who).await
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
async fn every_route_of_the_generated_map_has_its_page() {
	for path in crate::typed_routes::http_paths() {
		let (parts, _) = get(&path.replace("{*chapter}", "guide/02-setup"), None).await;

		assert_eq!(parts.status, StatusCode::OK, "{path}");
	}
}

#[rstest]
#[case("/install/", "/install")]
#[case("/login/?next=%2Fprojects", "/login?next=%2Fprojects")]
#[case("/book/", "/book")]
#[case("/dashboard/?q=web", "/dashboard?q=web")]
#[case("/account/", "/account")]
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

/// Every form that changes something, by its address.
#[rstest]
#[case("/account/keys")]
#[case("/account/keys/1/test")]
#[case("/account/keys/1/delete")]
#[case("/account/links/1/delete")]
#[case("/account/devices/any/revoke")]
#[case("/account/sign-out-everywhere")]
#[case("/connect/switch-account")]
#[case("/repositories/1/key")]
#[case("/repositories/1/keys")]
#[case("/repositories/release-cuts")]
#[tokio::test]
async fn a_form_on_another_site_is_refused(#[case] path: &str) {
	let state = workspace_state(None).await;

	for origin in [None, Some("https://evil.example")] {
		let answer = submit_from(&state, origin, path, &[], browser(1)).await;

		assert_eq!(answer.status, StatusCode::FORBIDDEN, "{origin:?}");
		assert_eq!(answer.html, "Cross-origin request rejected");
	}
}

/// The forms of a page that was open when its session ended.
#[rstest]
#[case("/account/keys/1/test", "/account")]
#[case("/account/keys/1/delete", "/account")]
#[case("/account/links/1/delete", "/account")]
#[case("/account/devices/any/revoke", "/account")]
#[case("/account/sign-out-everywhere", "/account")]
#[case("/repositories/1/key", "/dashboard")]
#[case("/repositories/1/keys", "/dashboard")]
#[case("/account/keys", "/account")]
#[case("/repositories/release-cuts", "/dashboard")]
#[tokio::test]
async fn a_form_without_a_session_leads_to_sign_in(#[case] path: &str, #[case] page: &str) {
	let state = workspace_state(None).await;
	let fields = [
		("model_key_id", "1"),
		("label", "Key"),
		("provider", "openrouter"),
		("model", "vendor/model"),
		("api_key", "test-only-key-1234"),
		("repository", "alice/one"),
	];
	let answer = submit(&state, path, &fields, Principal::Stale).await;

	assert_eq!(answer.status, StatusCode::SEE_OTHER);
	assert_eq!(
		answer.location(),
		format!("/login?next={}", page.replace('/', "%2F"))
	);
}
