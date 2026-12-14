//! API layer — session management, JWT auth, middleware.
//!
//! Provides:
//! - JWT token creation and verification
//! - Session cookie management
//! - GitHub App authentication, webhook verification, and OIDC verification
//! - Hosted release commit and release request endpoints
//! - The public contributor task API

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;

pub mod ci_decide;
pub mod client_auth;
mod config;
pub mod embedded_api;
pub mod feedback;
pub mod github_app;
pub mod model_proxy;
pub mod oauth;
pub mod oidc;
pub mod release_api;
pub mod release_cut_setup;
pub mod sessions;
pub mod tasks_api;

pub mod token_vault;
pub mod webhooks;
pub mod workflow_api;

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use axum::routing::post;
use chrono::Duration;
use chrono::Utc;
use jsonwebtoken::DecodingKey;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use jsonwebtoken::Validation;
use jsonwebtoken::decode;
use jsonwebtoken::encode;
use serde::Deserialize;
use serde::Serialize;

/// Typed secrets generated from `app/monosecret.toml` at compile time.
pub mod secrets {
	// patch-coverage:ignore-start -- macro-generated loaders and setters are attributed to this line; `load_app_secrets` tests exercise the typed `load()` path the app uses.
	monosecret_derive::declare_secrets!("../../monosecret.toml");
	// patch-coverage:ignore-end
}

pub use secrets::Monosecret as AppSecrets;

/// The access reason recorded in Monosecret's audit log, and the one that
/// satisfies the manifest's `require_reason` policy.
const APP_SECRETS_REASON: &str = "start the monochange.dev server";

/// Load application secrets through the Monosecret SDK, recording the server
/// start as the access reason.
///
/// Pass `AppSecrets::builder()` to resolve the profile the environment selects:
/// Monosecret finds `monosecret.toml` by walking up from the working directory
/// and reads the profile from `MONOSECRET_PROFILE`. Each profile routes its own
/// secrets, so production reads the shared 1Password item while development
/// and CI stay on local sources. Tests pin a profile and a local store on the
/// builder instead.
pub fn load_app_secrets(
	builder: secrets::MonosecretBuilder,
) -> Result<monosecret::Resolved<AppSecrets>, monosecret::MonosecretError> {
	builder.with_reason(APP_SECRETS_REASON).load()
}

/// Largest hosted release commit request body the app accepts.
///
/// A request that uploads file contents carries the whole text of every file
/// the release changes; monochange's own grouped release is about 3 MiB. The
/// body is only read after the caller's credentials are verified.
pub const RELEASE_COMMIT_BODY_LIMIT: usize = 8 * 1024 * 1024;

/// Largest hosted release pull request body the app accepts, matching
/// axum's default.
pub const RELEASE_REQUEST_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// The machine-to-machine API routes served by the app.
///
/// The router owns its state so it can be merged into the Leptos router
/// without coupling the bot endpoints to the SSR state type.
pub fn api_router(state: AppState) -> Router<()> {
	Router::new()
		.merge(embedded_api::iframe_router())
		.merge(client_auth::handoff_router())
		.merge(
			embedded_api::router().layer(axum::middleware::from_fn_with_state(
				state.clone(),
				embedded_api::cors,
			)),
		)
		.route("/api/github/webhooks", post(webhooks::github_webhook))
		.route(
			"/api/release-commits",
			post(release_api::create_release_commit),
		)
		.route(
			"/api/release-requests",
			post(release_api::publish_release_request),
		)
		.route(
			"/api/workflow-dispatches",
			post(workflow_api::dispatch_workflow),
		)
		.route(
			"/api/projects/{organization}/{project}/tasks",
			get(tasks_api::list_tasks),
		)
		.route(
			"/api/projects/{organization}/{project}/tasks/{task}",
			get(tasks_api::show_task),
		)
		.with_state(state)
}

