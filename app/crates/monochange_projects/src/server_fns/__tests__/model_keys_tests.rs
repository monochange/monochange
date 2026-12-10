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

use super::ORG_PERSONAL_KEY_ERROR;
use super::RepositoryModelKeyScope;
use super::UNKNOWN_OWNER_KEY_ERROR;
use super::create_and_link_user_model_key;
use super::create_user_model_key;
use super::delete_organization_model_key;
use super::delete_user_model_key;
use super::get_organization_model_key;
use super::list_dashboard_model_config;
use super::list_user_model_key_links;
use super::list_user_model_keys;
use super::remove_user_model_key_link;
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
			id, user_id, github_installation_id, github_account_id, github_account_login, github_account_type
		 ) VALUES
		    (1, 1, 1001, 101, 'alice', 'User'),
		    (2, 2, 1002, 202, 'bob', 'User'),
		    (3, 1, 1003, 5001, 'acme', 'Organization')",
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

	// Alice CAN link her key to her own personal repo, and CANNOT link it to acme/core (org repo).
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, created.id.to_string())))
		.await
		.unwrap();
	let org_link_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(301, created.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		org_link_err.contains(ORG_PERSONAL_KEY_ERROR),
		"{org_link_err}"
	);

	let dashboard_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	assert!(
		!serde_json::to_string(&dashboard_cfg)
			.unwrap()
			.contains(raw_secret)
	);
	let personal_status = dashboard_cfg.repository_status(101).unwrap();
	assert_eq!(personal_status.scope, RepositoryModelKeyScope::User);
	assert_eq!(personal_status.linked_model_key_id, Some(created.id));
	assert!(!personal_status.using_organization_key);
	let org_status = dashboard_cfg.repository_status(301).unwrap();
	assert_eq!(org_status.scope, RepositoryModelKeyScope::Organization);
	assert_eq!(org_status.linked_model_key_id, None);
	assert!(!org_status.using_organization_key);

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
					"sk-123456789012".to_owned(),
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
					"sk-123456789012".to_owned(),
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
					"sk-123456789012".to_owned(),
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
					"sk-123456789012".to_owned(),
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

#[tokio::test]
async fn rejects_short_whitespace_control_and_oversized_api_keys_without_echoing_secret() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));

	let short_key = "sk-short-1";
	let err = alice
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Short".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				short_key.to_owned(),
			))
		})
		.await
		.unwrap_err()
		.to_string();
	assert!(err.contains("at least 12 characters"), "{err}");
	assert!(!err.contains(short_key), "{err}");

	for bad_key in [
		"sk-has-space 12345",
		"sk-has-newline\n12345",
		"sk-has-ctrl\u{0007}12345",
		" sk-leading-space-1234",
	] {
		let err = alice
			.with(|| {
				ScopedFuture::new(create_user_model_key(
					"Bad chars".to_owned(),
					"openrouter".to_owned(),
					String::new(),
					"deepseek/deepseek-v4.1-flash".to_owned(),
					bad_key.to_owned(),
				))
			})
			.await
			.unwrap_err()
			.to_string();
		assert!(err.contains("whitespace or control characters"), "{err}");
		assert!(!err.contains(bad_key), "{err}");
	}

	let oversized = format!("sk-{}", "a".repeat(5000));
	let err = alice
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Too long".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				oversized.clone(),
			))
		})
		.await
		.unwrap_err()
		.to_string();
	assert!(err.contains("at most 4096 bytes"), "{err}");
	assert!(!err.contains("must not be empty"), "{err}");
	assert!(!err.contains(&oversized), "{err}");
}

