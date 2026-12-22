//! Unit tests for Leptos components and app structure, and the deployment that
//! the tests of several modules share.

use std::sync::Arc;
use std::sync::OnceLock;

use httpmock::MockServer;
use monochange_app_api::AppSecrets;
use monochange_app_api::AppState;
use monochange_app_api::github_app::GitHubAppAuth;
use monochange_app_api::sessions::BrowserPrincipal;
use monochange_app_api::sessions::Principal;
use monochange_app_db::sql;
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs1::LineEnding;
use rsa::rand_core::OsRng;
use rstest::rstest;

use crate::color_mode::*;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn routes() -> Vec<leptos_axum::AxumRouteListing> {
	// Route discovery temporarily suppresses resource loads process-wide.
	// Share the production listing so this binary discovers exactly once: a
	// second discovery here could suppress a page render running in a
	// parallel test, and that render's resources would never resolve.
	crate::router::routes()
}

/// Server-renders `app` inside a minimal document, as a page would be.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn render<V: leptos::prelude::IntoView + 'static>(
	app: impl Fn() -> V + Clone + Send + Sync + 'static,
) -> String {
	use leptos::prelude::*;

	routes();
	let render = leptos_axum::render_app_to_stream_in_order(move || {
		leptos_meta::provide_meta_context();
		view! {
			<!DOCTYPE html>
			<html>
				<head><leptos_meta::MetaTags /></head>
				<body>{app()}</body>
			</html>
		}
	});
	let response = render(axum::http::Request::new(axum::body::Body::empty())).await;
	let body = tokio::time::timeout(
		std::time::Duration::from_secs(10),
		axum::body::to_bytes(response.into_body(), 262_144),
	)
	.await
	.unwrap()
	.unwrap();
	String::from_utf8(body.to_vec()).unwrap()
}

/// The origin that [`workspace_state`] is served from.
pub(crate) const SITE: &str = "https://monochange.example";

/// A deployment with the user `alice`, whose id is 1, and `bob`, whose id is
/// 2. `github` stands in for GitHub, and gives the deployment a GitHub App.
pub(crate) async fn workspace_state(github: Option<&MockServer>) -> Arc<AppState> {
	static APP_KEY: OnceLock<String> = OnceLock::new();
	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	sql::query(
		"INSERT INTO users (id, github_id, github_login, github_access_token)
		 VALUES (1, 101, 'alice', 'test-only-token'), (2, 102, 'bob', 'test-only-token')",
	)
	.execute(&db)
	.await
	.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "workspace-test-signing-key",
		"token_encryption_key": "workspace-test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	state.github_callback_url = format!("{SITE}/auth/callback");

	if let Some(github) = github {
		let key = APP_KEY.get_or_init(|| {
			RsaPrivateKey::new(&mut OsRng, 2048)
				.unwrap()
				.to_pkcs1_pem(LineEnding::LF)
				.unwrap()
				.to_string()
		});
		state.github_app = Some(GitHubAppAuth::new(
			"123",
			key,
			"test-only-webhook-secret",
			&github.base_url(),
		));
		state.github_api_origin = github.base_url();
	}

	Arc::new(state)
}

