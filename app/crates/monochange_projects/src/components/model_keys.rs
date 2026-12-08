//! UI components for managing AI model keys for CI.
//!
//! Plain, accessible forms and lists following the workspace's existing
//! `.project-form`, `.field`, `.repository-list`, and `role="alert"` patterns.
//! Every destructive action sits behind a `<details>` disclosure, like
//! deleting a project, so confirming it needs no JavaScript.

use leptos::html;
use leptos::prelude::*;
use monochange_shared::ModelKeySummary;
use monochange_shared::ModelKeyTestResult;
use monochange_shared::ModelProvider;
use monochange_shared::RepositoryModelKeyScope;
use monochange_shared::RepositoryModelLinkStatus;
use monochange_shared::UserModelKeyLink;

use crate::components::repository_list::ChevronIcon;
use crate::error::action_error;
use crate::server_fns::model_keys::CreateAndLinkUserModelKey;
use crate::server_fns::model_keys::CreateUserModelKey;
use crate::server_fns::model_keys::DeleteOrganizationModelKey;
use crate::server_fns::model_keys::DeleteUserModelKey;
use crate::server_fns::model_keys::RemoveUserModelKeyLink;
use crate::server_fns::model_keys::SetOrganizationModelKey;
use crate::server_fns::model_keys::SetRepositoryModelLink;
use crate::server_fns::model_keys::TestModelKey;
use crate::server_fns::model_keys::get_organization_model_key;
use crate::server_fns::model_keys::list_user_model_key_links;
use crate::server_fns::model_keys::list_user_model_keys;

const MONTHS: [&str; 12] = [
	"January",
	"February",
	"March",
	"April",
	"May",
	"June",
	"July",
	"August",
	"September",
	"October",
	"November",
	"December",
];

/// A readable form of the UTC RFC 3339 timestamps the server sends, such as
/// "1 June 2026, 12:00 UTC". Anything else is shown as it was sent.
fn readable_timestamp(timestamp: &str) -> Option<String> {
	let (date, time) = timestamp.strip_suffix('Z')?.split_once('T')?;
	let mut parts = date.splitn(3, '-');
	let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
	let month = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
	let day = day.parse::<u8>().ok()?;
	let minutes = time.get(..5)?;
	Some(format!("{day} {month} {year}, {minutes} UTC"))
}

/// Tells keys apart in control names: labels needn't be unique.
fn key_subject(key: &ModelKeySummary) -> String {
	format!("{} ending in {}", key.label, key.key_hint)
}

/// The stored key's last characters, all that is left of it on screen.
#[component]
fn KeyHint(hint: String) -> impl IntoView {
	view! {
		<span class="model-key-hint">
			<span class="sr-only">"key ending in "</span>
			<span aria-hidden="true">"••••"</span>
			{hint}
		</span>
	}
}

/// What a stored key is for: its provider, model, ending and last use.
#[component]
fn KeyMeta(key: ModelKeySummary) -> impl IntoView {
	let last_used = key
		.last_used_at
		.filter(|timestamp| !timestamp.is_empty())
		.map_or_else(
			|| view! { <span class="model-key-used">"Not used yet"</span> }.into_any(),
			|timestamp| {
				let readable = readable_timestamp(&timestamp).unwrap_or_else(|| timestamp.clone());
				view! {
					<span class="model-key-used">
						"Last used "
						<time datetime=timestamp.clone() title=timestamp>
							{readable}
						</time>
					</span>
				}
				.into_any()
			},
		);

	view! {
		<p>
			{key.provider.display_name()} " · " <code>{key.model}</code> " · "
			<KeyHint hint=key.key_hint /> " · " {last_used}
		</p>
		{key.base_url.map(|url| view! { <p><code>{url}</code></p> })}
	}
}

/// A submit button that stays focusable while its request runs, so keyboard
/// focus isn't dropped, and ignores presses until the request finishes.
#[component]
fn SubmitButton(
	class: &'static str,
	label: &'static str,
	pending_label: &'static str,
	/// Spoken after the label when several buttons share it.
	#[prop(optional, into)]
	subject: String,
	#[prop(into)] pending: Signal<bool>,
) -> impl IntoView {
	// patch-coverage:ignore-start -- browser click handlers run after WASM hydration.
	let on_click = move |event: leptos::ev::MouseEvent| {
		if pending.get_untracked() {
			event.prevent_default();
		}
	};
	// patch-coverage:ignore-end

	view! {
		<button
			type="submit"
			class=class
			aria-disabled=move || pending.get().then_some("true")
			on:click=on_click
		>
			<span>
				{move || if pending.get() { pending_label } else { label }}
				{(!subject.is_empty()).then(|| view! { <span class="sr-only">" " {subject}</span> })}
			</span>
		</button>
	}
}

