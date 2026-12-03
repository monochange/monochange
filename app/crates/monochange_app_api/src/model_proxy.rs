//! Server-side proxy for user- and organization-owned AI model keys.
//!
//! All provider requests execute server-side so API keys never leave the
//! server. Custom `openai-compatible` endpoints pass through a strict SSRF
//! guard (HTTPS only, no redirects, private/loopback/link-local/metadata IPs
//! rejected both statically and after DNS resolution with address pinning).

#[cfg(test)]
#[path = "__tests__/model_proxy_tests.rs"]
mod tests;

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::Ipv6Addr;
use std::net::SocketAddr;
use std::time::Duration;

use monochange_shared::ModelKeyTestResult;
use monochange_shared::ModelProvider;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use thiserror::Error;
use url::Host;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

/// Fixed `OpenRouter` chat completions URL.
pub const OPENROUTER_CHAT_URL: &str = "https://openrouter.ai/api/v1/chat/completions";

/// Fixed `OpenCode` Go chat completions URL.
pub const OPENCODE_GO_CHAT_URL: &str =
	"https://opencode.ai/inference/go/openai/v1/chat/completions";

/// Fixed Ollama Cloud chat completions URL.
pub const OLLAMA_CHAT_URL: &str = "https://ollama.com/v1/chat/completions";

const OPENCODE_SESSION_HEADER: &str = "x-opencode-session";

const PROVIDER_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PROVIDER_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PROVIDER_RESPONSE_BYTES: usize = 1024 * 1024;
const DECIDE_MAX_TOKENS: u32 = 4096;
const PROBE_MAX_TOKENS: u32 = 256;
const HTTPS_DEFAULT_PORT: u16 = 443;
const KEY_HINT_CHARS: usize = 4;
/// Azure `WireServer` / metadata IP inside public IPv4 space (`168.63.129.16`).
const AZURE_WIRESERVER_IPV4: Ipv4Addr = Ipv4Addr::new(168, 63, 129, 16);

/// One chat message forwarded to the provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProxyMessage {
	pub role: String,
	pub content: String,
}

/// Parsed per-job decision returned to the CI caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JobDecision {
	pub run: bool,
	pub reason: String,
}

/// Optional endpoint overrides injected by tests to route preset providers to
/// a local mock server without disabling the SSRF guard on `openai-compatible`.
#[derive(Debug, Clone, Default)]
pub struct ModelProxyOverrides {
	pub openrouter_url: Option<String>,
	pub opencode_go_url: Option<String>,
	pub ollama_url: Option<String>,
}

/// Build a reusable non-redirecting HTTP client for fixed preset AI providers.
pub fn build_preset_provider_client() -> Result<reqwest::Client, ModelProxyError> {
	base_client_builder()
		.build()
		.map_err(|_| ModelProxyError::ClientBuild)
}

/// Failures raised while validating an endpoint or calling an AI provider.
///
/// No variant ever embeds an API key or a raw provider response body.
#[derive(Debug, Error)]
pub enum ModelProxyError {
	#[error("base URL is not allowed: {0}")]
	InvalidBaseUrl(&'static str),
	#[error("DNS resolution failed for provider host")]
	DnsResolution,
	#[error("provider endpoint resolved to a disallowed IP address")]
	DisallowedIp,
	#[error("failed to build HTTP client")]
	ClientBuild,
	#[error("AI provider request failed")]
	Transport,
	#[error("AI provider returned HTTP {}", .0.as_u16())]
	UpstreamStatus(reqwest::StatusCode),
	#[error("AI provider response exceeded the size limit")]
	ResponseTooLarge,
	#[error("AI provider returned an invalid decision payload")]
	InvalidResponse,
}

/// Extract the display hint (last 4 Unicode scalar values) from a raw API key.
#[must_use]
pub fn key_hint(api_key: &str) -> String {
	let trimmed = api_key.trim();
	let mut chars: Vec<char> = trimmed.chars().rev().take(KEY_HINT_CHARS).collect();
	chars.reverse();
	chars.into_iter().collect()
}

/// Return `true` if `ip` is private, loopback, link-local, metadata, or
/// otherwise not globally routable on the public internet.
#[must_use]
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
	match ip {
		IpAddr::V4(v4) => is_forbidden_ipv4(v4),
		IpAddr::V6(v6) => is_forbidden_ipv6(v6),
	}
}

