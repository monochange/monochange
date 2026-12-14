//! Organisations and projects round-trip through the migrated schema.

// `#[tokio::test]` builds its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use super::AccountIdentity;
use super::GITHUB;
use super::LinkInstallationOutcome;
use super::ProjectDraft;
use super::ProjectRepositoryRecord;
use super::ProjectStoreError;
use super::create_project;
use super::delete_project;
use super::find_organization;
use super::find_project;
use super::link_installation_organization;
use super::list_projects;
use super::project_repositories;
use super::update_project;
use crate::DbPool;

async fn pool() -> DbPool {
	let pool = crate::create_pool("sqlite::memory:").await.unwrap();
	crate::run_migrations(&pool).await.unwrap();
	sqlx::query("INSERT INTO users (id, github_id, github_login, github_access_token) VALUES (1, 101, 'alice', '')")
		.execute(&pool)
		.await
		.unwrap();
	sqlx::query("INSERT INTO installations (id, user_id, github_installation_id, github_account_login, github_account_type) VALUES (1, 1, 1001, 'acme', 'Organization'), (2, 1, 1002, 'acme', 'Organization')")
		.execute(&pool)
		.await
		.unwrap();
	pool
}

fn acme(login: &str, avatar: Option<&str>) -> AccountIdentity {
	AccountIdentity {
		provider: GITHUB.to_owned(),
		external_id: 5001,
		login: login.to_owned(),
		account_type: "Organization".to_owned(),
		avatar_url: avatar.map(str::to_owned),
	}
}

async fn link(pool: &DbPool, installation_id: i32, account: &AccountIdentity) -> i32 {
	let mut connection = pool.acquire().await.unwrap();
	let LinkInstallationOutcome::Linked(organization_id) =
		link_installation_organization(&mut connection, installation_id, account)
			.await
			.unwrap()
	else {
		panic!("expected installation {installation_id} to link");
	};
	organization_id
}

fn repository(external_id: i64, full_name: &str) -> ProjectRepositoryRecord {
	ProjectRepositoryRecord {
		provider: GITHUB.to_owned(),
		external_id,
		full_name: full_name.to_owned(),
	}
}

fn draft(slug: &str, repositories: Vec<ProjectRepositoryRecord>) -> ProjectDraft {
	ProjectDraft {
		slug: slug.to_owned(),
		name: "Invoices".to_owned(),
		description: "Billing apps".to_owned(),
		repositories,
	}
}

#[tokio::test]
async fn installations_share_one_organisation_that_follows_renames() {
	let pool = pool().await;
	let first = link(&pool, 1, &acme("acme", Some("https://avatars/acme.png"))).await;
	// A reinstall or rename keeps the same organisation row and its avatar.
	let second = link(&pool, 2, &acme("acme-co", None)).await;
	assert_eq!(first, second);

	let organization = find_organization(&pool, GITHUB, "ACME-CO")
		.await
		.unwrap()
		.unwrap();
	assert_eq!(organization.id, first);
	assert_eq!(organization.external_id, 5001);
	assert_eq!(organization.login, "acme-co");
	assert_eq!(organization.account_type, "Organization");
	assert_eq!(
		organization.avatar_url.as_deref(),
		Some("https://avatars/acme.png")
	);
	assert_eq!(organization.provider, GITHUB);
	assert!(
		find_organization(&pool, GITHUB, "acme")
			.await
			.unwrap()
			.is_none()
	);

	let linked: Vec<Option<i32>> =
		sqlx::query_scalar("SELECT organization_id FROM installations ORDER BY id")
			.fetch_all(&pool)
			.await
			.unwrap();
	assert_eq!(linked, [Some(first), Some(first)]);
}

#[tokio::test]
async fn duplicate_display_logins_do_not_select_a_tenant() {
	let pool = pool().await;
	let first = link(&pool, 1, &acme("acme", None)).await;
	let mut reused = acme("ACME", None);
	reused.external_id = 9001;
	let second = link(&pool, 2, &reused).await;
	assert_ne!(first, second);
	assert!(find_organization(&pool, GITHUB, "acme").await.is_err());
}

