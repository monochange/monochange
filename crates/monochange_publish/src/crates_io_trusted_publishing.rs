//! Read crates.io trusted-publishing configuration through the first-party API.
//!
//! The authenticated lookup carries `CARGO_REGISTRY_TOKEN`, so it never uses an
//! environment-overridable registry endpoint and never follows redirects.
//! Requests are paced to one per second because readiness can check hundreds
//! of crates. Errors report status codes only: response bodies and tokens
//! never reach logs or report diagnostics.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;
use std::time::Instant;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use reqwest::Client;
use reqwest::StatusCode;
use reqwest::header::AUTHORIZATION;
use reqwest::header::HeaderValue;
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde::Serialize;
use urlencoding::encode;

/// Environment variable holding the crates.io API token for the strict check.
///
/// Use a dedicated crates.io API token scoped to the `trusted_publishing`
/// endpoint and the checked crates. That endpoint scope is privileged because
/// it can manage publisher records, so treat the token as a secret and keep it
/// out of untrusted workflow code.
pub const CARGO_REGISTRY_TOKEN_ENV: &str = "CARGO_REGISTRY_TOKEN";

/// Fixed first-party crates.io API base for authenticated trusted-publishing reads.
pub const CRATES_IO_TRUSTED_PUBLISHING_API_BASE: &str = "https://crates.io/api/v1";

/// crates.io asks API clients to make at most one request per second.
pub const CRATES_IO_TRUSTED_PUBLISHING_MIN_INTERVAL: Duration = Duration::from_secs(1);

const CRATES_IO_TRUSTED_PUBLISHING_CONFIGS_PATH: &str = "trusted_publishing/github_configs";

/// One GitHub trusted-publishing configuration returned by crates.io.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CratesIoGitHubTrustedPublisher {
	pub repository_owner: String,
	pub repository_name: String,
	pub workflow_filename: String,
	#[serde(default)]
	pub environment: Option<String>,
}

#[derive(Deserialize)]
struct GitHubConfigsResponse {
	github_configs: Vec<GitHubConfigRecord>,
}

#[derive(Deserialize)]
struct GitHubConfigRecord {
	/// crates.io calls this field `crate`. It is required so a missing or
	/// mismatched crate name fails closed instead of satisfying another crate.
	#[serde(rename = "crate")]
	crate_name: String,
	repository_owner: String,
	repository_name: String,
	workflow_filename: String,
	#[serde(default)]
	environment: Option<String>,
}

/// Build the no-redirect HTTP client used for authenticated crates.io reads.
///
/// Unlike general registry lookups, this client must never send
/// `CARGO_REGISTRY_TOKEN` to a redirect target.
pub fn crates_io_trusted_publishing_client() -> MonochangeResult<Client> {
	// Keep in step with `registry_client`; rustls 0.23.48 deprecated
	// `ring::default_provider` for post-quantum migration reasons, while
	// monochange intentionally stays on `ring` for cross-compilation and
	// license policy.
	#[allow(deprecated)]
	let _ = rustls::crypto::ring::default_provider().install_default();

	Client::builder()
		.user_agent(format!("monochange/{}", env!("CARGO_PKG_VERSION")))
		.redirect(Policy::none())
		.connect_timeout(Duration::from_secs(30))
		.timeout(Duration::from_secs(60))
		.build()
		// patch-coverage:ignore-start -- HTTP client build failure requires a broken TLS/network environment.
		.map_err(|_| {
			MonochangeError::Discovery(
				"crates.io trusted publisher lookup client failed to initialize".to_string(),
			)
		})
	// patch-coverage:ignore-end
}

/// Pace crates.io API requests to at most one per interval.
#[derive(Debug, Clone)]
pub struct CratesIoRequestPacer {
	min_interval: Duration,
	next_allowed: Option<Instant>,
}

impl CratesIoRequestPacer {
	/// Create a pacer with the minimum delay between request starts.
	#[must_use]
	pub fn new(min_interval: Duration) -> Self {
		Self {
			min_interval,
			next_allowed: None,
		}
	}

	/// Return how long to wait before starting a request at `now`.
	#[must_use]
	pub fn delay(&self, now: Instant) -> Duration {
		self.next_allowed.map_or(Duration::ZERO, |next_allowed| {
			next_allowed.saturating_duration_since(now)
		})
	}

	/// Record that a request started at `now`.
	pub fn record_request(&mut self, now: Instant) {
		self.next_allowed = now.checked_add(self.min_interval);
	}
}

/// Client for authenticated crates.io trusted-publishing configuration reads.
///
/// Construct the production client with [`Self::first_party`]. Tests inject a
/// local transport with [`Self::with_transport`].
pub struct CratesIoTrustedPublishingClient {
	client: Client,
	base_url: String,
	token: Option<String>,
	pacer: CratesIoRequestPacer,
}

impl fmt::Debug for CratesIoTrustedPublishingClient {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("CratesIoTrustedPublishingClient")
			.field("base_url", &self.base_url)
			.field("token", &self.token.as_ref().map(|_| "<redacted>"))
			.field("pacer", &self.pacer)
			.finish_non_exhaustive()
	}
}