fn is_standard_non_public_ipv4(ip: Ipv4Addr) -> bool {
	ip.is_private()
		|| ip.is_loopback()
		|| ip.is_link_local()
		|| ip.is_broadcast()
		|| ip.is_multicast()
		|| ip.is_documentation()
}

fn is_reserved_ipv4_octets(octets: [u8; 4]) -> bool {
	let is_unspecified = octets[0] == 0;
	let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
	let is_ietf_protocol = octets[0] == 192 && octets[1] == 0 && octets[2] == 0;
	let is_benchmarking = octets[0] == 198 && (octets[1] & 0b1111_1110) == 18;
	let is_future_reserved = octets[0] >= 240;

	is_unspecified || is_cgnat || is_ietf_protocol || is_benchmarking || is_future_reserved
}

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
	ip == AZURE_WIRESERVER_IPV4
		|| is_standard_non_public_ipv4(ip)
		|| is_reserved_ipv4_octets(ip.octets())
}

fn is_forbidden_ipv6(ip: Ipv6Addr) -> bool {
	if let Some(mapped) = ip.to_ipv4_mapped() {
		return is_forbidden_ipv4(mapped);
	}

	let segments = ip.segments();
	// Only globally routable IPv6 unicast space (top 3 bits equal to 001) is
	// permitted, rejecting loopback, unspecified, ULA, NAT64, link-local,
	// site-local, and multicast prefixes.
	let is_global_unicast = (segments[0] & 0xe000) == 0x2000;

	if !is_global_unicast {
		return true;
	}

	// Reject documentation, Teredo, benchmarking, and 6to4 special prefixes.
	let is_doc = segments[0] == 0x2001 && segments[1] == 0x0db8;
	let is_teredo = segments[0] == 0x2001 && segments[1] == 0x0000;
	let is_benchmarking = segments[0] == 0x2001 && segments[1] == 0x0002 && segments[2] == 0x0000;
	let is_6to4 = segments[0] == 0x2002;
	is_doc || is_teredo || is_benchmarking || is_6to4
}

fn is_forbidden_hostname(normalized: &str) -> bool {
	const BLOCKED_HOSTS: &[&str] = &[
		"localhost",
		"metadata.google.internal",
		"metadata",
		"instance-data",
		"ip6-localhost",
		"ip6-loopback",
	];

	normalized.is_empty()
		|| normalized.ends_with(".localhost")
		|| BLOCKED_HOSTS.contains(&normalized)
		|| normalized.parse::<IpAddr>().is_ok_and(is_forbidden_ip)
}

fn validate_base_url_shape(url: &Url) -> Result<(), ModelProxyError> {
	if url.scheme() != "https" {
		return Err(ModelProxyError::InvalidBaseUrl(
			"base URL must use https://",
		));
	}

	if !url.username().is_empty() || url.password().is_some() {
		return Err(ModelProxyError::InvalidBaseUrl(
			"base URL must not contain credentials",
		));
	}

	if url.query().is_some() || url.fragment().is_some() {
		return Err(ModelProxyError::InvalidBaseUrl(
			"base URL must not contain a query string or fragment",
		));
	}

	Ok(())
}

fn validate_base_url_host(host: &Host<&str>) -> Result<(), ModelProxyError> {
	let forbidden = match host {
		Host::Ipv4(v4) => is_forbidden_ipv4(*v4),
		Host::Ipv6(v6) => is_forbidden_ipv6(*v6),
		Host::Domain(domain) => {
			let normalized = domain.trim_end_matches('.').to_ascii_lowercase();
			is_forbidden_hostname(&normalized)
		}
	};

	if forbidden {
		return Err(ModelProxyError::DisallowedIp);
	}

	Ok(())
}

/// Statically validate a user-supplied `openai-compatible` base URL.
///
/// Enforces HTTPS only, no credentials/query/fragment, no localhost hostnames,
/// and no forbidden IP literals. Request-time DNS resolution runs separately
/// before any socket connects.
pub fn validate_openai_compatible_base_url(raw: &str) -> Result<Url, ModelProxyError> {
	let trimmed = raw.trim();

	if trimmed.is_empty() {
		return Err(ModelProxyError::InvalidBaseUrl("base URL is required"));
	}

	let url = Url::parse(trimmed)
		.map_err(|_| ModelProxyError::InvalidBaseUrl("base URL is not a valid URL"))?;
	validate_base_url_shape(&url)?;

	let host = url.host().ok_or(ModelProxyError::InvalidBaseUrl(
		"base URL must include a host",
	))?;
	validate_base_url_host(&host)?;

	Ok(url)
}