/// A destructive action's toggle. Opening it explains what the action does;
/// the action itself is the form inside.
#[component]
fn ConfirmAction(
	label: &'static str,
	/// Spoken after the label, since several toggles share it.
	subject: String,
	children: Children,
) -> impl IntoView {
	view! {
		<details class="danger-zone confirm-action">
			<summary class="button button-quiet button-compact">
				<span>{label} <span class="sr-only">" " {subject}</span></span>
			</summary>
			{children()}
		</details>
	}
}

/// Moves focus to an element that outlives the control which had it.
fn focus_element<E>(node: NodeRef<E>)
where
	E: html::ElementType,
	E::Output: leptos::wasm_bindgen::JsCast + Clone + 'static,
{
	// The element only exists in a hydrated browser.
	#[cfg(target_arch = "wasm32")]
	if let Some(element) = node.get_untracked() {
		use leptos::wasm_bindgen::JsCast;

		let _ = element.unchecked_ref::<web_sys::HtmlElement>().focus();
	}
	#[cfg(not(target_arch = "wasm32"))]
	let _ = node;
}

/// Folds a form away once it has been saved.
fn close_panel(panel: NodeRef<html::Details>) {
	#[cfg(target_arch = "wasm32")]
	if let Some(panel) = panel.get_untracked() {
		let _ = panel.remove_attribute("open");
	}
	#[cfg(not(target_arch = "wasm32"))]
	let _ = panel;
}

/// Whether a form came back with an error, which keeps its panel open. Without
/// JavaScript the error arrives with a page load.
fn failed<T>(value: &impl GetUntracked<Value = Option<Result<T, ServerFnError>>>) -> bool {
	matches!(value.get_untracked(), Some(Err(_)))
}

/// The outcome of a save or removal, announced when it changes.
#[component]
fn Notice(#[prop(into)] message: Signal<Option<String>>) -> impl IntoView {
	view! {
		<div role="status">
			{move || message.get().map(|message| view! { <p class="model-key-notice">{message}</p> })}
		</div>
	}
}

/// A failed action's message.
fn action_failure<T: 'static>(
	value: impl Get<Value = Option<Result<T, ServerFnError>>> + Send + 'static,
) -> impl IntoView {
	move || {
		value.get().and_then(Result::err).map(|error| {
			view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
		})
	}
}

/// Controlled form signals for adding or replacing a model key.
#[derive(Clone, Copy)]
pub struct ModelKeyFormState {
	pub label: RwSignal<String>,
	pub provider: RwSignal<ModelProvider>,
	pub base_url: RwSignal<String>,
	pub model: RwSignal<String>,
	pub api_key: RwSignal<String>,
}

impl Default for ModelKeyFormState {
	fn default() -> Self {
		Self::new()
	}
}

impl ModelKeyFormState {
	/// Create an empty model-key form state defaulting to `OpenRouter`.
	#[must_use]
	pub fn new() -> Self {
		Self {
			label: RwSignal::new(String::new()),
			provider: RwSignal::new(ModelProvider::OpenRouter),
			base_url: RwSignal::new(String::new()),
			model: RwSignal::new(String::new()),
			api_key: RwSignal::new(String::new()),
		}
	}

	/// Clear every field, including the API key password input.
	pub fn clear(self) {
		self.label.set(String::new());
		self.provider.set(ModelProvider::OpenRouter);
		self.base_url.set(String::new());
		self.model.set(String::new());
		self.api_key.set(String::new());
	}
}

pub(crate) fn clear_form_on_success<T, E>(
	form: ModelKeyFormState,
	outcome: Option<&Result<T, E>>,
) -> bool {
	if matches!(outcome, Some(Ok(_))) {
		form.clear();
		return true;
	}

	false
}

