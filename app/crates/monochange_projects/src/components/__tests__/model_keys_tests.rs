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

use super::KeyMeta;
use super::ModelKeyFormFields;
use super::ModelKeyFormState;
use super::ModelKeyTestButton;
use super::Notice;
use super::OrganizationKeyFormCopy;
use super::OrganizationModelKeyCard;
use super::OrganizationModelKeyForm;
use super::OrganizationModelKeySection;
use super::SubmitButton;
use super::action_failure;
use super::clear_form_on_success;
use super::readable_timestamp;
use super::test_failure;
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
fn a_test_button_posts_its_key() {
	let html = render_in_router(
		|| view! { <ModelKeyTestButton key_id=7 subject="CI OpenRouter".to_owned() /> },
	);

	assert!(html.contains("name=\"key_id\""), "{html}");
	assert!(
		text(&html).contains("Test<span class=\"sr-only\"> CI OpenRouter</span>"),
		"{html}"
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
async fn the_section_explains_the_key_and_keeps_the_secret_input_empty() {
	let html = crate::tests::render_at("/projects/acme", || {
		view! { <OrganizationModelKeySection organization="acme".to_owned() /> }
	})
	.await;

	assert!(html.contains("every acme repository"), "{html}");
	assert!(html.contains("type=\"password\""), "{html}");
	assert!(!html.contains("type=\"password\" value"), "{html}");
}
