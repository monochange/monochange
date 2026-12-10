//! Shared destinations for public navigation.

/// The book ships within the application and shares its navigation and theme.
pub const BOOK_URL: &str = "/book";

/// The book chapter that walks a newcomer through their first release plan.
pub const FIRST_PLAN_URL: &str = "/book/guide/02-setup";

/// Source repository and contribution guide, shared with the footer.
pub use monochange_projects::components::footer::SOURCE_URL;
