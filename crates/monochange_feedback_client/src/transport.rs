//! The part the host program supplies: HTTP, sessions, and a clock.

use std::time::Duration;

use crate::Secret;
use crate::Session;
use crate::TransportError;

/// Give up on a request after this long.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// The largest answer the client accepts, in bytes.
pub const MAX_RESPONSE_BYTES: usize = 262_144;

/// How the client reaches the feedback service and the host's own backend.
///
/// Implement it once with the program's HTTP library. The client adds no
/// runtime and no `Send` bound: its futures are `Send` when the transport and
/// the transport's futures are, and a browser transport need not be.
pub trait Transport {
	/// Send one request and return the answer, whatever its status.
	///
	/// - Send `authorization`, and `idempotency_key` when there is one, as the
	///   headers [`Request`] names, with `Content-Type: application/json`.
	/// - Send no cookies, and fail on a redirect instead of following it: the
	///   token must only reach the configured endpoint.
	/// - Fail after [`REQUEST_TIMEOUT`], and on a body larger than
	///   [`MAX_RESPONSE_BYTES`] when the library can.
	///
	/// # Errors
	///
	/// Fails only when there is no answer. A `4xx` or `5xx` is an answer.
	fn send(&self, request: Request) -> impl Future<Output = Result<Response, TransportError>>;

	/// Ask the host's backend for a session for its signed-in user.
	///
	/// The client calls this before the first request, shortly before a session
	/// expires, and once more when the service rejects one.
	///
	/// # Errors
	///
	/// Fails when nobody is signed in or the backend cannot be reached.
	fn session(&self) -> impl Future<Output = Result<Session, TransportError>>;

	/// The current time in Unix seconds.
	///
	/// The standard library's clock panics on `wasm32-unknown-unknown`, so the
	/// host supplies the time: `SystemTime` natively, `Date.now()` in a browser.
	fn unix_time(&self) -> u64;
}

/// An HTTP method the feedback protocol uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
	Get,
	Post,
	Put,
	Delete,
}

impl Method {
	/// The method as HTTP spells it, such as `POST`.
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Get => "GET",
			Self::Post => "POST",
			Self::Put => "PUT",
			Self::Delete => "DELETE",
		}
	}
}

/// One HTTP request for a [`Transport`] to send.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Request {
	pub method: Method,
	pub url: String,
	/// The whole `Authorization` header value, including `Bearer`.
	pub authorization: Secret,
	/// The `Idempotency-Key` header value, on submissions.
	pub idempotency_key: Option<String>,
	/// The JSON body.
	pub body: Option<String>,
}

/// The answer to a [`Request`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
	pub status: u16,
	/// The `Retry-After` header value, when there is one.
	pub retry_after: Option<String>,
	pub body: Vec<u8>,
}
