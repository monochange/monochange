//! The production router renders every page as a plain document, keeps legacy
//! product redirects, and serves the operations next to them.

#![allow(clippy::disallowed_methods)]

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_db::sql;
use rstest::rstest;
use tower::ServiceExt;

async fn html(response: axum::response::Response) -> String {
	let bytes = tokio::time::timeout(
		Duration::from_secs(10),
		to_bytes(response.into_body(), 2_000_000),
	)
	.await
	.expect("SSR must finish its response stream")
	.unwrap();
	String::from_utf8(bytes.to_vec()).unwrap()
}

/// Minimal production state: an in-memory database and dummy test
/// credentials only; no secret access and no network calls.
async fn state() -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "router-test-signing-key",
		"token_encryption_key": "router-test-token-encryption-key",
		"github_client_id": "router-test-client",
		"github_client_secret": "router-test-client-secret"
	}))
	.unwrap();
	Arc::new(AppState::new(db, secrets).unwrap())
}

fn production_router(state: &Arc<AppState>) -> Router {
	router_serving(state, "../../target/site")
}

/// The production router over the built site at `site_root`, which is relative
/// to this crate.
fn router_serving(state: &Arc<AppState>, site_root: &str) -> Router {
	let site_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(site_root);
	let static_assets = crate::static_assets::StaticAssets::load(&site_root);
	let rate_limit = crate::rate_limit::RateLimit::new(
		crate::rate_limit::RateLimitConfig::default(),
		state.jwt_secret.clone(),
	);
	crate::router::build_router(state, rate_limit, Arc::new(static_assets))
}

async fn get(app: &Router, path: &str) -> (StatusCode, String) {
	let response = app
		.clone()
		.oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
		.await
		.unwrap();
	let status = response.status();
	(status, html(response).await)
}

#[tokio::test]
async fn every_page_is_a_document_that_needs_no_client_bundle() {
	let app = production_router(&state().await);

	for (path, expected) in [
		("/", StatusCode::OK),
		("/pricing", StatusCode::OK),
		("/dashboard", StatusCode::OK),
		("/projects", StatusCode::OK),
		("/p/acme/web", StatusCode::NOT_FOUND),
		("/no-such-page", StatusCode::NOT_FOUND),
		// More segments than any product page has.
		("/projects/acme/web/extra/segments", StatusCode::NOT_FOUND),
	] {
		let (status, page) = get(&app, path).await;
		assert_eq!(status, expected, "{path}: {page}");
		assert!(page.contains("data-public-ssr=\"true\""), "{path}: {page}");
		assert_eq!(
			page.matches("rel=\"stylesheet\"").count(),
			1,
			"{path}: {page}"
		);
		assert!(!page.contains(".wasm"), "{path}: {page}");
		assert!(!page.contains("modulepreload"), "{path}: {page}");
		assert!(page.contains("Main navigation"), "{path}: {page}");
		assert!(page.contains("<footer"), "{path}: {page}");

		// The stylesheet blocks the first paint, so a saved theme has to be
		// restored before it.
		let theme_script = page.find(crate::scripts::THEME_INIT).unwrap();
		let stylesheet = page.find("/pkg/site/monochange_app.css").unwrap();
		assert!(theme_script < stylesheet, "{path}: {page}");
	}
}

#[tokio::test]
async fn canonical_addresses_leave_the_query_out() {
	let app = production_router(&state().await);

	for (path, canonical) in [
		("/", "https://monochange.dev/"),
		(
			"/install?campaign=example",
			"https://monochange.dev/install",
		),
		("/projects?org=acme", "https://monochange.dev/projects"),
	] {
		let (_, page) = get(&app, path).await;
		assert!(page.contains("rel=\"canonical\""), "{path}: {page}");
		assert!(
			page.contains(&format!("href=\"{canonical}\"")),
			"{path}: {page}"
		);
		assert!(!page.contains(&format!("{canonical}?")), "{path}: {page}");
	}

	let (_, landing) = get(&app, "/").await;
	assert!(landing.contains("monochange — Release planning for monorepos"));
}

