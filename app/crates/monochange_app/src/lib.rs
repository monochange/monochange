//! monochange.dev: the website, its workspace, and the hosted API.
//!
//! [`router`] composes everything one server answers. [`site`] renders the
//! pages as plain HTML with leptoskit's builders, so browsers load no WASM.
//! [`server_fns`] holds the operations behind the pages and the leptoskit RPC
//! operations that CI, the native apps, and the feedback clients call.

pub mod book;
pub mod cloud;
pub mod links;
mod operator;
pub mod public_routes;
pub mod rate_limit;
pub mod router;
pub mod routes;
mod scripts;
pub mod server_fns;
pub mod site;
pub mod ssr_cache;
pub mod static_assets;
pub mod typed_routes;

pub use monochange_projects::repository_filter;

/// The directory that holds the built site: its stylesheet, public files, and
/// release notes. leptoskit names it when it starts a server, and the Docker
/// image sets it.
#[must_use]
pub fn site_root() -> std::path::PathBuf {
	std::env::var_os("LEPTOSKIT_SITE_ROOT")
		.or_else(|| std::env::var_os("LEPTOS_SITE_ROOT"))
		.map_or_else(|| "target/site".into(), std::path::PathBuf::from)
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
