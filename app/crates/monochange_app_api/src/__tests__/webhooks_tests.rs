//! Installation webhooks must persist before the installer completes website sign-in.

#![allow(clippy::disallowed_methods)]

use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use hmac::Hmac;
use hmac::Mac;
use sha2::Sha256;
use tower::ServiceExt;

use crate::AppSecrets;
use crate::AppState;
use crate::api_router;
use crate::github_app::GitHubAppAuth;

#[tokio::test]
async fn first_installation_is_saved_before_the_installer_has_a_website_account() {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "webhook-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db.clone(), secrets).unwrap();
	state.github_app = Some(GitHubAppAuth::new(
		"123",
		"",
		"test-only-webhook-secret",
		"https://api.github.com",
	));
	let payload = serde_json::json!({
		"action": "created",
		"installation": {"id":1001, "account":{"id":101,"login":"alice","type":"User"}, "repository_selection":"all"},
		"sender": {"id":101,"login":"alice","avatar_url":null},
		"repositories": [{"id":11,"full_name":"alice/project","private":true}]
	}).to_string();
	let mut mac = Hmac::<Sha256>::new_from_slice(b"test-only-webhook-secret").unwrap();
	mac.update(payload.as_bytes());

	let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
	let response = api_router(state)
		.oneshot(
			Request::builder()
				.method("POST")
				.uri("/api/github/webhooks")
				.header("x-hub-signature-256", signature)
				.header("x-github-event", "installation")
				.body(Body::from(payload))
				.unwrap(),
		)
		.await
		.unwrap();
	assert_eq!(
		response.status(),
		StatusCode::OK,
		"a valid installation must not fail its users foreign key"
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories")
			.fetch_one(&db)
			.await
			.unwrap(),
		1
	);
}

async fn configured_state() -> AppState {
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "webhook-test-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_app = Some(GitHubAppAuth::new(
		"123",
		"",
		"test-only-webhook-secret",
		"https://api.github.com",
	));
	state
}

async fn deliver(state: &AppState, payload: serde_json::Value) -> StatusCode {
	let event = if matches!(payload["action"].as_str(), Some("added" | "removed")) {
		"installation_repositories"
	} else {
		"installation"
	};

	deliver_event(state, event, payload).await
}

async fn deliver_event(state: &AppState, event: &str, payload: serde_json::Value) -> StatusCode {
	let payload = payload.to_string();
	let mut mac = Hmac::<Sha256>::new_from_slice(b"test-only-webhook-secret").unwrap();
	mac.update(payload.as_bytes());
	let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
	api_router(state.clone())
		.oneshot(
			Request::builder()
				.method("POST")
				.uri("/api/github/webhooks")
				.header("x-hub-signature-256", signature)
				.header("x-github-event", event)
				.body(Body::from(payload))
				.unwrap(),
		)
		.await
		.unwrap()
		.status()
}

