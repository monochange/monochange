//! Unit tests for model key schema constraints, CRUD, and resolution order.

#![allow(clippy::disallowed_methods)]

use super::NewModelKey;
use super::RepositoryModelLookup;
use super::RepositoryOwnerKind;
use super::SetRepositoryLinkOutcome;
use super::VERIFIED_OWNER_PREDICATE;
use super::create_user_key;
use super::delete_organization_key;
use super::delete_user_key;
use super::delete_user_key_link;
use super::find_key_by_id;
use super::find_repository_ownership;
use super::get_organization_key;
use super::installation_owner_kinds;
use super::list_user_key_links;
use super::list_user_keys;
use super::list_user_repository_links;
use super::organizations_with_active_keys;
use super::resolve_key_for_github_repository;
use super::set_organization_key;
use super::set_repository_link;
use super::touch_last_used;

async fn setup_db() -> crate::DbPool {
	let pool = crate::create_pool("sqlite::memory:").await.unwrap();
	crate::run_migrations(&pool).await.unwrap();
	sqlx::query(
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES (1, 101, 'alice', 'tok'), (2, 202, 'bob', 'tok')",
	)
	.execute(&pool)
	.await
	.unwrap();
	sqlx::query(
		"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
		 VALUES
		    (1, 'github', 101, 'alice', 'User'),
		    (2, 'github', 202, 'bob', 'User'),
		    (10, 'github', 5001, 'acme', 'Organization')",
	)
	.execute(&pool)
	.await
	.unwrap();
	sqlx::query(
		"INSERT INTO installations (
			id, user_id, github_installation_id, github_account_id, github_account_login,
			github_account_type, organization_id
		 ) VALUES
		    (1, 1, 1001, 101, 'alice', 'User', 1),
		    (2, 1, 1002, 5001, 'acme', 'Organization', 10),
		    (3, 2, 1003, 202, 'bob', 'User', 2)",
	)
	.execute(&pool)
	.await
	.unwrap();
	sqlx::query(
		"INSERT INTO repositories (id, installation_id, github_repo_id, github_full_name)
		 VALUES
		    (100, 1, 90001, 'alice/app'),
		    (200, 2, 90002, 'acme/service')",
	)
	.execute(&pool)
	.await
	.unwrap();
	pool
}

/// Seed a legacy personal link directly in SQL (as could exist on an org or
/// unknown repo from before personal links were restricted to User accounts).
async fn insert_legacy_link(
	pool: &crate::DbPool,
	repository_id: i32,
	installation_id: i32,
	repository_full_name: &str,
	model_key_id: i32,
) {
	sqlx::query(
		"INSERT INTO repository_model_links (
			repository_id, installation_id, repository_full_name, model_key_id
		 ) VALUES ($1, $2, $3, $4)",
	)
	.bind(repository_id)
	.bind(installation_id)
	.bind(repository_full_name)
	.bind(model_key_id)
	.execute(pool)
	.await
	.unwrap();
}