/// Shared form fields for adding a user or organization model key.
#[component]
pub fn ModelKeyFormFields(
	/// Prefix for element ids so user and organization forms never collide.
	#[prop(into)]
	id_prefix: String,
	/// Submit button label.
	submit_label: &'static str,
	/// Submit button style; replacing a stored key is destructive.
	#[prop(default = "button button-brand")]
	submit_class: &'static str,
	/// Spoken after the submit label when several forms share it.
	#[prop(optional, into)]
	submit_subject: String,
	/// Reactive signal indicating whether submission is in flight.
	#[prop(into)]
	pending: Signal<bool>,
	/// Optional controlled state shared with the parent form so fields clear on save.
	#[prop(optional)]
	form: Option<ModelKeyFormState>,
) -> impl IntoView {
	let form = form.unwrap_or_default();
	let selected_provider = form.provider;
	let label_id = format!("{id_prefix}-label");
	let provider_id = format!("{id_prefix}-provider");
	let base_url_id = format!("{id_prefix}-base-url");
	let model_id = format!("{id_prefix}-model");
	let api_key_id = format!("{id_prefix}-api-key");
	let label_hint_id = format!("{id_prefix}-label-hint");
	let api_key_hint_id = id_prefix + "-api-key-hint";

	// patch-coverage:ignore-start -- browser input/change event handlers run after WASM hydration.
	let on_label_input = move |event| form.label.set(event_target_value(&event));
	let on_provider_change = move |event| {
		if let Some(provider) = ModelProvider::parse(&event_target_value(&event)) {
			selected_provider.set(provider);
		}
	};
	let on_base_url_input = move |event| form.base_url.set(event_target_value(&event));
	let on_model_input = move |event| form.model.set(event_target_value(&event));
	let on_api_key_input = move |event| form.api_key.set(event_target_value(&event));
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
				aria-describedby=label_hint_id.clone()
				prop:value=move || form.label.get()
				on:input=on_label_input
			/>
		</label>
		<p class="field-hint" id=label_hint_id>"Only to recognize the key here."</p>
		<label class="field model-key-provider" for=provider_id>
			<span>"Provider"</span>
			<select
				id=provider_id.clone()
				name="provider"
				prop:value=move || selected_provider.get().as_str()
				on:change=on_provider_change
			>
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
			<ChevronIcon />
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
							prop:value=move || form.base_url.get()
							on:input=on_base_url_input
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
				autocapitalize="off"
				spellcheck="false"
				placeholder=move || format!("e.g. {}", selected_provider.get().model_placeholder())
				prop:value=move || form.model.get()
				on:input=on_model_input
			/>
		</label>
		<label class="field" for=api_key_id>
			<span>"API key"</span>
			<input
				id=api_key_id.clone()
				type="password"
				name="api_key"
				required
				minlength=12
				autocomplete="off"
				aria-describedby=api_key_hint_id.clone()
				prop:value=move || form.api_key.get()
				on:input=on_api_key_input
			/>
		</label>
		<p class="field-hint" id=api_key_hint_id>
			"Encrypted when you save. It can't be shown again, so keep your own copy."
		</p>
		<SubmitButton
			class=submit_class
			label=submit_label
			pending_label="Saving…"
			subject=submit_subject
			pending=pending
		/>
	}
}

/// A failed check's message, or nothing while it hasn't failed.
fn test_failure(outcome: Option<Result<ModelKeyTestResult, ServerFnError>>) -> Option<String> {
	match outcome? {
		Ok(result) if result.ok => None,
		Ok(result) => Some(result.message),
		Err(error) => Some(action_error(&error)),
	}
}

/// "Test" button that sends one tiny request through the server proxy and shows
/// whether the key worked or why it didn't.
#[component]
pub fn ModelKeyTestButton(
	key_id: i32,
	/// Spoken after "Test", since every key has the same button.
	subject: String,
) -> impl IntoView {
	let test_action = ServerAction::<TestModelKey>::new();
	let value = test_action.value();
	let passed = Signal::derive(move || {
		value
			.with(|outcome| matches!(outcome, Some(Ok(result)) if result.ok))
			.then(|| "This key works. The provider answered.".to_owned())
	});

	view! {
		<leptos::form::ActionForm action=test_action>
			<input type="hidden" name="key_id" value=key_id />
			<SubmitButton
				class="button button-quiet button-compact"
				label="Test"
				pending_label="Testing…"
				subject=subject
				pending=test_action.pending()
			/>
		</leptos::form::ActionForm>
		<div class="model-key-result">
			<Notice message=passed />
			{move || {
				test_failure(value.get())
					.map(|message| view! { <p role="alert" class="form-error">{message}</p> })
			}}
		</div>
	}
}