#[tokio::test]
async fn unrelated_signed_events_cannot_delete_or_create_installations() {
	let state = configured_state().await;
	let owner = installation(1001, "alice", 101);
	assert_eq!(deliver(&state, serde_json::json!({"action":"created","installation":owner,"repositories":[{"id":11,"full_name":"alice/project","private":true}]})).await, StatusCode::OK);
	assert_eq!(
		deliver_event(
			&state,
			"repository",
			serde_json::json!({"action":"deleted","installation":owner})
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(deliver_event(&state, "issues", serde_json::json!({"action":"created","installation":installation(1002,"bob",202),"repositories":[]})).await, StatusCode::OK);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM installations")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		1
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		1
	);
}

async fn installation_tables(state: &AppState) -> [String; 3] {
	let users = sqlx::query_scalar("SELECT json_group_array(json_array(id, github_id, github_login, github_avatar_url, github_access_token, email, plan_tier, created_at, updated_at)) FROM (SELECT * FROM users ORDER BY id)")
		.fetch_one(&state.db)
		.await
		.unwrap();
	let installations = sqlx::query_scalar("SELECT json_group_array(json_array(id, user_id, github_installation_id, github_account_login, github_account_type, target_type, created_at, updated_at)) FROM (SELECT * FROM installations ORDER BY id)")
		.fetch_one(&state.db)
		.await
		.unwrap();
	let repositories = sqlx::query_scalar("SELECT json_group_array(json_array(id, installation_id, github_repo_id, github_full_name, github_private, monochange_config_hash, settings_json, plan_tier, created_at, updated_at)) FROM (SELECT * FROM repositories ORDER BY id)")
		.fetch_one(&state.db)
		.await
		.unwrap();
	[users, installations, repositories]
}

#[tokio::test]
async fn signed_repository_events_cannot_delete_the_parent_installation() {
	let state = configured_state().await;
	let owner = installation(1001, "alice", 101);
	let created = serde_json::json!({
		"action":"created", "installation":owner,
		"repositories":[{"id":11,"full_name":"alice/project","private":true}]
	});
	assert_eq!(deliver(&state, created).await, StatusCode::OK);
	let before = installation_tables(&state).await;
	let deleted = serde_json::json!({"action":"deleted","installation":owner});
	assert_eq!(
		deliver_event(&state, "installation_repositories", deleted.clone()).await,
		StatusCode::OK
	);
	assert_eq!(installation_tables(&state).await, before);

	assert_eq!(
		deliver_event(&state, "installation", deleted).await,
		StatusCode::OK
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM installations")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		0
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		0
	);
}

#[tokio::test]
async fn signed_installation_events_cannot_add_repositories() {
	let state = configured_state().await;
	let owner = installation(1001, "alice", 101);
	let created = serde_json::json!({
		"action":"created", "installation":owner,
		"repositories":[{"id":11,"full_name":"alice/project","private":true}]
	});
	assert_eq!(deliver(&state, created).await, StatusCode::OK);
	let before = installation_tables(&state).await;
	let added = serde_json::json!({
		"action":"added", "installation":owner,
		"repositories_added":[{"id":12,"full_name":"alice/second","private":false}]
	});
	assert_eq!(
		deliver_event(&state, "installation", added.clone()).await,
		StatusCode::OK
	);
	assert_eq!(installation_tables(&state).await, before);

	assert_eq!(
		deliver_event(&state, "installation_repositories", added).await,
		StatusCode::OK
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		2
	);
}

fn installation(id: i64, owner: &str, owner_id: i64) -> serde_json::Value {
	serde_json::json!({"id":id,"account":{"id":owner_id,"login":owner,"type":"User"}})
}

#[tokio::test]
async fn existing_oauth_identity_keeps_its_token_and_receives_the_installation() {
	let state = configured_state().await;
	sqlx::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (7, 101, 'alice', 'existing-test-token')").execute(&state.db).await.unwrap();
	let event = serde_json::json!({"action":"created","installation":installation(1001,"alice",101),"repositories":[{"id":11,"full_name":"alice/private","private":true}]});
	assert_eq!(deliver(&state, event.clone()).await, StatusCode::OK);
	assert_eq!(deliver(&state, event).await, StatusCode::OK);
	assert_eq!(
		sqlx::query_scalar::<_, i32>("SELECT user_id FROM installations")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		7
	);
	assert_eq!(
		sqlx::query_scalar::<_, String>("SELECT github_access_token FROM users WHERE id = 7")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		"existing-test-token"
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		1
	);
}

#[tokio::test]
async fn organization_installation_is_connected_to_the_verified_installer() {
	let state = configured_state().await;
	let event = serde_json::json!({"action":"created","installation":{"id":1001,"account":{"id":900,"login":"team","type":"Organization"}},"sender":{"id":101,"login":"alice"},"repositories":[{"id":11,"full_name":"team/project","private":true}]});
	assert_eq!(deliver(&state, event).await, StatusCode::OK);
	assert_eq!(
		sqlx::query_scalar::<_, i64>(
			"SELECT u.github_id FROM users u JOIN installations i ON i.user_id = u.id"
		)
		.fetch_one(&state.db)
		.await
		.unwrap(),
		101
	);
}

#[tokio::test]
async fn missing_owner_is_rejected_without_partial_installation_state() {
	let state = configured_state().await;
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"created","installation":{"id":1001},"repositories":[]})
		)
		.await,
		StatusCode::BAD_REQUEST
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM installations")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		0
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		0
	);
}

#[tokio::test]
async fn unconfigured_app_returns_a_failure_instead_of_dropping_webhooks() {
	let mut state = configured_state().await;
	state.github_app = None;
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"created","installation":installation(1001,"alice",101)})
		)
		.await,
		StatusCode::SERVICE_UNAVAILABLE
	);
}

