//! monochange projects: the product operations and the parts its pages share.
//!
//! [`server_fns`] holds what people do with accounts, organizations, projects,
//! and feedback. [`site`] turns pages into HTML documents. The website,
//! `monochange_app`, puts both behind its routes.

pub mod markdown;
pub mod projects;
pub mod repository_filter;
pub mod server_fns;
pub mod site;

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
