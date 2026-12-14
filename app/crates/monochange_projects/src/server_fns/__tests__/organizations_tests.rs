//! Organisations and projects are scoped to the repositories a user manages.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;
use std::sync::OnceLock;

use axum::http::Request;
use axum::http::header::COOKIE;
use axum::http::header::LOCATION;
use httpmock::Method::GET;
use httpmock::MockServer;
use leptos::prelude::*;
use leptos::reactive::computed::ScopedFuture;
use leptos_axum::ResponseOptions;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::create_token;
use monochange_app_api::github_app::GitHubAppAuth;
use monochange_app_api::oauth;
use monochange_app_db::projects::AccountIdentity;
use monochange_app_db::projects::GITHUB;
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs1::LineEnding;
use rsa::rand_core::OsRng;

use super::create_project;
use super::delete_project;
use super::list_organizations;
use super::organization_overview;
use super::project_overview;
use super::update_project;

/// Alice owns her personal account and the `team` organisation; Bob's
/// installation predates organisations and is not linked yet.
async fn state(server: &MockServer) -> Arc<AppState> {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sqlx::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', 'test-only-token'), (2, 202, 'bob', 'test-only-token')").execute(&db).await.unwrap();
	sqlx::query("INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type) VALUES (1, 1, 1001, 'alice', 'User'), (2, 2, 1002, 'bob', 'User'), (3, 1, 1003, 'team', 'Organization')").execute(&db).await.unwrap();
	sqlx::query("INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private) VALUES (1, 11, 'alice/api', 0), (1, 12, 'alice/web', 1), (2, 21, 'bob/private', 1), (3, 31, 'team/app', 1)").execute(&db).await.unwrap();
	let mut connection = db.acquire().await.unwrap();

	for (installation, external_id, login, account_type) in
		[(1, 101, "alice", "User"), (3, 5001, "team", "Organization")]
	{
		monochange_app_db::projects::link_installation_organization(
			&mut connection,
			installation,
			&AccountIdentity {
				provider: GITHUB.to_owned(),
				external_id,
				login: login.to_owned(),
				account_type: account_type.to_owned(),
				avatar_url: None,
			},
		)
		.await
		.unwrap();
	}
	drop(connection);
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "organization-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_api_origin = server.base_url();
	Arc::new(state)
}

async fn owner_of_team(server: &MockServer) {
	server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;
}

fn context(state: &Arc<AppState>, user_id: Option<i32>) -> (Owner, ResponseOptions) {
	let owner = Owner::new();
	let response = ResponseOptions::default();
	let mut request = Request::new(());

	if let Some(user_id) = user_id {
		let (github_id, login) = if user_id == 1 {
			(101, "alice")
		} else {
			(202, "bob")
		};

		let token = create_token(&state.jwt_secret, user_id, github_id, login, 0).unwrap();
		request.headers_mut().insert(
			COOKIE,
			format!("{}={token}", oauth::SESSION_COOKIE_NAME)
				.parse()
				.unwrap(),
		);
	}

	let (parts, ()) = request.into_parts();
	owner.with(|| {
		provide_context(state.clone());
		provide_context(parts);
		provide_context(response.clone());
	});
	(owner, response)
}

fn location(response: &ResponseOptions) -> Option<String> {
	response
		.0
		.read()
		.unwrap()
		.headers
		.get(LOCATION)
		.map(|value| value.to_str().unwrap().to_owned())
}

fn repositories(names: &[&str]) -> Vec<String> {
	names.iter().map(|name| (*name).to_owned()).collect()
}

async fn create(
	owner: &Owner,
	organization: &str,
	name: &str,
	names: &[&str],
) -> Result<(), server_fn::ServerFnError> {
	owner
		.with(|| {
			ScopedFuture::new(create_project(
				organization.to_owned(),
				name.to_owned(),
				"Billing apps".to_owned(),
				repositories(names),
			))
		})
		.await
}

fn message(error: &server_fn::ServerFnError) -> String {
	crate::error::action_error(error)
}

