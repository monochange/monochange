//! The `ci decide` subcommand.
//!
//! Deciding is a pipeline of small steps: collect the CLI/environment context,
//! derive run-everything overrides, resolve each job's effective default and
//! rigor, evaluate the deterministic graph for every job (bypassing
//! `[ci.ignore].paths` for `pedantic` jobs), make at most one provider request
//! covering them all, apply the decision rules, and record the results.
//!
//! The pipeline is wrapped by an error policy: `--on-error fail` (the default)
//! keeps failures loud, while `--on-error run-all` writes `default = "run"` and
//! `always = true` jobs as `true`, keeps `default = "skip"` jobs `false`, sets
//! `run-all=false`, and exits 0.

mod input;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use clap::ArgMatches;
use input::DecideInput;
use input::ModelSource;
use input::parse_decide_input;
use monochange_config::CiDefault;
use monochange_config::CiJob;
use monochange_config::CiRigor;
use monochange_config::CiSettings;
use monochange_config::load_ci_settings;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;

use super::UNCONDITIONAL_MARKERS;
use super::args;
use super::auth;
use super::graph::GraphContext;
use super::graph::GraphVerdict;
use super::graph::VerdictSource;
use super::graph::build_workspace_graph;
use super::graph::duration_threshold_minutes;
use super::graph::evaluate_graph_context_with_graph;
use super::graph::evaluate_graph_decision_for_job;
use super::graph::exceeds_duration_threshold;
use super::graph::is_main_branch;
use super::graph::is_rust_job_or_context;
use super::graph::matches_any_glob;
use super::graph::optional_duration_suggestions;
use super::provider::DecisionPrompt;
use super::provider::PromptJob;
use super::provider::ProviderDecision;
use super::provider::ProviderOverrides;
use super::provider::default_model_for;
use super::provider::query_external_decision_provider;
use super::provider::query_external_decision_provider_with_timeout;
use super::render::render_decide_report;
use super::render::render_fail_safe_json;
use super::render::render_fail_safe_outputs;
use super::render::write_github_outputs;
use super::types::CiDecideReport;
use super::types::CiDecisionProvider;
use super::types::CiDecisionRecord;
use super::types::CiMemoryStore;

/// Provider label recorded for the deterministic workspace graph.
const GRAPH_PROVIDER_LABEL: &str = "graph";
/// Model label recorded for the deterministic workspace graph.
const GRAPH_MODEL_LABEL: &str = "workspace-graph";
/// Model label recorded for the reserved `monochange.dev` account mode.
const ACCOUNT_MODEL_LABEL: &str = "monochange.dev";
/// Reason reported when `model = "account"` is configured in this CLI version.
pub(crate) const ACCOUNT_MODEL_UNAVAILABLE_REASON: &str =
	r#"model = "account" needs monochange.dev (not yet supported by this CLI version)"#;
/// Pull request label prefix that raises rigor for a run.
const RIGOR_LABEL_PREFIX: &str = "ci:rigor:";
/// How many recent decisions are quoted in a provider prompt.
const RECENT_HISTORY_LIMIT: usize = 5;
/// GitHub annotation prefix that renders the error on the workflow run.
const FAIL_SAFE_ANNOTATION: &str = "::error title=monochange ci decide::";
/// Secondary stderr line naming the `--on-error run-all` fallback behavior.
const FAIL_SAFE_FALLBACK_NOTICE: &str = "monochange ci decide failed; falling back to --on-error run-all (default-skip jobs will be skipped)";
/// Provider label used in JSON fail-safe fallback reports.
const FAIL_SAFE_PROVIDER_LABEL: &str = "fail-safe";
/// Model label used in JSON fail-safe fallback reports.
const FAIL_SAFE_MODEL_LABEL: &str = "on-error-run-all";

/// Reaction to pipeline errors after argument parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnError {
	/// Exit non-zero so the failure is loud.
	Fail,
	/// Emit default-aware fail-safe outputs and exit 0.
	RunAll,
}

/// Model verdict for a single job in the decision matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ModelVerdict {
	/// Model explicitly asked to run the job.
	Run,
	/// Model explicitly asked to skip the job.
	Skip,
	/// Model is off, unavailable, failed, or omitted the job.
	None,
}

/// One job's resolved policy, rule triggers, and deterministic graph verdicts.
struct PreparedJob {
	id: String,
	/// Effective default (`D`): job override else repo default.
	default: CiDefault,
	/// Configured rigor (`R_cfg`): job override else repo rigor (what a PR without labels gets).
	configured_rigor: CiRigor,
	/// Effective rigor (`R`): configured rigor raised by PR labels and `main` floor.
	rigor: CiRigor,
	/// Rule 1: whole-run `[ci.run_everything]` reasons; non-empty forces every job to run and sets `run-all=true`.
	run_everything_reasons: Vec<String>,
	/// Per-job `after_skips_on_main` reason; forces only this job to run and never sets `run-all=true`.
	after_skips_reason: Option<String>,
	/// Rule 2: `[ci.jobs.<id>].always`.
	always: bool,
	/// Rule 3: learned-rule ids and reasons from past false negatives.
	matched_learned_rules: Vec<String>,
	learned_rule_reasons: Vec<String>,
	/// Deterministic workspace graph verdict (`G`) using effective rigor (for `run`).
	graph: GraphVerdict,
	/// Deterministic workspace graph verdict (`G_cfg`) using configured rigor (for `would_run`).
	would_run_graph: GraphVerdict,
}

