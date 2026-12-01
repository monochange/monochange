//! UI components for managing AI model keys for CI.
//!
//! Plain, accessible forms and lists following the workspace's existing
//! `.project-form`, `.field`, `.repository-list`, and `role="alert"` patterns.

use leptos::prelude::*;
use monochange_shared::ModelKeySummary;
use monochange_shared::ModelKeyTestResult;
use monochange_shared::ModelProvider;
use monochange_shared::RepositoryModelLinkStatus;

use crate::error::action_error;
use crate::server_fns::model_keys::CreateUserModelKey;
use crate::server_fns::model_keys::DeleteOrganizationModelKey;
use crate::server_fns::model_keys::DeleteUserModelKey;
use crate::server_fns::model_keys::SetOrganizationModelKey;
use crate::server_fns::model_keys::SetRepositoryModelLink;
use crate::server_fns::model_keys::TestModelKey;
use crate::server_fns::model_keys::get_organization_model_key;
use crate::server_fns::model_keys::list_user_model_keys;

fn last_used_label(last_used_at: Option<&str>) -> String {
	match last_used_at {
		Some(timestamp) if !timestamp.is_empty() => format!("Last used {timestamp}"),
		_ => "Never used".to_owned(),
	}
}

/// Format the display metadata line for a stored model key (never includes the key).
#[must_use]
pub fn format_key_meta(key: &ModelKeySummary) -> String {
	format!(
		"{} · {} · ••••{} · {}",
		key.provider.display_name(),
		key.model,
		key.key_hint,
		last_used_label(key.last_used_at.as_deref()),
	)
}

/// Shared form fields for adding a user or organization model key.
#[component]
pub fn ModelKeyFormFields(
	/// Prefix for element ids so user and organization forms never collide.
	id_prefix: &'static str,
	/// Submit button label.
	submit_label: &'static str,
	/// Reactive signal indicating whether submission is in flight.
	#[prop(into)]
	pending: Signal<bool>,
) -> impl IntoView {
	let selected_provider = RwSignal::new(ModelProvider::OpenRouter);
	let label_id = format!("{id_prefix}-label");
	let provider_id = format!("{id_prefix}-provider");
	let base_url_id = format!("{id_prefix}-base-url");
	let model_id = format!("{id_prefix}-model");
	let api_key_id = format!("{id_prefix}-api-key");

	// patch-coverage:ignore-start -- browser change event handler runs after WASM hydration.
	let on_provider_change = move |event| {
		if let Some(provider) = ModelProvider::parse(&event_target_value(&event)) {
			selected_provider.set(provider);
		}
	};
	// patch-coverage:ignore-end

	view! {
		<label class="field" for=label_id>
			<span>"Label"</span>
			<input
				id=label_id.clone()
				type="text"
				name="label"
				required
				maxlength=100
				autocomplete="off"
				placeholder="e.g. CI OpenRouter key"
			/>
		</label>
		<label class="field" for=provider_id>
			<span>"Provider"</span>
			<select id=provider_id.clone() name="provider" on:change=on_provider_change>
				{ModelProvider::ALL
					.into_iter()
					.map(|provider| {
						view! {
							<option
								value=provider.as_str()
								selected=move || selected_provider.get() == provider
							>
								{provider.display_name()}
							</option>
						}
					})
					.collect::<Vec<_>>()}
			</select>
		</label>
		{move || {
			selected_provider.get().requires_base_url().then(|| {
				let id = base_url_id.clone();
				view! {
					<label class="field" for=id>
						<span>"Base URL"</span>
						<input
							id=id.clone()
							type="url"
							name="base_url"
							required
							autocomplete="off"
							placeholder="https://api.example.com/v1"
						/>
					</label>
				}
			})
		}}
		<label class="field" for=model_id>
			<span>"Model"</span>
			<input
				id=model_id.clone()
				type="text"
				name="model"
				required
				maxlength=200
				autocomplete="off"
				placeholder=move || selected_provider.get().model_placeholder()
			/>
		</label>
		<label class="field" for=api_key_id>
			<span>"API key"</span>
			<input
				id=api_key_id.clone()
				type="password"
				name="api_key"
				required
				autocomplete="off"
			/>
		</label>
		<button type="submit" class="button button-brand" disabled=move || pending.get()>
			{move || if pending.get() { "Saving…" } else { submit_label }}
		</button>
	}
}

fn render_test_outcome(result: Result<ModelKeyTestResult, ServerFnError>) -> AnyView {
	match result {
		Ok(outcome) if outcome.ok => {
			view! { <p role="status" class="model-key-status">"OK"</p> }.into_any()
		}
		Ok(outcome) => {
			view! { <p role="alert" class="form-error">{outcome.message}</p> }.into_any()
		}
		Err(error) => {
			view! { <p role="alert" class="form-error">{action_error(&error)}</p> }.into_any()
		}
	}
}

