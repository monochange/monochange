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
use monochange_shared::ModelKeyTestResult;
use monochange_shared::ModelProvider;
use monochange_shared::RepositoryModelKeyScope;
use monochange_shared::RepositoryModelLinkStatus;
use monochange_shared::UserModelKeyLink;

use super::KeyMeta;
use super::ModelKeyFormFields;
use super::ModelKeyFormState;
use super::ModelKeyTestButton;
use super::Notice;
use super::OrganizationKeyFormCopy;
use super::OrganizationModelKeyCard;
use super::OrganizationModelKeyForm;
use super::OrganizationModelKeySection;
use super::RepositoryModelLinkControl;
use super::SubmitButton;
use super::UserModelKeyLinkList;
use super::UserModelKeyLinkRow;
use super::UserModelKeyList;
use super::UserModelKeyRow;
use super::UserModelKeysSection;
use super::action_failure;
use super::clear_form_on_success;
use super::readable_timestamp;
use super::test_failure;
use crate::server_fns::model_keys::DeleteUserModelKey;
use crate::server_fns::model_keys::RemoveUserModelKeyLink;
use crate::server_fns::model_keys::SetOrganizationModelKey;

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

fn sample_link() -> UserModelKeyLink {
	UserModelKeyLink {
		repository_id: 101,
		repository_full_name: "alice/app".to_owned(),
		model_key_id: 7,
		model_key_label: "CI OpenRouter".to_owned(),
		model_key_hint: "9f8e".to_owned(),
		inactive: false,
	}
}

/// Hydration markers aside, what the page says.
fn text(html: &str) -> String {
	html.replace("<!>", "")
}

#[test]
fn key_meta_shows_hint_and_readable_last_use() {
	let unused = text(&render_in_router(|| view! { <KeyMeta key=sample_key() /> }));
	assert!(unused.contains("OpenRouter · "), "{unused}");
	assert!(
		unused.contains("<code>deepseek/deepseek-v4.1-flash</code>"),
		"{unused}"
	);
	assert!(unused.contains("key ending in "), "{unused}");
	assert!(unused.contains("••••</span>9f8e"), "{unused}");
	assert!(unused.contains("Not used yet"), "{unused}");

	let used = text(&render_in_router(|| {
		let mut key = sample_key();
		key.base_url = Some("https://api.example.com/v1".to_owned());
		key.last_used_at = Some("2026-06-01T12:00:00.000Z".to_owned());
		view! { <KeyMeta key=key /> }
	}));
	assert!(used.contains("Last used "), "{used}");
	assert!(used.contains("1 June 2026, 12:00 UTC"), "{used}");
	// The exact value stays available.
	assert!(
		used.contains("datetime=\"2026-06-01T12:00:00.000Z\""),
		"{used}"
	);
	assert!(
		used.contains("title=\"2026-06-01T12:00:00.000Z\""),
		"{used}"
	);
	assert!(
		used.contains("<code>https://api.example.com/v1</code>"),
		"{used}"
	);
}

#[test]
fn unexpected_timestamps_are_shown_as_sent() {
	for timestamp in [
		"2026-06-01T12:00:00+01:00",
		"2026-13-01T12:00:00Z",
		"2026-00-01T12:00:00Z",
		"2026-06-xxT12:00:00Z",
		"2026-06-01T12Z",
		"yesterday",
	] {
		assert_eq!(readable_timestamp(timestamp), None, "{timestamp}");
	}

	let html = render_in_router(|| {
		let mut key = sample_key();
		key.last_used_at = Some("yesterday".to_owned());
		view! { <KeyMeta key=key /> }
	});
	assert!(html.contains(">yesterday</time>"), "{html}");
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
		html.contains("placeholder=\"e.g. deepseek/deepseek-v4.1-flash\""),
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
	let html = text(&html);
	assert!(html.contains("••••</span>9f8e"), "{html}");
	// Every key's controls have their own names.
	for label in ["Test", "Delete"] {
		assert!(
			html.contains(&format!(
				"{label}<span class=\"sr-only\"> CI OpenRouter ending in 9f8e</span>"
			)),
			"{html}"
		);
	}
	// Deleting takes a disclosure and a second button, with no script.
	assert!(html.contains("<details class=\"danger-zone"), "{html}");
	assert!(html.contains("Delete this key"), "{html}");
	assert!(html.contains("until you revoke it there"), "{html}");

	let test_btn = render_in_router(
		|| view! { <ModelKeyTestButton key_id=7 subject="CI OpenRouter".to_owned() /> },
	);
	assert!(test_btn.contains("name=\"key_id\""), "{test_btn}");
	assert!(test_btn.contains("Test"), "{test_btn}");
}

