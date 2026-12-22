//! The account page's AI model keys: the saved keys, a form that adds one, and
//! the repositories that use them.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_projects::server_fns::Refusal;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use monochange_projects::site::model_keys;
use monochange_shared::ModelKeySummary;
use monochange_shared::UserModelKeyLink;

use super::Answer;
use super::Place;
use crate::site::link;

/// The id of the section, which its forms renew.
const SECTION: &str = "ai-models";

type Loaded<T> = Result<Vec<T>, Refusal>;

pub(super) fn section(
	keys: &Loaded<ModelKeySummary>,
	links: &Loaded<UserModelKeyLink>,
	answer: &Answer,
) -> HtmlElement {
	let introduction = html::div()
		.class("repository-heading")
		.child(html::h2().id("ai-models-title").text("AI model keys"))
		.child(html::p().text("GitHub Actions use these keys to decide which CI jobs to run. Personal keys apply to your personal repositories; organization repositories use their organization's key. monochange encrypts your key, sends it only to the provider you choose, and never shows it again."));
	let choose = html::p().class("model-key-manage-link").child(
		link(
			"/dashboard",
			"text-link",
			"Choose keys for your repositories in Repositories and keys",
		)
		.child(html::span().attr("aria-hidden", "true").text(" →")),
	);

	html::section()
		.class("repository-section model-keys")
		.id(SECTION)
		.attr("aria-labelledby", "ai-models-title")
		.child(introduction)
		.children(outcome_heading(
			"saved-keys-title",
			"Saved keys",
			Place::SavedKeys,
			answer,
		))
		.child(key_list(keys, answer))
		.child(new_key(answer))
		.children(outcome_heading(
			"linked-repositories",
			"Linked repositories",
			Place::LinkedRepositories,
			answer,
		))
		.child(link_list(links))
		.child(choose)
}

/// The heading of a list, then what a form did to that list. The control that
/// had focus goes away with its row, so the heading takes over.
fn outcome_heading(id: &str, text: &str, place: Place, answer: &Answer) -> [HtmlNode; 3] {
	let heading = html::h3()
		.id(id)
		.attr("tabindex", "-1")
		.bool_attr("autofocus", answer.success(place).is_some())
		.text(text);

	[
		heading.into(),
		forms::notice(answer.success(place)).into(),
		forms::failure(answer.failure(place)),
	]
}

/// A list's rows, or what to say when it has none. `alert` raises the failure
/// as one.
fn list<T>(
	items: &Loaded<T>,
	label: &str,
	row: impl Fn(&T) -> HtmlElement,
	empty: HtmlElement,
	failed: HtmlElement,
) -> HtmlElement {
	match items {
		Ok(items) if items.is_empty() => empty,
		Ok(items) => {
			html::ul()
				.class("repository-list model-key-list")
				.attr("aria-label", label)
				.children(items.iter().map(row))
		}
		Err(_) => failed,
	}
}

/// A sentence for an empty list that ends with a link to the dashboard.
fn empty(text: &str) -> HtmlElement {
	html::p()
		.class("project-empty")
		.text(text)
		.child(link(
			"/dashboard",
			"text-link-inline",
			"Repositories and keys",
		))
		.text(".")
}

fn key_list(keys: &Loaded<ModelKeySummary>, answer: &Answer) -> HtmlElement {
	list(
		keys,
		"Saved AI model keys",
		|key| key_row(key, answer),
		empty("No keys saved yet. Keys you add here appear as choices for each repository in "),
		html::p()
			.class("form-error")
			.attr("role", "alert")
			.text("Your AI model keys couldn't be loaded. Sign in or reload to try again."),
	)
}

fn key_row(key: &ModelKeySummary, answer: &Answer) -> HtmlElement {
	let part = format!("model-key-{}", key.id);
	let action = |name: &str| format!("/account/keys/{}/{name}", key.id);
	let subject = monochange_projects::components::model_keys::key_subject(key);
	let delete = forms::post(action("delete"), SECTION)
		.class("project-form")
		.child(html::p().text("Deleting this key unlinks it from every repository that uses it, and it can't be restored. It stays valid with its provider until you revoke it there."))
		.child(forms::submit(Submit {
			class: "button button-danger",
			label: "Delete this key",
			pending: "Deleting…",
			subject: &subject,
		}));

	html::li()
		.id(&*part)
		.child(
			html::div()
				.child(html::h4().text(&*key.label))
				.child(model_keys::meta(key)),
		)
		.child(model_keys::test(
			key,
			action("test"),
			&part,
			answer.at(Place::Key(key.id)),
		))
		.child(forms::confirm("Delete", &subject, delete))
}

fn new_key(answer: &Answer) -> HtmlElement {
	let failure = answer.failure(Place::NewKey);
	let submit = forms::submit(Submit {
		class: "button button-brand",
		label: "Save key",
		pending: "Saving…",
		subject: "",
	});
	let form = forms::post("/account/keys", SECTION)
		.class("project-form")
		.child(model_keys::fields("user-model-key", &answer.draft, submit))
		.child(forms::failure(failure));

	html::details()
		.class("project-form-panel")
		.bool_attr("open", failure.is_some())
		.child(
			html::summary()
				.class("button button-quiet button-compact")
				.text("Add AI model key")
				.child(icons::chevron()),
		)
		.child(form)
}

fn link_list(links: &Loaded<UserModelKeyLink>) -> HtmlElement {
	list(
		links,
		"Linked repositories",
		link_row,
		empty("No repositories use your keys yet. Choose a key for a personal repository in "),
		// Not an alert: the key list above already raises one.
		html::p()
			.class("project-empty")
			.text("Your linked repositories couldn't be loaded. Sign in or reload to try again."),
	)
}

fn link_row(link: &UserModelKeyLink) -> HtmlElement {
	let repository = &link.repository_full_name;
	let consequence = if link.inactive {
		format!("Removes this inactive link for {repository}. The key stays saved.")
	} else {
		format!(
			"CI in {repository} stops using {}. The key stays saved.",
			link.model_key_label
		)
	};
	let mut about = html::p()
		.text(format!("{} · ", link.model_key_label))
		.child(model_keys::hint(&link.model_key_hint));

	if link.inactive {
		about = about.text(" · ").child(
			html::span()
				.class("model-key-inactive")
				.text("Inactive (personal keys only apply to personal repositories)"),
		);
	}

	let remove = forms::post(
		format!("/account/links/{}/delete", link.repository_id),
		SECTION,
	)
	.class("project-form")
	.child(html::p().text(consequence))
	.child(forms::submit(Submit {
		class: "button button-danger",
		label: "Remove this link",
		pending: "Removing…",
		subject: &format!("for {repository}"),
	}));

	html::li()
		.child(
			html::div()
				.child(html::h4().text(&**repository))
				.child(about),
		)
		.child(forms::confirm(
			"Remove",
			&format!("link for {repository}"),
			remove,
		))
}
