//! The reads as released native apps and extensions call them.

// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::body::Body;
use axum::body::to_bytes;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use monochange_app_api::AppState;
use monochange_app_api::sessions::ClientPrincipal;
use monochange_app_api::sessions::Principal;
use monochange_shared::ClientKind;
use monochange_shared::OrganizationSummary;
use monochange_shared::ProjectDetails;
use monochange_shared::SessionUser;
use tower::ServiceExt;

use crate::server_fns::operations;
use crate::server_fns::organizations;
use crate::server_fns::organizations::ProjectForm;
use crate::tests::break_table;
use crate::tests::browser;
use crate::tests::connect;
use crate::tests::workspace_state;

const FORM: &str = "application/x-www-form-urlencoded";

async fn call(
	state: &Arc<AppState>,
	name: &str,
	(content_type, arguments): (&str, &str),
	who: Principal,
) -> (StatusCode, String) {
	let mut request = Request::post(format!("/api/{name}"))
		.header(CONTENT_TYPE, content_type)
		.body(Body::from(arguments.to_owned()))
		.unwrap();
	request.extensions_mut().insert(who);
	let response = operations::router(state).oneshot(request).await.unwrap();
	let status = response.status();
	let body = to_bytes(response.into_body(), 4_000_000).await.unwrap();
	(status, String::from_utf8(body.to_vec()).unwrap())
}

/// Alice on her phone.
fn device() -> Principal {
	Principal::Client(ClientPrincipal {
		session_id: "mcs_reads".to_owned(),
		user_id: 1,
		github_id: 101,
		github_login: "alice".to_owned(),
		github_avatar_url: None,
		plan_tier: "free".to_owned(),
		client: ClientKind::Native,
		epoch: 0,
	})
}

/// A deployment where alice's account has the project `web`.
async fn state_with_project() -> Arc<AppState> {
	let state = workspace_state(None).await;
	connect(&state, 11, "alice", "User").await;
	organizations::create_project(
		&state,
		1,
		"alice",
		&ProjectForm {
			name: "Web".to_owned(),
			description: "The website".to_owned(),
			repositories: vec!["alice/one".to_owned()],
		},
	)
	.await
	.unwrap();
	state
}

#[tokio::test]
async fn a_device_and_a_browser_read_their_accounts_session() {
	let state = workspace_state(None).await;

	for who in [device(), browser(1)] {
		let (status, body) = call(&state, "get_session", (FORM, ""), who).await;
		assert_eq!(status, StatusCode::OK, "{body}");
		let user: SessionUser = serde_json::from_str(&body).unwrap();
		assert_eq!((user.github_id, &*user.github_login), (101, "alice"));
	}
}

#[tokio::test]
async fn arguments_arrive_as_a_form_or_as_json() {
	let state = state_with_project().await;

	for arguments in [
		(FORM, "organization=alice&project=web"),
		(
			"application/x-www-form-urlencoded; charset=utf-8",
			"organization=ali%63e&project=web",
		),
		(
			"application/json",
			r#"{"organization":"alice","project":"web"}"#,
		),
	] {
		let (status, body) = call(&state, "project_overview", arguments, device()).await;
		assert_eq!(status, StatusCode::OK, "{body}");
		let project: ProjectDetails = serde_json::from_str(&body).unwrap();
		assert_eq!(project.project.name, "Web");
	}

	let (_, body) = call(
		&state,
		"organization_overview",
		(FORM, "organization=alice"),
		device(),
	)
	.await;
	let organization: OrganizationSummary = serde_json::from_str(&body).unwrap();
	assert_eq!(organization.login, "alice");

	let (_, body) = call(&state, "list_organizations", (FORM, ""), device()).await;
	let organizations: Vec<OrganizationSummary> = serde_json::from_str(&body).unwrap();
	assert_eq!(organizations, [organization]);
}

#[tokio::test]
async fn there_is_nothing_to_read_without_credentials() {
	let state = state_with_project().await;

	for (name, arguments, expected) in [
		("get_session", "", "null"),
		("list_organizations", "", "[]"),
		("organization_overview", "organization=alice", "null"),
		("project_overview", "organization=alice&project=web", "null"),
	] {
		assert_eq!(
			call(&state, name, (FORM, arguments), Principal::Anonymous).await,
			(StatusCode::OK, expected.to_owned()),
			"{name}"
		);
	}

	// Bob has an account, but doesn't maintain alice's project.
	let (status, body) = call(
		&state,
		"project_overview",
		(FORM, "organization=alice&project=web"),
		browser(2),
	)
	.await;
	assert_eq!((status, &*body), (StatusCode::OK, "null"));
}

#[tokio::test]
async fn anyone_reads_the_release_notes() {
	let state = workspace_state(None).await;
	let (status, body) = call(
		&state,
		"get_website_releases",
		(FORM, ""),
		Principal::Anonymous,
	)
	.await;

	assert_eq!(status, StatusCode::OK, "{body}");
	serde_json::from_str::<Vec<monochange_shared::WebsiteRelease>>(&body).unwrap();
}

#[tokio::test]
async fn a_failure_is_text_that_released_clients_show() {
	let state = state_with_project().await;
	let invalid = "ServerError|Invalid session";

	for (name, arguments) in [
		("get_session", ""),
		("list_organizations", ""),
		("organization_overview", "organization=alice"),
		("project_overview", "organization=alice&project=web"),
	] {
		assert_eq!(
			call(&state, name, (FORM, arguments), Principal::Invalid).await,
			(StatusCode::INTERNAL_SERVER_ERROR, invalid.to_owned()),
			"{name}"
		);
	}

	// Its account signed out everywhere: signed out for `get_session`.
	assert_eq!(
		call(&state, "get_session", (FORM, ""), Principal::Stale).await,
		(StatusCode::OK, "null".to_owned())
	);
	assert_eq!(
		call(&state, "list_organizations", (FORM, ""), Principal::Stale)
			.await
			.1,
		invalid
	);

	let (status, body) = call(&state, "project_overview", (FORM, "project=web"), device()).await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	assert!(body.starts_with("ServerError|"), "{body}");

	break_table(&state, "organizations").await;
	let (status, body) = call(&state, "list_organizations", (FORM, ""), device()).await;
	assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
	assert!(body.starts_with("ServerError|"), "{body}");
	assert!(!body.contains("no such table"), "{body}");
}

#[tokio::test]
async fn a_form_far_beyond_two_names_is_refused() {
	let state = workspace_state(None).await;
	let arguments = format!("organization={}", "a".repeat(super::MAX_FORM_BYTES));

	assert_eq!(
		call(
			&state,
			"organization_overview",
			(FORM, &arguments),
			device()
		)
		.await,
		(
			StatusCode::PAYLOAD_TOO_LARGE,
			"ServerError|The request is too large.".to_owned()
		)
	);
}

#[tokio::test]
async fn the_docs_search_takes_a_form_too() {
	let state = workspace_state(None).await;
	let (status, body) = call(
		&state,
		"search_book",
		(FORM, "query=release+notes"),
		Principal::Anonymous,
	)
	.await;

	assert_eq!(status, StatusCode::OK, "{body}");
	let hits: Vec<monochange_shared::BookSearchHit> = serde_json::from_str(&body).unwrap();
	assert!(!hits.is_empty());
}
