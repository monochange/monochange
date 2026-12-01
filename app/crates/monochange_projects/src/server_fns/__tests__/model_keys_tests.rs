//! Permission matrix, write-only secrecy, and validation tests for model key server functions.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::http::Request;
use axum::http::header::COOKIE;
use axum::http::header::ORIGIN;
use httpmock::Method::GET;
use httpmock::Method::POST;
use httpmock::MockServer;
use leptos::prelude::*;
use leptos::reactive::computed::ScopedFuture;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::create_token;
use monochange_app_api::model_proxy::ModelProxyOverrides;
use monochange_app_api::oauth;
use monochange_app_db::projects::AccountIdentity;
use monochange_app_db::projects::GITHUB;

use super::create_user_model_key;
use super::delete_organization_model_key;
use super::delete_user_model_key;
use super::get_organization_model_key;
use super::list_dashboard_model_config;
use super::list_user_model_keys;
use super::set_organization_model_key;
use super::set_repository_model_link;
use super::test_model_key;

const SITE_ORIGIN: &str = "https://monochange.dev";

async fn test_state(github: &MockServer, provider: &MockServer) -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sqlx::query(
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES
		    (1, 101, 'alice', 'alice-gh-token'),
		    (2, 202, 'bob', 'bob-gh-token'),
		    (3, 303, 'charlie', 'charlie-gh-token')",
	)
	.execute(&db)
	.await
	.unwrap();
	sqlx::query(
		"INSERT INTO installations (
			id, user_id, github_installation_id, github_account_login, github_account_type
		 ) VALUES
		    (1, 1, 1001, 'alice', 'User'),
		    (2, 2, 1002, 'bob', 'User'),
		    (3, 1, 1003, 'acme', 'Organization')",
	)
	.execute(&db)
	.await
	.unwrap();
	sqlx::query(
		"INSERT INTO repositories (id, installation_id, github_repo_id, github_full_name, github_private)
		 VALUES
		    (101, 1, 9101, 'alice/app', 0),
		    (201, 2, 9201, 'bob/app', 1),
		    (301, 3, 9301, 'acme/core', 1)",
	)
	.execute(&db)
	.await
	.unwrap();

	let mut conn = db.acquire().await.unwrap();
	for (inst_id, ext_id, login, kind) in [
		(1, 101, "alice", "User"),
		(2, 202, "bob", "User"),
		(3, 5001, "acme", "Organization"),
	] {
		monochange_app_db::projects::link_installation_organization(
			&mut conn,
			inst_id,
			&AccountIdentity {
				provider: GITHUB.to_owned(),
				external_id: ext_id,
				login: login.to_owned(),
				account_type: kind.to_owned(),
				avatar_url: None,
			},
		)
		.await
		.unwrap();
	}
	drop(conn);

	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "model-keys-test-jwt-secret",
		"token_encryption_key": "model-keys-test-vault-secret",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_api_origin = github.base_url();
	state.github_callback_url = format!("{SITE_ORIGIN}/auth/callback");
	state.model_proxy_overrides = ModelProxyOverrides {
		openrouter_url: Some(provider.url("/openrouter/chat/completions")),
		opencode_go_url: Some(provider.url("/opencode-go/chat/completions")),
		ollama_url: Some(provider.url("/ollama/chat/completions")),
	};
	Arc::new(state)
}

fn user_context(state: &Arc<AppState>, user_id: Option<i32>, origin: Option<&str>) -> Owner {
	let owner = Owner::new();
	let mut request = Request::new(());
	if let Some(id) = user_id {
		let (gh_id, login) = match id {
			1 => (101, "alice"),
			2 => (202, "bob"),
			3 => (303, "charlie"),
			_ => (999, "other"),
		};
		let token = create_token(&state.jwt_secret, id, gh_id, login, 0).unwrap();
		request.headers_mut().insert(
			COOKIE,
			format!("{}={token}", oauth::SESSION_COOKIE_NAME)
				.parse()
				.unwrap(),
		);
	}
	if let Some(origin) = origin {
		request
			.headers_mut()
			.insert(ORIGIN, origin.parse().unwrap());
	}
	let (parts, ()) = request.into_parts();
	owner.with(|| {
		provide_context(state.clone());
		provide_context(parts);
	});
	owner
}

async fn mock_org_memberships(github: &MockServer) {
	// Alice is active org admin (owner).
	github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer alice-gh-token");
			then.json_body(
				serde_json::json!({"state": "active", "role": "admin", "organization": {"id": 5001}}),
			);
		})
		.await;
	// Bob is an ordinary member (NOT admin).
	github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer bob-gh-token");
			then.json_body(
				serde_json::json!({"state": "active", "role": "member", "organization": {"id": 5001}}),
			);
		})
		.await;
	// Charlie is a second active org admin who did not install the app.
	github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer charlie-gh-token");
			then.json_body(
				serde_json::json!({"state": "active", "role": "admin", "organization": {"id": 5001}}),
			);
		})
		.await;
}