/// Provider verdict for a single job.
struct JobOutcome {
	run: bool,
	would_run: bool,
	reason: String,
	provider: String,
	model: String,
}

/// Result of the single provider phase for a whole decide run.
enum ProviderPhase {
	/// `model = "off"` or `--provider graph`.
	Off,
	/// Model is unavailable without an HTTP attempt (e.g. `model = "account"`).
	Unavailable {
		provider: String,
		model: String,
		reason: String,
	},
	/// The provider responded with per-job decisions.
	Responded(BTreeMap<String, ProviderDecision>, String, String),
	/// The provider call failed; model verdict is `None`.
	Failed(String),
}

/// Duration history and red-flag details for a single job.
struct DurationAnalysis {
	red_flag: bool,
	observed_seconds: Option<u64>,
	threshold_minutes: u64,
	suggestions: Vec<String>,
}

/// Evaluate every requested job and persist the resulting decisions.
pub(super) async fn run_ci_decide_subcommand(
	root: &Path,
	matches: &ArgMatches,
) -> MonochangeResult<String> {
	let github_output = github_output_path();
	let outcome = decide_pipeline(root, matches, github_output.as_deref()).await;

	match outcome {
		Ok(output) => Ok(output),
		Err(error) => {
			match on_error_arg(matches) {
				OnError::Fail => Err(error),
				OnError::RunAll => fail_safe_decide(root, matches, github_output.as_deref(), error),
			}
		}
	}
}

/// Read `$GITHUB_OUTPUT` once per decide run; empty values count as unset.
fn github_output_path() -> Option<PathBuf> {
	std::env::var_os("GITHUB_OUTPUT")
		.filter(|value| !value.is_empty())
		.map(PathBuf::from)
}

/// Parse the `--on-error` flag; clap restricts the accepted values.
fn on_error_arg(matches: &ArgMatches) -> OnError {
	if matches
		.get_one::<String>("on-error")
		.is_some_and(|value| value == "run-all")
	{
		return OnError::RunAll;
	}

	OnError::Fail
}

/// Run the full decision pipeline, propagating every step's errors.
async fn decide_pipeline(
	root: &Path,
	matches: &ArgMatches,
	github_output: Option<&Path>,
) -> MonochangeResult<String> {
	decide_pipeline_with_timeout(root, matches, github_output, None).await
}

/// Run the full decision pipeline with an optional provider request timeout override.
pub(super) async fn decide_pipeline_with_timeout(
	root: &Path,
	matches: &ArgMatches,
	github_output: Option<&Path>,
	request_timeout: Option<Duration>,
) -> MonochangeResult<String> {
	let input = parse_decide_input(root, matches, github_output)?;
	let mut memory = auth::load_ci_memory_store(
		root,
		args::repo_id_override(matches),
		matches.get_flag("require-auth"),
		args::explicit_token(matches),
	)?;

	let on_main = is_main_branch(input.branch.as_deref(), input.git_ref.as_deref());
	let run_everything_reasons = run_everything_reasons(&input);
	let run_all = !run_everything_reasons.is_empty();
	let label_rigor = parse_label_rigor(&input.labels);

	let workspace_graph = build_workspace_graph(root)?;
	let standard_graph = evaluate_graph_context_with_graph(
		workspace_graph.clone(),
		&input.changed_files,
		&input.settings,
		true,
	);
	let any_pedantic = input.jobs.iter().any(|id| {
		effective_rigor(
			input.settings.jobs.get(id),
			&input.settings,
			label_rigor,
			on_main,
		) == CiRigor::Pedantic
	});
	let pedantic_graph = any_pedantic.then(|| {
		evaluate_graph_context_with_graph(
			workspace_graph,
			&input.changed_files,
			&input.settings,
			false,
		)
	});

	let prepared = prepare_jobs(
		&input,
		&run_everything_reasons,
		&standard_graph,
		pedantic_graph.as_ref(),
		label_rigor,
		on_main,
		&memory,
	);
	let affected_packages = combined_affected_packages(&standard_graph, pedantic_graph.as_ref());
	let phase = run_provider_phase(
		&input,
		&prepared,
		&memory,
		&affected_packages,
		run_all,
		request_timeout,
	)
	.await;

	let mut records = Vec::with_capacity(prepared.len());

	for job in &prepared {
		let record = build_job_record(root, &input, job, &phase, &mut memory, on_main);
		memory.decisions.push(record.clone());
		records.push(record);
	}

	auth::save_ci_memory_store(root, &memory)?;

	let report = build_decide_report(&memory.repo_id, records);

	render_decide_report(
		&report,
		run_all,
		&input.format,
		input.github_output.as_deref(),
	)
}

