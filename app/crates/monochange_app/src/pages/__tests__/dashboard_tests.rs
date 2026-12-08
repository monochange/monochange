//! Repository setup remains safe when a previously loaded session expires.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use super::*;
use crate::server_fns::repos::RepoInfo;

#[tokio::test]
async fn expired_session_offers_sign_in_instead_of_repository_installation() {
	crate::tests::routes();
	let render = leptos_axum::render_app_to_stream_in_order(|| {
		let connection = Resource::new_blocking(
			|| (),
			|()| async { Ok(RepositoryConnectionStatus::SignedOut) },
		);
		view! { <RepositoryConnectionPanel connection=connection /> }
	});
	let response = render(axum::http::Request::new(axum::body::Body::empty())).await;
	let body = tokio::time::timeout(
		std::time::Duration::from_secs(10),
		axum::body::to_bytes(response.into_body(), 16_384),
	)
	.await
	.unwrap()
	.unwrap();
	let html = String::from_utf8(body.to_vec()).unwrap();

	assert!(html.contains("href=\"/login\""), "{html}");
	assert!(html.contains("Sign in to connect repositories"));
	assert!(!html.contains(">Connect repositories on GitHub</a>"));
	assert!(!html.contains("https://github.com/apps/"));
}

fn repository(full_name: &str) -> RepoInfo {
	RepoInfo {
		id: 1,
		github_full_name: full_name.to_owned(),
		github_private: false,
		plan_tier: "free".to_owned(),
		installation_login: full_name.split('/').next().unwrap().to_owned(),
		installation_suspended: false,
	}
}

fn organization(login: &str, personal: bool, names: &[&str]) -> OrganizationSummary {
	OrganizationSummary {
		login: login.to_owned(),
		personal,
		avatar_url: None,
		supports_projects: true,
		repositories: names
			.iter()
			.map(|name| repository(&format!("{login}/{name}")))
			.collect(),
		projects: Vec::new(),
	}
}

async fn dashboard(uri: &'static str, organizations: Vec<OrganizationSummary>) -> String {
	dashboard_with_notices(uri, organizations, Vec::new(), Vec::new()).await
}

async fn dashboard_with_updates(
	uri: &'static str,
	organizations: Vec<OrganizationSummary>,
	updates: Vec<PermissionUpdate>,
) -> String {
	dashboard_with_notices(uri, organizations, updates, Vec::new()).await
}

async fn dashboard_with_notices(
	uri: &'static str,
	organizations: Vec<OrganizationSummary>,
	updates: Vec<PermissionUpdate>,
	suggestions: Vec<ReleaseCutSuggestion>,
) -> String {
	dashboard_with_all(
		uri,
		organizations,
		updates,
		suggestions,
		DashboardModelConfig::default(),
	)
	.await
}

async fn dashboard_with_all(
	uri: &'static str,
	organizations: Vec<OrganizationSummary>,
	updates: Vec<PermissionUpdate>,
	suggestions: Vec<ReleaseCutSuggestion>,
	model_cfg: DashboardModelConfig,
) -> String {
	crate::tests::render_at(uri, move || {
		let connection = Resource::new_blocking(
			|| (),
			|()| async { Ok(RepositoryConnectionStatus::Unavailable) },
		);
		let updates = updates.clone();
		let permissions = Resource::new_blocking(
			|| (),
			move |()| {
				let updates = updates.clone();
				async move { Ok(updates) }
			},
		);
		let suggestions = suggestions.clone();
		let cut_suggestions = Resource::new_blocking(
			|| (),
			move |()| {
				let suggestions = suggestions.clone();
				async move { Ok(suggestions) }
			},
		);
		let model_cfg = model_cfg.clone();
		let model_config = Resource::new_blocking(
			|| (),
			move |()| {
				let model_cfg = model_cfg.clone();
				async move { Ok(model_cfg) }
			},
		);
		let user = SessionUser {
			github_id: 101,
			github_login: "alice".to_owned(),
			github_avatar_url: None,
			plan_tier: "free".to_owned(),
		};
		view! { <DashboardContent user=user organizations=organizations.clone() connection=connection permissions=permissions cut_suggestions=cut_suggestions model_config=model_config /> }
	})
	.await
}

fn workspace() -> Vec<OrganizationSummary> {
	vec![
		organization("alice", true, &["api", "web"]),
		organization("acme", false, &["web-app"]),
	]
}

#[tokio::test]
async fn organisations_start_folded_with_their_counts() {
	let html = dashboard("/dashboard", workspace()).await;

	assert!(html.contains("3 repositories connected"), "{html}");
	assert!(
		html.contains(
			"<span>Personal account</span><span>2 repositories</span><span>0 projects</span>"
		),
		"{html}"
	);
	assert!(
		html.contains("<span>Organization</span><span>1 repository</span><span>0 projects</span>"),
		"{html}"
	);
	assert_eq!(
		html.matches("<details class=\"organization-details\">")
			.count(),
		2,
		"{html}"
	);
	assert!(
		!html.contains("<li hidden class=\"organization-card\""),
		"{html}"
	);
	assert!(html.contains("<select"), "{html}");
	assert!(
		html.contains("<div hidden class=\"repository-empty\""),
		"{html}"
	);
	assert!(html.contains("Manage <!>acme<!>'s projects"), "{html}");
	assert!(!html.contains("Free</span>"), "{html}");
}