/// JWT claims stored in the session token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
	/// Subject = user's DB id
	pub sub: i32,
	/// GitHub user ID
	pub github_id: i64,
	/// GitHub login
	pub github_login: String,
	/// Expiration timestamp
	pub exp: usize,
	/// Issued at timestamp
	pub iat: usize,
	/// The user's `session_epoch` when this token was minted. Old tokens
	/// without the field deserialize as `0`, so they stay valid until the
	/// first global sign-out increments the epoch.
	#[serde(default)]
	pub epoch: i64,
}

/// Create a JWT for a user session at the user's current `session_epoch`.
pub fn create_token(
	secret: &str,
	user_id: i32,
	github_id: i64,
	github_login: &str,
	epoch: i64,
) -> Result<String, jsonwebtoken::errors::Error> {
	let now = Utc::now();
	let exp = now + Duration::days(7);

	let claims = Claims {
		sub: user_id,
		github_id,
		github_login: github_login.to_string(),
		exp: exp.timestamp() as usize,
		iat: now.timestamp() as usize,
		epoch,
	};

	encode(
		&Header::default(),
		&claims,
		&EncodingKey::from_secret(secret.as_bytes()),
	)
}

/// Verify a JWT and extract claims.
pub fn verify_token(secret: &str, token: &str) -> Result<Claims, StatusCode> {
	decode::<Claims>(
		token,
		&DecodingKey::from_secret(secret.as_bytes()),
		&Validation::default(),
	)
	.map(|data| data.claims)
	.map_err(|_| StatusCode::UNAUTHORIZED)
}

/// Application state shared across requests.
#[derive(Clone)]
pub struct AppState {
	/// Optional deployment-configured model; tests may inject a mock provider.
	pub feedback_assistant: Option<embedded_api::AssistantConfig>,
	pub db: monochange_app_db::DbPool,
	pub secrets: Arc<AppSecrets>,
	pub jwt_secret: String,
	pub github_client_id: String,
	pub github_client_secret: String,
	/// GitHub's OAuth web origin, separated from the API origin.
	pub github_oauth_origin: String,
	/// Exact callback registered for GitHub App user authorization.
	pub github_callback_url: String,
	/// GitHub API origin used for authenticated user requests.
	pub github_api_origin: String,
	/// GitHub App credentials for the monochange bot; `None` in development.
	pub github_app: Option<github_app::GitHubAppAuth>,
	/// OIDC audience required in GitHub Actions tokens.
	pub oidc_audience: String,
	/// Verifier for GitHub Actions OIDC tokens, shared so the JWKS it fetches
	/// is cached across requests.
	pub oidc: Arc<oidc::OidcVerifier>,
	/// `MONOCHANGE_TOKEN` accepted by the hosted release endpoints; `None`
	/// requires GitHub Actions OIDC.
	pub api_token: Option<String>,
	/// Repositories the `MONOCHANGE_TOKEN` may act on, from
	/// `MONOCHANGE_TOKEN_REPOSITORIES` (`owner/repo` entries separated by
	/// commas or whitespace, compared case-insensitively). `None` leaves the
	/// token unable to act anywhere, so the shared token never becomes a
	/// deployment-wide credential by accident.
	pub api_token_repositories: Option<std::collections::HashSet<String>>,
	/// Seals GitHub OAuth tokens before they reach the database.
	pub token_vault: Arc<token_vault::TokenVault>,
	/// Shared HTTP client for GitHub API calls.
	pub http: reqwest::Client,
	/// Serialize refresh-token rotation so one browser session cannot invalidate another request.
	pub github_token_refresh_lock: Arc<tokio::sync::Mutex<()>>,
	/// Bound provider work even when callbacks arrive from many addresses.
	pub oauth_exchange_slots: Arc<tokio::sync::Semaphore>,
	/// Exact redirect URIs the native handoff may return to.
	pub native_redirect_uris: Vec<String>,
	/// Exact redirect URIs the extension handoff may return to. Empty until an
	/// extension id is configured, so an unconfigured extension cannot connect.
	pub extension_redirect_uris: Vec<String>,
	/// In-process per-repository rate limiter for `hosted_ci_decide`.
	pub ci_decide_rate_limiter: ci_decide::CiDecideRateLimiter,
	/// Optional endpoint overrides used only by tests to route preset providers
	/// to a local mock server.
	pub model_proxy_overrides: model_proxy::ModelProxyOverrides,
	/// Cached allowed web origins per project id for embedded feedback CORS,
	/// invalidated whenever a project's feedback document is saved.
	pub feedback_origin_cache: Arc<std::sync::RwLock<std::collections::HashMap<i32, Vec<String>>>>,
	/// Shared non-redirecting HTTP client reused across fixed preset AI
	/// providers (`openrouter`, `opencode-go`, `ollama`).
	pub preset_model_http: Option<reqwest::Client>,
	/// Short-lived per-repository cache for high-velocity release-cut detection
	/// results (positive and negative), invalidated on new merged-PR webhooks.
	pub release_cut_suggestion_cache: release_cut_setup::ReleaseCutSuggestionCache,
	/// In-flight coalescer for concurrent GitHub organization-ownership checks
	/// on the same `(org, expected_id, token_fingerprint)`. Entries are removed
	/// as soon as the live GitHub check completes so sequential requests always
	/// verify fresh membership with zero staleness window.
	pub org_owner_coalescer: OrgOwnerCoalescer,
	/// In-process fixed-window quota deltas for read-only embedded feedback
	/// endpoints, avoiding full `state_json` writes on GET/suggestion calls
	/// while still enforcing the exact project/app/user quotas together with
	/// persisted counts.
	pub embedded_read_quotas: EmbeddedReadQuotaTracker,
}