#[tokio::test]
async fn suspended_installation_rejects_new_links_and_account_can_remove_orphaned_links() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;

	// Bob is initially an admin of acme so he can link his personal key to acme/core (repo 301).
	let bob_admin_mock = github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer bob-gh-token");
			then.status(200).json_body(serde_json::json!({
				"state": "active",
				"role": "admin",
				"organization": { "id": 5001, "login": "acme" }
			}));
		})
		.await;

	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));
	let bob = user_context(&state, Some(2), Some(SITE_ORIGIN));

	let alice_key = alice
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Alice key".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-alice-secret-1111".to_owned(),
			))
		})
		.await
		.unwrap();

	let bob_key = bob
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Bob key".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-bob-secret-2222".to_owned(),
			))
		})
		.await
		.unwrap();

	// Alice links her personal repo (101) while active, then the installation is suspended.
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, alice_key.id.to_string())))
		.await
		.unwrap();
	sqlx::query("UPDATE installations SET target_type = 'suspended' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();

	// Creating a new link on a suspended installation is rejected.
	let suspended_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, alice_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(suspended_err.contains("suspended"), "{suspended_err}");

	// Seed a legacy personal link for Bob on acme/core (repo 301), then revoke Bob's org access.
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (301, 3, 'acme/core', $1)",
	)
	.bind(bob_key.id)
	.execute(&state.db)
	.await
	.unwrap();
	bob_admin_mock.delete_async().await;
	github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer bob-gh-token");
			then.status(404);
		})
		.await;

	// Bob still sees acme/core on /account (marked inactive) and Alice still sees her suspended repo.
	let bob_links = bob
		.with(|| ScopedFuture::new(list_user_model_key_links()))
		.await
		.unwrap();
	assert_eq!(bob_links.len(), 1);
	assert_eq!(bob_links[0].repository_id, 301);
	assert_eq!(bob_links[0].repository_full_name, "acme/core");
	assert!(bob_links[0].inactive);

	let alice_links = alice
		.with(|| ScopedFuture::new(list_user_model_key_links()))
		.await
		.unwrap();
	assert_eq!(alice_links.len(), 1);
	assert_eq!(alice_links[0].repository_id, 101);
	assert_eq!(alice_links[0].repository_full_name, "alice/app");
	assert!(!alice_links[0].inactive);

	// Cross-user removal and unknown id return the exact same "not found" error.
	let other_user_err = alice
		.with(|| ScopedFuture::new(remove_user_model_key_link(301)))
		.await
		.unwrap_err()
		.to_string();
	let unknown_id_err = alice
		.with(|| ScopedFuture::new(remove_user_model_key_link(99999)))
		.await
		.unwrap_err()
		.to_string();
	assert_eq!(other_user_err, unknown_id_err);
	assert!(other_user_err.contains("not found"), "{other_user_err}");

	// Cross-origin removal is rejected.
	let evil_bob = user_context(&state, Some(2), Some("https://evil.example"));
	assert!(
		evil_bob
			.with(|| ScopedFuture::new(remove_user_model_key_link(301)))
			.await
			.is_err()
	);

	// Bob removes his acme/core link after losing org access (no GitHub org check needed).
	bob.with(|| ScopedFuture::new(remove_user_model_key_link(301)))
		.await
		.unwrap();
	assert!(
		bob.with(|| ScopedFuture::new(list_user_model_key_links()))
			.await
			.unwrap()
			.is_empty()
	);

	// Alice removes her suspended repo link on /account.
	alice
		.with(|| ScopedFuture::new(remove_user_model_key_link(101)))
		.await
		.unwrap();
	assert!(
		alice
			.with(|| ScopedFuture::new(list_user_model_key_links()))
			.await
			.unwrap()
			.is_empty()
	);

	// After Bob removes his link, acme/core resolves no key for hosted_ci_decide.
	assert_eq!(
		monochange_app_db::model_keys::resolve_key_for_github_repository(&state.db, 9301, 5001)
			.await
			.unwrap(),
		monochange_app_db::model_keys::RepositoryModelLookup::Installed {
			repository_id: 301,
			key: None,
		}
	);
}

