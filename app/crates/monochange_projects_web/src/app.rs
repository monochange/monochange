//! The projects browser entry: product routes, navigation, and hydration.
//!
//! The projects frontend owns the product root (`/projects`), the public
//! `/p/:organization/:project` feedback portals, and their hydration. The
//! website backend composes this component into SSR responses for product
//! paths; the projects build hydrates it independently, loading only its own
//! entry bundle from `pkg/projects/`.

use leptos::prelude::*;
use leptos_meta::Stylesheet;
use leptos_meta::Title;
use leptos_meta::provide_meta_context;
use leptos_router::Lazy;
use leptos_router::components::Route;
use leptos_router::components::Router;
use leptos_router::components::Routes;
use leptos_router::path;
use monochange_projects::components::footer::Footer;
use monochange_projects::components::navbar::NavBar;
use monochange_projects::error::ErrorTemplate;

use crate::pages::feedback_console::FeedbackConsoleRoute;
use crate::pages::home::ProjectsHomeRoute;
use crate::pages::organization::OrganizationRoute;
use crate::pages::portal::PortalRoute;
use crate::pages::project::ProjectRoute;

/// Root `<ProjectsApp/>` component: the product browser entry.
#[component]
pub fn ProjectsApp() -> impl IntoView {
	provide_meta_context();

	view! {
		<Stylesheet id="leptos" href=monochange_shared::routing::PROJECTS_STYLESHEET />
		// Same default document title as the combined app before the split;
		// individual pages override it through the meta context.
		<Title text="monochange — Release planning for monorepos" />
		<Router>
			<monochange_projects::components::canonical::Canonical />
			<NavBar />
			<main id="main-content" class="min-h-screen">
				<Routes fallback=|| {
					view! { <ErrorTemplate status=404 message="Page not found" /> }
				}>
					<Route path=path!("/projects") view={Lazy::<ProjectsHomeRoute>::new()} />
					<Route
						path=path!("/projects/:organization")
						view={Lazy::<OrganizationRoute>::new()}
					/>
					<Route
						path=path!("/projects/:organization/projects/:project")
						view={Lazy::<ProjectRoute>::new()}
					/>
					<Route
						path=path!("/projects/:organization/projects/:project/feedback")
						view={Lazy::<FeedbackConsoleRoute>::new()}
					/>
					<Route
						path=path!("/p/:organization/:project")
						view={Lazy::<PortalRoute>::new()}
					/>
				</Routes>
			</main>
			<Footer website_version=website_version() />
		</Router>
	}
}

/// The deployed website release. Release automation stamps it into the
/// projects entry's `leptoskit.toml` with every `monochange_app` version, so
/// both entries' footers show the same release.
fn website_version() -> &'static str {
	include_str!("../../../projects/leptoskit.toml")
		.lines()
		.find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
		.unwrap_or(env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
#[path = "__tests__/app_tests.rs"]
mod tests;