/// Evaluate rules 4 and 5 for a `(default, rigor, model, graph)` combination.
///
/// - `model = none` -> `graph_run` for every rigor and default (unknown runs).
/// - `model = run` -> `true` for every rigor and default.
/// - `model = skip`:
///   - `rigor` in `{lenient, balanced}` -> `false` (model veto stands).
///   - `rigor` in `{strict, pedantic}`:
///     - `default = run` -> `graph_run` (model cannot veto a graph run).
///     - `default = skip` -> `graph_run && has_unowned_files` (model cannot veto an
///       unowned-file run, even when a dependency also matched the job).
pub(super) fn evaluate_decision_rule(
	default: CiDefault,
	rigor: CiRigor,
	model: ModelVerdict,
	graph_run: bool,
	has_unowned_files: bool,
) -> bool {
	match model {
		ModelVerdict::None => graph_run,
		ModelVerdict::Run => true,
		ModelVerdict::Skip => {
			match rigor {
				CiRigor::Lenient | CiRigor::Balanced => false,
				CiRigor::Strict | CiRigor::Pedantic => {
					match default {
						CiDefault::Run => graph_run,
						CiDefault::Skip => graph_run && has_unowned_files,
					}
				}
			}
		}
	}
}

/// Parse the highest `ci:rigor:<level>` pull request label, if any.
pub(super) fn parse_label_rigor(labels: &[String]) -> Option<CiRigor> {
	labels
		.iter()
		.filter_map(|label| {
			let lower = label.trim().to_ascii_lowercase();
			let level = lower.strip_prefix(RIGOR_LABEL_PREFIX)?;

			CiRigor::parse(level)
		})
		.max()
}

/// Compute effective rigor (`R`) for one job.
///
/// Precedence: job override else repo rigor, raised by any `ci:rigor:<level>`
/// PR label (never lowered), and floored at `strict` on the `main` branch.
pub(super) fn effective_rigor(
	job: Option<&CiJob>,
	settings: &CiSettings,
	label_rigor: Option<CiRigor>,
	on_main: bool,
) -> CiRigor {
	let mut rigor = job.and_then(|entry| entry.rigor).unwrap_or(settings.rigor);

	if let Some(label) = label_rigor {
		rigor = rigor.max(label);
	}

	if on_main {
		rigor = rigor.max(CiRigor::Strict);
	}

	rigor
}

/// Escape a message for a GitHub Actions workflow command annotation.
///
/// Replaces `%` first so `\r` and `\n` escape sequences are not double-escaped.
pub(super) fn escape_github_workflow_command(value: &str) -> String {
	value
		.replace('%', "%25")
		.replace('\r', "%0D")
		.replace('\n', "%0A")
}

/// Turn a pipeline error into the `--on-error run-all` fallback.
///
/// Prints an escaped GitHub `::error::` annotation and a fallback notice to
/// stderr so the failure is visible without corrupting stdout. When
/// `monochange.toml` itself cannot be loaded, exits non-zero even under
/// `--on-error run-all` so `default = "run"` jobs fail open via
/// `needs.<gate>.result != 'success'` while `default = "skip"` jobs stay
/// skipped. When config loads and a later step fails, writes `default = "run"`
/// and `always = true` jobs as `true`, `default = "skip"` jobs as `false`, and
/// `run-all=false` to `$GITHUB_OUTPUT` (when set), keeps `--format json` stdout
/// valid JSON, and exits 0.
fn fail_safe_decide(
	root: &Path,
	matches: &ArgMatches,
	github_output: Option<&Path>,
	error: MonochangeError,
) -> MonochangeResult<String> {
	let escaped = escape_github_workflow_command(&error.to_string());

	eprintln!("{FAIL_SAFE_ANNOTATION}{escaped}");
	eprintln!("{FAIL_SAFE_FALLBACK_NOTICE}");

	let Ok(settings) = load_ci_settings(root) else {
		return Err(error);
	};

	let decisions = fail_safe_decisions(&settings, matches);
	let outputs = render_fail_safe_outputs(&decisions)?;

	write_github_outputs(github_output, &outputs)?;

	if args::format_arg(matches) == "json" {
		let report = build_fail_safe_report(root, matches, &decisions, &error);

		return render_fail_safe_json(&report);
	}

	Ok(outputs)
}

