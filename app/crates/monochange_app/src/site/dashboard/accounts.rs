//! The dashboard's accounts, their repositories, and the AI model key that
//! each repository uses.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_projects::repository_filter::repository_count;
use monochange_projects::site::forms;
use monochange_projects::site::forms::Submit;
use monochange_projects::site::icons;
use monochange_projects::site::model_keys;
use monochange_projects::site::repositories::RepositoryList;
use monochange_projects::site::repositories::Selection;
use monochange_projects::site::repositories::filters;
use monochange_shared::DashboardModelConfig;
use monochange_shared::ModelKeySummary;
use monochange_shared::OrganizationSummary;
use monochange_shared::RepoInfo;
use monochange_shared::RepositoryModelKeyScope;
use monochange_shared::RepositoryModelLinkStatus;

use super::Answer;
use super::NEW_KEY;
use super::PATH;
use super::Workspace;
use crate::server_fns::model_keys::ModelKeyInput;
use crate::site::link;

/// The id of the part that a new key changes, since every row offers it.
const RESULTS: &str = "repository-results";
/// The id of the message that says which key was added.
const STATUS: &str = "dashboard-status";

pub(super) fn section(
	workspace: &Workspace,
	selection: &Selection,
	answer: &Answer,
) -> HtmlElement {
	let accounts = &workspace.accounts;
	let total = accounts
		.iter()
		.map(|account| account.repositories.len())
		.sum();
	let matches: usize = accounts
		.iter()
		.map(|account| selection.matches(&account.login, &account.repositories))
		.sum();
	let filtered = selection.filter.is_active();
	let count = html::p()
		.attr("aria-live", "polite")
		.child(unfiltered(
			format!("{} connected", repository_count(total)),
			filtered,
		))
		.child(matching("data-total", matches, total, filtered));
	let heading = html::div()
		.class("repository-heading")
		.child(
			html::h2()
				.id("organizations-title")
				.text("Accounts and organizations"),
		)
		.child(count);
	let added = html::p()
		.class("model-key-notice dashboard-key-status")
		.id(STATUS)
		.attr("role", "status")
		.text(added(workspace, answer).unwrap_or_default());
	let section = html::section()
		.class("repository-section")
		.id("organizations")
		.attr("aria-labelledby", "organizations-title")
		.child(added)
		.child(heading);

	if accounts.is_empty() {
		return section.child(
			html::div()
				.class("repository-empty")
				.child(html::h3().text("No repositories connected yet"))
				.child(html::p().text(
					"Connected repositories appear here, each with a choice of AI model key.",
				)),
		);
	}

	let logins: Vec<&str> = accounts.iter().map(|account| &*account.login).collect();
	let cards = accounts.iter().map(|account| {
		Card {
			account,
			keys: workspace.keys.as_ref(),
			selection,
			answer,
			only: accounts.len() == 1,
		}
		.render()
	});
	let none = html::div()
		.class("repository-empty")
		.attr("data-no-matches", "")
		.bool_attr("hidden", matches != 0)
		.child(html::h3().text("No repositories match"))
		.child(html::p().text("Try a shorter name, or look in every account."))
		.child(link(PATH, "button button-quiet", "Clear filters"));

	section
		.child(filters(PATH, &selection.filter, &logins))
		.child(
			html::div()
				.id(RESULTS)
				.child(html::ul().class("organization-list").children(cards))
				.child(none),
		)
		.child(new_key_template(selection))
}

/// What a heading says about a list that nothing narrows.
fn unfiltered(text: String, filtered: bool) -> HtmlElement {
	html::span()
		.attr("data-when", "all")
		.bool_attr("hidden", filtered)
		.text(text)
}

/// What a heading says while a filter narrows its list. The workspace script
/// finds the number by the attribute `count`.
fn matching(count: &str, matches: usize, total: usize, filtered: bool) -> HtmlElement {
	html::span()
		.attr("data-when", "filtered")
		.bool_attr("hidden", !filtered)
		.child(html::span().attr(count, "").text(matches.to_string()))
		.text(format!(" of {} match", repository_count(total)))
}

/// Says which key was just added, and for which repository.
fn added(workspace: &Workspace, answer: &Answer) -> Option<String> {
	let Answer::Added(id) = answer else {
		return None;
	};
	let config = workspace.keys.as_ref()?;
	let used = config.repository_status(*id)?.linked_model_key_id?;
	let key = config.keys.iter().find(|key| key.id == used)?;
	let repository = workspace
		.accounts
		.iter()
		.flat_map(|account| &account.repositories)
		.find(|repository| repository.id == *id)?;

	Some(format!(
		"Saved {} and using it for {}.",
		key.label, repository.github_full_name
	))
}

