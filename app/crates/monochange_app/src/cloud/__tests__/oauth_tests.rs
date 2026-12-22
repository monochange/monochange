#![allow(clippy::disallowed_methods)]
use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use monochange_app_api::sessions::BrowserPrincipal;
use monochange_app_db::sql;
use tower::ServiceExt;

use super::*;

const CALLBACK: &str = "https://assistant.example/return";
const ORIGIN: &str = "https://monochange.example";
const VERIFIER: &str = "known-verifier-known-verifier-known-verifier-known";

async fn authority() -> Authority {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sql::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', '')").execute(&db).await.unwrap();
	let secrets = serde_json::from_value(json!({
		"database_url":"sqlite::memory:", "jwt_secret":"test-only",
		"token_encryption_key":"test-only", "github_client_id":"", "github_client_secret":""
	}))
	.unwrap();
	Authority {
		app: Arc::new(AppState::new(db, secrets).unwrap()),
		origin: ORIGIN.into(),
		callbacks: vec![CALLBACK.into()],
	}
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
	let response = router.clone().oneshot(request).await.unwrap();
	let (parts, body) = response.into_parts();
	assert_eq!(parts.headers[header::CACHE_CONTROL], "no-store");
	(
		parts.status,
		parts.headers,
		String::from_utf8(to_bytes(body, 32_768).await.unwrap().to_vec()).unwrap(),
	)
}

fn post(path: &str, body: String, origin: &str) -> Request<Body> {
	let mut builder =
		Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");

	if !origin.is_empty() {
		builder = builder.header(header::ORIGIN, origin);
	}

	builder.body(Body::from(body)).unwrap()
}

#[tokio::test]
async fn cloud_mcp_authorization_binds_consent_client_resource_and_verifier() {
	let auth = authority().await;
	let anonymous = routes(auth.clone()).layer(Extension(Principal::Anonymous));
	let router = routes(auth.clone()).layer(Extension(Principal::Browser(BrowserPrincipal {
		user_id: 1,
		github_id: 101,
		github_login: "alice".into(),
		github_avatar_url: None,
		plan_tier: "free".into(),
		epoch: 0,
	})));
	for path in [
		"/.well-known/oauth-authorization-server",
		"/.well-known/oauth-protected-resource/mcp",
	] {
		let (status, _, body) =
			send(&router, Request::get(path).body(Body::empty()).unwrap()).await;
		assert_eq!(status, StatusCode::OK);
		assert!(body.contains(ORIGIN));
	}
	let register = |uri: &str| {
		Request::post("/oauth/register")
			.header(header::CONTENT_TYPE, "application/json")
			.body(Body::from(
				json!({"redirect_uris":[uri],"token_endpoint_auth_method":"none"}).to_string(),
			))
			.unwrap()
	};
	assert_eq!(
		send(&router, register("https://assistant.example/other"))
			.await
			.0,
		StatusCode::BAD_REQUEST
	);
	let (status, _, body) = send(&router, register(CALLBACK)).await;
	assert_eq!(status, StatusCode::CREATED);

	let id = serde_json::from_str::<Value>(&body).unwrap()["client_id"]
		.as_str()
		.unwrap()
		.to_owned();
	let challenge = monochange_shared::code_challenge(VERIFIER);
	let query = format!(
		"client_id={id}&response_type=code&redirect_uri={CALLBACK}&code_challenge={challenge}&code_challenge_method=S256&state=abc&resource={ORIGIN}/mcp&scope=cloud:manage"
	);
	let get = |query: &str| {
		Request::get(format!("/oauth/authorize?{query}"))
			.body(Body::empty())
			.unwrap()
	};
	let (_, headers, _) = send(&anonymous, get(&query)).await;
	assert!(
		headers[header::LOCATION]
			.to_str()
			.unwrap()
			.starts_with("/login?next=")
	);
	let (status, _, body) = send(&router, get(&query)).await;
	assert_eq!(status, StatusCode::OK);
	assert!(body.contains("Allow management") && body.contains("alice"));
	for bad in [
		query.replace("S256", "plain"),
		query.replace("/mcp", "/other"),
		query.replace("cloud:manage", "other"),
		query.replace(&id, "other"),
	] {
		assert_eq!(send(&router, get(&bad)).await.0, StatusCode::BAD_REQUEST);
	}
	let decide = |q: &str, decision: &str, origin: &str| {
		post(
			"/oauth/authorize",
			format!("{q}&decision={decision}"),
			origin,
		)
	};
	assert_eq!(
		send(
			&router,
			decide(&query, "cloud:read", "https://other.example")
		)
		.await
		.0,
		StatusCode::BAD_REQUEST
	);
	assert_eq!(
		send(
			&router,
			decide(
				&query.replace("cloud:manage", "cloud:read"),
				"cloud:manage",
				ORIGIN
			)
		)
		.await
		.0,
		StatusCode::BAD_REQUEST
	);
	let (_, headers, _) = send(&router, decide(&query, "deny", ORIGIN)).await;
	assert!(
		headers[header::LOCATION]
			.to_str()
			.unwrap()
			.contains("error=access_denied&state=abc")
	);

	for verifier in ["wrong", VERIFIER] {
		let (_, headers, _) = send(&router, decide(&query, "cloud:read", ORIGIN)).await;
		let location = url::Url::parse(headers[header::LOCATION].to_str().unwrap()).unwrap();
		let params = location
			.query_pairs()
			.collect::<std::collections::HashMap<_, _>>();
		assert_eq!(params["state"], "abc");
		let code = &params["code"];
		let exchange = || {
			post(
				"/oauth/token",
				format!(
					"client_id={id}&grant_type=authorization_code&redirect_uri={CALLBACK}&code={code}&code_verifier={verifier}&resource={ORIGIN}/mcp"
				),
				"",
			)
		};
		let (status, _, body) = send(&router, exchange()).await;

		if verifier == VERIFIER {
			assert_eq!(status, StatusCode::OK, "{body}");
			let tokens: Value = serde_json::from_str(&body).unwrap();
			assert_eq!(tokens["scope"], "cloud:read");
			let token = tokens["access_token"].as_str().unwrap();
			assert!(
				client_sessions::resolve_session(&auth.app.db, token)
					.await
					.unwrap()
					.is_some()
			);
		} else {
			assert_eq!(status, StatusCode::BAD_REQUEST);
		}

		assert_eq!(send(&router, exchange()).await.0, StatusCode::BAD_REQUEST);
	}
}

