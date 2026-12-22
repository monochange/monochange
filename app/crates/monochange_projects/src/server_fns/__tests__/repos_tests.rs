//! Repository access uses the same authenticated session as the dashboard.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::http::Request;
use axum::http::header::COOKIE;
use httpmock::Method::GET;
use httpmock::MockServer;
use leptos::prelude::*;
use leptos::reactive::computed::ScopedFuture;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::create_token;
use monochange_app_api::oauth;
use monochange_app_db::sql;

use super::get_repo;
use super::list_repos;

async fn state() -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sql::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', 'test-only-token'), (2, 202, 'bob', 'test-only-token')").execute(&db).await.unwrap();
	sql::query("INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type) VALUES (1, 1, 1001, 'alice', 'User'), (2, 2, 1002, 'bob', 'User')").execute(&db).await.unwrap();
	sql::query("INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private) VALUES (1, 11, 'alice/public', 0), (1, 12, 'alice/private', 1), (2, 21, 'bob/private', 1)").execute(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "repository-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	Arc::new(AppState::new(db, secrets).unwrap())
}

fn context(state: Arc<AppState>, cookie: Option<String>) -> Owner {
	let owner = Owner::new();
	let mut request = Request::new(());

	if let Some(cookie) = cookie {
		request
			.headers_mut()
			.insert(COOKIE, cookie.parse().unwrap());
	}

	let (parts, ()) = request.into_parts();
	owner.with(|| {
		provide_context(state);
		provide_context(parts);
	});
	owner
}

fn session(state: &AppState, user_id: i32) -> String {
	let token = create_token(&state.jwt_secret, user_id, 101, "alice", 0).unwrap();
	format!("{}={token}", oauth::SESSION_COOKIE_NAME)
}

#[tokio::test]
async fn signed_in_user_sees_own_public_and_private_repositories() {
	let state = state().await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let mut repos = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();
	repos.sort_by(|a, b| a.github_full_name.cmp(&b.github_full_name));
	assert_eq!(repos.len(), 2);
	assert_eq!(repos[0].github_full_name, "alice/private");
	assert!(repos[0].github_private);

	assert_eq!(repos[1].github_full_name, "alice/public");
	assert!(!repos[1].github_private);
}

#[tokio::test]
async fn repository_lookup_cannot_reveal_another_users_repository() {
	let state = state().await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let own = owner
		.with(|| ScopedFuture::new(get_repo("alice/private".to_string())))
		.await
		.unwrap();
	assert_eq!(own.unwrap().github_full_name, "alice/private");
	assert!(
		owner
			.with(|| ScopedFuture::new(get_repo("bob/private".to_string())))
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn signed_out_user_cannot_list_connected_repositories() {
	let owner = context(state().await, None);
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn invalid_session_is_an_error_and_legacy_cookie_does_not_authorize_access() {
	let state = state().await;
	let owner = context(
		state.clone(),
		Some(format!("{}=invalid-token", oauth::SESSION_COOKIE_NAME)),
	);
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap_err()
			.to_string()
			.contains("Invalid session")
	);
	let token = create_token(&state.jwt_secret, 1, 101, "alice", 0).unwrap();
	let owner = context(state, Some(format!("monochange_session={token}")));
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn suspended_installation_is_visible_as_suspended() {
	let state = state().await;
	sql::query("UPDATE installations SET target_type = 'suspended' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let repos = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();
	assert_eq!(repos.len(), 2);
	assert!(repos.iter().all(|repo| repo.installation_suspended));
}

async fn organization_state(server: &MockServer) -> Arc<AppState> {
	let state = state().await;
	sql::query("INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type) VALUES (3, 1, 1003, 'team', 'Organization')").execute(&state.db).await.unwrap();
	sql::query("INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private) VALUES (3, 31, 'team/private', 1), (3, 32, 'team/second', 1)").execute(&state.db).await.unwrap();
	sql::query("INSERT INTO organizations (id, provider, github_id, github_login, account_type) VALUES (3, 'github', 5001, 'team', 'Organization')").execute(&state.db).await.unwrap();
	sql::query("UPDATE installations SET organization_id = 3 WHERE id = 3")
		.execute(&state.db)
		.await
		.unwrap();
	let mut state = (*state).clone();
	state.github_api_origin = server.base_url();
	Arc::new(state)
}

#[tokio::test]
async fn organization_repositories_require_current_active_owner_membership() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET)
				.path("/user/memberships/orgs/team")
				.header("authorization", "Bearer test-only-token");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;
	let state = organization_state(&server).await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let repositories = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();
	assert_eq!(repositories.len(), 4);
	assert_eq!(
		repositories
			.iter()
			.filter(|repository| repository.installation_login == "team")
			.count(),
		2
	);

	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn organization_membership_cannot_authorize_a_different_stable_account() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":9001}}),
			);
		})
		.await;
	let state = organization_state(&server).await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let repositories = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();
	assert_eq!(repositories.len(), 2);
	assert!(
		repositories
			.iter()
			.all(|repository| repository.installation_login == "alice")
	);
	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn organization_membership_must_include_the_stable_account_id() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(serde_json::json!({"state":"active","role":"admin"}));
		})
		.await;
	let state = organization_state(&server).await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.is_err()
	);
	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn one_membership_response_cannot_authorize_two_accounts_with_the_same_login() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;
	let state = organization_state(&server).await;
	sql::query("INSERT INTO organizations (id, provider, github_id, github_login, account_type) VALUES (4, 'github', 9001, 'team', 'Organization')").execute(&state.db).await.unwrap();
	sql::query("INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type, organization_id) VALUES (4, 1, 1004, 'team', 'Organization', 4)").execute(&state.db).await.unwrap();
	sql::query("INSERT INTO repositories (installation_id, github_repo_id, github_full_name) VALUES (4, 41, 'team/stale')").execute(&state.db).await.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let repositories = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();
	assert_eq!(repositories.len(), 4);
	assert!(
		!repositories
			.iter()
			.any(|repository| repository.github_full_name == "team/stale")
	);
	membership.assert_calls_async(2).await;
}

