//! The operations behind the website's pages, and the ones it serves to others.
//!
//! The product operations live in `monochange_projects` and take the app state
//! and the account they run for. The Cloud MCP inventory opts in to specific
//! ones.
//!
//! Calls from outside the website are leptoskit `#[rpc::action]`s, which
//! `operations` serves: the product reads of the native apps and the browser
//! extension (`reads`), hosted workflow operations for CI (`hosted`: release
//! commit, release pull request, workflow dispatch, and CI job decisions),
//! client sign-in (`client_handoff`), and the embedded feedback clients
//! (`feedback_sdk`). The docs search in the browser (`book`) is one too. GitHub webhooks and the legacy REST aliases stay on Axum
//! via `monochange_backend::machine_api_router`.
//!
//! Wire types that extension and native guests need live in
//! `monochange_shared`.

pub mod book;
pub mod client_handoff;
pub mod feedback_sdk;
pub mod hosted;
pub mod installation;
pub mod operations;
pub mod reads;
pub mod releases;
pub mod session;

pub use monochange_projects::server_fns::auth;
pub use monochange_projects::server_fns::embedded;
pub use monochange_projects::server_fns::feedback;
pub use monochange_projects::server_fns::model_keys;
pub use monochange_projects::server_fns::organizations;
pub use monochange_projects::server_fns::portal;
pub use monochange_projects::server_fns::repos;
