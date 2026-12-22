//! The AI model key that covers every repository of an organization.

use leptoskit_web::HtmlElement;
use leptoskit_web::html;
use monochange_app_api::AppState;
use monochange_projects::server_fns::Refusal;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Outcome;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::model_keys as fields;
use monochange_projects::site::model_keys::key_subject;
use monochange_shared::ModelKeySummary;
use monochange_shared::organization_path;

use super::organization::Answer;
use crate::server_fns::model_keys;
use crate::server_fns::model_keys::ModelKeyInput;

/// The id of the section, which its forms renew.
pub(super) const SECTION: &str = "ai-model";
/// The id of the saved key, which testing it renews.
const KEY: &str = "organization-key";

type Current = Result<Option<ModelKeySummary>, Refusal>;

/// Asks the key's provider for one tiny answer.
pub(super) async fn probe(state: &AppState, user_id: i32, login: &str) -> Outcome {
	let key = model_keys::organization_model_key(state, user_id, login)
		.await
		.map_err(|error| error.to_string())?
		.ok_or("Organization has no active AI model key.")?;

	model_keys::test_model_key(state, user_id, key.id)
		.await
		.map_err(|error| error.to_string())
}

/// What the save form says. Adding a first key is plain; replacing a stored
/// one is destructive and says so.
struct SaveForm {
	toggle: &'static str,
	warning: Option<&'static str>,
	submit: &'static str,
}

impl SaveForm {
	fn new(current: &Current) -> Self {
		match current {
			Ok(None) => {
				Self {
					toggle: "Add organization key",
					warning: None,
					submit: "Save organization key",
				}
			}
			Ok(Some(_)) => {
				Self {
					toggle: "Replace key",
					warning: Some(
						"The current key is deleted as soon as you save, and can't be restored.",
					),
					submit: "Replace organization key",
				}
			}
			Err(_) => {
				Self {
					toggle: "Set or replace key",
					warning: Some(
						"If a key is already saved, it's deleted as soon as you save, and can't be restored.",
					),
					submit: "Save organization key",
				}
			}
		}
	}

	fn render(&self, login: &str, answer: &Answer) -> HtmlElement {
		let nothing = ModelKeyInput::default();
		let (draft, failure) = match answer {
			Answer::KeyNotSaved(draft, reason) => (draft, Some(&**reason)),
			_ => (&nothing, None),
		};
		let (toggle, submit) = if self.warning.is_some() {
			("button button-quiet", "button button-danger")
		} else {
			("button button-brand", "button button-brand")
		};
		let submit = forms::submit(Submit {
			class: submit,
			label: self.submit,
			pending: "Saving…",
			subject: "",
		});
		let warning = self
			.warning
			.map(|warning| html::p().class("model-key-warning").text(warning));
		let form = forms::post(format!("{}/key", organization_path(login)), SECTION)
			.class("project-form")
			.child_opt(warning)
			.child(fields::fields("org-model-key", draft, submit))
			.child(forms::failure(failure));

		html::details()
			.class("project-form-panel")
			.bool_attr("open", failure.is_some())
			.child(html::summary().class(toggle).text(self.toggle))
			.child(form)
	}
}

/// The organization's key, and the form that sets or replaces it.
pub(super) fn section(login: &str, current: &Current, answer: &Answer) -> HtmlElement {
	let introduction = format!(
		"GitHub Actions can ask an AI model which CI jobs to run. This key covers every {login} repository; personal model keys only apply to personal repositories. monochange encrypts it, sends it only to the provider you choose, and never shows it again.",
	);
	let notice = match (answer, current) {
		(Answer::KeySaved, Ok(Some(key))) => Some(format!("Saved {}.", key.label)),
		(Answer::KeyRemoved, _) => Some("Organization key removed.".to_owned()),
		_ => None,
	};
	let failure = match answer {
		Answer::KeyNotRemoved(reason) => Some(&**reason),
		_ => None,
	};
	let key = match current {
		Ok(Some(key)) => {
			html::ul()
				.class("repository-list model-key-list")
				.attr("aria-label", "Organization AI model key")
				.child(row(login, key, answer))
		}
		Ok(None) => {
			html::p().class("project-empty").text("No organization key. Add one here to enable AI CI decisions for this organization's repositories.")
		}
		Err(error) => {
			html::p()
				.class("form-error")
				.attr("role", "alert")
				.text(error.to_string())
		}
	};

	html::section()
		.class("repository-section model-keys")
		.id(SECTION)
		.attr("aria-labelledby", "org-ai-model-title")
		.child(
			html::div()
				.class("repository-heading")
				.child(
					// The control that had focus goes away with its row, so the
					// heading takes over.
					html::h2()
						.id("org-ai-model-title")
						.attr("tabindex", "-1")
						.bool_attr("autofocus", notice.is_some())
						.text("AI model for CI"),
				)
				.child(html::p().text(introduction)),
		)
		.child(forms::notice(notice.as_deref()))
		.child(forms::failure(failure))
		.child(key)
		.child(SaveForm::new(current).render(login, answer))
}

fn row(login: &str, key: &ModelKeySummary, answer: &Answer) -> HtmlElement {
	let action = |name: &str| format!("{}/key/{name}", organization_path(login));
	let tested = match answer {
		Answer::KeyTested(outcome) => Some(outcome),
		_ => None,
	};
	let remove = forms::post(action("delete"), SECTION)
		.class("project-form")
		.child(html::p().text("Removing this key can't be undone. Organization repositories won't get AI decisions until you add a new organization key."))
		.child(forms::submit(Submit {
			class: "button button-danger",
			label: "Remove organization key",
			pending: "Removing…",
			subject: "",
		}));

	html::li()
		.id(KEY)
		.child(
			html::div()
				.child(html::h3().text(&*key.label))
				.child(fields::meta(key)),
		)
		.child(fields::test(key, action("test"), KEY, tested))
		.child(forms::confirm("Remove", &key_subject(key), remove))
}

#[cfg(test)]
#[path = "__tests__/organization_key_tests.rs"]
mod tests;