/// Key for deduplicating concurrent live GitHub org-membership verifications.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrgOwnerKey {
	pub organization_lower: String,
	pub expected_id: i64,
	pub token_fingerprint: String,
}

/// Outcome shared across concurrent callers waiting on one live org check.
#[derive(Debug, Clone)]
pub enum OrgOwnerLookupResult {
	Allowed(bool),
	Error(String),
}

type InFlightOrgOwnerWatch = tokio::sync::watch::Receiver<Option<OrgOwnerLookupResult>>;

/// Singleflight coalescer for concurrent `organization_owner` calls.
#[derive(Clone, Default)]
pub struct OrgOwnerCoalescer {
	inflight: Arc<std::sync::Mutex<std::collections::HashMap<OrgOwnerKey, InFlightOrgOwnerWatch>>>,
}

/// Guard returned to the leader of an in-flight `organization_owner` lookup.
pub struct OrgOwnerFlight {
	coalescer: OrgOwnerCoalescer,
	key: OrgOwnerKey,
	sender: Option<tokio::sync::watch::Sender<Option<OrgOwnerLookupResult>>>,
}

impl OrgOwnerFlight {
	/// Publish the live GitHub verification result to all waiting callers and
	/// remove the in-flight entry so subsequent requests perform a fresh check.
	pub fn finish(mut self, result: OrgOwnerLookupResult) {
		if let Ok(mut map) = self.coalescer.inflight.lock() {
			map.remove(&self.key);
		}
		if let Some(sender) = self.sender.take() {
			let _ = sender.send(Some(result));
		}
	}
}

impl Drop for OrgOwnerFlight {
	fn drop(&mut self) {
		if let Ok(mut map) = self.coalescer.inflight.lock() {
			map.remove(&self.key);
		}
		if let Some(sender) = self.sender.take() {
			let _ = sender.send(Some(OrgOwnerLookupResult::Error(
				"organization access could not be verified".to_owned(),
			)));
		}
	}
}

/// Registration result for [`OrgOwnerCoalescer::join_or_lead`].
pub enum OrgOwnerRegistration {
	Leader(OrgOwnerFlight),
	Follower(InFlightOrgOwnerWatch),
}

