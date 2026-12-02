//! External decision providers.
//!
//! Providers are advisory: every failure is turned into a `Result::Err` so the
//! caller can fall back to the deterministic workspace graph. Nothing in this
//! module panics on network, HTTP, or parse errors because a CI gate that
//! fails closed would block every pipeline behind a provider outage.
//!
//! Providers are data, not code paths: one preset table describes every
//! endpoint, one OpenAI-compatible client serves every chat provider, and one
//! request per `decide` run covers every job. Only `jev` keeps its own request
//! shape because its webhook wire format genuinely differs from chat
//! completions.

use std::collections::BTreeMap;
use std::time::Duration;

use monochange_config::CiDefault;
use monochange_config::CiModelThresholds;
use monochange_config::CiRigor;
use reqwest::Client;
use serde_json::Value;
use serde_json::json;
use uuid::Uuid;

use super::CiDecisionProvider;

/// System prompt shared by external chat decision providers and evaluation harnesses.
pub const CI_DECIDE_SYSTEM_PROMPT: &str = "\
You are monochange's CI gatekeeper. For each listed job decide whether it must run.

Each job has a `rigor` level:
- lenient: run only when the change clearly affects what the job tests; prefer skipping
- balanced: run when the change is likely to affect it
- strict: run whenever it could plausibly be affected; when unsure, run
- pedantic: run unless the change certainly cannot affect it

Each job also has a `default` (`run` or `skip`). Jobs with `default` set to `skip` are expensive and run only if you say `\"run\": true`.