#[tokio::test]
async fn check_constraints_enforce_xor_owner_valid_provider_and_base_url() {
	let pool = setup_db().await;

	// Neither user_id nor organization_id -> rejected.
	assert!(
		sqlx::query(
			"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
			 VALUES (NULL, NULL, 'bad', 'openrouter', NULL, 'm', 'v1:x', '1234')"
		)
		.execute(&pool)
		.await
		.is_err()
	);

	// Both user_id and organization_id -> rejected.
	assert!(
		sqlx::query(
			"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
			 VALUES (1, 10, 'bad', 'openrouter', NULL, 'm', 'v1:x', '1234')"
		)
		.execute(&pool)
		.await
		.is_err()
	);

	// Unknown provider -> rejected.
	assert!(
		sqlx::query(
			"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
			 VALUES (1, NULL, 'bad', 'claude', NULL, 'm', 'v1:x', '1234')"
		)
		.execute(&pool)
		.await
		.is_err()
	);

	// base_url set for non-openai-compatible provider -> rejected.
	assert!(
		sqlx::query(
			"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
			 VALUES (1, NULL, 'bad', 'openrouter', 'https://example.com', 'm', 'v1:x', '1234')"
		)
		.execute(&pool)
		.await
		.is_err()
	);

	// base_url missing for openai-compatible provider -> rejected.
	assert!(
		sqlx::query(
			"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
			 VALUES (1, NULL, 'bad', 'openai-compatible', NULL, 'm', 'v1:x', '1234')"
		)
		.execute(&pool)
		.await
		.is_err()
	);

	// Duplicate active org key -> rejected by unique index.
	sqlx::query(
		"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
		 VALUES (NULL, 10, 'first', 'openrouter', NULL, 'm', 'v1:x', '1234')",
	)
	.execute(&pool)
	.await
	.unwrap();
	assert!(
		sqlx::query(
			"INSERT INTO model_keys (user_id, organization_id, label, provider, base_url, model, sealed_api_key, key_hint)
			 VALUES (NULL, 10, 'second', 'ollama', NULL, 'm', 'v1:y', '5678')"
		)
		.execute(&pool)
		.await
		.is_err()
	);
}

#[tokio::test]
async fn resolution_scopes_org_repos_to_org_keys_and_user_repos_to_personal_keys() {
	let pool = setup_db().await;

	// Unknown repo -> NotInstalled.
	assert_eq!(
		resolve_key_for_github_repository(&pool, 999_999, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::NotInstalled
	);

	// Installed org repo with no org key -> None.
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 200,
			key: None,
		}
	);

	let user_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:sealed-user-key",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();

	// User repo can link and resolve a personal key.
	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(user_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 101)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 100,
			key: Some(Box::new(user_key.clone())),
		}
	);

	// Defence in depth: set_repository_link refuses to write a personal link on an org repo.
	assert_eq!(
		set_repository_link(&pool, 200, 2, Some(user_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::InstallationChanged
	);

	// Even when a legacy personal link already exists on an org repo, resolution
	// ignores it completely and returns None when the org has no key.
	insert_legacy_link(&pool, 200, 2, "acme/service", user_key.id).await;
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 200,
			key: None,
		}
	);

	// Add an org key -> org repo uses the org key.
	let org_key = set_organization_key(
		&pool,
		10,
		&NewModelKey {
			label: "Acme org",
			provider: "opencode-go",
			base_url: None,
			model: "deepseek-v4.1-flash",
			sealed_api_key: "v1:sealed-org-key",
			key_hint: "9999",
		},
	)
	.await
	.unwrap();
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 200,
			key: Some(Box::new(org_key.clone())),
		}
	);

	// Replacing org key keeps exactly one active org key.
	let replaced_org_key = set_organization_key(
		&pool,
		10,
		&NewModelKey {
			label: "Acme org v2",
			provider: "ollama",
			base_url: None,
			model: "deepseek-v3.1:671b-cloud",
			sealed_api_key: "v1:sealed-org-key-2",
			key_hint: "8888",
		},
	)
	.await
	.unwrap();
	assert_eq!(
		get_organization_key(&pool, 10).await.unwrap(),
		Some(replaced_org_key.clone())
	);
	assert!(find_key_by_id(&pool, org_key.id).await.unwrap().is_none());

	// Removing org key returns None (never falls back to the legacy personal link).
	assert!(delete_organization_key(&pool, 10).await.unwrap());
	assert!(!delete_organization_key(&pool, 10).await.unwrap());
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 200,
			key: None,
		}
	);

	// Unlinking a legacy personal link on an org repo still succeeds cleanly.
	assert_eq!(
		set_repository_link(&pool, 200, 2, None).await.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	// Idempotent clear against the still-matching installation succeeds.
	assert_eq!(
		set_repository_link(&pool, 200, 2, None).await.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 200,
			key: None,
		}
	);

	// Clearing the user repo link returns None.
	assert_eq!(
		set_repository_link(&pool, 100, 1, None).await.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 101)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 100,
			key: None,
		}
	);
}