impl OrgOwnerCoalescer {
	/// Either claim leadership for a live lookup on `key`, or attach to the
	/// already in-flight lookup for the exact same `key`.
	#[must_use]
	pub fn join_or_lead(&self, key: OrgOwnerKey) -> OrgOwnerRegistration {
		let mut map = self
			.inflight
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(receiver) = map.get(&key) {
			return OrgOwnerRegistration::Follower(receiver.clone());
		}
		let (sender, receiver) = tokio::sync::watch::channel(None);
		map.insert(key.clone(), receiver);
		OrgOwnerRegistration::Leader(OrgOwnerFlight {
			coalescer: self.clone(),
			key,
			sender: Some(sender),
		})
	}
}

/// Cap tracked read-only embedded quota keys so arbitrary traffic cannot grow
/// memory unboundedly.
const MAX_EMBEDDED_READ_QUOTA_KEYS: usize = 10_000;

type QuotaWindowMap = std::collections::HashMap<(i32, String), (i64, u32)>;

/// In-memory fixed-window quota deltas for read-only embedded endpoints.
#[derive(Clone, Default)]
pub struct EmbeddedReadQuotaTracker {
	windows: Arc<std::sync::Mutex<QuotaWindowMap>>,
}

impl EmbeddedReadQuotaTracker {
	/// Atomically verify and increment all `(key, persisted_count, maximum)`
	/// quota layers for `project_id` within `window` seconds.
	///
	/// If any layer would reach or exceed `maximum`, none of the counters are
	/// incremented and [`monochange_app_feedback::embedded::EmbeddedError::RateLimited`]
	/// is returned.
	pub fn check_and_record(
		&self,
		project_id: i32,
		layers: &[(&str, u32, u32)],
		window: i64,
		now: i64,
	) -> Result<(), monochange_app_feedback::embedded::EmbeddedError> {
		use monochange_app_feedback::embedded::EmbeddedError;

		if window <= 0 {
			return Err(EmbeddedError::Invalid("quota window"));
		}

		let expires = (now.div_euclid(window) + 1) * window;
		let mut guard = self
			.windows
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		guard.retain(|_, (entry_expires, _)| *entry_expires > now);

		let mut missing_keys = 0_usize;
		for &(key, persisted, maximum) in layers {
			let lookup = (project_id, key.to_owned());
			let in_memory = match guard.get(&lookup) {
				Some((entry_expires, count)) if *entry_expires > now => *count,
				_ => {
					missing_keys += 1;
					0
				}
			};
			if persisted.saturating_add(in_memory) >= maximum {
				return Err(EmbeddedError::RateLimited);
			}
		}

		if guard.len().saturating_add(missing_keys) > MAX_EMBEDDED_READ_QUOTA_KEYS {
			return Err(EmbeddedError::RateLimited);
		}

		for &(key, ..) in layers {
			let entry = guard
				.entry((project_id, key.to_owned()))
				.or_insert((expires, 0));
			entry.1 = entry.1.saturating_add(1);
		}

		Ok(())
	}
}

/// Parse a comma- or whitespace-separated allowlist, falling back to `default`
/// when the configured value is missing or empty.
fn parse_allowlist(raw: Option<String>, default: &[&str]) -> Vec<String> {
	raw.filter(|value| !value.trim().is_empty())
		.map(|value| {
			value
				.split([',', ' ', '\n', '\t'])
				.map(str::trim)
				.filter(|entry| !entry.is_empty())
				.map(str::to_string)
				.collect::<Vec<_>>()
		})
		.filter(|values| !values.is_empty())
		.unwrap_or_else(|| default.iter().map(|entry| (*entry).to_string()).collect())
}