#[tokio::test]
async fn list_dashboard_model_config_hides_org_repos_from_stale_installer_and_shows_active_admin() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some("https://monochange.dev"));

	// Alice is initially an active admin of acme (installation 3 has user_id = 1).
	let active_mock = github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer alice-gh-token");
			then.status(200).json_body(serde_json::json!({
				"state": "active",
				"role": "admin",
				"organization": { "id": 5001, "login": "acme" }
			}));
		})
		.await;

	// Configure an active organization key for acme.
	alice
		.with(|| {
			ScopedFuture::new(set_organization_model_key(
				"acme".to_owned(),
				"Acme Org CI".to_owned(),
				"opencode-go".to_owned(),
				String::new(),
				"deepseek-v4.1-flash".to_owned(),
				"sk-org-secret-dashboard-leak-1234".to_owned(),
			))
		})
		.await
		.unwrap();

	// As an active org admin, Alice sees both her personal repo (101) and acme/core (301)
	// with using_organization_key = true.
	let active_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	assert!(active_cfg.repository_status(101).is_some());
	assert!(
		active_cfg
			.repository_status(301)
			.is_some_and(|status| status.using_organization_key),
		"active org admin should see acme/core with using_organization_key = true: {active_cfg:?}"
	);

	// Now Alice leaves acme: GitHub membership returns 404, even though
	// installations.user_id is still 1 in SQLite.
	active_mock.delete_async().await;
	let former_mock = github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer alice-gh-token");
			then.status(404);
		})
		.await;

	let stale_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	former_mock.assert_calls_async(1).await;

	// Stale installer still sees her own personal repo (101), and gets NO acme rows.
	assert!(stale_cfg.repository_status(101).is_some());
	assert!(
		stale_cfg.repository_status(301).is_none(),
		"stale installer must not receive acme repository status: {stale_cfg:?}"
	);
	assert_eq!(
		stale_cfg
			.repositories
			.iter()
			.map(|repo| repo.repository_id)
			.collect::<Vec<_>>(),
		vec![101]
	);
}

#[tokio::test]
async fn set_repository_model_link_rejects_in_flight_transfer_race() {
	let github_unused = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let mut state_owned = (*test_state(&github_unused, &provider).await).clone();
	let db_for_hook = state_owned.db.clone();

	// Serve GitHub's org-membership check from a local Axum server that transfers
	// repository 301 from installation 3 (acme) to installation 2 (bob) right
	// while Alice's unlink authorization check is in flight.
	let router = axum::Router::new().route(
		"/user/memberships/orgs/acme",
		axum::routing::get(move || {
			let db = db_for_hook.clone();
			async move {
				sqlx::query("UPDATE repositories SET installation_id = 2 WHERE id = 301")
					.execute(&db)
					.await
					.unwrap();
				axum::Json(serde_json::json!({
					"state": "active",
					"role": "admin",
					"organization": { "id": 5001, "login": "acme" }
				}))
			}
		}),
	);
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let server_task = tokio::spawn(async move {
		axum::serve(listener, router).await.unwrap();
	});

	state_owned.github_api_origin = format!("http://{address}");
	let state = Arc::new(state_owned);
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));

	let err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(301, String::new())))
		.await
		.unwrap_err()
		.to_string();
	server_task.abort();

	assert!(
		err.contains("installation changed"),
		"expected installation-changed conflict error, got: {err}"
	);

	// No link row may exist on the transferred repository.
	let link_count: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 301")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(link_count, 0);
}