#[tokio::test]
async fn personal_tokens_require_browser_consent_and_belong_to_their_owner() {
	let auth = authority().await;
	let anonymous = routes(auth.clone()).layer(Extension(Principal::Anonymous));
	let signed_in = |user_id| {
		routes(auth.clone()).layer(Extension(Principal::Browser(BrowserPrincipal {
			user_id,
			github_id: 101,
			github_login: "alice".into(),
			github_avatar_url: None,
			plan_tier: "free".into(),
			epoch: 0,
		})))
	};
	let alice = signed_in(1);
	let bob = signed_in(2);
	let path = "/oauth/connections";
	let page = || Request::get(path).body(Body::empty()).unwrap();
	let create = "action=create&scope=cloud%3Amanage";
	let (status, headers, _) = send(&anonymous, page()).await;
	assert_eq!(status, StatusCode::SEE_OTHER);
	assert_eq!(
		headers[header::LOCATION],
		"/login?next=%2Foauth%2Fconnections"
	);
	for (router, body, origin) in [
		(&anonymous, create, ORIGIN),
		(&alice, create, "https://untrusted.example"),
		(&alice, "action=create&scope=native", ORIGIN),
	] {
		let (status, ..) = send(router, post(path, body.into(), origin)).await;
		assert_eq!(status, StatusCode::BAD_REQUEST);
	}
	let (status, _, html) = send(&alice, post(path, create.into(), ORIGIN)).await;
	assert_eq!(status, StatusCode::OK);
	let token = html
		.split_once("<code>mcp_")
		.unwrap()
		.1
		.split_once("</code>")
		.unwrap()
		.0;
	let token = format!("mcp_{token}");
	let grant = client_sessions::resolve_session(&auth.app.db, &token)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(grant.client, "cloud:manage");
	assert_eq!(grant.user_id, 1);
	let (_, _, html) = send(&alice, page()).await;
	assert!(html.contains("Personal token"));
	assert!(html.contains("Manage projects"));
	assert!(!html.contains(&token));
	assert!(!send(&bob, page()).await.2.contains(&grant.id));
	let revoke = || post(path, format!("action=revoke&id={}", grant.id), ORIGIN);
	send(&bob, revoke()).await;
	assert!(
		client_sessions::resolve_session(&auth.app.db, &token)
			.await
			.unwrap()
			.is_some()
	);
	let (status, headers, _) = send(&alice, revoke()).await;
	assert_eq!(status, StatusCode::SEE_OTHER);
	assert_eq!(headers[header::LOCATION], path);
	assert!(
		client_sessions::resolve_session(&auth.app.db, &token)
			.await
			.unwrap()
			.is_none()
	);
	assert!(
		send(&alice, page())
			.await
			.2
			.contains("No active AI connections")
	);
}