#[tokio::test]
async fn organization_repositories_wait_for_a_stable_provider_identity() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;
	let state = organization_state(&server).await;
	sql::query("UPDATE installations SET organization_id = NULL WHERE id = 3")
		.execute(&state.db)
		.await
		.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	assert_eq!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.len(),
		2
	);
	membership.assert_calls_async(0).await;
}

#[tokio::test]
async fn organization_identity_must_belong_to_the_github_provider() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;
	let state = organization_state(&server).await;
	sql::query("UPDATE organizations SET provider = 'other' WHERE id = 3")
		.execute(&state.db)
		.await
		.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	assert_eq!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.len(),
		2
	);
	membership.assert_calls_async(0).await;
}

#[tokio::test]
async fn other_providers_cannot_grant_github_repository_access() {
	let state = state().await;
	sql::query("UPDATE repositories SET provider = 'other' WHERE github_repo_id = 11")
		.execute(&state.db)
		.await
		.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state.clone(), Some(cookie));
	assert_eq!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.len(),
		1
	);
	sql::query("UPDATE installations SET provider = 'other' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn one_user_token_checks_repositories_from_multiple_organizations() {
	let server = MockServer::start_async().await;
	let team_membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;
	let second_membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/second-team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5002}}),
			);
		})
		.await;
	let state = organization_state(&server).await;
	sql::query(
		"INSERT INTO installations (
			id, user_id, github_installation_id, github_account_login, github_account_type
		 ) VALUES (4, 1, 1004, 'second-team', 'Organization')",
	)
	.execute(&state.db)
	.await
	.unwrap();
	sql::query("INSERT INTO organizations (id, provider, github_id, github_login, account_type) VALUES (4, 'github', 5002, 'second-team', 'Organization')").execute(&state.db).await.unwrap();
	sql::query("UPDATE installations SET organization_id = 4 WHERE id = 4")
		.execute(&state.db)
		.await
		.unwrap();
	sql::query(
		"INSERT INTO repositories (
			installation_id, github_repo_id, github_full_name, github_private
		 ) VALUES (4, 41, 'second-team/private', 1)",
	)
	.execute(&state.db)
	.await
	.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));

	let repositories = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();

	assert_eq!(repositories.len(), 5);
	assert!(
		repositories
			.iter()
			.any(|repository| repository.github_full_name == "second-team/private")
	);
	team_membership.assert_calls_async(1).await;
	second_membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn ordinary_or_pending_members_cannot_read_organization_repositories() {
	for (state_value, role) in [
		("active", "member"),
		("pending", "admin"),
		("pending", "member"),
	] {
		let server = MockServer::start_async().await;
		let membership = server
			.mock_async(|when, then| {
				when.method(GET).path("/user/memberships/orgs/team");
				then.json_body(
					serde_json::json!({"state":state_value,"role":role,"organization":{"id":5001}}),
				);
			})
			.await;
		let state = organization_state(&server).await;
		let cookie = session(&state, 1);
		let owner = context(state, Some(cookie));
		let repositories = owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap();
		assert_eq!(repositories.len(), 2);
		assert!(
			repositories
				.iter()
				.all(|repository| repository.installation_login == "alice")
		);
		assert!(
			owner
				.with(|| ScopedFuture::new(get_repo("team/private".to_string())))
				.await
				.unwrap()
				.is_none()
		);
		membership.assert_calls_async(2).await;
	}
}

