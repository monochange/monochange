//! Installation webhooks must persist before the installer completes website sign-in.

#![allow(clippy::disallowed_methods)]

use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use hmac::Hmac;
use hmac::Mac;
use monochange_app_db::sql;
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
		sql::query("SELECT COUNT(*) FROM repositories")
			.one::<i64>(&db)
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
		sql::query("SELECT COUNT(*) FROM installations")
			.one::<i64>(&state.db)
			.await
			.unwrap(),
		1
	);
	assert_eq!(
		sql::query("SELECT COUNT(*) FROM repositories")
			.one::<i64>(&state.db)
			.await
			.unwrap(),
		1
	);
}

async fn installation_tables(state: &AppState) -> [String; 3] {
	let users = sql::query("SELECT json_group_array(json_array(id, github_id, github_login, github_avatar_url, github_access_token, email, plan_tier, created_at, updated_at)) FROM (SELECT * FROM users ORDER BY id)")
		.one(&state.db)
		.await
		.unwrap();
	let installations = sql::query("SELECT json_group_array(json_array(id, user_id, github_installation_id, github_account_login, github_account_type, target_type, created_at, updated_at)) FROM (SELECT * FROM installations ORDER BY id)")
		.one(&state.db)
		.await
		.unwrap();
	let repositories = sql::query("SELECT json_group_array(json_array(id, installation_id, github_repo_id, github_full_name, github_private, monochange_config_hash, settings_json, plan_tier, created_at, updated_at)) FROM (SELECT * FROM repositories ORDER BY id)")
		.one(&state.db)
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
		sql::query("SELECT COUNT(*) FROM installations")
			.one::<i64>(&state.db)
			.await
			.unwrap(),
		0
	);
	assert_eq!(
		sql::query("SELECT COUNT(*) FROM repositories")
			.one::<i64>(&state.db)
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
		sql::query("SELECT COUNT(*) FROM repositories")
			.one::<i64>(&state.db)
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
	sql::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (7, 101, 'alice', 'existing-test-token')").execute(&state.db).await.unwrap();
	let event = serde_json::json!({"action":"created","installation":installation(1001,"alice",101),"repositories":[{"id":11,"full_name":"alice/private","private":true}]});
	assert_eq!(deliver(&state, event.clone()).await, StatusCode::OK);
	assert_eq!(deliver(&state, event).await, StatusCode::OK);
	assert_eq!(
		sql::query("SELECT user_id FROM installations")
			.one::<i32>(&state.db)
			.await
			.unwrap(),
		7
	);
	assert_eq!(
		sql::query("SELECT github_access_token FROM users WHERE id = 7")
			.one::<String>(&state.db)
			.await
			.unwrap(),
		"existing-test-token"
	);
	assert_eq!(
		sql::query("SELECT COUNT(*) FROM repositories")
			.one::<i64>(&state.db)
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
		sql::query("SELECT u.github_id FROM users u JOIN installations i ON i.user_id = u.id")
			.one::<i64>(&state.db)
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
		sql::query("SELECT COUNT(*) FROM installations")
			.one::<i64>(&state.db)
			.await
			.unwrap(),
		0
	);
	assert_eq!(
		sql::query("SELECT COUNT(*) FROM users")
			.one::<i64>(&state.db)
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
		sql::query("SELECT COUNT(*) FROM repositories WHERE github_repo_id = 21")
			.one::<i64>(&state.db)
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
		sql::query("SELECT target_type FROM installations WHERE github_installation_id = 1001")
			.one::<String>(&state.db)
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
		sql::query("SELECT target_type FROM installations WHERE github_installation_id = 1001")
			.one::<String>(&state.db)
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
		sql::query("SELECT COUNT(*) FROM repositories")
			.one::<i64>(&state.db)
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
	let (organization_id, login, account_type): (i32, String, String) = sql::query(
		"SELECT o.id, o.github_login, o.account_type FROM organizations o JOIN installations i ON i.organization_id = o.id WHERE i.github_installation_id = 2001",
	)
	.one(&state.db)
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
		sql::query("SELECT id, github_login, github_avatar_url FROM organizations")
			.one(&state.db)
			.await
			.unwrap();
	assert_eq!(renamed.0, organization_id);
	assert_eq!(renamed.1, "acme-co");
	assert_eq!(renamed.2.as_deref(), Some("https://avatars/acme.png"));
}

#[tokio::test]
async fn sparse_new_installation_webhooks_return_400_log_missing_field_and_create_no_rows() {
	use tracing::instrument::WithSubscriber;

	type CapturedLogFields = Vec<(String, String)>;
	type CapturedLogEvents = std::sync::Arc<std::sync::Mutex<Vec<CapturedLogFields>>>;

	struct FieldRecorder<'a>(&'a mut CapturedLogFields);
	impl tracing::field::Visit for FieldRecorder<'_> {
		fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
			self.0.push((field.name().to_owned(), format!("{value:?}")));
		}
	}

	struct WarnCapture(CapturedLogEvents);
	impl tracing::Subscriber for WarnCapture {
		fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
			*metadata.level() <= tracing::Level::WARN
		}

		fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
			tracing::span::Id::from_u64(1)
		}

		fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

		fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

		fn event(&self, event: &tracing::Event<'_>) {
			let mut fields = Vec::new();
			event.record(&mut FieldRecorder(&mut fields));
			self.0.lock().unwrap().push(fields);
		}

		fn enter(&self, _span: &tracing::span::Id) {}

		fn exit(&self, _span: &tracing::span::Id) {}
	}

	let cases = [
		(
			"account",
			serde_json::json!({
				"action": "created",
				"installation": {"id": 2001},
				"sender": {"id": 102, "login": "secret-sender-token"},
				"repositories": [{"id": 91, "full_name": "secret-owner/secret-repo", "private": true}]
			}),
		),
		(
			"account.id",
			serde_json::json!({
				"action": "created",
				"installation": {"id": 2002, "account": {"login": "secret-solo-org", "type": "Organization"}},
				"sender": {"id": 102, "login": "secret-sender-token"},
				"repositories": [{"id": 92, "full_name": "secret-solo-org/secret-repo", "private": true}]
			}),
		),
		(
			"account.login",
			serde_json::json!({
				"action": "created",
				"installation": {"id": 2003, "account": {"id": 5003, "type": "Organization"}},
				"sender": {"id": 102, "login": "secret-sender-token"},
				"repositories": [{"id": 93, "full_name": "secret-owner/secret-repo", "private": true}]
			}),
		),
		(
			"account.type",
			serde_json::json!({
				"action": "created",
				"installation": {"id": 2004, "account": {"id": 5004, "login": "secret-mystery-org"}},
				"sender": {"id": 102, "login": "secret-sender-token"},
				"repositories": [{"id": 94, "full_name": "secret-mystery-org/secret-repo", "private": true}]
			}),
		),
	];

	for (expected_missing_field, payload) in cases {
		let state = configured_state().await;
		let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
		let status = deliver(&state, payload)
			.with_subscriber(WarnCapture(std::sync::Arc::clone(&events)))
			.await;
		assert_eq!(
			status,
			StatusCode::BAD_REQUEST,
			"expected 400 for missing {expected_missing_field}"
		);

		for table in ["installations", "users", "organizations", "repositories"] {
			let count: i64 = sql::query(format!("SELECT COUNT(*) FROM {table}"))
				.one(&state.db)
				.await
				.unwrap();
			assert_eq!(
				count, 0,
				"sparse webhook missing {expected_missing_field} must not write to {table}"
			);
		}

		let captured = events.lock().unwrap();
		assert!(
			captured.iter().any(|fields| {
				fields.iter().any(|(name, value)| {
					name == "missing_field" && value.contains(expected_missing_field)
				})
			}),
			"expected WARN log naming missing_field={expected_missing_field}: {captured:?}"
		);
		for fields in captured.iter() {
			for (_, value) in fields {
				assert!(
					!value.contains("secret-"),
					"webhook log must never include payload content: {fields:?}"
				);
			}
		}
	}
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
	sql::query("INSERT INTO projects (id, organization_id, slug, name) SELECT 1, id, 'invoices', 'Invoices' FROM organizations")
		.execute(&state.db)
		.await
		.unwrap();
	sql::query("INSERT INTO project_repositories (project_id, repository_external_id, full_name) VALUES (1, 31, 'acme/web'), (1, 32, 'acme/api')")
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
	sql::query("SELECT version FROM project_feedback WHERE project_id = 1")
		.one(&state.db)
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