/// The signed-in user's keys. Rows are keyed, so an open confirmation or a
/// test's outcome never passes to another key's row.
#[component]
fn UserModelKeyList(
	#[prop(into)] keys: Signal<Option<Result<Vec<ModelKeySummary>, ServerFnError>>>,
	delete: ServerAction<DeleteUserModelKey>,
) -> impl IntoView {
	let rows = move || keys.get().and_then(Result::ok).unwrap_or_default();
	let message = move || {
		match keys.get()? {
			Ok(keys) if keys.is_empty() => {
				Some(
					view! {
						<p class="project-empty">
							"No keys saved yet. Keys you add here appear as choices for each repository in "
							<a class="text-link-inline" href="/dashboard">"Repositories and keys"</a> "."
						</p>
					}
					.into_any(),
				)
			}
			Ok(_) => None,
			Err(_) => {
				Some(
					view! {
						<p class="form-error" role="alert">
							"Your AI model keys couldn't be loaded. Sign in or reload to try again."
						</p>
					}
					.into_any(),
				)
			}
		}
	};

	view! {
		{message}
		<ul
			class="repository-list model-key-list"
			aria-label="Saved AI model keys"
			hidden=move || rows().is_empty()
		>
			<For
				each=rows
				key=|key| key.id
				children=move |key| view! { <UserModelKeyRow key=key delete=delete /> }
			/>
		</ul>
	}
}

/// The repositories linked to the signed-in user's keys, keyed like the keys.
#[component]
fn UserModelKeyLinkList(
	#[prop(into)] links: Signal<Option<Result<Vec<UserModelKeyLink>, ServerFnError>>>,
	unlink: ServerAction<RemoveUserModelKeyLink>,
) -> impl IntoView {
	let rows = move || links.get().and_then(Result::ok).unwrap_or_default();
	let message = move || {
		match links.get()? {
			Ok(links) if links.is_empty() => {
				Some(
					view! {
						<p class="project-empty">
							"No repositories use your keys yet. Choose a key for a personal repository in "
							<a class="text-link-inline" href="/dashboard">"Repositories and keys"</a> "."
						</p>
					}
					.into_any(),
				)
			}
			Ok(_) => None,
			// Not an alert: the key list above already raises one.
			Err(_) => {
				Some(
					view! {
						<p class="project-empty">
							"Your linked repositories couldn't be loaded. Sign in or reload to try again."
						</p>
					}
					.into_any(),
				)
			}
		}
	};

	view! {
		{message}
		<ul
			class="repository-list model-key-list"
			aria-label="Linked repositories"
			hidden=move || rows().is_empty()
		>
			<For
				each=rows
				key=|link| (link.repository_id, link.model_key_id)
				children=move |link| view! { <UserModelKeyLinkRow link=link unlink=unlink /> }
			/>
		</ul>
	}
}

#[component]
fn UserModelKeyLinkRow(
	link: UserModelKeyLink,
	unlink: ServerAction<RemoveUserModelKeyLink>,
) -> impl IntoView {
	let subject = format!("link for {}", link.repository_full_name);
	let confirm_copy = if link.inactive {
		format!(
			"Removes this inactive link for {}. The key stays saved.",
			link.repository_full_name,
		)
	} else {
		format!(
			"CI in {} stops using {}. The key stays saved.",
			link.repository_full_name, link.model_key_label,
		)
	};

	view! {
		<li>
			<div>
				<h4>{link.repository_full_name.clone()}</h4>
				<p>
					{link.model_key_label.clone()} " · " <KeyHint hint=link.model_key_hint />
					{link.inactive.then(|| view! {
						" · "
						<span class="model-key-inactive">
							"Inactive (personal keys only apply to personal repositories)"
						</span>
					})}
				</p>
			</div>
			<ConfirmAction label="Remove" subject=subject>
				<leptos::form::ActionForm action=unlink attr:class="project-form">
					<input type="hidden" name="repository_id" value=link.repository_id />
					<p>{confirm_copy}</p>
					<SubmitButton
						class="button button-danger"
						label="Remove this link"
						pending_label="Removing…"
						subject=format!("for {}", link.repository_full_name)
						pending=unlink.pending()
					/>
				</leptos::form::ActionForm>
			</ConfirmAction>
		</li>
	}
}

