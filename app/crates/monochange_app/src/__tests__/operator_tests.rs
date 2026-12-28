#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use axum_extra::extract::cookie::CookieJar;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use httpmock::MockServer;
use leptoskit_auth as auth;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::oauth;
use monochange_app_api::sessions::resolve_browser;
use monochange_app_db::client_sessions;
use monochange_app_db::sql;
use ring::rand::SystemRandom;
use ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING;
use ring::signature::EcdsaKeyPair;
use ring::signature::KeyPair;
use serde::de::DeserializeOwned;
use serde_json::json;
use tower::ServiceExt;
use uuid::Uuid;

struct Cloud {
	server: MockServer,
	key: EcdsaKeyPair,
}

impl Cloud {
	fn new() -> Self {
		let server = MockServer::start();
		let rng = SystemRandom::new();
		let algorithm = &ECDSA_P256_SHA256_FIXED_SIGNING;
		let pkcs8 = EcdsaKeyPair::generate_pkcs8(algorithm, &rng).unwrap();
		let key = EcdsaKeyPair::from_pkcs8(algorithm, pkcs8.as_ref(), &rng).unwrap();
		let point = key.public_key().as_ref();
		server.mock(|when, then| {
			when.path("/.well-known/openid-configuration");
			then.json_body(json!({
				"issuer": server.base_url(),
				"authorization_endpoint": server.url("/authorize"),
				"token_endpoint": server.url("/token"),
				"jwks_uri": server.url("/keys"),
			}));
		});
		server.mock(|when, then| {
			when.path("/keys");
			then.json_body(json!({"keys": [{
				"kid": "test", "kty": "EC", "alg": "ES256", "crv": "P-256",
				"x": URL_SAFE_NO_PAD.encode(&point[1..33]),
				"y": URL_SAFE_NO_PAD.encode(&point[33..])
			}]}));
		});
		Self { server, key }
	}

	fn platform(&self) -> auth::Platform {
		auth::Platform {
			issuer: self.server.base_url(),
			audience: "staging".into(),
			name: "Test Cloud".into(),
		}
	}

	fn token(&self, operation: &str, audience: &str) -> String {
		let now = chrono::Utc::now().timestamp();
		let header = json!({"typ": auth::PLATFORM_TOKEN_TYPE, "alg": "ES256", "kid": "test"});
		let claims = json!({
			"iss": self.server.base_url(), "aud": audience, "sub": "operator", "name": "Lee",
			"operation": operation, "iat": now, "exp": now + 120, "auth_time": now,
			"jti": Uuid::new_v4(),
		});
		let input = format!(
			"{}.{}",
			URL_SAFE_NO_PAD.encode(header.to_string()),
			URL_SAFE_NO_PAD.encode(claims.to_string())
		);
		let signature = self
			.key
			.sign(&SystemRandom::new(), input.as_bytes())
			.unwrap();
		format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature))
	}

	async fn read<T: DeserializeOwned>(&self, app: &axum::Router, path: &str) -> T {
		let (status, body) = request(app, path, &self.token("read", "staging")).await;
		assert_eq!(status, StatusCode::OK, "{body}");
		assert!(!body.contains("token") && !body.contains("secret"));
		serde_json::from_str(&body).unwrap()
	}
}

