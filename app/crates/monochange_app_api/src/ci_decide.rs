//! Core authentication, rate-limiting, validation, and provider-proxy logic
//! for the hosted `hosted_ci_decide` RPC operation (`POST /api/hosted_ci_decide`).
//!
//! GitHub Actions workflows authenticate exclusively with an OIDC JWT (`aud =
//! https://monochange.dev`). [`authenticate`] verifies the token, matches the
//! numeric `repository_id` claim to an installed repository, and enforces the
//! 60 requests / hour per-repository quota before any request body byte is
//! read. [`decide`] then validates the decoded request, resolves and unseals
//! the repository's configured AI model key (organization key first, then
//! linked user key), calls the configured OpenAI-compatible provider, and
//! returns the parsed `{job: {run, reason}}` decisions. The API key never
//! leaves the server.

#[cfg(test)]
#[path = "__tests__/ci_decide_tests.rs"]
mod tests;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use governor::Quota;
use governor::RateLimiter;
use governor::clock::DefaultClock;
use governor::state::keyed::DefaultKeyedStateStore;
use monochange_app_db::model_keys::ModelKeyRecord;
use monochange_app_db::model_keys::RepositoryModelLookup;
use monochange_shared::ModelProvider;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::AppState;
use crate::model_proxy::JobDecision;
use crate::model_proxy::ModelProxyError;
use crate::model_proxy::ProxyMessage;
use crate::oidc::CI_DECIDE_AUDIENCE;
use crate::token_vault::VaultPurpose;

/// Maximum accepted request body size (256 KiB).
pub const CI_DECIDE_MAX_BODY_BYTES: usize = 256 * 1024;

/// Maximum number of job ids per request.
pub const CI_DECIDE_MAX_JOBS: usize = 200;

/// Maximum length of one job id.
pub const CI_DECIDE_MAX_JOB_ID_LEN: usize = 100;

/// Sustained per-repository hourly request quota (60 requests / hour).
pub const CI_DECIDE_PER_HOUR_LIMIT: u32 = 60;

/// Supported protocol version.
const SUPPORTED_VERSION: u32 = 1;

/// Prune idle repository buckets every N checks so the keyed store stays
/// bounded even if a caller does not spawn the background cleanup task.
const PRUNE_EVERY_N_CHECKS: u64 = 1024;

type RepoLimiter = RateLimiter<i64, DefaultKeyedStateStore<i64>, DefaultClock>;

/// In-process per-repository rate limiter for `hosted_ci_decide`.
#[derive(Clone)]
pub struct CiDecideRateLimiter {
	limiter: Arc<RepoLimiter>,
	checks: Arc<AtomicU64>,
}

impl std::fmt::Debug for CiDecideRateLimiter {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("CiDecideRateLimiter")
			.finish_non_exhaustive()
	}
}

impl Default for CiDecideRateLimiter {
	fn default() -> Self {
		Self::new(CI_DECIDE_PER_HOUR_LIMIT)
	}
}

impl CiDecideRateLimiter {
	/// Create a per-repository hourly limiter with `per_hour` burst capacity.
	#[must_use]
	pub fn new(per_hour: u32) -> Self {
		let count = NonZeroU32::new(per_hour.max(1))
			.unwrap_or_else(|| unreachable!("max(1) is always non-zero"));
		let quota = Quota::per_hour(count).allow_burst(count);
		Self {
			limiter: Arc::new(RateLimiter::keyed(quota)),
			checks: Arc::new(AtomicU64::new(0)),
		}
	}

	/// Create a per-repository limiter with an explicit quota (used by tests to
	/// exercise key expiry and pruning without waiting an hour).
	#[must_use]
	pub fn with_quota(quota: Quota) -> Self {
		Self {
			limiter: Arc::new(RateLimiter::keyed(quota)),
			checks: Arc::new(AtomicU64::new(0)),
		}
	}