/// Merges the pull request of `accepted_feedback`, number 40 in `acme/web`.
async fn merged_feedback(state: &AppState) -> crate::feedback::ProjectScope {
	let scope = accepted_feedback(state).await;

	for (action, merged) in [("opened", false), ("closed", true)] {
		let payload = pull_request_event(action, (31, "acme/web"), "Fixes #12", merged);
		assert_eq!(
			deliver_event(state, "pull_request", payload).await,
			StatusCode::OK
		);
	}

	assert_eq!(feedback_stage(state, &scope).await, "Merged");
	scope
}

fn release_marker(pull_requests: &str) -> String {
	format!(
		r#"## Fixed

- A bug

<!-- monochange:release-meta {{"cohort":"web","pull_requests":{pull_requests}}} -->"#
	)
}

/// A release ships everything merged so far only when it has no marker at all.
#[rstest::rstest]
#[case::no_body(None, "Shipped")]
#[case::no_marker(Some("## Fixed\n\n- A bug in #7".to_owned()), "Shipped")]
#[case::listed(Some(release_marker("[7,40]")), "Shipped")]
#[case::not_listed(Some(release_marker("[7,41]")), "Merged")]
#[case::no_known_pull_requests(Some(release_marker("[]")), "Merged")]
#[case::malformed_list(Some(release_marker("[40,\"x\"]")), "Merged")]
#[case::cut_off(Some(release_marker("[40]").replace(" -->", "")), "Merged")]
#[case::two_markers(Some(release_marker("[40]").repeat(2)), "Merged")]
#[tokio::test]
async fn a_release_ships_the_feedback_of_the_pull_requests_it_names(
	#[case] body: Option<String>,
	#[case] expected: &str,
) {
	let state = configured_state().await;
	let scope = merged_feedback(&state).await;
	let mut release = release_event("web/v1.2.0", false);
	release["release"]["body"] = body.into();

	assert_eq!(
		deliver_event(&state, "release", release).await,
		StatusCode::OK
	);
	assert_eq!(feedback_stage(&state, &scope).await, expected);
}