/// "Test" button that sends one tiny request through the server proxy and shows
/// `OK` or the error code.
#[component]
pub fn ModelKeyTestButton(key_id: i32) -> impl IntoView {
	let test_action = ServerAction::<TestModelKey>::new();
	let pending = test_action.pending();
	let value = test_action.value();

	view! {
		<div class="model-key-test">
			<leptos::form::ActionForm action=test_action>
				<input type="hidden" name="key_id" value=key_id />
				<button type="submit" class="button button-quiet" disabled=move || pending.get()>
					{move || if pending.get() { "Testing…" } else { "Test" }}
				</button>
			</leptos::form::ActionForm>
			{move || value.get().map(render_test_outcome)}
		</div>
	}
}

fn render_user_keys_state(
	result: Result<Vec<ModelKeySummary>, ServerFnError>,
	delete: ServerAction<DeleteUserModelKey>,
) -> AnyView {
	match result {
		Ok(keys) if keys.is_empty() => {
			view! { <p class="project-empty">"No AI model keys saved yet."</p> }.into_any()
		}
		Ok(keys) => {
			let items = keys
				.into_iter()
				.map(|key| view! { <UserModelKeyRow key=key delete=delete /> })
				.collect::<Vec<_>>();
			view! {
				<ul class="repository-list" aria-label="Saved AI model keys">
					{items}
				</ul>
			}
			.into_any()
		}
		Err(_) => {
			view! {
				<p role="alert">
					"Your AI model keys couldn't be loaded. Sign in or reload to try again."
				</p>
			}
			.into_any()
		}
	}
}

/// Account page section: "AI models for CI".
#[component]
pub fn UserModelKeysSection() -> impl IntoView {
	let create = ServerAction::<CreateUserModelKey>::new();
	let delete = ServerAction::<DeleteUserModelKey>::new();
	let keys = Resource::new_blocking(
		move || (create.version().get(), delete.version().get()),
		|_| list_user_model_keys(),
	);

	view! {
		<section class="repository-section" id="ai-models" aria-labelledby="ai-models-title">
			<div class="repository-heading">
				<h2 id="ai-models-title">"AI models for CI"</h2>
				<p>"Store encrypted provider API keys for GitHub Actions CI decisions. Keys are write-only and never leave the server."</p>
			</div>
			<Suspense fallback=|| view! { <p role="status">"Loading AI model keys…"</p> }>
				{move || keys.get().map(|result| render_user_keys_state(result, delete))}
			</Suspense>
			{move || {
				delete.value().get().and_then(Result::err).map(|error| {
					view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
				})
			}}
			<leptos::form::ActionForm action=create attr:class="project-form">
				<h3>"Add an AI model key"</h3>
				<ModelKeyFormFields
					id_prefix="user-model-key"
					submit_label="Add model key"
					pending=Signal::derive(move || create.pending().get())
				/>
				{move || {
					create.value().get().and_then(Result::err).map(|error| {
						view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
					})
				}}
			</leptos::form::ActionForm>
		</section>
	}
}

#[component]
fn UserModelKeyRow(
	key: ModelKeySummary,
	delete: ServerAction<DeleteUserModelKey>,
) -> impl IntoView {
	let meta = format_key_meta(&key);
	let base_url = key.base_url.clone();
	let key_id = key.id;

	view! {
		<li>
			<div>
				<h3>{key.label}</h3>
				<p>{meta}</p>
				{base_url.map(|url| view! { <p class="field-hint">{url}</p> })}
			</div>
			<div class="model-key-actions">
				<ModelKeyTestButton key_id=key_id />
				<leptos::form::ActionForm action=delete>
					<input type="hidden" name="key_id" value=key_id />
					<button type="submit" class="button button-quiet">"Delete"</button>
				</leptos::form::ActionForm>
			</div>
		</li>
	}
}

#[component]
fn OrganizationModelKeyCard(
	key: ModelKeySummary,
	organization: String,
	remove: ServerAction<DeleteOrganizationModelKey>,
) -> impl IntoView {
	let meta = format_key_meta(&key);
	let base_url = key.base_url.clone();
	let key_id = key.id;

	view! {
		<ul class="repository-list" aria-label="Organization AI model key">
			<li>
				<div>
					<h3>{key.label}</h3>
					<p>{meta}</p>
					{base_url.map(|url| view! { <p class="field-hint">{url}</p> })}
				</div>
				<div class="model-key-actions">
					<ModelKeyTestButton key_id=key_id />
					<leptos::form::ActionForm action=remove>
						<input type="hidden" name="organization" value=organization />
						<button type="submit" class="button button-quiet">"Remove"</button>
					</leptos::form::ActionForm>
				</div>
			</li>
		</ul>
	}
}

