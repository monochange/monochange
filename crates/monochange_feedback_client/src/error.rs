//! What can go wrong between the program and the feedback service.

use std::fmt::Display;

use thiserror::Error;

use crate::MAX_APP_BYTES;

/// A failure the caller's [`Transport`](crate::Transport) reports.
///
/// The message is shown and logged like any other error, so it must not
/// contain a token.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct TransportError(String);

impl TransportError {
	/// Describe the failure, usually with the HTTP library's own error.
	pub fn new(message: impl Display) -> Self {
		Self(message.to_string())
	}
}

/// Why a feedback call failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum FeedbackError {
	/// The endpoint or project id cannot be used.
	#[error("invalid feedback configuration: {0}")]
	Configuration(&'static str),
	/// The app data is not a JSON object.
	#[error("the app data must be a JSON object")]
	AppNotObject,
	/// The app data is larger than [`MAX_APP_BYTES`].
	#[error("the app data is {bytes} bytes of JSON; at most {MAX_APP_BYTES} are allowed")]
	AppTooLarge {
		/// The size of the refused object.
		bytes: usize,
	},
	/// The host returned an empty, malformed, or expired session.
	#[error("the host returned an unusable feedback session")]
	Session,
	/// The request did not complete. Trying again is safe, including for
	/// [`submit`](crate::FeedbackClient::submit).
	#[error("the feedback request did not complete: {0}")]
	Transport(#[from] TransportError),
	/// The answer was not the JSON this client expects, or was too large.
	#[error("feedback returned an invalid response (status {status})")]
	InvalidResponse {
		/// The HTTP status of the answer.
		status: u16,
	},
	/// The service refused the call.
	#[error("{message}")]
	Refused {
		/// The HTTP status of the answer.
		status: u16,
		/// A stable code such as `unauthorized`, `conflict`, or `rate_limited`.
		code: String,
		/// Why, in words that can be shown to the user.
		message: String,
		/// Seconds to wait before trying again, when the service says so.
		retry_after: Option<u64>,
	},
}