#[tokio::test]
async fn projects_are_created_listed_updated_and_deleted() {
	let pool = pool().await;
	let organization = link(&pool, 1, &acme("acme", None)).await;
	let id = create_project(
		&pool,
		organization,
		1,
		&draft(
			"invoices",
			vec![repository(12, "acme/web"), repository(11, "acme/api")],
		),
	)
	.await
	.unwrap();

	let project = find_project(&pool, organization, "invoices")
		.await
		.unwrap()
		.unwrap();
	assert_eq!(project.id, id);
	assert_eq!(project.name, "Invoices");
	assert_eq!(project.description, "Billing apps");
	assert_eq!(project.repository_count, 2);
	let names: Vec<_> = project_repositories(&pool, id)
		.await
		.unwrap()
		.into_iter()
		.map(|repository| repository.full_name)
		.collect();
	assert_eq!(names, ["acme/api", "acme/web"]);

	let mut renamed = draft("billing", vec![repository(11, "acme/api")]);
	renamed.name = "Billing".to_owned();
	update_project(&pool, id, &renamed).await.unwrap();
	let projects = list_projects(&pool, organization).await.unwrap();
	assert_eq!(projects.len(), 1);
	assert_eq!(projects[0].slug, "billing");
	assert_eq!(projects[0].repository_count, 1);
	assert!(
		find_project(&pool, organization, "invoices")
			.await
			.unwrap()
			.is_none()
	);

	delete_project(&pool, id).await.unwrap();
	assert!(list_projects(&pool, organization).await.unwrap().is_empty());
	let orphaned: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM project_repositories")
		.fetch_one(&pool)
		.await
		.unwrap();
	assert_eq!(orphaned, 0);
}

#[tokio::test]
async fn slugs_are_unique_within_an_organisation() {
	let pool = pool().await;
	let organization = link(&pool, 1, &acme("acme", None)).await;
	create_project(&pool, organization, 1, &draft("invoices", vec![]))
		.await
		.unwrap();
	let duplicate = create_project(&pool, organization, 1, &draft("invoices", vec![]))
		.await
		.unwrap_err();

	assert!(matches!(duplicate, ProjectStoreError::SlugTaken(ref slug) if slug == "invoices"));
	assert_eq!(
		duplicate.to_string(),
		"a project with the slug `invoices` already exists in this organisation"
	);

	let other = create_project(&pool, organization, 1, &draft("other", vec![]))
		.await
		.unwrap();
	let clash = update_project(&pool, other, &draft("invoices", vec![]))
		.await
		.unwrap_err();
	assert!(matches!(clash, ProjectStoreError::SlugTaken(_)));
}

#[tokio::test]
async fn projects_outlive_a_reinstall() {
	let pool = pool().await;
	let organization = link(&pool, 1, &acme("acme", None)).await;
	let id = create_project(
		&pool,
		organization,
		1,
		&draft("invoices", vec![repository(11, "acme/api")]),
	)
	.await
	.unwrap();
	sqlx::query("DELETE FROM installations")
		.execute(&pool)
		.await
		.unwrap();
	let repositories = project_repositories(&pool, id).await.unwrap();
	assert_eq!(repositories, [repository(11, "acme/api")]);
}

#[tokio::test]
async fn database_failures_are_not_mistaken_for_slug_clashes() {
	let pool = pool().await;
	// No organisation with id 999 exists, so the foreign key rejects it.
	let error = create_project(&pool, 999, 1, &draft("invoices", vec![]))
		.await
		.unwrap_err();
	assert!(matches!(error, ProjectStoreError::Database(_)));
	pool.close().await;
	assert!(matches!(
		update_project(&pool, 1, &draft("x", vec![])).await,
		Err(ProjectStoreError::Database(_))
	));
}

#[derive(Default)]
struct CapturedEvent {
	level: String,
	fields: Vec<(String, String)>,
}

struct WarnCapture {
	events: std::sync::Arc<std::sync::Mutex<Vec<CapturedEvent>>>,
}

struct FieldRecorder<'a>(&'a mut Vec<(String, String)>);

impl tracing::field::Visit for FieldRecorder<'_> {
	fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
		self.0.push((field.name().to_owned(), format!("{value:?}")));
	}
}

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
		self.events.lock().unwrap().push(CapturedEvent {
			level: event.metadata().level().as_str().to_owned(),
			fields,
		});
	}

	fn enter(&self, _span: &tracing::span::Id) {}

	fn exit(&self, _span: &tracing::span::Id) {}
}

