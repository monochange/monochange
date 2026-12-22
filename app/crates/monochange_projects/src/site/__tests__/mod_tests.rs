// Tokio's test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use axum::body::to_bytes;
use axum::http::Request;
use monochange_app_api::sessions::BrowserPrincipal;
use monochange_app_api::sessions::ClientPrincipal;

use super::*;

const SHELL: Shell = Shell {
	theme_script: "theme()",
	page_script: "behave()",
	workspace_script: "improve()",
	website_version: "1.2.3",
};

pub(crate) fn user(avatar: Option<&str>) -> SessionUser {
	SessionUser {
		github_id: 101,
		github_login: "octo-cat".to_owned(),
		github_avatar_url: avatar.map(str::to_owned),
		plan_tier: "free".to_owned(),
	}
}

pub(crate) fn visit(uri: &str, account: Account) -> Visit {
	Visit {
		uri: uri.parse().unwrap(),
		account,
		user_id: None,
		asset_root: AssetRoot::default(),
	}
}

async fn visit_from(principal: Option<Principal>) -> Visit {
	let (mut parts, ()) = Request::builder()
		.uri("/install?next=%2Fp%2Facme&next=second&empty")
		.body(())
		.unwrap()
		.into_parts();

	if let Some(principal) = principal {
		parts.extensions.insert(principal);
	}

	let Ok(visit) = Visit::from_request_parts(&mut parts, &()).await;
	visit
}

#[tokio::test]
async fn a_visit_reads_the_resolved_session() {
	assert_eq!(visit_from(None).await.account, Account::SignedOut);
	assert_eq!(
		visit_from(Some(Principal::Anonymous)).await.account,
		Account::SignedOut
	);
	assert_eq!(
		visit_from(Some(Principal::Stale)).await.account,
		Account::SignedOut
	);
	assert_eq!(
		visit_from(Some(Principal::Invalid)).await.account,
		Account::Unverified
	);
}

#[tokio::test]
async fn only_a_browser_session_manages_an_account() {
	let browser = Principal::Browser(BrowserPrincipal {
		user_id: 7,
		github_id: 101,
		github_login: "octo-cat".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		epoch: 0,
	});
	let client = Principal::Client(ClientPrincipal {
		session_id: "mcs_device".to_owned(),
		user_id: 7,
		github_id: 101,
		github_login: "octo-cat".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		client: monochange_shared::ClientKind::Native,
		epoch: 0,
	});

	assert_eq!(visit_from(Some(browser)).await.user_id, Some(7));
	assert_eq!(visit_from(Some(client)).await.user_id, None);
	assert_eq!(visit_from(Some(Principal::Stale)).await.user_id, None);
}

#[tokio::test]
async fn a_visit_decodes_its_query() {
	let visit = visit_from(None).await;

	assert_eq!(visit.path(), "/install");
	assert_eq!(visit.query("next").as_deref(), Some("/p/acme"));
	assert_eq!(visit.query("empty").as_deref(), Some(""));
	assert_eq!(visit.query("missing"), None);
	assert_eq!(self::visit("/", Account::SignedOut).query("next"), None);
}

#[test]
fn a_document_paints_before_its_script_runs() {
	let html = Page::new("Fish & chips", html::p().text("Served."))
		.describe("Hot \"now\"")
		.document(&SHELL, &visit("/menu?day=friday", Account::SignedOut));
	let position = |needle: &str| {
		html.find(needle)
			.unwrap_or_else(|| panic!("{needle}: {html}"))
	};

	assert!(html.starts_with("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">"));
	assert!(position("<script>theme()</script>") < position("rel=\"stylesheet\""));
	assert!(position("rel=\"stylesheet\"") < position("rel=\"preload\""));
	assert!(html.contains("<title>Fish &amp; chips</title>"), "{html}");
	assert!(
		html.contains("<meta name=\"description\" content=\"Hot &quot;now&quot;\">"),
		"{html}"
	);
	assert!(
		html.contains("<meta property=\"og:description\" content=\"Hot &quot;now&quot;\">"),
		"{html}"
	);
	assert!(
		html.contains("<link rel=\"canonical\" href=\"https://monochange.dev/menu\">"),
		"{html}"
	);
	assert!(
		html.contains("<script data-public-ssr=\"true\">behave()</script></head>"),
		"{html}"
	);
	assert!(
		html.contains("<main id=\"main-content\" class=\"min-h-screen\"><p>Served.</p></main>"),
		"{html}"
	);
}

#[tokio::test]
async fn a_document_names_its_assets_below_the_root_of_the_router() {
	let (mut parts, ()) = Request::new(()).into_parts();
	let Ok(plain) = Visit::from_request_parts(&mut parts, &()).await;
	parts.extensions.insert(AssetRoot::new("/assets/0f1e"));
	let Ok(versioned) = Visit::from_request_parts(&mut parts, &()).await;
	let document = |visit: &Visit| Page::new("Menu", html::p()).document(&SHELL, visit);

	assert!(document(&plain).contains("href=\"/pkg/site/monochange_app.css\""));
	assert!(document(&versioned).contains("href=\"/assets/0f1e/pkg/site/monochange_app.css\""));
}

#[test]
fn only_a_workspace_page_carries_the_workspace_script() {
	let visit = visit("/dashboard", Account::SignedOut);
	let plain = Page::new("Plain", html::p()).document(&SHELL, &visit);
	let workspace = Page::new("Workspace", html::p())
		.workspace()
		.document(&SHELL, &visit);

	assert!(!plain.contains("improve()"), "{plain}");
	assert!(workspace.contains(">improve()</script>"), "{workspace}");
}

#[test]
fn a_page_without_a_description_leaves_the_tags_out() {
	let html = Page::new("Bare", html::p()).document(&SHELL, &visit("/bare", Account::SignedOut));

	assert!(!html.contains("name=\"description\""), "{html}");
	assert!(!html.contains("og:description"), "{html}");
}

#[tokio::test]
async fn a_page_answers_with_its_status() {
	let response = Page::new("Gone", html::p().text("Gone."))
		.status(StatusCode::GONE)
		.respond(&SHELL, &visit("/gone", Account::SignedOut));

	assert_eq!(response.status(), StatusCode::GONE);
	assert_eq!(
		response.headers()["content-type"],
		"text/html; charset=utf-8"
	);
	let body = to_bytes(response.into_body(), 100_000).await.unwrap();
	assert!(String::from_utf8_lossy(&body).contains("<p>Gone.</p>"));
}