#[tokio::test]
async fn repository_lifecycle_is_scoped_to_its_installation() {
	let state = configured_state().await;
	let alice = installation(1001, "alice", 101);
	let bob = installation(1002, "bob", 202);
	assert_eq!(deliver(&state, serde_json::json!({"action":"created","installation":alice,"repositories":[{"id":11,"full_name":"alice/project","private":true}]})).await, StatusCode::OK);
	assert_eq!(deliver(&state, serde_json::json!({"action":"created","installation":bob,"repositories":[{"id":21,"full_name":"bob/project","private":true}]})).await, StatusCode::OK);
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"removed","installation":alice,"repositories_removed":[{"id":21}]})
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories WHERE github_repo_id = 21")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		1
	);
	assert_eq!(deliver(&state, serde_json::json!({"action":"added","installation":alice,"repositories_added":[{"id":12,"full_name":"alice/second","private":false}]})).await, StatusCode::OK);

	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"suspend","installation":alice})
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		sqlx::query_scalar::<_, String>(
			"SELECT target_type FROM installations WHERE github_installation_id = 1001"
		)
		.fetch_one(&state.db)
		.await
		.unwrap(),
		"suspended"
	);
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"unsuspend","installation":alice})
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		sqlx::query_scalar::<_, String>(
			"SELECT target_type FROM installations WHERE github_installation_id = 1001"
		)
		.fetch_one(&state.db)
		.await
		.unwrap(),
		"selected"
	);
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"removed","installation":alice,"repositories_removed":[{"id":12}]})
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({"action":"deleted","installation":alice})
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM repositories")
			.fetch_one(&state.db)
			.await
			.unwrap(),
		1
	);
}

