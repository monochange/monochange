//! The production HTTP router, shared by the server binary and its tests.
//!
//! One router answers for the website's pages, the leptoskit RPC operations,
//! the machine APIs, and Cloud's MCP server.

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
use monochange_app_api::AppState;
use monochange_projects::site::AssetRoot;

use crate::static_assets::StaticAssets;

/// Pre-serialized health probe JSON so `/health` allocates nothing per request.
const HEALTH_JSON: &[u8] = concat!(
	r#"{"status":"ok","http":"up","version":""#,
	env!("CARGO_PKG_VERSION"),
	r#""}"#
)
.as_bytes();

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

/// Builds the production router: health and machine APIs, the website's pages,
/// the static asset and anonymous page caches, and the auth and rate-limit
/// middleware stack.
///
/// `static_assets` is loaded by the caller, so startup can overlap reading the
/// site from disk with connecting to the database.
pub fn build_router(
	state: &Arc<AppState>,
	rate_limit: crate::rate_limit::RateLimit,
	static_assets: Arc<StaticAssets>,
) -> Router {
	build_router_with_platform(
		state,
		rate_limit,
		static_assets,
		leptoskit_auth::Platform::from_env(),
	)
}

pub(crate) fn build_router_with_platform(
	state: &Arc<AppState>,
	rate_limit: crate::rate_limit::RateLimit,
	static_assets: Arc<StaticAssets>,
	platform: Option<leptoskit_auth::Platform>,
) -> Router {
	let ssr_cache = Arc::new(crate::ssr_cache::SsrCache::new());
	let asset_root = static_assets
		.version()
		.map(|version| AssetRoot::new(&version.root()))
		.unwrap_or_default();
	let origin: Arc<str> = state.site_origin().unwrap_or_default().into();

	let dynamic_router = Router::<()>::new()
		// Class B machine APIs (webhooks, hosted release OIDC, embed SDK, tasks).
		.merge(monochange_backend::machine_api_router(
			state.as_ref().clone(),
		))
		.merge(crate::cloud::router(state))
		// leptoskit RPC operations for CI, clients, and feedback.
		.merge(crate::server_fns::operations::router(state))
		.merge(crate::site::router(state).layer(Extension(asset_root)))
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
		// Cloud calls authenticate independently and must never touch a client session.
		.merge(crate::operator::router(&state.db, platform))
		.layer(from_fn_with_state(rate_limit, crate::rate_limit::limit));

	Router::<()>::new()
		.merge(crate::public_routes::book_redirects())
		.route("/health", get(health))
		.merge(dynamic_router)
		.layer(from_fn_with_state(
			ssr_cache,
			crate::ssr_cache::SsrCache::middleware,
		))
		.layer(from_fn_with_state(static_assets, StaticAssets::middleware))
		.layer(from_fn_with_state(
			origin,
			crate::public_routes::canonical_host,
		))
}

#[cfg(test)]
#[path = "__tests__/router_tests.rs"]
mod tests;
