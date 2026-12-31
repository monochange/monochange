//! Tokens, wrapped so that printing one shows `[redacted]`.

use std::fmt;

use serde::Deserialize;

use crate::FeedbackError;
use crate::TransportError;

/// Text that must never reach a log.
///
/// It has no `Display` or `Serialize`, and `Debug` prints `[redacted]`. Only
/// [`expose`](Self::expose) returns the text, for the `Authorization` header.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
	pub fn new(secret: impl Into<String>) -> Self {
		Self(secret.into())
	}

	/// The text itself. Hand it to the HTTP library and nothing else.
	pub fn expose(&self) -> &str {
		&self.0
	}
}

impl fmt::Debug for Secret {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("[redacted]")
	}
}

/// A feedback session the host's backend issued for its signed-in user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
	token: Secret,
	expires_at: Option<u64>,
}

/// How long a session lasts when the host does not say.
const DEFAULT_LIFETIME_SECONDS: u64 = 600;

/// Fetch a new session this long before the old one expires.
const REFRESH_MARGIN_SECONDS: u64 = 30;

impl Session {
	/// A session that expires at `expires_at`, in Unix seconds.
	pub fn new(token: impl Into<String>, expires_at: u64) -> Self {
		Self {
			token: Secret::new(token),
			expires_at: Some(expires_at),
		}
	}

	/// Read the host endpoint's JSON: the `{"token", "expires_at"}` object the
	/// feedback service issues, or the token alone as a JSON string.
	///
	/// # Errors
	///
	/// Fails when the body is neither. The error does not quote the body,
	/// because the body may contain the token.
	pub fn from_json(body: &[u8]) -> Result<Self, TransportError> {
		#[derive(Deserialize)]
		#[serde(untagged)]
		enum Body {
			Token(String),
			Session {
				token: String,
				expires_at: Option<f64>,
			},
		}

		// Security: serde errors can quote the value they reject.
		let body = serde_json::from_slice(body)
			.map_err(|_| TransportError::new("the host returned an invalid feedback session"))?;

		Ok(match body {
			Body::Token(token) => {
				Self {
					token: Secret(token),
					expires_at: None,
				}
			}
			Body::Session { token, expires_at } => {
				Self {
					token: Secret(token),
					expires_at: expires_at.map(|seconds| seconds as u64),
				}
			}
		})
	}

	/// Accept a session the host just returned, fixing when it expires.
	pub(crate) fn activate(self, now: u64) -> Result<ActiveSession, FeedbackError> {
		let expires_at = self.expires_at.unwrap_or(now + DEFAULT_LIFETIME_SECONDS);
		// A token travels in a header, so anything but visible ASCII is not one.
		let usable = !self.token.0.is_empty() && self.token.0.bytes().all(|b| b.is_ascii_graphic());

		if !usable || expires_at <= now {
			return Err(FeedbackError::Session);
		}

		Ok(ActiveSession {
			authorization: Secret(format!("Bearer {}", self.token.0)),
			expires_at,
		})
	}
}

/// A session known to be usable, ready to send.
pub(crate) struct ActiveSession {
	pub(crate) authorization: Secret,
	expires_at: u64,
}

impl ActiveSession {
	pub(crate) fn is_fresh(&self, now: u64) -> bool {
		self.expires_at > now + REFRESH_MARGIN_SECONDS
	}
}

#[cfg(test)]
#[path = "__tests__/secret_tests.rs"]
mod tests;