/// Validate every resolved address returned by DNS before connecting.
pub fn validate_resolved_addrs(addrs: &[SocketAddr]) -> Result<(), ModelProxyError> {
	if addrs.is_empty() {
		return Err(ModelProxyError::DnsResolution);
	}

	if addrs.iter().any(|addr| is_forbidden_ip(addr.ip())) {
		return Err(ModelProxyError::DisallowedIp);
	}

	Ok(())
}

fn base_client_builder() -> reqwest::ClientBuilder {
	reqwest::Client::builder()
		.user_agent("monochange")
		.redirect(reqwest::redirect::Policy::none())
		.connect_timeout(PROVIDER_CONNECT_TIMEOUT)
		.timeout(PROVIDER_REQUEST_TIMEOUT)
}

/// Build the `openai-compatible` HTTP client with proxy environment variables
/// disabled (`.no_proxy()`) and optional DNS address pinning so outbound
/// connections cannot bypass the SSRF guard via `HTTP(S)_PROXY`.
fn build_openai_compatible_client(
	pinned_domain: Option<&str>,
	resolved: &[SocketAddr],
) -> Result<reqwest::Client, ModelProxyError> {
	let mut builder = base_client_builder().no_proxy();

	if let Some(domain) = pinned_domain {
		builder = builder.resolve_to_addrs(domain, resolved);
	}

	builder.build().map_err(|_| ModelProxyError::ClientBuild)
}

/// Build the target URL and a non-redirecting HTTP client for a provider call.
///
/// For `openai-compatible`, DNS is resolved at request time, every resolved IP
/// is checked against the SSRF guard, and the validated addresses are pinned
/// into the `reqwest::Client` with `.no_proxy()` so neither DNS rebinding nor
/// proxy environment variables can reach a private IP.
async fn prepare_provider_request(
	provider: ModelProvider,
	base_url: Option<&str>,
	overrides: &ModelProxyOverrides,
	shared_preset_client: Option<&reqwest::Client>,
) -> Result<(reqwest::Client, String), ModelProxyError> {
	let preset_client = || -> Result<reqwest::Client, ModelProxyError> {
		if let Some(client) = shared_preset_client {
			Ok(client.clone())
		} else {
			build_preset_provider_client()
		}
	};

	match provider {
		ModelProvider::OpenRouter => {
			let url = overrides
				.openrouter_url
				.clone()
				.unwrap_or_else(|| OPENROUTER_CHAT_URL.to_owned());
			Ok((preset_client()?, url))
		}
		ModelProvider::OpencodeGo => {
			let url = overrides
				.opencode_go_url
				.clone()
				.unwrap_or_else(|| OPENCODE_GO_CHAT_URL.to_owned());
			Ok((preset_client()?, url))
		}
		ModelProvider::Ollama => {
			let url = overrides
				.ollama_url
				.clone()
				.unwrap_or_else(|| OLLAMA_CHAT_URL.to_owned());
			Ok((preset_client()?, url))
		}
		ModelProvider::OpenAiCompatible => {
			let raw_base = base_url.ok_or(ModelProxyError::InvalidBaseUrl(
				"base URL is required for openai-compatible",
			))?;
			let validated = validate_openai_compatible_base_url(raw_base)?;
			let host = validated
				.host_str()
				.ok_or(ModelProxyError::InvalidBaseUrl("base URL has no host"))?
				.to_owned();
			let port = validated
				.port_or_known_default()
				.unwrap_or(HTTPS_DEFAULT_PORT);

			let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
				.await
				.map_err(|_| ModelProxyError::DnsResolution)?
				.collect();
			validate_resolved_addrs(&resolved)?;

			let pinned_domain =
				matches!(validated.host(), Some(Host::Domain(_))).then_some(host.as_str());
			let client = build_openai_compatible_client(pinned_domain, &resolved)?;
			let completions_url = format!(
				"{}/chat/completions",
				validated.as_str().trim_end_matches('/')
			);
			Ok((client, completions_url))
		}
	}
}

/// Attach provider-specific request headers.
///
/// `OpenCode` Go expects an ephemeral random UUID v4 session header per request;
/// no identifier is derived, stored, or logged, and no other provider receives it.
fn attach_provider_headers(
	request: reqwest::RequestBuilder,
	provider: ModelProvider,
) -> reqwest::RequestBuilder {
	if provider == ModelProvider::OpencodeGo {
		return request.header(OPENCODE_SESSION_HEADER, Uuid::new_v4().to_string());
	}

	request
}

