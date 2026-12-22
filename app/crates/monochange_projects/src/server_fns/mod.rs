//! The product operations, as functions of the app state and the account they
//! run for.

pub mod auth;
pub mod embedded;
pub mod feedback;
pub mod model_keys;
pub mod organizations;
pub mod portal;
pub mod repos;

/// Why an operation didn't happen, in words the person who asked can read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refusal(String);

impl Refusal {
	pub fn new(message: impl Into<String>) -> Self {
		Self(message.into())
	}
}
