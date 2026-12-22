//! The production HTTP router, shared by the server binary and its tests.
//!
//! One router composes both browser frontends behind the same backend: the
//! website entry and the projects entry. The route listings of both trees
//! merge before a single `leptos_routes_with_context` call, so the
//! server-function `/api` routes register exactly once and a path
//! dispatcher picks the matching SSR route tree per request.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Extension;
use axum::Router;
use axum::http::HeaderValue;
use axum::http::header;
use axum::middleware::from_fn;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use axum::routing::get;
use bytes::Bytes;
use leptos::prelude::LeptosOptions;
use leptos::prelude::provide_context;
use leptos_axum::AxumRouteListing;
use leptos_axum::LeptosRoutes;
use leptos_axum::generate_route_list;
use leptos_router::SsrMode;
use monochange_app_api::AppState;
use monochange_projects::site::AssetRoot;

/// Pre-serialized health probe JSON so `/health` allocates nothing per request.
const HEALTH_JSON: &[u8] = concat!(
	r#"{"status":"ok","http":"up","version":""#,
	env!("CARGO_PKG_VERSION"),
	r#""}"#
)
.as_bytes();

/// The website listings discovered from the Leptos route tree.
///
/// Discovery suppresses resource loads process-wide while it runs, so memoize
/// it: production discovers once at startup, and parallel SSR tests never race
/// the suppression against another render.
fn discovered_website_routes() -> Vec<AxumRouteListing> {
	static DISCOVERED: std::sync::OnceLock<Vec<AxumRouteListing>> = std::sync::OnceLock::new();
	DISCOVERED
		.get_or_init(|| generate_route_list(crate::app::App))
		.clone()
}

/// The listings of the website pages that hydrate.
///
/// The generated `axum_route_list()` owns which website paths register. For
/// each one, reuse the metadata the Leptos tree discovered (`SsrMode`,
/// methods, and regeneration), so Suspense streaming and lazy-route preloads
/// are unchanged. A generated path missing from discovery still registers
/// with the toolkit's default listing, and the contract test fails.
fn website_routes_from(discovered: &[AxumRouteListing]) -> Vec<AxumRouteListing> {
	let by_path = discovered
		.iter()
		.map(|listing| (listing.path(), listing))
		.collect::<HashMap<_, _>>();

	// `site` serves the public pages.
	let paths = crate::typed_routes::http_paths()
		.into_iter()
		.filter(|path| !monochange_shared::routing::is_public_ssr_path(path))
		.collect::<Vec<_>>();

	leptoskit_router::ssr::route_listings(paths)
		.into_iter()
		.map(|listing| {
			by_path
				.get(listing.path())
				.copied()
				.cloned()
				.unwrap_or_else(|| {
					AxumRouteListing::new(
						listing.path().to_owned(),
						SsrMode::Async,
						std::iter::empty(),
						Vec::new(),
					)
				})
		})
		.collect()
}

/// The SSR route listings of both browser frontends.
#[must_use]
pub fn routes() -> Vec<leptos_axum::AxumRouteListing> {
	static ROUTES: std::sync::OnceLock<Vec<AxumRouteListing>> = std::sync::OnceLock::new();
	ROUTES
		.get_or_init(|| {
			let mut routes = website_routes_from(&discovered_website_routes());
			routes.extend(generate_route_list(
				monochange_projects_web::app::ProjectsApp,
			));
			routes
		})
		.clone()
}

async fn health() -> impl IntoResponse {
	(
		[
			(
				header::CONTENT_TYPE,
				HeaderValue::from_static("application/json"),
			),
			(header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
		],
		Bytes::from_static(HEALTH_JSON),
	)
}

/// Builds the production router: health and machine APIs, the SSR routes of
/// both frontends on one registration, in-memory static asset and anonymous
/// SSR caches, and the auth/rate-limit middleware stack.
pub fn build_router(
	state: &Arc<AppState>,
	options: LeptosOptions,
	rate_limit: crate::rate_limit::RateLimit,
) -> Router {
	// Route discovery temporarily suppresses resource loads process-wide.
	// Match production startup: discover once before any request can run.
	let routes = routes();

	let static_assets = Arc::new(crate::static_assets::StaticAssets::load(
		std::path::Path::new(options.site_root.as_ref()),
	));
	build_router_with_assets(state, options, rate_limit, routes, static_assets)
}

/// Builds the production router using pre-discovered SSR route listings and
/// preloaded static assets so server startup can overlap them with database
/// connection and migration work.
pub fn build_router_with_assets(
	state: &Arc<AppState>,
	options: LeptosOptions,
	rate_limit: crate::rate_limit::RateLimit,
	routes: Vec<leptos_axum::AxumRouteListing>,
	static_assets: Arc<crate::static_assets::StaticAssets>,
) -> Router {
	let ssr_cache = Arc::new(crate::ssr_cache::SsrCache::new());
	let asset_version = static_assets.version();
	let asset_root = asset_version
		.as_ref()
		.map(|version| AssetRoot::new(&version.root()))
		.unwrap_or_default();

	let ssr_router = Router::<LeptosOptions>::new()
		.leptos_routes_with_context(
			&options,
			routes,
			{
				let options = options.clone();
				let state = state.clone();
				let asset_version = asset_version.clone();
				move || {
					provide_context(options.clone());
					provide_context(state.clone());
					provide_context(asset_version.clone());
				}
			},
			{
				let options = options.clone();
				move || crate::app::shell(options.clone())
			},
		)
		.fallback(leptos_axum::file_and_error_handler({
			let state = state.clone();
			move |options: LeptosOptions| {
				provide_context(options.clone());
				provide_context(state.clone());
				provide_context(asset_version.clone());
				crate::app::shell(options)
			}
		}))
		.with_state(options);

	let dynamic_router = Router::<()>::new()
		// Class B machine APIs (webhooks, hosted release OIDC, embed SDK, tasks).
		.merge(monochange_backend::machine_api_router(
			state.as_ref().clone(),
		))
		.merge(crate::cloud::router(state))
		// leptoskit RPC operations for CI, client sign-in, and feedback.
		.merge(crate::server_fns::operations::router(state))
		.merge(crate::site::router(state).layer(Extension(asset_root)))
		.merge(ssr_router)
		// Embedded feedback SDK and worker RPC operations: per-project CORS.
		.layer(from_fn_with_state(
			state.clone(),
			crate::server_fns::feedback_sdk::sdk_gate,
		))
		// Client sign-in RPC operations: no answer may be stored.
		.layer(from_fn(crate::server_fns::client_handoff::no_store))
		.layer(from_fn(crate::public_routes::legacy_projects))
		// The gate runs after the principal middleware, so a client token is
		// already in request extensions when its path is checked.
		.layer(from_fn(crate::server_fns::session::bearer_gate))
		.layer(from_fn_with_state(
			state.clone(),
			monochange_app_api::sessions::principal_middleware,
		))
		.layer(from_fn(crate::public_routes::pkg_cache_control))
		.layer(from_fn_with_state(rate_limit, crate::rate_limit::limit));

	Router::<()>::new()
		.merge(crate::public_routes::book_redirects())
		.route("/health", get(health))
		.merge(dynamic_router)
		.layer(from_fn_with_state(
			ssr_cache,
			crate::ssr_cache::SsrCache::middleware,
		))
		.layer(from_fn_with_state(
			static_assets,
			crate::static_assets::StaticAssets::middleware,
		))
}

#[cfg(test)]
#[path = "__tests__/router_tests.rs"]
mod tests;
