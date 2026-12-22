//! Server-only mount surface for the monochange website.
//!
//! ## Product RPC (Class A)
//!
//! The native apps and the browser extension call leptoskit RPC operations
//! (`monochange_app::server_fns`). Website pages call the same functions
//! directly. Cloud assistants use the separate, explicitly scoped tools in
//! `monochange_app::cloud`.
//! Wire DTOs live in `monochange_shared`.
//!
//! ## Hosted workflow RPC
//!
//! The hosted release commit, release pull request, workflow dispatch, and CI
//! job decision (`hosted_ci_decide`) operations the CLI calls from CI are
//! leptoskit RPC actions (`monochange_app::server_fns::hosted`). Their server
//! (`monochange_app::server_fns::operations`) authenticates a workflow's OIDC
//! token (or `MONOCHANGE_TOKEN` for the release operations; `hosted_ci_decide`
//! requires a GitHub Actions OIDC token with audience `https://monochange.dev`
//! only) before the body is read, instead of a browser session.
//!
//! ## Machine HTTP (Class B)
//!
//! GitHub App webhooks, the REST aliases of the hosted release operations
//! kept for older CLIs, public CLI task GETs, and the embed SDK
//! (`/api/v1/feedback/...`) remain thin Axum adapters. Mount them with
//! [`machine_api_router`], which forwards to
//! [`monochange_app_api::api_router`]. GitHub webhooks stay plain HTTP
//! because GitHub defines their format.
//!
//! ## Auth cookies (preserve)
//!
//! Browser sessions keep `__Host-monochange_session` (7-day JWT) and
//! `__Host-monochange_oauth` (short-lived OAuth state). Cookie builders stay
//! in `monochange_app_api::oauth`; this crate only mounts the routers that
//! honor them.

use axum::Router;
use monochange_app_api::AppState;
pub use monochange_app_api::AppState as BackendAppState;
pub use monochange_app_api::api_router;

/// Mount Class B machine HTTP routes (webhooks, hosted release, tasks, embed).
///
/// Merge the returned router beside the page and RPC routes in the website
/// binary. Rate limits and body limits belong on the outer app
/// router, as they do today.
pub fn machine_api_router(state: AppState) -> Router<()> {
	api_router(state)
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