#[tokio::test]
async fn a_release_marker_cannot_ship_prereleases_or_another_repositorys_feedback() {
	let state = configured_state().await;
	let scope = merged_feedback(&state).await;
	let mut prerelease = release_event("web/v1.2.0-rc.1", true);
	prerelease["release"]["body"] = release_marker("[40]").into();
	// The project also has this repository, where 40 is another pull request.
	let mut other = release_event("api/v1.2.0", false);
	other["repository"] = serde_json::json!({ "id": 32, "full_name": "acme/api" });
	other["release"]["body"] = release_marker("[40]").into();

	for release in [prerelease, other] {
		assert_eq!(
			deliver_event(&state, "release", release).await,
			StatusCode::OK
		);
		assert_eq!(feedback_stage(&state, &scope).await, "Merged");
	}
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
	sql::query("DROP TABLE project_feedback")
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

	let alice_user_id: i32 = sql::query("SELECT id FROM users WHERE github_id = 101")
		.one(&state.db)
		.await
		.unwrap();
	let (repo_id, installation_id): (i32, i32) =
		sql::query("SELECT id, installation_id FROM repositories WHERE github_repo_id = 90001")
			.one(&state.db)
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
	let link_count: i64 = sql::query("SELECT COUNT(*) FROM repository_model_links")
		.one(&state.db)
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

	let link_count: i64 = sql::query("SELECT COUNT(*) FROM repository_model_links")
		.one(&state.db)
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

	let link_count: i64 = sql::query("SELECT COUNT(*) FROM repository_model_links")
		.one(&state.db)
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

	let linked_key_id: Option<i32> = sql::query("SELECT model_key_id FROM repository_model_links")
		.first(&state.db)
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
	let stored: Option<i64> = sql::query(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 4001",
	)
	.one(&state.db)
	.await
	.unwrap();
	assert_eq!(stored, Some(7001));

	// Simulate an older installation row whose github_account_id was NULL before migration 010.
	sql::query(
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
	let backfilled: Option<i64> = sql::query(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 4001",
	)
	.one(&state.db)
	.await
	.unwrap();
	assert_eq!(backfilled, Some(7001));

	// Suspension/unsuspension webhooks also populate github_account_id when present.
	sql::query(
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
	let after_suspend: Option<i64> = sql::query(
		"SELECT github_account_id FROM installations WHERE github_installation_id = 4001",
	)
	.one(&state.db)
	.await
	.unwrap();
	assert_eq!(after_suspend, Some(7001));
}

#[tokio::test]
async fn sparse_existing_installation_and_suspend_webhooks_preserve_account_metadata() {
	let state = configured_state().await;

	// Create a valid Organization installation.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 5001, "account": {"id": 8001, "login": "acme", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories": [{"id": 95001, "full_name": "acme/repo", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);

	// Sparse installation_repositories events (missing type, missing login, or missing id)
	// must NOT overwrite owner id, type, login (never "unknown"), or org link.
	for sparse_account in [
		serde_json::json!({"id": 8001, "login": "acme"}),
		serde_json::json!({"id": 8001, "type": "User"}),
		serde_json::json!({"login": "other", "type": "User"}),
	] {
		assert_eq!(
			deliver(
				&state,
				serde_json::json!({
					"action": "added",
					"installation": {"id": 5001, "account": sparse_account},
					"sender": {"id": 101, "login": "alice"},
					"repositories_added": [{"id": 95002, "full_name": "acme/second", "private": false}]
				}),
			)
			.await,
			StatusCode::OK
		);

		let (account_id, login, account_type, org_id): (Option<i64>, String, String, Option<i32>) =
			sql::query(
				"SELECT github_account_id, github_account_login, github_account_type, organization_id
				 FROM installations
				 WHERE github_installation_id = 5001",
			)
			.one(&state.db)
			.await
			.unwrap();
		assert_eq!(account_id, Some(8001));
		assert_eq!(login, "acme");
		assert_eq!(account_type, "Organization");
		assert!(org_id.is_some());
	}

	// Sparse suspend/unsuspend with NULL github_account_id must update target_type
	// without filling github_account_id from a partial account payload.
	sql::query(
		"UPDATE installations SET github_account_id = NULL WHERE github_installation_id = 5001",
	)
	.execute(&state.db)
	.await
	.unwrap();
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "suspend",
				"installation": {"id": 5001, "account": {"id": 8001, "login": "acme"}}
			}),
		)
		.await,
		StatusCode::OK
	);
	let (target_type, account_id): (String, Option<i64>) = sql::query(
		"SELECT target_type, github_account_id FROM installations WHERE github_installation_id = 5001",
	)
	.one(&state.db)
	.await
	.unwrap();
	assert_eq!(target_type, "suspended");
	assert_eq!(account_id, None);
}