/// One account, which folds open to its repositories.
struct Card<'a> {
	account: &'a OrganizationSummary,
	keys: Option<&'a DashboardModelConfig>,
	selection: &'a Selection,
	answer: &'a Answer,
	/// The visitor has no other account.
	only: bool,
}

impl Card<'_> {
	fn render(&self) -> HtmlElement {
		let login = &*self.account.login;
		let repositories = &self.account.repositories;
		let matches = self.selection.matches(login, repositories);
		let answered = repositories
			.iter()
			.any(|repository| Some(repository.id) == self.answer.repository());
		let list = RepositoryList {
			path: PATH,
			login,
			repositories,
			selection: self.selection,
		};
		let toggle = html::summary()
			.class("organization-toggle")
			.text("Repositories")
			.child(html::span().class("sr-only").text(format!(" in {login}")))
			.child(icons::chevron());
		let body = html::div()
			.class("organization-body")
			.child(list.render(|repository| self.key_control(repository)))
			.child(
				link(
					&self.account.path(),
					"text-link",
					&format!("Manage {login}'s projects"),
				)
				.child(icons::arrow()),
			);

		html::li()
			.class("organization-card")
			.attr("data-account", login)
			.bool_attr("hidden", matches == 0)
			.child(self.summary(matches))
			.child(
				html::details()
					.class("organization-details")
					.id(format!("account-{login}"))
					.bool_attr(
						"open",
						self.only || answered || self.selection.filter.is_active(),
					)
					.child(toggle)
					.child(body),
			)
	}

	fn summary(&self, matches: usize) -> HtmlElement {
		let account = self.account;
		let total = account.repositories.len();
		let filtered = self.selection.filter.is_active();
		let kind = if account.personal {
			"Personal account"
		} else {
			"Organization"
		};
		let projects = match account.projects.len() {
			1 => "1 project".to_owned(),
			count => format!("{count} projects"),
		};
		let about = html::p()
			.class("meta-row")
			.child(html::span().text(kind))
			.child(unfiltered(repository_count(total), filtered))
			.child(unfiltered(projects, filtered))
			.child(matching("data-count", matches, total, filtered));

		html::div()
			.class("organization-summary")
			.child(avatar(&account.login, account.avatar_url.as_deref()))
			.child(
				html::div()
					.child(html::h3().text(&*account.login))
					.child(about),
			)
	}

	/// Which key `repository` uses, and how to change it. Only a personal
	/// repository can use a personal key.
	fn key_control(&self, repository: &RepoInfo) -> HtmlNode {
		let Some(config) = self.keys else {
			return HtmlNode::fragment([]);
		};
		let status = config.repository_status(repository.id);
		let source = |class: &str, text: &str| {
			html::p()
				.class("repo-model-link model-key-source")
				.class(class)
				.child(html::span().class("sr-only").text(format!(
					"AI model key for {}: ",
					repository.github_full_name
				)))
				.text(text)
				.into()
		};

		match status.map_or(RepositoryModelKeyScope::Unknown, |status| status.scope) {
			RepositoryModelKeyScope::Organization => {
				if status.is_some_and(|status| status.using_organization_key) {
					source("", "Using organization key")
				} else {
					source("model-key-source-empty", "No organization key")
				}
			}
			RepositoryModelKeyScope::Unknown => {
				source(
					"model-key-source-empty",
					"Account type unverified. Refresh Repositories and keys or reinstall the app.",
				)
			}
			RepositoryModelKeyScope::User if config.keys.is_empty() => {
				self.new_key(repository, "Add AI model key").into()
			}
			RepositoryModelKeyScope::User => {
				HtmlNode::fragment([
					self.key_choice(repository, &config.keys, status).into(),
					self.new_key(repository, "Add another key").into(),
				])
			}
		}
	}

	fn key_choice(
		&self,
		repository: &RepoInfo,
		keys: &[ModelKeySummary],
		status: Option<&RepositoryModelLinkStatus>,
	) -> HtmlElement {
		let id = repository.id;
		let menu = format!("repo-model-key-{id}");
		let subject = format!("AI model key for {}", repository.github_full_name);
		let used = status.and_then(|status| status.linked_model_key_id);
		let choices = keys.iter().map(|key| {
			html::option()
				.attr("value", key.id.to_string())
				.bool_attr("selected", used == Some(key.id))
				.text(model_keys::option_label(key))
		});
		let choice = html::select()
			.id(&*menu)
			.attr("name", "model_key_id")
			.bool_attr(
				"autofocus",
				matches!(self.answer, Answer::Added(added) if *added == id),
			)
			.child(
				html::option()
					.attr("value", "")
					.bool_attr("selected", used.is_none())
					.text("No AI model key"),
			)
			.children(choices);
		let action = self.selection.href(&format!("/repositories/{id}/key"), &[]);
		let form = forms::post(action, &format!("repository-{id} {STATUS}"))
			.class("repo-model-link-form")
			.child(
				html::label()
					.attr("for", menu)
					.child(html::span().class("sr-only").text(&*subject))
					.child(choice)
					.child(icons::chevron()),
			)
			.child(forms::submit(Submit {
				class: "button button-quiet button-compact",
				label: "Save",
				pending: "Saving…",
				subject: &subject,
			}));
		let saved = matches!(
			self.answer,
			Answer::Saved(saved) | Answer::Added(saved) if *saved == id
		);
		let failure = match self.answer {
			Answer::NotSaved(refused, failure) if *refused == id => Some(&**failure),
			_ => None,
		};

		html::div()
			.class("repo-model-link")
			.child(form)
			.child(forms::notice(saved.then_some("Saved")))
			.child(forms::failure(failure))
	}

	/// Folds open to a form that adds a key for `repository`. A list can be
	/// long, so only the row whose form is open holds one: the workspace
	/// script copies it from [`new_key_template`], and the link loads it.
	fn new_key(&self, repository: &RepoInfo, label: &str) -> HtmlElement {
		let id = repository.id.to_string();
		let name = &*repository.github_full_name;
		let toggle = html::summary()
			.class("button button-quiet button-compact")
			.text(label)
			.child(html::span().class("sr-only").text(format!(" for {name}")))
			.child(icons::chevron());
		let panel = html::details()
			.class("repo-model-add")
			.attr("data-new-key", &*id)
			.attr("data-repository", name)
			.child(toggle);

		match self.answer {
			Answer::NewKey {
				repository: open,
				draft,
				failure,
			} if *open == repository.id => {
				panel.bool_attr("open", true).child(new_key_form(
					self.selection,
					&id,
					name,
					draft,
					failure.as_deref(),
				))
			}
			_ => {
				let page = self.selection.href(PATH, &[(NEW_KEY, &id)]);

				panel.child(
					html::p().child(
						link(
							&format!("{page}#repository-{id}"),
							"text-link",
							"Open the form for a new key",
						)
						.child(html::span().class("sr-only").text(format!(" for {name}"))),
					),
				)
			}
		}
	}
}