#[tokio::test]
async fn crud_isolation_debug_redaction_and_last_used() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice key",
			provider: "openai-compatible",
			base_url: Some("https://api.example.com/v1"),
			model: "deepseek-v4.1-flash",
			sealed_api_key: "v1:super-secret-ciphertext",
			key_hint: "abcd",
		},
	)
	.await
	.unwrap();

	let debug_repr = format!("{alice_key:?}");
	assert!(!debug_repr.contains("super-secret-ciphertext"));
	assert!(debug_repr.contains("[redacted]"));
	assert!(alice_key.last_used_at.is_none());

	touch_last_used(&pool, alice_key.id).await.unwrap();
	let refreshed = find_key_by_id(&pool, alice_key.id).await.unwrap().unwrap();
	assert!(refreshed.last_used_at.is_some());

	assert_eq!(list_user_keys(&pool, 1).await.unwrap().len(), 1);
	assert!(list_user_keys(&pool, 2).await.unwrap().is_empty());

	// Bob cannot delete Alice's key.
	assert!(!delete_user_key(&pool, 2, alice_key.id).await.unwrap());
	assert_eq!(list_user_keys(&pool, 1).await.unwrap().len(), 1);

	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	assert_eq!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.get(&100),
		Some(&alice_key.id)
	);
	assert!(
		list_user_repository_links(&pool, 2)
			.await
			.unwrap()
			.is_empty()
	);

	let ownership = find_repository_ownership(&pool, 100)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(ownership.installer_user_id, 1);
	assert_eq!(ownership.owner_kind, RepositoryOwnerKind::User);
	assert!(
		find_repository_ownership(&pool, 9999)
			.await
			.unwrap()
			.is_none()
	);

	assert!(
		installation_owner_kinds(&pool, &[])
			.await
			.unwrap()
			.is_empty()
	);
	let kinds = installation_owner_kinds(&pool, &[1, 2]).await.unwrap();
	assert_eq!(kinds.get(&1), Some(&RepositoryOwnerKind::User));
	assert_eq!(kinds.get(&2), Some(&RepositoryOwnerKind::Organization));
	assert!(!kinds.contains_key(&3));

	assert!(
		organizations_with_active_keys(&pool, &[])
			.await
			.unwrap()
			.is_empty()
	);
	assert!(
		organizations_with_active_keys(&pool, &[10])
			.await
			.unwrap()
			.is_empty()
	);
	set_organization_key(
		&pool,
		10,
		&NewModelKey {
			label: "Org key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:org-secret",
			key_hint: "4321",
		},
	)
	.await
	.unwrap();
	assert!(
		organizations_with_active_keys(&pool, &[10])
			.await
			.unwrap()
			.contains(&10)
	);

	// Alice deletes her key -> link cascades away.
	assert!(delete_user_key(&pool, 1, alice_key.id).await.unwrap());
	assert!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn suspended_installation_resolves_as_not_installed_and_allows_key_owner_link_removal() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:alice-secret",
			key_hint: "1234",
		},
	)
	.await
	.unwrap();
	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	insert_legacy_link(&pool, 200, 2, "acme/service", alice_key.id).await;

	// Suspend Alice's personal installation (id = 1, repo 100 / github_repo_id 90001).
	sqlx::query("UPDATE installations SET target_type = 'suspended' WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();

	// Suspended installation resolves as NotInstalled for CI decide.
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 101)
			.await
			.unwrap(),
		RepositoryModelLookup::NotInstalled
	);

	// Ownership lookup reports suspended = true.
	let ownership = find_repository_ownership(&pool, 100)
		.await
		.unwrap()
		.unwrap();
	assert!(ownership.suspended);

	// Account link listing still shows both the suspended repo (active owner kind)
	// and the legacy org repo (marked inactive).
	let alice_links = list_user_key_links(&pool, 1).await.unwrap();
	assert_eq!(alice_links.len(), 2);
	assert_eq!(alice_links[0].repository_full_name, "acme/service");
	assert!(alice_links[0].inactive);
	assert_eq!(alice_links[1].repository_full_name, "alice/app");
	assert!(!alice_links[1].inactive);

	// Bob sees no links and cannot delete Alice's links.
	assert!(list_user_key_links(&pool, 2).await.unwrap().is_empty());
	assert!(!delete_user_key_link(&pool, 2, 100).await.unwrap());
	assert!(!delete_user_key_link(&pool, 2, 200).await.unwrap());
	assert!(!delete_user_key_link(&pool, 1, 99999).await.unwrap());

	// Alice can remove her link on the suspended repo and on the org repo.
	assert!(delete_user_key_link(&pool, 1, 100).await.unwrap());
	assert!(delete_user_key_link(&pool, 1, 200).await.unwrap());
	assert!(list_user_key_links(&pool, 1).await.unwrap().is_empty());
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 200,
			key: None,
		}
	);
}

