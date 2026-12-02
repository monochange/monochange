//! `OpenCode` Go System One (`opencode-go-decision`) provider.
//!
//! Sends one names-only System One `POST` per `ci decide` run with one
//! self-contained `noul` question per queried job, then turns each valid
//! probability into a boolean verdict using the job's effective rigor
//! threshold (`noul >= threshold`). Invalid or missing per-job answers are
//! omitted so only those jobs fall back to the deterministic workspace graph.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use monochange_config::CiModelThresholds;
use monochange_config::CiRigor;
use monochange_config::DEFAULT_DECISION_THRESHOLDS;
use reqwest::Client;
use reqwest::header::USER_AGENT;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

use super::CiDecisionProvider;
use super::provider::DecisionPrompt;
use super::provider::PromptJob;
use super::provider::ProviderCallOutcome;
use super::provider::ProviderDecision;
use super::provider::ProviderOverrides;
use super::provider::resolve_chat_endpoint;
use super::provider::send_and_read;

/// Generic `User-Agent` header sent on `opencode-go-decision` requests only.
pub(super) const DECISION_USER_AGENT: &str = "monochange-ci/1.0";
/// Provider name recorded in decision outcomes and error messages.
const PROVIDER_NAME: &str = "opencode-go-decision";

/// Send one System One request covering every queried job and threshold the `noul` answers.
pub(super) async fn send_opencode_go_decision_request(
	client: &Client,
	overrides: &ProviderOverrides<'_>,
	prompt: &DecisionPrompt<'_>,
) -> Result<ProviderCallOutcome, String> {
	let endpoint = resolve_chat_endpoint(CiDecisionProvider::OpencodeGoDecision, overrides)?;
	let model = overrides
		.model
		.unwrap_or(endpoint.default_model)
		.to_string();
	let thresholds = overrides
		.thresholds
		.copied()
		.unwrap_or(DEFAULT_DECISION_THRESHOLDS);
	let payload = build_decision_request_body(&model, prompt);
	let mut request = client
		.post(&endpoint.url)
		.header(USER_AGENT, DECISION_USER_AGENT)
		.json(&payload);
	let sent_key = Some(endpoint.api_key.trim()).filter(|key| !key.is_empty());

	if let Some(key) = sent_key {
		request = request.bearer_auth(key);
	}

	let body = send_and_read(request, PROVIDER_NAME, "provider", sent_key).await?;
	let decisions = parse_decision_response(&body, prompt.jobs, thresholds)?;

	Ok(ProviderCallOutcome {
		decisions,
		provider_used: PROVIDER_NAME.to_string(),
		model_used: model,
	})
}

/// Build the names-only System One request body (`model`, `state`, `questions`).
pub(super) fn build_decision_request_body(model: &str, prompt: &DecisionPrompt<'_>) -> Value {
	let state = build_decision_state(prompt);
	let mut questions = Map::with_capacity(prompt.jobs.len());

	for job in prompt.jobs {
		questions.insert(
			job.id.to_string(),
			json!({
				"type": "noul",
				"instructions": format!(
					"Does this change affect what CI job `{}` builds or tests?",
					job.id
				),
			}),
		);
	}

	json!({
		"model": model,
		"state": state,
		"questions": Value::Object(questions),
	})
}

/// Render the names-only `state` string for a System One decision request.
///
/// Includes changed file paths, affected workspace packages, recent decision
/// history, and per-job graph verdicts — never source diffs or job rigor.
pub(super) fn build_decision_state(prompt: &DecisionPrompt<'_>) -> String {
	let changed_files = json!(prompt.changed_files);
	let affected_packages = json!(prompt.affected_packages);
	let recent_history = json!(prompt.recent_history);
	let mut state = format!(
		"Changed files: {changed_files}\nAffected workspace packages: {affected_packages}\nRecent history: {recent_history}\nJobs with graph verdicts:"
	);

	for job in prompt.jobs {
		let verdict = if job.graph_run { "run" } else { "skip" };
		let _ = write!(
			state,
			"\n- {}: graph={verdict} ({})",
			job.id, job.graph_reason
		);
	}

	state
}

/// Parse a System One response and convert valid per-job `noul` probabilities into verdicts.
///
/// A malformed top-level JSON document or a missing/non-object `answers` field
/// fails the provider phase. Per-job answers that are missing, non-object,
/// wrong `type`, non-numeric, non-finite, or outside `[0.0, 1.0]` omit only
/// that job so the caller falls back to the deterministic graph for it.
/// Extra keys in `answers` are ignored.
pub(super) fn parse_decision_response(
	payload: &str,
	jobs: &[PromptJob<'_>],
	thresholds: CiModelThresholds,
) -> Result<BTreeMap<String, ProviderDecision>, String> {
	let value: Value =
		serde_json::from_str(payload).map_err(|error| format!("invalid JSON response: {error}"))?;
	let Some(root) = value.as_object() else {
		return Err("decision provider response was not a JSON object".to_string());
	};
	let Some(answers) = root.get("answers").and_then(Value::as_object) else {
		return Err("decision provider response did not include an `answers` object".to_string());
	};

	let mut decisions = BTreeMap::new();

	for job in jobs {
		let Some(answer) = answers.get(job.id).and_then(Value::as_object) else {
			continue;
		};

		if answer.get("type").and_then(Value::as_str) != Some("noul") {
			continue;
		}

		let Some(noul) = answer.get("noul").and_then(Value::as_f64) else {
			continue;
		};

		if let Some(decision) = evaluate_noul_verdict(noul, job.rigor, thresholds) {
			decisions.insert(job.id.to_string(), decision);
		}
	}

	Ok(decisions)
}

/// Turn one `noul` probability into a thresholded verdict, or `None` if invalid.
pub(super) fn evaluate_noul_verdict(
	noul: f64,
	rigor: CiRigor,
	thresholds: CiModelThresholds,
) -> Option<ProviderDecision> {
	if !noul.is_finite() || !(0.0..=1.0).contains(&noul) {
		return None;
	}

	// Normalize `-0.0` to `+0.0` (IEEE 754: `-0.0 + 0.0 == +0.0`) so reasons never print `-0.0000`.
	let normalized_noul = noul + 0.0;
	let threshold = thresholds.probability(rigor);
	let run = normalized_noul >= threshold;
	let comparison = if run { ">=" } else { "<" };
	let formatted_threshold = thresholds.format_threshold(rigor);

	Some(ProviderDecision {
		run,
		reason: format!(
			"noul={normalized_noul:.4} {comparison} {rigor} threshold {formatted_threshold}"
		),
	})
}

#[cfg(test)]
#[path = "__tests__/decision_tests.rs"]
mod tests;
