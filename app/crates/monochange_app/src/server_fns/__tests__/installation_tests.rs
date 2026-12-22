//! Repository setup requires a verified GitHub App identity.

#![cfg(not(target_arch = "wasm32"))]
// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use httpmock::Method;
use httpmock::MockServer;
use monochange_app_db::sql;

use super::*;
use crate::tests::connect;
use crate::tests::workspace_state;

fn mock_metadata<'a>(
	server: &'a MockServer,
	status: u16,
	body: &serde_json::Value,
) -> httpmock::Mock<'a> {
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/app")
			.header_exists("authorization");
		then.status(status).json_body(body.clone());
	})
}

#[tokio::test]
async fn the_link_opens_the_configured_apps_installation_page() {
	let server = MockServer::start();
	let metadata = mock_metadata(&server, 200, &serde_json::json!({"slug": "test-app"}));
	let state = workspace_state(Some(&server)).await;
	let link = installation_link(&state).await.unwrap().unwrap();
	let url = url::Url::parse(&link.url).unwrap();

	assert_eq!(
		&url[..url::Position::AfterPath],
		"https://github.com/apps/test-app/installations/new"
	);
	let nonce = url
		.query_pairs()
		.find(|(name, _)| name == "state")
		.unwrap()
		.1
		.into_owned();
	let verified = oauth::verify_login_state(
		&state.jwt_secret,
		&axum_extra::extract::cookie::CookieJar::new().add(link.cookie),
		&nonce,
	)
	.unwrap();
	assert_eq!(verified.intent, oauth::OAuthIntent::Install);
	assert!(verified.code_verifier.is_none());
	metadata.assert();
}

#[tokio::test]
async fn a_deployment_without_an_app_has_no_link() {
	let state = workspace_state(None).await;

	assert!(installation_link(&state).await.unwrap().is_none());
}

#[tokio::test]
async fn a_failed_app_request_is_refused_without_its_response_body() {
	let server = MockServer::start();
	let metadata = mock_metadata(
		&server,
		503,
		&serde_json::json!({"message": "test-only-sensitive-response"}),
	);
	let state = workspace_state(Some(&server)).await;
	let error = installation_link(&state).await.unwrap_err().to_string();

	assert!(error.contains("503"), "{error}");
	assert!(!error.contains("test-only-sensitive-response"), "{error}");
	metadata.assert();
}

#[tokio::test]
async fn invalid_app_metadata_is_refused() {
	let server = MockServer::start();
	let metadata = mock_metadata(&server, 200, &serde_json::json!({"slug": "../another-app"}));
	let state = workspace_state(Some(&server)).await;
	let error = installation_link(&state).await.unwrap_err().to_string();

	assert!(error.contains("could not be loaded"), "{error}");
	metadata.assert();
}

// ── Permission updates ──

fn mock_app(server: &MockServer, status: u16) -> httpmock::Mock<'_> {
	mock_metadata(
		server,
		status,
		&serde_json::json!({
			"slug": "test-app",
			"permissions": {"actions": "write", "checks": "write", "contents": "write", "members": "read", "metadata": "read", "organization_projects": "read", "pull_requests": "write"},
		}),
	)
}

fn mock_installation<'a>(
	server: &'a MockServer,
	installation_id: i64,
	status: u16,
	permissions: &serde_json::Value,
) -> httpmock::Mock<'a> {
	server.mock(|when, then| {
		when.method(Method::GET)
			.path(format!("/app/installations/{installation_id}"));
		then.status(status).json_body(serde_json::json!({
			"id": installation_id,
			"account": {"id": installation_id, "login": "account", "type": "User"},
			"permissions": permissions,
		}));
	})
}

#[tokio::test]
async fn installations_behind_the_app_permissions_link_to_their_review_page() {
	let server = MockServer::start();
	let app = mock_app(&server, 200);
	let personal = mock_installation(
		&server,
		11,
		200,
		&serde_json::json!({"checks": "read", "contents": "write", "metadata": "read", "pull_requests": "read"}),
	);
	let organization = mock_installation(
		&server,
		22,
		200,
		&serde_json::json!({"actions": "write", "checks": "write", "contents": "write", "members": "read", "metadata": "read", "organization_projects": "read", "pull_requests": "write"}),
	);
	let membership = server.mock(|when, then| {
		when.method(Method::GET)
			.path("/user/memberships/orgs/acme")
			.header("authorization", "Bearer test-only-token");
		then.status(200).json_body(
			serde_json::json!({"state": "active", "role": "admin", "organization": {"id":22}}),
		);
	});
	let state = workspace_state(Some(&server)).await;
	connect(&state, 11, "alice", "User").await;
	connect(&state, 22, "acme", "Organization").await;

	assert_eq!(
		permission_updates(&state, 1).await.unwrap(),
		vec![PermissionUpdate {
			account: "alice".to_string(),
			review_url: "https://github.com/settings/installations/11".to_string(),
			missing: "Actions: write (now none), Checks: write (now read), Pull requests: write (now read)"
				.to_string(),
		}],
	);
	app.assert_calls(1);
	personal.assert_calls(1);
	organization.assert_calls(1);
	membership.assert_calls(1);
}