/// Build a valid [`CiDecideReport`] for `--format json --on-error run-all`.
fn build_fail_safe_report(
	root: &Path,
	matches: &ArgMatches,
	decisions: &BTreeMap<String, bool>,
	error: &MonochangeError,
) -> CiDecideReport {
	let repo_id = auth::derive_canonical_repo_id(root, args::repo_id_override(matches));
	let reason = format!(
		"gate failed ({error}); falling back to --on-error run-all (default-skip jobs will be skipped)"
	);
	let timestamp = Utc::now().to_rfc3339();
	let jobs = decisions
		.iter()
		.enumerate()
		.map(|(index, (job, &run))| {
			CiDecisionRecord {
				id: format!("dec-fallback-{}-{}", index + 1, unix_millis()),
				repo_id: repo_id.clone(),
				job: job.clone(),
				decision: decision_label(run).to_string(),
				run,
				would_run: run,
				unconditional: false,
				provider: FAIL_SAFE_PROVIDER_LABEL.to_string(),
				model: FAIL_SAFE_MODEL_LABEL.to_string(),
				reason: reason.clone(),
				unconditional_reasons: Vec::new(),
				matched_learned_rules: Vec::new(),
				affected_packages: Vec::new(),
				changed_files: Vec::new(),
				event: None,
				branch: None,
				commit: None,
				consecutive_skips_on_main: 0,
				duration_red_flag: false,
				observed_duration_seconds: None,
				threshold_minutes: 0,
				speed_suggestions: Vec::new(),
				timestamp: timestamp.clone(),
			}
		})
		.collect();
	let overall_run = decisions.values().any(|&run| run);

	CiDecideReport {
		repo_id,
		decision: decision_label(overall_run).to_string(),
		run: overall_run,
		unconditional: false,
		provider: FAIL_SAFE_PROVIDER_LABEL.to_string(),
		model: FAIL_SAFE_MODEL_LABEL.to_string(),
		reason,
		jobs,
	}
}

/// Compute fallback decisions for every configured job plus every `--job`.
///
/// `default = "run"` and `always = true` jobs map to `true`; `default = "skip"`
/// (non-`always`) jobs map to `false`.
fn fail_safe_decisions(settings: &CiSettings, matches: &ArgMatches) -> BTreeMap<String, bool> {
	let explicit_jobs = args::collect_strings(matches, "job");
	let mut decisions = BTreeMap::new();

	for (id, job) in &settings.jobs {
		let default = job.default.unwrap_or(settings.default);
		let run = job.always || default == CiDefault::Run;

		decisions.insert(id.clone(), run);
	}

	for id in explicit_jobs {
		decisions
			.entry(id)
			.or_insert(settings.default == CiDefault::Run);
	}

	decisions
}

/// Union affected workspace packages across standard and pedantic graph views.
fn combined_affected_packages(
	standard: &GraphContext,
	pedantic: Option<&GraphContext>,
) -> Vec<String> {
	let mut packages: BTreeSet<String> = standard.affected_packages().into_iter().collect();

	if let Some(pedantic) = pedantic {
		packages.extend(pedantic.affected_packages());
	}

	packages.into_iter().collect()
}

/// Prepare per-job default, configured and effective rigor, rules 1–3 state,
/// per-job `after_skips_on_main`, and graph verdicts.
fn prepare_jobs(
	input: &DecideInput,
	run_everything_reasons: &[String],
	standard_graph: &GraphContext,
	pedantic_graph: Option<&GraphContext>,
	label_rigor: Option<CiRigor>,
	on_main: bool,
	memory: &CiMemoryStore,
) -> Vec<PreparedJob> {
	let skip_limit = input.settings.run_everything.after_skips_on_main;

	input
		.jobs
		.iter()
		.map(|id| {
			let job = input.settings.jobs.get(id);
			let default = job
				.and_then(|entry| entry.default)
				.unwrap_or(input.settings.default);
			let configured_rigor = job
				.and_then(|entry| entry.rigor)
				.unwrap_or(input.settings.rigor);
			let rigor = effective_rigor(job, &input.settings, label_rigor, on_main);
			let always = job.is_some_and(|entry| entry.always);
			let after_skips_reason = if on_main {
				let prior_skips = skip_count(memory, id);
				(prior_skips >= skip_limit).then(|| {
					format!(
						"consecutive skips on main for `{id}` ({prior_skips}) reached `[ci.run_everything].after_skips_on_main` ({skip_limit})"
					)
				})
			} else {
				None
			};
			let mut learned_rule_reasons = Vec::new();
			let matched_learned_rules =
				learned_rule_matches(id, &input.changed_files, memory, &mut learned_rule_reasons);
			let graph_context = if rigor == CiRigor::Pedantic {
				pedantic_graph.unwrap_or(standard_graph)
			} else {
				standard_graph
			};
			let graph_verdict = evaluate_graph_decision_for_job(id, job, graph_context);
			let would_run_graph = if configured_rigor == rigor {
				graph_verdict.clone()
			} else {
				let configured_graph_context = if configured_rigor == CiRigor::Pedantic {
					pedantic_graph.unwrap_or(standard_graph)
				} else {
					standard_graph
				};
				evaluate_graph_decision_for_job(id, job, configured_graph_context)
			};

			if graph_verdict.source == VerdictSource::NoRule {
				eprintln!(
					"warning: no ci rule for `{id}`; graph verdict defaults to run (final decision follows default `{default}` and rigor `{rigor}`)"
				);
			}

			PreparedJob {
				id: id.clone(),
				default,
				configured_rigor,
				rigor,
				run_everything_reasons: run_everything_reasons.to_vec(),
				after_skips_reason,
				always,
				matched_learned_rules,
				learned_rule_reasons,
				graph: graph_verdict,
				would_run_graph,
			}
		})
		.collect()
}