fn render_org_key_state(
	result: Result<Option<ModelKeySummary>, ServerFnError>,
	organization: String,
	remove: ServerAction<DeleteOrganizationModelKey>,
) -> AnyView {
	match result {
		Ok(Some(key)) => {
			view! { <OrganizationModelKeyCard key=key organization=organization remove=remove /> }
				.into_any()
		}
		Ok(None) => {
			view! {
				<p class="project-empty">
					"No organization AI model key configured. Repositories fall back to their linked personal key."
				</p>
			}
			.into_any()
		}
		Err(error) => {
			view! { <p class="form-error" role="alert">{action_error(&error)}</p> }.into_any()
		}
	}
}

/// Organization settings section: one active AI model key for the organization.
#[component]
pub fn OrganizationModelKeySection(organization: String) -> impl IntoView {
	let save = ServerAction::<SetOrganizationModelKey>::new();
	let remove = ServerAction::<DeleteOrganizationModelKey>::new();
	let org_for_load = StoredValue::new(organization.clone());
	let org_for_remove = organization.clone();
	let org_for_save = organization;
	let current_key = Resource::new(
		move || {
			(
				org_for_load.get_value(),
				save.version().get(),
				remove.version().get(),
			)
		},
		|(org, ..)| get_organization_model_key(org),
	);

	view! {
		<section class="repository-section" id="ai-model" aria-labelledby="org-ai-model-title">
			<div class="repository-heading">
				<h2 id="org-ai-model-title">"AI model for CI"</h2>
				<p>"Set one active organization key for GitHub Actions CI decisions. When set, it overrides personal repository links across this organization."</p>
			</div>
			<Suspense fallback=|| view! { <p role="status">"Loading organization AI model key…"</p> }>
				{move || {
					let org_remove = org_for_remove.clone();
					current_key
						.get()
						.map(move |result| render_org_key_state(result, org_remove.clone(), remove))
				}}
			</Suspense>
			{move || {
				remove.value().get().and_then(Result::err).map(|error| {
					view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
				})
			}}
			<leptos::form::ActionForm action=save attr:class="project-form">
				<h3>"Set or replace organization key"</h3>
				<input type="hidden" name="organization" value=org_for_save />
				<ModelKeyFormFields
					id_prefix="org-model-key"
					submit_label="Save organization key"
					pending=Signal::derive(move || save.pending().get())
				/>
				{move || {
					save.value().get().and_then(Result::err).map(|error| {
						view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
					})
				}}
			</leptos::form::ActionForm>
		</section>
	}
}

fn format_key_option_label(key: &ModelKeySummary) -> String {
	format!(
		"{} ({} · ••••{})",
		key.label,
		key.provider.display_name(),
		key.key_hint
	)
}

/// Dashboard repository row control to link one of the signed-in user's keys,
/// or indicate that the organization key overrides it.
#[component]
pub fn RepositoryModelLinkControl(
	repository_id: i32,
	repository_name: String,
	keys: Vec<ModelKeySummary>,
	status: Option<RepositoryModelLinkStatus>,
) -> impl IntoView {
	if status
		.as_ref()
		.is_some_and(|entry| entry.using_organization_key)
	{
		return view! { <span class="chip">"Using organization key"</span> }.into_any();
	}

	if keys.is_empty() {
		return view! {
			<a href="/account#ai-models" class="text-link">"Add AI model key"</a>
		}
		.into_any();
	}

	let link_action = ServerAction::<SetRepositoryModelLink>::new();
	let pending = link_action.pending();
	let value = link_action.value();
	let initial_selected = status.and_then(|entry| entry.linked_model_key_id);
	let select_id = format!("repo-model-key-{repository_id}");
	let options = keys
		.into_iter()
		.map(|key| {
			let selected = initial_selected == Some(key.id);
			let label = format_key_option_label(&key);
			view! { <option value=key.id.to_string() selected=selected>{label}</option> }
		})
		.collect::<Vec<_>>();

	view! {
		<div class="repo-model-link">
			<leptos::form::ActionForm action=link_action attr:class="repo-model-link-form">
				<input type="hidden" name="repository_id" value=repository_id />
				<label for=select_id>
					<span class="sr-only">{format!("AI model key for {repository_name}")}</span>
					<select id=select_id.clone() name="model_key_id">
						<option value="" selected=initial_selected.is_none()>"No AI key"</option>
						{options}
					</select>
				</label>
				<button type="submit" class="button button-quiet" disabled=move || pending.get()>
					{move || if pending.get() { "Saving…" } else { "Save" }}
				</button>
			</leptos::form::ActionForm>
			{move || {
				value.get().and_then(Result::err).map(|error| {
					view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
				})
			}}
		</div>
	}
	.into_any()
}

#[cfg(test)]
#[path = "__tests__/model_keys_tests.rs"]
mod tests;