#[tokio::test]
async fn signed_out_visitors_have_no_organisations() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (owner, _) = context(&state, None);
	assert!(
		owner
			.with(|| ScopedFuture::new(list_organizations()))
			.await
			.unwrap()
			.is_empty()
	);
	assert!(
		owner
			.with(|| ScopedFuture::new(organization_overview("alice".to_owned())))
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn organisations_group_the_repositories_a_user_manages() {
	let server = MockServer::start_async().await;
	owner_of_team(&server).await;
	let state = state(&server).await;
	let (owner, _) = context(&state, Some(1));
	let organizations = owner
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	let summary: Vec<_> = organizations
		.iter()
		.map(|organization| {
			(
				organization.login.as_str(),
				organization.personal,
				organization.supports_projects,
				organization.repositories.len(),
			)
		})
		.collect();
	assert_eq!(
		summary,
		[("alice", true, true, 2), ("team", false, true, 1)]
	);
	assert_eq!(organizations[0].path(), "/projects/alice");

	assert!(
		organizations
			.iter()
			.all(|organization| organization.login != "bob")
	);
}

#[tokio::test]
async fn reused_organization_logins_cannot_expose_or_mutate_the_previous_tenant() {
	let server = MockServer::start_async().await;
	owner_of_team(&server).await;
	let state = state(&server).await;
	// The previous owner renamed on GitHub before its stored login was refreshed.
	sqlx::query("INSERT INTO organizations (id, provider, github_id, github_login, account_type) VALUES (0, 'github', 50, 'TEAM', 'Organization')")
		.execute(&state.db)
		.await
		.unwrap();
	sqlx::query("INSERT INTO projects (id, organization_id, slug, name, description) VALUES (10, 0, 'invoices', 'Victim invoices', 'Private billing')")
		.execute(&state.db)
		.await
		.unwrap();
	let (owner, _) = context(&state, Some(1));
	let organizations = owner
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	let team = organizations
		.iter()
		.find(|organization| organization.login == "team")
		.unwrap();
	assert!(team.projects.is_empty());
	assert!(
		owner
			.with(|| ScopedFuture::new(project_overview("team".to_owned(), "invoices".to_owned())))
			.await
			.unwrap()
			.is_none()
	);

	for result in [
		owner
			.with(|| {
				ScopedFuture::new(update_project(
					"team".to_owned(),
					"invoices".to_owned(),
					"Stolen".to_owned(),
					String::new(),
					repositories(&["team/app"]),
				))
			})
			.await,
		owner
			.with(|| ScopedFuture::new(delete_project("team".to_owned(), "invoices".to_owned())))
			.await,
	] {
		assert_eq!(
			message(&result.unwrap_err()),
			"That organization or project isn't available to you."
		);
	}

	create(&owner, "team", "Invoices", &["team/app"])
		.await
		.unwrap();
	let projects: Vec<(i32, String)> =
		sqlx::query_as("SELECT organization_id, name FROM projects ORDER BY id")
			.fetch_all(&state.db)
			.await
			.unwrap();
	let current_id: i32 =
		sqlx::query_scalar("SELECT organization_id FROM installations WHERE id = 3")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(
		projects,
		[
			(0, "Victim invoices".to_owned()),
			(current_id, "Invoices".to_owned())
		]
	);
	assert!(
		monochange_app_api::feedback::public_project(&state, "team", "invoices")
			.await
			.is_err()
	);
}

#[tokio::test]
async fn organizations_with_colliding_logins_are_not_grouped_into_one_tenant() {
	let server = MockServer::start_async().await;
	owner_of_team(&server).await;
	let state = state(&server).await;
	sqlx::query("UPDATE installations SET github_account_login = 'team' WHERE id = 1")
		.execute(&state.db)
		.await
		.unwrap();
	sqlx::query("UPDATE organizations SET github_login = 'team' WHERE github_id = 101")
		.execute(&state.db)
		.await
		.unwrap();
	let (owner, _) = context(&state, Some(1));
	let organizations = owner
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert_eq!(organizations.len(), 2);
	let mut repository_counts: Vec<usize> = organizations
		.iter()
		.map(|organization| organization.repositories.len())
		.collect();
	repository_counts.sort_unstable();
	assert_eq!(repository_counts, [1, 2]);
	assert!(
		owner
			.with(|| ScopedFuture::new(organization_overview("team".to_owned())))
			.await
			.is_err()
	);
}

#[rstest::rstest]
#[case(5001, true)]
#[case(9001, false)]
#[tokio::test]
async fn legacy_organization_identity_is_resolved_before_membership_authorizes_access(
	#[case] membership_id: i64,
	#[case] visible: bool,
) {
	let server = MockServer::start_async().await;
	let account = server
		.mock_async(|when, then| {
			when.method(GET)
				.path("/app/installations/1003")
				.header_exists("authorization");
			then.json_body(serde_json::json!({
				"account": {"id": 5001, "login": "team", "type": "Organization"}
			}));
		})
		.await;
	let membership = server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":membership_id}}),
			);
		})
		.await;
	let mut configured = (*state(&server).await).clone();
	configured.github_app = Some(test_app(&server));
	let state = Arc::new(configured);
	sqlx::query("UPDATE installations SET organization_id = NULL WHERE id = 3")
		.execute(&state.db)
		.await
		.unwrap();
	let (owner, _) = context(&state, Some(1));
	let organizations = owner
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert_eq!(
		organizations
			.iter()
			.any(|organization| organization.login == "team"),
		visible
	);
	let linked_id: i64 = sqlx::query_scalar("SELECT o.github_id FROM installations i JOIN organizations o ON o.id = i.organization_id WHERE i.id = 3")
		.fetch_one(&state.db).await.unwrap();
	assert_eq!(linked_id, 5001);
	account.assert_calls_async(1).await;
	membership.assert_calls_async(1).await;
}