Respond strictly with a JSON object mapping each job id to {\"run\": true|false, \"reason\": \"...\"} and no other text.";

/// Connection timeout for provider requests.
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Whole-request timeout for provider requests.
///
/// Raised to 60 s because reasoning-capable chat models under load routinely
/// take 15–45 s before returning a complete JSON decision; a 15 s limit caused
/// healthy calls to time out before the provider's 200 response arrived.
pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Sampling temperature used for gatekeeper prompts.
const DETERMINISTIC_TEMPERATURE: f64 = 0.0;
/// Fallback account segment used when a Cloudflare account id is unknown.
const CLOUDFLARE_DEFAULT_ACCOUNT: &str = "default";
/// Header required by `opencode-go` chat completion requests.
const OPENCODE_SESSION_HEADER: &str = "x-opencode-session";
/// Maximum non-2xx response body bytes read for an error excerpt.
const MAX_ERROR_BODY_BYTES: usize = 8 * 1024;
/// Maximum Unicode scalar values retained in a sanitized non-2xx error excerpt.
const MAX_ERROR_EXCERPT_CHARS: usize = 300;
/// Replacement bytes substituted when redacting an API key from an error body.
const REDACTED_PLACEHOLDER: &[u8] = b"[REDACTED]";
/// Default chat completions endpoint for the `opencode-go` provider.
pub const DEFAULT_OPENCODE_GO_API_URL: &str =
	"https://opencode.ai/inference/go/openai/v1/chat/completions";
/// Default model identifier for the `opencode-go` and `openai-compatible` providers.
pub const DEFAULT_OPENCODE_GO_MODEL: &str = "deepseek-v4.1-flash";
/// Default System One endpoint for the `opencode-go-decision` provider.
pub const DEFAULT_OPENCODE_GO_DECISION_API_URL: &str =
	"https://opencode.ai/inference/go/systemone/v1/systemone";
/// Default model identifier for the `opencode-go-decision` provider.
pub const DEFAULT_OPENCODE_GO_DECISION_MODEL: &str = "gpt-6-luna-decision";
/// Default chat completions endpoint for the `openrouter` provider.
pub const DEFAULT_OPENROUTER_API_URL: &str = "https://openrouter.ai/api/v1/chat/completions";
/// Default model identifier for the `openrouter` provider.
pub const DEFAULT_OPENROUTER_MODEL: &str = "deepseek/deepseek-v4.1-flash";
/// Default Workers AI model identifier for the `cloudflare` provider.
pub const DEFAULT_CLOUDFLARE_MODEL: &str = "@cf/meta/llama-3.3-70b-instruct-fp8-fast";
/// Default Cloudflare Workers AI chat completions URL template.
const CLOUDFLARE_API_URL_TEMPLATE: &str =
	"https://api.cloudflare.com/client/v4/accounts/{account}/ai/v1/chat/completions";
/// Model label recorded for the JEV webhook provider.
pub const JEV_MODEL_LABEL: &str = "jev-webhook";

/// How a provider preset resolves its endpoint URL.
#[derive(Debug, Clone, Copy)]
enum PresetUrl {
	/// A fixed chat-completions URL.
	Fixed(&'static str),
	/// A URL template containing `{account}`.
	Account(&'static str),
	/// No default; the URL must come from a flag or environment variable.
	Required,
}

/// Everything the shared client needs to know about one provider.
#[derive(Debug, Clone, Copy)]
struct ProviderPreset {
	/// Stable provider name used in requests, records, and CLI output.
	name: &'static str,
	/// Default endpoint resolution.
	url: PresetUrl,
	/// Environment variables probed for the endpoint URL, in order.
	url_env: &'static [&'static str],
	/// Environment variables probed for the API key, in order.
	api_key_env: &'static [&'static str],
	/// Whether the request fails when no API key resolves.
	requires_api_key: bool,
	/// Model used when neither `[ci]` model nor `--model` overrides it.
	default_model: &'static str,
}

/// Preset for the `opencode-go` provider.
const OPENCODE_GO_PRESET: ProviderPreset = ProviderPreset {
	name: "opencode-go",
	url: PresetUrl::Fixed(DEFAULT_OPENCODE_GO_API_URL),
	url_env: &["OPENCODE_GO_API_URL"],
	api_key_env: &["OPENCODE_GO_API_KEY"],
	requires_api_key: true,
	default_model: DEFAULT_OPENCODE_GO_MODEL,
};

/// Preset for the `opencode-go-decision` (System One) provider.
const OPENCODE_GO_DECISION_PRESET: ProviderPreset = ProviderPreset {
	name: "opencode-go-decision",
	url: PresetUrl::Fixed(DEFAULT_OPENCODE_GO_DECISION_API_URL),
	url_env: &["OPENCODE_GO_DECISION_API_URL"],
	api_key_env: &["OPENCODE_GO_API_KEY"],
	requires_api_key: true,
	default_model: DEFAULT_OPENCODE_GO_DECISION_MODEL,
};

/// Preset for the `openrouter` provider.
const OPENROUTER_PRESET: ProviderPreset = ProviderPreset {
	name: "openrouter",
	url: PresetUrl::Fixed(DEFAULT_OPENROUTER_API_URL),
	url_env: &["OPENROUTER_API_URL"],
	api_key_env: &["OPENROUTER_API_KEY"],
	requires_api_key: true,
	default_model: DEFAULT_OPENROUTER_MODEL,
};

/// Preset for the `cloudflare` provider, which embeds an account id.
const CLOUDFLARE_PRESET: ProviderPreset = ProviderPreset {
	name: "cloudflare",
	url: PresetUrl::Account(CLOUDFLARE_API_URL_TEMPLATE),
	url_env: &["CLOUDFLARE_API_URL"],
	api_key_env: &["CLOUDFLARE_API_TOKEN"],
	requires_api_key: true,
	default_model: DEFAULT_CLOUDFLARE_MODEL,
};

/// Preset for the `jev` webhook provider.
const JEV_PRESET: ProviderPreset = ProviderPreset {
	name: "jev",
	url: PresetUrl::Required,
	url_env: &["JEV_API_URL"],
	api_key_env: &["JEV_API_KEY"],
	requires_api_key: false,
	default_model: JEV_MODEL_LABEL,
};

/// Preset for a user-supplied OpenAI-compatible server.
const OPENAI_COMPATIBLE_PRESET: ProviderPreset = ProviderPreset {
	name: "openai-compatible",
	url: PresetUrl::Required,
	url_env: &["OPENAI_API_URL"],
	api_key_env: &["OPENAI_API_KEY"],
	requires_api_key: false,
	default_model: DEFAULT_OPENCODE_GO_MODEL,
};

/// Look up the preset for an external provider.
///
/// The local graph provider has no endpoint, so it is unrepresentable here:
/// `None` forces every caller to reject it instead of silently borrowing
/// another provider's endpoint.
fn preset_for(provider: CiDecisionProvider) -> Option<&'static ProviderPreset> {
	match provider {
		CiDecisionProvider::OpencodeGo => Some(&OPENCODE_GO_PRESET),
		CiDecisionProvider::OpencodeGoDecision => Some(&OPENCODE_GO_DECISION_PRESET),
		CiDecisionProvider::Openrouter => Some(&OPENROUTER_PRESET),
		CiDecisionProvider::Cloudflare => Some(&CLOUDFLARE_PRESET),
		CiDecisionProvider::Jev => Some(&JEV_PRESET),
		CiDecisionProvider::OpenaiCompatible => Some(&OPENAI_COMPATIBLE_PRESET),
		CiDecisionProvider::Graph => None,
	}
}