/// Account page section: "AI model keys".
#[component]
pub fn UserModelKeysSection() -> impl IntoView {
	let create = ServerAction::<CreateUserModelKey>::new();
	let delete = ServerAction::<DeleteUserModelKey>::new();
	let unlink = ServerAction::<RemoveUserModelKeyLink>::new();
	let form_state = ModelKeyFormState::new();
	let keys_notice = RwSignal::new(None);
	let links_notice = RwSignal::new(None);
	let keys_title = NodeRef::<html::H3>::new();
	let links_title = NodeRef::<html::H3>::new();
	let add_panel = NodeRef::<html::Details>::new();
	let add_failed = failed(&create.value());
	// The control that had focus goes away with its row or panel, so each
	// success hands focus to the heading above the list it changed.
	// patch-coverage:ignore-start -- Leptos effects execute on client hydration.
	Effect::new(move |_| {
		let outcome = create.value().get();
		if clear_form_on_success(form_state, outcome.as_ref()) {
			keys_notice.set(
				outcome
					.and_then(Result::ok)
					.map(|key| format!("Saved {}.", key.label)),
			);
			close_panel(add_panel);
			focus_element(keys_title);
		}
	});
	Effect::new(move |_| {
		if matches!(delete.value().get(), Some(Ok(()))) {
			keys_notice.set(Some("Key deleted.".to_owned()));
			focus_element(keys_title);
		}
	});
	Effect::new(move |_| {
		if matches!(unlink.value().get(), Some(Ok(()))) {
			links_notice.set(Some("Link removed.".to_owned()));
			focus_element(links_title);
		}
	});
	// patch-coverage:ignore-end
	let keys = Resource::new_blocking(
		move || (create.version().get(), delete.version().get()),
		|_| list_user_model_keys(),
	);
	let links = Resource::new_blocking(
		move || (delete.version().get(), unlink.version().get()),
		|_| list_user_model_key_links(),
	);

	view! {
		<section class="repository-section model-keys" id="ai-models" aria-labelledby="ai-models-title">
			<div class="repository-heading">
				<h2 id="ai-models-title">"AI model keys"</h2>
				<p>
					"GitHub Actions use these keys to decide which CI jobs to run. Personal keys apply to your personal repositories; organization repositories use their organization's key. monochange encrypts your key, sends it only to the provider you choose, and never shows it again."
				</p>
			</div>
			<h3 id="saved-keys-title" tabindex="-1" node_ref=keys_title>"Saved keys"</h3>
			<Notice message=keys_notice />
			{action_failure(delete.value())}
			<Transition fallback=|| view! { <p role="status" class="project-empty">"Loading AI model keys…"</p> }>
				<UserModelKeyList keys=Signal::derive(move || keys.get()) delete=delete />
			</Transition>
			<details class="project-form-panel" open=add_failed node_ref=add_panel>
				<summary class="button button-quiet button-compact">"Add AI model key"<ChevronIcon /></summary>
				<leptos::form::ActionForm action=create attr:class="project-form">
					<ModelKeyFormFields
						id_prefix="user-model-key"
						submit_label="Save key"
						pending=create.pending()
						form=form_state
					/>
					{action_failure(create.value())}
				</leptos::form::ActionForm>
			</details>
			<h3 id="linked-repositories" tabindex="-1" node_ref=links_title>"Linked repositories"</h3>
			<Notice message=links_notice />
			{action_failure(unlink.value())}
			<Transition fallback=|| view! { <p role="status" class="project-empty">"Loading linked repositories…"</p> }>
				<UserModelKeyLinkList links=Signal::derive(move || links.get()) unlink=unlink />
			</Transition>
			<p class="model-key-manage-link"><a class="text-link" href="/dashboard">"Choose keys for your repositories in Repositories and keys"<span aria-hidden="true">" →"</span></a></p>
		</section>
	}
}

#[component]
fn UserModelKeyRow(
	key: ModelKeySummary,
	delete: ServerAction<DeleteUserModelKey>,
) -> impl IntoView {
	let key_id = key.id;
	let subject = key_subject(&key);

	view! {
		<li>
			<div>
				<h4>{key.label.clone()}</h4>
				<KeyMeta key=key />
			</div>
			<ModelKeyTestButton key_id=key_id subject=subject.clone() />
			<ConfirmAction label="Delete" subject=subject.clone()>
				<leptos::form::ActionForm action=delete attr:class="project-form">
					<input type="hidden" name="key_id" value=key_id />
					<p>
						"Deleting this key unlinks it from every repository that uses it, and it can't be restored. It stays valid with its provider until you revoke it there."
					</p>
					<SubmitButton
						class="button button-danger"
						label="Delete this key"
						pending_label="Deleting…"
						subject=subject
						pending=delete.pending()
					/>
				</leptos::form::ActionForm>
			</ConfirmAction>
		</li>
	}
}

#[component]
fn OrganizationModelKeyRow(
	key: ModelKeySummary,
	organization: String,
	remove: ServerAction<DeleteOrganizationModelKey>,
) -> impl IntoView {
	let key_id = key.id;
	let subject = key_subject(&key);

	view! {
		<li>
			<div>
				<h3>{key.label.clone()}</h3>
				<KeyMeta key=key />
			</div>
			<ModelKeyTestButton key_id=key_id subject=subject.clone() />
			<ConfirmAction label="Remove" subject=subject>
				<leptos::form::ActionForm action=remove attr:class="project-form">
					<input type="hidden" name="organization" value=organization />
					<p>
						"Removing this key can't be undone. Organization repositories won't get AI decisions until you add a new organization key."
					</p>
					<SubmitButton
						class="button button-danger"
						label="Remove organization key"
						pending_label="Removing…"
						pending=remove.pending()
					/>
				</leptos::form::ActionForm>
			</ConfirmAction>
		</li>
	}
}