#[tokio::test]
async fn projects_are_created_viewed_edited_and_deleted() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (owner, response) = context(&state, Some(1));

	create(
		&owner,
		"Alice",
		"Invoices & Billing",
		&["alice/web", "ALICE/API"],
	)
	.await
	.unwrap();
	assert_eq!(
		location(&response).as_deref(),
		Some("/projects/alice/projects/invoices-billing")
	);

	let overview = owner
		.with(|| ScopedFuture::new(organization_overview("alice".to_owned())))
		.await
		.unwrap()
		.unwrap();
	assert_eq!(overview.projects.len(), 1);
	assert_eq!(overview.projects[0].name, "Invoices & Billing");
	assert_eq!(overview.projects[0].repository_count, 2);

	let details = owner
		.with(|| {
			ScopedFuture::new(project_overview(
				"alice".to_owned(),
				"invoices-billing".to_owned(),
			))
		})
		.await
		.unwrap()
		.unwrap();
	assert_eq!(details.organization, "alice");
	assert!(details.personal);
	assert_eq!(details.project.description, "Billing apps");
	let names: Vec<_> = details
		.repositories
		.iter()
		.map(|repository| (repository.full_name.as_str(), repository.private))
		.collect();
	assert_eq!(
		names,
		[("alice/api", Some(false)), ("alice/web", Some(true))]
	);
	assert_eq!(details.available.len(), 2);

	owner
		.with(|| {
			ScopedFuture::new(update_project(
				"alice".to_owned(),
				"invoices-billing".to_owned(),
				"Web".to_owned(),
				String::new(),
				repositories(&["alice/web"]),
			))
		})
		.await
		.unwrap();
	assert_eq!(
		location(&response).as_deref(),
		Some("/projects/alice/projects/web")
	);
	let renamed = owner
		.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "web".to_owned())))
		.await
		.unwrap()
		.unwrap();
	assert_eq!(renamed.repositories.len(), 1);
	assert_eq!(renamed.project.description, "");

	owner
		.with(|| ScopedFuture::new(delete_project("alice".to_owned(), "web".to_owned())))
		.await
		.unwrap();
	assert_eq!(location(&response).as_deref(), Some("/projects/alice"));
	assert!(
		owner
			.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "web".to_owned())))
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn project_forms_explain_what_went_wrong() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (owner, _) = context(&state, Some(1));

	let cases: [(&str, &str, &[&str], &str); 4] = [
		("alice", "Invoices", &[], "Choose at least one repository."),
		(
			"alice",
			"Invoices",
			&["bob/private"],
			"bob/private isn't a repository you can add to this project.",
		),
		(
			"bob",
			"Invoices",
			&["bob/private"],
			"That organization or project isn't available to you.",
		),
		("alice", " ", &["alice/api"], "Give the project a name."),
	];

	for (organization, name, names, expected) in cases {
		let error = create(&owner, organization, name, names).await.unwrap_err();
		assert_eq!(message(&error), expected, "{organization} {name}");
	}

	create(&owner, "alice", "Invoices", &["alice/api"])
		.await
		.unwrap();
	let taken = create(&owner, "alice", "invoices!", &["alice/api"])
		.await
		.unwrap_err();
	assert_eq!(
		message(&taken),
		"A project at /invoices already exists. Choose a different name."
	);
}

