//! Shared document shell, the website browser entry, and GitHub sign-in pages.
//!
//! The website browser entry owns landing, auth, the repositories dashboard,
//! and docs. Product paths belong to the projects entry
//! (`monochange_projects_web::app::ProjectsApp`), which the server-side
//! composition ([`SurfaceApp`]) renders for the paths
//! `monochange_shared::routing::is_projects_path` classifies as product.

use leptos::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use leptos_meta::MetaTags;
use leptos_meta::Title;
use leptos_meta::provide_meta_context;
use leptos_router::Lazy;
use leptos_router::LazyRoute;
use leptos_router::components::Route;
use leptos_router::components::Router;
use leptos_router::components::Routes;
use leptos_router::lazy_route;
use leptos_router::path;
use monochange_projects::components::footer::Footer;

use crate::components::navbar::NavBar;
use crate::error::ErrorTemplate;
use crate::pages::dashboard::DashboardRoute;
use crate::server_fns::auth::SessionUser;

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

/// The website routes that hydrate.
///
/// `site` serves the public pages (`/`, `/install`, `/pricing`, `/changelog`,
/// `/book`, `/login`) as plain HTML, so they are no part of this tree.
#[component]
fn WebsiteRoutes() -> impl IntoView {
	view! {
		<Routes fallback=|| {
			view! { <ErrorTemplate status=404 message="Page not found" /> }
		}>
			<Route path=path!("/dashboard") view={Lazy::<DashboardRoute>::new()} />
			<Route path=path!("/connect") view={Lazy::<ConnectRoute>::new()} />
			<Route path=path!("/account") view={Lazy::<AccountRoute>::new()} />
			<Route path=path!("/auth/callback") view={Lazy::<AuthCallbackRoute>::new()} />
		</Routes>
	}
}

/// Root `<App/>` component: the website browser entry.
#[component]
pub fn App() -> impl IntoView {
	provide_meta_context();

	view! {
		<Title text="monochange — Release planning for monorepos" />
		<Router>
			<monochange_projects::components::canonical::Canonical />
			<NavBar />
			<main id="main-content" class="min-h-screen">
				<WebsiteRoutes />
			</main>
			<Footer website_version=env!("CARGO_PKG_VERSION") />
		</Router>
	}
}

#[derive(Clone)]
struct ConnectRoute;

#[lazy_route]
impl LazyRoute for ConnectRoute {
	fn data() -> Self {
		Self
	}

	fn view(_: Self) -> AnyView {
		view! { <crate::pages::connect::ConnectPage /> }.into_any()
	}
}

#[derive(Clone)]
struct AccountRoute;

#[lazy_route]
impl LazyRoute for AccountRoute {
	fn data() -> Self {
		Self
	}

	fn view(_: Self) -> AnyView {
		view! { <crate::pages::account::AccountPage /> }.into_any()
	}
}

#[derive(Clone)]
struct AuthCallbackRoute {
	result: Resource<Result<SessionUser, String>>,
}

#[lazy_route]
impl LazyRoute for AuthCallbackRoute {
	fn data() -> Self {
		let params = leptos_router::hooks::use_query_map();

		// Cookie headers must be complete before SSR starts sending the page.
		let result = Resource::new_blocking(
			move || params.get(),
			|params| {
				async move {
					let code = params.get("code").unwrap_or_default();
					let state = params.get("state").unwrap_or_default();
					if code.is_empty() {
						return Err("No authorization code received".to_string());
					}

					crate::server_fns::auth::exchange_code(code, state)
						.await
						.map_err(|e| e.to_string())
				}
			},
		);
		Self { result }
	}

	fn view(this: Self) -> AnyView {
		let AuthCallbackRoute { result } = this;
		let projects_target =
			monochange_shared::routing::cross_surface_target("/auth/callback", "/projects");
		let login_target =
			monochange_shared::routing::cross_surface_target("/auth/callback", "/login");
		view! {
			<Title text="Signing in — monochange" />
			<section class="site-width auth-result">
				<Suspense fallback=|| {
					view! {
						<div class="auth-panel" role="status">
							<div class="auth-spinner" aria-hidden="true" />
							<p class="auth-detail">"Completing sign-in…"</p>
						</div>
					}
				}>
					{move || {
						result.get().map(|r| {
							match r {
								Ok(user) => {
									view! {
										<div class="auth-panel" role="status">
											<span class="auth-icon" data-tone="success" aria-hidden="true">
												<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 12.75l6 6 9-13.5" /></svg>
											</span>
											<h1>"You're signed in."</h1>
											<p class="auth-detail">{format!("Welcome, @{}.", user.github_login)}</p>
											<a href="/projects" target=projects_target class="button button-brand">
												"Open your projects"
												<svg class="size-4" fill="none" viewBox="0 0 24 24" stroke-width="2" stroke="currentColor" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M13.5 4.5L21 12m0 0l-7.5 7.5M21 12H3" /></svg>
											</a>
										</div>
									}
									.into_any()
								}
								Err(e) => {
									view! {
										<div class="auth-panel" role="alert">
											<span class="auth-icon" data-tone="danger" aria-hidden="true">
												<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 18L18 6M6 6l12 12" /></svg>
											</span>
											<h1>"Sign-in didn't finish."</h1>
											<p class="auth-detail">{e}</p>
											<a href="/login" target=login_target class="button button-brand">"Try again"</a>
										</div>
									}
									.into_any()
								}
							}
						})
					}}
				</Suspense>
			</section>
		}
				.into_any()
	}
}

#[cfg(test)]
#[path = "__tests__/app_tests.rs"]
mod tests;