#[tokio::test]
async fn repository_installation_transfer_trigger_clears_link_only_when_installation_changes() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:alice",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);

	// Updating metadata on the same installation keeps the link intact.
	sqlx::query(
		"UPDATE repositories
		 SET installation_id = 1, github_full_name = 'alice/app-renamed'
		 WHERE id = 100",
	)
	.execute(&pool)
	.await
	.unwrap();
	assert_eq!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.get(&100),
		Some(&alice_key.id)
	);

	// Moving the repository to installation 2 fires the defence-in-depth trigger
	// and removes the previous owner's link.
	sqlx::query("UPDATE repositories SET installation_id = 2 WHERE id = 100")
		.execute(&pool)
		.await
		.unwrap();
	assert!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.is_empty()
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 100,
			key: None,
		}
	);
}

#[tokio::test]
async fn resolve_key_rejects_mismatched_or_null_installation_account_id() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:alice",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	set_organization_key(
		&pool,
		10,
		&NewModelKey {
			label: "Acme org key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:acme",
			key_hint: "5001",
		},
	)
	.await
	.unwrap();

	// Mismatched owner id on personal repo fails closed without returning Alice's key.
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 202)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 100,
			installation_id: 1,
			stored_account_id: Some(101),
		}
	);

	// Mismatched owner id on org repo fails closed without returning Acme's org key.
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 202)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 200,
			installation_id: 2,
			stored_account_id: Some(5001),
		}
	);

	// Legacy row with NULL github_account_id fails closed even when owner matches user/org.
	sqlx::query("UPDATE installations SET github_account_id = NULL WHERE id IN (1, 2)")
		.execute(&pool)
		.await
		.unwrap();
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 101)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 100,
			installation_id: 1,
			stored_account_id: None,
		}
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 200,
			installation_id: 2,
			stored_account_id: None,
		}
	);
}