/// Gives alice an installation on the account `login`, with its repositories
/// `one` and `two`, and returns their ids.
pub(crate) async fn connect(
	state: &AppState,
	installation_id: i64,
	login: &str,
	account_type: &str,
) -> [i32; 2] {
	let installation: i32 = sql::query(
		"INSERT INTO installations (user_id, github_installation_id, github_account_login, github_account_type, target_type)
		 VALUES (1, ?1, ?2, ?3, 'selected') RETURNING id",
	)
	.bind(installation_id)
	.bind(login)
	.bind(account_type)
	.one(&state.db)
	.await
	.unwrap();
	let connection = state.db.begin().await.unwrap();
	monochange_app_db::projects::link_installation_organization(
		&connection,
		installation,
		&monochange_app_db::projects::AccountIdentity {
			provider: monochange_app_db::projects::GITHUB.to_owned(),
			external_id: installation_id,
			login: login.to_owned(),
			account_type: account_type.to_owned(),
			avatar_url: None,
		},
	)
	.await
	.unwrap();
	connection.commit().await.unwrap();
	let mut ids = [0; 2];

	for (index, name) in (0_i64..).zip(["one", "two"]) {
		ids[usize::try_from(index).unwrap()] = sql::query(
			"INSERT INTO repositories (installation_id, github_repo_id, github_full_name, github_private, created_at, updated_at)
			 VALUES (?1, ?2, ?3, 0, '2026-10-20T00:00:00Z', '2026-10-20T00:00:00Z') RETURNING id",
		)
		.bind(installation)
		.bind(installation_id * 10 + index)
		.bind(format!("{login}/{name}"))
		.one(&state.db)
		.await
		.unwrap();
	}

	ids
}

/// Makes every read or write of `table` fail.
pub(crate) async fn break_table(state: &AppState, table: &str) {
	state
		.db
		.run_script(&format!(
			"ALTER TABLE {table} RENAME TO {table}_unavailable"
		))
		.await
		.unwrap();
}

/// The browser session of a user that [`workspace_state`] holds.
pub(crate) fn browser(user_id: i32) -> Principal {
	Principal::Browser(BrowserPrincipal {
		user_id,
		github_id: 100 + i64::from(user_id),
		github_login: if user_id == 1 { "alice" } else { "bob" }.to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		epoch: 0,
	})
}

// ── ColorMode tests ──
#[rstest]
fn test_color_mode_as_str() {
	assert_eq!(ColorMode::Light.as_str(), "light");
	assert_eq!(ColorMode::Dark.as_str(), "dark");
}

#[rstest]
fn test_color_mode_equality() {
	assert_eq!(ColorMode::Light, ColorMode::Light);
	assert_eq!(ColorMode::Dark, ColorMode::Dark);
	assert_ne!(ColorMode::Light, ColorMode::Dark);
}

#[rstest]
fn test_color_mode_copy() {
	let mode = ColorMode::Light;
	let copied = mode;
	assert_eq!(mode, copied);
}

#[rstest]
fn test_color_mode_clone() {
	let mode = ColorMode::Dark;
	let cloned = mode;
	assert_eq!(mode, cloned);
}

#[rstest]
fn test_color_mode_debug() {
	assert_eq!(format!("{:?}", ColorMode::Light), "Light");
	assert_eq!(format!("{:?}", ColorMode::Dark), "Dark");
}

// ── Color mode state tests (require WASM or browser env) ──
#[cfg(target_arch = "wasm32")]
mod color_mode_state_tests {
	use super::*;

	#[rstest]
	fn test_provide_color_mode_initial_state() {
		let owner = Owner::new();
		owner.set();
		let state = provide_color_mode();
		assert_eq!(state.mode.get(), ColorMode::Light);
	}

	#[rstest]
	fn test_color_mode_toggle() {
		let owner = Owner::new();
		owner.set();
		let state = provide_color_mode();
		assert_eq!(state.mode.get(), ColorMode::Light);
		state.toggle.run(());
		assert_eq!(state.mode.get(), ColorMode::Dark);
		state.toggle.run(());
		assert_eq!(state.mode.get(), ColorMode::Light);
	}

	#[rstest]
	fn test_color_mode_set_mode() {
		let owner = Owner::new();
		owner.set();
		let state = provide_color_mode();
		state.set_mode.run(ColorMode::Dark);
		assert_eq!(state.mode.get(), ColorMode::Dark);
		state.set_mode.run(ColorMode::Light);
		assert_eq!(state.mode.get(), ColorMode::Light);
	}

	#[rstest]
	fn test_use_color_mode_without_provide_panics() {
		let owner = Owner::new();
		owner.set();
		let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			use_color_mode();
		}));
		assert!(result.is_err());
	}
}