/// Send one OpenAI-compatible chat completion request and return the bounded
/// response body bytes.
///
/// The `api_key` is zeroized on drop and never logged or included in errors.
/// Non-2xx upstream responses return only the HTTP status code.
#[allow(clippy::too_many_arguments)]
async fn send_chat_completion(
	provider: ModelProvider,
	base_url: Option<&str>,
	model: &str,
	api_key: Zeroizing<String>,
	messages: &[ProxyMessage],
	max_tokens: u32,
	overrides: &ModelProxyOverrides,
	shared_preset_client: Option<&reqwest::Client>,
) -> Result<Vec<u8>, ModelProxyError> {
	let (client, url) =
		prepare_provider_request(provider, base_url, overrides, shared_preset_client).await?;
	let payload = json!({
		"model": model,
		"temperature": 0,
		"max_tokens": max_tokens,
		"response_format": { "type": "json_object" },
		"messages": messages,
	});

	let response = {
		let request = attach_provider_headers(
			client
				.post(&url)
				.bearer_auth(api_key.as_str())
				.json(&payload),
			provider,
		);
		// Drop the unsealed API key as soon as the request is built.
		drop(api_key);
		request
			.send()
			.await
			.map_err(|_| ModelProxyError::Transport)?
	};

	if !response.status().is_success() {
		// Never read or echo the upstream response body.
		return Err(ModelProxyError::UpstreamStatus(response.status()));
	}

	let mut response = response;
	let mut bytes = Vec::new();
	while let Some(chunk) = response
		.chunk()
		.await
		.map_err(|_| ModelProxyError::Transport)?
	{
		if chunk.len() > MAX_PROVIDER_RESPONSE_BYTES - bytes.len() {
			return Err(ModelProxyError::ResponseTooLarge);
		}
		bytes.extend_from_slice(&chunk);
	}

	Ok(bytes)
}

/// Query the configured provider for per-job CI decisions.
pub async fn request_ci_decisions(
	provider: ModelProvider,
	base_url: Option<&str>,
	model: &str,
	api_key: Zeroizing<String>,
	jobs: &[String],
	messages: &[ProxyMessage],
	overrides: &ModelProxyOverrides,
) -> Result<BTreeMap<String, JobDecision>, ModelProxyError> {
	request_ci_decisions_with_client(
		provider, base_url, model, api_key, jobs, messages, overrides, None,
	)
	.await
}

/// Query the configured provider for per-job CI decisions, reusing an optional
/// shared HTTP client for fixed preset providers.
#[allow(clippy::too_many_arguments)]
pub async fn request_ci_decisions_with_client(
	provider: ModelProvider,
	base_url: Option<&str>,
	model: &str,
	api_key: Zeroizing<String>,
	jobs: &[String],
	messages: &[ProxyMessage],
	overrides: &ModelProxyOverrides,
	shared_preset_client: Option<&reqwest::Client>,
) -> Result<BTreeMap<String, JobDecision>, ModelProxyError> {
	let bytes = send_chat_completion(
		provider,
		base_url,
		model,
		api_key,
		messages,
		DECIDE_MAX_TOKENS,
		overrides,
		shared_preset_client,
	)
	.await?;
	let allowed: HashSet<&str> = jobs.iter().map(String::as_str).collect();
	parse_chat_completion_decisions(&bytes, &allowed)
}

/// Send one tiny probe request through the same proxy to verify a stored key.
pub async fn probe_model_key(
	provider: ModelProvider,
	base_url: Option<&str>,
	model: &str,
	api_key: Zeroizing<String>,
	overrides: &ModelProxyOverrides,
) -> ModelKeyTestResult {
	probe_model_key_with_client(provider, base_url, model, api_key, overrides, None).await
}