	/// Consume one request token for `github_repo_id`.
	#[must_use]
	pub fn check(&self, github_repo_id: i64) -> bool {
		let count = self.checks.fetch_add(1, Ordering::Relaxed) + 1;

		if count.is_multiple_of(PRUNE_EVERY_N_CHECKS) {
			self.retain_recent();
		}

		self.limiter.check_key(&github_repo_id).is_ok()
	}

	/// Drop buckets whose quota has refilled and reclaim excess map capacity.
	pub fn retain_recent(&self) {
		self.limiter.retain_recent();
		self.limiter.shrink_to_fit();
	}

	/// Number of repository keys currently retained in the in-memory store.
	#[must_use]
	pub fn tracked_keys(&self) -> usize {
		self.limiter.len()
	}

	/// Drop idle repository buckets every `interval` for as long as the server runs.
	pub fn spawn_cleanup(&self, interval: Duration) -> tokio::task::JoinHandle<()> {
		let limiter = self.clone();
		tokio::spawn(async move {
			let mut ticks = tokio::time::interval(interval);
			loop {
				ticks.tick().await;
				limiter.retain_recent();
			}
		})
	}
}

/// Request payload accepted by `hosted_ci_decide`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CiDecideRequest {
	pub version: u32,
	pub jobs: Vec<String>,
	pub messages: Vec<ProxyMessage>,
}

/// Success response body returned by `hosted_ci_decide`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CiDecideResponse {
	pub provider: String,
	pub model: String,
	pub decisions: BTreeMap<String, JobDecision>,
}

/// Machine-readable error payload returned by `hosted_ci_decide`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiDecideError {
	pub status: u16,
	pub error: String,
	pub message: String,
}

impl CiDecideError {
	/// Build one structured error from an HTTP status, stable error code, and
	/// fixed human-readable message.
	#[must_use]
	pub fn new(status: StatusCode, error: &'static str, message: impl Into<String>) -> Self {
		Self {
			status: status.as_u16(),
			error: error.to_owned(),
			message: message.into(),
		}
	}

	/// Build a `429 rate_limited` error matching the `hosted_ci_decide` error
	/// contract (shared with the per-IP rate limiter).
	#[must_use]
	pub fn rate_limited(message: impl Into<String>) -> Self {
		Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", message)
	}

	/// HTTP status code associated with this error.
	#[must_use]
	pub fn status_code(&self) -> StatusCode {
		StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_GATEWAY)
	}
}

/// Verified workflow caller produced by [`authenticate`] and passed to
/// [`decide`] through request extensions.
///
/// Kept completely distinct from [`crate::release_api::Caller`] so a CI decide
/// caller cannot invoke hosted release operations and a hosted release caller
/// cannot invoke `hosted_ci_decide`.
#[derive(Clone)]
pub struct CiDecideCaller {
	github_repo_id: i64,
	configured_key: Option<ModelKeyRecord>,
}

impl std::fmt::Debug for CiDecideCaller {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("CiDecideCaller")
			.field("github_repo_id", &self.github_repo_id)
			.field("has_configured_key", &self.configured_key.is_some())
			.finish()
	}
}