/// The organization's key, if it has one. A replacement is a new row.
#[component]
fn OrganizationModelKeyCard(
	#[prop(into)] current: Signal<Option<Result<Option<ModelKeySummary>, ServerFnError>>>,
	organization: String,
	remove: ServerAction<DeleteOrganizationModelKey>,
) -> impl IntoView {
	let organization = StoredValue::new(organization);
	let row = move || current.get().and_then(Result::ok).flatten();
	let message = move || {
		match current.get()? {
			Ok(Some(_)) => None,
			Ok(None) => {
				Some(
					view! {
						<p class="project-empty">
							"No organization key. Add one here to enable AI CI decisions for this organization's repositories."
						</p>
					}
					.into_any(),
				)
			}
			Err(error) => {
				Some(
					view! { <p class="form-error" role="alert">{action_error(&error)}</p> }
						.into_any(),
				)
			}
		}
	};

	view! {
		{message}
		<ul
			class="repository-list model-key-list"
			aria-label="Organization AI model key"
			hidden=move || row().is_none()
		>
			<For
				each=row
				key=|key| (key.id, key.updated_at.clone())
				children=move |key| {
					view! {
						<OrganizationModelKeyRow
							key=key
							organization=organization.get_value()
							remove=remove
						/>
					}
				}
			/>
		</ul>
	}
}

/// How the save form presents itself: adding a first key is plain, replacing a
/// stored one is destructive and says so.
struct OrganizationKeyFormCopy {
	toggle: &'static str,
	warning: Option<&'static str>,
	submit: &'static str,
	submit_class: &'static str,
}

impl OrganizationKeyFormCopy {
	fn new(current: &Result<Option<ModelKeySummary>, ServerFnError>) -> Self {
		match current {
			Ok(None) => {
				Self {
					toggle: "Add organization key",
					warning: None,
					submit: "Save organization key",
					submit_class: "button button-brand",
				}
			}
			Ok(Some(_)) => {
				Self {
					toggle: "Replace key",
					warning: Some(
						"The current key is deleted as soon as you save, and can't be restored.",
					),
					submit: "Replace organization key",
					submit_class: "button button-danger",
				}
			}
			Err(_) => {
				Self {
					toggle: "Set or replace key",
					warning: Some(
						"If a key is already saved, it's deleted as soon as you save, and can't be restored.",
					),
					submit: "Save organization key",
					submit_class: "button button-danger",
				}
			}
		}
	}
}

#[component]
fn OrganizationModelKeyForm(
	copy: OrganizationKeyFormCopy,
	organization: String,
	save: ServerAction<SetOrganizationModelKey>,
	form: ModelKeyFormState,
	/// The form's disclosure, so its owner can fold it away.
	panel: NodeRef<html::Details>,
) -> impl IntoView {
	let toggle_class = if copy.warning.is_some() {
		"button button-quiet"
	} else {
		"button button-brand"
	};

	view! {
		<details class="project-form-panel" open=failed(&save.value()) node_ref=panel>
			<summary class=toggle_class>{copy.toggle}</summary>
			<leptos::form::ActionForm action=save attr:class="project-form">
				<input type="hidden" name="organization" value=organization />
				{copy.warning.map(|warning| view! { <p class="model-key-warning">{warning}</p> })}
				<ModelKeyFormFields
					id_prefix="org-model-key"
					submit_label=copy.submit
					submit_class=copy.submit_class
					pending=save.pending()
					form=form
				/>
				{action_failure(save.value())}
			</leptos::form::ActionForm>
		</details>
	}
}