#[tokio::test]
async fn former_org_admin_sees_snapshot_repository_name_after_rename_and_can_still_unlink() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;
	let bob = user_context(&state, Some(2), Some(SITE_ORIGIN));

	// Seed a legacy personal link from when Bob previously linked acme/core.
	let bob_key = bob
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Bob personal".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-bob-rename-snapshot-key-9999".to_owned(),
			))
		})
		.await
		.unwrap();
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (301, 3, 'acme/core', $1)",
	)
	.bind(bob_key.id)
	.execute(&state.db)
	.await
	.unwrap();

	// The private org repository is renamed and Bob loses org membership (404).
	sqlx::query(
		"UPDATE repositories SET github_full_name = 'acme/secret-project-x' WHERE id = 301",
	)
	.execute(&state.db)
	.await
	.unwrap();
	let bob_revoked = github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer bob-gh-token");
			then.status(404);
		})
		.await;

	// Account cleanup view shows the snapshot name from link-creation time
	// (marked inactive), never disclosing the later private-repo rename, and
	// makes 0 GitHub calls.
	let links = bob
		.with(|| ScopedFuture::new(list_user_model_key_links()))
		.await
		.unwrap();
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].repository_id, 301);
	assert_eq!(links[0].repository_full_name, "acme/core");
	assert!(links[0].inactive);
	bob_revoked.assert_calls_async(0).await;

	// Bob can still unlink his key by key ownership alone.
	bob.with(|| ScopedFuture::new(remove_user_model_key_link(301)))
		.await
		.unwrap();
	assert!(
		bob.with(|| ScopedFuture::new(list_user_model_key_links()))
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn list_dashboard_model_config_hides_raw_sqlx_errors_and_preserves_github_auth_errors() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));

	// Actionable GitHub-auth error (401 on org membership) is preserved intact.
	let expired_mock = github
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/acme")
				.header("authorization", "Bearer alice-gh-token");
			then.status(401);
		})
		.await;
	let auth_err = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap_err()
		.to_string();
	expired_mock.assert_calls_async(1).await;
	assert!(
		auth_err.contains("please sign in again to verify organization access"),
		"expected actionable GitHub-auth error, got: {auth_err}"
	);

	// Database failure inside accessible_repositories returns a stable generic
	// storage error without leaking raw SQLx/SQLite details.
	sqlx::query("DROP TABLE repositories")
		.execute(&state.db)
		.await
		.unwrap();
	let db_err = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		db_err.contains("Repository storage is temporarily unavailable."),
		"expected generic storage error, got: {db_err}"
	);
	assert!(
		!db_err.contains("DB:") && !db_err.contains("no such table"),
		"raw SQLx error leaked: {db_err}"
	);
}

