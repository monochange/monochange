//! Long repository lists: a name search and account filter kept in the
//! address, and pages within each list.
//!
//! A list holds every repository and hides the ones outside the current page,
//! so the workspace script can filter and turn pages without asking the server
//! again. Without the script, the filters and page links load the page anew.

use leptoskit_web::HtmlElement;
use leptoskit_web::HtmlNode;
use leptoskit_web::html;
use monochange_shared::RepoInfo;

use super::Visit;
use super::icons;
use crate::repository_filter::ORGANIZATION_KEY;
use crate::repository_filter::REPOSITORIES_PER_PAGE;
use crate::repository_filter::RepositoryFilter;
use crate::repository_filter::SEARCH_KEY;
use crate::repository_filter::count_matches;
use crate::repository_filter::matches_search;
use crate::repository_filter::repository_page;

/// The query-string key for the page of the account that is filtered on.
pub const PAGE_KEY: &str = "page";

/// What the visitor chose to see of a page's repositories.
#[derive(Clone, Debug, Default)]
pub struct Selection {
	pub filter: RepositoryFilter,
	/// From 1. It counts for the lists of the filtered account.
	pub page: usize,
}

impl Selection {
	/// The selection in the page's address.
	#[must_use]
	pub fn of(visit: &Visit) -> Self {
		Self {
			filter: RepositoryFilter::new(visit.query(SEARCH_KEY), visit.query(ORGANIZATION_KEY)),
			page: visit
				.query(PAGE_KEY)
				.and_then(|page| page.parse().ok())
				.unwrap_or(1),
		}
	}

	/// `path` with this selection, then `more`, as its query string.
	#[must_use]
	pub fn href(&self, path: &str, more: &[(&str, &str)]) -> String {
		let mut query = url::form_urlencoded::Serializer::new(String::new());

		if !self.filter.search.trim().is_empty() {
			query.append_pair(SEARCH_KEY, &self.filter.search);
		}

		if let Some(organization) = &self.filter.organization {
			query.append_pair(ORGANIZATION_KEY, organization);
		}

		if self.page > 1 {
			query.append_pair(PAGE_KEY, &self.page.to_string());
		}

		query.extend_pairs(more);

		match query.finish() {
			query if query.is_empty() => path.to_owned(),
			query => format!("{path}?{query}"),
		}
	}

	/// How many of `repositories`, all of the account `login`, it includes.
	#[must_use]
	pub fn matches(&self, login: &str, repositories: &[RepoInfo]) -> usize {
		if self.filter.includes_organization(login) {
			count_matches(repositories, &self.filter.search)
		} else {
			0
		}
	}
}

/// A name search, plus an account filter when there is more than one account.
/// `path` is the page they belong to, such as `/dashboard`.
#[must_use]
pub fn filters(path: &str, filter: &RepositoryFilter, accounts: &[&str]) -> HtmlElement {
	let spoken = |text: &str| html::span().class("sr-only").text(text);
	let search = html::label()
		.class("filter-search")
		.child(spoken("Search repositories by name"))
		.child(icons::search())
		.child(
			html::input()
				.attr("type", "search")
				.attr("name", SEARCH_KEY)
				.attr("placeholder", "Search repositories")
				.attr("autocomplete", "off")
				.attr("spellcheck", "false")
				.attr("value", &*filter.search),
		);
	let everyone = html::option()
		.attr("value", "")
		.bool_attr("selected", filter.organization.is_none())
		.text("All accounts");
	let choices = accounts.iter().map(|login| {
		html::option()
			.attr("value", *login)
			.bool_attr(
				"selected",
				filter.organization.is_some() && filter.includes_organization(login),
			)
			.text(*login)
	});
	let account = html::label()
		.class("filter-account")
		.child(spoken("Account"))
		.child(
			html::select()
				.attr("name", ORGANIZATION_KEY)
				.child(everyone)
				.children(choices),
		)
		.child(icons::chevron());

	html::form()
		.attr("method", "get")
		.attr("action", path)
		.attr("role", "search")
		.attr("data-filters", "")
		.class("repository-filters")
		.child(search)
		.child_opt((accounts.len() > 1).then_some(account))
		.child(
			html::button()
				.attr("type", "submit")
				.class("sr-only")
				.attr("tabindex", "-1")
				.text("Search"),
		)
}