#[test]
fn repository_model_link_control_renders_org_states_unknown_explanation_and_user_controls() {
	let org_with_key = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=10
				repository_name="acme/core".to_owned()
				keys=vec![sample_key()]
				status=Some(RepositoryModelLinkStatus {
					repository_id: 10,
					scope: RepositoryModelKeyScope::Organization,
					linked_model_key_id: None,
					using_organization_key: true,
				})
			/>
		}
	});
	assert!(
		org_with_key.contains("Using organization key"),
		"{org_with_key}"
	);
	assert!(!org_with_key.contains("<select"), "{org_with_key}");

	let org_without_key = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=11
				repository_name="acme/core".to_owned()
				keys=vec![sample_key()]
				status=Some(RepositoryModelLinkStatus {
					repository_id: 11,
					scope: RepositoryModelKeyScope::Organization,
					linked_model_key_id: None,
					using_organization_key: false,
				})
			/>
		}
	});
	assert!(
		org_without_key.contains("No organization key"),
		"{org_without_key}"
	);
	assert!(!org_without_key.contains("<select"), "{org_without_key}");
	assert!(
		!org_without_key.contains("Add AI model key"),
		"{org_without_key}"
	);

	let unknown_scope = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=12
				repository_name="mystery/repo".to_owned()
				keys=vec![sample_key()]
				status=Some(RepositoryModelLinkStatus {
					repository_id: 12,
					scope: RepositoryModelKeyScope::Unknown,
					linked_model_key_id: None,
					using_organization_key: false,
				})
			/>
		}
	});
	assert!(
		unknown_scope.contains("Account type unverified"),
		"{unknown_scope}"
	);
	assert!(!unknown_scope.contains("<select"), "{unknown_scope}");

	let missing_status = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=13
				repository_name="mystery/missing".to_owned()
				keys=vec![sample_key()]
				status=None
			/>
		}
	});
	assert!(
		missing_status.contains("Account type unverified"),
		"{missing_status}"
	);
	assert!(!missing_status.contains("<select"), "{missing_status}");

	let linked_select = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=10
				repository_name="alice/app".to_owned()
				keys=vec![sample_key()]
				status=Some(RepositoryModelLinkStatus {
					repository_id: 10,
					scope: RepositoryModelKeyScope::User,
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
		linked_select.contains("CI OpenRouter (ends 9f8e)"),
		"{linked_select}"
	);

	let no_keys = render_in_router(|| {
		view! {
			<RepositoryModelLinkControl
				repository_id=10
				repository_name="alice/app".to_owned()
				keys=Vec::new()
				status=Some(RepositoryModelLinkStatus {
					repository_id: 10,
					scope: RepositoryModelKeyScope::User,
					linked_model_key_id: None,
					using_organization_key: false,
				})
			/>
		}
	});
	// Without keys the row adds one in place and links it on save.
	assert!(
		no_keys.contains("action=\"/api/create_and_link_user_model_key\""),
		"{no_keys}"
	);
	assert!(no_keys.contains("New key for alice/app"), "{no_keys}");
	assert!(
		no_keys.contains("<span class=\"sr-only\"> for alice/app</span>"),
		"{no_keys}"
	);
}

#[test]
fn model_key_form_clears_on_success_and_preserves_inputs_on_error() {
	Owner::new().with(|| {
		let form = ModelKeyFormState::new();
		form.label.set("My CI key".to_owned());
		form.provider.set(ModelProvider::OpenAiCompatible);
		form.base_url.set("https://api.example.com/v1".to_owned());
		form.model.set("deepseek-v4.1-flash".to_owned());
		form.api_key.set("sk-super-secret-123456".to_owned());

		// Validation or server error leaves form inputs intact so the user can edit them.
		assert!(!clear_form_on_success::<(), &str>(form, None));
		assert!(!clear_form_on_success::<(), &str>(form, Some(&Err("bad"))));
		assert_eq!(form.api_key.get_untracked(), "sk-super-secret-123456");

		// Successful save clears every field including the API key password input.
		assert!(clear_form_on_success::<(), &str>(form, Some(&Ok(()))));
		assert!(form.label.get_untracked().is_empty());
		assert_eq!(form.provider.get_untracked(), ModelProvider::OpenRouter);
		assert!(form.base_url.get_untracked().is_empty());
		assert!(form.model.get_untracked().is_empty());
		assert!(form.api_key.get_untracked().is_empty());
	});
}