impl AppState {
	/// Initialize the shared state, rejecting incomplete or invalid bot credentials.
	pub fn new(
		db: monochange_app_db::DbPool,
		secrets: AppSecrets,
	) -> Result<Self, github_app::GitHubAppError> {
		let jwt_secret = secrets.jwt_secret.clone();
		// An empty string is a valid HMAC key, so a profile that resolves
		// JWT_SECRET to nothing would sign forgeable session tokens; the
		// required-secrets check cannot catch a resolved-but-empty value.
		if jwt_secret.is_empty() {
			return Err(github_app::GitHubAppError::EmptyJwtSecret);
		}

		let github_client_id = secrets.github_client_id.clone();
		let github_client_secret = secrets.github_client_secret.clone();
		let github_callback_url = std::env::var("MONOCHANGE_GITHUB_CALLBACK_URL")
			.ok()
			.filter(|url| !url.is_empty())
			.unwrap_or_else(|| "https://monochange.dev/auth/callback".to_string());
		let github_app = config::github_app_credentials(&secrets)?;
		let oidc_audience = std::env::var("MONOCHANGE_OIDC_AUDIENCE")
			.ok()
			.filter(|audience| !audience.is_empty())
			.or_else(|| {
				secrets
					.monochange_oidc_audience
					.clone()
					.filter(|audience| !audience.is_empty())
			})
			.unwrap_or_else(|| "monochange.dev".to_string());
		let api_token = secrets
			.monochange_token
			.clone()
			.filter(|token| !token.is_empty());
		let api_token_repositories = std::env::var("MONOCHANGE_TOKEN_REPOSITORIES")
			.ok()
			.and_then(|raw| {
				let repositories = raw
					.split([',', ' ', '\n', '\t'])
					.map(str::trim)
					.filter(|entry| !entry.is_empty())
					.map(str::to_lowercase)
					.collect::<std::collections::HashSet<_>>();
				(!repositories.is_empty()).then_some(repositories)
			});
		let token_vault = token_vault::TokenVault::new(&secrets.token_encryption_key)
			.map_err(|_| github_app::GitHubAppError::EmptyTokenEncryptionKey)?;
		// GitHub rejects API requests without a User-Agent header with 403.
		let http = reqwest::Client::builder()
			.user_agent("monochange")
			.connect_timeout(std::time::Duration::from_secs(10))
			.timeout(std::time::Duration::from_secs(30))
			.build()?;

		Ok(Self {
			feedback_assistant: embedded_api::AssistantConfig::from_environment(
				secrets.openrouter_api_key.as_deref(),
			),
			db,
			secrets: Arc::new(secrets),
			jwt_secret,
			github_client_id,
			github_client_secret,
			github_oauth_origin: "https://github.com".to_string(),
			github_callback_url,
			github_api_origin: "https://api.github.com".to_string(),
			github_app,
			oidc: Arc::new(oidc::OidcVerifier::new(&oidc_audience)),
			oidc_audience,
			api_token,
			api_token_repositories,
			token_vault: Arc::new(token_vault),
			http,
			github_token_refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
			oauth_exchange_slots: Arc::new(tokio::sync::Semaphore::new(16)),
			native_redirect_uris: parse_allowlist(
				std::env::var("MONOCHANGE_NATIVE_REDIRECT_URIS").ok(),
				&[client_auth::NATIVE_REDIRECT_DEFAULT],
			),
			extension_redirect_uris: parse_allowlist(
				std::env::var("MONOCHANGE_EXTENSION_REDIRECT_URIS").ok(),
				&[],
			),
			ci_decide_rate_limiter: ci_decide::CiDecideRateLimiter::default(),
			model_proxy_overrides: model_proxy::ModelProxyOverrides::default(),
			feedback_origin_cache: Arc::new(std::sync::RwLock::new(
				std::collections::HashMap::new(),
			)),
			preset_model_http: model_proxy::build_preset_provider_client().ok(),
			release_cut_suggestion_cache: release_cut_setup::ReleaseCutSuggestionCache::default(),
			org_owner_coalescer: OrgOwnerCoalescer::default(),
			embedded_read_quotas: EmbeddedReadQuotaTracker::default(),
		})
	}
}

impl AppState {
	/// The site's own origin, used to check same-origin handoff requests.
	#[must_use]
	pub fn site_origin(&self) -> Option<String> {
		url::Url::parse(&self.github_callback_url)
			.ok()
			.map(|url| url.origin().ascii_serialization())
	}
}