/// Error returned when preset-dependent helpers receive the local graph.
const GRAPH_PROVIDER_ERROR: &str = "graph provider is local and has no endpoint";

/// Default model for an external provider when no override is configured.
pub(super) fn default_model_for(provider: CiDecisionProvider) -> Option<&'static str> {
	preset_for(provider).map(|preset| preset.default_model)
}

/// One job entry in a provider prompt.
pub(super) struct PromptJob<'a> {
	/// GitHub job id being decided.
	pub(super) id: &'a str,
	/// Job's effective default (`run` or `skip`).
	pub(super) default: CiDefault,
	/// Job's effective rigor (`lenient`, `balanced`, `strict`, or `pedantic`).
	pub(super) rigor: CiRigor,
	/// The deterministic graph verdict for this job.
	pub(super) graph_run: bool,
	/// Why the graph returned its verdict.
	pub(super) graph_reason: &'a str,
}

/// Everything about the change being classified, covering every job at once.
pub(super) struct DecisionPrompt<'a> {
	pub(super) jobs: &'a [PromptJob<'a>],
	pub(super) changed_files: &'a [String],
	pub(super) affected_packages: &'a [String],
	pub(super) recent_history: &'a [String],
}

/// CLI, `[ci]`, and environment overrides shared by every provider.
#[derive(Default)]
pub(super) struct ProviderOverrides<'a> {
	pub(super) model: Option<&'a str>,
	pub(super) api_url: Option<&'a str>,
	pub(super) api_key: Option<&'a str>,
	pub(super) api_key_env: Option<&'a str>,
	pub(super) account_id: Option<&'a str>,
	pub(super) thresholds: Option<&'a CiModelThresholds>,
}

/// A provider verdict for one job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProviderDecision {
	pub(super) run: bool,
	pub(super) reason: String,
}

/// Provider verdicts for every covered job plus the provider and model used.
#[derive(Debug)]
pub(super) struct ProviderCallOutcome {
	pub(super) decisions: BTreeMap<String, ProviderDecision>,
	pub(super) provider_used: String,
	pub(super) model_used: String,
}

/// Resolved chat-completions endpoint settings for one provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChatEndpoint {
	pub(super) url: String,
	pub(super) api_key: String,
	pub(super) default_model: &'static str,
}

/// Ask an external provider which jobs should run, with one request.
pub(super) async fn query_external_decision_provider(
	provider: CiDecisionProvider,
	overrides: &ProviderOverrides<'_>,
	prompt: &DecisionPrompt<'_>,
) -> Result<ProviderCallOutcome, String> {
	query_external_decision_provider_with_timeout(provider, overrides, prompt, REQUEST_TIMEOUT)
		.await
}

/// Ask an external provider which jobs should run using an explicit whole-request timeout.
pub(super) async fn query_external_decision_provider_with_timeout(
	provider: CiDecisionProvider,
	overrides: &ProviderOverrides<'_>,
	prompt: &DecisionPrompt<'_>,
	request_timeout: Duration,
) -> Result<ProviderCallOutcome, String> {
	let client = build_http_client(request_timeout)?;

	match provider {
		CiDecisionProvider::Graph => Err("graph provider is local".to_string()),
		CiDecisionProvider::Jev => send_jev_request(&client, overrides, prompt).await,
		CiDecisionProvider::OpencodeGoDecision => {
			super::decision::send_opencode_go_decision_request(&client, overrides, prompt).await
		}
		CiDecisionProvider::OpencodeGo
		| CiDecisionProvider::Openrouter
		| CiDecisionProvider::Cloudflare
		| CiDecisionProvider::OpenaiCompatible => {
			send_chat_completion(&client, provider, overrides, prompt).await
		}
	}
}

