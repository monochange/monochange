//! Server functions — product UI RPCs that run on the server.
//!
//! Leptos `#[server]` generates client calls and server implementations.
//! The `#[api]` attributes register their schemas with leptoskit RPC.
//! The Cloud MCP inventory separately opts in to specific product operations.
//!
//! Wire DTOs that extension/native guests need live in `monochange_shared`
//! and are re-exported from these modules so existing imports keep working.
//!
//! Calls from outside the website are leptoskit `#[rpc::action]`s, which
//! `operations` serves: hosted workflow operations for CI (`hosted` — release
//! commit, release pull request, workflow dispatch, and CI job decisions),
//! client sign-in (`client_handoff`), and the embedded feedback clients
//! (`feedback_sdk`). GitHub webhooks and the legacy REST aliases stay on Axum
//! via `monochange_backend::machine_api_router`.

pub use monochange_projects::server_fns::auth;
#[cfg(not(target_arch = "wasm32"))]
pub mod book;
#[cfg(not(target_arch = "wasm32"))]
pub mod client_handoff;
#[cfg(not(target_arch = "wasm32"))]
pub mod hosted;
pub use monochange_projects::server_fns::embedded;
pub use monochange_projects::server_fns::feedback;
#[cfg(not(target_arch = "wasm32"))]
pub mod feedback_sdk;
#[cfg(not(target_arch = "wasm32"))]
pub mod installation;
pub use monochange_projects::server_fns::model_keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod operations;
pub use monochange_projects::server_fns::organizations;
pub use monochange_projects::server_fns::portal;

#[cfg(not(target_arch = "wasm32"))]
pub mod releases;

pub use monochange_projects::server_fns::repos;
#[cfg(not(target_arch = "wasm32"))]
pub mod session;

#[cfg(not(target_arch = "wasm32"))]
pub use monochange_projects::server_fns::principal;