/// Whether a job is governed by the configured model rather than bypassed by
/// rule 2 (`always = true`) or rule 3 (a matched learned rule).
fn job_needs_provider(job: &PreparedJob) -> bool {
	!job.always && job.learned_rule_reasons.is_empty()
}

/// Make at most one provider request covering every evaluated job.
///
/// When `whole_run_everything` is true (rule 1 applies to the whole run), sends
/// each job's `configured_rigor` and `would_run_graph`, since the model verdict
/// is used only for `would_run`. Otherwise sends each job's effective `rigor`
/// and `graph`, and `would_run` reuses that verdict.
async fn run_provider_phase(
	input: &DecideInput,
	prepared: &[PreparedJob],
	memory: &CiMemoryStore,
	affected_packages: &[String],
	whole_run_everything: bool,
	request_timeout: Option<Duration>,
) -> ProviderPhase {
	let provider = match input.model_source {
		ModelSource::Off => return ProviderPhase::Off,
		ModelSource::Account => {
			return ProviderPhase::Unavailable {
				provider: ModelSource::Account.provider_label().to_string(),
				model: ACCOUNT_MODEL_LABEL.to_string(),
				reason: ACCOUNT_MODEL_UNAVAILABLE_REASON.to_string(),
			};
		}
		ModelSource::Provider(provider) => provider,
	};

	// Consult the configured model even under rule 1 / `after_skips_on_main` so
	// rules 2–6 can compute an accurate `would_run` verdict for `ci verify`.
	// Provider failures produce `ModelVerdict::None` and never fail the gate.
	let needs_provider = prepared.iter().any(job_needs_provider);

	if !needs_provider {
		return ProviderPhase::Off;
	}

	let prompt_jobs: Vec<PromptJob<'_>> = prepared
		.iter()
		.filter(|job| provider != CiDecisionProvider::OpencodeGoDecision || job_needs_provider(job))
		.map(|job| {
			let (rigor, graph) = if whole_run_everything {
				(job.configured_rigor, &job.would_run_graph)
			} else {
				(job.rigor, &job.graph)
			};

			PromptJob {
				id: job.id.as_str(),
				default: job.default,
				rigor,
				graph_run: graph.run,
				graph_reason: graph.reason.as_str(),
			}
		})
		.collect();
	let prompt = DecisionPrompt {
		jobs: &prompt_jobs,
		changed_files: &input.changed_files,
		affected_packages,
		recent_history: &recent_history(memory),
	};

	let outcome = match request_timeout {
		Some(timeout) => {
			query_external_decision_provider_with_timeout(
				provider,
				&overrides_from(input),
				&prompt,
				timeout,
			)
			.await
		}
		None => query_external_decision_provider(provider, &overrides_from(input), &prompt).await,
	};

	match outcome {
		Ok(outcome) => {
			ProviderPhase::Responded(outcome.decisions, outcome.provider_used, outcome.model_used)
		}
		Err(error) => ProviderPhase::Failed(error),
	}
}

/// Format the most recent decisions for a provider prompt.
fn recent_history(memory: &CiMemoryStore) -> Vec<String> {
	memory
		.decisions
		.iter()
		.rev()
		.take(RECENT_HISTORY_LIMIT)
		.map(|decision| format!("{}={}", decision.job, decision.decision))
		.collect()
}

/// Collect every whole-run rule 1 (`[ci.run_everything]`) trigger for this invocation.
///
/// Per-job `after_skips_on_main` is evaluated per job in [`prepare_jobs`] and
/// does not trigger a whole-run override or set `run-all=true`.
fn run_everything_reasons(input: &DecideInput) -> Vec<String> {
	let mut reasons = Vec::new();

	if input.unconditional_flag {
		reasons.push("explicit `--unconditional` flag".to_string());
	}

	extend_event_reasons(&mut reasons, input);
	extend_branch_reasons(&mut reasons, input);
	extend_label_reasons(&mut reasons, input);
	extend_commit_message_reasons(&mut reasons, input);
	extend_path_reasons(&mut reasons, input);

	reasons
}

/// Add a reason when the event matches `[ci.run_everything].events`.
fn extend_event_reasons(reasons: &mut Vec<String>, input: &DecideInput) {
	let Some(event) = input.event.as_ref() else {
		return;
	};

	let matched = input
		.settings
		.run_everything
		.events
		.iter()
		.any(|candidate| candidate.eq_ignore_ascii_case(event));

	if matched {
		reasons.push(format!("event `{event}` matches run-everything events"));
	}
}

/// Add reasons when the branch or full ref matches `[ci.run_everything].branches`.
fn extend_branch_reasons(reasons: &mut Vec<String>, input: &DecideInput) {
	if let Some(branch) = input.branch.as_ref()
		&& let Some(matched) = matches_any_glob(branch, &input.settings.run_everything.branches)
	{
		reasons.push(format!(
			"branch `{branch}` matches run-everything branch pattern `{matched}`"
		));
	}

	if let Some(git_ref) = input.git_ref.as_ref()
		&& let Some(matched) = matches_any_glob(git_ref, &input.settings.run_everything.branches)
	{
		reasons.push(format!(
			"ref `{git_ref}` matches run-everything branch/ref pattern `{matched}`"
		));
	}
}