/// Organization settings section: one active AI model key for the organization.
#[component]
pub fn OrganizationModelKeySection(organization: String) -> impl IntoView {
	let save = ServerAction::<SetOrganizationModelKey>::new();
	let remove = ServerAction::<DeleteOrganizationModelKey>::new();
	let form_state = ModelKeyFormState::new();
	let notice = RwSignal::new(None);
	let title = NodeRef::<html::H2>::new();
	let panel = NodeRef::<html::Details>::new();
	// Either success rebuilds the card and the form, so the heading takes focus.
	// patch-coverage:ignore-start -- Leptos effects execute on client hydration.
	Effect::new(move |_| {
		let outcome = save.value().get();
		if clear_form_on_success(form_state, outcome.as_ref()) {
			notice.set(
				outcome
					.and_then(Result::ok)
					.map(|key| format!("Saved {}.", key.label)),
			);
			close_panel(panel);
			focus_element(title);
		}
	});
	Effect::new(move |_| {
		if matches!(remove.value().get(), Some(Ok(()))) {
			notice.set(Some("Organization key removed.".to_owned()));
			close_panel(panel);
			focus_element(title);
		}
	});
	// patch-coverage:ignore-end
	let introduction = format!(
		"GitHub Actions can ask an AI model which CI jobs to run. This key covers every {organization} repository; personal model keys only apply to personal repositories. monochange encrypts it, sends it only to the provider you choose, and never shows it again.",
	);
	let login = StoredValue::new(organization);
	let current_key = Resource::new(
		move || {
			(
				login.get_value(),
				save.version().get(),
				remove.version().get(),
			)
		},
		|(org, ..)| get_organization_model_key(org),
	);

	view! {
		<section class="repository-section model-keys" id="ai-model" aria-labelledby="org-ai-model-title">
			<div class="repository-heading">
				<h2 id="org-ai-model-title" tabindex="-1" node_ref=title>"AI model for CI"</h2>
				<p>{introduction}</p>
			</div>
			<Notice message=notice />
			{action_failure(remove.value())}
			<Transition fallback=|| view! { <p role="status" class="project-empty">"Loading organization AI model key…"</p> }>
				<OrganizationModelKeyCard
					current=Signal::derive(move || current_key.get())
					organization=login.get_value()
					remove=remove
				/>
				{move || {
					current_key.get().map(|result| {
						view! {
							<OrganizationModelKeyForm
								copy=OrganizationKeyFormCopy::new(&result)
								organization=login.get_value()
								save=save
								form=form_state
								panel=panel
							/>
						}
					})
				}}
			</Transition>
		</section>
	}
}

fn format_key_option_label(key: &ModelKeySummary) -> String {
	// The hint tells keys apart, so it comes before the provider, which is
	// left out when the label already names it.
	let provider = key.provider.display_name();
	if key.label.to_lowercase().contains(&provider.to_lowercase()) {
		format!("{} (ends {})", key.label, key.key_hint)
	} else {
		format!("{} ({provider}, ends {})", key.label, key.key_hint)
	}
}

/// Lets a page that lists repository key choices reload them after a row
/// adds a key, then announce the change and return focus to that row.
#[derive(Clone, Copy)]
pub struct ModelKeysChanged {
	/// Bumped after each save; the page's key resource tracks it.
	pub version: RwSignal<usize>,
	/// What the page's status region announces.
	pub message: RwSignal<Option<String>>,
	/// The id of the control to focus once the rows render again.
	pub focus: RwSignal<Option<String>>,
	/// The repository whose row just got a new key, so it can say "Saved".
	pub linked: RwSignal<Option<i32>>,
}

impl ModelKeysChanged {
	pub fn new() -> Self {
		Self {
			version: RwSignal::new(0),
			message: RwSignal::new(None),
			focus: RwSignal::new(None),
			linked: RwSignal::new(None),
		}
	}
}

impl Default for ModelKeysChanged {
	fn default() -> Self {
		Self::new()
	}
}

/// Focuses the element with `id` once the next frame has rendered it.
pub fn focus_after_render(id: String) {
	// The element only exists in a hydrated browser.
	#[cfg(target_arch = "wasm32")]
	let _ = request_animation_frame(move || {
		use leptos::wasm_bindgen::JsCast;

		if let Some(element) = document().get_element_by_id(&id) {
			let _ = element.unchecked_ref::<web_sys::HtmlElement>().focus();
		}
	});
	#[cfg(not(target_arch = "wasm32"))]
	drop(id);
}

