//! Pages of the website browser entry. The public pages are plain HTML and
//! live in `site`.
//!
//! Product pages live in the projects entry (`monochange_projects_web`);
//! the website no longer re-exports them now that each entry owns its route
//! tree.

pub mod account;
pub mod connect;
pub mod dashboard;