#[tokio::test]
async fn link_installation_organization_fills_null_and_refuses_conflicting_account() {
	use tracing::instrument::WithSubscriber;

	let pool = pool().await;

	// Installation 1 starts with NULL github_account_id; linking fills it.
	let initial: Option<i64> =
		sqlx::query_scalar("SELECT github_account_id FROM installations WHERE id = 1")
			.fetch_one(&pool)
			.await
			.unwrap();
	assert_eq!(initial, None);

	let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
	let subscriber = WarnCapture {
		events: std::sync::Arc::clone(&events),
	};
	let org_id = link(&pool, 1, &acme("acme", None))
		.with_subscriber(subscriber)
		.await;
	let filled: (Option<i32>, Option<i64>) =
		sqlx::query_as("SELECT organization_id, github_account_id FROM installations WHERE id = 1")
			.fetch_one(&pool)
			.await
			.unwrap();
	assert_eq!(filled, (Some(org_id), Some(5001)));
	assert!(
		events.lock().unwrap().is_empty(),
		"filling a NULL github_account_id should not emit a warning"
	);

	// Re-linking with the same account id keeps the value without warning.
	let subscriber = WarnCapture {
		events: std::sync::Arc::clone(&events),
	};
	link(&pool, 1, &acme("acme-renamed", None))
		.with_subscriber(subscriber)
		.await;
	let unchanged: Option<i64> =
		sqlx::query_scalar("SELECT github_account_id FROM installations WHERE id = 1")
			.fetch_one(&pool)
			.await
			.unwrap();
	assert_eq!(unchanged, Some(5001));
	assert!(events.lock().unwrap().is_empty());

	// 1. Stored github_account_id conflict: installation 2 stores 7777 and is unlinked;
	// attempting to link with account 8888 is refused and writes nothing.
	sqlx::query("UPDATE installations SET github_account_id = 7777 WHERE id = 2")
		.execute(&pool)
		.await
		.unwrap();

	let subscriber = WarnCapture {
		events: std::sync::Arc::clone(&events),
	};
	let mut different_account = acme("secret-login-must-not-appear", None);
	different_account.external_id = 8888;
	let mut connection = pool.acquire().await.unwrap();
	let outcome = link_installation_organization(&mut connection, 2, &different_account)
		.with_subscriber(subscriber)
		.await
		.unwrap();
	drop(connection);
	assert_eq!(outcome, LinkInstallationOutcome::AccountConflict);

	let preserved: (Option<i32>, Option<i64>) =
		sqlx::query_as("SELECT organization_id, github_account_id FROM installations WHERE id = 2")
			.fetch_one(&pool)
			.await
			.unwrap();
	assert_eq!(preserved, (None, Some(7777)));
	assert!(
		find_organization(&pool, GITHUB, "secret-login-must-not-appear")
			.await
			.unwrap()
			.is_none(),
		"conflicting link must not create or mutate an organisation row"
	);

	{
		let captured = events.lock().unwrap();
		assert_eq!(captured.len(), 1, "mismatch must emit exactly one warning");
		assert_eq!(captured[0].level, "WARN");
		assert!(
			captured[0]
				.fields
				.iter()
				.any(|(name, value)| name == "installation_id" && value == "2"),
			"warning must include installation_id=2: {:?}",
			captured[0].fields
		);
		assert!(
			captured[0]
				.fields
				.iter()
				.all(|(_, value)| !value.contains("secret-login-must-not-appear")),
			"warning must not log account logins: {:?}",
			captured[0].fields
		);
	}

	// 2. Linked organisation conflict: installation 2 has NULL github_account_id but
	// points at org 1 (github_id = 5001); linking with account 9999 is refused and
	// leaves both organization_id and github_account_id unchanged.
	events.lock().unwrap().clear();
	sqlx::query(
		"UPDATE installations SET organization_id = $1, github_account_id = NULL WHERE id = 2",
	)
	.bind(org_id)
	.execute(&pool)
	.await
	.unwrap();
	let subscriber = WarnCapture {
		events: std::sync::Arc::clone(&events),
	};
	let mut mismatched_org_account = acme("other-org-secret-login", None);
	mismatched_org_account.external_id = 9999;
	let mut connection = pool.acquire().await.unwrap();
	let outcome = link_installation_organization(&mut connection, 2, &mismatched_org_account)
		.with_subscriber(subscriber)
		.await
		.unwrap();
	drop(connection);
	assert_eq!(outcome, LinkInstallationOutcome::AccountConflict);

	let preserved_linked: (Option<i32>, Option<i64>) =
		sqlx::query_as("SELECT organization_id, github_account_id FROM installations WHERE id = 2")
			.fetch_one(&pool)
			.await
			.unwrap();
	assert_eq!(preserved_linked, (Some(org_id), None));
	assert!(
		find_organization(&pool, GITHUB, "other-org-secret-login")
			.await
			.unwrap()
			.is_none(),
		"mismatched linked organisation must not create or mutate an organisation row"
	);
	let captured = events.lock().unwrap();
	assert_eq!(captured.len(), 1);
	assert_eq!(captured[0].level, "WARN");
	assert!(
		captured[0]
			.fields
			.iter()
			.any(|(name, value)| name == "installation_id" && value == "2")
	);
	assert!(
		captured[0]
			.fields
			.iter()
			.all(|(_, value)| !value.contains("other-org-secret-login"))
	);
}