#[tokio::test]
async fn missing_projects_and_other_peoples_organisations_are_hidden() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (alice, _) = context(&state, Some(1));
	create(&alice, "alice", "Invoices", &["alice/api"])
		.await
		.unwrap();

	let (bob, _) = context(&state, Some(2));
	assert!(
		bob.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "invoices".to_owned())))
			.await
			.unwrap()
			.is_none()
	);
	for result in [
		bob.with(|| {
			ScopedFuture::new(update_project(
				"alice".to_owned(),
				"invoices".to_owned(),
				"Mine".to_owned(),
				String::new(),
				repositories(&["bob/private"]),
			))
		})
		.await,
		bob.with(|| ScopedFuture::new(delete_project("alice".to_owned(), "invoices".to_owned())))
			.await,
	] {
		assert_eq!(
			message(&result.unwrap_err()),
			"That organization or project isn't available to you."
		);
	}
	for result in [
		alice
			.with(|| {
				ScopedFuture::new(update_project(
					"alice".to_owned(),
					"missing".to_owned(),
					"Missing".to_owned(),
					String::new(),
					repositories(&["alice/api"]),
				))
			})
			.await,
		alice
			.with(|| ScopedFuture::new(delete_project("alice".to_owned(), "missing".to_owned())))
			.await,
	] {
		assert_eq!(
			message(&result.unwrap_err()),
			"That organization or project isn't available to you."
		);
	}
	assert!(
		alice
			.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "missing".to_owned())))
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn disconnected_repositories_keep_their_last_known_name() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (owner, _) = context(&state, Some(1));
	create(&owner, "alice", "Invoices", &["alice/api", "alice/web"])
		.await
		.unwrap();
	sqlx::query("DELETE FROM repositories WHERE github_repo_id = 12")
		.execute(&state.db)
		.await
		.unwrap();
	let details = owner
		.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "invoices".to_owned())))
		.await
		.unwrap()
		.unwrap();
	let names: Vec<_> = details
		.repositories
		.iter()
		.map(|repository| (repository.full_name.as_str(), repository.private))
		.collect();
	assert_eq!(names, [("alice/api", Some(false)), ("alice/web", None)]);
}

fn test_app(server: &MockServer) -> GitHubAppAuth {
	static KEY: OnceLock<String> = OnceLock::new();
	let pem = KEY.get_or_init(|| {
		RsaPrivateKey::new(&mut OsRng, 2048)
			.unwrap()
			.to_pkcs1_pem(LineEnding::LF)
			.unwrap()
			.to_string()
	});
	GitHubAppAuth::new("123", pem, "test-only-webhook-secret", &server.base_url())
}

#[tokio::test]
async fn unlinked_installations_wait_for_github_before_offering_projects() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (bob, _) = context(&state, Some(2));
	let organizations = bob
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert_eq!(organizations.len(), 1);
	assert!(!organizations[0].supports_projects);
	assert!(organizations[0].projects.is_empty());
	assert!(
		bob.with(|| ScopedFuture::new(project_overview("bob".to_owned(), "any".to_owned())))
			.await
			.unwrap()
			.is_none()
	);

	let error = create(&bob, "bob", "Private", &["bob/private"])
		.await
		.unwrap_err();
	assert_eq!(
		message(&error),
		"monochange is still confirming this account with GitHub. Reload the page and try again."
	);
}

#[tokio::test]
async fn unlinked_installations_are_linked_through_the_github_app() {
	let server = MockServer::start_async().await;
	let lookup = server
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1002");
			then.json_body(serde_json::json!({
				"account": {"id": 202, "login": "bob", "type": "User", "avatar_url": "https://avatars/bob.png"}
			}));
		})
		.await;
	let mut configured = (*state(&server).await).clone();
	configured.github_app = Some(test_app(&server));
	let state = Arc::new(configured);
	let (bob, _) = context(&state, Some(2));
	let organizations = bob
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert!(organizations[0].supports_projects);

	assert_eq!(
		organizations[0].avatar_url.as_deref(),
		Some("https://avatars/bob.png")
	);
	lookup.assert_calls_async(1).await;

	// Once linked, later visits don't ask GitHub again.
	bob.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	lookup.assert_calls_async(1).await;

	// Resync also backfills NULL github_account_id from the GitHub installation account.
	let filled_account_id: Option<i64> = sqlx::query_scalar(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 1002",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(filled_account_id, Some(202));
}

