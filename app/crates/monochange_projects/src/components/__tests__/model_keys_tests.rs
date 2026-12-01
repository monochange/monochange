//! Render and formatting tests for AI model key UI components.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods)]

use leptos::prelude::*;
use leptos_router::components::Route;
use leptos_router::components::Router;
use leptos_router::components::Routes;
use leptos_router::location::RequestUrl;
use leptos_router::path;
use monochange_shared::ModelKeySummary;
use monochange_shared::ModelProvider;
use monochange_shared::RepositoryModelLinkStatus;

use super::ModelKeyFormFields;
use super::ModelKeyTestButton;
use super::RepositoryModelLinkControl;
use super::UserModelKeyRow;
use super::format_key_meta;
use crate::server_fns::model_keys::DeleteUserModelKey;

fn sample_key() -> ModelKeySummary {
	ModelKeySummary {
		id: 7,
		label: "CI OpenRouter".to_owned(),
		provider: ModelProvider::OpenRouter,
		base_url: None,
		model: "deepseek/deepseek-v4.1-flash".to_owned(),
		key_hint: "9f8e".to_owned(),
		created_at: "2026-01-01T00:00:00.000Z".to_owned(),
		updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
		last_used_at: None,
	}
}

fn render_in_router<F, IV>(view_fn: F) -> String
where
	F: Fn() -> IV + Send + Sync + Clone + 'static,
	IV: IntoView + 'static,
{
	Owner::new().with(|| {
		provide_context(RequestUrl::new("http://localhost/"));
		view! {
			<Router>
				<Routes fallback=|| ()>
					<Route path=path!("/") view=view_fn />
				</Routes>
			</Router>
		}
		.to_html()
	})
}

#[test]
fn format_key_meta_shows_hint_and_last_used_state() {
	let mut key = sample_key();
	assert_eq!(
		format_key_meta(&key),
		"OpenRouter · deepseek/deepseek-v4.1-flash · ••••9f8e · Never used"
	);
	key.last_used_at = Some("2026-06-01T12:00:00.000Z".to_owned());
	assert!(format_key_meta(&key).contains("Last used 2026-06-01T12:00:00.000Z"));
}

#[test]
fn model_key_form_fields_render_four_presets_password_input_and_placeholder() {
	let html = render_in_router(|| {
		view! {
			<form>
				<ModelKeyFormFields
					id_prefix="test-key"
					submit_label="Add model key"
					pending=Signal::derive(|| false)
				/>
			</form>
		}
	});
	assert!(html.contains("value=\"openrouter\""), "{html}");
	assert!(html.contains("value=\"opencode-go\""), "{html}");
	assert!(html.contains("value=\"ollama\""), "{html}");
	assert!(html.contains("value=\"openai-compatible\""), "{html}");
	assert!(!html.contains("claude"), "{html}");
	assert!(html.contains("type=\"password\""), "{html}");
	assert!(
		html.contains("placeholder=\"deepseek/deepseek-v4.1-flash\""),
		"{html}"
	);
	// Base URL input is hidden when provider defaults to OpenRouter.
	assert!(!html.contains("name=\"base_url\""), "{html}");
}

#[test]
fn user_model_key_row_and_test_button_render_controls_without_secret() {
	let html = render_in_router(|| {
		let delete = ServerAction::<DeleteUserModelKey>::new();
		view! {
			<ul>
				<UserModelKeyRow key=sample_key() delete=delete />
			</ul>
		}
	});
	assert!(html.contains("CI OpenRouter"), "{html}");
	assert!(html.contains("••••9f8e"), "{html}");
	assert!(html.contains("Test"), "{html}");
	assert!(html.contains("Delete"), "{html}");

	let test_btn = render_in_router(|| view! { <ModelKeyTestButton key_id=7 /> });
	assert!(test_btn.contains("name=\"key_id\""), "{test_btn}");
	assert!(test_btn.contains("Test"), "{test_btn}");
}

#[test]
fn repository_model_link_control_renders_org_override_select_or_add_link() {
	let org_override = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=10
				repository_name="acme/core".to_owned()
				keys=vec![sample_key()]
				status=Some(RepositoryModelLinkStatus {
					repository_id: 10,
					linked_model_key_id: None,
					using_organization_key: true,
				})
			/>
		}
	});
	assert!(
		org_override.contains("Using organization key"),
		"{org_override}"
	);
	assert!(!org_override.contains("<select"), "{org_override}");

	let linked_select = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=10
				repository_name="alice/app".to_owned()
				keys=vec![sample_key()]
				status=Some(RepositoryModelLinkStatus {
					repository_id: 10,
					linked_model_key_id: Some(7),
					using_organization_key: false,
				})
			/>
		}
	});
	assert!(linked_select.contains("<select"), "{linked_select}");
	assert!(
		linked_select.contains("AI model key for alice/app"),
		"{linked_select}"
	);
	assert!(
		linked_select.contains("CI OpenRouter (OpenRouter · ••••9f8e)"),
		"{linked_select}"
	);

	let no_keys = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=10
				repository_name="alice/app".to_owned()
				keys=Vec::new()
				status=None
			/>
		}
	});
	assert!(no_keys.contains("href=\"/account#ai-models\""), "{no_keys}");
}
