//! Page components of the website browser entry.
//!
//! Product pages live in the projects entry (`monochange_projects_web`);
//! the website no longer re-exports them now that each entry owns its route
//! tree.

pub mod account;
#[cfg(not(target_arch = "wasm32"))]
pub mod book;
#[cfg(not(target_arch = "wasm32"))]
pub mod changelog;
pub mod connect;
pub mod dashboard;
#[cfg(not(target_arch = "wasm32"))]
pub mod home;
#[cfg(not(target_arch = "wasm32"))]
pub mod install;
#[cfg(not(target_arch = "wasm32"))]
pub mod pricing;