#[tokio::test]
async fn legacy_resync_refuses_conflicting_github_account_id_without_linking_organization() {
	let server = MockServer::start_async().await;
	let lookup = server
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1002");
			then.json_body(serde_json::json!({
				"account": {"id": 202, "login": "bob", "type": "User", "avatar_url": "https://avatars/bob.png"}
			}));
		})
		.await;
	let mut configured = (*state(&server).await).clone();
	// Seed a differing stored github_account_id on the still-unlinked installation.
	sqlx::query(
		"UPDATE installations SET github_account_id = 9999 WHERE github_installation_id = 1002",
	)
	.execute(&configured.db)
	.await
	.unwrap();
	configured.github_app = Some(test_app(&server));
	let state = Arc::new(configured);
	let (bob, _) = context(&state, Some(2));
	let organizations = bob
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert!(
		!organizations[0].supports_projects,
		"conflicting resync must not mark repositories linked to the returned organisation"
	);
	lookup.assert_calls_async(1).await;

	let stored: (Option<i32>, Option<i64>) = sqlx::query_as(
		"SELECT organization_id, github_account_id FROM installations WHERE github_installation_id = 1002",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(
		stored,
		(None, Some(9999)),
		"conflicting resync must leave both organization_id and github_account_id unchanged"
	);
	assert!(
		monochange_app_db::projects::find_organization(&state.db, GITHUB, "bob")
			.await
			.unwrap()
			.is_none(),
		"conflicting resync must not create an organisation row"
	);
}

fn base64url_no_pad(bytes: &[u8]) -> String {
	const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
	let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
	for chunk in bytes.chunks(3) {
		let b0 = u32::from(chunk[0]);
		let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
		let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
		let triple = (b0 << 16) | (b1 << 8) | b2;
		encoded.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
		encoded.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
		if chunk.len() > 1 {
			encoded.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
		}
		if chunk.len() > 2 {
			encoded.push(TABLE[(triple & 0x3f) as usize] as char);
		}
	}
	encoded
}

struct TestOidcKeys {
	pkcs1_der: Vec<u8>,
	jwks_json: String,
}

fn oidc_keys() -> &'static TestOidcKeys {
	use rsa::traits::PublicKeyParts;

	static KEYS: OnceLock<TestOidcKeys> = OnceLock::new();
	KEYS.get_or_init(|| {
		let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
		let pkcs1_der = private.to_pkcs1_der().unwrap().as_bytes().to_vec();
		let n = base64url_no_pad(&private.n().to_bytes_be());
		let e = base64url_no_pad(&private.e().to_bytes_be());
		let jwks_json = serde_json::json!({
			"keys": [{
				"kty": "RSA",
				"kid": "resync-test-key-1",
				"use": "sig",
				"alg": "RS256",
				"n": n,
				"e": e,
			}]
		})
		.to_string();
		TestOidcKeys {
			pkcs1_der,
			jwks_json,
		}
	})
}

async fn ci_decide_call(
	state: &AppState,
	repo_id: i64,
	owner_id: i64,
) -> Result<
	monochange_app_api::ci_decide::CiDecideResponse,
	monochange_app_api::ci_decide::CiDecideError,
> {
	use axum::http::HeaderMap;
	use axum::http::HeaderValue;
	use axum::http::header::AUTHORIZATION;
	use jsonwebtoken::Algorithm;
	use jsonwebtoken::EncodingKey;
	use jsonwebtoken::Header;
	use jsonwebtoken::encode;

	let now = chrono::Utc::now().timestamp();
	let claims = serde_json::json!({
		"iss": monochange_app_api::oidc::GITHUB_ACTIONS_ISSUER,
		"aud": monochange_app_api::oidc::CI_DECIDE_AUDIENCE,
		"exp": now + 600,
		"nbf": now - 10,
		"iat": now - 10,
		"repository": "team/app",
		"repository_id": repo_id.to_string(),
		"repository_owner": "team",
		"repository_owner_id": owner_id.to_string(),
	});
	let token = encode(
		&Header {
			alg: Algorithm::RS256,
			kid: Some("resync-test-key-1".to_owned()),
			..Default::default()
		},
		&claims,
		&EncodingKey::from_rsa_der(&oidc_keys().pkcs1_der),
	)
	.unwrap();

	let mut headers = HeaderMap::new();
	headers.insert(
		AUTHORIZATION,
		HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
	);
	let caller = monochange_app_api::ci_decide::authenticate(state, &headers).await?;
	let request: monochange_app_api::ci_decide::CiDecideRequest =
		serde_json::from_value(serde_json::json!({
			"version": 1,
			"jobs": ["lint"],
			"messages": [
				{"role": "system", "content": "Decide which CI jobs run."},
				{"role": "user", "content": "Changed files: README.md"}
			]
		}))
		.unwrap();
	monochange_app_api::ci_decide::decide(state, &caller, request).await
}