#[tokio::test]
async fn removed_organization_member_cannot_read_organization_repositories() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.status(404);
		})
		.await;
	let state = organization_state(&server).await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let repositories = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap();
	assert_eq!(repositories.len(), 2);
	assert!(
		repositories
			.iter()
			.all(|repository| repository.installation_login == "alice")
	);

	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn expired_oauth_token_requires_sign_in_instead_of_exposing_organization_repositories() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.status(401);
		})
		.await;
	let state = organization_state(&server).await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let error = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap_err();
	assert!(error.to_string().contains("sign in again"));
	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn provider_failure_is_a_repository_error_instead_of_an_empty_workspace() {
	for status in [403, 500] {
		let server = MockServer::start_async().await;
		let membership = server
			.mock_async(|when, then| {
				when.method(GET).path("/user/memberships/orgs/team");
				then.status(status);
			})
			.await;
		let state = organization_state(&server).await;
		let cookie = session(&state, 1);
		let owner = context(state, Some(cookie));
		let error = owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap_err();
		assert!(
			error
				.to_string()
				.contains("organization access could not be verified")
		);

		membership.assert_calls_async(1).await;
	}
}

#[tokio::test]
async fn malformed_membership_is_a_repository_error() {
	let server = MockServer::start_async().await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(serde_json::json!({"state":"active"}));
		})
		.await;
	let state = organization_state(&server).await;
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let error = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap_err();
	assert!(
		error
			.to_string()
			.contains("organization access could not be verified")
	);
	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn missing_oauth_token_requires_sign_in_without_a_provider_request() {
	let server = MockServer::start_async().await;
	let outbound = server
		.mock_async(|when, then| {
			when.any_request();
			then.status(500);
		})
		.await;
	let state = organization_state(&server).await;
	sql::query("UPDATE users SET github_access_token = '' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	let error = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap_err();
	assert!(error.to_string().contains("sign in again"));

	outbound.assert_calls_async(0).await;
}

#[tokio::test]
async fn deleted_user_and_mismatched_identity_cannot_use_an_old_session() {
	let state = state().await;
	let token = create_token(&state.jwt_secret, 1, 202, "bob", 0).unwrap();
	let owner = context(
		state.clone(),
		Some(format!("{}={token}", oauth::SESSION_COOKIE_NAME)),
	);
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap_err()
			.to_string()
			.contains("Invalid session")
	);
	let cookie = session(&state, 1);
	sql::query("DELETE FROM users WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let owner = context(state, Some(cookie));
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap_err()
			.to_string()
			.contains("Invalid session")
	);
}