/// Add a reason for every label carrying an unconditional marker.
fn extend_label_reasons(reasons: &mut Vec<String>, input: &DecideInput) {
	for label in &input.labels {
		let lower = label.to_ascii_lowercase();

		if unconditional_marker(&lower).is_some() {
			reasons.push(format!("label `{label}` forces unconditional CI"));
		}
	}
}

/// Add a reason when the commit message carries an unconditional marker.
fn extend_commit_message_reasons(reasons: &mut Vec<String>, input: &DecideInput) {
	let Some(message) = input.commit_message.as_ref() else {
		return;
	};

	let lower = message.to_ascii_lowercase();

	if let Some(marker) = unconditional_marker(&lower) {
		reasons.push(format!(
			"commit message contains unconditional marker `{marker}`"
		));
	}
}

/// Add a reason for every changed path that matches `[ci.run_everything].paths`.
fn extend_path_reasons(reasons: &mut Vec<String>, input: &DecideInput) {
	for file in &input.changed_files {
		if let Some(matched) = matches_any_glob(file, &input.settings.run_everything.paths) {
			reasons.push(format!(
				"changed file `{file}` matches run-everything path pattern `{matched}`"
			));
		}
	}
}

/// Find the first unconditional marker in lowercase text.
fn unconditional_marker(text: &str) -> Option<&'static str> {
	UNCONDITIONAL_MARKERS
		.iter()
		.copied()
		.find(|marker| text.contains(marker))
}

/// Record which learned rules matched this job and why they force a run.
fn learned_rule_matches(
	job: &str,
	changed_files: &[String],
	memory: &CiMemoryStore,
	reasons: &mut Vec<String>,
) -> Vec<String> {
	let mut matched_rules = Vec::new();

	for rule in &memory.learned_rules {
		if rule.job != "*" && rule.job != job {
			continue;
		}

		let matched_file = changed_files
			.iter()
			.find(|file| matches_any_glob(file, &rule.patterns).is_some());

		if let Some(file) = matched_file {
			matched_rules.push(rule.id.clone());
			reasons.push(format!(
				"learned rule `{}` (from past false_negative) matched `{file}`",
				rule.id
			));
		}
	}

	matched_rules
}

/// Read the stored consecutive-skip counter for a job.
fn skip_count(memory: &CiMemoryStore, job: &str) -> u32 {
	memory
		.consecutive_skips_on_main
		.get(job)
		.copied()
		.unwrap_or(0)
}

/// Update the consecutive-skip counter after a decision on `main`.
fn update_skip_counter(
	memory: &mut CiMemoryStore,
	job: &str,
	on_main: bool,
	run: bool,
	prior_skips: u32,
) -> u32 {
	if !on_main {
		return prior_skips;
	}

	if run {
		memory.consecutive_skips_on_main.insert(job.to_string(), 0);

		return 0;
	}

	let next = prior_skips + 1;

	memory
		.consecutive_skips_on_main
		.insert(job.to_string(), next);

	next
}

/// Evaluate one job end to end and persist its record into `memory`.
fn build_job_record(
	root: &Path,
	input: &DecideInput,
	job: &PreparedJob,
	phase: &ProviderPhase,
	memory: &mut CiMemoryStore,
	on_main: bool,
) -> CiDecisionRecord {
	let prior_skips = skip_count(memory, &job.id);
	let outcome = resolve_job_outcome(job, input, phase);
	let consecutive_skips_on_main =
		update_skip_counter(memory, &job.id, on_main, outcome.run, prior_skips);
	let duration = analyze_duration(root, &job.id, input, memory);
	let sequence = memory.decisions.len() + 1;
	let mut unconditional_reasons = job.run_everything_reasons.clone();
	if let Some(reason) = job.after_skips_reason.as_ref() {
		unconditional_reasons.push(reason.clone());
	}
	unconditional_reasons.extend(job.learned_rule_reasons.iter().cloned());
	let unconditional = !unconditional_reasons.is_empty();

	CiDecisionRecord {
		id: format!("dec-{sequence}-{}", unix_millis()),
		repo_id: memory.repo_id.clone(),
		job: job.id.clone(),
		decision: decision_label(outcome.run).to_string(),
		run: outcome.run,
		would_run: outcome.would_run,
		unconditional,
		provider: outcome.provider,
		model: outcome.model,
		reason: outcome.reason,
		unconditional_reasons,
		matched_learned_rules: job.matched_learned_rules.clone(),
		affected_packages: job.graph.affected_packages.clone(),
		changed_files: input.changed_files.clone(),
		event: input.event.clone(),
		branch: input.branch.clone().or_else(|| input.git_ref.clone()),
		commit: input.commit.clone(),
		consecutive_skips_on_main,
		duration_red_flag: duration.red_flag,
		observed_duration_seconds: duration.observed_seconds,
		threshold_minutes: duration.threshold_minutes,
		speed_suggestions: duration.suggestions,
		timestamp: Utc::now().to_rfc3339(),
	}
}

