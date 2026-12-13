//! GitHub Actions OIDC token verification.
//!
//! The hosted commit endpoint accepts a GitHub Actions OIDC token instead of a
//! long-lived API token. The token proves the request came from a workflow run
//! for a specific repository, which the app maps to a connected installation.
//!
//! Verification:
//! 1. Fetch GitHub's OIDC JWKS from `https://token.actions.githubusercontent.com/.well-known/jwks`.
//! 2. Validate the RS256 signature against the matching JWK.
//! 3. Validate the issuer and the configured audience.
//! 4. Extract the repository claims the endpoint authorizes against.

#[cfg(test)]
#[path = "__tests__/oidc_tests.rs"]
mod tests;

use std::collections::HashMap;
use std::time::Duration;
use std::time::Instant;

use jsonwebtoken::Algorithm;
use jsonwebtoken::DecodingKey;
use jsonwebtoken::Validation;
use jsonwebtoken::decode;
use jsonwebtoken::decode_header;
use jsonwebtoken::jwk::Jwk;
use serde::Deserialize;
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::sync::Semaphore;

/// The only issuer the verifier accepts.
pub const GITHUB_ACTIONS_ISSUER: &str = "https://token.actions.githubusercontent.com";

/// Fixed audience required for `hosted_ci_decide` GitHub Actions OIDC tokens.
pub const CI_DECIDE_AUDIENCE: &str = "https://monochange.dev";

/// Clock-skew leeway in seconds applied to `exp` and `nbf` validation.
const CLOCK_LEEWAY_SECS: u64 = 60;

const JWKS_CACHE_TTL: Duration = Duration::from_secs(600);
const JWKS_RETRY_DELAY: Duration = Duration::from_secs(30);
const JWKS_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const JWKS_MAX_BYTES: usize = 64 * 1024;

/// Errors raised while verifying a GitHub Actions OIDC token.
#[derive(Debug, Error)]
pub enum OidcError {
	#[error("OIDC token is missing or malformed: {0}")]
	InvalidToken(String),
	#[error("failed to fetch GitHub OIDC signing keys: {0}")]
	Jwks(#[from] reqwest::Error),
	#[error("GitHub OIDC signing keys are not valid JSON: {0}")]
	InvalidJwks(#[from] serde_json::Error),
	#[error("GitHub OIDC signing keys exceed the response size limit")]
	JwksTooLarge,
	#[error("GitHub OIDC signing key refresh is temporarily unavailable")]
	RefreshBackoff,
	#[error("no signing key matches the token header")]
	NoMatchingKey,
	#[error("OIDC token validation failed: {0}")]
	Validation(String),
	#[error("repository `{0}` is not connected to monochange")]
	UnknownRepository(String),
}

/// The GitHub Actions OIDC claims the endpoint authorizes against.
///
/// `iss` is decoded as a scalar `String` so non-scalar / array `iss` payloads
/// fail decoding even when `jsonwebtoken` would otherwise match an array entry.
/// By contrast, `aud` arrays that contain the expected audience are valid JWT
/// per RFC 7519 and are validated by `jsonwebtoken::Validation`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OidcClaims {
	/// Token issuer (must be a scalar JSON string matching [`GITHUB_ACTIONS_ISSUER`]).
	pub iss: String,
	/// Repository full name, e.g. `owner/repo`.
	#[serde(rename = "repository")]
	pub repository: String,
	/// Numeric repository id (sent as a JSON string by GitHub Actions).
	#[serde(rename = "repository_id")]
	pub repository_id: String,
	/// Repository owner login.
	#[serde(rename = "repository_owner")]
	pub repository_owner: String,
	/// Numeric repository owner id (sent as a JSON string by GitHub Actions).
	#[serde(rename = "repository_owner_id")]
	pub repository_owner_id: String,
	/// Ref the workflow ran on, e.g. `refs/heads/main`.
	#[serde(default)]
	pub r#ref: String,
	/// Commit SHA the workflow checked out.
	#[serde(default)]
	pub sha: String,
	/// Workflow name.
	#[serde(default)]
	pub workflow: String,
	/// `owner/repo/path@ref` of the workflow definition.
	#[serde(default, rename = "job_workflow_ref")]
	pub job_workflow_ref: String,
	/// Workflow run id.
	#[serde(default, rename = "run_id")]
	pub run_id: String,
	/// Workflow run attempt.
	#[serde(default, rename = "run_attempt")]
	pub run_attempt: String,
	/// Actor that triggered the run.
	#[serde(default)]
	pub actor: String,
	/// Event name, e.g. `push`.
	#[serde(default)]
	pub event_name: String,
}

impl OidcClaims {
	/// Parse the positive numeric `repository_id` claim.
	#[must_use]
	pub fn numeric_repository_id(&self) -> Option<i64> {
		self.repository_id
			.trim()
			.parse::<i64>()
			.ok()
			.filter(|id| *id > 0)
	}