#[test]
fn user_model_key_link_row_renders_repo_name_inactive_state_and_accessible_remove_button() {
	let html = render_in_router(|| {
		let unlink = ServerAction::<RemoveUserModelKeyLink>::new();
		view! {
			<ul>
				<UserModelKeyLinkRow link=sample_link() unlink=unlink />
			</ul>
		}
	});
	assert!(html.contains("alice/app"), "{html}");
	let html = text(&html);
	assert!(html.contains("CI OpenRouter · "), "{html}");
	assert!(!html.contains("Inactive"), "{html}");
	assert!(
		html.contains("Remove<span class=\"sr-only\"> link for alice/app</span>"),
		"{html}"
	);
	assert!(html.contains("Remove this link"), "{html}");
	assert!(html.contains("The key stays saved."), "{html}");
	assert!(html.contains("name=\"repository_id\""), "{html}");

	let inactive_html = text(&render_in_router(|| {
		let unlink = ServerAction::<RemoveUserModelKeyLink>::new();
		let mut link = sample_link();
		link.repository_full_name = "acme/service".to_owned();
		link.inactive = true;
		view! {
			<ul>
				<UserModelKeyLinkRow link=link unlink=unlink />
			</ul>
		}
	}));
	assert!(inactive_html.contains("acme/service"), "{inactive_html}");
	assert!(
		inactive_html.contains("Inactive (personal keys only apply to personal repositories)"),
		"{inactive_html}"
	);
	assert!(
		inactive_html.contains("Removes this inactive link for acme/service."),
		"{inactive_html}"
	);
}

fn failure<T>() -> Result<T, ServerFnError> {
	Err(ServerFnError::ServerError(
		"The provider said no.".to_owned(),
	))
}

#[test]
fn test_outcomes_report_only_failures() {
	let result = |ok| {
		ModelKeyTestResult {
			ok,
			status_code: Some(401),
			error_code: None,
			message: "Rejected by the provider.".to_owned(),
		}
	};
	assert_eq!(test_failure(None), None);
	assert_eq!(test_failure(Some(Ok(result(true)))), None);
	assert_eq!(
		test_failure(Some(Ok(result(false)))).as_deref(),
		Some("Rejected by the provider.")
	);
	assert_eq!(
		test_failure(Some(failure())).as_deref(),
		Some("The provider said no.")
	);
}

#[test]
fn notices_and_failures_are_announced() {
	let html = render_in_router(|| {
		let failed = RwSignal::new(Some(failure::<()>()));
		view! {
			<Notice message=Signal::stored(Some("Key deleted.".to_owned())) />
			{action_failure(failed)}
		}
	});
	assert!(html.contains("<div role=\"status\">"), "{html}");
	assert!(html.contains("Key deleted."), "{html}");
	assert!(
		html.contains("<p role=\"alert\" class=\"form-error\">The provider said no."),
		"{html}"
	);
}

#[test]
fn pending_buttons_keep_focus_and_say_so() {
	let html = render_in_router(|| {
		view! {
			<SubmitButton
				class="button"
				label="Test"
				pending_label="Testing…"
				pending=Signal::stored(true)
			/>
		}
	});
	assert!(html.contains("aria-disabled=\"true\""), "{html}");
	assert!(!html.contains(" disabled"), "{html}");
	assert!(html.contains("Testing…"), "{html}");
}