/// Format the graph portion of a decision reason.
fn format_graph_part(graph: &GraphVerdict) -> String {
	let verdict = if graph.run { "run" } else { "skip" };

	format!("graph: {verdict} ({})", graph.reason)
}

/// Verdict from rules 2–6 evaluated with both effective rigor (`run`) and
/// configured rigor (`would_run`, dropping PR labels and the `main` floor).
struct RulesTwoToSixOutcome {
	effective_run: bool,
	would_run: bool,
	detail: String,
	provider: String,
	model: String,
}

/// Evaluate rules 2–6 for one job.
///
/// `effective_run` uses effective rigor (`job.rigor`) and `job.graph`.
/// `would_run` uses configured rigor (`job.configured_rigor`) and
/// `job.would_run_graph` (what a PR without labels gets, including rule 6).
fn resolve_rules_two_to_six(
	job: &PreparedJob,
	input: &DecideInput,
	phase: &ProviderPhase,
) -> RulesTwoToSixOutcome {
	let graph_part = format_graph_part(&job.graph);

	// Rule 2: `always = true` runs the job.
	if job.always {
		return RulesTwoToSixOutcome {
			effective_run: true,
			would_run: true,
			detail: format!(
				"`always = true` in `[ci.jobs]`; model: none (bypassed by always); {graph_part}"
			),
			provider: input.model_source.provider_label().to_string(),
			model: configured_model(input),
		};
	}

	// Rule 3: A learned rule matches -> run.
	if !job.learned_rule_reasons.is_empty() {
		return RulesTwoToSixOutcome {
			effective_run: true,
			would_run: true,
			detail: format!(
				"learned rule ({}); model: none (bypassed by learned rule); {graph_part}",
				job.learned_rule_reasons.join("; ")
			),
			provider: input.model_source.provider_label().to_string(),
			model: configured_model(input),
		};
	}

	// Rules 4, 5, and 6: combine D, R, M, and G.
	let (model_verdict, model_part, provider, model) = extract_model_verdict(job, input, phase);
	let effective_run = evaluate_decision_rule(
		job.default,
		job.rigor,
		model_verdict,
		job.graph.run,
		job.graph.has_unowned_files(),
	);
	let would_run = evaluate_decision_rule(
		job.default,
		job.configured_rigor,
		model_verdict,
		job.would_run_graph.run,
		job.would_run_graph.has_unowned_files(),
	);
	let detail = if model_verdict == ModelVerdict::Skip && effective_run {
		format!("{model_part}; {}; {graph_part}", format_skip_overrule(job))
	} else {
		format!("{model_part}; {graph_part}")
	};

	RulesTwoToSixOutcome {
		effective_run,
		would_run,
		detail,
		provider,
		model,
	}
}

/// Explain why a `model = skip` verdict was overruled at `strict` or `pedantic` rigor.
fn format_skip_overrule(job: &PreparedJob) -> String {
	if let Some((first, rest)) = job.graph.unowned_files.split_first() {
		if rest.is_empty() {
			return format!(
				"model skip overruled at {} rigor: unowned changed file `{first}` cannot be vetoed",
				job.rigor
			);
		}

		return format!(
			"model skip overruled at {} rigor: unowned changed files `{first}` and {} more cannot be vetoed",
			job.rigor,
			rest.len()
		);
	}

	format!(
		r#"model skip overruled at {} rigor: default = "run" follows graph verdict"#,
		job.rigor
	)
}

/// Extract one job's model verdict, formatted reason fragment, and provider labels.
fn extract_model_verdict(
	job: &PreparedJob,
	input: &DecideInput,
	phase: &ProviderPhase,
) -> (ModelVerdict, String, String, String) {
	match phase {
		ProviderPhase::Off => {
			(
				ModelVerdict::None,
				r#"model: none (model = "off")"#.to_string(),
				GRAPH_PROVIDER_LABEL.to_string(),
				GRAPH_MODEL_LABEL.to_string(),
			)
		}
		ProviderPhase::Unavailable {
			provider,
			model,
			reason,
		} => {
			(
				ModelVerdict::None,
				format!("model: none ({reason})"),
				provider.clone(),
				model.clone(),
			)
		}
		ProviderPhase::Failed(error) => {
			(
				ModelVerdict::None,
				format!("model: none (provider failed: {error})"),
				GRAPH_PROVIDER_LABEL.to_string(),
				configured_model(input),
			)
		}
		ProviderPhase::Responded(decisions, provider_used, model_used) => {
			match decisions.get(&job.id) {
				None => {
					(
						ModelVerdict::None,
						"model: none (provider response omitted this job)".to_string(),
						provider_used.clone(),
						model_used.clone(),
					)
				}
				Some(decision) => {
					let (verdict, verb) = if decision.run {
						(ModelVerdict::Run, "run")
					} else {
						(ModelVerdict::Skip, "skip")
					};

					(
						verdict,
						format!("model said {verb} ({})", decision.reason),
						provider_used.clone(),
						model_used.clone(),
					)
				}
			}
		}
	}
}