/// Build the shared HTTP client with bounded timeouts.
fn build_http_client(request_timeout: Duration) -> Result<Client, String> {
	let _ = rustls::crypto::ring::default_provider().install_default();

	Client::builder()
		.connect_timeout(HTTP_CONNECT_TIMEOUT)
		.timeout(request_timeout)
		.build()
		.map_err(|error| format!("failed to build HTTP client: {error}"))
}

/// Send every job to a JEV webhook and parse the per-job decisions.
async fn send_jev_request(
	client: &Client,
	overrides: &ProviderOverrides<'_>,
	prompt: &DecisionPrompt<'_>,
) -> Result<ProviderCallOutcome, String> {
	let url = resolve_provider_url(CiDecisionProvider::Jev, overrides)?;
	let api_key = resolve_api_key(CiDecisionProvider::Jev, overrides);
	let mut request = client.post(url).json(&json!({
		"jobs": prompt.jobs.iter().map(|job| json!({
			"job": job.id,
			"default": job.default.as_str(),
			"rigor": job.rigor.as_str(),
			"graph": if job.graph_run { "y" } else { "n" },
			"reason": job.graph_reason,
		})).collect::<Vec<_>>(),
		"changed_files": prompt.changed_files,
		"affected_packages": prompt.affected_packages,
		"recent_history": prompt.recent_history,
	}));

	let sent_key = api_key
		.as_deref()
		.map(str::trim)
		.filter(|key| !key.is_empty());

	if let Some(key) = sent_key {
		request = request.bearer_auth(key);
	}

	let body = send_and_read(request, "jev webhook", "jev", sent_key).await?;
	let decisions = parse_provider_decisions(&body)?;

	Ok(ProviderCallOutcome {
		decisions,
		provider_used: "jev".to_string(),
		model_used: overrides.model.unwrap_or(JEV_MODEL_LABEL).to_string(),
	})
}

/// Send every job in one OpenAI-compatible chat completion request.
async fn send_chat_completion(
	client: &Client,
	provider: CiDecisionProvider,
	overrides: &ProviderOverrides<'_>,
	prompt: &DecisionPrompt<'_>,
) -> Result<ProviderCallOutcome, String> {
	let preset = preset_for(provider).ok_or(GRAPH_PROVIDER_ERROR.to_string())?;
	let endpoint = resolve_chat_endpoint(provider, overrides)?;
	let model = overrides
		.model
		.unwrap_or(endpoint.default_model)
		.to_string();
	let mut request = client
		.post(&endpoint.url)
		.json(&chat_request_body(provider, &model, prompt));

	if provider == CiDecisionProvider::OpencodeGo {
		request = request.header(OPENCODE_SESSION_HEADER, Uuid::new_v4().to_string());
	}

	let sent_key = Some(endpoint.api_key.trim()).filter(|key| !key.is_empty());

	if let Some(key) = sent_key {
		request = request.bearer_auth(key);
	}

	let body = send_and_read(request, preset.name, "provider", sent_key).await?;
	let decisions = parse_provider_decisions(&body)?;

	Ok(ProviderCallOutcome {
		decisions,
		provider_used: preset.name.to_string(),
		model_used: model,
	})
}

/// Build the chat-completions request body covering every job.
///
/// Only the `openrouter` preset adds `"provider": {"sort": "throughput"}` and
/// `"reasoning": {"effort": "low"}`; every other preset keeps the base payload
/// unchanged.
pub(super) fn chat_request_body(
	provider: CiDecisionProvider,
	model: &str,
	prompt: &DecisionPrompt<'_>,
) -> Value {
	let jobs = prompt
		.jobs
		.iter()
		.map(|job| {
			json!({
				"job": job.id,
				"default": job.default.as_str(),
				"rigor": job.rigor.as_str(),
				"graph": if job.graph_run { "y" } else { "n" },
				"reason": job.graph_reason,
			})
		})
		.collect::<Vec<_>>();

	let mut body = json!({
		"model": model,
		"temperature": DETERMINISTIC_TEMPERATURE,
		"messages": [
			{
				"role": "system",
				"content": CI_DECIDE_SYSTEM_PROMPT
			},
			{
				"role": "user",
				"content": format!(
					"Jobs with graph verdicts: {jobs:?}. Changed files: {:?}. Affected workspace packages: {:?}. Recent history: {:?}.",
					prompt.changed_files, prompt.affected_packages, prompt.recent_history
				)
			}
		]
	});

	if provider == CiDecisionProvider::Openrouter
		&& let Some(object) = body.as_object_mut()
	{
		object.insert("provider".to_string(), json!({ "sort": "throughput" }));
		object.insert("reasoning".to_string(), json!({ "effort": "low" }));
	}

	body
}