/// Adds a personal key from a repository row and uses it for that
/// repository, so choosing a key never needs a trip to `/account`.
#[component]
fn InlineModelKeyForm(
	repository_id: i32,
	repository_name: String,
	/// The visible trigger text: "Add AI model key" or "Add another key".
	summary: &'static str,
) -> impl IntoView {
	let create = ServerAction::<CreateAndLinkUserModelKey>::new();
	let form_state = ModelKeyFormState::new();
	let changed = use_context::<ModelKeysChanged>();
	let id_prefix = format!("repo-{repository_id}-model-key");
	let name = repository_name.clone();
	// patch-coverage:ignore-start -- Leptos effects execute on client hydration.
	Effect::new(move |_| {
		if let (Some(Ok(key)), Some(changed)) = (create.value().get(), changed) {
			changed.message.set(Some(format!(
				"Saved {} and using it for {name}.",
				key.label
			)));
			changed
				.focus
				.set(Some(format!("repo-model-key-{repository_id}")));
			changed.linked.set(Some(repository_id));
			changed.version.update(|count| *count += 1);
		}
	});
	// patch-coverage:ignore-end

	view! {
		<details class="repo-model-add" open=failed(&create.value())>
			<summary class="button button-quiet button-compact">{summary}<span class="sr-only">{format!(" for {repository_name}")}</span><ChevronIcon /></summary>
			<leptos::form::ActionForm action=create attr:class="project-form">
				<input type="hidden" name="repository_id" value=repository_id />
				<p class="repo-model-add-caption">{format!("New key for {repository_name}")}</p>
				<p class="form-note">"The key is saved to your account, so your other personal repositories can use it too."</p>
				<ModelKeyFormFields
					id_prefix=id_prefix
					submit_label="Save and use key"
					submit_subject=format!("for {repository_name}")
					pending=create.pending()
					form=form_state
				/>
				{action_failure(create.value())}
			</leptos::form::ActionForm>
		</details>
	}
}

/// Dashboard repository row control:
/// - Personal (`User`) repositories show the user's personal key selector (or
///   a link to `/account#ai-models` when they have no saved keys).
/// - Organization repositories show only the organization key state, with no
///   personal selector.
/// - Repositories with an unknown/unverified account type show a short
///   explanation with no selector.
#[component]
pub fn RepositoryModelLinkControl(
	repository_id: i32,
	repository_name: String,
	keys: Vec<ModelKeySummary>,
	status: Option<RepositoryModelLinkStatus>,
) -> impl IntoView {
	let scope = status
		.as_ref()
		.map_or(RepositoryModelKeyScope::Unknown, |entry| entry.scope);
	match scope {
		RepositoryModelKeyScope::Organization => {
			let using_organization_key = status
				.as_ref()
				.is_some_and(|entry| entry.using_organization_key);
			let (class_name, label) = if using_organization_key {
				("repo-model-link model-key-source", "Using organization key")
			} else {
				(
					"repo-model-link model-key-source model-key-source-empty",
					"No organization key",
				)
			};
			return view! {
				<p class=class_name>
					<span class="sr-only">{format!("AI model key for {repository_name}: ")}</span>
					{label}
				</p>
			}
			.into_any();
		}
		RepositoryModelKeyScope::Unknown => {
			return view! {
				<p class="repo-model-link model-key-source model-key-source-empty">
					<span class="sr-only">{format!("AI model key for {repository_name}: ")}</span>
					"Account type unverified. Refresh Repositories and keys or reinstall the app."
				</p>
			}
			.into_any();
		}
		RepositoryModelKeyScope::User => {}
	}

	if keys.is_empty() {
		return view! { <InlineModelKeyForm repository_id=repository_id repository_name=repository_name summary="Add AI model key" /> }.into_any();
	}

	let link_action = ServerAction::<SetRepositoryModelLink>::new();
	let pending = link_action.pending();
	let value = link_action.value();
	// patch-coverage:ignore-start -- browser change handlers run after WASM hydration.
	let changed = use_context::<ModelKeysChanged>();
	let just_linked = RwSignal::new(
		changed.is_some_and(|changed| changed.linked.get_untracked() == Some(repository_id)),
	);
	let on_change = move |_| {
		value.set(None);
		just_linked.set(false);
		if let Some(changed) = changed {
			changed.message.set(None);
		}
	};
	// patch-coverage:ignore-end
	let saved = Signal::derive(move || {
		value
			.with(|outcome| {
				match outcome {
					Some(Ok(())) => true,
					Some(Err(_)) => false,
					None => just_linked.get(),
				}
			})
			.then(|| "Saved".to_owned())
	});
	let initial_selected = status.and_then(|entry| entry.linked_model_key_id);
	let select_id = format!("repo-model-key-{repository_id}");
	let subject = format!("AI model key for {repository_name}");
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
					<span class="sr-only">{subject.clone()}</span>
					<select id=select_id.clone() name="model_key_id" on:change=on_change>
						<option value="" selected=initial_selected.is_none()>"No AI model key"</option>
						{options}
					</select>
					<ChevronIcon />
				</label>
				<SubmitButton
					class="button button-quiet button-compact"
					label="Save"
					pending_label="Saving…"
					subject=subject
					pending=pending
				/>
			</leptos::form::ActionForm>
			<Notice message=saved />
			{action_failure(value)}
		</div>
		<InlineModelKeyForm repository_id=repository_id repository_name=repository_name summary="Add another key" />
	}
	.into_any()
}

#[cfg(test)]
#[path = "__tests__/model_keys_tests.rs"]
mod tests;