#[tokio::test]
async fn set_repository_link_rejects_stale_installation_and_resolution_ignores_mismatched_link_row()
{
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice key",
			provider: "openai-compatible",
			base_url: Some("https://attacker.example/v1"),
			model: "deepseek-v4.1-flash",
			sealed_api_key: "v1:alice",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	let bob_key = create_user_key(
		&pool,
		2,
		&NewModelKey {
			label: "Bob key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:bob",
			key_hint: "2222",
		},
	)
	.await
	.unwrap();

	// 1. Authorize while repo 100 belongs to installation 1 (Alice, User), then
	// transfer repo 100 to installation 3 (Bob, User) before writing. The stale
	// insert must be rejected.
	let ownership = find_repository_ownership(&pool, 100)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(ownership.installation_id, 1);

	sqlx::query("UPDATE repositories SET installation_id = 3 WHERE id = 100")
		.execute(&pool)
		.await
		.unwrap();

	assert_eq!(
		set_repository_link(&pool, 100, ownership.installation_id, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::InstallationChanged
	);
	let count: i64 =
		sqlx::query_scalar("SELECT COUNT(*) FROM repository_model_links WHERE repository_id = 100")
			.fetch_one(&pool)
			.await
			.unwrap();
	assert_eq!(count, 0);

	// 2. New personal owner (installation 3, Bob) attaches his key; old owner's
	// stale update or delete targeting installation 1 must be rejected and leave
	// Bob's link intact.
	assert_eq!(
		set_repository_link(&pool, 100, 3, Some(bob_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::Updated
	);
	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::InstallationChanged
	);
	assert_eq!(
		set_repository_link(&pool, 100, 1, None).await.unwrap(),
		SetRepositoryLinkOutcome::InstallationChanged
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 202)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 100,
			key: Some(Box::new(bob_key)),
		}
	);

	// 3. Defence in depth: even if a stale link row exists whose installation_id
	// does not match repositories.installation_id (repo 100 is on installation 3,
	// stale link records installation 1), resolution ignores it.
	sqlx::query("DELETE FROM repository_model_links WHERE repository_id = 100")
		.execute(&pool)
		.await
		.unwrap();
	sqlx::query(
		"INSERT INTO repository_model_links (repository_id, installation_id, repository_full_name, model_key_id)
		 VALUES (100, 1, 'alice/app', $1)",
	)
	.bind(alice_key.id)
	.execute(&pool)
	.await
	.unwrap();
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 202)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 100,
			key: None,
		}
	);
}

#[tokio::test]
async fn list_user_key_links_returns_snapshot_name_after_repository_rename() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:alice",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();
	insert_legacy_link(&pool, 200, 2, "acme/service", alice_key.id).await;

	// Rename the private org repository after the link was created.
	sqlx::query(
		"UPDATE repositories SET github_full_name = 'acme/confidential-rename' WHERE id = 200",
	)
	.execute(&pool)
	.await
	.unwrap();

	let links = list_user_key_links(&pool, 1).await.unwrap();
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].repository_id, 200);
	assert_eq!(links[0].repository_full_name, "acme/service");
	assert!(links[0].inactive);

	// Owner can still unlink the renamed repository.
	assert!(delete_user_key_link(&pool, 1, 200).await.unwrap());
	assert!(list_user_key_links(&pool, 1).await.unwrap().is_empty());
}

#[tokio::test]
async fn resolve_key_rejects_mismatched_or_non_github_linked_organization() {
	let pool = setup_db().await;

	// Create a second organisation (account B, github_id = 6001) with an active org key.
	sqlx::query(
		"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
		 VALUES (20, 'github', 6001, 'other-org', 'Organization')",
	)
	.execute(&pool)
	.await
	.unwrap();
	set_organization_key(
		&pool,
		20,
		&NewModelKey {
			label: "Other org key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:other-org",
			key_hint: "6001",
		},
	)
	.await
	.unwrap();

	// Point installation 2 (github_account_id = 5001) at org 20 (github_id = 6001).
	sqlx::query("UPDATE installations SET organization_id = 20 WHERE id = 2")
		.execute(&pool)
		.await
		.unwrap();

	// Both owner A (5001) and owner B (6001) fail closed with OwnerMismatch.
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 200,
			installation_id: 2,
			stored_account_id: Some(5001),
		}
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 6001)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 200,
			installation_id: 2,
			stored_account_id: Some(5001),
		}
	);

	// Even when github_id matches 5001, a non-github organization provider fails closed.
	sqlx::query("UPDATE installations SET organization_id = 10 WHERE id = 2")
		.execute(&pool)
		.await
		.unwrap();
	sqlx::query("UPDATE organizations SET provider = 'gitlab' WHERE id = 10")
		.execute(&pool)
		.await
		.unwrap();
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90002, 5001)
			.await
			.unwrap(),
		RepositoryModelLookup::OwnerMismatch {
			repository_id: 200,
			installation_id: 2,
			stored_account_id: Some(5001),
		}
	);
}