/// Adds a key to the visitor's account, and uses it for one repository.
fn new_key_form(
	selection: &Selection,
	id: &str,
	name: &str,
	draft: &ModelKeyInput,
	failure: Option<&str>,
) -> HtmlElement {
	let action = selection.href(&format!("/repositories/{id}/keys"), &[]);
	let submit = forms::submit(Submit {
		class: "button button-brand",
		label: "Save and use key",
		pending: "Saving…",
		subject: &format!("for {name}"),
	});

	forms::post(action, &format!("{STATUS} {RESULTS}"))
		.class("project-form")
		.child(
			html::p()
				.class("repo-model-add-caption")
				.text(format!("New key for {name}")),
		)
		.child(html::p().class("form-note").text(
			"The key is saved to your account, so your other personal repositories can use it too.",
		))
		.child(model_keys::fields(
			&format!("repo-{id}-model-key"),
			draft,
			submit,
		))
		.child(forms::failure(failure))
}

/// The form for any repository. The workspace script fills in `{id}` and
/// `{name}` as a row opens.
fn new_key_template(selection: &Selection) -> HtmlElement {
	HtmlElement::new("template")
		.id("new-key-form")
		.child(new_key_form(
			selection,
			"{id}",
			"{name}",
			&ModelKeyInput::default(),
			None,
		))
}

/// The account's avatar, or its initial when GitHub hasn't sent one.
fn avatar(login: &str, url: Option<&str>) -> HtmlElement {
	if let Some(url) = url {
		return html::img()
			.class("organization-avatar")
			.attr("src", url)
			.attr("alt", "")
			.attr("width", "48")
			.attr("height", "48");
	}

	let initial = login
		.chars()
		.next()
		.map_or('?', |character| character.to_ascii_uppercase());

	html::span()
		.class("organization-avatar")
		.attr("title", login)
		.attr("aria-hidden", "true")
		.text(initial.to_string())
}