#[tokio::test]
async fn installations_record_their_organisation_for_projects() {
	let state = configured_state().await;
	let status = deliver(
		&state,
		serde_json::json!({
			"action": "created",
			"installation": {"id": 2001, "account": {"id": 5001, "login": "acme", "type": "Organization", "avatar_url": "https://avatars/acme.png"}},
			"sender": {"id": 101, "login": "alice"},
			"repositories": [{"id": 31, "full_name": "acme/api", "private": false}]
		}),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	let (organization_id, login, account_type): (i32, String, String) = sqlx::query_as(
		"SELECT o.id, o.github_login, o.account_type FROM organizations o JOIN installations i ON i.organization_id = o.id WHERE i.github_installation_id = 2001",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(login, "acme");
	assert_eq!(account_type, "Organization");

	// A later event for the renamed account updates the same organisation.
	let status = deliver_event(
		&state,
		"installation_repositories",
		serde_json::json!({
			"action": "added",
			"installation": {"id": 2001, "account": {"id": 5001, "login": "acme-co", "type": "Organization"}},
			"repositories_added": [{"id": 32, "full_name": "acme-co/web", "private": true}]
		}),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	let renamed: (i32, String, Option<String>) =
		sqlx::query_as("SELECT id, github_login, github_avatar_url FROM organizations")
			.fetch_one(&state.db)
			.await
			.unwrap();
	assert_eq!(renamed.0, organization_id);
	assert_eq!(renamed.1, "acme-co");
	assert_eq!(renamed.2.as_deref(), Some("https://avatars/acme.png"));
}

#[tokio::test]
async fn installations_without_an_account_id_are_not_linked() {
	let state = configured_state().await;
	let status = deliver(
		&state,
		serde_json::json!({
			"action": "created",
			"installation": {"id": 2002, "account": {"login": "solo-org", "type": "Organization"}},
			"sender": {"id": 102, "login": "solo"},
			"repositories": []
		}),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	let linked: Option<i32> = sqlx::query_scalar(
		"SELECT organization_id FROM installations WHERE github_installation_id = 2002",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(linked, None);
}

/// Acme's `invoices` project spans `acme/web` (31) and `acme/api` (32), and
/// has one accepted bug whose issue is `acme/web#12`. Returns the scope.
async fn accepted_feedback(state: &AppState) -> crate::feedback::ProjectScope {
	use monochange_app_feedback::FeedbackKind;
	use monochange_app_feedback::FeedbackSubmission;
	use monochange_app_feedback::IssueRef;
	use monochange_app_feedback::MaintainerDecision;
	use monochange_app_feedback::SubmitterIdentity;

	let status = deliver(
		state,
		serde_json::json!({
			"action": "created",
			"installation": {"id": 2001, "account": {"id": 5001, "login": "acme", "type": "Organization"}},
			"sender": {"id": 101, "login": "alice"},
			"repositories": [{"id": 31, "full_name": "acme/web", "private": false}, {"id": 32, "full_name": "acme/api", "private": false}]
		}),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	sqlx::query("INSERT INTO projects (id, organization_id, slug, name) SELECT 1, id, 'invoices', 'Invoices' FROM organizations")
		.execute(&state.db)
		.await
		.unwrap();
	sqlx::query("INSERT INTO project_repositories (project_id, repository_external_id, full_name) VALUES (1, 31, 'acme/web'), (1, 32, 'acme/api')")
		.execute(&state.db)
		.await
		.unwrap();
	let scope = crate::feedback::public_project(state, "acme", "invoices")
		.await
		.unwrap()
		.unwrap()
		.scope;
	crate::feedback::update(state, &scope, |service| {
		let id = service
			.receive(FeedbackSubmission {
				kind: FeedbackKind::BugReport,
				description: "Totals are off on the quarterly report".to_owned(),
				page: None,
				attachments: Vec::new(),
				submitter: SubmitterIdentity {
					anonymous_id: "anon-1".to_owned(),
					email: None,
				},
				app_slug: crate::feedback::PORTAL_APP.to_owned(),
			})?
			.id;
		service.accept(
			&id,
			MaintainerDecision {
				maintainer: "alice".to_owned(),
				rationale: "Confirmed".to_owned(),
				override_vote_threshold: Some("Support saw it too".to_owned()),
			},
		)?;
		service.link_issue(
			&id,
			IssueRef {
				repository: Some("acme/web".to_owned()),
				number: 12,
				url: None,
			},
		)
	})
	.await
	.unwrap();
	scope
}

async fn feedback_stage(state: &AppState, scope: &crate::feedback::ProjectScope) -> String {
	let feedback = crate::feedback::load(state, scope).await.unwrap();
	let item = feedback.service.item("fb-1").unwrap();
	format!("{:?}", item.stage)
}

async fn feedback_version(state: &AppState) -> i64 {
	sqlx::query_scalar("SELECT version FROM project_feedback WHERE project_id = 1")
		.fetch_one(&state.db)
		.await
		.unwrap()
}

fn pull_request_event(
	action: &str,
	repository: (i64, &str),
	body: &str,
	merged: bool,
) -> serde_json::Value {
	serde_json::json!({
		"action": action,
		"repository": {"id": repository.0, "full_name": repository.1},
		"pull_request": {"number": 40, "html_url": format!("https://github.com/{}/pull/40", repository.1), "body": body, "merged": merged}
	})
}

fn release_event(tag: &str, prerelease: bool) -> serde_json::Value {
	serde_json::json!({
		"action": "published",
		"repository": {"id": 31, "full_name": "acme/web"},
		"release": {"tag_name": tag, "html_url": format!("https://github.com/acme/web/releases/tag/{tag}"), "prerelease": prerelease}
	})
}

#[tokio::test]
async fn pull_requests_and_releases_carry_accepted_feedback_to_users() {
	let state = configured_state().await;
	let scope = accepted_feedback(&state).await;
	let web = (31, "acme/web");

	// Unrelated activity is acknowledged without touching the feedback.
	let version = feedback_version(&state).await;
	for (event, payload) in [
		(
			"pull_request",
			pull_request_event("opened", web, "Refactor", false),
		),
		(
			"pull_request",
			pull_request_event("opened", (32, "acme/api"), "Fixes #12", false),
		),
		(
			"pull_request",
			pull_request_event("closed", web, "Fixes #12", false),
		),
		(
			"pull_request",
			pull_request_event("labeled", web, "Fixes #12", false),
		),
		(
			"pull_request",
			pull_request_event("opened", (99, "acme/other"), "Fixes #12", false),
		),
		("release", release_event("v1.0.0-rc.1", true)),
	] {
		assert_eq!(deliver_event(&state, event, payload).await, StatusCode::OK);
	}
	assert_eq!(feedback_version(&state).await, version);
	assert_eq!(feedback_stage(&state, &scope).await, "Accepted");

	assert_eq!(
		deliver_event(
			&state,
			"pull_request",
			pull_request_event("opened", web, "Fixes #12", false)
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(feedback_stage(&state, &scope).await, "InReview");
	assert_eq!(
		deliver_event(
			&state,
			"pull_request",
			pull_request_event("closed", web, "Fixes #12", true)
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(feedback_stage(&state, &scope).await, "Merged");
	assert_eq!(
		deliver_event(&state, "release", release_event("web/v1.2.0", false)).await,
		StatusCode::OK
	);
	let feedback = crate::feedback::load(&state, &scope).await.unwrap();
	let item = feedback.service.item("fb-1").unwrap();
	assert_eq!(format!("{:?}", item.stage), "Shipped");

	let release = item.release.as_ref().unwrap();
	assert_eq!(release.version, "1.2.0");
	assert_eq!(
		release.notes_url,
		"https://github.com/acme/web/releases/tag/web/v1.2.0"
	);
	let updates = crate::feedback::notifications_for(&state, &scope, "anon-1", 10)
		.await
		.unwrap();
	assert_eq!(updates[0].update.body, "Shipped");
}

#[tokio::test]
async fn delivery_payloads_must_be_well_formed_and_storage_failures_are_reported() {
	let state = configured_state().await;
	accepted_feedback(&state).await;
	assert_eq!(
		deliver_event(
			&state,
			"release",
			serde_json::json!({"action": "published"})
		)
		.await,
		StatusCode::BAD_REQUEST
	);
	sqlx::query("DROP TABLE project_feedback")
		.execute(&state.db)
		.await
		.unwrap();
	assert_eq!(
		deliver_event(&state, "release", release_event("v1.2.0", false)).await,
		StatusCode::INTERNAL_SERVER_ERROR
	);
}

#[test]
fn release_tags_name_their_version() {
	assert_eq!(super::release_version("v1.2.0"), "1.2.0");
	assert_eq!(super::release_version("web/v1.2.0"), "1.2.0");
	assert_eq!(super::release_version("1.2.0"), "1.2.0");
	assert_eq!(super::release_version("version-2"), "version-2");
}

// ---------------------------------------------------------------------------
// Repository transfer model-key link revocation regression tests
// ---------------------------------------------------------------------------

struct TransferOidcKeys {
	pkcs1_der: Vec<u8>,
	jwks_json: String,
}

fn transfer_oidc_keys() -> &'static TransferOidcKeys {
	use std::sync::OnceLock;

	use base64::Engine;
	use base64::engine::general_purpose::URL_SAFE_NO_PAD;
	use rsa::RsaPrivateKey;
	use rsa::pkcs1::EncodeRsaPrivateKey;
	use rsa::rand_core::OsRng;
	use rsa::traits::PublicKeyParts;

	static KEYS: OnceLock<TransferOidcKeys> = OnceLock::new();
	KEYS.get_or_init(|| {
		let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
		let pkcs1_der = private.to_pkcs1_der().unwrap().as_bytes().to_vec();
		let n = URL_SAFE_NO_PAD.encode(private.n().to_bytes_be());
		let e = URL_SAFE_NO_PAD.encode(private.e().to_bytes_be());
		let jwks_json = serde_json::json!({
			"keys": [{
				"kty": "RSA",
				"kid": "transfer-test-key-1",
				"use": "sig",
				"alg": "RS256",
				"n": n,
				"e": e,
			}]
		})
		.to_string();
		TransferOidcKeys {
			pkcs1_der,
			jwks_json,
		}
	})
}

fn sign_transfer_oidc(repo_id: i64, owner_login: &str, owner_id: i64) -> String {
	use jsonwebtoken::Algorithm;
	use jsonwebtoken::EncodingKey;
	use jsonwebtoken::Header;
	use jsonwebtoken::encode;

	let now = chrono::Utc::now().timestamp();
	let claims = serde_json::json!({
		"iss": crate::oidc::GITHUB_ACTIONS_ISSUER,
		"aud": crate::oidc::CI_DECIDE_AUDIENCE,
		"exp": now + 600,
		"nbf": now - 10,
		"iat": now - 10,
		"repository": format!("{owner_login}/project"),
		"repository_id": repo_id.to_string(),
		"repository_owner": owner_login,
		"repository_owner_id": owner_id.to_string(),
	});
	encode(
		&Header {
			alg: Algorithm::RS256,
			kid: Some("transfer-test-key-1".to_owned()),
			..Default::default()
		},
		&claims,
		&EncodingKey::from_rsa_der(&transfer_oidc_keys().pkcs1_der),
	)
	.unwrap()
}

async fn setup_transfer_state(
	jwks: &httpmock::MockServer,
	provider: &httpmock::MockServer,
) -> (AppState, i32) {
	use std::sync::Arc;

	use httpmock::Method::GET;
	use monochange_app_db::model_keys::NewModelKey;
	use monochange_app_db::model_keys::create_user_key;
	use monochange_app_db::model_keys::set_repository_link;

	jwks.mock_async(|when, then| {
		when.method(GET).path("/.well-known/jwks");
		then.status(200)
			.body(transfer_oidc_keys().jwks_json.clone());
	})
	.await;

	let mut state = configured_state().await;
	state.oidc = Arc::new(
		crate::oidc::OidcVerifier::new("monochange.dev")
			.with_jwks_url(&jwks.url("/.well-known/jwks")),
	);
	state.model_proxy_overrides = crate::model_proxy::ModelProxyOverrides {
		openrouter_url: Some(provider.url("/openrouter/chat/completions")),
		opencode_go_url: None,
		ollama_url: None,
	};

	// Alice installs the app on installation 1001 with repo 90001; Bob has installation 2002.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 1001, "account": {"id": 101, "login": "alice", "type": "User"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories": [{"id": 90001, "full_name": "alice/project", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 2002, "account": {"id": 202, "login": "bob", "type": "User"}},
				"sender": {"id": 202, "login": "bob"},
				"repositories": []
			}),
		)
		.await,
		StatusCode::OK
	);

	let alice_user_id: i32 = sqlx::query_scalar("SELECT id FROM users WHERE github_id = 101")
		.fetch_one(&state.db)
		.await
		.unwrap();
	let (repo_id, installation_id): (i32, i32) =
		sqlx::query_as("SELECT id, installation_id FROM repositories WHERE github_repo_id = 90001")
			.fetch_one(&state.db)
			.await
			.unwrap();
	let alice_key = create_user_key(
		&state.db,
		alice_user_id,
		&NewModelKey {
			label: "Alice personal key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: &state.token_vault.seal_with_purpose(
				"sk-alice-secret-transfer-key-1111",
				crate::token_vault::VaultPurpose::ModelKey,
			),
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	set_repository_link(&state.db, repo_id, installation_id, Some(alice_key.id))
		.await
		.unwrap();

	(state, alice_key.id)
}

async fn run_ci_decide_for_repo(
	state: &AppState,
	repo_id: i64,
	owner_login: &str,
	owner_id: i64,
) -> Result<crate::ci_decide::CiDecideResponse, crate::ci_decide::CiDecideError> {
	use axum::http::HeaderMap;
	use axum::http::HeaderValue;
	use axum::http::header::AUTHORIZATION;

	let mut headers = HeaderMap::new();
	headers.insert(
		AUTHORIZATION,
		HeaderValue::from_str(&format!(
			"Bearer {}",
			sign_transfer_oidc(repo_id, owner_login, owner_id)
		))
		.unwrap(),
	);
	let caller = crate::ci_decide::authenticate(state, &headers).await?;
	crate::ci_decide::decide(
		state,
		&caller,
		crate::ci_decide::CiDecideRequest {
			version: 1,
			jobs: vec!["lint".to_owned()],
			messages: vec![crate::model_proxy::ProxyMessage {
				role: "user".to_owned(),
				content: "Run lint?".to_owned(),
			}],
		},
	)
	.await
}

#[tokio::test]
async fn repository_transfer_added_then_removed_clears_previous_owners_model_key_link() {
	use httpmock::Method::POST;

	let jwks = httpmock::MockServer::start_async().await;
	let provider = httpmock::MockServer::start_async().await;
	let (state, _alice_key_id) = setup_transfer_state(&jwks, &provider).await;

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	// Step 1: Bob's installation receives `added` for transferred repo 90001 first.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 2002, "account": {"id": 202, "login": "bob", "type": "User"}},
				"sender": {"id": 202, "login": "bob"},
				"repositories_added": [{"id": 90001, "full_name": "bob/project", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	// Step 2: Alice's old installation then receives `removed` for 90001.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "removed",
				"installation": {"id": 1001, "account": {"id": 101, "login": "alice", "type": "User"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_removed": [{"id": 90001, "full_name": "alice/project", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);

	// Link must be deleted from repository_model_links.
	let link_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links")
		.fetch_one(&state.db)
		.await
		.unwrap();
	assert_eq!(link_count, 0);

	// Bob's workflow calling ci_decide must NOT contact the provider with Alice's key.
	let err = run_ci_decide_for_repo(&state, 90001, "bob", 202)
		.await
		.unwrap_err();
	assert_eq!(err.status, 404);
	assert_eq!(err.error, "no_model_configured");
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn repository_transfer_removed_then_added_clears_previous_owners_model_key_link() {
	use httpmock::Method::POST;

	let jwks = httpmock::MockServer::start_async().await;
	let provider = httpmock::MockServer::start_async().await;
	let (state, _alice_key_id) = setup_transfer_state(&jwks, &provider).await;

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	// Reverse order: Alice's installation receives `removed` first, then Bob receives `added`.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "removed",
				"installation": {"id": 1001, "account": {"id": 101, "login": "alice", "type": "User"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_removed": [{"id": 90001, "full_name": "alice/project", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 2002, "account": {"id": 202, "login": "bob", "type": "User"}},
				"sender": {"id": 202, "login": "bob"},
				"repositories_added": [{"id": 90001, "full_name": "bob/project", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);

	let link_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links")
		.fetch_one(&state.db)
		.await
		.unwrap();
	assert_eq!(link_count, 0);

	let err = run_ci_decide_for_repo(&state, 90001, "bob", 202)
		.await
		.unwrap_err();
	assert_eq!(err.status, 404);
	assert_eq!(err.error, "no_model_configured");
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn installation_created_for_new_owner_clears_previous_owners_model_key_link() {
	use httpmock::Method::POST;

	let jwks = httpmock::MockServer::start_async().await;
	let provider = httpmock::MockServer::start_async().await;
	let (state, _alice_key_id) = setup_transfer_state(&jwks, &provider).await;

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	// A brand-new installation 3003 arrives with repo 90001 in its `created` repository list.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 3003, "account": {"id": 303, "login": "carol", "type": "User"}},
				"sender": {"id": 303, "login": "carol"},
				"repositories": [{"id": 90001, "full_name": "carol/project", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);

	let link_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links")
		.fetch_one(&state.db)
		.await
		.unwrap();
	assert_eq!(link_count, 0);

	let err = run_ci_decide_for_repo(&state, 90001, "carol", 303)
		.await
		.unwrap_err();
	assert_eq!(err.status, 404);
	assert_eq!(err.error, "no_model_configured");
	provider_mock.assert_calls_async(0).await;
}

#[tokio::test]
async fn resyncing_repository_within_same_installation_keeps_model_key_link() {
	use httpmock::Method::POST;

	let jwks = httpmock::MockServer::start_async().await;
	let provider = httpmock::MockServer::start_async().await;
	let (state, alice_key_id) = setup_transfer_state(&jwks, &provider).await;

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST)
				.path("/openrouter/chat/completions")
				.header("authorization", "Bearer sk-alice-secret-transfer-key-1111");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"same owner\"}}"}}]
			}));
		})
		.await;

	// Re-syncing repo 90001 (e.g. rename/visibility update) on the SAME installation 1001
	// must keep Alice's personal key link intact.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 1001, "account": {"id": 101, "login": "alice", "type": "User"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_added": [{"id": 90001, "full_name": "alice/project-renamed", "private": false}]
			}),
		)
		.await,
		StatusCode::OK
	);

	let linked_key_id: Option<i32> =
		sqlx::query_scalar("SELECT model_key_id FROM repository_model_links")
			.fetch_optional(&state.db)
			.await
			.unwrap();
	assert_eq!(linked_key_id, Some(alice_key_id));

	// A different owner claiming repo 90001 before any transfer webhook arrives
	// must be rejected with 0 provider calls.
	let mismatch_err = run_ci_decide_for_repo(&state, 90001, "bob", 202)
		.await
		.unwrap_err();
	assert_eq!(mismatch_err.status, 403);
	assert_eq!(mismatch_err.error, "repository_not_installed");
	provider_mock.assert_calls_async(0).await;

	// Alice's own matching workflow token still succeeds using her linked key.
	let response = run_ci_decide_for_repo(&state, 90001, "alice", 101)
		.await
		.unwrap();
	assert_eq!(response.provider, "openrouter");
	assert!(response.decisions["lint"].run);
	provider_mock.assert_calls_async(1).await;
}

#[tokio::test]
async fn webhooks_populate_and_update_installation_github_account_id() {
	let state = configured_state().await;

	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 4001, "account": {"id": 7001, "login": "acme", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories": [{"id": 91001, "full_name": "acme/repo", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let stored: Option<i64> = sqlx::query_scalar(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 4001",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored, Some(7001));

	// Simulate an older installation row whose github_account_id was NULL before migration 010.
	sqlx::query(
		"UPDATE installations SET github_account_id = NULL WHERE github_installation_id = 4001",
	)
	.execute(&state.db)
	.await
	.unwrap();

	// An installation_repositories webhook backfills github_account_id from installation.account.id.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 4001, "account": {"id": 7001, "login": "acme-renamed", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_added": [{"id": 91002, "full_name": "acme-renamed/other", "private": false}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let backfilled: Option<i64> = sqlx::query_scalar(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 4001",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(backfilled, Some(7001));

	// Suspension/unsuspension webhooks also populate github_account_id when present.
	sqlx::query(
		"UPDATE installations SET github_account_id = NULL WHERE github_installation_id = 4001",
	)
	.execute(&state.db)
	.await
	.unwrap();
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "suspend",
				"installation": {"id": 4001, "account": {"id": 7001, "login": "acme-renamed", "type": "Organization"}}
			}),
		)
		.await,
		StatusCode::OK
	);
	let after_suspend: Option<i64> = sqlx::query_scalar(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 4001",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(after_suspend, Some(7001));
}