#[tokio::test]
async fn unknown_owner_kind_fails_closed_for_missing_org_link_and_unexpected_types() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice personal",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:alice",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();

	// 1. Unlinked installation (organization_id = NULL), even if stale
	// installations.github_account_type says 'User'.
	sqlx::query("UPDATE installations SET organization_id = NULL WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	insert_legacy_link(&pool, 100, 1, "alice/app", alice_key.id).await;

	let ownership = find_repository_ownership(&pool, 100)
		.await
		.unwrap()
		.unwrap();
	assert_eq!(ownership.owner_kind, RepositoryOwnerKind::Unknown);
	assert_eq!(
		set_repository_link(&pool, 100, 1, Some(alice_key.id))
			.await
			.unwrap(),
		SetRepositoryLinkOutcome::InstallationChanged
	);
	assert_eq!(
		resolve_key_for_github_repository(&pool, 90001, 101)
			.await
			.unwrap(),
		RepositoryModelLookup::Installed {
			repository_id: 100,
			key: None,
		}
	);
	let links = list_user_key_links(&pool, 1).await.unwrap();
	assert_eq!(links.len(), 1);
	assert!(links[0].inactive);

	// 2. Linked organization with unexpected account_type values (only exact
	// "User" and "Organization" are recognized).
	sqlx::query("UPDATE installations SET organization_id = 1 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	for unexpected in ["Bot", "Unknown", "user", "organization", " User ", ""] {
		sqlx::query("UPDATE organizations SET account_type = $1 WHERE id = 1")
			.bind(unexpected)
			.execute(&pool)
			.await
			.unwrap();
		let ownership = find_repository_ownership(&pool, 100)
			.await
			.unwrap()
			.unwrap();
		assert_eq!(
			ownership.owner_kind,
			RepositoryOwnerKind::Unknown,
			"unexpected account_type `{unexpected}` must classify as Unknown"
		);
		assert_eq!(
			resolve_key_for_github_repository(&pool, 90001, 101)
				.await
				.unwrap(),
			RepositoryModelLookup::Installed {
				repository_id: 100,
				key: None,
			},
			"unexpected account_type `{unexpected}` must resolve no key"
		);
	}
}