/// Resolve the final `run`, `would_run`, `reason`, `provider`, and `model` for a job applying rules 1–6.
fn resolve_job_outcome(
	job: &PreparedJob,
	input: &DecideInput,
	phase: &ProviderPhase,
) -> JobOutcome {
	let prefix = format!("default {}, rigor {}", job.default, job.rigor);
	let base = resolve_rules_two_to_six(job, input, phase);

	let mut forced_reasons = job.run_everything_reasons.clone();
	if let Some(after_skips) = job.after_skips_reason.as_ref() {
		forced_reasons.push(after_skips.clone());
	}

	// Rule 1 (whole-run) or per-job `after_skips_on_main` forces `run = true`
	// while preserving `would_run` from rules 2–6 at configured rigor.
	if !forced_reasons.is_empty() {
		return JobOutcome {
			run: true,
			would_run: base.would_run,
			reason: format!(
				"{prefix}: run-everything ({}); would_run={} (configured rigor {}: {})",
				forced_reasons.join("; "),
				base.would_run,
				job.configured_rigor,
				base.detail
			),
			provider: base.provider,
			model: base.model,
		};
	}

	let reason = if base.would_run == base.effective_run {
		format!("{prefix}: {}", base.detail)
	} else {
		format!(
			"{prefix}: {}; would_run={} (configured rigor {})",
			base.detail, base.would_run, job.configured_rigor
		)
	};

	JobOutcome {
		run: base.effective_run,
		would_run: base.would_run,
		reason,
		provider: base.provider,
		model: base.model,
	}
}

/// Model override when supplied, otherwise the active source's default model.
fn configured_model(input: &DecideInput) -> String {
	if let Some(model) = input.model_override.clone() {
		return model;
	}

	match input.model_source {
		ModelSource::Off => GRAPH_MODEL_LABEL.to_string(),
		ModelSource::Account => ACCOUNT_MODEL_LABEL.to_string(),
		ModelSource::Provider(provider) => default_model(provider).to_string(),
	}
}

/// Build provider overrides from the parsed input.
fn overrides_from(input: &DecideInput) -> ProviderOverrides<'_> {
	ProviderOverrides {
		model: input.model_override.as_deref(),
		api_url: input.api_url_override.as_deref(),
		api_key: input.api_key_override.as_deref(),
		api_key_env: input.api_key_env.as_deref(),
		account_id: input.account_id_override.as_deref(),
		thresholds: input.thresholds.as_ref(),
	}
}

/// Default model identifier for a provider.
fn default_model(provider: CiDecisionProvider) -> &'static str {
	match provider {
		CiDecisionProvider::Graph => GRAPH_MODEL_LABEL,
		CiDecisionProvider::Jev => super::provider::JEV_MODEL_LABEL,
		other => default_model_for(other).expect("external providers have an endpoint preset"),
	}
}

/// Analyse observed or historical duration against the job's threshold.
fn analyze_duration(
	root: &Path,
	job: &str,
	input: &DecideInput,
	memory: &CiMemoryStore,
) -> DurationAnalysis {
	let is_rust = is_rust_job_or_context(job, &input.changed_files, root);
	let threshold_minutes = duration_threshold_minutes(
		is_rust,
		input.max_duration_minutes,
		input.rust_max_duration_minutes,
	);
	let observed_seconds = input
		.explicit_duration
		.or_else(|| historical_max_duration(memory, job));
	let red_flag = observed_seconds
		.is_some_and(|seconds| exceeds_duration_threshold(seconds, threshold_minutes));
	let suggestions =
		optional_duration_suggestions(job, is_rust, observed_seconds, threshold_minutes);

	DurationAnalysis {
		red_flag,
		observed_seconds,
		threshold_minutes,
		suggestions,
	}
}

/// Longest verification duration recorded for a job.
fn historical_max_duration(memory: &CiMemoryStore, job: &str) -> Option<u64> {
	memory
		.verifications
		.iter()
		.filter(|verification| verification.job == *job)
		.map(|verification| verification.duration_seconds)
		.max()
}

/// Build the aggregate report, using the first job as the headline decision.
fn build_decide_report(repo_id: &str, records: Vec<CiDecisionRecord>) -> CiDecideReport {
	let overall_run = records.iter().any(|record| record.run);
	let overall_unconditional = records.iter().any(|record| record.unconditional);
	let primary = records
		.first()
		.cloned()
		.unwrap_or_else(|| panic!("`ci decide` always evaluates at least one job"));

	CiDecideReport {
		repo_id: repo_id.to_string(),
		decision: decision_label(overall_run).to_string(),
		run: overall_run,
		unconditional: overall_unconditional,
		provider: primary.provider,
		model: primary.model,
		reason: primary.reason,
		jobs: records,
	}
}

/// CLI decision label for a boolean verdict.
fn decision_label(run: bool) -> &'static str {
	if run { "y" } else { "n" }
}

/// Milliseconds since the Unix epoch, used to keep record ids unique.
fn unix_millis() -> u128 {
	std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map_or(0, |duration| duration.as_millis())
}