	/// Parse the positive numeric `repository_owner_id` claim.
	#[must_use]
	pub fn numeric_repository_owner_id(&self) -> Option<i64> {
		self.repository_owner_id
			.trim()
			.parse::<i64>()
			.ok()
			.filter(|id| *id > 0)
	}
}

/// A cached JWKS with its fetch time, refreshed well before keys rotate.
struct CachedJwks {
	keys_by_kid: HashMap<String, Result<DecodingKey, String>>,
	fetched_at: Instant,
}

#[derive(Default)]
struct JwksCache {
	document: Option<CachedJwks>,
	retry_after: Option<Instant>,
}

impl JwksCache {
	/// A fresh document answers even unknown key IDs without a refresh.
	fn fresh_key(&self, kid: &str) -> Option<Result<DecodingKey, OidcError>> {
		self.document
			.as_ref()
			.filter(|document| document.fetched_at.elapsed() < JWKS_CACHE_TTL)
			.map(|document| {
				document
					.keys_by_kid
					.get(kid)
					.ok_or(OidcError::NoMatchingKey)
					.and_then(|entry| entry.clone().map_err(OidcError::InvalidToken))
			})
	}
}

/// Verifies GitHub Actions OIDC tokens against GitHub's published JWKS.
pub struct OidcVerifier {
	issuer: String,
	audience: String,
	jwks_url: String,
	http: reqwest::Client,
	cache: Mutex<JwksCache>,
	refresh: Semaphore,
}

impl OidcVerifier {
	/// Build a verifier for a monochange deployment audience.
	#[must_use]
	pub fn new(audience: &str) -> Self {
		Self {
			issuer: GITHUB_ACTIONS_ISSUER.to_string(),
			audience: audience.to_string(),
			jwks_url: format!("{GITHUB_ACTIONS_ISSUER}/.well-known/jwks"),
			http: reqwest::Client::builder()
				.connect_timeout(Duration::from_secs(10))
				.timeout(JWKS_REQUEST_TIMEOUT)
				.build()
				.unwrap_or_default(),
			cache: Mutex::new(JwksCache::default()),
			refresh: Semaphore::new(1),
		}
	}

	/// Override the JWKS URL; tests point this at a local server.
	#[must_use]
	pub fn with_jwks_url(mut self, url: &str) -> Self {
		self.jwks_url = url.to_string();
		self
	}

	/// Verify an OIDC token against the verifier's default audience and require
	/// a non-empty `repository` claim.
	pub async fn verify(&self, token: &str) -> Result<OidcClaims, OidcError> {
		let claims = self.verify_with_audience(token, &self.audience).await?;

		if claims.repository.is_empty() {
			return Err(OidcError::InvalidToken(
				"token carries no repository claim".to_string(),
			));
		}

		Ok(claims)
	}

