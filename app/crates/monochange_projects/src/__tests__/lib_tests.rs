//! Fixtures the tests of this crate share.

#![allow(clippy::disallowed_methods)]

/// One project with feedback, as the console and portal tests use it.
pub(crate) mod feedback {
	use std::sync::Arc;

	use monochange_app_api::AppSecrets;
	use monochange_app_api::AppState;
	use monochange_app_db::projects::AccountIdentity;
	use monochange_app_db::projects::GITHUB;
	use monochange_app_db::sql;
	use monochange_app_feedback::FeedbackKind;
	use monochange_app_feedback::FeedbackSubmission;
	use monochange_app_feedback::SubmitterIdentity;
	use monochange_shared::SessionUser;

	use crate::server_fns::organizations::ProjectRef;

	/// Alice maintains `alice/pocketbook` with a public and a private repository.
	pub(crate) async fn state() -> Arc<AppState> {
		let db = monochange_app_db::create_pool("sqlite::memory:")
			.await
			.unwrap();
		monochange_app_db::run_migrations(&db).await.unwrap();
		sql::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', 'unused'), (2, 202, 'bob', 'unused'), (3, 303, 'carol', 'unused'), (4, 404, 'dave', 'unused')").execute(&db).await.unwrap();
		sql::query("INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type) VALUES (1, 1, 1001, 'alice', 'User'), (2, 2, 1002, 'bob', 'User')").execute(&db).await.unwrap();
		sql::query("INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private) VALUES (1, 11, 'alice/web', 0), (1, 12, 'alice/api', 1), (2, 21, 'bob/app', 0)").execute(&db).await.unwrap();
		let connection = db.begin().await.unwrap();
		let monochange_app_db::projects::LinkInstallationOutcome::Linked(organization) =
			monochange_app_db::projects::link_installation_organization(
				&connection,
				1,
				&AccountIdentity {
					provider: GITHUB.to_owned(),
					external_id: 101,
					login: "alice".to_owned(),
					account_type: "User".to_owned(),
					avatar_url: None,
				},
			)
			.await
			.unwrap()
		else {
			panic!("expected installation 1 to link");
		};
		connection.commit().await.unwrap();
		sql::query("INSERT INTO projects (id, organization_id, slug, name, description) VALUES (1, ?1, 'pocketbook', 'Pocketbook', 'Invoicing')").bind(organization).execute(&db).await.unwrap();

		sql::query("INSERT INTO project_repositories (project_id, repository_external_id, full_name) VALUES (1, 11, 'alice/web'), (1, 12, 'alice/api')").execute(&db).await.unwrap();
		let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
			"database_url": "sqlite::memory:",
			"jwt_secret": "feedback-test-signing-key",
			"token_encryption_key": "test-token-encryption-key",
			"github_client_id": "",
			"github_client_secret": "",
		}))
		.unwrap();
		Arc::new(AppState::new(db, secrets).unwrap())
	}

	/// Alice's project, as `user` manages it: 1 is Alice, who maintains it, 2
	/// is Bob, and 3 and 4 are Carol and Dave, who use it.
	pub(crate) fn project(user: i32) -> ProjectRef<'static> {
		ProjectRef {
			user_id: user,
			organization: "alice",
			project: "pocketbook",
		}
	}

	/// The GitHub account behind each fixture user.
	pub(crate) fn account(user: i32) -> SessionUser {
		let (github_id, login) = match user {
			1 => (101, "alice"),
			2 => (202, "bob"),
			3 => (303, "carol"),
			_ => (404, "dave"),
		};

		SessionUser {
			github_id,
			github_login: login.to_owned(),
			github_avatar_url: None,
			plan_tier: "free".to_owned(),
		}
	}

	pub(crate) async fn submit(
		state: &Arc<AppState>,
		submitter: &str,
		kind: FeedbackKind,
		description: &str,
	) -> String {
		let public = monochange_app_api::feedback::public_project(state, "alice", "pocketbook")
			.await
			.unwrap()
			.unwrap();
		let submission = FeedbackSubmission {
			kind,
			description: description.to_owned(),
			page: None,
			attachments: Vec::new(),
			submitter: SubmitterIdentity {
				anonymous_id: submitter.to_owned(),
				email: None,
			},
			app_slug: monochange_app_api::feedback::PORTAL_APP.to_owned(),
		};
		monochange_app_api::feedback::update(state, &public.scope, |service| {
			service.receive(submission.clone())
		})
		.await
		.unwrap()
		.id
	}
}