async fn configure_team_resync_state(
	github_server: &MockServer,
	provider_server: &MockServer,
) -> (Arc<AppState>, i32) {
	github_server
		.mock_async(|when, then| {
			when.method(GET).path("/.well-known/jwks");
			then.status(200).body(oidc_keys().jwks_json.clone());
		})
		.await;
	github_server
		.mock_async(|when, then| {
			when.method(GET).path("/user/memberships/orgs/team");
			then.json_body(
				serde_json::json!({"state":"active","role":"admin","organization":{"id":5001}}),
			);
		})
		.await;

	let mut configured = (*state(github_server).await).clone();
	configured.github_app = Some(test_app(github_server));
	configured.oidc = Arc::new(
		monochange_app_api::oidc::OidcVerifier::new("monochange.dev")
			.with_jwks_url(&github_server.url("/.well-known/jwks")),
	);
	configured.model_proxy_overrides = monochange_app_api::model_proxy::ModelProxyOverrides {
		openrouter_url: Some(provider_server.url("/openrouter/chat/completions")),
		opencode_go_url: None,
		ollama_url: None,
	};

	let team_org_id: i32 = sqlx::query_scalar(
		"SELECT organization_id FROM installations WHERE github_installation_id = 1003",
	)
	.fetch_one(&configured.db)
	.await
	.unwrap();
	monochange_app_db::model_keys::set_organization_key(
		&configured.db,
		team_org_id,
		&monochange_app_db::model_keys::NewModelKey {
			label: "Team OpenRouter",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &configured.token_vault.seal_with_purpose(
				"sk-team-resync-secret-5001",
				monochange_app_api::token_vault::VaultPurpose::ModelKey,
			),
			key_hint: "5001",
		},
	)
	.await
	.unwrap();

	// Simulate an installation already linked to team (github_id = 5001) before #927
	// whose github_account_id is still NULL.
	sqlx::query(
		"UPDATE installations SET github_account_id = NULL WHERE github_installation_id = 1003",
	)
	.execute(&configured.db)
	.await
	.unwrap();

	(Arc::new(configured), team_org_id)
}

#[tokio::test]
async fn legacy_linked_installation_resync_200_fills_account_id_and_enables_ci_decide() {
	use httpmock::Method::POST;

	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let (state, _team_org_id) = configure_team_resync_state(&github, &provider).await;

	let lookup = github
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1003");
			then.json_body(serde_json::json!({
				"account": {"id": 5001, "login": "team", "type": "Organization"}
			}));
		})
		.await;
	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	// Before dashboard visit, NULL github_account_id fails closed with 0 provider calls.
	let before = ci_decide_call(&state, 31, 5001).await.unwrap_err();
	assert_eq!(before.status_code(), axum::http::StatusCode::FORBIDDEN);
	provider_mock.assert_calls_async(0).await;

	// Alice visits the dashboard; the already-linked NULL installation is reconciled.
	let (alice, _) = context(&state, Some(1));
	let organizations = alice
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert!(organizations.iter().any(|org| org.login == "team"));
	lookup.assert_calls_async(1).await;

	let stored_account_id: Option<i64> = sqlx::query_scalar(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 1003",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored_account_id, Some(5001));

	// Hosted CI-decide now accepts the matching owner and still rejects another owner.
	let ok = ci_decide_call(&state, 31, 5001).await.unwrap();
	assert_eq!(ok.provider, "openrouter");
	provider_mock.assert_calls_async(1).await;

	let wrong_owner = ci_decide_call(&state, 31, 202).await.unwrap_err();
	assert_eq!(wrong_owner.status_code(), axum::http::StatusCode::FORBIDDEN);
	provider_mock.assert_calls_async(1).await;
}