/// Send one tiny probe request through the same proxy to verify a stored key,
/// reusing an optional shared HTTP client for fixed preset providers.
pub async fn probe_model_key_with_client(
	provider: ModelProvider,
	base_url: Option<&str>,
	model: &str,
	api_key: Zeroizing<String>,
	overrides: &ModelProxyOverrides,
	shared_preset_client: Option<&reqwest::Client>,
) -> ModelKeyTestResult {
	let messages = [
		ProxyMessage {
			role: "system".to_owned(),
			content: "Reply strictly with JSON: {\"ok\": true}".to_owned(),
		},
		ProxyMessage {
			role: "user".to_owned(),
			content: "ping".to_owned(),
		},
	];
	match send_chat_completion(
		provider,
		base_url,
		model,
		api_key,
		&messages,
		PROBE_MAX_TOKENS,
		overrides,
		shared_preset_client,
	)
	.await
	{
		Ok(bytes) => {
			// Accept any 2xx JSON response with a non-empty `choices` array:
			// reasoning models may spend tokens on reasoning and return `null`
			// or empty `content` on a valid key.
			let valid_envelope = serde_json::from_slice::<Value>(&bytes)
				.ok()
				.and_then(|value| value.get("choices").and_then(Value::as_array).cloned())
				.is_some_and(|choices| !choices.is_empty());
			if valid_envelope {
				ModelKeyTestResult {
					ok: true,
					status_code: Some(200),
					error_code: None,
					message: "OK".to_owned(),
				}
			} else {
				ModelKeyTestResult {
					ok: false,
					status_code: None,
					error_code: Some("provider_failed".to_owned()),
					message: "provider_failed".to_owned(),
				}
			}
		}
		Err(ModelProxyError::UpstreamStatus(status)) => {
			ModelKeyTestResult {
				ok: false,
				status_code: Some(status.as_u16()),
				error_code: Some("provider_failed".to_owned()),
				message: format!("provider_failed (HTTP {})", status.as_u16()),
			}
		}
		Err(ModelProxyError::InvalidBaseUrl(_) | ModelProxyError::DisallowedIp) => {
			ModelKeyTestResult {
				ok: false,
				status_code: None,
				error_code: Some("invalid_base_url".to_owned()),
				message: "invalid_base_url".to_owned(),
			}
		}
		Err(_) => {
			ModelKeyTestResult {
				ok: false,
				status_code: None,
				error_code: Some("provider_failed".to_owned()),
				message: "provider_failed".to_owned(),
			}
		}
	}
}

/// Extract and parse per-job decisions from an `OpenAI` chat completion envelope.
pub fn parse_chat_completion_decisions<S: std::hash::BuildHasher>(
	response_bytes: &[u8],
	allowed_jobs: &HashSet<&str, S>,
) -> Result<BTreeMap<String, JobDecision>, ModelProxyError> {
	let envelope: Value =
		serde_json::from_slice(response_bytes).map_err(|_| ModelProxyError::InvalidResponse)?;
	let content = envelope
		.pointer("/choices/0/message/content")
		.and_then(Value::as_str)
		.ok_or(ModelProxyError::InvalidResponse)?;
	parse_decisions_content(content, allowed_jobs)
}

/// Parse the model's JSON text into `{job: {run, reason}}`.
///
/// Extra keys outside `allowed_jobs` are ignored, and missing job ids are
/// omitted. Malformed entries or non-JSON/non-object replies return an error.
pub fn parse_decisions_content<S: std::hash::BuildHasher>(
	content: &str,
	allowed_jobs: &HashSet<&str, S>,
) -> Result<BTreeMap<String, JobDecision>, ModelProxyError> {
	let cleaned = strip_code_fences(content.trim());
	let parsed: Value =
		serde_json::from_str(cleaned).map_err(|_| ModelProxyError::InvalidResponse)?;
	let entries = parsed.as_object().ok_or(ModelProxyError::InvalidResponse)?;

	let mut decisions = BTreeMap::new();
	for (job, entry) in entries {
		if !allowed_jobs.contains(job.as_str()) {
			continue;
		}
		let object = entry.as_object().ok_or(ModelProxyError::InvalidResponse)?;
		let run = object
			.get("run")
			.and_then(Value::as_bool)
			.ok_or(ModelProxyError::InvalidResponse)?;
		let reason = object
			.get("reason")
			.and_then(Value::as_str)
			.ok_or(ModelProxyError::InvalidResponse)?
			.to_owned();
		decisions.insert(job.clone(), JobDecision { run, reason });
	}

	Ok(decisions)
}

fn strip_code_fences(payload: &str) -> &str {
	let body = payload
		.strip_prefix("```json")
		.or_else(|| payload.strip_prefix("```JSON"))
		.or_else(|| payload.strip_prefix("```"))
		.unwrap_or(payload);
	body.strip_suffix("```").unwrap_or(body).trim()
}