/// Send a request and read the body, mapping transport and status errors.
///
/// On non-2xx responses, reads at most [`MAX_ERROR_BODY_BYTES`] of the body,
/// redacts any sent API key (raw and JSON-escaped, including keys straddling
/// the byte cap), collapses to a single workflow-command-safe line, and
/// truncates to [`MAX_ERROR_EXCERPT_CHARS`] characters.
pub(super) async fn send_and_read(
	request: reqwest::RequestBuilder,
	request_label: &str,
	read_label: &str,
	sent_api_key: Option<&str>,
) -> Result<String, String> {
	let response = request
		.send()
		.await
		.map_err(|error| format!("{request_label} request failed: {error}"))?;

	if !response.status().is_success() {
		let status = response.status();
		let excerpt = read_bounded_error_body(response, MAX_ERROR_BODY_BYTES)
			.await
			.ok()
			.and_then(|(bytes, truncated)| {
				sanitize_error_body_excerpt(&bytes, truncated, sent_api_key)
			});

		return match excerpt {
			Some(excerpt) => Err(format!("{request_label} returned HTTP {status}: {excerpt}")),
			None => Err(format!("{request_label} returned HTTP {status}")),
		};
	}

	response
		.text()
		.await
		.map_err(|error| format!("failed reading {read_label} response: {error}"))
}

/// Read at most `max_bytes` from a non-2xx response body without pulling the full stream.
///
/// Returns `(bytes, truncated_at_limit)`.
async fn read_bounded_error_body(
	mut response: reqwest::Response,
	max_bytes: usize,
) -> Result<(Vec<u8>, bool), reqwest::Error> {
	let mut buf = Vec::new();
	let mut truncated = false;

	while let Some(chunk) = response.chunk().await? {
		let remaining = max_bytes.saturating_sub(buf.len());
		if chunk.len() > remaining {
			if let Some(slice) = chunk.get(..remaining) {
				buf.extend_from_slice(slice);
			}
			truncated = true;
			break;
		}

		buf.extend_from_slice(&chunk);
		if buf.len() >= max_bytes {
			truncated = true;
			break;
		}
	}

	Ok((buf, truncated))
}

/// Redact, flatten, neutralise, and truncate a non-2xx response body excerpt.
pub(super) fn sanitize_error_body_excerpt(
	bytes: &[u8],
	truncated_at_limit: bool,
	sent_api_key: Option<&str>,
) -> Option<String> {
	let redacted = redact_api_key_bytes(bytes, truncated_at_limit, sent_api_key);
	let decoded = String::from_utf8_lossy(&redacted);
	let cleaned: String = decoded
		.chars()
		.map(|ch| {
			if is_control_or_line_separator(ch) {
				' '
			} else {
				ch
			}
		})
		.collect();
	let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");

	if collapsed.is_empty() {
		return None;
	}

	let neutralized = neutralize_github_workflow_commands(collapsed);

	Some(truncate_with_ellipsis(
		&neutralized,
		MAX_ERROR_EXCERPT_CHARS,
	))
}

/// Redact the sent API key (raw trimmed + JSON-escaped) on raw bytes before
/// UTF-8 decoding or truncation, including any prefix straddling `max_bytes`.
fn redact_api_key_bytes(
	bytes: &[u8],
	truncated_at_limit: bool,
	sent_api_key: Option<&str>,
) -> Vec<u8> {
	let Some(trimmed) = sent_api_key.map(str::trim).filter(|key| !key.is_empty()) else {
		return bytes.to_vec();
	};

	let mut candidates = vec![trimmed.as_bytes().to_vec()];
	if let Some(escaped) = json_escaped_key(trimmed) {
		candidates.push(escaped.into_bytes());
	}
	// Redact longer candidates (e.g. JSON-escaped) before shorter ones.
	candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.len()));

	let mut redacted = bytes.to_vec();
	for candidate in &candidates {
		redacted = replace_byte_pattern(&redacted, candidate, REDACTED_PLACEHOLDER);
	}

	if truncated_at_limit {
		let trailing_prefix_len = candidates
			.iter()
			.filter_map(|candidate| {
				let max_prefix = redacted.len().min(candidate.len().saturating_sub(1));
				(1..=max_prefix).rev().find(|&len| {
					candidate
						.get(..len)
						.is_some_and(|prefix| redacted.ends_with(prefix))
				})
			})
			.max();

		if let Some(prefix_len) = trailing_prefix_len {
			let keep_len = redacted.len().saturating_sub(prefix_len);
			redacted.truncate(keep_len);
			redacted.extend_from_slice(REDACTED_PLACEHOLDER);
		}
	}

	redacted
}