#[tokio::test]
async fn unknown_installation_account_type_cannot_grant_repository_access() {
	let state = state().await;
	sql::query("UPDATE installations SET github_account_type = 'Unknown' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn personal_repositories_do_not_need_a_provider_membership_request() {
	let server = MockServer::start_async().await;
	let outbound = server
		.mock_async(|when, then| {
			when.any_request();
			then.status(500);
		})
		.await;
	let state = state().await;
	sql::query("UPDATE users SET github_access_token = '' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	let mut state = (*state).clone();
	state.github_api_origin = server.base_url();
	let state = Arc::new(state);
	let cookie = session(&state, 1);

	let owner = context(state, Some(cookie));
	assert_eq!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap()
			.len(),
		2
	);
	outbound.assert_calls_async(0).await;
}

#[tokio::test]
async fn invalid_provider_origin_is_an_explicit_repository_error() {
	let server = MockServer::start_async().await;
	let state = organization_state(&server).await;
	let mut state = (*state).clone();
	state.github_api_origin = "not a URL".to_string();
	let state = Arc::new(state);
	let cookie = session(&state, 1);
	let owner = context(state, Some(cookie));
	assert!(
		owner
			.with(|| ScopedFuture::new(list_repos()))
			.await
			.unwrap_err()
			.to_string()
			.contains("organization access could not be verified")
	);
}

#[tokio::test]
async fn database_failure_cannot_be_reported_as_an_empty_workspace() {
	let missing_table = state().await;
	let cookie = session(&missing_table, 1);
	sql::query("DROP TABLE repositories")
		.execute(&missing_table.db)
		.await
		.unwrap();
	let owner = context(missing_table, Some(cookie));
	let missing_err = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		missing_err.contains("Repository storage is temporarily unavailable."),
		"unexpected missing-table error: {missing_err}"
	);
	assert!(
		!missing_err.contains("DB:") && !missing_err.contains("no such table"),
		"raw database error leaked: {missing_err}"
	);

	let without_users = state().await;
	let cookie = session(&without_users, 1);
	without_users
		.db
		.run_script("ALTER TABLE users RENAME TO users_unavailable")
		.await
		.unwrap();

	let owner = context(without_users, Some(cookie));
	let session_err = owner
		.with(|| ScopedFuture::new(list_repos()))
		.await
		.unwrap_err()
		.to_string();
	assert!(
		session_err.contains("storage is temporarily unavailable."),
		"unexpected session error: {session_err}"
	);
	assert!(
		!session_err.contains("DB:") && !session_err.contains("no such table"),
		"raw database error leaked: {session_err}"
	);
}

#[tokio::test]
async fn concurrent_organization_owner_checks_coalesce_without_stale_caching() {
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	let hits = Arc::new(AtomicUsize::new(0));
	let hits_for_handler = Arc::clone(&hits);
	let router = axum::Router::new().route(
		"/user/memberships/orgs/team",
		axum::routing::get(move || {
			let hits = Arc::clone(&hits_for_handler);
			async move {
				hits.fetch_add(1, Ordering::SeqCst);
				tokio::time::sleep(std::time::Duration::from_millis(80)).await;
				axum::Json(serde_json::json!({
					"state": "active",
					"role": "admin",
					"organization": {"id": 5001}
				}))
			}
		}),
	);
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let server_task = tokio::spawn(async move {
		axum::serve(listener, router).await.unwrap();
	});

	let unused_mock = MockServer::start_async().await;
	let mut state_owned = (*organization_state(&unused_mock).await).clone();
	state_owned.github_api_origin = format!("http://{address}");
	let state = Arc::new(state_owned);

	// Four concurrent checks for the same `(org, id, token)` coalesce into one live GitHub request.
	let (r1, r2, r3, r4) = tokio::join!(
		super::organization_owner(&state, "gho_same_token", "team", 5001),
		super::organization_owner(&state, "gho_same_token", "TEAM", 5001),
		super::organization_owner(&state, "gho_same_token", "team", 5001),
		super::organization_owner(&state, "gho_same_token", "team", 5001),
	);
	assert!(r1.unwrap());
	assert!(r2.unwrap());
	assert!(r3.unwrap());
	assert!(r4.unwrap());
	assert_eq!(
		hits.load(Ordering::SeqCst),
		1,
		"concurrent identical org-owner checks should coalesce into one live request"
	);

	// A subsequent sequential call performs a fresh live check (zero cross-request staleness).
	assert!(
		super::organization_owner(&state, "gho_same_token", "team", 5001)
			.await
			.unwrap()
	);
	assert_eq!(
		hits.load(Ordering::SeqCst),
		2,
		"sequential org-owner check must hit GitHub freshly without stale caching"
	);

	server_task.abort();
}
