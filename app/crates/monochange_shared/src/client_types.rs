//! Pure wire DTOs for client session handoff, available without the crypto/URL
//! dependencies of the `client` feature so browser WASM entries stay lean.

use std::fmt;

use serde::Deserialize;
use serde::Serialize;

use crate::auth::SessionUser;

/// Which non-browser surface is asking for a client session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
	Native,
	Extension,
}

impl ClientKind {
	/// The wire name sent in the browser handoff query and token request.
	#[must_use]
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Native => "native",
			Self::Extension => "extension",
		}
	}

	/// Parse a wire name, rejecting anything the server did not register.
	#[must_use]
	pub fn parse(value: &str) -> Option<Self> {
		match value {
			"native" => Some(Self::Native),
			"extension" => Some(Self::Extension),
			_ => None,
		}
	}
}

impl fmt::Display for ClientKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// A one-time code exchange request from a native guest or the extension.
///
/// The code is single-use and short-lived; the verifier proves the caller
/// generated the PKCE challenge that approval bound to the code.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ClientTokenRequest {
	pub client: ClientKind,
	pub code: String,
	pub code_verifier: String,
	pub redirect_uri: String,
}

impl fmt::Debug for ClientTokenRequest {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("ClientTokenRequest")
			.field("client", &self.client)
			.field("code", &"[redacted]")
			.field("code_verifier", &"[redacted]")
			.field("redirect_uri", &self.redirect_uri)
			.finish()
	}
}

/// The opaque credential a client keeps after a successful exchange.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ClientSession {
	/// Stable identifier the browser can list and revoke.
	pub id: String,
	/// Opaque bearer token. Never a cookie and never a GitHub token.
	pub access_token: String,
	/// Unix seconds when the token stops resolving.
	pub expires_at: i64,
	pub user: SessionUser,
}

impl fmt::Debug for ClientSession {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("ClientSession")
			.field("id", &self.id)
			.field("access_token", &"[redacted]")
			.field("expires_at", &self.expires_at)
			.field("user", &self.user)
			.finish()
	}
}

/// A client session as the browser sees it, without the bearer token.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ClientSessionInfo {
	pub id: String,
	pub client: ClientKind,
	/// Unix seconds when the session was created.
	pub created_at: i64,
	/// Unix seconds of the last successful use, when one has happened.
	pub last_used_at: Option<i64>,
	/// Unix seconds when the session stops resolving.
	pub expires_at: i64,
}

/// The consent preview returned before the browser approves a connection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ConnectPreview {
	/// Registered callback containing only `access_denied` and the validated state.
	pub denial_url: String,
	pub user: SessionUser,
	pub client: ClientKind,
}
