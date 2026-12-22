use rstest::rstest;

use super::super::Account;
use super::super::tests::visit;
use super::*;

fn repositories(count: i32) -> Vec<RepoInfo> {
	(1..=count)
		.map(|id| {
			RepoInfo {
				id,
				github_full_name: format!("acme/repo-{id:03}"),
				github_private: id % 2 == 0,
				plan_tier: "free".to_owned(),
				installation_login: "acme".to_owned(),
				installation_suspended: id == 3,
			}
		})
		.collect()
}

fn selection(uri: &str) -> Selection {
	Selection::of(&visit(uri, Account::SignedOut))
}

fn list(repositories: &[RepoInfo], uri: &str) -> String {
	RepositoryList {
		path: "/dashboard",
		login: "acme",
		alone: false,
		repositories,
		selection: &selection(uri),
	}
	.render(|repository| html::em().text(repository.id.to_string()).into())
	.to_html_string()
}

/// The ids of the rows that `html` shows.
fn shown(html: &str) -> Vec<i32> {
	html.split("<li id=\"repository-")
		.skip(1)
		.filter(|row| !row.split_once('>').unwrap().0.contains("hidden"))
		.map(|row| row.split_once('"').unwrap().0.parse().unwrap())
		.collect()
}

#[rstest]
#[case("/dashboard", "/dashboard?saved=1")]
#[case("/dashboard?q=+&page=1", "/dashboard?saved=1")]
#[case("/dashboard?page=none", "/dashboard?saved=1")]
#[case(
	"/dashboard?q=web+app&org=acme&page=2&other=x",
	"/dashboard?q=web+app&org=acme&page=2&saved=1"
)]
fn an_address_keeps_the_selection(#[case] uri: &str, #[case] expected: &str) {
	assert_eq!(
		selection(uri).href("/dashboard", &[("saved", "1")]),
		expected
	);
}

#[test]
fn an_address_without_a_selection_has_no_query() {
	assert_eq!(
		selection("/dashboard").href("/dashboard", &[]),
		"/dashboard"
	);
}

#[test]
fn matches_count_only_the_included_account() {
	let repositories = repositories(12);

	assert_eq!(selection("/?q=repo-01").matches("acme", &repositories), 3);
	assert_eq!(selection("/?org=ACME").matches("acme", &repositories), 12);
	assert_eq!(selection("/?org=globex").matches("acme", &repositories), 0);
}

#[test]
fn filters_show_the_selection() {
	let filter = selection("/dashboard?q=web+app&org=Globex").filter;
	let html = filters("/dashboard", &filter, &["acme", "globex"]).to_html_string();

	assert!(
		html.starts_with("<form method=\"get\" action=\"/dashboard\" role=\"search\""),
		"{html}"
	);
	assert!(html.contains("value=\"web app\""), "{html}");
	assert!(html.contains("<option value=\"globex\" selected"), "{html}");
	assert!(!html.contains("<option value=\"\" selected"), "{html}");
	assert!(html.contains("tabindex=\"-1\">Search</button>"), "{html}");
}

#[test]
fn one_account_needs_no_account_filter() {
	let filter = RepositoryFilter::default();
	let single = filters("/dashboard", &filter, &["acme"]).to_html_string();
	assert!(!single.contains("<select"), "{single}");

	let several = filters("/dashboard", &filter, &["acme", "globex"]).to_html_string();
	assert!(several.contains("<option value=\"\" selected"), "{several}");
}

#[test]
fn a_long_list_hides_everything_but_its_page() {
	let repositories = repositories(45);
	let first = list(&repositories, "/dashboard");
	assert_eq!(shown(&first), (1..=20).collect::<Vec<_>>());
	assert_eq!(first.matches("<li ").count(), 45);
	assert!(first.contains("data-repositories=\"20\""), "{first}");
	assert!(
		first.contains("aria-label=\"acme repositories pages\""),
		"{first}"
	);
	assert!(
		first.contains("data-step=\"-1\" aria-disabled=\"true\">Previous</a>"),
		"{first}"
	);
	assert!(
		first.contains("data-step=\"1\" href=\"/dashboard?org=acme&amp;page=2\">Next</a>"),
		"{first}"
	);

	let last = list(&repositories, "/dashboard?org=acme&page=3");
	assert_eq!(shown(&last), (41..=45).collect::<Vec<_>>());
	assert!(
		last.contains("href=\"/dashboard?org=acme&amp;page=2\">Previous</a>"),
		"{last}"
	);
	assert!(
		last.contains("data-step=\"1\" aria-disabled=\"true\">Next</a>"),
		"{last}"
	);
}

#[test]
fn a_short_list_has_no_pages() {
	let html = list(&repositories(3), "/dashboard");

	assert_eq!(shown(&html), [1, 2, 3]);
	assert!(html.contains("<nav class=\"pager\" hidden"), "{html}");
	assert!(
		html.contains("<h4 title=\"acme/repo-001\">repo-001</h4>"),
		"{html}"
	);
	assert!(html.contains("Public</span><em>1</em>"), "{html}");
	assert!(html.contains("Private</span><em>2</em>"), "{html}");
	assert_eq!(html.matches("Installation suspended").count(), 1);
}

#[test]
fn a_list_without_matches_says_so() {
	let html = list(&repositories(3), "/dashboard?q=+%3Cb%3E");

	assert_eq!(shown(&html), Vec::<i32>::new());
	assert!(
		html.contains(
			"<p class=\"repository-none\">No repositories match “<span \
			 data-search=\"\">&lt;b&gt;</span>”.</p>"
		),
		"{html}"
	);
}