#[tokio::test]
async fn personal_key_link_rejects_organization_and_unknown_repos_and_allows_unlinking() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	mock_org_memberships(&github).await;
	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));
	let bob = user_context(&state, Some(2), Some(SITE_ORIGIN));

	let alice_key = alice
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Alice key".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-alice-scope-check-1234".to_owned(),
			))
		})
		.await
		.unwrap();

	// 1. Organization repo (301): active org admin Alice is rejected before any write.
	let org_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(301, alice_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(org_err.contains(ORG_PERSONAL_KEY_ERROR), "{org_err}");
	let org_links: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 301")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(org_links, 0);

	// Pre-existing legacy link on org repo 301 cannot be overwritten with a personal key,
	// and unlinking (empty key) by an active org admin succeeds.
	let bob_key = bob
		.with(|| {
			ScopedFuture::new(create_user_model_key(
				"Bob key".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-bob-legacy-link-5678".to_owned(),
			))
		})
		.await
		.unwrap();
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (301, 3, 'acme/core', $1)",
	)
	.bind(bob_key.id)
	.execute(&state.db)
	.await
	.unwrap();

	let overwrite_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(301, alice_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		overwrite_err.contains(ORG_PERSONAL_KEY_ERROR),
		"{overwrite_err}"
	);
	let linked_key_id: Option<i32> = sqlx::query_scalar(
		"SELECT model_key_id FROM repository_model_links WHERE repository_id = 301",
	)
	.fetch_optional(&state.db)
	.await
	.unwrap();
	assert_eq!(linked_key_id, Some(bob_key.id));

	// Unlinking the legacy personal link on the org repo succeeds.
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(301, String::new())))
		.await
		.unwrap();
	let org_links_after: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 301")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(org_links_after, 0);

	// 2. Unknown repo — unlinked installation (organization_id = NULL) and legacy
	// inferred User row with github_account_id = NULL.
	sqlx::query("UPDATE installations SET organization_id = NULL WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let unlinked_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, alice_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		unlinked_err.contains(UNKNOWN_OWNER_KEY_ERROR),
		"{unlinked_err}"
	);
	let unknown_links: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 101")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(unknown_links, 0);

	// Non-installer receives the standard permission error rather than leaking repo status.
	let bob_unknown_err = bob
		.with(|| ScopedFuture::new(set_repository_model_link(101, bob_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		bob_unknown_err.contains("You do not have permission to configure this repository."),
		"{bob_unknown_err}"
	);

	// Dashboard config classifies the unlinked repo as Unknown with no linked key.
	let dashboard_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	let unknown_status = dashboard_cfg.repository_status(101).unwrap();
	assert_eq!(unknown_status.scope, RepositoryModelKeyScope::Unknown);
	assert_eq!(unknown_status.linked_model_key_id, None);
	assert!(!unknown_status.using_organization_key);

	// Unlink authorisation on an Unknown repo:
	// - Unknown installer (Alice) CANNOT unlink someone else's (Bob's) link.
	// - The key owner (Bob) CAN unlink his own link through the RPC or /account.
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (101, 1, 'alice/app', $1)",
	)
	.bind(bob_key.id)
	.execute(&state.db)
	.await
	.unwrap();
	let unknown_installer_unlink_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, String::new())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		unknown_installer_unlink_err
			.contains("You do not have permission to configure this repository."),
		"{unknown_installer_unlink_err}"
	);
	let bob_link_preserved: Option<i32> = sqlx::query_scalar(
		"SELECT model_key_id FROM repository_model_links WHERE repository_id = 101",
	)
	.fetch_optional(&state.db)
	.await
	.unwrap();
	assert_eq!(bob_link_preserved, Some(bob_key.id));

	// Key owner (Bob) removes his own link through set_repository_model_link("", ...).
	bob.with(|| ScopedFuture::new(set_repository_model_link(101, String::new())))
		.await
		.unwrap();
	let unknown_links_after_bob: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 101")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(unknown_links_after_bob, 0);

	// Alice (as key owner of her own link) can still remove her own link on the Unknown repo.
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES (101, 1, 'alice/app', $1)",
	)
	.bind(alice_key.id)
	.execute(&state.db)
	.await
	.unwrap();
	alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, String::new())))
		.await
		.unwrap();
	let unknown_links_after: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 101")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(unknown_links_after, 0);

	// 3. Legacy inferred User row with github_account_id = NULL is still Unknown
	// even when linked to an organizations row with account_type = 'User'.
	let org_id: i32 = sqlx::query_scalar("SELECT id FROM organizations WHERE github_id = 101")
		.fetch_one(&state.db)
		.await
		.unwrap();
	sqlx::query(
		"UPDATE installations SET organization_id = $1, github_account_id = NULL WHERE id = 1",
	)
	.bind(org_id)
	.execute(&state.db)
	.await
	.unwrap();
	let null_owner_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, alice_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		null_owner_err.contains(UNKNOWN_OWNER_KEY_ERROR),
		"{null_owner_err}"
	);
	let legacy_cfg = alice
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	assert_eq!(
		legacy_cfg.repository_status(101).unwrap().scope,
		RepositoryModelKeyScope::Unknown
	);

	// 4. Linked organization with an unexpected account_type string.
	sqlx::query("UPDATE installations SET github_account_id = 101 WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	sqlx::query("UPDATE organizations SET account_type = 'Enterprise' WHERE id = $1")
		.bind(org_id)
		.execute(&state.db)
		.await
		.unwrap();
	let unexpected_type_err = alice
		.with(|| ScopedFuture::new(set_repository_model_link(101, alice_key.id.to_string())))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		unexpected_type_err.contains(UNKNOWN_OWNER_KEY_ERROR),
		"{unexpected_type_err}"
	);
}

