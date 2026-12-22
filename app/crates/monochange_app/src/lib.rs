//! `monochange_app` — WASM client entrypoint.
//!
//! This is compiled to WebAssembly and hydrates the Leptos app
//! on the client side for interactivity after SSR.

// Leptos' generated view types exceed Rust's default depth during release builds.
#![recursion_limit = "256"]

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod book;
#[cfg(not(target_arch = "wasm32"))]
pub mod cloud;
pub use monochange_projects::color_mode;
pub mod components;
pub use monochange_projects::error;
#[cfg(not(target_arch = "wasm32"))]
pub mod frontend;

pub mod links;
pub mod pages;
pub use monochange_projects::repository_filter;
#[cfg(not(target_arch = "wasm32"))]
pub mod public_routes;
#[cfg(not(target_arch = "wasm32"))]
pub mod rate_limit;
#[cfg(not(target_arch = "wasm32"))]
pub mod router;
// The typed file-route module and its runtime helpers stay in the server
// binary: the browser entry hydrates the Leptos tree and must not link the
// native renderer the generated module carries.
#[cfg(not(target_arch = "wasm32"))]
pub mod routes;
pub mod server_fns;
#[cfg(not(target_arch = "wasm32"))]
pub mod site;
#[cfg(not(target_arch = "wasm32"))]
pub mod ssr_cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod static_assets;
#[cfg(not(target_arch = "wasm32"))]
pub mod typed_routes;

pub use app::App;

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;

/// Hydrate the Leptos app on the client (WASM only).
///
/// The exported promise resolves after lazy routes attach, so the loader can
/// replay captured clicks on their hydrated controls.
///
/// leptoskit SSR apps call this from `HydrationScripts`. Product RPCs share
/// the page origin with Class B Axum routes via the leptoskit_rpc web client.
///
/// RPC calls use the browser's origin by default. Do not configure the live
/// client until the server provides its live endpoint.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn hydrate() {
	#[cfg(debug_assertions)]
	{
		console_error_panic_hook::set_once();
		_ = console_log::init_with_level(log::Level::Debug);
	}
	_ = any_spawner::Executor::init_wasm_bindgen();

	// Lazy routes hydrate through their own chunk-loading mount; hydrate_body
	// panics when it meets one. Box the root hydration future so the outer
	// wasm-bindgen async wrapper frames do not carry the full view future on
	// the 1 MiB wasm shadow stack in debug builds.
	Box::pin(leptos::mount::hydrate_from_async(
		leptos::prelude::document().body().expect("document body"),
		app::App,
	))
	.await
	.forget();
}