#[tokio::test]
async fn key_never_appears_in_any_serialized_response_and_users_are_isolated() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	mock_org_memberships(&github).await;
	provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{ "message": { "content": "{\"ok\":true}" } }]
			}));
		})
		.await;

	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));
	let bob = user_context(&state, Some(2), Some(SITE_ORIGIN));

	let raw_secret = "sk-or-v1-super-sensitive-user-key-9876";

	// Alice creates a key.
	let created = alice
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Alice primary".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				raw_secret.to_owned(),
			))
		})
		.await
		.unwrap();
	assert_eq!(created.key_hint, "9876");
	assert!(
		!serde_json::to_string(&created)
			.unwrap()
			.contains(raw_secret)
	);

	// List never leaks the raw key; Bob sees empty list.
	let alice_keys = alice
		.with(|| ScopedFuture::new(list_user_model_keys()))
		.await
		.unwrap();
	assert_eq!(alice_keys.len(), 1);
	assert!(
		!serde_json::to_string(&alice_keys)
			.unwrap()
			.contains(raw_secret)
	);

	let bob_keys = bob
		.with(|| ScopedFuture::new(list_user_model_keys()))
		.await
		.unwrap();
	assert!(bob_keys.is_empty());

	// Alice can test her own key; Bob cannot.
	let probe = alice
		.with(|| ScopedFuture::new(test_model_key(created.id)))
		.await
		.unwrap();
	assert!(probe.ok);
	assert!(!serde_json::to_string(&probe).unwrap().contains(raw_secret));

	assert!(
		bob.with(|| ScopedFuture::new(test_model_key(created.id)))
			.await
			.is_err()
	);

	// Bob cannot delete Alice's key.
	assert!(
		bob.with(|| ScopedFuture::new(delete_user_model_key(created.id)))
			.await
			.is_err()
	);

	// Bob cannot link Alice's key to Bob's repo.
	assert!(
		bob.with(|| { ScopedFuture::new(set_repository_model_link(201, created.id.to_string())) })
			.await
			.is_err()
	);

	// Alice cannot link her key to Bob's personal repo.
	assert!(
		alice
			.with(|| { ScopedFuture::new(set_repository_model_link(201, created.id.to_string())) })
			.await
			.is_err()
	);

	// Alice CAN link her key to her own personal repo and to acme/core (org she administers).
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, created.id.to_string())))
		.await
		.unwrap();
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(301, created.id.to_string())))
		.await
		.unwrap();

	let dashboard_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	assert!(
		!serde_json::to_string(&dashboard_cfg)
			.unwrap()
			.contains(raw_secret)
	);
	assert_eq!(
		dashboard_cfg
			.repository_status(101)
			.and_then(|status| status.linked_model_key_id),
		Some(created.id)
	);
	assert!(
		!dashboard_cfg
			.repository_status(301)
			.unwrap()
			.using_organization_key
	);

	// Unlinking works cleanly.
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, String::new())))
		.await
		.unwrap();

	// Alice deletes her own key.
	alice
		.with(|| ScopedFuture::new(delete_user_model_key(created.id)))
		.await
		.unwrap();
	assert!(
		alice
			.with(|| ScopedFuture::new(list_user_model_keys()))
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn organization_key_permissions_allow_org_admins_and_reject_members_and_personal_accounts() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	mock_org_memberships(&github).await;
	provider
		.mock_async(|when, then| {
			when.method(POST).path("/opencode-go/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{ "message": { "content": "{\"ok\":true}" } }]
			}));
		})
		.await;

	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));
	let bob = user_context(&state, Some(2), Some(SITE_ORIGIN));
	let charlie = user_context(&state, Some(3), Some(SITE_ORIGIN));
	let org_secret = "sk-org-super-secret-4321";

	// Ordinary org member (Bob) cannot set, read, or delete the org key, nor link a key to acme/core.
	assert!(
		bob.with(|| {
			ScopedFuture::new(set_organization_model_key(
				"acme".to_owned(),
				"Unauthorized".to_owned(),
				"opencode-go".to_owned(),
				String::new(),
				"deepseek-v4.1-flash".to_owned(),
				org_secret.to_owned(),
			))
		})
		.await
		.is_err()
	);
	assert!(
		bob.with(|| ScopedFuture::new(get_organization_model_key("acme".to_owned())))
			.await
			.is_err()
	);
	assert!(
		bob.with(|| ScopedFuture::new(delete_organization_model_key("acme".to_owned())))
			.await
			.is_err()
	);

	let bob_key = bob
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Bob personal".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-bob-key-1234".to_owned(),
			))
		})
		.await
		.unwrap();
	assert!(
		bob.with(|| { ScopedFuture::new(set_repository_model_link(301, bob_key.id.to_string())) })
			.await
			.is_err()
	);

	// Personal accounts cannot hold org keys.
	assert!(
		alice
			.with(|| {
				ScopedFuture::new(set_organization_model_key(
					"alice".to_owned(),
					"Personal".to_owned(),
					"opencode-go".to_owned(),
					String::new(),
					"deepseek-v4.1-flash".to_owned(),
					org_secret.to_owned(),
				))
			})
			.await
			.is_err()
	);

	// Org admin (Alice) sets the org key.
	let saved = alice
		.with(|| {
			ScopedFuture::new(set_organization_model_key(
				"acme".to_owned(),
				"Acme Org CI".to_owned(),
				"opencode-go".to_owned(),
				String::new(),
				"deepseek-v4.1-flash".to_owned(),
				org_secret.to_owned(),
			))
		})
		.await
		.unwrap();
	assert_eq!(saved.key_hint, "4321");
	assert!(!serde_json::to_string(&saved).unwrap().contains(org_secret));

	// Dashboard config reflects "using_organization_key = true" for acme/core.
	let dashboard_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	assert!(
		dashboard_cfg
			.repository_status(301)
			.unwrap()
			.using_organization_key
	);

	// Second active org admin (Charlie) can read, test, and remove the org key,
	// while Bob (member) cannot test it.
	let fetched = charlie
		.with(|| ScopedFuture::new(get_organization_model_key("acme".to_owned())))
		.await
		.unwrap()
		.unwrap();
	assert_eq!(fetched.id, saved.id);
	assert!(
		!serde_json::to_string(&fetched)
			.unwrap()
			.contains(org_secret)
	);

	assert!(
		charlie
			.with(|| ScopedFuture::new(test_model_key(saved.id)))
			.await
			.unwrap()
			.ok
	);
	assert!(
		bob.with(|| ScopedFuture::new(test_model_key(saved.id)))
			.await
			.is_err()
	);

	charlie
		.with(|| ScopedFuture::new(delete_organization_model_key("acme".to_owned())))
		.await
		.unwrap();
	assert!(
		alice
			.with(|| ScopedFuture::new(get_organization_model_key("acme".to_owned())))
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn rejects_unauthenticated_cross_origin_and_invalid_inputs() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;

	// Anonymous rejected.
	let anon = user_context(&state, None, Some(SITE_ORIGIN));
	assert!(
		anon.with(|| ScopedFuture::new(list_user_model_keys()))
			.await
			.is_err()
	);

	// Cross-origin rejected on mutation.
	let evil_origin = user_context(&state, Some(1), Some("https://evil.example"));
	assert!(
		evil_origin
			.with(|| {
				ScopedFuture::new(create_user_model_key(
					"Key".to_owned(),
					"openrouter".to_owned(),
					String::new(),
					"deepseek/deepseek-v4.1-flash".to_owned(),
					"sk-12345678".to_owned(),
				))
			})
			.await
			.is_err()
	);

	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));

	// Unsupported provider ("claude") rejected.
	assert!(
		alice
			.with(|| {
				ScopedFuture::new(create_user_model_key(
					"No Claude".to_owned(),
					"claude".to_owned(),
					String::new(),
					"claude-opus".to_owned(),
					"sk-12345678".to_owned(),
				))
			})
			.await
			.is_err()
	);

	// Base URL on openrouter rejected.
	assert!(
		alice
			.with(|| {
				ScopedFuture::new(create_user_model_key(
					"Bad base".to_owned(),
					"openrouter".to_owned(),
					"https://api.example.com/v1".to_owned(),
					"deepseek/deepseek-v4.1-flash".to_owned(),
					"sk-12345678".to_owned(),
				))
			})
			.await
			.is_err()
	);

	// SSRF base URL on openai-compatible rejected at save time.
	assert!(
		alice
			.with(|| {
				ScopedFuture::new(create_user_model_key(
					"SSRF".to_owned(),
					"openai-compatible".to_owned(),
					"https://169.254.169.254/latest".to_owned(),
					"deepseek-v4.1-flash".to_owned(),
					"sk-12345678".to_owned(),
				))
			})
			.await
			.is_err()
	);

	// Valid public HTTPS openai-compatible base URL accepted and trailing slash trimmed.
	let custom = alice
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Custom".to_owned(),
				"openai-compatible".to_owned(),
				"https://api.example.com/v1/".to_owned(),
				"deepseek-v4.1-flash".to_owned(),
				"sk-custom-5555".to_owned(),
			))
		})
		.await
		.unwrap();
	assert_eq!(
		custom.base_url.as_deref(),
		Some("https://api.example.com/v1")
	);
	assert_eq!(custom.key_hint, "5555");
}