#[tokio::test]
async fn legacy_linked_installation_resync_200_mismatch_writes_nothing_and_ci_decide_fails_closed()
{
	use httpmock::Method::POST;

	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let (state, team_org_id) = configure_team_resync_state(&github, &provider).await;

	let lookup = github
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1003");
			then.json_body(serde_json::json!({
				"account": {"id": 6001, "login": "other-org", "type": "Organization"}
			}));
		})
		.await;
	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	let (alice, _) = context(&state, Some(1));
	alice
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	lookup.assert_calls_async(1).await;

	// Mismatched account.id writes nothing: organization_id and github_account_id stay unchanged.
	let stored: (Option<i32>, Option<i64>) = sqlx::query_as(
		"SELECT organization_id, github_account_id FROM installations WHERE github_installation_id = 1003",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored, (Some(team_org_id), None));
	assert!(
		monochange_app_db::projects::find_organization(&state.db, GITHUB, "other-org")
			.await
			.unwrap()
			.is_none()
	);

	// Hosted CI-decide makes 0 provider calls for both owners.
	for owner_id in [5001, 6001] {
		let err = ci_decide_call(&state, 31, owner_id).await.unwrap_err();
		assert_eq!(err.status_code(), axum::http::StatusCode::FORBIDDEN);
	}
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn legacy_resync_404_leaves_row_null_and_ci_decide_fails_closed() {
	use httpmock::Method::POST;

	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let (state, team_org_id) = configure_team_resync_state(&github, &provider).await;

	let lookup = github
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1003");
			then.status(404);
		})
		.await;
	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	// Dashboard succeeds despite 404 from GitHub.
	let (alice, _) = context(&state, Some(1));
	let organizations = alice
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert!(!organizations.is_empty());
	lookup.assert_calls_async(1).await;

	// Row is untouched: still NULL, still linked, not deleted or suspended.
	let stored: (Option<i32>, Option<i64>, String) = sqlx::query_as(
		"SELECT organization_id, github_account_id, target_type FROM installations WHERE github_installation_id = 1003",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored, (Some(team_org_id), None, "selected".to_owned()));

	// Stale uninstalled row still fails closed on hosted CI-decide with 0 provider calls.
	let err = ci_decide_call(&state, 31, 5001).await.unwrap_err();
	assert_eq!(err.status_code(), axum::http::StatusCode::FORBIDDEN);
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn legacy_resync_500_leaves_row_null_and_dashboard_succeeds() {
	let github = MockServer::start_async().await;
	let provider = MockServer::start_async().await;
	let (state, team_org_id) = configure_team_resync_state(&github, &provider).await;

	let lookup = github
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1003");
			then.status(500);
		})
		.await;

	let (alice, _) = context(&state, Some(1));
	let organizations = alice
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert!(!organizations.is_empty());
	lookup.assert_calls_async(1).await;

	let stored: (Option<i32>, Option<i64>, String) = sqlx::query_as(
		"SELECT organization_id, github_account_id, target_type FROM installations WHERE github_installation_id = 1003",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored, (Some(team_org_id), None, "selected".to_owned()));
}

#[tokio::test]
async fn legacy_resync_caps_github_calls_at_twenty_per_request() {
	let github = MockServer::start_async().await;
	let lookup = github
		.mock_async(|when, then| {
			when.method(GET).path_matches(r"^/app/installations/\d+$");
			then.json_body(serde_json::json!({
				"account": {"id": 202, "login": "bob", "type": "User"}
			}));
		})
		.await;
	let mut configured = (*state(&github).await).clone();
	// Bob already has installation 2 (github_installation_id = 1002) with NULL account id.
	// Add 24 more eligible installations (25 total > cap of 20).
	for offset in 1..=24_i64 {
		let inst_id = 100 + offset;
		let gh_inst_id = 2000 + offset;
		let gh_repo_id = 3000 + offset;
		sqlx::query(
			"INSERT INTO installations (
				id, user_id, github_installation_id, github_account_login, github_account_type
			 ) VALUES ($1, 2, $2, 'bob', 'User')",
		)
		.bind(inst_id)
		.bind(gh_inst_id)
		.execute(&configured.db)
		.await
		.unwrap();
		sqlx::query(
			"INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private)
			 VALUES ($1, $2, $3, 0)",
		)
		.bind(inst_id)
		.bind(gh_repo_id)
		.bind(format!("bob/repo-{offset}"))
		.execute(&configured.db)
		.await
		.unwrap();
	}
	configured.github_app = Some(test_app(&github));
	let state = Arc::new(configured);

	let (bob, _) = context(&state, Some(2));
	bob.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();

	let calls = lookup.calls_async().await;
	assert_eq!(
		calls, 20,
		"legacy resync must cap outbound GitHub calls at 20 per request"
	);

	let filled_count: i64 = sqlx::query_scalar(
		"SELECT COUNT(*) FROM installations WHERE user_id = 2 AND github_account_id IS NOT NULL",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	let remaining_null_count: i64 = sqlx::query_scalar(
		"SELECT COUNT(*) FROM installations WHERE user_id = 2 AND github_account_id IS NULL",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(filled_count, 20);
	assert_eq!(remaining_null_count, 5);
}

#[tokio::test]
async fn legacy_resync_non_positive_account_id_leaves_organization_id_unset() {
	let server = MockServer::start_async().await;
	let lookup = server
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1002");
			then.json_body(serde_json::json!({
				"account": {"id": 0, "login": "bob", "type": "User"}
			}));
		})
		.await;
	let mut configured = (*state(&server).await).clone();
	configured.github_app = Some(test_app(&server));
	let state = Arc::new(configured);

	let repos = crate::server_fns::repos::accessible_repositories(&state, 2)
		.await
		.unwrap();
	assert_eq!(repos.len(), 1);
	assert_eq!(
		repos[0].organization_id, None,
		"non-Linked InvalidAccount outcome must leave repository organization_id unset"
	);
	assert_eq!(repos[0].github_account_id, None);
	lookup.assert_calls_async(1).await;

	let stored: (Option<i32>, Option<i64>) = sqlx::query_as(
		"SELECT organization_id, github_account_id FROM installations WHERE github_installation_id = 1002",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored, (None, None));
}