	/// Build the shared RS256 OIDC validation configuration used by both
	/// [`verify`](Self::verify) and [`verify_with_audience`](Self::verify_with_audience).
	///
	/// Explicitly requires `exp`, `nbf`, `iss`, and `aud` so tokens omitting
	/// any of those claims are rejected rather than skipped by `jsonwebtoken`'s
	/// optional-claim checks. `OidcClaims::iss` enforces a scalar string `iss`,
	/// while `aud` arrays that contain the expected audience remain accepted as
	/// valid JWT (RFC 7519).
	fn build_validation(&self, audience: &str) -> Validation {
		// GitHub signs its OIDC tokens with RS256 only. Pinning the algorithm
		// instead of trusting `header.alg` rejects algorithm-confusion tokens
		// before the signature is checked.
		let mut validation = Validation::new(Algorithm::RS256);
		validation.set_required_spec_claims(&["exp", "nbf", "iss", "aud"]);
		validation.set_issuer(std::slice::from_ref(&self.issuer));
		validation.set_audience(&[audience]);
		validation.validate_exp = true;
		validation.validate_nbf = true;
		validation.leeway = CLOCK_LEEWAY_SECS;
		validation
	}

	/// Verify an OIDC token against an explicit audience, enforcing RS256,
	/// issuer, `exp`, and `nbf` (with clock leeway) using the shared JWKS cache.
	pub async fn verify_with_audience(
		&self,
		token: &str,
		audience: &str,
	) -> Result<OidcClaims, OidcError> {
		let header =
			decode_header(token).map_err(|error| OidcError::InvalidToken(error.to_string()))?;
		let Some(kid) = header.kid else {
			return Err(OidcError::InvalidToken(
				"token header has no key id".to_string(),
			));
		};
		let key = self.jwk_for_kid(&kid).await?;
		let validation = self.build_validation(audience);
		let data = decode::<OidcClaims>(token, &key, &validation).map_err(|error| {
			OidcError::Validation(format!(
				"token rejected (issuer `{}`, audience `{audience}`): {error}",
				self.issuer,
			))
		})?;

		Ok(data.claims)
	}

	async fn jwk_for_kid(&self, kid: &str) -> Result<DecodingKey, OidcError> {
		let cached = self.cache.lock().await.fresh_key(kid);

		if let Some(key) = cached {
			return key;
		}

		// One request owns the refresh; no cache data lock spans network work.
		let _permit = self
			.refresh
			.acquire()
			.await
			.unwrap_or_else(|_| panic!("the private JWKS refresh gate is never closed"));
		{
			let mut cache = self.cache.lock().await;

			if let Some(key) = cache.fresh_key(kid) {
				return key;
			}

			if cache
				.retry_after
				.is_some_and(|deadline| Instant::now() < deadline)
			{
				return Err(OidcError::RefreshBackoff);
			}

			// Cancellation must also leave a deadline for the next owner.
			cache.retry_after = Some(Instant::now() + JWKS_RETRY_DELAY);
		}

		let fetched = self.fetch_signing_keys().await;
		let mut cache = self.cache.lock().await;
		cache.retry_after = Some(Instant::now() + JWKS_RETRY_DELAY);
		let keys_by_kid = fetched?;
		let key = keys_by_kid.get(kid).cloned();
		cache.document = Some(CachedJwks {
			keys_by_kid,
			fetched_at: Instant::now(),
		});
		cache.retry_after = None;

		key.ok_or(OidcError::NoMatchingKey)?
			.map_err(OidcError::InvalidToken)
	}

	async fn fetch_signing_keys(
		&self,
	) -> Result<HashMap<String, Result<DecodingKey, String>>, OidcError> {
		let mut response = self
			.http
			.get(&self.jwks_url)
			.timeout(JWKS_REQUEST_TIMEOUT)
			.send()
			.await?
			.error_for_status()?;
		let mut bytes = Vec::new();

		while let Some(chunk) = response.chunk().await? {
			if chunk.len() > JWKS_MAX_BYTES - bytes.len() {
				return Err(OidcError::JwksTooLarge);
			}

			bytes.extend_from_slice(&chunk);
		}

		let document: JwksDocument = serde_json::from_slice(&bytes)?;

		Ok(document
			.keys
			.into_iter()
			.filter_map(|jwk| {
				let kid = jwk.common.key_id.clone()?;
				let key = DecodingKey::from_jwk(&jwk).map_err(|error| error.to_string());
				Some((kid, key))
			})
			.collect())
	}
}

#[derive(Debug, Deserialize)]
struct JwksDocument {
	keys: Vec<Jwk>,
}