#[test]
fn key_and_link_lists_have_empty_filled_and_failed_states() {
	let keys = |result: fn() -> Result<Vec<ModelKeySummary>, ServerFnError>| {
		render_in_router(move || {
			view! { <UserModelKeyList keys=Signal::stored(Some(result())) delete=ServerAction::new() /> }
		})
	};
	let empty = keys(|| Ok(Vec::new()));
	assert!(empty.contains("No keys saved yet."), "{empty}");
	assert!(empty.contains(" hidden class=\"repository-list"), "{empty}");
	let filled = keys(|| Ok(vec![sample_key()]));
	assert!(filled.contains("Delete this key"), "{filled}");
	assert!(
		!filled.contains(" hidden class=\"repository-list"),
		"{filled}"
	);
	let failed = keys(failure);
	assert!(failed.contains("role=\"alert\""), "{failed}");

	let links = |result: fn() -> Result<Vec<UserModelKeyLink>, ServerFnError>| {
		render_in_router(move || {
			view! { <UserModelKeyLinkList links=Signal::stored(Some(result())) unlink=ServerAction::new() /> }
		})
	};
	assert!(links(|| Ok(Vec::new())).contains("No repositories use your keys yet."));
	assert!(links(|| Ok(vec![sample_link()])).contains("alice/app"));
	let failed = links(failure);
	assert!(failed.contains("couldn't be loaded"), "{failed}");
	assert!(!failed.contains("role=\"alert\""), "{failed}");
}

fn organization_key(
	result: fn() -> Result<Option<ModelKeySummary>, ServerFnError>,
	save_failed: bool,
) -> String {
	text(&render_in_router(move || {
		let result = result();
		let save = ServerAction::<SetOrganizationModelKey>::new();

		if save_failed {
			save.value().set(Some(failure()));
		}

		view! {
			<OrganizationModelKeyCard
				current=Signal::stored(Some(result.clone()))
				organization="acme".to_owned()
				remove=ServerAction::new()
			/>
			<OrganizationModelKeyForm
				copy=OrganizationKeyFormCopy::new(&result)
				organization="acme".to_owned()
				save=save
				form=ModelKeyFormState::new()
				panel=NodeRef::new()
			/>
		}
	}))
}

#[test]
fn the_first_organization_key_is_added_without_a_warning() {
	let html = organization_key(|| Ok(None), false);
	assert!(html.contains("No organization key."), "{html}");
	assert!(html.contains("Add organization key"), "{html}");
	assert!(html.contains("Save organization key"), "{html}");
	assert!(!html.contains("model-key-warning"), "{html}");
	assert!(!html.contains("button-danger"), "{html}");
	// The form is folded away until it's wanted.
	assert!(
		html.contains("<details class=\"project-form-panel\">"),
		"{html}"
	);
}

#[test]
fn replacing_or_removing_an_organization_key_is_confirmed() {
	let html = organization_key(|| Ok(Some(sample_key())), false);
	assert!(html.contains("Replace key"), "{html}");
	assert!(html.contains("can't be restored."), "{html}");
	assert!(html.contains("Replace organization key"), "{html}");
	assert!(html.contains("Remove organization key"), "{html}");
	assert!(html.contains("name=\"organization\""), "{html}");

	let unknown = organization_key(failure, false);
	assert!(unknown.contains("The provider said no."), "{unknown}");
	assert!(unknown.contains("If a key is already saved"), "{unknown}");
}

#[test]
fn a_failed_save_comes_back_with_its_form_open() {
	let html = organization_key(|| Ok(None), true);
	assert!(
		html.contains("<details open class=\"project-form-panel\">"),
		"{html}"
	);
	assert!(html.contains("The provider said no."), "{html}");
}

#[tokio::test]
async fn sections_explain_the_keys_and_keep_the_secret_input_empty() {
	let account = crate::tests::render_at("/account", || view! { <UserModelKeysSection /> }).await;
	assert!(account.contains("AI model keys"), "{account}");
	assert!(account.contains("decide which CI jobs to run"), "{account}");
	assert!(account.contains("never shows it again"), "{account}");
	assert!(account.contains("Add AI model key"), "{account}");
	assert!(account.contains("href=\"/dashboard\""), "{account}");
	assert!(account.contains("Linked repositories"), "{account}");

	let organization = crate::tests::render_at("/projects/acme", || {
		view! { <OrganizationModelKeySection organization="acme".to_owned() /> }
	})
	.await;
	assert!(
		organization.contains("every acme repository"),
		"{organization}"
	);

	for html in [account, organization] {
		assert!(html.contains("type=\"password\""), "{html}");
		assert!(!html.contains("type=\"password\" value"), "{html}");
	}
}