#[tokio::test]
async fn failed_github_lookups_leave_the_installation_for_the_next_visit() {
	let server = MockServer::start_async().await;
	server
		.mock_async(|when, then| {
			when.method(GET).path("/app/installations/1002");
			then.status(500);
		})
		.await;
	let mut configured = (*state(&server).await).clone();
	configured.github_app = Some(test_app(&server));
	let state = Arc::new(configured);
	let (bob, _) = context(&state, Some(2));
	let organizations = bob
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	assert!(!organizations[0].supports_projects);
}

#[tokio::test]
async fn database_failures_surface_as_errors() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (owner, _) = context(&state, Some(1));
	create(&owner, "alice", "Invoices", &["alice/api"])
		.await
		.unwrap();
	sqlx::query("DROP TABLE project_repositories")
		.execute(&state.db)
		.await
		.unwrap();
	for result in [
		owner
			.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "invoices".to_owned())))
			.await
			.map(|_| ()),
		owner
			.with(|| ScopedFuture::new(delete_project("alice".to_owned(), "invoices".to_owned())))
			.await,
		create(&owner, "alice", "Other", &["alice/api"]).await,
	] {
		assert!(message(&result.unwrap_err()).starts_with("DB: "));
	}
	sqlx::query("DROP TABLE projects")
		.execute(&state.db)
		.await
		.unwrap();
	assert!(
		message(
			&owner
				.with(|| ScopedFuture::new(list_organizations()))
				.await
				.unwrap_err()
		)
		.starts_with("DB: ")
	);
}

#[test]
fn transport_errors_are_shown_as_they_are() {
	let error = server_fn::ServerFnError::Request("offline".to_owned());
	assert_eq!(crate::error::action_error(&error), error.to_string());
}

#[tokio::test]
async fn list_organizations_and_project_overview_embed_batched_feedback_counts() {
	let server = MockServer::start_async().await;
	let state = state(&server).await;
	let (owner, _) = context(&state, Some(1));
	create(&owner, "alice", "Invoices", &["alice/api"])
		.await
		.unwrap();
	create(&owner, "alice", "Billing", &["alice/api"])
		.await
		.unwrap();

	let invoices_id: i32 = sqlx::query_scalar("SELECT id FROM projects WHERE slug = 'invoices'")
		.fetch_one(&state.db)
		.await
		.unwrap();
	let feedback_doc = serde_json::json!({
		"items": [
			{"stage": "received"},
			{"stage": "voting"},
			{"stage": "voting"},
			{"stage": "accepted"}
		]
	})
	.to_string();
	monochange_app_db::feedback::save_feedback(&state.db, invoices_id, &feedback_doc, None, &[])
		.await
		.unwrap();

	let organizations = owner
		.with(|| ScopedFuture::new(list_organizations()))
		.await
		.unwrap();
	let alice = organizations
		.iter()
		.find(|org| org.login == "alice")
		.unwrap();
	let invoices = alice
		.projects
		.iter()
		.find(|project| project.slug == "invoices")
		.unwrap();
	let billing = alice
		.projects
		.iter()
		.find(|project| project.slug == "billing")
		.unwrap();

	assert_eq!(
		invoices.feedback_counts,
		Some(super::FeedbackStageCounts {
			needs_triage: 1,
			open_for_votes: 2,
			waiting_on_reporter: 0,
			planned_or_in_progress: 1,
		})
	);
	assert_eq!(
		billing.feedback_counts,
		Some(super::FeedbackStageCounts::default())
	);

	let overview = owner
		.with(|| ScopedFuture::new(project_overview("alice".to_owned(), "invoices".to_owned())))
		.await
		.unwrap()
		.unwrap();
	assert_eq!(overview.project.feedback_counts, invoices.feedback_counts);
}