#[tokio::test]
async fn webhook_missing_account_type_classifies_as_unknown_and_never_uses_personal_key() {
	use httpmock::Method::POST;
	use monochange_app_db::model_keys::RepositoryOwnerKind;
	use monochange_app_db::model_keys::find_repository_ownership;
	use monochange_app_db::model_keys::resolve_key_for_github_repository;

	let jwks = httpmock::MockServer::start_async().await;
	let provider = httpmock::MockServer::start_async().await;
	let (state, alice_key_id) = setup_transfer_state(&jwks, &provider).await;

	let provider_mock = provider
		.mock_async(|when, then| {
			when.method(POST).path("/openrouter/chat/completions");
			then.status(200).json_body(serde_json::json!({
				"choices": [{"message": {"content": "{\"lint\":{\"run\":true,\"reason\":\"ok\"}}"}}]
			}));
		})
		.await;

	// Deliver an installation webhook with NO account.type field.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 5001, "account": {"id": 8001, "login": "mystery"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories": [{"id": 95001, "full_name": "mystery/repo", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);

	// Missing type must NOT default to "User" and must NOT create/link a "User" org row.
	let (stored_type, org_id): (String, Option<i32>) = sqlx::query_as(
		"SELECT github_account_type, organization_id
		 FROM installations
		 WHERE github_installation_id = 5001",
	)
	.fetch_one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored_type, "Unknown");
	assert_eq!(org_id, None);

	let (repo_id, installation_id): (i32, i32) =
		sqlx::query_as("SELECT id, installation_id FROM repositories WHERE github_repo_id = 95001")
			.fetch_one(&state.db)
			.await
			.unwrap();
	let ownership = find_repository_ownership(&state.db, repo_id)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(ownership.owner_kind, RepositoryOwnerKind::Unknown);

	// Even if a link row is present in SQL, resolve and hosted_ci_decide must return no key.
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES ($1, $2, 'mystery/repo', $3)",
	)
	.bind(repo_id)
	.bind(installation_id)
	.bind(alice_key_id)
	.execute(&state.db)
	.await
	.unwrap();
	assert_eq!(
		resolve_key_for_github_repository(&state.db, 95001, 8001)
			.await
			.unwrap(),
		monochange_app_db::model_keys::RepositoryModelLookup::Installed {
			repository_id: repo_id,
			key: None,
		}
	);
	let err = run_ci_decide_for_repo(&state, 95001, "mystery", 8001)
		.await
		.unwrap_err();
	assert_eq!(err.status, 404);
	assert_eq!(err.error, "no_model_configured");
	provider_mock.assert_calls_async(0).await;

	// A subsequent webhook with an explicit type links the organization and updates both columns.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 5001, "account": {"id": 8001, "login": "mystery", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_added": [{"id": 95002, "full_name": "mystery/second", "private": false}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let ownership = find_repository_ownership(&state.db, repo_id)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(ownership.owner_kind, RepositoryOwnerKind::Organization);

	// A later webhook missing account.type must preserve the verified Organization type.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 5001, "account": {"id": 8001, "login": "mystery"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_added": [{"id": 95003, "full_name": "mystery/third", "private": false}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let ownership = find_repository_ownership(&state.db, repo_id)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(ownership.owner_kind, RepositoryOwnerKind::Organization);
}