/// Validate a single job id against `^[A-Za-z0-9_.-]{1,100}$`.
#[must_use]
pub fn is_valid_job_id(id: &str) -> bool {
	!id.is_empty()
		&& id.len() <= CI_DECIDE_MAX_JOB_ID_LEN
		&& id
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

fn validate_jobs(jobs: &[String]) -> Result<(), String> {
	if jobs.is_empty() || jobs.len() > CI_DECIDE_MAX_JOBS {
		return Err(format!(
			"`jobs` must contain between 1 and {CI_DECIDE_MAX_JOBS} job ids"
		));
	}

	if let Some((index, _)) = jobs
		.iter()
		.enumerate()
		.find(|(_, job)| !is_valid_job_id(job))
	{
		return Err(format!("invalid job id at index {index}"));
	}

	Ok(())
}

fn validate_messages(messages: &[ProxyMessage]) -> Result<(), String> {
	if messages.is_empty() {
		return Err("`messages` must not be empty".to_owned());
	}

	if let Some((index, _)) = messages
		.iter()
		.enumerate()
		.find(|(_, message)| !matches!(message.role.as_str(), "system" | "user"))
	{
		return Err(format!(
			"message role at index {index} is not allowed; only `system` and `user` are accepted"
		));
	}

	Ok(())
}

/// Validate a decoded [`CiDecideRequest`] against the fixed endpoint contract.
pub fn validate_request(request: &CiDecideRequest) -> Result<(), String> {
	if request.version != SUPPORTED_VERSION {
		return Err(format!(
			"unsupported request version `{}`; expected `{SUPPORTED_VERSION}`",
			request.version
		));
	}

	validate_jobs(&request.jobs)?;
	validate_messages(&request.messages)?;
	Ok(())
}

/// Authenticate a `hosted_ci_decide` workflow caller before any request body
/// byte is read.
///
/// Enforces the exact security order:
/// 1. Verify the GitHub Actions OIDC JWT strictly against `https://monochange.dev`
///    (`MONOCHANGE_TOKEN` and `MONOCHANGE_OIDC_AUDIENCE` are never accepted).
/// 2. Confirm the repository has an active monochange GitHub App installation.
/// 3. Enforce the 60 requests / hour per-repository rate limit.
pub async fn authenticate(
	state: &AppState,
	headers: &HeaderMap,
) -> Result<CiDecideCaller, CiDecideError> {
	// 1. Authenticate GitHub Actions OIDC JWT before reading the body.
	let bearer = headers
		.get(AUTHORIZATION)
		.and_then(|value| value.to_str().ok())
		.and_then(|value| value.strip_prefix("Bearer "))
		.filter(|token| !token.is_empty())
		.ok_or_else(|| {
			CiDecideError::new(
				StatusCode::UNAUTHORIZED,
				"invalid_token",
				"missing or malformed Authorization: Bearer OIDC token",
			)
		})?;

	let claims = state
		.oidc
		.verify_with_audience(bearer, CI_DECIDE_AUDIENCE)
		.await
		.map_err(|_| {
			CiDecideError::new(
				StatusCode::UNAUTHORIZED,
				"invalid_token",
				"GitHub Actions OIDC token verification failed",
			)
		})?;

	let github_repo_id = claims.numeric_repository_id().ok_or_else(|| {
		CiDecideError::new(
			StatusCode::UNAUTHORIZED,
			"invalid_token",
			"OIDC token carries no numeric repository_id claim",
		)
	})?;

	let github_owner_id = claims.numeric_repository_owner_id().ok_or_else(|| {
		CiDecideError::new(
			StatusCode::UNAUTHORIZED,
			"invalid_token",
			"OIDC token carries no numeric repository_owner_id claim",
		)
	})?;

	// 2. Confirm the repository is installed under the token's owner before
	// buffering the body.
	let lookup = monochange_app_db::model_keys::resolve_key_for_github_repository(
		&state.db,
		github_repo_id,
		github_owner_id,
	)
	.await
	.map_err(|error| {
		tracing::error!(error = %monochange_app_db::describe(&error), github_repo_id, "repository model key lookup failed");
		CiDecideError::new(
			StatusCode::BAD_GATEWAY,
			"provider_failed",
			"repository configuration lookup failed",
		)
	})?;

	let configured_key = match lookup {
		RepositoryModelLookup::NotInstalled => {
			return Err(CiDecideError::new(
				StatusCode::FORBIDDEN,
				"repository_not_installed",
				"repository does not have the monochange GitHub App installed",
			));
		}
		RepositoryModelLookup::OwnerMismatch {
			repository_id,
			installation_id,
			stored_account_id,
		} => {
			tracing::warn!(
				github_repo_id,
				repository_id,
				installation_id,
				claimed_owner_id = github_owner_id,
				stored_account_id = ?stored_account_id,
				"CI decide rejected: repository owner does not match stored installation account"
			);
			return Err(CiDecideError::new(
				StatusCode::FORBIDDEN,
				"repository_not_installed",
				"repository does not have the monochange GitHub App installed",
			));
		}
		RepositoryModelLookup::Installed { key, .. } => key.map(|boxed| *boxed),
	};

	// 3. Enforce the 60 requests / hour per-repository rate limit before
	// buffering or parsing the body so invalid bodies are never free.
	if !state.ci_decide_rate_limiter.check(github_repo_id) {
		return Err(CiDecideError::rate_limited(
			"repository exceeded the 60 requests per hour limit",
		));
	}

	Ok(CiDecideCaller {
		github_repo_id,
		configured_key,
	})
}

/// Execute the `hosted_ci_decide` decision request for a caller verified by
/// [`authenticate`].
pub async fn decide(
	state: &AppState,
	caller: &CiDecideCaller,
	request: CiDecideRequest,
) -> Result<CiDecideResponse, CiDecideError> {
	// 1. Validate the decoded request against the fixed contract.
	validate_request(&request).map_err(|message| {
		CiDecideError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request", message)
	})?;

	// 2. Require a resolved model key (org key for organization repositories,
	// linked personal key for personal user repositories).
	let key_record = caller.configured_key.as_ref().ok_or_else(|| {
		CiDecideError::new(
			StatusCode::NOT_FOUND,
			"no_model_configured",
			"no AI model key is configured for this repository or its organization",
		)
	})?;

	let provider = ModelProvider::parse(&key_record.provider).ok_or_else(|| {
		CiDecideError::new(
			StatusCode::BAD_GATEWAY,
			"provider_failed",
			"configured provider is not supported",
		)
	})?;

	// 3. Unseal the key under the ModelKey AAD and forward the decision request.
	let api_key = state
		.token_vault
		.open_with_purpose(&key_record.sealed_api_key, VaultPurpose::ModelKey)
		.map_err(|_| {
			tracing::warn!(
				key_id = key_record.id,
				github_repo_id = caller.github_repo_id,
				"stored model key could not be unsealed"
			);
			CiDecideError::new(
				StatusCode::BAD_GATEWAY,
				"provider_failed",
				"configured model key could not be decrypted",
			)
		})?;

	let decisions = crate::model_proxy::request_ci_decisions_with_client(
		provider,
		key_record.base_url.as_deref(),
		&key_record.model,
		api_key,
		&request.jobs,
		&request.messages,
		&state.model_proxy_overrides,
		state.preset_model_http.as_ref(),
	)
	.await
	.map_err(|error| {
		let message = match &error {
			ModelProxyError::UpstreamStatus(status) => {
				let code = status.as_u16();
				let reason = match code {
					402 => "the provider reports no balance",
					401 | 403 => "the provider rejected the key",
					429 => "the provider rate-limited the request",
					_ => "provider request failed",
				};
				format!("AI provider returned HTTP {code}: {reason}")
			}
			_ => "provider request failed".to_owned(),
		};
		tracing::warn!(
			key_id = key_record.id,
			provider = provider.as_str(),
			github_repo_id = caller.github_repo_id,
			%error,
			"CI decide provider call failed"
		);
		CiDecideError::new(StatusCode::BAD_GATEWAY, "provider_failed", message)
	})?;

	// 4. Record successful usage timestamp without failing the caller if the
	// touch write encounters a transient DB error.
	if let Err(error) =
		monochange_app_db::model_keys::touch_last_used(&state.db, key_record.id).await
	{
		tracing::warn!(
			key_id = key_record.id,
			error = %monochange_app_db::describe(&error),
			"failed to update model key last_used_at"
		);
	}

	Ok(CiDecideResponse {
		provider: provider.as_str().to_owned(),
		model: key_record.model.clone(),
		decisions,
	})
}