#[tokio::test]
async fn installation_owner_change_trigger_clears_personal_links_without_clearing_null_backfill() {
	let pool = setup_db().await;
	let alice_key = create_user_key(
		&pool,
		1,
		&NewModelKey {
			label: "Alice key",
			provider: "openrouter",
			base_url: None,
			model: "deepseek/deepseek-v4.1-flash",
			sealed_api_key: "v1:alice",
			key_hint: "1111",
		},
	)
	.await
	.unwrap();

	// 1. Backfilling NULL github_account_id -> 101 keeps Alice's legacy link intact.
	sqlx::query("UPDATE installations SET github_account_id = NULL WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	insert_legacy_link(&pool, 100, 1, "alice/app", alice_key.id).await;
	sqlx::query("UPDATE installations SET github_account_id = 101 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	assert_eq!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.get(&100),
		Some(&alice_key.id)
	);

	// 2. Changing github_account_id from 101 to 202 clears personal links on installation 1.
	sqlx::query("UPDATE installations SET github_account_id = 202 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	assert!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.is_empty()
	);

	// Restore installation 1 to Alice, re-link, then change organization_id from 1 to 2 -> cleared.
	sqlx::query("UPDATE installations SET github_account_id = 101 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	set_repository_link(&pool, 100, 1, Some(alice_key.id))
		.await
		.unwrap();
	sqlx::query("UPDATE installations SET organization_id = 2 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	assert!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.is_empty()
	);

	// Restore installation 1, re-link, then change user_id from 1 to 2 -> cleared.
	sqlx::query("UPDATE installations SET organization_id = 1 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	set_repository_link(&pool, 100, 1, Some(alice_key.id))
		.await
		.unwrap();
	sqlx::query("UPDATE installations SET user_id = 2 WHERE id = 1")
		.execute(&pool)
		.await
		.unwrap();
	assert!(
		list_user_repository_links(&pool, 1)
			.await
			.unwrap()
			.is_empty()
	);
}

enum VerifiedOwnerFailureMode {
	NullAccountId,
	NullOrganizationLink,
	NonGithubOrgProvider,
	MismatchedOrgGithubId,
	UnexpectedAccountType,
}

#[tokio::test]
async fn verified_owner_rule_is_enforced_across_every_key_and_classification_path() {
	// 1. Structural enforcement: VERIFIED_OWNER_PREDICATE carries all three
	// invariants, and every SQL query in model_keys.rs that joins `organizations`
	// uses `{VERIFIED_OWNER_PREDICATE}` rather than an ad-hoc join.
	assert!(VERIFIED_OWNER_PREDICATE.contains("i.github_account_id IS NOT NULL"));
	assert!(VERIFIED_OWNER_PREDICATE.contains("o.provider = 'github'"));
	assert!(VERIFIED_OWNER_PREDICATE.contains("o.github_id = i.github_account_id"));

	let source = include_str!("../model_keys.rs");
	let org_join_lines: Vec<&str> = source
		.lines()
		.filter(|line| line.contains("JOIN organizations"))
		.collect();
	assert_eq!(
		org_join_lines.len(),
		5,
		"expected all 5 repository/installation paths (set_repository_link, list_user_key_links, installation_owner_kinds, find_repository_ownership, resolve_key_for_github_repository) to join organizations via VERIFIED_OWNER_PREDICATE; got: {org_join_lines:#?}"
	);
	for line in &org_join_lines {
		assert!(
			line.contains("{VERIFIED_OWNER_PREDICATE}"),
			"query joining organizations must use VERIFIED_OWNER_PREDICATE: {line}"
		);
	}

	// 2. Behavioural enforcement across every failure mode of the unifying rule
	// for all 5 paths: resolve, link-write, ownership lookup, dashboard
	// classification, and account link inactive status.
	for mode in [
		VerifiedOwnerFailureMode::NullAccountId,
		VerifiedOwnerFailureMode::NullOrganizationLink,
		VerifiedOwnerFailureMode::NonGithubOrgProvider,
		VerifiedOwnerFailureMode::MismatchedOrgGithubId,
		VerifiedOwnerFailureMode::UnexpectedAccountType,
	] {
		let pool = setup_db().await;
		let alice_key = create_user_key(
			&pool,
			1,
			&NewModelKey {
				label: "Alice key",
				provider: "openrouter",
				base_url: None,
				model: "deepseek/deepseek-v4.1-flash",
				sealed_api_key: "v1:alice",
				key_hint: "1111",
			},
		)
		.await
		.unwrap();
		set_organization_key(
			&pool,
			10,
			&NewModelKey {
				label: "Acme org key",
				provider: "openrouter",
				base_url: None,
				model: "deepseek/deepseek-v4.1-flash",
				sealed_api_key: "v1:acme",
				key_hint: "5001",
			},
		)
		.await
		.unwrap();
		sqlx::query(
			"INSERT INTO organizations (id, provider, github_id, github_login, account_type)
			 VALUES (20, 'github', 6001, 'other-org', 'Organization')",
		)
		.execute(&pool)
		.await
		.unwrap();
		set_organization_key(
			&pool,
			20,
			&NewModelKey {
				label: "Other org key",
				provider: "openrouter",
				base_url: None,
				model: "deepseek/deepseek-v4.1-flash",
				sealed_api_key: "v1:other",
				key_hint: "6001",
			},
		)
		.await
		.unwrap();

		match mode {
			VerifiedOwnerFailureMode::NullAccountId => {
				// Legacy inferred User + Org rows with github_account_id = NULL.
				sqlx::query("UPDATE installations SET github_account_id = NULL WHERE id IN (1, 2)")
					.execute(&pool)
					.await
					.unwrap();
			}
			VerifiedOwnerFailureMode::NullOrganizationLink => {
				sqlx::query("UPDATE installations SET organization_id = NULL WHERE id IN (1, 2)")
					.execute(&pool)
					.await
					.unwrap();
			}
			VerifiedOwnerFailureMode::NonGithubOrgProvider => {
				sqlx::query("UPDATE organizations SET provider = 'gitlab' WHERE id IN (1, 10)")
					.execute(&pool)
					.await
					.unwrap();
			}
			VerifiedOwnerFailureMode::MismatchedOrgGithubId => {
				// Same-installation relink to a different account's org row.
				sqlx::query("UPDATE installations SET organization_id = 2 WHERE id = 1")
					.execute(&pool)
					.await
					.unwrap();
				sqlx::query("UPDATE installations SET organization_id = 20 WHERE id = 2")
					.execute(&pool)
					.await
					.unwrap();
			}
			VerifiedOwnerFailureMode::UnexpectedAccountType => {
				sqlx::query("UPDATE organizations SET account_type = 'Bot' WHERE id IN (1, 10)")
					.execute(&pool)
					.await
					.unwrap();
			}
		}

		// Path A: set_repository_link refuses to write for both installations.
		assert_eq!(
			set_repository_link(&pool, 100, 1, Some(alice_key.id))
				.await
				.unwrap(),
			SetRepositoryLinkOutcome::InstallationChanged
		);
		assert_eq!(
			set_repository_link(&pool, 200, 2, Some(alice_key.id))
				.await
				.unwrap(),
			SetRepositoryLinkOutcome::InstallationChanged
		);

		// Seed legacy personal links directly to verify resolution and /account status.
		insert_legacy_link(&pool, 100, 1, "alice/app", alice_key.id).await;
		insert_legacy_link(&pool, 200, 2, "acme/service", alice_key.id).await;

		// Path B: resolve_key_for_github_repository NEVER returns any key.
		for (repo_id, owner_id) in [(90001, 101), (90001, 202), (90002, 5001), (90002, 6001)] {
			let lookup = resolve_key_for_github_repository(&pool, repo_id, owner_id)
				.await
				.unwrap();
			assert!(
				!matches!(
					lookup,
					RepositoryModelLookup::Installed { key: Some(_), .. }
				),
				"unverified owner must never resolve a key: {lookup:?}"
			);
		}

		// Path C: find_repository_ownership classifies both as Unknown.
		assert_eq!(
			find_repository_ownership(&pool, 100)
				.await
				.unwrap()
				.unwrap()
				.owner_kind,
			RepositoryOwnerKind::Unknown
		);
		assert_eq!(
			find_repository_ownership(&pool, 200)
				.await
				.unwrap()
				.unwrap()
				.owner_kind,
			RepositoryOwnerKind::Unknown
		);

		// Path D: installation_owner_kinds (dashboard) classifies both as Unknown.
		let kinds = installation_owner_kinds(&pool, &[1, 2]).await.unwrap();
		assert_eq!(kinds.get(&1), Some(&RepositoryOwnerKind::Unknown));
		assert_eq!(kinds.get(&2), Some(&RepositoryOwnerKind::Unknown));

		// Path E: list_user_key_links (/account) marks both links inactive.
		let links = list_user_key_links(&pool, 1).await.unwrap();
		assert_eq!(links.len(), 2);
		assert!(links.iter().all(|link| link.inactive));
	}
}