#[tokio::test]
async fn installations_waiting_for_new_permissions_link_to_github() {
	let html = dashboard_with_updates(
		"/dashboard",
		workspace(),
		vec![PermissionUpdate {
			account: "acme".to_owned(),
			review_url: "https://github.com/organizations/acme/settings/installations/22"
				.to_owned(),
			missing: "Actions: write (now none), Pull requests: write (now read)".to_owned(),
		}],
	)
	.await;

	assert!(
		html.contains("Approve monochange&#x27;s new GitHub permissions")
			|| html.contains("Approve monochange's new GitHub permissions"),
		"{html}"
	);
	assert!(
		html.contains("Actions: write (now none), Pull requests: write (now read)"),
		"{html}"
	);
	assert!(
		html.contains("href=\"https://github.com/organizations/acme/settings/installations/22\""),
		"{html}"
	);
	assert!(
		html.contains("target=\"_blank\" rel=\"external noopener noreferrer\""),
		"{html}"
	);
}

#[tokio::test]
async fn no_permission_notice_when_every_installation_is_current() {
	let html = dashboard("/dashboard", workspace()).await;

	assert!(!html.contains("permission-update"), "{html}");
	assert!(!html.contains("release-cut-suggestion"), "{html}");
}

#[tokio::test]
async fn high_velocity_repositories_render_frozen_cut_suggestion_with_setup_and_agent_prompt() {
	let html = dashboard_with_notices(
		"/dashboard",
		workspace(),
		Vec::new(),
		vec![ReleaseCutSuggestion {
			repository: "acme/web-app".to_owned(),
			peak_prs_in_hour: 9,
			merged_prs_24h: 24,
			burst_summary: "9 PRs merged in 1 hour (~1 every 6.7 min · 24 in the last 24h)"
				.to_owned(),
			guide_url: "/book/guide/16-frozen-release-cuts".to_owned(),
			agent_prompt: "Switch `acme/web-app` to strategy = \"cut\".".to_owned(),
		}],
	)
	.await;

	assert!(
		html.contains("Switch high-velocity repositories to frozen release cuts"),
		"{html}"
	);
	assert!(html.contains("acme/web-app"), "{html}");
	assert!(
		html.contains("9 PRs merged in 1 hour (~1 every 6.7 min · 24 in the last 24h)"),
		"{html}"
	);
	assert!(html.contains("Open setup PR"), "{html}");
	assert!(html.contains("Copy prompt for agent"), "{html}");
	assert!(
		html.contains("href=\"/book/guide/16-frozen-release-cuts\""),
		"{html}"
	);
	assert!(
		html.contains("Switch `acme/web-app` to strategy = &quot;cut&quot;.")
			|| html.contains("Switch `acme/web-app` to strategy = \"cut\"."),
		"{html}"
	);
}

#[tokio::test]
async fn a_single_organisation_starts_open() {
	let html = dashboard("/dashboard", vec![organization("alice", true, &["api"])]).await;

	assert!(html.contains("<details open"), "{html}");
	assert!(!html.contains("<select"), "{html}");
	assert!(html.contains("1 repository connected"), "{html}");
}

#[tokio::test]
async fn searches_open_matching_organisations_and_hide_the_rest() {
	let html = dashboard("/dashboard?q=web", workspace()).await;

	assert!(html.contains("2 of 3 repositories match"), "{html}");
	assert!(
		html.contains("<span>Personal account</span><span>1 of 2 repositories match</span>"),
		"{html}"
	);
	assert_eq!(html.matches("<details open").count(), 2, "{html}");
	assert!(!html.contains(">api</h3>"), "{html}");
}

#[tokio::test]
async fn the_account_filter_hides_other_organisations() {
	let html = dashboard("/dashboard?org=acme", workspace()).await;

	assert!(html.contains("1 of 3 repositories match"), "{html}");
	assert!(
		html.contains("<span>Personal account</span><span>0 of 2 repositories match</span>"),
		"{html}"
	);
	assert_eq!(
		html.matches("<li hidden class=\"organization-card\"")
			.count(),
		1,
		"{html}"
	);
}

#[tokio::test]
async fn searches_without_matches_offer_to_clear_filters() {
	let html = dashboard("/dashboard?q=missing", workspace()).await;

	assert!(html.contains("0 of 3 repositories match"), "{html}");
	assert!(html.contains("Clear filters"), "{html}");
	assert!(
		!html.contains("<div hidden class=\"repository-empty\""),
		"{html}"
	);
}

#[tokio::test]
async fn an_empty_workspace_points_to_setup() {
	let html = dashboard("/dashboard", Vec::new()).await;

	assert!(html.contains("No repositories connected yet"), "{html}");
	assert!(!html.contains("role=\"search\""), "{html}");
}

