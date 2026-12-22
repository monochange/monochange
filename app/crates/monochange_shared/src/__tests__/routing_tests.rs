//! Which pages the projects entry renders, and which links leave it.

use rstest::rstest;

use super::cross_surface_target;
use super::is_projects_path;

#[rstest]
#[case("/projects", true)]
#[case("/projects/", true)]
#[case("/projects/acme", true)]
#[case("/projects/acme/projects/web/feedback", true)]
#[case("/p", true)]
#[case("/p/acme/web", true)]
#[case("/p/acme/web#share", true)]
#[case("/p/acme/web?next=/projects", true)]
#[case("/", false)]
#[case("/pricing", false)]
#[case("/projects-x", false)]
#[case("/portal", false)]
#[case("/dashboard", false)]
#[case("/dashboard/acme", false)]
#[case("/login", false)]
#[case("/login?next=%2Fprojects", false)]
#[case("", false)]
fn paths_classify_by_owner(#[case] path: &str, #[case] projects: bool) {
	assert_eq!(is_projects_path(path), projects, "{path}");
}

#[rstest]
// Only the projects pages have a client router, so every other link is a
// document navigation.
#[case("/", "/projects", Some("_self"))]
#[case("/dashboard", "/projects/acme", Some("_self"))]
#[case("/dashboard", "/install", Some("_self"))]
#[case("/dashboard", "/account", Some("_self"))]
#[case("/", "/pricing#demo", Some("_self"))]
#[case("/projects", "/dashboard", Some("_self"))]
#[case("/projects/acme", "/account", Some("_self"))]
#[case("/p/acme/web", "/login?next=%2Fp%2Facme%2Fweb", Some("_self"))]
// Links between the projects pages stay client-side.
#[case("/projects", "/projects/acme", None)]
#[case("/projects/acme", "/projects?q=web", None)]
#[case("/p/acme/web", "/p/acme/other", None)]
#[case("/p/acme/web", "/projects/acme", None)]
// External and non-path hrefs are never intercepted in the first place.
#[case("/", "https://github.com/monochange/monochange", None)]
#[case("/projects", "#share", None)]
#[case("/", "", None)]
fn cross_surface_links_need_document_navigation(
	#[case] current: &str,
	#[case] href: &str,
	#[case] target: Option<&'static str>,
) {
	assert_eq!(
		cross_surface_target(current, href),
		target,
		"{current} -> {href}"
	);
}