/// The repositories of the account `login` on the page `path`.
#[derive(Clone, Copy, Debug)]
pub struct RepositoryList<'a> {
	pub path: &'a str,
	pub login: &'a str,
	pub repositories: &'a [RepoInfo],
	pub selection: &'a Selection,
}

impl RepositoryList<'_> {
	/// The list, with `row` adding what a repository shows after its name.
	/// Each row has the id `repository-<id>`.
	#[must_use]
	pub fn render(&self, row: impl Fn(&RepoInfo) -> HtmlNode) -> HtmlElement {
		let filter = &self.selection.filter;
		let included = filter.includes_organization(self.login);
		let page = repository_page(self.repositories, &filter.search, self.selection.page);
		let mut position = 0;
		let rows = self.repositories.iter().map(|repository| {
			let shown = included && matches_search(repository, &filter.search) && {
				position += 1;
				(page.first..=page.last).contains(&position)
			};

			repository_row(repository)
				.bool_attr("hidden", !shown)
				.child(row(repository))
		});
		let label = format!("{} repositories", self.login);
		let list = html::ul()
			.class("repository-list repository-page")
			.attr("aria-label", &*label)
			.children(rows.collect::<Vec<_>>());
		let none = html::p()
			.class("repository-none")
			.bool_attr("hidden", page.matches != 0)
			.text("No repositories match “")
			.child(
				html::span()
					.attr("data-search", "")
					.text(filter.search.trim()),
			)
			.text("”.");

		html::div()
			.attr("data-repositories", REPOSITORIES_PER_PAGE.to_string())
			.child(list)
			.child(none)
			.child(
				self.pager(&page)
					.attr("aria-label", format!("{label} pages")),
			)
	}

	fn pager(&self, page: &crate::repository_filter::RepositoryPage) -> HtmlElement {
		let number = |name: &str, value: usize| html::span().attr(name, "").text(value.to_string());
		let step = |label: &str, step: isize, enabled: bool| {
			let target = page.page.saturating_add_signed(step);

			html::a()
				.class("pager-button")
				.attr("data-step", step.to_string())
				.attr_opt("href", enabled.then(|| self.page_href(target)))
				.attr_opt("aria-disabled", (!enabled).then_some("true"))
				.text(label)
		};
		let showing = html::p()
			.text("Showing ")
			.child(number("data-first", page.first))
			.text("–")
			.child(number("data-last", page.last))
			.text(" of ")
			.child(number("data-matches", page.matches));
		let position = html::span()
			.text("Page ")
			.child(number("data-page", page.page))
			.text(" of ")
			.child(number("data-pages", page.page_count));

		html::nav()
			.class("pager")
			.bool_attr("hidden", page.page_count == 1)
			.child(showing)
			.child(
				html::div()
					.child(step("Previous", -1, page.has_previous()))
					.child(position)
					.child(step("Next", 1, page.has_next())),
			)
	}

	/// A page number belongs to one account, so the link filters on it.
	fn page_href(&self, page: usize) -> String {
		let filter = self
			.selection
			.filter
			.with_organization(self.login.to_owned());

		Selection { filter, page }.href(self.path, &[])
	}
}

/// One repository: its name and its visibility.
fn repository_row(repository: &RepoInfo) -> HtmlElement {
	let full_name = &*repository.github_full_name;
	let name = full_name
		.rsplit_once('/')
		.map_or(full_name, |(_, name)| name);
	let suspended = repository
		.installation_suspended
		.then(|| html::p().text("Installation suspended"));

	html::li()
		.id(format!("repository-{}", repository.id))
		.attr("data-name", full_name)
		.child(
			html::div()
				.child(html::h4().attr("title", full_name).text(name))
				.child_opt(suspended),
		)
		.child(
			html::span()
				.class("chip")
				.text(if repository.github_private {
					"Private"
				} else {
					"Public"
				}),
		)
}

#[cfg(test)]
#[path = "__tests__/repositories_tests.rs"]
mod tests;