async fn request(app: &axum::Router, path: &str, token: &str) -> (StatusCode, String) {
	let response = app
		.clone()
		.oneshot(
			Request::get(format!("/auth/operator/{path}"))
				.header(auth::PLATFORM_HEADER, token)
				.body(Body::empty())
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(response.headers()["cache-control"], "no-store");
	let status = response.status();
	let body = to_bytes(response.into_body(), 100_000).await.unwrap();
	(status, String::from_utf8(body.to_vec()).unwrap())
}

async fn seeded() -> AppState {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(json!({
		"database_url": "sqlite::memory:", "jwt_secret": "operator-test-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "client", "github_client_secret": "secret"
	}))
	.unwrap();
	let state = AppState::new(db, secrets).unwrap();
	sql::query("INSERT INTO users (id, github_id, github_login, github_access_token, github_refresh_token, email, session_epoch)
		VALUES (21, 101, 'alice', ?1, ?2, 'alice@example.com', 4), (39, 102, 'bob', '', NULL, NULL, 0)")
		.bind(state.token_vault.seal("old-access")).bind(state.token_vault.seal("old-refresh")).execute(&state.db).await.unwrap();
	sql::query("INSERT INTO organizations (id, github_id, github_login) VALUES (21, 501, 'acme'), (25, 502, 'example')")
		.execute(&state.db).await.unwrap();
	sql::query("INSERT INTO organization_members (user_id, org_id, role) VALUES (21, 21, 'owner'), (39, 21, 'member')")
		.execute(&state.db).await.unwrap();
	state
}

#[tokio::test]
async fn cloud_reads_both_sides_of_existing_memberships_and_preserves_sessions() {
	let cloud = Cloud::new();
	let mut state = seeded().await;
	let db = &state.db;
	let browser = monochange_app_api::create_token(&state.jwt_secret, 21, 101, "alice", 4).unwrap();
	client_sessions::create_session(db, 21, "ios", 4, "client-secret")
		.await
		.unwrap();
	let app = crate::router::build_router_with_platform(
		&Arc::new(state.clone()),
		crate::rate_limit::RateLimit::new(
			crate::rate_limit::RateLimitConfig::default(),
			state.jwt_secret.clone(),
		),
		Arc::new(crate::static_assets::StaticAssets::load(&crate::site_root())),
		Some(cloud.platform()),
	);
	let summary: auth::AuthSummary = cloud.read(&app, "summary").await;
	assert_eq!(
		(summary.accounts, summary.signed_up, summary.active),
		(2, 2, 1)
	);
	assert!(summary.organizations);
	assert_eq!(summary.providers[0].id, "github");

	let users: Vec<auth::AccountSummary> = cloud.read(&app, "accounts").await;
	assert_eq!(users.len(), 2);
	assert!(users[0].email.is_none());
	let alice = users[1].id;
	for query in [
		"q=ALI",
		"q=alice%40example.com",
		"q=101",
		&format!("q={alice}"),
		&format!("before={}", users[0].id),
	] {
		let results: Vec<auth::AccountSummary> =
			cloud.read(&app, &format!("accounts?{query}")).await;
		assert_eq!(results, users[1..]);
	}
	let user: auth::AccountOverview = cloud.read(&app, &format!("accounts/{alice}")).await;
	assert_eq!(user.id, alice);
	assert_eq!(user.identities[0].name.as_deref(), Some("alice"));
	assert!(!user.identities[0].email_confirmed);
	assert_eq!(user.emails[0].email, "alice@example.com");
	assert_eq!(user.organizations[0].role, "owner");
	let activity: Vec<auth::Activity> = cloud
		.read(&app, &format!("accounts/{alice}/activity"))
		.await;
	assert!(activity.is_empty());

	let orgs: Vec<auth::OrganizationSummary> = cloud.read(&app, "organizations").await;
	assert_eq!(orgs.len(), 2);
	let acme = orgs[1].id;
	assert_eq!(orgs[1].members, 2);
	assert_eq!(user.organizations[0].id, acme);
	for query in [
		"q=ACM",
		&format!("q={acme}"),
		&format!("before={}", orgs[0].id),
	] {
		let results: Vec<auth::OrganizationSummary> =
			cloud.read(&app, &format!("organizations?{query}")).await;
		assert_eq!(results, orgs[1..]);
	}
	let org: auth::OrganizationOverview = cloud.read(&app, &format!("organizations/{acme}")).await;
	assert_eq!(org.slug, "acme");
	assert_eq!(org.id, acme);
	assert_eq!(org.members[0].account_id, alice);
	assert_eq!(org.members[0].role, "owner");
	assert_eq!(org.members[1].account_id, users[0].id);
	assert_eq!(org.members[1].role, "member");
	assert!(org.offers.is_empty());
	for path in [format!("accounts/{acme}"), format!("organizations/{alice}")] {
		assert_eq!(
			request(&app, &path, &cloud.token("read", "staging"))
				.await
				.0,
			StatusCode::NOT_FOUND
		);
	}

	for (path, operation) in [
		(format!("accounts/{alice}/delete"), "delete"),
		(format!("accounts/{alice}/impersonate"), "impersonate"),
		(format!("accounts/{alice}/sign-out"), "sign_out"),
		(
			format!("organizations/{acme}/members/{alice}/remove"),
			"manage_members",
		),
		(
			format!("organizations/{acme}/delete"),
			"delete_organization",
		),
	] {
		let response = app
			.clone()
			.oneshot(
				Request::post(format!("/auth/operator/{path}"))
					.header(auth::PLATFORM_HEADER, cloud.token(operation, "staging"))
					.body(Body::empty())
					.unwrap(),
			)
			.await
			.unwrap();
		assert_eq!(response.status(), StatusCode::FORBIDDEN);
	}

	let (access, refresh) =
		sql::query("SELECT github_access_token, github_refresh_token FROM users WHERE id = 21")
			.one::<(String, String)>(db)
			.await
			.unwrap();
	let (status, body) = request(
		&app,
		&format!("accounts/{alice}"),
		&cloud.token("read", "staging"),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	for secret in [
		access.as_str(),
		refresh.as_str(),
		browser.as_str(),
		"old-access",
		"old-refresh",
		"client-secret",
	] {
		assert!(!body.contains(secret));
	}
	assert_eq!(state.token_vault.open(&access).unwrap(), "old-access");
	assert_eq!(state.token_vault.open(&refresh).unwrap(), "old-refresh");
	assert_eq!(
		resolve_browser(&state, &browser).await.unwrap().user_id(),
		Some(21)
	);
	assert_eq!(
		client_sessions::resolve_session(db, "client-secret")
			.await
			.unwrap()
			.unwrap()
			.user_id,
		21
	);

	// A subsequent OAuth callback updates the same account even after a rename.
	let github = MockServer::start();
	github.mock(|when, then| {
		when.path("/login/oauth/access_token");
		then.json_body(json!({"access_token":"renewed"}));
	});
	github.mock(|when, then| {
		when.path("/user").header("authorization", "Bearer renewed");
		then.json_body(json!({"id":101,"login":"renamed","avatar_url":null}));
	});
	state.github_api_origin = github.base_url();
	state.github_oauth_origin = github.base_url();
	let pending = oauth::installation_state(&state.jwt_secret).unwrap();
	let jar = CookieJar::new().add(pending.cookie);
	let signed_in = crate::server_fns::auth::claim_sign_in(&state, &jar, &pending.state)
		.await
		.unwrap()
		.finish("code")
		.await
		.unwrap();
	for token in [&browser, &signed_in.token] {
		assert_eq!(
			resolve_browser(&state, token).await.unwrap().user_id(),
			Some(21)
		);
	}
	let renamed: auth::AccountOverview = cloud.read(&app, &format!("accounts/{alice}")).await;
	assert_eq!(renamed.identities[0].name.as_deref(), Some("renamed"));
	assert_eq!(renamed.identities[0].id, user.identities[0].id);
	assert_eq!(renamed.organizations, user.organizations);
}

#[tokio::test]
async fn only_single_use_signed_reads_for_this_deployment_are_accepted() {
	let cloud = Cloud::new();
	let state = seeded().await;
	let app = super::router(&state.db, Some(cloud.platform()));
	let valid = cloud.token("read", "staging");
	let mut invalid = valid.clone();
	invalid.truncate(invalid.rfind('.').unwrap() + 1);
	invalid.push_str(&URL_SAFE_NO_PAD.encode([0; 64]));
	for token in [
		invalid,
		cloud.token("disable", "staging"),
		cloud.token("read", "elsewhere"),
		cloud.token("test_read", "staging"),
	] {
		let (status, body) = request(&app, "accounts", &token).await;
		assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
		assert_eq!(
			serde_json::from_str::<auth::ErrorResponse>(&body)
				.unwrap()
				.error,
			"platform_token"
		);
	}
	for builder in [
		Request::get("/auth/operator/accounts"),
		Request::get("/auth/operator/accounts")
			.header(auth::PLATFORM_HEADER, &valid)
			.header(auth::PLATFORM_HEADER, &valid),
	] {
		let response = app
			.clone()
			.oneshot(builder.body(Body::empty()).unwrap())
			.await
			.unwrap();
		assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
	}
	let restarted = super::router(&state.db, Some(cloud.platform()));
	let (first, second) = tokio::join!(
		request(&app, "accounts", &valid),
		request(&restarted, "organizations", &valid)
	);
	assert!(matches!(
		(first.0, second.0),
		(StatusCode::OK, StatusCode::UNAUTHORIZED) | (StatusCode::UNAUTHORIZED, StatusCode::OK)
	));
	let invalid = auth::Platform {
		audience: String::new(),
		..cloud.platform()
	};
	let misconfigured = super::router(&state.db, Some(invalid));
	assert_eq!(
		request(&misconfigured, "summary", &cloud.token("read", "staging"))
			.await
			.0,
		StatusCode::UNAUTHORIZED
	);
	let denied = super::router(&state.db, None);
	assert_eq!(
		request(&denied, "accounts", &cloud.token("read", "staging"))
			.await
			.0,
		StatusCode::UNAUTHORIZED
	);
	sql::query("DROP TABLE client_sessions")
		.execute(&state.db)
		.await
		.unwrap();
	assert_eq!(
		request(&app, "summary", &cloud.token("read", "staging"))
			.await
			.0,
		StatusCode::SERVICE_UNAVAILABLE
	);
	sql::query("DROP TABLE oauth_state_uses")
		.execute(&state.db)
		.await
		.unwrap();
	assert_eq!(
		request(&app, "accounts", &cloud.token("read", "staging"))
			.await
			.0,
		StatusCode::SERVICE_UNAVAILABLE
	);
}