#[tokio::test]
async fn dashboard_renders_model_key_select_and_organization_key_states() {
	let mut orgs = workspace();
	orgs[0].repositories[0].id = 10;
	orgs[0].repositories[1].id = 11;
	orgs[1].repositories[0].id = 20;
	let html = dashboard_with_all(
		"/dashboard",
		orgs,
		Vec::new(),
		Vec::new(),
		DashboardModelConfig {
			keys: vec![crate::server_fns::model_keys::ModelKeySummary {
				id: 5,
				label: "Personal Key".to_owned(),
				provider: crate::server_fns::model_keys::ModelProvider::OpenRouter,
				base_url: None,
				model: "deepseek/deepseek-v4.1-flash".to_owned(),
				key_hint: "1234".to_owned(),
				created_at: "2026-01-01T00:00:00.000Z".to_owned(),
				updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
				last_used_at: None,
			}],
			repositories: vec![
				crate::server_fns::model_keys::RepositoryModelLinkStatus {
					repository_id: 10,
					scope: crate::server_fns::model_keys::RepositoryModelKeyScope::Organization,
					linked_model_key_id: None,
					using_organization_key: true,
				},
				crate::server_fns::model_keys::RepositoryModelLinkStatus {
					repository_id: 11,
					scope: crate::server_fns::model_keys::RepositoryModelKeyScope::Organization,
					linked_model_key_id: None,
					using_organization_key: false,
				},
				crate::server_fns::model_keys::RepositoryModelLinkStatus {
					repository_id: 20,
					scope: crate::server_fns::model_keys::RepositoryModelKeyScope::User,
					linked_model_key_id: Some(5),
					using_organization_key: false,
				},
			],
		},
	)
	.await;

	assert!(
		html.contains("Personal Key (OpenRouter, ends 1234)"),
		"{html}"
	);
	assert!(html.contains("Using organization key"), "{html}");
	assert!(html.contains("No organization key"), "{html}");
}

#[tokio::test]
async fn repository_list_still_renders_when_model_config_fails_or_streams_in() {
	// Failure case: model_config resolves to Err; repositories still render.
	let orgs = workspace();
	let err_html = crate::tests::render_at("/dashboard", move || {
		let connection = Resource::new_blocking(
			|| (),
			|()| async { Ok(RepositoryConnectionStatus::Unavailable) },
		);
		let permissions = Resource::new(|| (), |()| async { Ok(Vec::new()) });
		let cut_suggestions = Resource::new(|| (), |()| async { Ok(Vec::new()) });
		let model_config = Resource::new(
			|| (),
			|()| async { Err(server_fn::ServerFnError::new("model config unavailable")) },
		);
		let user = SessionUser {
			github_id: 101,
			github_login: "alice".to_owned(),
			github_avatar_url: None,
			plan_tier: "free".to_owned(),
		};
		view! { <DashboardContent user=user organizations=orgs.clone() connection=connection permissions=permissions cut_suggestions=cut_suggestions model_config=model_config /> }
	})
	.await;
	assert!(err_html.contains("3 repositories connected"), "{err_html}");
	assert!(err_html.contains("web-app"), "{err_html}");
	assert!(!err_html.contains("Add AI model key"), "{err_html}");

	// Slow/non-blocking case: outer Suspense flushes the repository list even if
	// model_config has not resolved yet (e.g. pending future under out-of-order streaming).
	let mut orgs = workspace();
	orgs[1].repositories[0].id = 30;
	let slow_html = crate::tests::render_at("/dashboard", move || {
		let connection = Resource::new_blocking(
			|| (),
			|()| async { Ok(RepositoryConnectionStatus::Unavailable) },
		);
		let permissions = Resource::new(|| (), |()| async { Ok(Vec::new()) });
		let cut_suggestions = Resource::new(|| (), |()| async { Ok(Vec::new()) });
		let model_config = Resource::new(
			|| (),
			|()| {
				async {
					tokio::time::sleep(std::time::Duration::from_millis(25)).await;
					Ok(DashboardModelConfig {
						keys: Vec::new(),
						repositories: vec![
							crate::server_fns::model_keys::RepositoryModelLinkStatus {
								repository_id: 30,
								scope: crate::server_fns::model_keys::RepositoryModelKeyScope::User,
								linked_model_key_id: None,
								using_organization_key: false,
							},
						],
					})
				}
			},
		);
		let user = SessionUser {
			github_id: 101,
			github_login: "alice".to_owned(),
			github_avatar_url: None,
			plan_tier: "free".to_owned(),
		};
		view! { <DashboardContent user=user organizations=orgs.clone() connection=connection permissions=permissions cut_suggestions=cut_suggestions model_config=model_config /> }
	})
	.await;
	assert!(
		slow_html.contains("3 repositories connected"),
		"{slow_html}"
	);
	assert!(slow_html.contains("web-app"), "{slow_html}");
	assert!(slow_html.contains("Add AI model key"), "{slow_html}");
}
