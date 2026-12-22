//! The document shell of the pages that Leptos renders.
//!
//! Product paths belong to the projects entry
//! (`monochange_projects_web::app::ProjectsApp`), which the server-side
//! composition ([`SurfaceApp`]) renders for the paths
//! `monochange_shared::routing::is_projects_path` classifies as product.
//! `site` serves the website's own pages.

use leptos::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use leptos_meta::MetaTags;
use leptos_meta::Title;
use leptos_meta::provide_meta_context;
use leptos_router::components::Router;
use monochange_projects::components::footer::Footer;

use crate::components::navbar::NavBar;
use crate::error::ErrorTemplate;

/// The description a shared link to `path` shows. Public feedback portals
/// (`/p/…`) describe their own project, so they get none here.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn page_description(path: &str) -> Option<&'static str> {
	(!path.starts_with("/p/")).then_some(crate::site::SITE_DESCRIPTION)
}

// A fixed script can be allowed by its SHA-256 CSP hash; it runs before CSS
// paints so a saved dark preference does not flash the server's light theme.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const THEME_INIT: &str = include_str!("theme-init.js");

/// Server-rendered document shell.
///
/// The head references the bundle of whichever frontend owns the request
/// path, and the body renders that frontend's route tree. During
/// `generate_route_list` the path context is empty, which classifies as the
/// website entry; listings are generated per frontend before this runs.
#[cfg(not(target_arch = "wasm32"))]
pub fn shell(options: LeptosOptions) -> impl IntoView {
	let frontend = crate::frontend::Frontend::current();
	// A public feedback portal describes its own project instead of monochange.
	let site_description = page_description(&crate::frontend::request_path());
	view! {
		<!DOCTYPE html>
		<html lang="en">
			<head>
				<meta charset="utf-8" />
				<meta name="viewport" content="width=device-width, initial-scale=1.0" />
				<script inner_html=THEME_INIT></script>
				<crate::frontend::FrontendStylesheet frontend />
				<meta name="theme-color" content="#5433d1" />
				{site_description.map(|content| view! { <meta name="description" content=content /> })}
				<link rel="icon" type="image/svg+xml" href="/favicon.svg" />
				<link rel="icon" sizes="any" href="/favicon.ico" />
				<link rel="manifest" href="/site.webmanifest" />
				<meta property="og:image" content="https://monochange.dev/branding/social.png" />
				{site_description.map(|content| leptos::html::meta().attr("property", "og:description").attr("content", content))}
				{leptos::html::meta().attr("property", "og:image:alt").attr("content", "monochange — release planning for monorepos")}
				<meta name="twitter:card" content="summary_large_image" />
				<link rel="apple-touch-icon" sizes="180x180" href="/apple-touch-icon.png" />
				<AutoReload options=options.clone() />
				<crate::frontend::FrontendScripts options=options frontend />
				<MetaTags />
			</head>
			<body>
				<SurfaceApp />
			</body>
		</html>
	}
}

/// Server-side composition root: the frontend that owns the request path.
///
/// Two independently built browser entries share one SSR backend. Cross-entry
/// navigation is a document navigation (cross-surface links carry
/// `target="_self"`), so exactly one entry mounts per document.
#[cfg(not(target_arch = "wasm32"))]
#[component]
pub fn SurfaceApp() -> impl IntoView {
	if crate::frontend::Frontend::current() == crate::frontend::Frontend::PROJECTS {
		view! { <monochange_projects_web::app::ProjectsApp /> }.into_any()
	} else {
		view! { <App /> }.into_any()
	}
}

/// Root `<App/>` component: the website browser entry.
///
/// `site` serves every website page as plain HTML, so all that is left here
/// is the answer for an address that no page has.
#[component]
pub fn App() -> impl IntoView {
	provide_meta_context();

	view! {
		<Title text="monochange — Release planning for monorepos" />
		<Router>
			<monochange_projects::components::canonical::Canonical />
			<NavBar />
			<main id="main-content" class="min-h-screen">
				<ErrorTemplate status=404 message="Page not found" />
			</main>
			<Footer website_version=env!("CARGO_PKG_VERSION") />
		</Router>
	}
}

#[cfg(test)]
#[path = "__tests__/app_tests.rs"]
mod tests;