#[tokio::test]
async fn webhook_refused_link_rolls_back_and_leaves_github_account_id_unchanged() {
	let state = configured_state().await;

	// Create installation 6001 for org A (8001), then simulate legacy NULL github_account_id
	// while still linked to org A's row in organizations.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 6001, "account": {"id": 8001, "login": "org-a", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories": [{"id": 96001, "full_name": "org-a/repo", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let orig_org_id: i32 =
		sql::query("SELECT organization_id FROM installations WHERE github_installation_id = 6001")
			.one(&state.db)
			.await
			.unwrap();
	sql::query(
		"UPDATE installations SET github_account_id = NULL WHERE github_installation_id = 6001",
	)
	.execute(&state.db)
	.await
	.unwrap();

	// 1. Conflicting `added` webhook claiming account B (9999) is acknowledged (200 OK)
	// but rolls back: github_account_id stays NULL, login/type/org_id stay unchanged,
	// no org B row is created, and no repo is added.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 6001, "account": {"id": 9999, "login": "org-b", "type": "User"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_added": [{"id": 96002, "full_name": "org-b/injected", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let (account_id, login, account_type, org_id): (Option<i64>, String, String, Option<i32>) =
		sql::query(
			"SELECT github_account_id, github_account_login, github_account_type, organization_id
			 FROM installations
			 WHERE github_installation_id = 6001",
		)
		.one(&state.db)
		.await
		.unwrap();
	assert_eq!(account_id, None);
	assert_eq!(login, "org-a");
	assert_eq!(account_type, "Organization");
	assert_eq!(org_id, Some(orig_org_id));
	let injected_repo: i64 =
		sql::query("SELECT COUNT(*) FROM repositories WHERE github_repo_id = 96002")
			.one(&state.db)
			.await
			.unwrap();
	assert_eq!(injected_repo, 0);
	let org_b_count: i64 = sql::query("SELECT COUNT(*) FROM organizations WHERE github_id = 9999")
		.one(&state.db)
		.await
		.unwrap();
	assert_eq!(org_b_count, 0);

	// 2. Conflicting `suspend` webhook still suspends the installation while rolling back
	// the conflicting account-id write.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "suspend",
				"installation": {"id": 6001, "account": {"id": 9999, "login": "org-b", "type": "User"}}
			}),
		)
		.await,
		StatusCode::OK
	);
	let (target_type, account_id_after_suspend): (String, Option<i64>) = sql::query(
		"SELECT target_type, github_account_id FROM installations WHERE github_installation_id = 6001",
	)
	.one(&state.db)
	.await
	.unwrap();
	assert_eq!(target_type, "suspended");
	assert_eq!(account_id_after_suspend, None);
	let org_b_count: i64 = sql::query("SELECT COUNT(*) FROM organizations WHERE github_id = 9999")
		.one(&state.db)
		.await
		.unwrap();
	assert_eq!(org_b_count, 0);
}