#[tokio::test]
async fn dashboard_recovery_fills_null_owner_id_and_refreshes_account_type() {
	use std::sync::OnceLock;

	use monochange_app_api::github_app::GitHubAppAuth;
	use rsa::RsaPrivateKey;
	use rsa::pkcs1::EncodeRsaPrivateKey;
	use rsa::pkcs1::LineEnding;
	use rsa::rand_core::OsRng;

	static APP_KEY: OnceLock<String> = OnceLock::new();
	let pem = APP_KEY.get_or_init(|| {
		RsaPrivateKey::new(&mut OsRng, 2048)
			.unwrap()
			.to_pkcs1_pem(LineEnding::LF)
			.unwrap()
			.to_string()
	});

	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	mock_org_memberships(&github).await;
	let mut state_owned = (*test_state(&github, &provider).await).clone();

	// Installation 1 (alice/app): legacy NULL github_account_id and NULL organization_id.
	// Installation 3 (acme/core): legacy NULL github_account_id with stale github_account_type = 'User'.
	sqlx::query(
		"UPDATE installations SET github_account_id = NULL, organization_id = NULL WHERE id = 1",
	)
	.execute(&state_owned.db)
	.await
	.unwrap();
	sqlx::query(
		"UPDATE installations SET github_account_id = NULL, github_account_type = 'User' WHERE id = 3",
	)
	.execute(&state_owned.db)
	.await
	.unwrap();

	// Before recovery (no GitHub App client), both legacy NULL installations are Unknown.
	let unrecovered_state = Arc::new(state_owned.clone());
	let alice_before = user_context(&unrecovered_state, Some(1), Some(SITE_ORIGIN));
	let before_cfg = alice_before
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	assert_eq!(
		before_cfg.repository_status(101).unwrap().scope,
		RepositoryModelKeyScope::Unknown
	);
	assert_eq!(
		before_cfg.repository_status(301).unwrap().scope,
		RepositoryModelKeyScope::Unknown
	);

	// Configure GitHub App client so dashboard resync recovers both installations live.
	let alice_lookup = github
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1001");
			then.json_body(serde_json::json!({
				"account": {"id": 101, "login": "alice", "type": "User"}
			}));
		})
		.await;
	let acme_lookup = github
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1003");
			then.json_body(serde_json::json!({
				"account": {"id": 5001, "login": "acme", "type": "Organization"}
			}));
		})
		.await;
	state_owned.github_app = Some(GitHubAppAuth::new(
		"123",
		pem,
		"test-only-webhook-secret",
		&github.base_url(),
	));
	let recovered_state = Arc::new(state_owned);
	let alice_after = user_context(&recovered_state, Some(1), Some(SITE_ORIGIN));

	let after_cfg = alice_after
		.with(|| ScopedFuture::new(list_dashboard_model_config()))
		.await
		.unwrap();
	alice_lookup.assert_calls_async(1).await;
	acme_lookup.assert_calls_async(1).await;

	assert_eq!(
		after_cfg.repository_status(101).unwrap().scope,
		RepositoryModelKeyScope::User
	);
	assert_eq!(
		after_cfg.repository_status(301).unwrap().scope,
		RepositoryModelKeyScope::Organization
	);

	// Verify DB rows have both github_account_id filled and stale github_account_type refreshed.
	let (inst1_account_id, inst1_type): (Option<i64>, String) = sqlx::query_as(
		"SELECT github_account_id, github_account_type FROM installations WHERE id = 1",
	)
	.fetch_one(&recovered_state.db)
	.await
	.unwrap();
	assert_eq!(inst1_account_id, Some(101));
	assert_eq!(inst1_type, "User");

	let (inst3_account_id, inst3_type): (Option<i64>, String) = sqlx::query_as(
		"SELECT github_account_id, github_account_type FROM installations WHERE id = 3",
	)
	.fetch_one(&recovered_state.db)
	.await
	.unwrap();
	assert_eq!(inst3_account_id, Some(5001));
	assert_eq!(inst3_type, "Organization");
}

#[tokio::test]
async fn a_repository_row_creates_and_links_a_key_in_one_step() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let state = test_state(&github, &provider).await;
	let alice = user_context(&state, Some(1), Some(SITE_ORIGIN));

	let created = alice
		.with(|| {
			ScopedFuture::new(create_and_link_user_model_key(
				101,
				"Row key".to_owned(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-row-secret-4321".to_owned(),
			))
		})
		.await
		.unwrap();
	assert_eq!(created.key_hint, "4321");

	let links = alice
		.with(|| ScopedFuture::new(list_user_model_key_links()))
		.await
		.unwrap();
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].repository_id, 101);

	// A key that can't be saved links nothing.
	let error = alice
		.with(|| {
			ScopedFuture::new(create_and_link_user_model_key(
				101,
				String::new(),
				"openrouter".to_owned(),
				String::new(),
				"deepseek/deepseek-v4.1-flash".to_owned(),
				"sk-row-secret-8765".to_owned(),
			))
		})
		.await;
	assert!(error.is_err());
	let keys = alice
		.with(|| ScopedFuture::new(list_user_model_keys()))
		.await
		.unwrap();
	assert_eq!(keys.len(), 1);
}