#[tokio::test]
async fn organization_installations_review_on_the_organization_settings_page() {
	let server = MockServer::start();
	mock_app(&server, 200);
	mock_installation(&server, 22, 200, &serde_json::json!({"metadata": "read"}));
	server.mock(|when, then| {
		when.method(Method::GET).path("/user/memberships/orgs/acme");
		then.status(200).json_body(
			serde_json::json!({"state": "active", "role": "admin", "organization": {"id":22}}),
		);
	});
	let state = workspace_state(Some(&server)).await;
	connect(&state, 22, "acme", "Organization").await;
	let updates = permission_updates(&state, 1).await.unwrap();

	assert_eq!(updates.len(), 1);
	assert_eq!(
		updates[0].review_url,
		"https://github.com/organizations/acme/settings/installations/22"
	);
	assert!(
		updates[0].missing.contains("Members: read (now none)"),
		"{}",
		updates[0].missing
	);
}

#[tokio::test]
async fn failed_installation_lookups_leave_only_that_account_out() {
	let server = MockServer::start();
	mock_app(&server, 200);
	mock_installation(&server, 11, 404, &serde_json::json!({}));
	mock_installation(&server, 33, 200, &serde_json::json!({"metadata": "read"}));
	let state = workspace_state(Some(&server)).await;
	connect(&state, 11, "alice", "User").await;
	connect(&state, 33, "alice-two", "User").await;
	let updates = permission_updates(&state, 1).await.unwrap();

	assert_eq!(
		updates
			.iter()
			.map(|update| update.account.as_str())
			.collect::<Vec<_>>(),
		vec!["alice-two"]
	);
}

#[tokio::test]
async fn permission_updates_are_empty_when_nothing_can_be_checked() {
	// No configured app.
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	assert!(permission_updates(&state, 1).await.unwrap().is_empty());

	// An account without installations never asks GitHub.
	let server = MockServer::start();
	let app = mock_app(&server, 200);
	let state = workspace_state(Some(&server)).await;
	connect(&state, 11, "alice", "User").await;
	assert!(permission_updates(&state, 2).await.unwrap().is_empty());
	app.assert_calls(0);

	// A failed app lookup hides the notice instead of failing its page.
	let failing = MockServer::start();
	let app = mock_app(&failing, 500);
	let installation = mock_installation(&failing, 11, 200, &serde_json::json!({}));
	let state = workspace_state(Some(&failing)).await;
	connect(&state, 11, "alice", "User").await;
	assert!(permission_updates(&state, 1).await.unwrap().is_empty());
	app.assert_calls(1);
	installation.assert_calls(0);
}

// ── Frozen release cuts ──

#[tokio::test]
async fn busy_repositories_are_suggested_for_release_cuts() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	let now = chrono::Utc::now().timestamp();
	let repository: i64 =
		sql::query("SELECT github_repo_id FROM repositories WHERE github_full_name = 'alice/one'")
			.one(&state.db)
			.await
			.unwrap();

	// 8 pull requests merged within 40 minutes.
	for index in 0..8 {
		monochange_app_db::velocity::record_merged_pull_request(
			&state.db,
			repository,
			index + 1,
			"main",
			now - (7 - index) * 300,
		)
		.await
		.unwrap();
	}

	let suggestions = release_cut_suggestions(&state, 1).await.unwrap();
	assert_eq!(suggestions.len(), 1);
	assert_eq!(suggestions[0].repository, "alice/one");
	assert_eq!(suggestions[0].peak_prs_in_hour, 8);
	assert!(suggestions[0].agent_prompt.contains("alice/one"));
	assert!(
		release_cut_suggestions(&state, 2).await.unwrap().is_empty(),
		"another account's repositories are not suggested"
	);
}

#[tokio::test]
async fn a_setup_pull_request_needs_a_repository_of_the_account() {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;

	for (user_id, repository) in [(1, "other/secret"), (2, "alice/one")] {
		let error = open_release_cut_setup_pr(&state, user_id, repository)
			.await
			.unwrap_err()
			.to_string();
		assert_eq!(
			error,
			format!("Repository `{repository}` is not accessible.")
		);
	}

	sql::query("UPDATE installations SET target_type = 'suspended'")
		.execute(&state.db)
		.await
		.unwrap();
	let error = open_release_cut_setup_pr(&state, 1, "ALICE/one")
		.await
		.unwrap_err()
		.to_string();
	assert!(error.contains("suspended"), "{error}");
}