#[tokio::test]
async fn sync_installation_begin_immediate_waits_for_concurrent_dashboard_writer() {
	struct TempDbCleanup(std::path::PathBuf);
	impl Drop for TempDbCleanup {
		fn drop(&mut self) {
			let _ = std::fs::remove_file(&self.0);
			let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
			let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
		}
	}

	let db_path = std::env::temp_dir().join(format!(
		"monochange-webhook-immediate-{}.db",
		uuid::Uuid::new_v4()
	));
	let _cleanup = TempDbCleanup(db_path.clone());
	let db_url = format!("sqlite://{}", db_path.display());
	let db = monochange_app_db::create_pool(&db_url).await.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();

	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": db_url,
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

	// Seed an existing legacy installation with NULL github_account_id.
	assert_eq!(
		deliver(
			&state,
			serde_json::json!({
				"action": "created",
				"installation": {"id": 7001, "account": {"id": 9001, "login": "concurrent-org", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories": [{"id": 97001, "full_name": "concurrent-org/repo-1", "private": true}]
			}),
		)
		.await,
		StatusCode::OK
	);
	let installation_row_id: i32 =
		sql::query("SELECT id FROM installations WHERE github_installation_id = 7001")
			.one(&db)
			.await
			.unwrap();
	sql::query("UPDATE installations SET github_account_id = NULL WHERE id = ?1")
		.bind(installation_row_id)
		.execute(&db)
		.await
		.unwrap();

	// Hold a BEGIN IMMEDIATE transaction (as the dashboard's link_legacy_installations does)
	// while a webhook delivery runs concurrently. With a deferred transaction, the webhook
	// would read first and fail with SQLITE_BUSY_SNAPSHOT when upgrading to a write lock;
	// with BEGIN IMMEDIATE it waits on busy_timeout and commits cleanly after we release.
	let dashboard_tx = db.begin().await.unwrap();
	let webhook_state = state.clone();
	let webhook_task = tokio::spawn(async move {
		deliver(
			&webhook_state,
			serde_json::json!({
				"action": "added",
				"installation": {"id": 7001, "account": {"id": 9001, "login": "concurrent-org", "type": "Organization"}},
				"sender": {"id": 101, "login": "alice"},
				"repositories_added": [{"id": 97002, "full_name": "concurrent-org/repo-2", "private": false}]
			}),
		)
		.await
	});

	tokio::time::sleep(std::time::Duration::from_millis(60)).await;
	let outcome = monochange_app_db::projects::link_installation_organization(
		&dashboard_tx,
		installation_row_id,
		&monochange_app_db::projects::AccountIdentity {
			provider: monochange_app_db::projects::GITHUB.to_owned(),
			external_id: 9001,
			login: "concurrent-org".to_owned(),
			account_type: "Organization".to_owned(),
			avatar_url: None,
		},
	)
	.await
	.unwrap();
	assert!(matches!(
		outcome,
		monochange_app_db::projects::LinkInstallationOutcome::Linked(_)
	));
	dashboard_tx.commit().await.unwrap();

	let webhook_status = webhook_task.await.unwrap();
	assert_eq!(
		webhook_status,
		StatusCode::OK,
		"BEGIN IMMEDIATE webhook must wait for concurrent dashboard commit instead of failing with SQLITE_BUSY_SNAPSHOT"
	);

	let (repo_count, account_id): (i64, Option<i64>) = sql::query(
		"SELECT (SELECT COUNT(*) FROM repositories WHERE installation_id = i.id), i.github_account_id
		 FROM installations i
		 WHERE i.id = ?1",
	)
	.bind(installation_row_id)
	.one(&db)
	.await
	.unwrap();
	assert_eq!(repo_count, 2);
	assert_eq!(account_id, Some(9001));
}