impl CratesIoTrustedPublishingClient {
	/// Create a client for the fixed first-party crates.io endpoint.
	///
	/// # Errors
	///
	/// Returns [`MonochangeError`] when the HTTP client cannot be initialized.
	pub fn first_party(env_map: &BTreeMap<String, String>) -> MonochangeResult<Self> {
		let client = crates_io_trusted_publishing_client()?;

		Ok(Self::new(
			client,
			CRATES_IO_TRUSTED_PUBLISHING_API_BASE,
			env_map,
			CRATES_IO_TRUSTED_PUBLISHING_MIN_INTERVAL,
		))
	}

	/// Create a client against an injected transport for tests.
	#[doc(hidden)]
	#[must_use]
	pub fn with_transport(
		client: Client,
		base_url: impl Into<String>,
		env_map: &BTreeMap<String, String>,
	) -> Self {
		Self::new(
			client,
			base_url,
			env_map,
			CRATES_IO_TRUSTED_PUBLISHING_MIN_INTERVAL,
		)
	}

	/// Override the request pacing interval, for tests that use a fast mock.
	#[doc(hidden)]
	#[must_use]
	pub fn with_min_interval(mut self, min_interval: Duration) -> Self {
		self.pacer = CratesIoRequestPacer::new(min_interval);
		self
	}

	fn new(
		client: Client,
		base_url: impl Into<String>,
		env_map: &BTreeMap<String, String>,
		min_interval: Duration,
	) -> Self {
		let token = env_map
			.get(CARGO_REGISTRY_TOKEN_ENV)
			.map(|value| value.trim().to_string())
			.filter(|value| !value.is_empty());

		Self {
			client,
			base_url: base_url.into(),
			token,
			pacer: CratesIoRequestPacer::new(min_interval),
		}
	}

	/// Return the GitHub trusted-publishing configurations for `package_name`.
	///
	/// # Errors
	///
	/// Returns [`MonochangeError`] when the token is missing or invalid, the
	/// request fails or is redirected, crates.io does not answer successfully,
	/// or the response does not contain a readable `github_configs` array.
	pub async fn github_configs(
		&mut self,
		package_name: &str,
	) -> MonochangeResult<Vec<CratesIoGitHubTrustedPublisher>> {
		let token = self.token.as_deref().ok_or_else(|| {
			MonochangeError::Config(format!(
				"`{CARGO_REGISTRY_TOKEN_ENV}` is required to verify the crates.io trusted publisher for `{package_name}`; set a scoped crates.io API token with the `trusted_publishing` endpoint scope in the trusted publish workflow"
			))
		})?;

		let delay = self.pacer.delay(Instant::now());
		if !delay.is_zero() {
			tokio::time::sleep(delay).await;
		}
		self.pacer.record_request(Instant::now());

		fetch_github_configs(&self.client, &self.base_url, token, package_name).await
	}
}

async fn fetch_github_configs(
	client: &Client,
	base_url: &str,
	token: &str,
	package_name: &str,
) -> MonochangeResult<Vec<CratesIoGitHubTrustedPublisher>> {
	let url = format!(
		"{}/{CRATES_IO_TRUSTED_PUBLISHING_CONFIGS_PATH}?crate={}",
		base_url.trim_end_matches('/'),
		encode(package_name)
	);
	let mut authorization = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
		MonochangeError::Config(format!(
			"`{CARGO_REGISTRY_TOKEN_ENV}` is not a valid HTTP header value for the crates.io trusted publisher lookup for `{package_name}`"
		))
	})?;
	authorization.set_sensitive(true);

	let response = client
		.get(&url)
		.header(AUTHORIZATION, authorization)
		.send()
		.await
		.map_err(|_| {
			lookup_error(
				package_name,
				"request failed; check network access to crates.io and rerun",
			)
		})?;
	let status = response.status();

	if status.is_redirection() {
		return Err(lookup_error(
			package_name,
			&format!(
				"returned redirect status {}; redirects are not accepted for authenticated crates.io requests",
				status.as_u16()
			),
		));
	}

	if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
		return Err(lookup_error(
			package_name,
			&format!(
				"failed with HTTP status {}; verify `{CARGO_REGISTRY_TOKEN_ENV}` is a scoped crates.io API token with the `trusted_publishing` endpoint scope and access to `{package_name}`",
				status.as_u16()
			),
		));
	}

	if !status.is_success() {
		return Err(lookup_error(
			package_name,
			&format!(
				"failed with HTTP status {}; rerun when crates.io responds",
				status.as_u16()
			),
		));
	}

	let response = response
		.json::<GitHubConfigsResponse>()
		.await
		.map_err(|_| {
			lookup_error(
				package_name,
				"returned an unreadable response (expected a `github_configs` array)",
			)
		})?;

	let mut publishers = Vec::with_capacity(response.github_configs.len());

	for record in response.github_configs {
		if record.crate_name != package_name {
			return Err(lookup_error(
				package_name,
				&format!(
					"returned a trusted-publisher configuration for crate `{}` instead of `{package_name}`; refusing mismatched registry data",
					record.crate_name
				),
			));
		}

		publishers.push(CratesIoGitHubTrustedPublisher {
			repository_owner: record.repository_owner,
			repository_name: record.repository_name,
			workflow_filename: record.workflow_filename,
			environment: record.environment,
		});
	}

	Ok(publishers)
}

fn lookup_error(package_name: &str, reason: &str) -> MonochangeError {
	MonochangeError::Discovery(format!(
		"crates.io trusted publisher lookup for `{package_name}` {reason}"
	))
}

#[cfg(test)]
#[path = "__tests__/crates_io_trusted_publishing_tests.rs"]
mod tests;