#[tokio::test]
async fn link_installation_organization_returns_unavailable_and_rolls_back_for_missing_installation()
 {
	let pool = pool().await;
	let org_id = link(&pool, 1, &acme("acme", Some("https://avatars/acme.png"))).await;

	// Non-existent installation with a brand-new account must return
	// InstallationUnavailable and leave the organizations table untouched.
	let mut ghost = acme("ghost-org", Some("https://avatars/ghost.png"));
	ghost.external_id = 6001;
	let mut connection = pool.acquire().await.unwrap();
	let outcome = link_installation_organization(&mut connection, 999, &ghost)
		.await
		.unwrap();
	assert_eq!(outcome, LinkInstallationOutcome::InstallationUnavailable);

	// Non-existent installation referencing an existing organisation must also
	// roll back any login/avatar update on that organisation row.
	let outcome = link_installation_organization(
		&mut connection,
		999,
		&acme("acme-must-not-update", Some("https://avatars/new.png")),
	)
	.await
	.unwrap();
	drop(connection);
	assert_eq!(outcome, LinkInstallationOutcome::InstallationUnavailable);

	let org_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM organizations")
		.fetch_one(&pool)
		.await
		.unwrap();
	assert_eq!(org_count, 1);
	let existing = find_organization(&pool, GITHUB, "acme")
		.await
		.unwrap()
		.unwrap();
	assert_eq!(existing.id, org_id);
	assert_eq!(existing.login, "acme");
	assert_eq!(
		existing.avatar_url.as_deref(),
		Some("https://avatars/acme.png")
	);
	assert!(
		find_organization(&pool, GITHUB, "ghost-org")
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn link_installation_organization_rolls_back_savepoint_inside_outer_transaction_on_zero_row_update()
 {
	let pool = pool().await;
	let org_id = link(&pool, 1, &acme("acme", Some("https://avatars/acme.png"))).await;

	let mut outer = pool.begin().await.unwrap();
	// An earlier write in the outer transaction must still commit after the
	// inner savepoint rolls back.
	sqlx::query("UPDATE users SET github_login = 'alice-outer' WHERE id = 1")
		.execute(&mut *outer)
		.await
		.unwrap();

	let mut ghost = acme("ghost-in-tx", None);
	ghost.external_id = 6002;
	assert_eq!(
		link_installation_organization(&mut outer, 999, &ghost)
			.await
			.unwrap(),
		LinkInstallationOutcome::InstallationUnavailable
	);
	assert_eq!(
		link_installation_organization(&mut outer, 999, &acme("acme-mutated-in-tx", None))
			.await
			.unwrap(),
		LinkInstallationOutcome::InstallationUnavailable
	);
	outer.commit().await.unwrap();

	let user_login: String = sqlx::query_scalar("SELECT github_login FROM users WHERE id = 1")
		.fetch_one(&pool)
		.await
		.unwrap();
	assert_eq!(user_login, "alice-outer");

	let org_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM organizations")
		.fetch_one(&pool)
		.await
		.unwrap();
	assert_eq!(org_count, 1);
	let existing = find_organization(&pool, GITHUB, "acme")
		.await
		.unwrap()
		.unwrap();
	assert_eq!(existing.id, org_id);
	assert_eq!(existing.login, "acme");
	assert!(
		find_organization(&pool, GITHUB, "ghost-in-tx")
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn link_installation_organization_rejects_non_positive_github_account_id() {
	let pool = pool().await;
	let org_id = link(&pool, 1, &acme("acme", None)).await;

	for bad_id in [0_i64, -1_i64] {
		let mut invalid = acme("invalid-github-id", None);
		invalid.external_id = bad_id;
		let mut connection = pool.acquire().await.unwrap();

		// Linked installation 1 keeps its existing org link and github_account_id.
		assert_eq!(
			link_installation_organization(&mut connection, 1, &invalid)
				.await
				.unwrap(),
			LinkInstallationOutcome::InvalidAccount
		);
		// Unlinked installation 2 stays unlinked with NULL github_account_id.
		assert_eq!(
			link_installation_organization(&mut connection, 2, &invalid)
				.await
				.unwrap(),
			LinkInstallationOutcome::InvalidAccount
		);
		drop(connection);

		let inst_one: (Option<i32>, Option<i64>) = sqlx::query_as(
			"SELECT organization_id, github_account_id FROM installations WHERE id = 1",
		)
		.fetch_one(&pool)
		.await
		.unwrap();
		assert_eq!(inst_one, (Some(org_id), Some(5001)));

		let inst_two: (Option<i32>, Option<i64>) = sqlx::query_as(
			"SELECT organization_id, github_account_id FROM installations WHERE id = 2",
		)
		.fetch_one(&pool)
		.await
		.unwrap();
		assert_eq!(inst_two, (None, None));
	}

	let org_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM organizations")
		.fetch_one(&pool)
		.await
		.unwrap();
	assert_eq!(org_count, 1);
}

#[tokio::test]
async fn list_projects_for_organizations_batches_and_groups_projects() {
	let pool = pool().await;
	assert!(
		super::list_projects_for_organizations(&pool, &[])
			.await
			.unwrap()
			.is_empty()
	);

	let first_org = link(&pool, 1, &acme("acme", None)).await;
	let mut beta = acme("beta", None);
	beta.external_id = 5002;
	let second_org = link(&pool, 2, &beta).await;

	create_project(
		&pool,
		first_org,
		1,
		&draft("zeta", vec![repository(11, "acme/api")]),
	)
	.await
	.unwrap();
	let mut alpha_draft = draft("alpha", vec![]);
	alpha_draft.name = "Alpha".to_owned();
	create_project(&pool, first_org, 1, &alpha_draft)
		.await
		.unwrap();
	create_project(
		&pool,
		second_org,
		1,
		&draft("core", vec![repository(21, "beta/core")]),
	)
	.await
	.unwrap();

	let grouped = super::list_projects_for_organizations(&pool, &[first_org, second_org, 999])
		.await
		.unwrap();
	assert_eq!(
		grouped[&first_org]
			.iter()
			.map(|project| project.slug.as_str())
			.collect::<Vec<_>>(),
		vec!["alpha", "zeta"]
	);
	assert_eq!(grouped[&second_org].len(), 1);
	assert_eq!(grouped[&second_org][0].slug, "core");
	assert_eq!(grouped[&second_org][0].repository_count, 1);
	assert!(!grouped.contains_key(&999));
}

#[tokio::test]
async fn find_organizations_by_ids_batches_lookups_and_filters_provider() {
	let pool = pool().await;
	assert!(
		super::find_organizations_by_ids(&pool, GITHUB, &[])
			.await
			.unwrap()
			.is_empty()
	);

	let first_org = link(&pool, 1, &acme("acme", None)).await;
	let mut beta = acme("beta", None);
	beta.external_id = 5002;
	let second_org = link(&pool, 2, &beta).await;

	let fetched = super::find_organizations_by_ids(&pool, GITHUB, &[first_org, second_org, 999])
		.await
		.unwrap();
	assert_eq!(fetched.len(), 2);
	assert_eq!(fetched[&first_org].login, "acme");
	assert_eq!(fetched[&second_org].login, "beta");
	assert!(!fetched.contains_key(&999));
	assert!(
		super::find_organizations_by_ids(&pool, "gitlab", &[first_org, second_org])
			.await
			.unwrap()
			.is_empty()
	);
}