/// Return the JSON-escaped inner form of `key` when it differs from `key`.
fn json_escaped_key(key: &str) -> Option<String> {
	let serialized = serde_json::to_string(key).ok()?;
	let inner = serialized.strip_prefix('"')?.strip_suffix('"')?;
	(inner != key).then(|| inner.to_string())
}

/// Replace every non-overlapping occurrence of `needle` in `haystack` with `replacement`.
fn replace_byte_pattern(haystack: &[u8], needle: &[u8], replacement: &[u8]) -> Vec<u8> {
	if needle.is_empty() || haystack.len() < needle.len() {
		return haystack.to_vec();
	}

	let mut output = Vec::with_capacity(haystack.len());
	let mut cursor = 0;

	while let Some(rest) = haystack.get(cursor..) {
		if rest.starts_with(needle) {
			output.extend_from_slice(replacement);
			cursor += needle.len();
		} else if let Some(&byte) = rest.first() {
			output.push(byte);
			cursor += 1;
		} else {
			break;
		}
	}

	output
}

/// Whether `ch` is a control character or Unicode line separator.
fn is_control_or_line_separator(ch: char) -> bool {
	ch.is_control() || matches!(ch, '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// Break `::` and `##[` sequences so GitHub Actions cannot parse workflow commands.
fn neutralize_github_workflow_commands(mut text: String) -> String {
	while text.contains("::") {
		text = text.replace("::", ": :");
	}

	while text.contains("##[") {
		text = text.replace("##[", "# #[");
	}

	text
}

/// Truncate `text` to at most `max_chars` Unicode scalar values, appending `…` when cut.
fn truncate_with_ellipsis(text: &str, max_chars: usize) -> String {
	if text.chars().count() <= max_chars {
		return text.to_string();
	}

	let prefix: String = text.chars().take(max_chars.saturating_sub(1)).collect();
	format!("{}…", prefix.trim_end())
}

/// Resolve the endpoint URL for any provider from its preset.
pub(super) fn resolve_provider_url(
	provider: CiDecisionProvider,
	overrides: &ProviderOverrides<'_>,
) -> Result<String, String> {
	let Some(preset) = preset_for(provider) else {
		return Err(GRAPH_PROVIDER_ERROR.to_string());
	};
	let explicit = overrides
		.api_url
		.map(str::trim)
		.filter(|value| !value.is_empty())
		.map(ToString::to_string)
		.or_else(|| first_env_var(preset.url_env));

	match (preset.url, explicit) {
		(_, Some(url)) => Ok(url),
		(PresetUrl::Fixed(url), None) => Ok(url.to_string()),
		(PresetUrl::Account(template), None) => {
			let account = overrides
				.account_id
				.map(ToString::to_string)
				.or_else(|| env_var("CLOUDFLARE_ACCOUNT_ID"))
				.unwrap_or_else(|| CLOUDFLARE_DEFAULT_ACCOUNT.to_string());

			Ok(template.replace("{account}", &account))
		}
		(PresetUrl::Required, None) => {
			Err(format!(
				"missing --api-url or {} for {}",
				preset.url_env.first().map_or("an env var", |name| name),
				preset.name
			))
		}
	}
}

/// Resolve the API key for a provider from CLI overrides, `[ci.model].api_key_env`, or its preset.
fn resolve_api_key(
	provider: CiDecisionProvider,
	overrides: &ProviderOverrides<'_>,
) -> Option<String> {
	let preset = preset_for(provider)?;

	if let Some(key) = overrides.api_key {
		return Some(key.to_string());
	}

	if let Some(env_name) = overrides.api_key_env {
		return env_var(env_name).filter(|value| !value.trim().is_empty());
	}

	first_env_var(preset.api_key_env)
}

/// Resolve endpoint settings for a chat-completions provider.
pub(super) fn resolve_chat_endpoint(
	provider: CiDecisionProvider,
	overrides: &ProviderOverrides<'_>,
) -> Result<ChatEndpoint, String> {
	let Some(preset) = preset_for(provider) else {
		return Err(GRAPH_PROVIDER_ERROR.to_string());
	};
	let url = resolve_provider_url(provider, overrides)?;
	let api_key = match resolve_api_key(provider, overrides) {
		Some(key) => key,
		None if !preset.requires_api_key => String::new(),
		None => {
			let expected_env = overrides
				.api_key_env
				.or_else(|| preset.api_key_env.first().copied())
				.unwrap_or("an API key");
			return Err(format!("missing {expected_env} or --api-key"));
		}
	};

	Ok(ChatEndpoint {
		url,
		api_key,
		default_model: preset.default_model,
	})
}

/// Parse a provider payload into per-job decisions.
///
/// The expected shape is `{"<job>": {"run": bool, "reason": "..."}}`, either
/// directly (JEV and plain HTTP providers) or nested inside a chat completion
/// envelope. Models sometimes wrap JSON in code fences; strip them first.
pub(super) fn parse_provider_decisions(
	payload: &str,
) -> Result<BTreeMap<String, ProviderDecision>, String> {
	let trimmed = strip_code_fences(payload.trim());

	let value: Value =
		serde_json::from_str(trimmed).map_err(|error| format!("invalid JSON response: {error}"))?;

	if let Some(content) = value
		.pointer("/choices/0/message/content")
		.and_then(Value::as_str)
	{
		return parse_provider_decisions(content);
	}

	decisions_from_object(&value)
}

/// Remove Markdown code fences some models wrap around JSON.
fn strip_code_fences(payload: &str) -> &str {
	let without_prefix = payload
		.strip_prefix("```json")
		.or_else(|| payload.strip_prefix("```"));

	let body = without_prefix.unwrap_or(payload);
	let body = body.strip_suffix("```").unwrap_or(body);

	body.trim()
}

/// Read the per-job decisions out of a JSON object.
fn decisions_from_object(value: &Value) -> Result<BTreeMap<String, ProviderDecision>, String> {
	let Some(entries) = value.as_object() else {
		return Err("provider response was not a JSON object of job decisions".to_string());
	};

	let mut decisions = BTreeMap::new();

	for (job, entry) in entries {
		let decision = parse_decision_entry(entry).ok_or_else(|| {
			format!(
				"provider decision for `{job}` did not include `run` (`bool`) or `decision` (`y`/`n`)"
			)
		})?;

		decisions.insert(job.clone(), decision);
	}

	Ok(decisions)
}

/// Parse one job's decision entry.
fn parse_decision_entry(entry: &Value) -> Option<ProviderDecision> {
	let run = entry.get("run").and_then(Value::as_bool).or_else(|| {
		entry
			.get("decision")
			.and_then(Value::as_str)
			.map(|decision| matches_ignore_case(decision, &["y", "yes", "true", "run"]))
	})?;
	let reason = entry
		.get("reason")
		.and_then(Value::as_str)
		.map_or_else(|| default_decision_reason(run), ToString::to_string);

	Some(ProviderDecision { run, reason })
}

/// Default reason used when a provider omits one.
fn default_decision_reason(run: bool) -> String {
	if run {
		"provider decided to run job".to_string()
	} else {
		"provider decided to skip job".to_string()
	}
}

/// Compare a value against a set of case-insensitive labels.
fn matches_ignore_case(value: &str, candidates: &[&str]) -> bool {
	candidates
		.iter()
		.any(|candidate| value.eq_ignore_ascii_case(candidate))
}

/// Read the first non-empty environment variable from `names`.
fn first_env_var(names: &[&str]) -> Option<String> {
	names
		.iter()
		.find_map(|name| env_var(name).filter(|value| !value.trim().is_empty()))
}

/// Read a non-empty environment variable.
fn env_var(name: &str) -> Option<String> {
	std::env::var(name).ok()
}