#[tokio::test]
async fn website_pages_name_the_versioned_stylesheet_of_a_built_site() {
	let site_root = "../../../fixtures/tests/app-built-site";
	let version = crate::static_assets::StaticAssets::load(
		&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(site_root),
	)
	.version()
	.unwrap();
	let app = router_serving(&state().await, site_root);
	let expected = format!(
		"rel=\"stylesheet\" href=\"{}/pkg/site/monochange_app.css\"",
		version.root()
	);

	for path in ["/", "/login", "/dashboard", "/projects"] {
		let (_, page) = get(&app, path).await;
		assert!(page.contains(&expected), "{path}: {page}");
		assert!(!page.contains("\"/pkg/"), "{path}: {page}");
	}
}

#[tokio::test]
async fn public_book_search_endpoint_returns_json_hits() {
	let app = production_router(&state().await);
	let response = app
		.oneshot(
			Request::builder()
				.method("POST")
				.uri("/api/search_book")
				.header("content-type", "application/x-www-form-urlencoded")
				.header("accept", "application/json")
				.body(Body::from("query=changeset"))
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(response.status(), StatusCode::OK);
	let body = html(response).await;
	let hits: Vec<monochange_shared::BookSearchHit> =
		serde_json::from_str(&body).expect("search_book must return JSON hits");
	assert!(!hits.is_empty(), "{body}");
}

#[tokio::test]
async fn legacy_dashboard_product_paths_permanently_redirect_to_projects() {
	let app = production_router(&state().await);
	let response = app
		.clone()
		.oneshot(
			Request::builder()
				.uri("/dashboard/acme/projects/web/feedback")
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
	assert_eq!(
		response.headers().get("location").unwrap(),
		"/projects/acme/projects/web/feedback"
	);
}

#[rstest]
#[case("www.monochange.dev", Some("https://monochange.dev/changelog?page=2"))]
#[case("app.monochange.dev", Some("https://monochange.dev/changelog?page=2"))]
#[case("monochange.dev", None)]
#[case("www.example.com", None)]
#[tokio::test]
async fn other_names_of_the_site_redirect_to_its_own_host(
	#[case] host: &str,
	#[case] expected: Option<&str>,
) {
	let app = production_router(&state().await);
	let request = Request::builder()
		.uri("/changelog?page=2")
		.header("host", host)
		.body(Body::empty())
		.unwrap();
	let response = app.oneshot(request).await.unwrap();
	let status = expected.map_or(StatusCode::OK, |_| StatusCode::PERMANENT_REDIRECT);

	assert_eq!(response.status(), status);
	assert_eq!(
		response
			.headers()
			.get("location")
			.map(|location| location.to_str().unwrap()),
		expected
	);
}

#[tokio::test]
async fn malformed_aliases_and_package_assets_do_not_enter_generated_routes() {
	let app = production_router(&state().await);

	for path in ["/%6cogin", "/./login", "/pkg/site/missing.js"] {
		let (status, body) = get(&app, path).await;
		assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
		assert!(
			body.contains("status-page"),
			"{path} must render the error page: {body}"
		);
		assert!(
			!body.contains("Chapter not found"),
			"{path} must not reach the generated book catch-all: {body}"
		);
	}
}

#[tokio::test]
async fn the_health_endpoint_reports_the_release_status() {
	let app = production_router(&state().await);
	let (status, health) = get(&app, "/health").await;
	assert_eq!(status, StatusCode::OK);
	assert!(health.contains("\"status\":\"ok\""), "{health}");
	assert!(health.contains("\"http\":\"up\""), "{health}");
}

#[tokio::test]
async fn cloud_mcp_requires_a_dedicated_grant() {
	let app = production_router(&state().await);
	let response = app
		.oneshot(
			Request::post("/mcp")
				.header("content-type", "application/json")
				.body(Body::from(
					r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
				))
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
	assert!(response.headers().contains_key("www-authenticate"));
}

async fn cloud_request(
	app: &Router,
	token: &str,
	method: &str,
	params: serde_json::Value,
) -> serde_json::Value {
	let response = app
		.clone()
		.oneshot(
			Request::post("/mcp")
				.header("content-type", "application/json")
				.header("accept", "application/json, text/event-stream")
				.header("mcp-protocol-version", "2025-11-25")
				.header("authorization", format!("Bearer {token}"))
				.body(Body::from(
					serde_json::json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
						.to_string(),
				))
				.unwrap(),
		)
		.await
		.unwrap();
	let status = response.status();
	let body = html(response).await;

	if status == StatusCode::UNAUTHORIZED {
		return serde_json::json!({"unauthorized":true});
	}

	assert_eq!(status, StatusCode::OK, "{body}");
	serde_json::from_str(&body).unwrap_or_else(|_| panic!("{body}"))
}

#[tokio::test]
async fn cloud_mcp_scopes_projects_and_revocation() {
	use monochange_app_db::client_sessions;
	use serde_json::json;
	let state = state().await;
	let app = production_router(&state);
	for sql in [
		"INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', ''), (2, 202, 'bob', '')",
		"INSERT INTO organizations (id, github_id, github_login, account_type) VALUES (1, 101, 'alice', 'User')",
		"INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type, organization_id) VALUES (1, 1, 1001, 'alice', 'User', 1)",
		"INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private) VALUES (1, 11, 'alice/api', 0)",
	] {
		sql::query(sql).execute(&state.db).await.unwrap();
	}
	for (token, user, kind) in [
		("mcp_read", 1, "cloud:read"),
		("mcp_manage", 1, "cloud:manage"),
		("mcp_bob", 2, "cloud:manage"),
		("mcp_native", 1, "native"),
	] {
		client_sessions::create_session(&state.db, user, kind, 0, token)
			.await
			.unwrap();
	}
	let list = cloud_request(&app, "mcp_read", "tools/list", json!({})).await;
	let tools = list["result"]["tools"]
		.as_array()
		.unwrap_or_else(|| panic!("{list}"));
	assert!(tools.iter().any(|tool| tool["name"] == "list_projects"));
	assert!(!tools.iter().any(|tool| tool["name"] == "create_project"));

	let all = cloud_request(&app, "mcp_manage", "tools/list", json!({})).await;
	assert_eq!(all["result"]["tools"].as_array().unwrap().len(), 12);
	let create = json!({"name":"create_project","arguments":{"organization":"alice","name":"API","description":"Endpoints","repositories":["alice/api"]}});

	for token in ["mcp_read", "mcp_bob"] {
		let result = cloud_request(&app, token, "tools/call", create.clone()).await;
		assert!(
			result["error"].is_object() || result["result"]["isError"] == true,
			"{result}"
		);
	}

	let created = cloud_request(&app, "mcp_manage", "tools/call", create).await;
	assert_eq!(
		created["result"]["structuredContent"]["saved"], true,
		"{created}"
	);
	for name in [
		"list_projects",
		"get_project",
		"list_improvements",
		"get_automation",
	] {
		let args = if name == "list_projects" {
			json!({})
		} else {
			json!({"organization":"alice","project":"api"})
		};

		let result = cloud_request(
			&app,
			"mcp_read",
			"tools/call",
			json!({"name":name,"arguments":args}),
		)
		.await;
		assert!(
			result["result"]["structuredContent"].is_object(),
			"{name} {result}"
		);

		if name == "get_project" {
			assert!(result.to_string().contains("Endpoints"), "{result}");
		}
	}
	// Rebuild the router between bursts. The project and grants must
	// survive a restart, while the in-memory request quota resets.
	check_cloud_workflow(&production_router(&state), &state).await;
	client_sessions::revoke_session(&state.db, "mcp_read")
		.await
		.unwrap();

	for token in ["mcp_read", "mcp_native", "bogus"] {
		assert_eq!(
			cloud_request(&app, token, "tools/list", json!({})).await["unauthorized"],
			true
		);
	}
}

async fn check_cloud_workflow(app: &Router, state: &AppState) {
	use monochange_app_api::feedback;
	use monochange_app_feedback::FeedbackKind;
	use monochange_app_feedback::FeedbackSubmission;
	use monochange_app_feedback::SubmitterIdentity;
	use serde_json::json;
	let scope = feedback::public_project(state, "alice", "api")
		.await
		.unwrap()
		.unwrap()
		.scope;
	let item = feedback::update(state, &scope, |service| {
		service.receive(FeedbackSubmission {
			kind: FeedbackKind::FeatureRequest,
			description: "Dark mode for invoices".into(),
			page: None,
			attachments: vec![],
			submitter: SubmitterIdentity {
				anonymous_id: "private-submitter".into(),
				email: None,
			},
			app_slug: feedback::PORTAL_APP.into(),
		})
	})
	.await
	.unwrap()
	.id;
	let call = |name: &str, mut arguments: serde_json::Value| {
		arguments["organization"] = json!("alice");
		arguments["project"] = json!("api");
		cloud_request(
			app,
			"mcp_manage",
			"tools/call",
			json!({"name":name,"arguments":arguments}),
		)
	};
	let submitted = call(
		"create_improvement",
		json!({"description":"Support exporting a CSV report"}),
	)
	.await;
	assert_eq!(
		submitted["result"]["structuredContent"]["saved"], true,
		"{submitted}"
	);
	let decide = |action: &str| {
		call(
			"manage_improvement",
			json!({"item":item,"action":action,"rationale":"Requested by users"}),
		)
	};
	let opened = decide("open_voting").await;
	assert_eq!(
		opened["result"]["structuredContent"]["saved"], true,
		"{opened}"
	);

	assert_eq!(decide("accept").await["result"]["isError"], true);

	for voter in ["user-a", "user-b", "user-c"] {
		feedback::update(state, &scope, |service| service.vote(&item, voter))
			.await
			.unwrap();
	}

	let list = call("list_improvements", json!({})).await;
	let items = list["result"]["structuredContent"]["improvements"]
		.as_array()
		.unwrap();
	assert_eq!(items.len(), 2);
	assert!(
		items
			.iter()
			.any(|entry| entry["id"] == item && entry["votes"] == 3),
		"{list}"
	);
	assert!(
		!list.to_string().contains("private-submitter") && !list.to_string().contains("user-a")
	);
	let accepted = decide("accept").await;
	assert_eq!(
		accepted["result"]["structuredContent"]["saved"], true,
		"{accepted}"
	);
	let reply = call(
		"reply_to_improvement",
		json!({"item":item,"body":"Thanks for voting!"}),
	)
	.await;
	assert_eq!(
		reply["result"]["structuredContent"]["saved"], true,
		"{reply}"
	);

	for limit in [0, 5] {
		let policy = call(
			"set_automation",
			json!({"enabled":true,"repository":"alice/api","daily_limit":limit}),
		)
		.await;
		assert_eq!(
			policy["result"]["structuredContent"]["saved"] == true,
			limit == 5,
			"{policy}"
		);
	}

	let queued = feedback::update(state, &scope, |service| {
		service
			.planning_mut()
			.queue(
				monochange_app_feedback::planning::PlanningBrief {
					item: item.clone(),
					version: "1".into(),
					repository: "alice/api".into(),
					commit: "a".repeat(40),
					text: "private worker brief".into(),
				},
				true,
				1,
			)
			.map_err(Into::into)
	})
	.await
	.unwrap();
	let automation = call("get_automation", json!({})).await;
	assert_eq!(
		automation["result"]["structuredContent"]["policy"]["daily_limit"], 5,
		"{automation}"
	);
	let job = &automation["result"]["structuredContent"]["jobs"][0];
	assert_eq!(job["id"], queued);
	assert_eq!(job["automatic"], true);
	assert!(!automation.to_string().contains("private worker brief"));
	let cancelled = call("manage_plan", json!({"action":"cancel","id":queued})).await;
	assert_eq!(
		cancelled["result"]["structuredContent"]["saved"], true,
		"{cancelled}"
	);
	let jobs = call("get_automation", json!({})).await;
	assert_eq!(
		jobs["result"]["structuredContent"]["jobs"][0]["status"],
		"cancelled"
	);

	for action in ["approve", "reject", "changes", "cancel", "retry", "plan"] {
		let job = call(
			"manage_plan",
			json!({"action":action,"id":"unknown","rationale":"No such job"}),
		)
		.await;
		assert_eq!(job["result"]["isError"], true, "{job}");
	}

	let updated = call(
		"update_project",
		json!({"name":"API","description":"Revised","repositories":["alice/api"]}),
	)
	.await;
	assert_eq!(
		updated["result"]["structuredContent"]["saved"], true,
		"{updated}"
	);

	for confirm in ["wrong", "alice/api"] {
		let deleted = call("delete_project", json!({"confirm_project":confirm})).await;
		assert_eq!(
			deleted["result"]["structuredContent"]["saved"] == true,
			confirm == "alice/api",
			"{deleted}"
		);
	}
}

#[tokio::test]
async fn existing_browser_login_can_inspect_grants_but_cannot_act_as_an_agent() {
	let state = state().await;
	sql::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', '')")
		.execute(&state.db).await.unwrap();
	let login = monochange_app_api::create_token(&state.jwt_secret, 1, 101, "alice", 0).unwrap();
	let cookie = format!("{}={login}", monochange_app_api::oauth::SESSION_COOKIE_NAME);
	let grant = "mcp_saved";
	monochange_app_db::client_sessions::create_session(
		&state.db,
		1,
		"cloud:read assistant.example",
		0,
		grant,
	)
	.await
	.unwrap();
	let app = production_router(&state);
	let page = app
		.clone()
		.oneshot(
			Request::get("/account")
				.header("cookie", &cookie)
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(page.status(), StatusCode::OK);

	let page = html(page).await;
	assert!(page.contains("AI connections"));
	assert!(page.contains("href=\"/oauth/connections\""));
	let page = app
		.clone()
		.oneshot(
			Request::get("/oauth/connections")
				.header("cookie", &cookie)
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(page.status(), StatusCode::OK);
	assert_eq!(page.headers()["cache-control"], "no-store");
	let page = html(page).await;
	for text in [
		"AI connections",
		"assistant.example",
		"Revoke connection",
		"monochange-mcp.zip",
	] {
		assert!(page.contains(text), "{text} missing in account page");
	}
	assert!(!page.contains(grant));
	let denied = app
		.oneshot(
			Request::post("/mcp")
				.header("cookie", cookie)
				.header("content-type", "application/json")
				.body(Body::from(
					r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
				))
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
	assert!(
		denied.headers()["www-authenticate"]
			.to_str()
			.unwrap()
			.contains("/.well-known/oauth-protected-resource/mcp")
	);
}

#[tokio::test]
async fn operator_reads_require_cloud() {
	let state = state().await;
	let app = production_router(&state);
	sql::query(
		"INSERT INTO users (github_id, github_login, github_access_token) VALUES (101, 'alice', '')",
	)
	.execute(&state.db)
	.await
	.unwrap();
	let login = monochange_app_api::create_token(&state.jwt_secret, 1, 101, "alice", 0).unwrap();
	let cookie = format!("{}={login}", monochange_app_api::oauth::SESSION_COOKIE_NAME);
	for path in [
		"/auth/operator/summary",
		"/auth/operator/accounts",
		"/auth/operator/organizations",
	] {
		assert_eq!(get(&app, path).await.0, StatusCode::UNAUTHORIZED);
		let response = app
			.clone()
			.oneshot(
				Request::get(path)
					.header("cookie", &cookie)
					.body(Body::empty())
					.unwrap(),
			)
			.await
			.unwrap();
		assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
		assert_eq!(response.headers()["cache-control"], "no-store");
	}
}
