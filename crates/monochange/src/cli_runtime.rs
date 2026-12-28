use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

const PROCESS_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
/// Lines of each captured stream a command failure repeats after its output
/// already streamed live.
const STREAMED_FAILURE_OUTPUT_LINES: usize = 20;

use clap::ArgMatches;
use clap::parser::ValueSource;
use monochange_core::ChangesetPolicyStatus;
use monochange_core::CliCommandDefinition;
use monochange_core::CliInputKind;
use monochange_core::CliStepDefinition;
use monochange_core::CliStepInputValue;
use monochange_core::CommandVariable;
use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::ShellConfig;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceChangeRequestOutcome;
use monochange_core::SourceConfiguration;
use monochange_core::SourceReleaseOutcome;
use monochange_core::SourceReleaseRequest;
use monochange_telemetry::CommandTelemetry;
use monochange_telemetry::StepTelemetry;
use monochange_telemetry::TelemetryOutcome;
use monochange_telemetry::TelemetrySink;
use serde::Serialize;
use serde::ser::SerializeMap;
use serde::ser::SerializeStruct;

use crate::changeset_policy::affected_cohorts_for_evaluation;
use crate::changeset_policy::check_changeset_bump_alignment;
use crate::cli::command_supports_cohort_selection;
use crate::cli::command_supports_prepared_release_artifact;
use crate::cli::command_supports_release_diff_preview;
use crate::cohort_release_marker::build_cohort_release_requests;
use crate::maybe_load_prepared_release_execution;
use crate::output::CommandStream;
use crate::output::ProgressFormat;
use crate::output::ProgressReporter;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::display_width;
use crate::output::text::plural;
use crate::output::text::summarize_log;
use crate::prepared_release_cache::discard_prepared_release_cache;
use crate::prepared_release_cache::maybe_load_prepared_release_execution_for_cohort;
use crate::prepared_release_cache::resolve_prepared_release_artifact_path_for_cohort;
use crate::prepared_release_cache::save_prepared_release_execution_for_cohort;
use crate::release_branch_policy;
use crate::release_record::discover_newest_release_record;
use crate::workspace_ops::map_from_entries;
use crate::*;

pub(crate) async fn execute_matches_with_progress(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	cli_command_name: &str,
	cli_command_matches: &ArgMatches,
	quiet: bool,
	progress: Option<&mut ProgressReporter>,
) -> MonochangeResult<String> {
	let cli_command = configuration
		.cli
		.iter()
		.find(|cli_command| cli_command.name == cli_command_name)
		.cloned()
		.or_else(|| synthetic_step_command_definition(cli_command_name).ok());
	let Some(cli_command) = cli_command else {
		return Err(MonochangeError::Config(format!(
			"unknown command `{cli_command_name}`"
		)));
	};

	let inputs = collect_cli_command_inputs(&cli_command, cli_command_matches);
	let dry_run = cli_command.dry_run || cli_command_matches.get_flag("dry-run");
	let show_diff =
		command_supports_release_diff_preview(&cli_command) && cli_command_matches.get_flag("diff");
	let progress_format = cli_command_matches
		.get_one::<String>("progress-format")
		.map_or_else(
			|| {
				std::env::var("MONOCHANGE_PROGRESS_FORMAT")
					.ok()
					.map_or(Ok(ProgressFormat::Auto), |value| {
						parse_progress_format(&value)
					})
			},
			|value| parse_progress_format(value),
		)?;
	let prepared_release_path = command_supports_prepared_release_artifact(&cli_command)
		.then(|| cli_command_matches.get_one::<String>("prepared-release"))
		.flatten()
		.map(PathBuf::from);
	Box::pin(execute_cli_command_with_options(
		root,
		configuration,
		&cli_command,
		ExecuteCliCommandOptions {
			dry_run,
			quiet,
			show_diff,
			inputs,
			prepared_release_path,
			progress_format,
			progress,
		},
	))
	.await
}

fn parse_progress_format(value: &str) -> MonochangeResult<ProgressFormat> {
	ProgressFormat::parse(value).ok_or_else(|| {
		MonochangeError::Config(format!(
			"unknown progress format `{value}`; expected one of: auto, unicode, ascii, json"
		))
	})
}

fn telemetry_progress_format(format: ProgressFormat) -> &'static str {
	match format {
		ProgressFormat::Auto => "auto",
		ProgressFormat::Unicode => "unicode",
		ProgressFormat::Ascii => "ascii",
		ProgressFormat::Json => "json",
	}
}

pub(crate) fn collect_cli_command_inputs(
	cli_command: &CliCommandDefinition,
	matches: &ArgMatches,
) -> BTreeMap<String, Vec<String>> {
	let mut inputs = BTreeMap::new();

	for input in &cli_command.inputs {
		let value_source = matches.value_source(input.name.as_str());

		let values = match input.kind {
			CliInputKind::StringList => {
				matches
					.get_many::<String>(input.name.as_str())
					.map(|values| values.cloned().collect::<Vec<_>>())
					.unwrap_or_default()
			}
			CliInputKind::Boolean => {
				if input.default.as_deref() == Some("true") {
					matches
						.get_one::<String>(input.name.as_str())
						.map(|value| vec![value.clone()])
						.unwrap_or_default()
				} else if matches.get_flag(input.name.as_str()) {
					vec!["true".to_string()]
				} else {
					Vec::new()
				}
			}
			CliInputKind::String | CliInputKind::Path | CliInputKind::Choice => {
				// Special case: `change` command with `bump` default value
				if cli_command.name == "change"
					&& input.name == "bump"
					&& value_source == Some(ValueSource::DefaultValue)
				{
					Vec::new()
				} else {
					matches
						.get_one::<String>(input.name.as_str())
						.map(|value| vec![value.clone()])
						.unwrap_or_default()
				}
			}
		};

		inputs.insert(input.name.clone(), values);
	}

	if command_supports_cohort_selection(cli_command) && !inputs.contains_key("cohort") {
		let values = matches
			.get_one::<String>("cohort")
			.map(|value| vec![value.clone()])
			.unwrap_or_default();
		inputs.insert("cohort".to_string(), values);
	}

	if command_supports_prepared_release_artifact(cli_command) {
		if !inputs.contains_key("refresh") {
			let values = if matches.get_flag("refresh") {
				vec!["true".to_string()]
			} else {
				Vec::new()
			};
			inputs.insert("refresh".to_string(), values);
		}

		if !inputs.contains_key("pull_request") {
			let values = matches
				.get_one::<String>("pull_request")
				.map(|value| vec![value.clone()])
				.unwrap_or_default();
			inputs.insert("pull_request".to_string(), values);
		}
	}

	inputs
}

fn resolve_step_inputs(
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
	step: &CliStepDefinition,
) -> MonochangeResult<BTreeMap<String, Vec<String>>> {
	if step.inputs().is_empty() {
		return Ok(BTreeMap::new());
	}

	let mut resolved = BTreeMap::new();
	let mut template_context = None;

	for (input_name, input_value) in step.inputs() {
		let values = match input_value {
			CliStepInputValue::Inherited => {
				context.inputs.get(input_name).cloned().unwrap_or_default()
			}
			_ => {
				resolve_step_input_override(
					input_value,
					context,
					configuration,
					&mut template_context,
				)?
			}
		};

		resolved.insert(input_name.clone(), values);
	}

	Ok(resolved)
}

fn resolve_step_input_override(
	input_value: &CliStepInputValue,
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
	template_context: &mut Option<serde_json::Map<String, serde_json::Value>>,
) -> MonochangeResult<Vec<String>> {
	match input_value {
		CliStepInputValue::Inherited => Ok(Vec::new()),
		CliStepInputValue::Boolean(value) => Ok(vec![value.to_string()]),
		CliStepInputValue::List(values) => {
			let mut resolved = Vec::new();
			for value in values {
				let values =
					resolve_step_input_template(value, context, configuration, template_context)?;
				resolved.extend(values);
			}

			Ok(resolved)
		}
		CliStepInputValue::String(value) => {
			resolve_step_input_template(value, context, configuration, template_context)
		}
	}
}

fn resolve_step_input_template(
	template: &str,
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
	template_context: &mut Option<serde_json::Map<String, serde_json::Value>>,
) -> MonochangeResult<Vec<String>> {
	if !command_contains_template(template) {
		return Ok(vec![template.to_string()]);
	}

	if let Some(input_name) = parse_direct_input_template_reference(template) {
		return Ok(context.inputs.get(input_name).cloned().unwrap_or_default());
	}

	let needs_config = template.contains("config");
	let template_context = template_context.get_or_insert_with(|| {
		build_cli_template_context_inner(
			context,
			configuration,
			&context.inputs,
			None,
			needs_config,
		)
	});
	if needs_config {
		ensure_template_context_config(template_context, context, configuration);
	}

	if let Some(path) = parse_direct_template_reference(template) {
		return Ok(lookup_template_value_in_map(template_context, path)
			.map_or_else(Vec::new, template_value_to_input_values));
	}

	let jinja_context = minijinja::Value::from_serialize(&*template_context);
	Ok(vec![render_jinja_template(template, &jinja_context)?])
}

fn parse_direct_input_template_reference(template: &str) -> Option<&str> {
	let input_name = parse_direct_template_reference(template)?.strip_prefix("inputs.")?;

	if input_name.contains('.') {
		None
	} else {
		Some(input_name)
	}
}

pub(crate) fn parse_direct_template_reference(template: &str) -> Option<&str> {
	let trimmed = template.trim();
	let inner = trimmed.strip_prefix("{{")?.strip_suffix("}}")?.trim();

	if inner.is_empty()
		|| !matches!(
			inner.chars().next(),
			Some(first) if first.is_ascii_alphabetic() || first == '_'
		) || inner
		.split('.')
		.any(|segment| matches!(segment, "true" | "false" | "null" | "none"))
		|| !inner
			.chars()
			.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.')
	{
		return None;
	}
	Some(inner)
}

fn lookup_template_value_in_map<'a>(
	map: &'a serde_json::Map<String, serde_json::Value>,
	path: &str,
) -> Option<&'a serde_json::Value> {
	let mut segments = path.split('.');
	let first = segments.next()?;
	let mut current = map.get(first)?;

	for segment in segments {
		current = match current {
			serde_json::Value::Object(map) => map.get(segment)?,
			serde_json::Value::Array(items) => items.get(segment.parse::<usize>().ok()?)?,
			_ => return None,
		};
	}

	Some(current)
}

pub(crate) fn template_value_to_input_values(value: &serde_json::Value) -> Vec<String> {
	match value {
		serde_json::Value::Null => Vec::new(),
		serde_json::Value::Bool(value) => vec![value.to_string()],
		serde_json::Value::Number(value) => vec![value.to_string()],
		serde_json::Value::String(value) => vec![value.clone()],
		serde_json::Value::Array(values) => {
			values
				.iter()
				.flat_map(template_value_to_input_values)
				.collect()
		}
		serde_json::Value::Object(_) => vec![value.to_string()],
	}
}

const RELEASE_MANIFEST_FILE_NAME: &str = "release-manifest.json";

fn default_release_manifest_relative_path(
	cohort: &monochange_core::cohort::CohortSelector,
) -> PathBuf {
	monochange_core::cohort::local_cache_relative_path(RELEASE_MANIFEST_FILE_NAME, cohort)
}
pub(crate) async fn write_release_manifest_file_for_cohort(
	root: &Path,
	path: &Path,
	manifest: &ReleaseManifest,
	cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<PathBuf> {
	let resolved_path = resolve_config_path(root, path);
	ensure_monochange_artifact_ignored(root, &resolved_path).await?;
	let rendered = render_release_manifest_json_for_cohort(OutputFormat::Json, manifest, cohort)?;
	let content = rendered.into_bytes();
	if fs::read(&resolved_path).is_ok_and(|existing| existing == content) {
		return Ok(root_relative(root, &resolved_path));
	}
	let update = FileUpdate {
		path: resolved_path.clone(),
		content,
	};
	apply_file_updates(&[update])?;
	Ok(root_relative(root, &resolved_path))
}

async fn write_default_release_manifest_file_for_cohort(
	root: &Path,
	manifest: &ReleaseManifest,
	cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<PathBuf> {
	let path = default_release_manifest_relative_path(cohort);
	write_release_manifest_file_for_cohort(root, &path, manifest, cohort).await
}

fn load_workspace_cohorts_for_runtime(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
) -> MonochangeResult<monochange_config::LoadedWorkspaceConfiguration> {
	if !monochange_config::config_path(root).is_file() {
		return Ok(monochange_config::LoadedWorkspaceConfiguration {
			configuration: configuration.clone(),
			cohorts: Vec::new(),
			resolved_cohorts: Vec::new(),
		});
	}

	let mut loaded = monochange_config::load_workspace_configuration_with_cohorts(root)?;
	// Preserve caller-supplied configuration overrides (such as mock source
	// URLs in tests) while using the validated cohort tables from disk.
	loaded.configuration = configuration.clone();
	Ok(loaded)
}

fn should_write_release_record_for_prepared_release(
	prepared_release: &PreparedRelease,
	write_empty_release_record: bool,
) -> bool {
	write_empty_release_record || !prepared_release.released_packages.is_empty()
}
#[allow(clippy::too_many_arguments)]
async fn ensure_prepared_release_for_consumer_step(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	context: &mut CliContext,
	prepared_release_path: Option<&Path>,
	cohort: &monochange_core::cohort::CohortSelector,
	dry_run: bool,
	build_file_diffs: bool,
	step_name: &str,
) -> MonochangeResult<bool> {
	if context.prepared_release.is_some() {
		if let Some(prepared_cohort) = context.prepared_cohort.as_ref()
			&& prepared_cohort != cohort
		{
			return Err(MonochangeError::Config(format!(
				"`{step_name}` requested cohort `{cohort}`, but the prepared release in this workflow belongs to cohort `{prepared_cohort}`"
			)));
		}

		return Ok(true);
	}

	let loaded = maybe_load_prepared_release_execution_for_cohort(
		root,
		configuration,
		prepared_release_path,
		cohort,
		dry_run,
		build_file_diffs,
	)
	.await?;
	let Some(loaded) = loaded else {
		return Ok(false);
	};
	let originating_command = loaded.originating_command.ok_or_else(|| {
		MonochangeError::Config(format!(
			"`{step_name}` requires a prepared release artifact with its originating command; rerun the original `PrepareRelease` workflow from trusted workspace inputs. If the producer changes, restore the expected record from trusted preparation or explicitly enable `update_release_json` repair"
		))
	})?;
	context.command_logs.push(loaded.message);
	context.originating_command = Some(originating_command);
	context.prepared_cohort = Some(cohort.clone());
	context.active_cohort = Some(cohort.clone());

	if context.cut_context.cut_base_commit.is_none() {
		context.cut_context.cut_base_commit = loaded.cut_base_commit;
	}
	context.prepared_file_diffs = loaded.execution.file_diffs;
	context.handoff_changesets = loaded.execution.handoff_changesets;
	context.cohort_fingerprint = loaded.execution.cohort_fingerprint;
	context.prepared_release = Some(loaded.execution.prepared_release);
	Ok(true)
}

/// Load the prepared release for a step that writes it.
///
/// Returns `false` when there is none because `PrepareRelease` skipped a merged,
/// untagged cut in an earlier process, so this step must skip it too. A prepared
/// release needs no check here: each write to the remote has its own.
async fn load_prepared_release_or_skip(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	cohort: &monochange_core::cohort::CohortSelector,
	source: Option<&SourceConfiguration>,
	is_explicit: bool,
	build_file_diffs: bool,
	step_name: &str,
) -> MonochangeResult<bool> {
	if ensure_prepared_release_for_consumer_step(
		state.root,
		state.configuration,
		context,
		state.prepared_release_path,
		cohort,
		state.dry_run,
		build_file_diffs,
		step_name,
	)
	.await?
	{
		return Ok(true);
	}

	if let Some(source) = source
		&& source.pull_requests.strategy.is_cut()
		&& git_support::git_has_origin(state.root).await?
	{
		match read_untagged_cut(state, cohort, source).await {
			Ok((_, Some(cut))) => {
				skip_for_untagged_cut(context, cut, is_explicit)?;
				return Ok(false);
			}
			Ok((_, None)) => {}
			Err(error) if state.dry_run => {
				tracing::debug!(%error, "ignoring untagged cut lookup error during dry-run");
			}
			// This step fails anyway, and callers match on the error below.
			Err(error) => tracing::warn!("{}", error.render()),
		}
	}

	Err(MonochangeError::Config(format!(
		"`{step_name}` requires a previous `PrepareRelease` step or a reusable prepared release artifact"
	)))
}

fn publish_release_source_configuration(
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<SourceConfiguration> {
	let mut source = cohort::effective_source(loaded_cohorts, cohort).ok_or_else(|| {
		MonochangeError::Config("`PublishRelease` requires `[source]` configuration".to_string())
	})?;

	if parse_boolean_step_input(step_inputs, "draft")?.unwrap_or(false) {
		source.releases.draft = true;
	}

	Ok(source)
}

pub(crate) fn build_release_results(
	dry_run: bool,
	requests: &[SourceReleaseRequest],
	publish: impl FnOnce() -> MonochangeResult<Vec<SourceReleaseOutcome>>,
) -> MonochangeResult<Vec<String>> {
	if dry_run {
		Ok(requests
			.iter()
			.map(|request| {
				format!(
					"dry-run {} {} ({}) via {}",
					request.repository, request.tag_name, request.name, request.provider
				)
			})
			.collect())
	} else {
		Ok(publish()?
			.into_iter()
			.map(|result| {
				format!(
					"{} {} ({}) via {}",
					result.repository,
					result.tag_name,
					format_source_operation(&result.operation),
					result.provider
				)
			})
			.collect())
	}
}

// patch-coverage:ignore-start -- provider-backed publish path requires live hosted-source adapters; formatting is covered separately.
async fn build_release_results_for_source(
	dry_run: bool,
	source: &SourceConfiguration,
	requests: &[SourceReleaseRequest],
	latest: Option<&monochange_hosting::cohort::LatestReleasePolicy>,
) -> MonochangeResult<Vec<String>> {
	if dry_run {
		return build_release_results(dry_run, requests, || Ok(Vec::new()));
	}

	let outcomes = publish_source_release_requests(source, requests, latest).await?;
	Ok(outcomes
		.into_iter()
		.map(|result| {
			format!(
				"{} {} ({}) via {}",
				result.repository,
				result.tag_name,
				format_source_operation(&result.operation),
				result.provider
			)
		})
		.collect())
}
// patch-coverage:ignore-end
pub(crate) fn build_release_request_result(
	dry_run: bool,
	request: &SourceChangeRequest,
	publish: impl FnOnce() -> MonochangeResult<SourceChangeRequestOutcome>,
) -> MonochangeResult<ReleaseRequestResult> {
	if dry_run {
		Ok(ReleaseRequestResult {
			summary: format!(
				"dry-run {} {} -> {} via {}",
				request.repository, request.head_branch, request.base_branch, request.provider
			),
			number: None,
			url: None,
		})
	} else {
		Ok(publish()?.into())
	}
}

async fn build_release_request_result_for_source(
	dry_run: bool,
	source: &SourceConfiguration,
	root: &Path,
	request: &SourceChangeRequest,
	tracked_paths: &[PathBuf],
	no_verify: bool,
	stage_all: bool,
) -> MonochangeResult<ReleaseRequestResult> {
	if dry_run {
		build_release_request_result(dry_run, request, || unreachable!())
	} else {
		// patch-coverage:ignore-start -- provider-backed publish path requires live hosted-source adapters.
		let result = publish_source_change_request(
			source,
			root,
			request,
			tracked_paths,
			no_verify,
			stage_all,
		)
		.await?;
		Ok(result.into())
	} // patch-coverage:ignore-end
}

pub(crate) fn build_issue_comment_results(
	dry_run: bool,
	plans: &[HostedIssueCommentPlan],
	publish: impl FnOnce() -> MonochangeResult<Vec<monochange_core::HostedIssueCommentOutcome>>,
) -> MonochangeResult<Vec<String>> {
	if dry_run {
		Ok(plans
			.iter()
			.map(|plan| format!("dry-run {} {}", plan.repository, plan.issue_id))
			.collect())
	} else {
		Ok(publish()?
			.into_iter()
			.map(|result| {
				format!(
					"{} {} ({})",
					result.repository,
					result.issue_id,
					match result.operation {
						monochange_core::HostedIssueCommentOperation::Created => "created",
						monochange_core::HostedIssueCommentOperation::SkippedExisting => {
							"skipped_existing"
						}
						monochange_core::HostedIssueCommentOperation::SkippedMissing => {
							"skipped_missing"
						}
						monochange_core::HostedIssueCommentOperation::Closed => "closed",
					}
				)
			})
			.collect())
	}
}

// patch-coverage:ignore-start -- provider-backed issue comments require live hosted-source adapters; formatting is covered separately.
async fn build_issue_comment_results_for_source(
	dry_run: bool,
	source: &SourceConfiguration,
	plans: &[HostedIssueCommentPlan],
) -> MonochangeResult<Vec<String>> {
	if dry_run {
		return build_issue_comment_results(dry_run, plans, || Ok(Vec::new()));
	}

	let adapter = hosted_sources::configured_hosted_source_adapter(source);
	Ok(adapter
		.comment_released_issues_with_plans(source, plans)
		.await?
		.into_iter()
		.map(|result| {
			format!(
				"{} {} ({})",
				result.repository,
				result.issue_id,
				match result.operation {
					monochange_core::HostedIssueCommentOperation::Created => "created",
					monochange_core::HostedIssueCommentOperation::SkippedExisting =>
						"skipped_existing",
					monochange_core::HostedIssueCommentOperation::SkippedMissing =>
						"skipped_missing",
					monochange_core::HostedIssueCommentOperation::Closed => "closed",
				}
			)
		})
		.collect())
}

// patch-coverage:ignore-end
pub(crate) struct ExecuteCliCommandOptions<'a> {
	pub(crate) dry_run: bool,
	pub(crate) quiet: bool,
	pub(crate) show_diff: bool,
	pub(crate) inputs: BTreeMap<String, Vec<String>>,
	pub(crate) prepared_release_path: Option<PathBuf>,
	pub(crate) progress_format: ProgressFormat,
	pub(crate) progress: Option<&'a mut ProgressReporter>,
}

// patch-coverage:ignore-start -- real publish enforcement branches are integration-boundary guards; dry-run and error flows are covered.
#[tracing::instrument(skip_all, fields(command = cli_command.name))]
pub(crate) async fn execute_cli_command_with_options(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	cli_command: &CliCommandDefinition,
	options: ExecuteCliCommandOptions<'_>,
) -> MonochangeResult<String> {
	let ExecuteCliCommandOptions {
		dry_run,
		quiet,
		show_diff,
		inputs,
		prepared_release_path,
		progress_format,
		progress,
	} = options;
	let loaded_cohorts = load_workspace_cohorts_for_runtime(root, configuration)?;
	let initial_active_cohort = inputs
		.get("cohort")
		.and_then(|values| values.first())
		.map(String::as_str)
		.and_then(|raw| {
			cohort::resolve_requested_cohort(&loaded_cohorts, Some(raw), dry_run, false)
				.ok()
				.and_then(|resolved| {
					match resolved {
						cohort::RequestedCohort::Single(selector) => Some(selector),
						cohort::RequestedCohort::All => None,
					}
				})
		})
		.or_else(|| {
			(!loaded_cohorts.has_cohorts())
				.then_some(monochange_core::cohort::CohortSelector::Default)
		});
	let output_format = cli_command_output_format(&inputs)?;
	let mut context = CliContext {
		root: root.to_path_buf(),
		dry_run,
		quiet,
		show_diff,
		output_format,
		last_step_inputs: inputs.clone(),
		inputs,
		prepared_release: None,
		originating_command: None,
		active_cohort: initial_active_cohort,
		prepared_cohort: None,
		handoff_changesets: Vec::new(),
		cohort_fingerprint: None,
		all_cohort_plans: None,
		prepared_file_diffs: Vec::new(),
		release_manifest_path: None,
		release_requests: Vec::new(),
		latest_policy: None,
		published_cohort: None,
		release_results: Vec::new(),
		release_request: None,
		release_request_result: None,
		empty_cohort: None,
		current_release_request: None,
		release_commit_report: None,
		package_publish_report: None,
		rate_limit_report: None,
		issue_comment_plans: Vec::new(),
		issue_comment_results: Vec::new(),
		changeset_policy_evaluation: None,
		affected_cohorts: Vec::new(),
		uncovered_cohorts: Vec::new(),
		changeset_diagnostics: None,
		retarget_report: None,
		sync_report: None,
		cut_context: release_cut::CutExecutionContext::default(),
		step_outputs: BTreeMap::new(),
		command_logs: Vec::new(),
		command_results: Vec::new(),
	};
	let mut output = None;
	let command_started_at = Instant::now();
	let mut owned_progress = progress
		.is_none()
		.then(|| ProgressReporter::new(cli_command, dry_run, quiet, progress_format));
	let progress = progress.unwrap_or_else(|| {
		owned_progress
			.as_mut()
			.expect("an owned progress reporter exists")
	});
	progress.configure_command(cli_command, dry_run);
	progress.command_started();
	let telemetry = CliTelemetry::new(
		TelemetrySink::from_env(),
		cli_command,
		dry_run,
		show_diff,
		progress_format,
		command_started_at,
	);
	let mut command_error = None;
	let mut reused_prepared_release_path: Option<PathBuf> = None;

	for (step_index, step) in cli_command.steps.iter().enumerate() {
		let step_started_at = Instant::now();
		let show_progress = step_shows_progress(step);

		if command_error.is_some() && !step.always_run() {
			if show_progress {
				progress.step_skipped(step_index, step, None, Some("an earlier step failed"));
			}

			telemetry.capture_step(
				step_index,
				step,
				true,
				Duration::default(),
				TelemetryOutcome::Skipped,
				None,
			);
			continue;
		}

		if show_progress {
			progress.step_started(step_index, step);
		}

		let step_inputs = match resolve_step_inputs(&context, Some(configuration), step) {
			Ok(step_inputs) => step_inputs,
			Err(error) => {
				let elapsed = step_started_at.elapsed();
				report_cli_step_failure(progress, show_progress, step_index, step, elapsed, &error);
				telemetry.capture_step(
					step_index,
					step,
					false,
					elapsed,
					TelemetryOutcome::Error,
					Some(&error),
				);
				command_error.get_or_insert(error);
				continue;
			}
		};

		let should_execute = match should_execute_cli_step_with_configuration(
			step,
			&context,
			Some(configuration),
			&step_inputs,
		) {
			Ok(should_execute) => should_execute,
			Err(error) => {
				let elapsed = step_started_at.elapsed();
				report_cli_step_failure(progress, show_progress, step_index, step, elapsed, &error);
				telemetry.capture_step(
					step_index,
					step,
					false,
					elapsed,
					TelemetryOutcome::Error,
					Some(&error),
				);
				command_error.get_or_insert(error);
				continue;
			}
		};

		if !should_execute {
			record_skipped_cli_step(&mut context, step, step_index, progress, show_progress);
			telemetry.capture_step(
				step_index,
				step,
				true,
				step_started_at.elapsed(),
				TelemetryOutcome::Skipped,
				None,
			);
			continue;
		}

		context.last_step_inputs = step_inputs.clone();

		tracing::debug!(step = step.kind_name(), "executing CLI step");
		let mut step_phase_timings = Vec::new();
		let mut skipped_for_dry_run = false;
		// A `Command` step never replaces the command-level output, so the
		// dispatcher must know the arm that ran without rendering anything.
		let mut command_step_ran = false;
		if !matches!(step, CliStepDefinition::PrepareRelease { .. }) {
			reused_prepared_release_path = None;
		}
		let state = StepExecutionState {
			root,
			configuration,
			loaded_cohorts: &loaded_cohorts,
			cli_command,
			dry_run,
			prepared_release_path: prepared_release_path.as_deref(),
			show_progress,
			step_index,
			step,
			step_inputs: &step_inputs,
		};
		let step_output: MonochangeResult<Option<String>> = Box::pin(async {
			match step {
				CliStepDefinition::Config { .. } => execute_config_step(&state, &context),
				CliStepDefinition::Validate { .. } => {
					execute_validate_step(&state, &context, progress)
				}
				CliStepDefinition::Discover { .. } => execute_discover_step(&state, &context),
				CliStepDefinition::DisplayVersions { .. } => {
					execute_display_versions_step(
						&state,
						&context,
						progress,
						&mut step_phase_timings,
					)
					.await
				}
				CliStepDefinition::CreateChangeFile { .. } => {
					execute_create_change_file_step(
						root,
						configuration,
						&step_inputs,
						progress,
						step_index,
						step,
						context.dry_run,
					)
					.map(Some)
				}
				CliStepDefinition::PrepareRelease {
					allow_empty_changesets,
					..
				} => {
					Box::pin(execute_prepare_release_step(
						&state,
						&mut context,
						progress,
						&mut step_phase_timings,
						&mut reused_prepared_release_path,
						*allow_empty_changesets,
					))
					.await
				}
				CliStepDefinition::VerifyReleaseBranch { .. } => {
					execute_verify_release_branch_step(&state).await
				}
				CliStepDefinition::PublishRelease { .. } => {
					execute_publish_release_step(&state, &mut context).await
				}
				CliStepDefinition::PlaceholderPublish { .. } => {
					execute_placeholder_publish_step(&state, &mut context, progress).await
				}
				CliStepDefinition::PublishPackages { .. } => {
					execute_publish_packages_step(&state, &mut context, progress).await
				}
				CliStepDefinition::PlanPublishRateLimits { .. } => {
					execute_plan_publish_rate_limits_step(&state, &mut context).await
				}
				CliStepDefinition::CommitRelease {
					no_verify,
					update_release_json,
					stage_all,
					commit_backend,
					hosted_auth,
					hosted_url,
					oidc_audience,
					..
				} => {
					Box::pin(execute_commit_release_step(
						&state,
						&mut context,
						&CommitReleaseStepDefaults {
							no_verify: *no_verify,
							update_release_json: *update_release_json,
							stage_all: *stage_all,
							commit_backend: *commit_backend,
							hosted_auth: *hosted_auth,
							hosted_url: hosted_url.as_deref(),
							oidc_audience: oidc_audience.as_deref(),
						},
					))
					.await
				}
				CliStepDefinition::OpenReleaseRequest {
					no_verify,
					stage_all,
					backend,
					hosted_auth,
					hosted_url,
					..
				} => {
					Box::pin(execute_open_release_request_step(
						&state,
						&mut context,
						*no_verify,
						*stage_all,
						*backend,
						*hosted_auth,
						hosted_url.as_deref(),
					))
					.await
				}
				CliStepDefinition::CommentReleasedIssues { .. } => {
					execute_comment_released_issues_step(&state, &mut context).await
				}
				CliStepDefinition::ReleaseRecord { .. } => {
					execute_release_record_step(&state, &context).await
				}
				CliStepDefinition::PublishReadiness { .. } => {
					execute_publish_readiness_step(&state, &context).await
				}
				CliStepDefinition::TagRelease { .. } => {
					execute_tag_release_step(&state, &context).await
				}
				CliStepDefinition::AffectedPackages { .. } => {
					execute_affected_packages_reporting_step(&state, &mut context, progress).await
				}
				CliStepDefinition::DiagnoseChangesets { .. } => {
					let requested = step_inputs.get("changeset").cloned().unwrap_or_default();
					let report = diagnose_changesets(root, &requested).await?;
					context.changeset_diagnostics = Some(report);

					Ok(None)
				}
				CliStepDefinition::RetargetRelease { .. } => {
					execute_retarget_release_step(
						&state,
						&mut context,
						progress,
						&mut step_phase_timings,
					)
					.await
				}
				CliStepDefinition::SyncRelease { .. } => {
					execute_sync_release_step(&state, &mut context).await
				}
				CliStepDefinition::OpenSyncRequest {
					no_verify,
					stage_all,
					backend,
					hosted_auth,
					hosted_url,
					..
				} => {
					Box::pin(execute_open_sync_request_step(
						&state,
						&mut context,
						*no_verify,
						*stage_all,
						*backend,
						*hosted_auth,
						hosted_url.as_deref(),
					))
					.await
				}
				CliStepDefinition::Command {
					command,
					dry_run_command,
					shell,
					id,
					variables,
					..
				} => {
					if command_step_blocked_by_cut(&loaded_cohorts, &context, &step_inputs)
						&& !step.always_run()
					{
						let reason = if context.cut_context.untagged_cut.is_some() {
							"a merged release cut is not tagged yet"
						} else {
							"sticky cut PR is already open"
						};
						context
							.command_logs
							.push(format!("skipped command `{command}`: {reason}"));
						Ok(None)
					} else {
						skipped_for_dry_run = run_cli_command_command(
							&mut context,
							step,
							step_index,
							progress,
							show_progress,
							CommandStepOptions {
								command,
								dry_run_command: dry_run_command.as_deref(),
								shell,
								step_id: id.as_deref(),
								variables: variables.as_ref(),
								step_inputs: &step_inputs,
							},
						)? == CommandStepOutcome::SkippedForDryRun;
						command_step_ran = true;

						Ok(None)
					}
				}
				_ => {
					Err(MonochangeError::Config(
						"unsupported CLI step definition".to_string(),
					))
				}
			}
		})
		.await;

		let step_result = match step_output {
			Ok(Some(rendered)) => {
				output = Some(rendered);

				Ok(())
			}
			Ok(None) => {
				if !command_step_ran {
					output = None;
				}

				Ok(())
			}
			Err(error) => Err(error),
		};

		if let Err(error) = step_result {
			let elapsed = step_started_at.elapsed();
			report_cli_step_failure(progress, show_progress, step_index, step, elapsed, &error);
			telemetry.capture_step(
				step_index,
				step,
				false,
				elapsed,
				TelemetryOutcome::Error,
				Some(&error),
			);
			command_error.get_or_insert(error);
			continue;
		}

		let elapsed = step_started_at.elapsed();

		if show_progress && skipped_for_dry_run {
			progress.step_skipped(
				step_index,
				step,
				None,
				Some("dry-run; the command was not run"),
			);
		} else if show_progress {
			progress.step_finished(step_index, step, elapsed, &step_phase_timings);
		}

		telemetry.capture_step(
			step_index,
			step,
			false,
			elapsed,
			TelemetryOutcome::Success,
			None,
		);
	}

	if let Some(error) = command_error {
		progress.command_failed(command_started_at.elapsed(), &error.render());
		telemetry.capture_command(TelemetryOutcome::Error, Some(&error));

		return Err(error);
	}

	let artifact_path = prepared_release_path.as_deref();
	let save_cohort = context
		.prepared_cohort
		.as_ref()
		.unwrap_or(&monochange_core::cohort::CohortSelector::Default);
	let skip_resave = context.all_cohort_plans.is_some()
		|| reused_prepared_release_path.as_deref()
			== Some(
				resolve_prepared_release_artifact_path_for_cohort(root, artifact_path, save_cohort)
					.as_path(),
			);
	let save_result = if skip_resave {
		Ok(())
	} else {
		save_prepared_release_artifact(
			root,
			configuration,
			&context,
			artifact_path,
			save_cohort,
			cli_command,
		)
		.await
	};
	let result =
		save_result.and_then(|()| resolve_command_output(cli_command, &context, dry_run, output));

	match &result {
		Ok(_) => {
			progress.command_finished(command_started_at.elapsed());
			telemetry.capture_command(TelemetryOutcome::Success, None);
		}
		Err(error) => {
			progress.command_failed(command_started_at.elapsed(), &error.render());
			telemetry.capture_command(TelemetryOutcome::Error, Some(error));
		}
	}

	result
}

/// Shared execution state for one step dispatched by
/// `execute_cli_command_with_options`.
struct StepExecutionState<'a> {
	root: &'a Path,
	configuration: &'a monochange_core::WorkspaceConfiguration,
	loaded_cohorts: &'a monochange_config::LoadedWorkspaceConfiguration,
	cli_command: &'a CliCommandDefinition,
	dry_run: bool,
	prepared_release_path: Option<&'a Path>,
	show_progress: bool,
	step_index: usize,
	step: &'a CliStepDefinition,
	step_inputs: &'a BTreeMap<String, Vec<String>>,
}

/// Field defaults for `CommitRelease` taken from the step definition before
/// step-input overrides are applied.
struct CommitReleaseStepDefaults<'a> {
	no_verify: bool,
	update_release_json: bool,
	stage_all: bool,
	commit_backend: ReleaseBackend,
	hosted_auth: monochange_core::HostedCommitAuth,
	hosted_url: Option<&'a str>,
	oidc_audience: Option<&'a str>,
}

fn execute_config_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
) -> MonochangeResult<Option<String>> {
	if matches!(state.cli_command.name.as_str(), "config" | "step config") {
		Ok(Some(render_config_step(
			state.root,
			state.configuration,
			context.output_format,
		)?))
	} else {
		Ok(None)
	}
}

fn execute_validate_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
	progress: &mut ProgressReporter,
) -> MonochangeResult<Option<String>> {
	let validation_started = Instant::now();
	progress.phase_started("Checking workspace configuration");
	let (warnings, validation_errors) =
		lint::collect_workspace_validation_issues(state.root, state.configuration);
	progress.phase_finished(
		"Checked workspace configuration",
		validation_started.elapsed(),
	);

	if !context.quiet {
		for warning in &warnings {
			progress.warning(warning);
		}
	}

	if !validation_errors.is_empty() {
		let mut message = String::from("workspace validation failed");

		for error in validation_errors {
			message.push('\n');
			message.push_str(&error);
		}

		return Err(MonochangeError::Config(message));
	}

	let mut text = TextReport::new(TextTheme::for_stdout());
	let details = if warnings.is_empty() {
		Vec::new()
	} else {
		vec![plural(warnings.len(), "warning", "warnings")]
	};

	text.summary(Outcome::Success, "Workspace validation passed", &details);

	Ok(Some(text.render()))
}

fn execute_discover_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
) -> MonochangeResult<Option<String>> {
	Ok(Some(render_discovery_report(
		&workspace_ops::discover_workspace_with_configuration(state.root, state.configuration)?,
		context.output_format,
	)?))
}

async fn execute_display_versions_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
	progress: &mut ProgressReporter,
	step_phase_timings: &mut Vec<StepPhaseTiming>,
) -> MonochangeResult<Option<String>> {
	// Reporting the planned versions is useful precisely when there is
	// nothing queued as well, so an empty changeset set renders "no
	// versions planned" instead of failing the step.
	let prepared_execution = match maybe_load_prepared_release_execution(
		state.root,
		state.configuration,
		state.prepared_release_path,
		true,
		false,
	)
	.await?
	{
		Some(loaded) => loaded.execution,
		None => {
			prepare_release_execution_with_configuration(
				state.root,
				state.configuration,
				true,
				false,
				true,
			)
			.await?
		}
	};

	for warning in &prepared_execution.warnings {
		progress.warning(warning);
	}

	if state.loaded_cohorts.has_cohorts() {
		progress.warning(
			"only the `default` cohort is shown; run `monochange preview --cohort all` for every cohort",
		);
	}

	step_phase_timings.clone_from(&prepared_execution.phase_timings);

	let rendered_output = render_display_versions_output(
		&prepared_execution.prepared_release,
		state.configuration,
		context.output_format,
	)?;

	Ok(Some(rendered_output))
}

fn resolve_step_cohort_raw<'a>(
	step_inputs: &'a BTreeMap<String, Vec<String>>,
	command_inputs: &'a BTreeMap<String, Vec<String>>,
) -> Option<&'a str> {
	step_inputs
		.get("cohort")
		.and_then(|values| values.first())
		.map(String::as_str)
		.filter(|value| !value.trim().is_empty())
		.or_else(|| {
			command_inputs
				.get("cohort")
				.and_then(|values| values.first())
				.map(String::as_str)
				.filter(|value| !value.trim().is_empty())
		})
}

fn resolve_boolean_step_input(
	step_inputs: &BTreeMap<String, Vec<String>>,
	command_inputs: &BTreeMap<String, Vec<String>>,
	name: &str,
) -> MonochangeResult<bool> {
	if let Some(value) = parse_boolean_step_input(step_inputs, name)? {
		return Ok(value);
	}

	Ok(parse_boolean_step_input(command_inputs, name)?.unwrap_or(false))
}

fn resolve_step_pull_request_number(
	step_inputs: &BTreeMap<String, Vec<String>>,
	command_inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<Option<u64>> {
	let Some(raw) = step_inputs
		.get("pull_request")
		.and_then(|values| values.first())
		.or_else(|| {
			command_inputs
				.get("pull_request")
				.and_then(|values| values.first())
		})
	else {
		return Ok(None);
	};

	let trimmed = raw.trim();
	let parsed = (!trimmed.is_empty() && trimmed.bytes().all(|byte| byte.is_ascii_digit()))
		.then(|| trimmed.parse::<u64>().ok())
		.flatten()
		.filter(|number| *number > 0);
	parsed.map(Some).ok_or_else(|| {
		MonochangeError::Config(format!(
			"`--pull-request` must be a positive integer greater than 0, got `{raw}`"
		))
	})
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NumberedCutResolutionMode {
	/// Producer step (`PrepareRelease`): always verifies the numbered PR against GitHub
	/// and resets any prior cut state for the resolved owner.
	Prepare,
	/// Consumer step (`CommitRelease`, `OpenReleaseRequest`): reuses verified
	/// numbered cut scope from `context.cut_context` when PR number matches,
	/// rechecks the owner's unique open PR live before non-dry-run writes, and
	/// fails closed on any target drift or mismatched owner.
	Consume,
}

fn validate_numbered_cut_owner(
	pr_number: u64,
	owner: &monochange_core::cohort::CohortSelector,
	explicit_cohort: Option<&monochange_core::cohort::CohortSelector>,
	prepared_cohort: Option<&monochange_core::cohort::CohortSelector>,
	candidates: &[(monochange_core::cohort::CohortSelector, SourceConfiguration)],
) -> MonochangeResult<SourceConfiguration> {
	if let Some(explicit) = explicit_cohort
		&& explicit != owner
	{
		return Err(MonochangeError::Config(format!(
			"pull request #{pr_number} belongs to release cohort `{owner}`, which contradicts `--cohort {explicit}`"
		)));
	}

	if let Some(prepared) = prepared_cohort
		&& prepared != owner
	{
		return Err(MonochangeError::Config(format!(
			"pull request #{pr_number} belongs to release cohort `{owner}`, which does not match prepared release cohort `{prepared}`"
		)));
	}

	let owner_source = candidates
		.iter()
		.find(|(selector, _)| selector == owner)
		.map(|(_, source)| source.clone())
		.ok_or_else(|| {
			MonochangeError::Diagnostic(format!(
				"pull request #{pr_number} belongs to release cohort `{owner}`, which is not configured in this workspace"
			))
		})?;
	if !owner_source.pull_requests.strategy.is_cut() {
		return Err(MonochangeError::Config(format!(
			"pull request #{pr_number} belongs to release cohort `{owner}`, which uses `strategy = \"rolling\"` instead of `strategy = \"cut\"`"
		)));
	}

	Ok(owner_source)
}

#[cfg(feature = "github")]
fn verified_target_from_active(
	active: &github_provider::ActiveCohortCutPullRequest,
) -> release_cut::VerifiedNumberedCutTarget {
	release_cut::VerifiedNumberedCutTarget {
		number: active.pull_request.number,
		head_branch: active.pull_request.head_branch.clone(),
		base_branch: active.pull_request.base_branch.clone(),
		head_sha: active.pull_request.head_sha.clone(),
		metadata: active.metadata.clone(),
	}
}

#[cfg(feature = "github")]
async fn verify_unique_active_numbered_cut(
	owner_source: &SourceConfiguration,
	owner: &monochange_core::cohort::CohortSelector,
	expected: &release_cut::VerifiedNumberedCutTarget,
	own_commit_sha: Option<&str>,
) -> MonochangeResult<github_provider::ActiveCohortCutPullRequest> {
	let pr_number = expected.number;
	let Some(active) =
		github_provider::find_active_cohort_cut_pull_request(owner_source, owner).await?
	else {
		return Err(MonochangeError::Diagnostic(format!(
			"pull request #{pr_number} is no longer listed as the active open release cut for cohort `{owner}`"
		)));
	};
	if active.pull_request.number != pr_number {
		return Err(MonochangeError::Diagnostic(format!(
			"active release cut lookup for cohort `{owner}` returned pull request #{} instead of requested pull request #{pr_number}",
			active.pull_request.number
		)));
	}
	let head_sha_matches = active.pull_request.head_sha == expected.head_sha
		|| own_commit_sha.is_some_and(|sha| active.pull_request.head_sha.as_deref() == Some(sha));
	if active.pull_request.head_branch != expected.head_branch
		|| active.pull_request.base_branch != expected.base_branch
		|| active.metadata != expected.metadata
		|| !head_sha_matches
	{
		return Err(MonochangeError::Diagnostic(format!(
			"pull request #{pr_number} changed while verifying the active release cut for cohort `{owner}`; retry the refresh"
		)));
	}
	Ok(active)
}

#[allow(clippy::too_many_lines)]
async fn resolve_numbered_cut_refresh(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	pr_number: u64,
	refresh: bool,
	banner_only: bool,
	mode: NumberedCutResolutionMode,
) -> MonochangeResult<(monochange_core::cohort::CohortSelector, SourceConfiguration)> {
	if banner_only {
		return Err(MonochangeError::Config(format!(
			"`--pull-request {pr_number}` cannot be combined with `--banner-only`"
		)));
	}

	if !refresh {
		return Err(MonochangeError::Config(format!(
			"`--pull-request {pr_number}` requires `--refresh`"
		)));
	}

	let raw_cohort = resolve_step_cohort_raw(state.step_inputs, &context.inputs);
	let explicit_cohort = match raw_cohort.map(str::trim).filter(|value| !value.is_empty()) {
		Some("all") => {
			return Err(MonochangeError::Config(format!(
				"`--pull-request {pr_number}` targets one frozen release cut and cannot be combined with `--cohort all`"
			)));
		}
		Some(other) => {
			match cohort::resolve_requested_cohort(
				state.loaded_cohorts,
				Some(other),
				state.dry_run,
				false,
			)? {
				cohort::RequestedCohort::Single(selector) => Some(selector),
				cohort::RequestedCohort::All => unreachable!("`all` rejected above"),
			}
		}
		None => None,
	};

	let Some(base_source) = state.configuration.source.as_ref() else {
		return Err(MonochangeError::Config(format!(
			"`--pull-request {pr_number}` requires a GitHub `[source]` configuration"
		)));
	};

	if !base_source.pull_requests.enabled {
		return Err(MonochangeError::Config(
			"release pull requests are disabled by `[source.pull_requests].enabled = false`"
				.to_string(),
		));
	}

	if !hosted_sources::supports_numbered_cut_refresh(base_source.provider) {
		return Err(MonochangeError::Config(format!(
			"`--pull-request {pr_number}` requires the GitHub provider, but `[source]` uses `{}`",
			base_source.provider
		)));
	}

	let candidates = cohort::effective_sources(state.loaded_cohorts);

	if let Some(explicit) = explicit_cohort.as_ref() {
		let _ = validate_numbered_cut_owner(pr_number, explicit, None, None, &candidates)?;
	}

	if !candidates
		.iter()
		.any(|(_, source)| source.pull_requests.strategy.is_cut())
	{
		let detail = if state.loaded_cohorts.has_cohorts() {
			"no configured release cohort uses frozen release cuts"
		} else {
			"`[source.pull_requests]` uses `strategy = \"rolling\"`"
		};
		return Err(MonochangeError::Config(format!(
			"`--pull-request {pr_number}` requires `strategy = \"cut\"`, but {detail}"
		)));
	}

	if mode == NumberedCutResolutionMode::Consume
		&& let Some(cached_target) = context
			.cut_context
			.numbered_refresh_target
			.as_ref()
			.filter(|target| target.number == pr_number)
			.cloned()
	{
		let Some(cached_owner) = context.cut_context.cohort.clone() else {
			return Err(MonochangeError::Diagnostic(format!(
				"cached numbered release cut state for pull request #{pr_number} is missing its owner cohort; re-run the workflow cleanly"
			)));
		};
		let Some(cached_pr) = context.cut_context.active_cut_pr.as_ref() else {
			return Err(MonochangeError::Diagnostic(format!(
				"cached numbered release cut state for pull request #{pr_number} is missing the active pull request; re-run the workflow cleanly"
			)));
		};
		if cached_pr.number != pr_number || context.cut_context.sticky_banner_body.is_some() {
			return Err(MonochangeError::Diagnostic(format!(
				"cached numbered release cut state for pull request #{pr_number} is stale or inconsistent; re-run the workflow cleanly"
			)));
		}

		let owner_source = validate_numbered_cut_owner(
			pr_number,
			&cached_owner,
			explicit_cohort.as_ref(),
			context.prepared_cohort.as_ref(),
			&candidates,
		)?;

		if state.dry_run || context.dry_run {
			return Ok((cached_owner, owner_source));
		}

		#[cfg(not(feature = "github"))]
		{
			let _ = cached_target;
			return Err(MonochangeError::Config(format!(
				"`--pull-request {pr_number}` requires GitHub provider support, which is not enabled in this build"
			)));
		}

		#[cfg(feature = "github")]
		{
			let own_commit_sha = context
				.release_commit_report
				.as_ref()
				.filter(|report| !report.dry_run)
				.and_then(|report| report.commit.as_deref());
			let active = verify_unique_active_numbered_cut(
				&owner_source,
				&cached_owner,
				&cached_target,
				own_commit_sha,
			)
			.await?;
			context.cut_context.numbered_refresh_target =
				Some(verified_target_from_active(&active));
			context.cut_context.active_cut_pr = Some(active.pull_request);
			return Ok((cached_owner, owner_source));
		}
	}

	#[cfg(not(feature = "github"))]
	{
		let _ = (context, explicit_cohort, mode, candidates);
		Err(MonochangeError::Config(format!(
			"`--pull-request {pr_number}` requires GitHub provider support, which is not enabled in this build"
		)))
	}

	#[cfg(feature = "github")]
	{
		let numbered = github_provider::find_active_cohort_cut_pull_request_by_number(
			base_source,
			pr_number,
			&candidates,
		)
		.await?;
		let owner = match numbered.metadata.cohort.clone() {
			Some(id) => monochange_core::cohort::CohortSelector::Named(id),
			None => monochange_core::cohort::CohortSelector::Default,
		};
		let prepared_cohort = (mode == NumberedCutResolutionMode::Consume)
			.then_some(context.prepared_cohort.as_ref())
			.flatten();
		let owner_source = validate_numbered_cut_owner(
			pr_number,
			&owner,
			explicit_cohort.as_ref(),
			prepared_cohort,
			&candidates,
		)?;

		if mode == NumberedCutResolutionMode::Consume {
			if let Some(cached_owner) = context.cut_context.cohort.as_ref()
				&& cached_owner != &owner
			{
				return Err(MonochangeError::Config(format!(
					"pull request #{pr_number} belongs to release cohort `{owner}`, which does not match cached release cut cohort `{cached_owner}`"
				)));
			}
			if let Some(cached_pr) = context.cut_context.active_cut_pr.as_ref()
				&& cached_pr.number != pr_number
			{
				return Err(MonochangeError::Diagnostic(format!(
					"cached active release cut state targets pull request #{}, which does not match requested pull request #{pr_number}",
					cached_pr.number
				)));
			}
		}

		let expected = verified_target_from_active(&numbered);
		let active =
			verify_unique_active_numbered_cut(&owner_source, &owner, &expected, None).await?;
		let preserved_cut_base = (mode == NumberedCutResolutionMode::Consume)
			.then(|| {
				context
					.cut_context
					.cohort
					.as_ref()
					.filter(|cached| *cached == &owner)
					.and_then(|_| context.cut_context.cut_base_commit.clone())
			})
			.flatten();
		context.cut_context.reset_for_cohort(&owner);
		context.cut_context.cut_base_commit = preserved_cut_base;
		context.cut_context.active_cut_pr_checked = true;
		context.cut_context.numbered_refresh_target = Some(verified_target_from_active(&active));
		context.cut_context.active_cut_pr = Some(active.pull_request);

		Ok((owner, owner_source))
	}
}

fn command_step_blocked_by_cut(
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	context: &CliContext,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> bool {
	if !context.cut_context.skips_release() {
		return false;
	}

	let Some(sticky_cohort) = context.cut_context.cohort.as_ref() else {
		return true;
	};

	if let Some(raw) = resolve_step_cohort_raw(step_inputs, &context.inputs)
		&& let Ok(cohort::RequestedCohort::Single(requested)) =
			cohort::resolve_requested_cohort(loaded_cohorts, Some(raw), context.dry_run, false)
	{
		return &requested == sticky_cohort;
	}

	context
		.active_cohort
		.as_ref()
		.is_none_or(|active| active == sticky_cohort)
}

fn resolve_consumer_step_cohort(
	state: &StepExecutionState<'_>,
	context: &CliContext,
) -> MonochangeResult<monochange_core::cohort::CohortSelector> {
	let raw = resolve_step_cohort_raw(state.step_inputs, &context.inputs);

	if raw.is_none() {
		let sticky_cohort = context
			.cut_context
			.cohort
			.as_ref()
			.filter(|_| context.cut_context.skips_release());

		match (context.prepared_cohort.as_ref(), sticky_cohort) {
			(Some(prepared), Some(sticky)) if prepared != sticky => {
				return Err(MonochangeError::Config(format!(
					"ambiguous implicit cohort selection: prepared release belongs to cohort `{prepared}`, while sticky cut state belongs to cohort `{sticky}`; pass an explicit `cohort` input"
				)));
			}
			(Some(prepared), _) => return Ok(prepared.clone()),
			(None, Some(sticky)) => return Ok(sticky.clone()),
			(None, None) => {}
		}
	}

	match cohort::resolve_requested_cohort(state.loaded_cohorts, raw, state.dry_run, false)? {
		cohort::RequestedCohort::Single(selector) => Ok(selector),
		cohort::RequestedCohort::All => {
			unreachable!("allow_all = false rejects `--cohort all`")
		}
	}
}
async fn execute_prepare_release_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	progress: &mut ProgressReporter,
	step_phase_timings: &mut Vec<StepPhaseTiming>,
	reused_prepared_release_path: &mut Option<PathBuf>,
	allow_empty_changesets: bool,
) -> MonochangeResult<Option<String>> {
	let write_empty_release_record =
		parse_boolean_step_input(state.step_inputs, "write_empty_release_record")?.unwrap_or(false);
	let write_release_json =
		parse_boolean_step_input(state.step_inputs, "release_json")?.unwrap_or(false);
	let refresh = resolve_boolean_step_input(state.step_inputs, &context.inputs, "refresh")?;
	let pull_request = resolve_step_pull_request_number(state.step_inputs, &context.inputs)?;
	let explicit_from =
		string_step_input(state.step_inputs, "from").filter(|value| !value.trim().is_empty());

	let requested_cohort = if let Some(pr_number) = pull_request {
		let (cohort, _) = Box::pin(resolve_numbered_cut_refresh(
			state,
			context,
			pr_number,
			refresh,
			false,
			NumberedCutResolutionMode::Prepare,
		))
		.await?;
		cohort::RequestedCohort::Single(cohort)
	} else {
		let raw_cohort = resolve_step_cohort_raw(state.step_inputs, &context.inputs);
		cohort::resolve_requested_cohort(state.loaded_cohorts, raw_cohort, state.dry_run, true)?
	};

	let build_file_diffs = context.show_diff
		|| state
			.cli_command
			.steps
			.get(state.step_index + 1..)
			.is_some_and(steps_reference_release_file_diffs);

	let selected_cohort = match requested_cohort {
		cohort::RequestedCohort::All => {
			if write_release_json {
				return Err(MonochangeError::Config(
					"`--cohort all` is read-only and cannot be combined with `--release-json`"
						.to_string(),
				));
			}

			let mut plans = Vec::with_capacity(state.loaded_cohorts.resolved_cohorts.len());
			for resolved in &state.loaded_cohorts.resolved_cohorts {
				let selector = monochange_core::cohort::CohortSelector::parse(&resolved.id)
					.map_err(|error| MonochangeError::Config(error.to_string()))?;
				let execution = Box::pin(prepare_release_execution_with_loaded_for_cohort(
					state.root,
					state.loaded_cohorts,
					&selector,
					true,
					build_file_diffs,
					true,
				))
				.await?;

				for warning in &execution.warnings {
					progress.warning(warning);
				}

				step_phase_timings.extend(execution.phase_timings);
				plans.push(cohort::CohortDryRunPlan {
					cohort: selector,
					prepared_release: execution.prepared_release,
					handoff_changesets: execution.handoff_changesets,
					file_diffs: execution.file_diffs,
				});
			}

			context.all_cohort_plans = Some(plans);
			context.prepared_release = None;
			context.prepared_cohort = None;
			context.release_manifest_path = None;
			context.cut_context = release_cut::CutExecutionContext::default();
			*reused_prepared_release_path = None;

			return Ok(None);
		}
		cohort::RequestedCohort::Single(selector) => selector,
	};

	context.active_cohort = Some(selected_cohort.clone());
	let has_open_release_request_step = state
		.cli_command
		.steps
		.iter()
		.any(|step| matches!(step, CliStepDefinition::OpenReleaseRequest { .. }));
	// `OpenReleaseRequest` closes the pull request of a cohort with nothing to
	// release, so preparing that cohort must not fail first.
	let allow_empty_changesets = allow_empty_changesets
		|| (state.loaded_cohorts.has_cohorts() && has_open_release_request_step);

	if prepare_release_cut_preflight(
		state,
		context,
		&selected_cohort,
		has_open_release_request_step,
		refresh,
		explicit_from.as_deref(),
		pull_request,
	)
	.await?
	{
		return Ok(None);
	}
	let mut can_skip_resave = false;
	let cut_base_differs_from_head =
		if let Some(cut_sha) = context.cut_context.cut_base_commit.as_deref() {
			let current_head = git_head_commit(state.root).await.ok();
			current_head.as_deref() != Some(cut_sha)
		} else {
			false
		};
	let (prepared_execution, originating_command) = if cut_base_differs_from_head {
		let cut_sha = context
			.cut_context
			.cut_base_commit
			.as_deref()
			.expect("cut_base_commit is Some when cut_base_differs_from_head is true");
		(
			Box::pin(prepare_release_from_cut_base_commit(
				state.root,
				state.loaded_cohorts,
				&selected_cohort,
				cut_sha,
				state.dry_run,
				build_file_diffs,
				allow_empty_changesets,
			))
			.await?,
			state.cli_command.name.clone(),
		)
	} else if let Some(loaded) = maybe_load_prepared_release_execution_for_cohort(
		state.root,
		state.configuration,
		state.prepared_release_path,
		&selected_cohort,
		state.dry_run,
		build_file_diffs,
	)
	.await?
	.filter(|loaded| loaded.cut_base_commit == context.cut_context.cut_base_commit)
	{
		can_skip_resave = loaded.originating_command.is_some();
		context.command_logs.push(loaded.message);
		(
			loaded.execution,
			loaded
				.originating_command
				.unwrap_or_else(|| state.cli_command.name.clone()),
		)
	} else {
		if !state.dry_run
			&& state.loaded_cohorts.has_cohorts()
			&& state.configuration.source.is_some()
		{
			cohort_affected::ensure_committed_changesets_exist(
				state.root,
				state.loaded_cohorts,
				&selected_cohort,
			)
			.await?;
		}

		(
			Box::pin(prepare_release_execution_with_loaded_for_cohort(
				state.root,
				state.loaded_cohorts,
				&selected_cohort,
				state.dry_run,
				build_file_diffs,
				allow_empty_changesets,
			))
			.await?,
			state.cli_command.name.clone(),
		)
	};

	for warning in &prepared_execution.warnings {
		progress.warning(warning);
	}

	step_phase_timings.clone_from(&prepared_execution.phase_timings);
	context.prepared_file_diffs = prepared_execution.file_diffs;
	context.handoff_changesets = prepared_execution.handoff_changesets;
	context.cohort_fingerprint = prepared_execution.cohort_fingerprint;
	context.prepared_release = Some(prepared_execution.prepared_release);
	context.prepared_cohort = Some(selected_cohort.clone());
	context.originating_command = Some(originating_command);
	let prepared_release = context
		.prepared_release
		.as_ref()
		.expect("prepared release must be available after prepare step");
	let manifest = build_release_manifest(
		state.cli_command,
		prepared_release,
		context.originating_command.as_deref(),
	);

	if should_write_release_record_for_prepared_release(
		prepared_release,
		write_empty_release_record,
	) {
		if state.dry_run && !write_release_json {
			context.command_logs.push(
				"skipped release record: dry-run preview (pass `--release-json` to write release.json)"
					.to_string(),
			);
		} else {
			can_skip_resave = false;
			let _record_path = write_release_record_file_for_cohort(
				state.root,
				state.configuration.source.as_ref(),
				&manifest,
				&selected_cohort,
				&context.handoff_changesets,
				context.cut_context.cut_base_commit.as_deref(),
			)?;
		}
		context.release_manifest_path = Some(
			write_default_release_manifest_file_for_cohort(state.root, &manifest, &selected_cohort)
				.await?,
		);
	} else {
		context
			.command_logs
			.push("skipped release record: no packages were released".to_string());
		context.release_manifest_path = None;
	}

	*reused_prepared_release_path = can_skip_resave.then(|| {
		resolve_prepared_release_artifact_path_for_cohort(
			state.root,
			state.prepared_release_path,
			&selected_cohort,
		)
	});

	let updated_prepared_release = context.prepared_release.take().unwrap();
	context.prepared_release = Some(updated_prepared_release);

	Ok(None)
}

/// Resolve cut lookup, sticky skip state, and cut base commit for one
/// `PrepareRelease` cohort selection. Returns `true` when an open sticky cut PR
/// short-circuits preparation into a status-banner-only update.
async fn prepare_release_cut_preflight(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	selected_cohort: &monochange_core::cohort::CohortSelector,
	has_open_release_request_step: bool,
	refresh: bool,
	explicit_from: Option<&str>,
	numbered_refresh_pr: Option<u64>,
) -> MonochangeResult<bool> {
	if let Some(pr_number) = numbered_refresh_pr {
		if context.cut_context.cohort.as_ref() != Some(selected_cohort)
			|| context
				.cut_context
				.numbered_refresh_target
				.as_ref()
				.is_none_or(|target| target.number != pr_number)
			|| context
				.cut_context
				.active_cut_pr
				.as_ref()
				.is_none_or(|pr| pr.number != pr_number)
		{
			return Err(MonochangeError::Diagnostic(format!(
				"numbered release cut preflight state for pull request #{pr_number} and cohort `{selected_cohort}` is missing or mismatched"
			)));
		}

		let Some(source) = cohort::effective_source(state.loaded_cohorts, selected_cohort) else {
			return Ok(false);
		};

		if stop_for_untagged_cut(state, context, selected_cohort, &source, true).await? {
			return Ok(true);
		}

		context.cut_context.cut_base_commit =
			resolve_cut_base_commit(state.root, &source, explicit_from, state.dry_run).await?;
		return Ok(false);
	}

	context.cut_context.reset_for_cohort(selected_cohort);

	let Some(source) = cohort::effective_source(state.loaded_cohorts, selected_cohort) else {
		return Ok(false);
	};

	if !source.pull_requests.strategy.is_cut() {
		return Ok(false);
	}

	let should_check_active_cut_pr = has_open_release_request_step
		|| (source.pull_requests.cut.trigger == monochange_core::CutTrigger::Sticky
			&& !refresh
			&& source.pull_requests.cut.source_commit
				== monochange_core::CutSourceCommit::LatestGreen);

	if should_check_active_cut_pr {
		let active_cut_pr = lookup_active_cut_pull_request(
			state.loaded_cohorts,
			selected_cohort,
			&source,
			state.dry_run,
		)
		.await?;
		context.cut_context.active_cut_pr_checked = true;

		if source.pull_requests.cut.trigger == monochange_core::CutTrigger::Sticky
			&& !refresh
			&& let Some(active_pr) = active_cut_pr
		{
			let updated_body = build_sticky_banner_body(
				state.root,
				state.loaded_cohorts,
				selected_cohort,
				&source,
				&active_pr,
			)
			.await?;
			context.prepared_release = None;
			context.prepared_cohort = None;
			context.cut_context.active_cut_pr = Some(active_pr.clone());
			context.cut_context.sticky_banner_body = Some(updated_body);
			context.command_logs.push(format!(
				"sticky cut PR #{} (`{}` -> `{}`) is already open; skipping re-cut and updating status banner only",
				active_pr.number, active_pr.head_branch, active_pr.base_branch
			));
			return Ok(true);
		}

		context.cut_context.active_cut_pr = active_cut_pr;
	}

	let is_explicit = refresh || explicit_from.is_some();

	if stop_for_untagged_cut(state, context, selected_cohort, &source, is_explicit).await? {
		return Ok(true);
	}

	context.cut_context.cut_base_commit =
		resolve_cut_base_commit(state.root, &source, explicit_from, state.dry_run).await?;
	Ok(false)
}

/// Check for a merged, untagged cut before the release is prepared.
///
/// A checkout without `origin` has nowhere to push to and is not checked here.
/// Every step that writes to the remote checks again.
async fn stop_for_untagged_cut(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	cohort: &monochange_core::cohort::CohortSelector,
	source: &SourceConfiguration,
	is_explicit: bool,
) -> MonochangeResult<bool> {
	if !git_support::git_has_origin(state.root).await? {
		return Ok(false);
	}

	match read_untagged_cut(state, cohort, source).await {
		Ok((_, None)) => Ok(false),
		Ok((_, Some(cut))) => {
			// Later processes would release what was prepared before the merge.
			if !state.dry_run && state.prepared_release_path.is_none() {
				discard_prepared_release_cache(state.root, cohort)?;
			}

			skip_for_untagged_cut(context, cut, is_explicit)?;
			Ok(true)
		}
		Err(error) if state.dry_run => {
			tracing::debug!(%error, "ignoring untagged cut lookup error during dry-run");
			Ok(false)
		}
		Err(error) => Err(error),
	}
}

async fn read_untagged_cut(
	state: &StepExecutionState<'_>,
	cohort: &monochange_core::cohort::CohortSelector,
	source: &SourceConfiguration,
) -> MonochangeResult<(untagged_cut::RemoteRefs, Option<untagged_cut::UntaggedCut>)> {
	let refs = untagged_cut::read_remote_refs(state.root, source).await?;
	let cut =
		untagged_cut::find_untagged_cut(state.root, state.loaded_cohorts, cohort, source, &refs)
			.await?;

	Ok((refs, cut))
}

/// Check the branches of `origin` right before a cut of `manifest` is written.
///
/// Returns the branches that were checked, or `None` when this run must skip the
/// release.
async fn check_cut_before_write(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	cohort: &monochange_core::cohort::CohortSelector,
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
	is_explicit: bool,
) -> MonochangeResult<Option<untagged_cut::RemoteRefs>> {
	let (refs, cut) = read_untagged_cut(state, cohort, source).await?;

	if let Some(cut) = cut {
		skip_for_untagged_cut(context, cut, is_explicit)?;
		return Ok(None);
	}

	untagged_cut::ensure_release_is_unpublished(state.root, &refs, manifest).await?;
	Ok(Some(refs))
}

/// Skip the release because `cut` still needs its tag.
///
/// This is normal while the tag job of a merged cut runs, so a scheduled or
/// push-triggered run succeeds with a warning. A failed run would also turn the
/// commit red, and `latest_green` would never cut from it. A run that asks for a
/// new cut with `--refresh` or `--from` fails instead.
fn skip_for_untagged_cut(
	context: &mut CliContext,
	cut: untagged_cut::UntaggedCut,
	is_explicit: bool,
) -> MonochangeResult<()> {
	let message = cut.message();

	if is_explicit {
		return Err(MonochangeError::Config(message));
	}

	tracing::warn!("skipped the release: {message}");
	context
		.command_logs
		.push(format!("skipped the release: {message}"));
	context.prepared_release = None;
	context.prepared_cohort = None;
	context.cut_context.untagged_cut = Some(cut);

	Ok(())
}

async fn lookup_active_cut_pull_request(
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	source: &SourceConfiguration,
	dry_run: bool,
) -> MonochangeResult<Option<monochange_core::ActiveCutPullRequest>> {
	let result = if loaded_cohorts.has_cohorts() {
		find_active_cohort_cut_pull_request_for_source(source, cohort).await
	} else {
		find_active_cut_pull_request_for_source(source).await
	};

	match result {
		Ok(active_pr) => Ok(active_pr),
		Err(error @ MonochangeError::Diagnostic(_)) if loaded_cohorts.has_cohorts() => Err(error),
		Err(error) if dry_run => {
			tracing::debug!(%error, "ignoring active cut PR lookup error during dry-run");
			Ok(None)
		}
		Err(error) => Err(error),
	}
}

async fn resolve_cut_base_commit(
	root: &Path,
	source: &SourceConfiguration,
	explicit_from: Option<&str>,
	dry_run: bool,
) -> MonochangeResult<Option<String>> {
	if let Some(from_ref) = explicit_from {
		return Ok(Some(
			git_support::git_rev_parse_commit(root, from_ref).await?,
		));
	}

	if source.pull_requests.cut.source_commit == monochange_core::CutSourceCommit::LatestGreen {
		match lookup_latest_green_commit_for_source(source, &source.pull_requests.base).await {
			Ok(Some(sha)) => return Ok(Some(sha)),
			Ok(None) => {}
			Err(error) if dry_run => {
				tracing::debug!(%error, "ignoring latest_green lookup error during dry-run");
			}
			Err(error) => return Err(error),
		}
	}

	Ok(Some(git_head_commit(root).await?))
}

struct TempCutWorktreeGuard {
	repo_root: PathBuf,
	worktree_path: PathBuf,
	_tempdir: tempfile::TempDir,
}

impl Drop for TempCutWorktreeGuard {
	fn drop(&mut self) {
		git_support::git_worktree_remove_force_sync(&self.repo_root, &self.worktree_path);
	}
}

fn load_cut_workspace_configuration(
	snapshot_root: &Path,
	fallback: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	cut_base_commit: &str,
) -> MonochangeResult<monochange_config::LoadedWorkspaceConfiguration> {
	let mut loaded = if monochange_config::config_path(snapshot_root).is_file() {
		monochange_config::load_workspace_configuration_with_cohorts(snapshot_root)?
	} else if cohort.as_named().is_some() || fallback.has_cohorts() {
		return Err(MonochangeError::Config(format!(
			"cannot prepare release for cohort `{cohort}` from commit {}: snapshot has no `monochange.toml` configuration",
			short_commit_sha(cut_base_commit)
		)));
	} else {
		let mut configuration = fallback.configuration.clone();
		configuration.root_path = snapshot_root.to_path_buf();
		monochange_config::LoadedWorkspaceConfiguration {
			configuration,
			cohorts: Vec::new(),
			resolved_cohorts: Vec::new(),
		}
	};

	if let Some(name) = cohort.as_named()
		&& !loaded
			.cohorts
			.iter()
			.any(|definition| definition.id == name)
	{
		if !loaded.has_cohorts() {
			return Err(MonochangeError::Config(format!(
				"cannot prepare release for cohort `{name}` from commit {}: snapshot `monochange.toml` does not declare any release cohorts",
				short_commit_sha(cut_base_commit)
			)));
		}

		let valid_list = loaded.valid_concrete_cohort_ids().join(", ");
		return Err(MonochangeError::Config(format!(
			"cannot prepare release for cohort `{name}` from commit {}: cohort `{name}` is not declared at that commit (available cohorts: {valid_list})",
			short_commit_sha(cut_base_commit)
		)));
	}

	if let Some(fallback_api_url) = fallback
		.configuration
		.source
		.as_ref()
		.and_then(|source| source.api_url.as_ref())
		&& let Some(source) = loaded.configuration.source.as_mut()
		&& source.api_url.is_none()
	{
		source.api_url = Some(fallback_api_url.clone());
	}

	Ok(loaded)
}

fn rebase_cut_path(
	path: &mut PathBuf,
	from_root: &Path,
	normalized_from_root: &Path,
	to_root: &Path,
) {
	if let Ok(relative) = path
		.strip_prefix(from_root)
		.or_else(|_| path.strip_prefix(normalized_from_root))
	{
		*path = to_root.join(relative);
	}
}

fn normalize_cut_prepared_execution_paths(
	execution: &mut PreparedReleaseExecution,
	from_root: &Path,
	to_root: &Path,
) {
	let normalized_from_root = monochange_core::normalize_path(from_root);
	execution.prepared_release.plan.workspace_root = to_root.to_path_buf();
	for path in &mut execution.prepared_release.changeset_paths {
		rebase_cut_path(path, from_root, &normalized_from_root, to_root);
	}
	for changeset in &mut execution.prepared_release.changesets {
		rebase_cut_path(
			&mut changeset.path,
			from_root,
			&normalized_from_root,
			to_root,
		);
	}
	for path in &mut execution.prepared_release.changed_files {
		rebase_cut_path(path, from_root, &normalized_from_root, to_root);
	}
	for changelog in &mut execution.prepared_release.changelogs {
		rebase_cut_path(
			&mut changelog.path,
			from_root,
			&normalized_from_root,
			to_root,
		);
	}
	for path in &mut execution.prepared_release.updated_changelogs {
		rebase_cut_path(path, from_root, &normalized_from_root, to_root);
	}
	for path in &mut execution.prepared_release.deleted_changesets {
		rebase_cut_path(path, from_root, &normalized_from_root, to_root);
	}
	for path in &mut execution.handoff_changesets {
		rebase_cut_path(path, from_root, &normalized_from_root, to_root);
	}
	for diff in &mut execution.file_diffs {
		rebase_cut_path(&mut diff.path, from_root, &normalized_from_root, to_root);
	}
}

async fn prepare_release_from_cut_base_commit(
	root: &Path,
	fallback_loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	cut_base_commit: &str,
	dry_run: bool,
	build_file_diffs: bool,
	allow_empty_changesets: bool,
) -> MonochangeResult<PreparedReleaseExecution> {
	if dry_run {
		let tempdir = tempfile::TempDir::new().map_err(|error| {
			MonochangeError::Io(format!(
				"failed to create temporary directory for cut dry-run: {error}"
			))
		})?;
		let worktree_path = tempdir.path().join("cut-snapshot");
		git_support::git_worktree_add_detached(root, &worktree_path, cut_base_commit).await?;
		let _guard = TempCutWorktreeGuard {
			repo_root: root.to_path_buf(),
			worktree_path: worktree_path.clone(),
			_tempdir: tempdir,
		};
		let cut_loaded = load_cut_workspace_configuration(
			&worktree_path,
			fallback_loaded,
			cohort,
			cut_base_commit,
		)?;
		let mut execution = Box::pin(prepare_release_execution_with_loaded_for_cohort(
			&worktree_path,
			&cut_loaded,
			cohort,
			true,
			build_file_diffs,
			allow_empty_changesets,
		))
		.await?;
		normalize_cut_prepared_execution_paths(&mut execution, &worktree_path, root);
		return Ok(execution);
	}

	if git_support::git_has_uncommitted_changes(root).await? {
		return Err(MonochangeError::Config(format!(
			"cannot cut release from commit {} while the working tree has uncommitted changes; commit or stash local changes first",
			short_commit_sha(cut_base_commit)
		)));
	}

	git_support::git_checkout_detached(root, cut_base_commit).await?;
	let cut_loaded =
		load_cut_workspace_configuration(root, fallback_loaded, cohort, cut_base_commit)?;
	Box::pin(prepare_release_execution_with_loaded_for_cohort(
		root,
		&cut_loaded,
		cohort,
		false,
		build_file_diffs,
		allow_empty_changesets,
	))
	.await
}

async fn resolve_cut_banner_base_ref(root: &Path, base_branch: &str) -> String {
	for candidate in [
		format!("refs/heads/{base_branch}"),
		format!("refs/remotes/origin/{base_branch}"),
	] {
		if git_support::git_rev_parse_commit(root, &candidate)
			.await
			.is_ok()
		{
			return candidate;
		}
	}

	"HEAD".to_string()
}

pub(crate) async fn verify_cut_workspace_alignment(
	root: &Path,
	cut_base_commit: &str,
) -> MonochangeResult<()> {
	let head = git_head_commit(root).await?;
	if head == cut_base_commit {
		return Ok(());
	}

	let dirty = git_support::git_has_uncommitted_changes(root).await?;
	let first_parent = git_support::git_first_parent_commit(root, "HEAD").await?;
	if !dirty && first_parent.as_deref() == Some(cut_base_commit) {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"cannot open cut release request from base commit {} while workspace HEAD is {}; prepare the release from `{}` so newer commits cannot enter this cut",
		short_commit_sha(cut_base_commit),
		short_commit_sha(&head),
		short_commit_sha(cut_base_commit),
	)))
}

async fn build_sticky_banner_body(
	root: &Path,
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	source: &SourceConfiguration,
	active_pr: &monochange_core::ActiveCutPullRequest,
) -> MonochangeResult<String> {
	if !source.pull_requests.cut.status_banner {
		return Ok(active_pr.body.clone());
	}

	let Some(metadata) = monochange_hosting::cut::parse_cut_metadata_comment(&active_pr.body)
	else {
		return Ok(active_pr.body.clone());
	};
	let base_ref = resolve_cut_banner_base_ref(root, &source.pull_requests.base).await;
	let banner = release_cut::compute_cohort_cut_status_banner(
		root,
		loaded_cohorts,
		cohort,
		&metadata,
		&base_ref,
		&source.pull_requests.cut.refresh_command,
	)
	.await?;
	Ok(monochange_hosting::cut::upsert_cut_status_banner(
		&active_pr.body,
		&banner,
	))
}

async fn execute_verify_release_branch_step(
	state: &StepExecutionState<'_>,
) -> MonochangeResult<Option<String>> {
	let from_ref = state
		.step_inputs
		.get("from")
		.and_then(|v| v.first().cloned())
		.unwrap_or_else(|| "HEAD".to_string());
	let source = state.configuration.source.as_ref().ok_or_else(|| {
		MonochangeError::Config(
			"`VerifyReleaseBranch` requires `[source]` configuration".to_string(),
		)
	})?;
	let report =
		release_branch_policy::verify_release_ref(state.root, &source.releases, &from_ref).await?;

	Ok(Some(format!(
		"release branch verified: `{}` is reachable from `{}`",
		from_ref, report.matched_branch
	)))
}

/// Named cohort of the release prepared earlier in this workflow.
fn prepared_cohort_name(context: &CliContext) -> Option<String> {
	context
		.prepared_cohort
		.as_ref()
		.and_then(monochange_core::cohort::CohortSelector::as_named)
		.map(ToString::to_string)
}

/// Named cohort whose packages a publish step considers.
///
/// Returns `None` for every configured package, which spans cohorts, and when
/// no release record exists, which the publish step reports itself.
async fn publication_cohort(
	state: &StepExecutionState<'_>,
	context: &CliContext,
	from: &str,
	publish_all: bool,
) -> Option<String> {
	if publish_all {
		return None;
	}

	if context.prepared_release.is_some() {
		return prepared_cohort_name(context);
	}

	discover_newest_release_record(state.root, from)
		.await
		.ok()?
		.record
		.cohort
}

fn prepared_release_cohort(
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	context: &CliContext,
) -> MonochangeResult<monochange_core::cohort::CohortSelector> {
	let cohort = match context.prepared_cohort.as_ref() {
		Some(cohort) => cohort.clone(),
		None if loaded_cohorts.has_cohorts() => {
			return Err(MonochangeError::Config(
				"prepared release is missing cohort identity for this cohort-configured workspace"
					.to_string(),
			));
		}
		None => monochange_core::cohort::CohortSelector::Default,
	};
	release_branch_policy::validate_configured_cohort(loaded_cohorts, &cohort)?;
	Ok(cohort)
}

fn preflight_publish_cut_branch_to_delete(
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
	cohort: &monochange_core::cohort::CohortSelector,
	dry_run: bool,
) -> MonochangeResult<Option<String>> {
	if !source.pull_requests.strategy.is_cut() {
		return Ok(None);
	}

	let should_delete = !dry_run
		&& source.pull_requests.cut.retention == monochange_core::CutBranchRetention::Delete;

	if loaded_cohorts.has_cohorts() {
		let cut = monochange_hosting::cut::resolve_cohort_cut_branches(source, manifest, cohort)?;
		return Ok(should_delete.then_some(cut.cut_base_branch));
	}

	Ok(should_delete
		.then(|| monochange_hosting::cut::resolve_cut_branches(source, manifest).cut_base_branch))
}

async fn verify_explicit_publish_release_from_ref(
	root: &Path,
	loaded_cohorts: &monochange_config::LoadedWorkspaceConfiguration,
	from_ref: &str,
	expected_cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<()> {
	let commit = git_support::resolve_git_commit_ref(root, from_ref).await?;
	if let Some(discovery) =
		release_record::discover_release_record_at_commit_any_cohort(root, from_ref, &commit)
			.await?
	{
		let record_cohort = release_branch_policy::parse_configured_record_cohort(
			loaded_cohorts,
			discovery.record.cohort.as_deref(),
		)?;
		if &record_cohort != expected_cohort {
			return Err(MonochangeError::Config(format!(
				"`PublishRelease` ref `{from_ref}` belongs to cohort `{record_cohort}`, which does not match prepared cohort `{expected_cohort}`"
			)));
		}
	}

	Ok(())
}

async fn execute_publish_release_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
) -> MonochangeResult<Option<String>> {
	let explicit_from_ref =
		string_step_input(state.step_inputs, "from-ref").filter(|value| !value.trim().is_empty());
	let verify_ref = explicit_from_ref
		.clone()
		.unwrap_or_else(|| "HEAD".to_string());
	let (manifest, released_cohort) =
		if let Some(prepared_release) = context.prepared_release.as_ref() {
			let cohort = prepared_release_cohort(state.loaded_cohorts, context)?;
			(
				build_release_manifest(state.cli_command, prepared_release, None),
				cohort,
			)
		} else {
			let discovery = discover_newest_release_record(state.root, &verify_ref).await?;
			let cohort = release_branch_policy::parse_configured_record_cohort(
				state.loaded_cohorts,
				discovery.record.cohort.as_deref(),
			)?;
			(
				build_release_manifest_from_record(&discovery.record.record),
				cohort,
			)
		};

	let source = publish_release_source_configuration(
		state.loaded_cohorts,
		&released_cohort,
		state.step_inputs,
	)?;

	if !context.dry_run
		&& state.loaded_cohorts.has_cohorts()
		&& context.prepared_release.is_some()
		&& let Some(from_ref) = explicit_from_ref.as_deref()
	{
		verify_explicit_publish_release_from_ref(
			state.root,
			state.loaded_cohorts,
			from_ref,
			&released_cohort,
		)
		.await?;
	}

	let candidate_cut_branch = preflight_publish_cut_branch_to_delete(
		state.loaded_cohorts,
		&source,
		&manifest,
		&released_cohort,
		context.dry_run,
	)?;

	if !context.dry_run {
		let prerelease_policy =
			release_branch_policy::effective_prerelease_for_branch_policy(state.configuration);
		release_branch_policy::verify_release_ref_for_publish(
			state.root,
			state.loaded_cohorts,
			Some(&released_cohort),
			&prerelease_policy,
			&verify_ref,
		)
		.await?;
	}

	let cut_branch_to_delete = match candidate_cut_branch {
		Some(cut_base_branch) if state.loaded_cohorts.has_cohorts() => {
			release_branch_policy::verify_cut_cleanup_evidence_for_cohort(
				state.root,
				state.loaded_cohorts,
				&source,
				&released_cohort,
				&cut_base_branch,
				&verify_ref,
			)
			.await?
			.then_some(cut_base_branch)
		}
		other => other,
	};

	context.latest_policy = cohort::latest_release_policy(state.loaded_cohorts, &released_cohort);
	context.published_cohort = released_cohort.as_named().map(ToString::to_string);
	context.release_requests =
		build_cohort_release_requests(state.loaded_cohorts, &released_cohort, &source, &manifest);
	let results = build_release_results_for_source(
		context.dry_run,
		&source,
		&context.release_requests,
		context.latest_policy.as_ref(),
	)
	.await?;
	context.release_results = results;

	if let Some(cut_base_branch) = cut_branch_to_delete {
		match delete_cut_branch_for_source(&source, &cut_base_branch).await {
			Ok(true) => {
				context.command_logs.push(format!(
					"deleted published cut branch `{cut_base_branch}` (`retention = \"delete\"`)"
				));
			}
			Ok(false) => {}
			Err(warning) => {
				context.command_logs.push(format!(
					"warning: could not delete cut branch `{cut_base_branch}` after publish: {warning}"
				));
			}
		}
	}

	Ok(None)
}

async fn execute_placeholder_publish_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	progress: &mut ProgressReporter,
) -> MonochangeResult<Option<String>> {
	let selected_packages = selected_package_ids(state.step_inputs);
	let show_all_packages = boolean_step_input(state.step_inputs, "show-all");
	let npm_otp = state
		.step_inputs
		.get("otp")
		.and_then(|values| values.first())
		.map(String::as_str);
	let rate_limit_report = publish_rate_limits::plan_publish_rate_limits(
		state.root,
		state.configuration,
		context.prepared_release.as_ref(),
		"HEAD",
		&selected_packages,
		publish_rate_limits::PublishRateLimitMode::Placeholder,
		false,
		context.dry_run,
	)
	.await?;

	if !context.dry_run {
		publish_rate_limits::enforce_publish_rate_limits(
			state.configuration,
			&rate_limit_report,
			publish_rate_limits::PublishRateLimitMode::Placeholder,
		)?;
	}

	progress.set_publish_plan(&rate_limit_report);
	let report = match package_publish::try_run_placeholder_publish_with_progress(
		state.root,
		state.configuration,
		&selected_packages,
		context.dry_run,
		npm_otp,
		progress,
	)
	.await
	{
		Ok(report) => report,
		Err(error) => {
			let (primary_error, report) = error.into_parts();
			let error = monochange_publish::ensure_publish_report_succeeded(&report)
				.err()
				.unwrap_or(primary_error);
			context.package_publish_report = Some(report);
			context.rate_limit_report = Some(rate_limit_report);

			return Err(error);
		}
	};

	monochange_publish::ensure_publish_report_succeeded(&report)?;
	context.package_publish_report = Some(report);
	context
		.last_step_inputs
		.insert("show-all".to_string(), vec![show_all_packages.to_string()]);
	context.rate_limit_report = Some(rate_limit_report);

	Ok(None)
}

async fn execute_publish_packages_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	progress: &mut ProgressReporter,
) -> MonochangeResult<Option<String>> {
	let explicit_from = string_step_input(state.step_inputs, "from");
	let from = publish_packages_from_ref(state.step_inputs);
	let selected_packages = selected_package_ids(state.step_inputs);
	let publish_all = boolean_step_input(state.step_inputs, "all");
	let fail_on_duplicate = boolean_step_input(state.step_inputs, "fail-on-duplicate");
	let selected_groups = selected_group_ids(state.step_inputs);
	let selected_ecosystems = selected_ecosystem_ids(state.step_inputs)?;
	let resume_path = optional_publish_resume_artifact_path(state.step_inputs)?;
	let output_path = optional_publish_output_artifact_path(state.step_inputs)?;
	let stream_output = boolean_step_input(state.step_inputs, "stream-output");

	if !context.dry_run
		&& let Some(explicit_from) = explicit_from.as_deref()
	{
		release_branch_policy::verify_explicit_publish_from_matches_checkout(
			state.root,
			explicit_from,
		)
		.await?;
	}

	if !context.dry_run {
		let expected_cohort = if !publish_all && context.prepared_release.is_some() {
			Some(prepared_release_cohort(state.loaded_cohorts, context)?)
		} else {
			None
		};
		let prerelease_policy =
			release_branch_policy::effective_prerelease_for_branch_policy(state.configuration);
		release_branch_policy::verify_release_ref_for_publish(
			state.root,
			state.loaded_cohorts,
			expected_cohort.as_ref(),
			&prerelease_policy,
			&from,
		)
		.await?;
	}

	context.published_cohort = publication_cohort(state, context, &from, publish_all).await;
	let rate_limit_report = publish_rate_limits::plan_publish_rate_limits(
		state.root,
		state.configuration,
		context.prepared_release.as_ref(),
		&from,
		&selected_packages,
		publish_rate_limits::PublishRateLimitMode::Publish,
		publish_all,
		context.dry_run,
	)
	.await?;

	if !context.dry_run {
		publish_rate_limits::enforce_publish_rate_limits(
			state.configuration,
			&rate_limit_report,
			publish_rate_limits::PublishRateLimitMode::Publish,
		)?;
	}

	progress.set_publish_plan(&rate_limit_report);
	let report = match package_publish::try_run_publish_packages_with_resume_and_progress(
		state.root,
		state.configuration,
		context.prepared_release.as_ref(),
		&from,
		&selected_packages,
		&selected_groups,
		&selected_ecosystems,
		package_publish::PublishPackagesOptions {
			publish_all_configured_packages: publish_all,
			dry_run: context.dry_run,
			resume_path: resume_path.as_deref(),
			fail_on_duplicate,
			output: package_publish::PublishOutputOptions {
				stream_output,
				quiet: context.quiet,
			},
			ref_scope: package_publish::PublishRefScope::RunRef,
		},
		progress,
	)
	.await
	{
		Ok(report) => report,
		Err(error) => {
			let (primary_error, report) = error.into_parts();

			if !context.dry_run
				&& let Some(output_path) = output_path.as_deref()
			{
				monochange_publish::write_publish_report_artifact_for_cohort(
					output_path,
					&report,
					context.published_cohort.as_deref(),
				)?;
			}

			let error = monochange_publish::ensure_publish_report_succeeded(&report)
				.err()
				.unwrap_or(primary_error);
			context.package_publish_report = Some(report);
			context.rate_limit_report = Some(rate_limit_report);

			return Err(error);
		}
	};

	if !context.dry_run
		&& let Some(output_path) = output_path.as_deref()
	{
		monochange_publish::write_publish_report_artifact_for_cohort(
			output_path,
			&report,
			context.published_cohort.as_deref(),
		)?;
	}

	monochange_publish::ensure_publish_report_succeeded(&report)?;
	context.package_publish_report = Some(report);
	context.rate_limit_report = Some(rate_limit_report);

	Ok(None)
}

async fn execute_plan_publish_rate_limits_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
) -> MonochangeResult<Option<String>> {
	let mode = publish_rate_limit_mode_from_inputs(state.step_inputs)?;
	let selected_packages = publish_rate_limit_selected_package_ids(
		state.root,
		state.loaded_cohorts,
		context.prepared_release.as_ref(),
		state.step_inputs,
		mode,
	)
	.await?;

	if mode == publish_rate_limits::PublishRateLimitMode::Publish {
		let publish_all = boolean_step_input(state.step_inputs, "all");
		context.published_cohort = publication_cohort(state, context, "HEAD", publish_all).await;
	}

	let report = match selected_packages {
		Some(selected_packages) => {
			publish_rate_limits::plan_publish_rate_limits(
				state.root,
				state.configuration,
				context.prepared_release.as_ref(),
				"HEAD",
				&selected_packages,
				mode,
				boolean_step_input(state.step_inputs, "all"),
				context.dry_run,
			)
			.await?
		}
		None => publish_rate_limits::empty_publish_rate_limit_plan(mode, context.dry_run),
	};
	context.rate_limit_report = Some(report);

	Ok(None)
}

async fn execute_commit_release_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	defaults: &CommitReleaseStepDefaults<'_>,
) -> MonochangeResult<Option<String>> {
	let refresh = resolve_boolean_step_input(state.step_inputs, &context.inputs, "refresh")?;
	let pull_request = resolve_step_pull_request_number(state.step_inputs, &context.inputs)?;
	let (selected_cohort, source) = if let Some(pr_number) = pull_request {
		let (cohort, source) = Box::pin(resolve_numbered_cut_refresh(
			state,
			context,
			pr_number,
			refresh,
			false,
			NumberedCutResolutionMode::Consume,
		))
		.await?;
		(cohort, Some(source))
	} else {
		let cohort = resolve_consumer_step_cohort(state, context)?;
		context.cut_context.scope_to_cohort(&cohort);
		let source = cohort::effective_source(state.loaded_cohorts, &cohort);
		(cohort, source)
	};
	context.active_cohort = Some(selected_cohort.clone());

	let commit_backend =
		resolve_release_backend(state.step_inputs, "commit_backend", defaults.commit_backend)?;

	if commit_backend == ReleaseBackend::Hosted
		&& let Some(source) = source.as_ref()
	{
		verify_cohort_release_request(state, source, &selected_cohort).await?;
	}

	if context.cut_context.sticky_banner_body.is_some() {
		context.command_logs.push(
			"skipped CommitRelease: sticky cut PR is already open (updating status banner only)"
				.to_string(),
		);
		return Ok(None);
	}

	if context.cut_context.untagged_cut.is_some() {
		context
			.command_logs
			.push("skipped CommitRelease: a merged release cut is not tagged yet".to_string());
		return Ok(None);
	}

	if let Some(source) = source.as_ref()
		&& source.pull_requests.strategy.is_cut()
		&& source.pull_requests.cut.trigger == monochange_core::CutTrigger::Sticky
		&& !refresh
		&& !context.cut_context.active_cut_pr_checked
		&& (commit_backend == ReleaseBackend::Hosted
			|| source.pull_requests.cut.source_commit
				== monochange_core::CutSourceCommit::LatestGreen)
	{
		let active_cut_pr = lookup_active_cut_pull_request(
			state.loaded_cohorts,
			&selected_cohort,
			source,
			state.dry_run,
		)
		.await?;
		context.cut_context.active_cut_pr_checked = true;
		if let Some(active_pr) = active_cut_pr {
			let updated_body = build_sticky_banner_body(
				state.root,
				state.loaded_cohorts,
				&selected_cohort,
				source,
				&active_pr,
			)
			.await?;
			context.cut_context.active_cut_pr = Some(active_pr.clone());
			context.cut_context.sticky_banner_body = Some(updated_body);
			context.command_logs.push(format!(
				"skipped CommitRelease: sticky cut PR #{} (`{}` -> `{}`) is already open (updating status banner only)",
				active_pr.number, active_pr.head_branch, active_pr.base_branch
			));
			return Ok(None);
		}
	}

	release_branch_policy::verify_release_ref_for_commit(
		state.root,
		state.configuration.source.as_ref(),
		"HEAD",
	)
	.await?;
	let is_explicit = refresh
		|| string_step_input(state.step_inputs, "from")
			.is_some_and(|value| !value.trim().is_empty());

	if !load_prepared_release_or_skip(
		state,
		context,
		&selected_cohort,
		source.as_ref(),
		is_explicit,
		false,
		"CommitRelease",
	)
	.await?
	{
		return Ok(None);
	}

	if is_empty_cohort(state, context) {
		context.command_logs.push(format!(
			"skipped CommitRelease: cohort `{selected_cohort}` has nothing to release"
		));

		return Ok(None);
	}

	// Checked before the commit, which would otherwise freeze the other cohort's
	// release into this one.
	if let Some(source) = source.as_ref() {
		verify_cohort_release_checkout(state, source, &selected_cohort).await?;
	}

	if let Some(source) = source.as_ref()
		&& source.pull_requests.strategy.is_cut()
		&& let Some(from_ref) =
			string_step_input(state.step_inputs, "from").filter(|value| !value.trim().is_empty())
	{
		let prepared_commit = if state.loaded_cohorts.has_cohorts() {
			Some(verify_cut_base_commit(
				&selected_cohort,
				context.cut_context.cut_base_commit.as_deref(),
			)?)
		} else {
			context.cut_context.cut_base_commit.as_deref()
		};
		let requested_commit = git_support::git_rev_parse_commit(state.root, &from_ref).await?;
		if let Some(prepared_commit) = prepared_commit
			&& prepared_commit != requested_commit
		{
			return Err(MonochangeError::Config(format!(
				"prepared release was cut from commit {}, which does not match `--from {from_ref}` ({}); re-run `PrepareRelease` with `--from {from_ref}`",
				short_commit_sha(prepared_commit),
				short_commit_sha(&requested_commit),
			)));
		}
		if !state.dry_run {
			verify_cut_workspace_alignment(state.root, &requested_commit).await?;
		}
		if !state.loaded_cohorts.has_cohorts() {
			context.cut_context.cut_base_commit = Some(requested_commit);
		}
	}
	let no_verify =
		parse_boolean_step_input(state.step_inputs, "no_verify")?.unwrap_or(defaults.no_verify);
	let update_release_json = parse_boolean_step_input(state.step_inputs, "update_release_json")?
		.unwrap_or(defaults.update_release_json);
	let stage_all =
		parse_boolean_step_input(state.step_inputs, "stage_all")?.unwrap_or(defaults.stage_all);

	let prepared_release = context
		.prepared_release
		.as_ref()
		.expect("prepared release must be available before committing release");
	let manifest = build_release_manifest(state.cli_command, prepared_release, None);
	let commit_scope = if state.loaded_cohorts.has_cohorts() {
		ReleaseCommitScope::Cohort(&selected_cohort)
	} else {
		ReleaseCommitScope::Legacy
	};
	let commit_plan = preflight_release_commit(
		state.root,
		context,
		source.as_ref(),
		&manifest,
		commit_scope,
	)
	.await?;

	if let Some(source) = source.as_ref()
		&& keep_current_cohort_request(state, context, source, &selected_cohort).await
	{
		return Ok(None);
	}

	// The hosted app moves the branches in this step, the local backend only when
	// it opens the release request.
	if commit_backend == ReleaseBackend::Hosted
		&& !state.dry_run
		&& let Some(source) = source.as_ref()
		&& source.pull_requests.strategy.is_cut()
		&& check_cut_before_write(
			state,
			context,
			&selected_cohort,
			source,
			&manifest,
			is_explicit,
		)
		.await?
		.is_none()
	{
		return Ok(None);
	}

	let release_commit_report = match commit_backend {
		ReleaseBackend::Local => {
			commit_release_for_cohort(
				state.root,
				context,
				source.as_ref(),
				&manifest,
				&commit_plan,
				no_verify,
				update_release_json,
				stage_all,
			)
			.await?
		}
		ReleaseBackend::Hosted => {
			let options = hosted_commit_options_from_step(
				state.step_inputs,
				ConfiguredHostedSettings {
					auth: defaults.hosted_auth,
					url: defaults.hosted_url,
					oidc_audience: defaults.oidc_audience,
				},
			)?;
			Box::pin(hosted_commit_release_for_cohort(
				state.root,
				context,
				source.as_ref(),
				&manifest,
				&commit_plan,
				update_release_json,
				stage_all,
				&options,
			))
			.await?
		}
	};

	context.release_commit_report = Some(release_commit_report);

	Ok(None)
}

/// Check that writing a cohort's release cannot touch another cohort's release
/// request.
async fn verify_cohort_release_request(
	state: &StepExecutionState<'_>,
	source: &SourceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<()> {
	if !state.loaded_cohorts.has_cohorts() {
		return Ok(());
	}

	let command = &state.cli_command.name;
	cohort::verify_release_branch(state.loaded_cohorts, source, cohort, command)?;
	monochange_hosting::cohort::verify_cohort_body_limit(source, cohort)?;

	verify_cohort_release_checkout(state, source, cohort).await
}

/// Check that the checkout is not another cohort's release branch, which only
/// matters once something is written.
async fn verify_cohort_release_checkout(
	state: &StepExecutionState<'_>,
	source: &SourceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<()> {
	if state.dry_run || !state.loaded_cohorts.has_cohorts() || !source.pull_requests.enabled {
		return Ok(());
	}

	// A detached checkout has no branch and cannot be another cohort's.
	let Some(branch) = git_support::git_checked_out_branch(state.root).await? else {
		return Ok(());
	};

	cohort::verify_release_checkout(
		state.loaded_cohorts,
		source,
		cohort,
		&state.cli_command.name,
		&branch,
	)
}

/// Return whether the prepared release belongs to a cohort with nothing to
/// release. Workspaces without cohorts keep their existing empty-release paths.
fn is_empty_cohort(state: &StepExecutionState<'_>, context: &CliContext) -> bool {
	state.loaded_cohorts.has_cohorts()
		&& context
			.prepared_release
			.as_ref()
			.is_some_and(|prepared| prepared.released_packages.is_empty())
}

/// Close the selected cohort's open release request because the cohort has
/// nothing to release.
///
/// Both backends close through the provider API: the hosted app has no close
/// operation.
async fn close_empty_cohort_request(
	source: &SourceConfiguration,
	command: &str,
	cohort: &monochange_core::cohort::CohortSelector,
	dry_run: bool,
) -> MonochangeResult<cohort::EmptyCohortReport> {
	let head_branch = monochange_hosting::cohort::cohort_release_branch(
		&source.pull_requests.branch_prefix,
		command,
		cohort,
	);
	let request = monochange_hosting::cohort::CohortCloseRequest::new(source, &head_branch, cohort);
	let outcome = if dry_run {
		None
	} else {
		Some(close_cohort_source_change_request(source, &request).await?)
	};

	Ok(cohort::EmptyCohortReport {
		cohort: cohort.id().to_string(),
		repository: format!("{}/{}", source.owner, source.repo),
		head_branch,
		base_branch: request.base_branch,
		dry_run,
		outcome,
	})
}

impl CliContext {
	/// Keep `request` and what publishing it did for the output.
	fn record_release_request(
		&mut self,
		request: SourceChangeRequest,
		result: ReleaseRequestResult,
	) {
		self.release_request_result = Some(result.summary);
		self.release_request = Some(LinkedReleaseRequest {
			request,
			number: result.number,
			url: result.url,
		});
	}
}

/// Render the release request that publishing a cohort sends.
async fn build_cohort_request(
	state: &StepExecutionState<'_>,
	context: &CliContext,
	source: &SourceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	manifest: &ReleaseManifest,
) -> MonochangeResult<SourceChangeRequest> {
	let discovery = discover_release_workspace(state.root, state.configuration)?;
	let released_packages = context
		.prepared_release
		.iter()
		.flat_map(|prepared| &prepared.plan.decisions)
		.filter(|decision| decision.recommended_bump.is_release())
		.map(|decision| decision.package_id.as_str())
		.collect();
	let mut excluded_changesets = context.handoff_changesets.clone();
	excluded_changesets
		.extend(workspace_ops::released_changeset_paths(state.root, state.loaded_cohorts).await?);
	let upstreams = cohort_fence::pending_upstream_cohorts(
		state.root,
		state.loaded_cohorts,
		&discovery.packages,
		&released_packages,
		cohort,
		&excluded_changesets,
	)?;
	let fingerprint = context
		.cohort_fingerprint
		.clone()
		.map(|fingerprint| cohort_fingerprint::with_upstreams(fingerprint, &upstreams));

	build_cohort_source_change_request(
		source,
		manifest,
		cohort,
		&upstreams,
		fingerprint.as_ref(),
		context.cut_context.cut_base_commit.as_deref(),
	)
}

/// Return whether the cohort's open release request can stay as it is, and
/// record it as the result of the workflow.
///
/// A failed lookup says nothing about the request, so it is published as usual.
async fn keep_current_cohort_request(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	source: &SourceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
) -> bool {
	let (request, outcome) = match find_current_cohort_request(state, context, source, cohort).await
	{
		Ok(Some(current)) => current,
		Ok(None) => return false,
		Err(error) => {
			tracing::warn!(reason = %error, "could not check whether the release request of cohort `{cohort}` is current; publishing it");
			return false;
		}
	};

	let number = outcome.number;
	context.command_logs.push(format!(
		"release request #{number} of cohort `{cohort}` is already current; nothing was committed or pushed. Restore the prepared files before you prepare another release in this checkout"
	));
	let mut result = ReleaseRequestResult::from(outcome);
	result.summary = format!("{}: cohort `{cohort}` is already current", result.summary);
	context.record_release_request(request, result);
	context.current_release_request = Some(number);

	true
}

/// Look up the cohort's open release request if this workflow would publish
/// nothing but the prepared release.
///
/// Only a workflow that ends with `PrepareRelease`, an optional `CommitRelease`,
/// and `OpenReleaseRequest` qualifies, and only before its first write. Other
/// steps can change the release or depend on its commit in ways that the
/// fingerprint does not cover. A release without a fingerprint has nothing to
/// compare.
async fn find_current_cohort_request(
	state: &StepExecutionState<'_>,
	context: &CliContext,
	source: &SourceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<Option<(SourceChangeRequest, SourceChangeRequestOutcome)>> {
	let steps = state
		.step_index
		.checked_sub(1)
		.and_then(|previous| state.cli_command.steps.get(previous..))
		.unwrap_or_default();
	let (
		[
			CliStepDefinition::PrepareRelease { .. },
			request_step @ CliStepDefinition::OpenReleaseRequest { backend, .. },
		]
		| [
			CliStepDefinition::PrepareRelease { .. },
			CliStepDefinition::CommitRelease { .. },
			request_step @ CliStepDefinition::OpenReleaseRequest { backend, .. },
		],
		Some(prepared_release),
		Some(_),
	) = (
		steps,
		&context.prepared_release,
		&context.cohort_fingerprint,
	)
	else {
		return Ok(None);
	};

	if state.dry_run
		|| !state.loaded_cohorts.has_cohorts()
		// An artifact of another command can hold what its other steps changed.
		|| context.originating_command.as_ref() != Some(&state.cli_command.name)
		|| requests_update(&context.inputs)
	{
		return Ok(None);
	}

	let mut request_backend = *backend;

	for step in steps {
		// A setting that needs the commit cannot be read before there is one.
		let Ok(inputs) = resolve_step_inputs(context, Some(state.configuration), step) else {
			return Ok(None);
		};
		let request_state = StepExecutionState {
			step_inputs: &inputs,
			..*state
		};

		if requests_update(&inputs)
			|| resolve_consumer_step_cohort(&request_state, context)? != *cohort
		{
			return Ok(None);
		}

		if !std::ptr::eq(step, request_step) {
			continue;
		}

		if !should_execute_cli_step_with_configuration(
			step,
			context,
			Some(state.configuration),
			&inputs,
		)
		.unwrap_or_default()
		{
			return Ok(None);
		}

		request_backend = resolve_release_backend(&inputs, "backend", *backend)?;
	}

	let manifest = build_release_manifest(state.cli_command, prepared_release, None);

	if has_other_changes(state.root, context, &manifest, cohort).await? {
		return Ok(None);
	}

	let request = build_cohort_request(state, context, source, cohort, &manifest).await?;
	let base_commit = git_head_commit(state.root).await?;
	let outcome = find_current_cohort_request_for_source(
		source,
		&request,
		cohort,
		&base_commit,
		request_backend,
	)
	.await?;

	Ok(outcome.map(|outcome| (request, outcome)))
}

/// Return whether `inputs` ask for more than an unchanged release request.
fn requests_update(inputs: &BTreeMap<String, Vec<String>>) -> bool {
	["refresh", "banner_only", "pull_request"]
		.iter()
		.filter_map(|name| inputs.get(*name)?.first())
		.any(|value| value != "false")
}

/// Return whether the workspace has changes besides the prepared release, which
/// `stage_all` or an earlier `git add` would put into the release commit.
async fn has_other_changes(
	root: &Path,
	context: &CliContext,
	manifest: &ReleaseManifest,
	cohort: &monochange_core::cohort::CohortSelector,
) -> MonochangeResult<bool> {
	let mut release_paths = tracked_release_pull_request_paths(context, manifest);
	release_paths
		.push(release_record_paths_for_cohort(root, &manifest.release_targets, cohort).absolute);

	Ok(git_support::git_changed_paths(root)
		.await?
		.iter()
		.any(|path| {
			!release_paths
				.iter()
				.any(|release_path| root.join(release_path) == root.join(path))
		}))
}

#[allow(clippy::too_many_arguments)]
async fn execute_open_release_request_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	no_verify_default: bool,
	stage_all_default: bool,
	backend_default: ReleaseBackend,
	hosted_auth_default: monochange_core::HostedCommitAuth,
	hosted_url: Option<&str>,
) -> MonochangeResult<Option<String>> {
	let refresh = resolve_boolean_step_input(state.step_inputs, &context.inputs, "refresh")?;
	let banner_only =
		resolve_boolean_step_input(state.step_inputs, &context.inputs, "banner_only")?;
	let pull_request = resolve_step_pull_request_number(state.step_inputs, &context.inputs)?;
	let (selected_cohort, source) = if let Some(pr_number) = pull_request {
		Box::pin(resolve_numbered_cut_refresh(
			state,
			context,
			pr_number,
			refresh,
			banner_only,
			NumberedCutResolutionMode::Consume,
		))
		.await?
	} else {
		let cohort = resolve_consumer_step_cohort(state, context)?;
		context.cut_context.scope_to_cohort(&cohort);
		let source = cohort::effective_source(state.loaded_cohorts, &cohort).ok_or_else(|| {
			MonochangeError::Config(
				"`OpenReleaseRequest` requires `[source]` configuration".to_string(),
			)
		})?;
		(cohort, source)
	};
	context.active_cohort = Some(selected_cohort.clone());
	let dry_run = context.dry_run;
	verify_cohort_release_request(state, &source, &selected_cohort).await?;
	let no_verify =
		parse_boolean_step_input(state.step_inputs, "no_verify")?.unwrap_or(no_verify_default);
	let stage_all =
		parse_boolean_step_input(state.step_inputs, "stage_all")?.unwrap_or(stage_all_default);
	let explicit_from =
		string_step_input(state.step_inputs, "from").filter(|value| !value.trim().is_empty());
	let backend = resolve_release_backend(state.step_inputs, "backend", backend_default)?;

	if banner_only && state.loaded_cohorts.has_cohorts() && !source.pull_requests.strategy.is_cut()
	{
		context.command_logs.push(format!(
			"skipped banner update: cohort `{selected_cohort}` does not use `strategy = \"cut\"`"
		));
		return Ok(None);
	}

	if source.pull_requests.strategy.is_cut() && !context.cut_context.active_cut_pr_checked {
		context.cut_context.active_cut_pr = lookup_active_cut_pull_request(
			state.loaded_cohorts,
			&selected_cohort,
			&source,
			dry_run,
		)
		.await?;
		context.cut_context.active_cut_pr_checked = true;
	}

	let sticky_pr_open = source.pull_requests.strategy.is_cut()
		&& source.pull_requests.cut.trigger == monochange_core::CutTrigger::Sticky
		&& !refresh
		&& context.cut_context.active_cut_pr.is_some();

	// Sticky banner-only path: update only the status banner on the open cut PR
	// without mutating branches or triggering CI.
	if context.cut_context.sticky_banner_body.is_some() || banner_only || sticky_pr_open {
		let active_pr = if let Some(pr) = context.cut_context.active_cut_pr.clone() {
			pr
		} else if context.cut_context.active_cut_pr_checked {
			context
				.command_logs
				.push("skipped banner update: no open cut pull request was found".to_string());
			return Ok(None);
		} else {
			let pr = lookup_active_cut_pull_request(
				state.loaded_cohorts,
				&selected_cohort,
				&source,
				dry_run,
			)
			.await?;
			context.cut_context.active_cut_pr_checked = true;
			context.cut_context.active_cut_pr.clone_from(&pr);
			let Some(pr) = pr else {
				context
					.command_logs
					.push("skipped banner update: no open cut pull request was found".to_string());
				return Ok(None);
			};
			pr
		};
		let updated_body = if let Some(body) = context.cut_context.sticky_banner_body.clone() {
			body
		} else {
			let body = build_sticky_banner_body(
				state.root,
				state.loaded_cohorts,
				&selected_cohort,
				&source,
				&active_pr,
			)
			.await?;
			if sticky_pr_open && !banner_only {
				context.command_logs.push(format!(
					"sticky cut PR #{} (`{}` -> `{}`) is already open; skipping re-cut and updating status banner only",
					active_pr.number, active_pr.head_branch, active_pr.base_branch
				));
			}
			body
		};
		let banner_request = SourceChangeRequest {
			provider: source.provider,
			repository: format!("{}/{}", source.owner, source.repo),
			owner: source.owner.clone(),
			repo: source.repo.clone(),
			base_branch: active_pr.base_branch.clone(),
			head_branch: active_pr.head_branch.clone(),
			title: active_pr.title.clone(),
			body: updated_body.clone(),
			labels: source.pull_requests.labels.clone(),
			auto_merge: source.pull_requests.auto_merge,
			commit_message: CommitMessage {
				subject: active_pr.title.clone(),
				body: None,
			},
			body_truncation: None,
		};

		let result = if dry_run {
			ReleaseRequestResult {
				summary: format!(
					"dry-run banner update {} #{} ({} -> {})",
					banner_request.repository,
					active_pr.number,
					active_pr.head_branch,
					active_pr.base_branch
				),
				number: None,
				url: None,
			}
		} else {
			match backend {
				ReleaseBackend::Local => {
					let outcome = update_cut_pull_request_banner_for_source(
						&source,
						&active_pr,
						&updated_body,
					)
					.await?;
					ReleaseRequestResult {
						summary: format!(
							"{} #{} ({} banner) via {}",
							outcome.repository,
							outcome.number,
							format_change_request_operation(&outcome.operation),
							outcome.provider
						),
						..outcome.into()
					}
				}
				ReleaseBackend::Hosted => {
					let options = hosted_commit_options_from_step(
						state.step_inputs,
						ConfiguredHostedSettings {
							auth: hosted_auth_default,
							url: hosted_url,
							oidc_audience: None,
						},
					)?;
					Box::pin(hosted_release_request_result_with_options(
						dry_run,
						&options,
						&banner_request,
						&[],
						true,
						None,
					))
					.await?
				}
			}
		};
		context.record_release_request(banner_request, result);
		return Ok(None);
	}

	if context.cut_context.untagged_cut.is_some() {
		context.release_request_result = Some(SKIPPED_REQUEST_FOR_UNTAGGED_CUT.to_string());
		return Ok(None);
	}

	let build_file_diffs = context.show_diff;
	let is_explicit = refresh || explicit_from.is_some();

	if !load_prepared_release_or_skip(
		state,
		context,
		&selected_cohort,
		Some(&source),
		is_explicit,
		build_file_diffs,
		"OpenReleaseRequest",
	)
	.await?
	{
		context.release_request_result = Some(SKIPPED_REQUEST_FOR_UNTAGGED_CUT.to_string());
		return Ok(None);
	}

	if is_empty_cohort(state, context) {
		// The rolling request below does not exist for a cut, and an open cut is
		// left for a maintainer to merge or close.
		if source.pull_requests.strategy.is_cut() {
			context.release_request_result = Some(format!(
				"skipped OpenReleaseRequest: cohort `{selected_cohort}` has nothing to release, and frozen cuts are not closed automatically"
			));

			return Ok(None);
		}

		let report =
			close_empty_cohort_request(&source, &state.cli_command.name, &selected_cohort, dry_run)
				.await?;
		context.release_request_result = Some(report.summary());
		context.empty_cohort = Some(report);

		return Ok(None);
	}

	if context.current_release_request.is_some()
		|| keep_current_cohort_request(state, context, &source, &selected_cohort).await
	{
		return Ok(None);
	}

	let prepared_release = context
		.prepared_release
		.as_ref()
		.expect("prepared release must be available before opening release request");
	let manifest = build_release_manifest(state.cli_command, prepared_release, None);
	let cut_base_commit = if source.pull_requests.strategy.is_cut() {
		let resolved = match (
			context.cut_context.cut_base_commit.clone(),
			explicit_from.as_deref(),
		) {
			(Some(prepared_commit), Some(from_ref)) => {
				let requested_commit =
					git_support::git_rev_parse_commit(state.root, from_ref).await?;
				if requested_commit != prepared_commit {
					return Err(MonochangeError::Config(format!(
						"prepared release was cut from commit {}, which does not match `--from {from_ref}` ({}); re-run `PrepareRelease` with `--from {from_ref}`",
						short_commit_sha(&prepared_commit),
						short_commit_sha(&requested_commit),
					)));
				}
				Some(prepared_commit)
			}
			(Some(prepared_commit), None) => Some(prepared_commit),
			(None, explicit) => {
				resolve_cut_base_commit(state.root, &source, explicit, dry_run).await?
			}
		};
		if !dry_run && let Some(cut_sha) = resolved.as_deref() {
			verify_cut_workspace_alignment(state.root, cut_sha).await?;
		}
		context.cut_context.cut_base_commit.clone_from(&resolved);
		resolved
	} else {
		None
	};
	let request = if state.loaded_cohorts.has_cohorts() {
		build_cohort_request(state, context, &source, &selected_cohort, &manifest).await?
	} else {
		build_source_change_request_with_cut_base(&source, &manifest, cut_base_commit.as_deref())
	};
	let tracked_paths = tracked_release_pull_request_paths(context, &manifest);
	let supersede_pr_number = if source.pull_requests.strategy.is_cut()
		&& refresh
		&& let Some(old_pr) = context.cut_context.active_cut_pr.as_ref()
		&& old_pr.head_branch != request.head_branch
	{
		if let Some(targeted_pr) = pull_request
			&& old_pr.number != targeted_pr
		{
			return Err(MonochangeError::Diagnostic(format!(
				"refusing to supersede pull request #{} when refreshing targeted pull request #{targeted_pr}",
				old_pr.number
			)));
		}
		Some(old_pr.number)
	} else {
		None
	};

	let cut_refs = if source.pull_requests.strategy.is_cut() && !dry_run {
		let refs = check_cut_before_write(
			state,
			context,
			&selected_cohort,
			&source,
			&manifest,
			is_explicit,
		)
		.await?;

		if refs.is_none() {
			context.release_request_result = Some(SKIPPED_REQUEST_FOR_UNTAGGED_CUT.to_string());
			return Ok(None);
		}

		refs
	} else {
		None
	};

	let result = match backend {
		ReleaseBackend::Local => {
			if let Some(refs) = &cut_refs {
				publish_local_cut_release_request(
					state.root,
					&source,
					&request,
					&tracked_paths,
					refs,
					cut_base_commit.as_deref(),
					no_verify,
					stage_all,
					supersede_pr_number,
				)
				.await?
			} else {
				build_release_request_result_for_source(
					dry_run,
					&source,
					state.root,
					&request,
					&tracked_paths,
					no_verify,
					stage_all,
				)
				.await?
			}
		}
		ReleaseBackend::Hosted => {
			// The audience is an input only: a configured field would
			// change the versioned configuration schema.
			let options = hosted_commit_options_from_step(
				state.step_inputs,
				ConfiguredHostedSettings {
					auth: hosted_auth_default,
					url: hosted_url,
					oidc_audience: None,
				},
			)?;
			Box::pin(hosted_release_request_result_with_options(
				dry_run,
				&options,
				&request,
				&tracked_paths,
				false,
				supersede_pr_number,
			))
			.await?
		}
	};

	context.record_release_request(request, result);

	Ok(None)
}

const SKIPPED_REQUEST_FOR_UNTAGGED_CUT: &str =
	"skipped OpenReleaseRequest: a merged release cut is not tagged yet";

#[allow(clippy::too_many_arguments)]
async fn publish_local_cut_release_request(
	root: &Path,
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	tracked_paths: &[PathBuf],
	refs: &untagged_cut::RemoteRefs,
	cut_base_commit: Option<&str>,
	no_verify: bool,
	stage_all: bool,
	supersede_pr_number: Option<u64>,
) -> MonochangeResult<ReleaseRequestResult> {
	let base_commit = match cut_base_commit {
		Some(commit) => commit.to_string(),
		None => git_head_commit(root).await?,
	};
	verify_cut_workspace_alignment(root, &base_commit).await?;
	git_support::git_create_or_update_branch(root, &request.base_branch, &base_commit).await?;
	git_support::git_checkout_branch_at(root, &request.head_branch, None).await?;

	if !git_support::git_changed_paths(root).await?.is_empty() {
		if stage_all {
			git_support::git_stage_all(root).await?;
		} else {
			git_stage_paths(root, tracked_paths).await?;
		}
		git_commit_paths(root, &request.commit_message, no_verify).await?;
	}

	let head_commit = git_head_commit(root).await?;
	// The lease makes this fail when the cut is merged after `refs` was checked.
	// Without `--atomic`, an old release commit could be merged between the pushes.
	git_support::git_push_cut_branches(
		root,
		[&request.base_branch, &request.head_branch]
			.map(|branch| (branch.as_str(), refs.branch(branch))),
		no_verify,
	)
	.await?;
	let outcome = publish_pushed_source_change_request(source, request, &head_commit).await?;

	if let Some(old_number) = supersede_pr_number
		&& old_number != outcome.number
	{
		supersede_cut_pull_request_for_source(
			source,
			old_number,
			outcome.number,
			outcome.url.as_deref().unwrap_or_default(),
		)
		.await?;
	}

	Ok(outcome.into())
}

async fn execute_comment_released_issues_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
) -> MonochangeResult<Option<String>> {
	let manifest = if let Some(prepared_release) = context.prepared_release.as_ref() {
		build_release_manifest(state.cli_command, prepared_release, None)
	} else {
		let from_ref = state
			.step_inputs
			.get("from-ref")
			.and_then(|v| v.first().cloned())
			.unwrap_or_else(|| "HEAD".to_string());
		let record = discover_newest_release_record(state.root, &from_ref)
			.await?
			.record;
		build_release_manifest_from_record(&record.record)
	};
	let auto_close_issues =
		parse_boolean_step_input(state.step_inputs, "auto-close-issues")?.unwrap_or(false);
	let source = state.configuration.source.clone().ok_or_else(|| {
		MonochangeError::Config(
			"`CommentReleasedIssues` requires `[source]` configuration".to_string(),
		)
	})?;
	let adapter = hosted_sources::configured_hosted_source_adapter(&source);

	if !adapter.features().released_issue_comments {
		return Err(MonochangeError::Config(format!(
			"`CommentReleasedIssues` is not supported for `[source].provider = \"{}\"`",
			source.provider
		)));
	}

	let mut issue_comment_plans = adapter.plan_released_issue_comments(&source, &manifest);

	for plan in &mut issue_comment_plans {
		plan.close &= auto_close_issues;
	}

	let dry_run = context.dry_run;
	let results =
		build_issue_comment_results_for_source(dry_run, &source, &issue_comment_plans).await?;
	context.issue_comment_plans = issue_comment_plans;
	context.issue_comment_results = results;

	Ok(None)
}

async fn execute_release_record_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
) -> MonochangeResult<Option<String>> {
	let from = state
		.step_inputs
		.get("from")
		.and_then(|values| values.first())
		.map(String::as_str)
		.ok_or_else(|| MonochangeError::Config("missing release-record ref".to_string()))?;

	if boolean_step_input(state.step_inputs, "sha") {
		let discovery = discover_newest_release_record(state.root, from).await?;

		Ok(Some(discovery.record_commit))
	} else {
		Ok(Some(
			render_release_record_discovery(state.root, from, context.output_format).await?,
		))
	}
}

async fn execute_publish_readiness_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
) -> MonochangeResult<Option<String>> {
	let from = state
		.step_inputs
		.get("from")
		.and_then(|values| values.first())
		.cloned()
		.ok_or_else(|| {
			MonochangeError::Config(
				"missing required option `--from <ref>`; pass the release commit or tag to check, \
				 for example `--from HEAD`"
					.to_string(),
			)
		})?;
	let selected_packages = selected_package_ids(state.step_inputs);
	let output_path = optional_path_input(state.step_inputs, "output", "PublishReadiness")?;
	let dependency_check = string_step_input(state.step_inputs, "cross_cohort_dependencies");
	let options = publish_readiness::PublishReadinessOptions {
		from,
		selected_packages,
		format: context.output_format,
		output: output_path,
		cross_cohort_dependencies: cohort_fence::CrossCohortDependencyCheck::parse(
			dependency_check.as_deref(),
		)?,
		require_published: boolean_step_input(state.step_inputs, "require_published"),
		require_trusted_publisher: boolean_step_input(
			state.step_inputs,
			"require_trusted_publisher",
		),
	};

	Ok(Some(
		publish_readiness::run_publish_readiness(state.root, state.loaded_cohorts, &options)
			.await?,
	))
}

async fn execute_tag_release_step(
	state: &StepExecutionState<'_>,
	context: &CliContext,
) -> MonochangeResult<Option<String>> {
	let from = state
		.step_inputs
		.get("from")
		.and_then(|values| values.first())
		.map(String::as_str)
		.ok_or_else(|| MonochangeError::Config("missing tag-release ref".to_string()))?;
	let push = state
		.step_inputs
		.get("push")
		.and_then(|values| values.first())
		.is_none_or(|value| value == "true");
	let discovery = discover_newest_release_record(state.root, from).await;

	if let Ok(discovery) = discovery.as_ref()
		&& discovery.distance == 0
		&& let Some(source_commit) = discovery.record.record.synced_from_commit.as_deref()
	{
		return Err(MonochangeError::Config(format!(
			"resolved ref `{}` points to synced bookkeeping commit {} (replayed from release commit {}); `tag-release` never tags a synced commit",
			discovery.input_ref,
			short_commit_sha(&discovery.record_commit),
			short_commit_sha(source_commit),
		)));
	}
	let prerelease_policy =
		release_branch_policy::effective_prerelease_for_branch_policy(state.configuration);
	release_branch_policy::verify_release_ref_for_tags(
		state.root,
		state.configuration.source.as_ref(),
		&prerelease_policy,
		from,
	)
	.await?;
	let discovery = discovery?;

	Ok(Some(
		render_release_tag_report_for_discovery(
			state.root,
			discovery,
			context.output_format,
			push,
			context.dry_run,
		)
		.await?,
	))
}

async fn execute_affected_packages_reporting_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	progress: &mut ProgressReporter,
) -> MonochangeResult<Option<String>> {
	let evaluation = execute_affected_packages_step(
		state.root,
		state.step_inputs,
		context.quiet,
		Some(progress),
	)
	.await?;

	let (affected_cohorts, uncovered_cohorts) =
		affected_cohorts_for_evaluation(state.loaded_cohorts, &evaluation);
	context.affected_cohorts = affected_cohorts;
	context.uncovered_cohorts = uncovered_cohorts;
	context.changeset_policy_evaluation = Some(evaluation);

	Ok(None)
}

async fn execute_retarget_release_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	progress: &mut ProgressReporter,
	step_phase_timings: &mut Vec<StepPhaseTiming>,
) -> MonochangeResult<Option<String>> {
	let from = state
		.step_inputs
		.get("from")
		.and_then(|values| values.first())
		.cloned()
		.ok_or_else(|| {
			MonochangeError::Config("`RetargetRelease` requires a `from` input".to_string())
		})?;
	let target = state
		.step_inputs
		.get("target")
		.and_then(|values| values.first())
		.cloned()
		.unwrap_or_else(|| "HEAD".to_string());
	let force = parse_boolean_step_input(state.step_inputs, "force")?.unwrap_or(false);
	let sync_provider =
		parse_boolean_step_input(state.step_inputs, "sync_provider")?.unwrap_or(true);

	if state.show_progress {
		progress.step_status(
			state.step_index,
			state.step,
			&format!("locating release record for {from}"),
		);
	}

	let phase_started_at = Instant::now();
	let discovery = discover_newest_release_record(state.root, &from)
		.await?
		.into_legacy();
	step_phase_timings.push(StepPhaseTiming {
		label: "locate release record".to_string(),
		duration: phase_started_at.elapsed(),
	});

	if state.show_progress {
		progress.step_status(
			state.step_index,
			state.step,
			&format!(
				"resolving source provider for {}",
				discovery.resolved_commit
			),
		);
	}

	let phase_started_at = Instant::now();
	let source = inferred_retarget_source_configuration(
		state.configuration.source.as_ref(),
		&discovery,
		sync_provider,
	);
	step_phase_timings.push(StepPhaseTiming {
		label: "resolve source provider".to_string(),
		duration: phase_started_at.elapsed(),
	});

	if state.show_progress {
		progress.step_status(
			state.step_index,
			state.step,
			&format!("planning retarget to {target}"),
		);
	}

	let phase_started_at = Instant::now();
	let plan = plan_release_retarget(
		state.root,
		&discovery,
		&target,
		force,
		sync_provider,
		context.dry_run,
		source.as_ref(),
	)
	.await?;
	step_phase_timings.push(StepPhaseTiming {
		label: "plan retarget".to_string(),
		duration: phase_started_at.elapsed(),
	});

	if state.show_progress {
		progress.step_status(
			state.step_index,
			state.step,
			"applying git ref and provider updates",
		);
	}

	let phase_started_at = Instant::now();
	let retarget_future = execute_release_retarget(state.root, source.as_ref(), &plan);
	let result = retarget_future.await?;
	step_phase_timings.push(StepPhaseTiming {
		label: "apply retarget".to_string(),
		duration: phase_started_at.elapsed(),
	});
	context.retarget_report = Some(build_retarget_release_report(
		&from,
		&target,
		&discovery,
		plan.is_descendant,
		&result,
	));

	Ok(None)
}

const SYNC_RELEASE_CACHE_FILE_NAME: &str = "sync-release-report.json";

fn sync_release_cache_path(
	root: &Path,
	cohort: &monochange_core::cohort::CohortSelector,
) -> PathBuf {
	monochange_core::cohort::local_cache_path(root, SYNC_RELEASE_CACHE_FILE_NAME, cohort)
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
struct PersistedSyncReleaseReport {
	head_commit: String,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	from: Option<String>,
	mode: monochange_core::SyncMode,
	report: release_cut::SyncReleaseReport,
}

async fn save_sync_release_report(
	root: &Path,
	from: Option<&str>,
	report: &release_cut::SyncReleaseReport,
) -> MonochangeResult<()> {
	let path = sync_release_cache_path(root, &monochange_core::cohort::CohortSelector::Default);
	ensure_monochange_artifact_ignored(root, &path).await?;
	let Ok(head_commit) = git_head_commit(root).await else {
		return Ok(());
	};
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to create sync report cache dir {}: {error}",
				parent.display()
			))
		})?;
	}
	let payload = PersistedSyncReleaseReport {
		head_commit,
		from: from.map(ToString::to_string),
		mode: report.mode,
		report: report.clone(),
	};
	let rendered = serde_json::to_string_pretty(&payload).map_err(|error| {
		MonochangeError::Config(format!("failed to serialize sync release cache: {error}"))
	})?;
	fs::write(&path, format!("{rendered}\n")).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to write sync report cache {}: {error}",
			path.display()
		))
	})
}

async fn maybe_load_sync_release_report(
	root: &Path,
	from: Option<&str>,
	mode_override: Option<monochange_core::SyncMode>,
) -> Option<release_cut::SyncReleaseReport> {
	let path = sync_release_cache_path(root, &monochange_core::cohort::CohortSelector::Default);
	let contents = fs::read_to_string(&path).ok()?;
	let persisted: PersistedSyncReleaseReport = serde_json::from_str(&contents).ok()?;
	let current_head = git_head_commit(root).await.ok()?;
	if persisted.head_commit != current_head || persisted.report.status != "completed" {
		return None;
	}
	if let Some(requested_mode) = mode_override
		&& persisted.mode != requested_mode
	{
		return None;
	}
	if let Some(requested_from) = from {
		let matches_from = persisted.from.as_deref() == Some(requested_from)
			|| persisted
				.report
				.synced_tags
				.iter()
				.any(|tag| tag == requested_from)
			|| persisted
				.report
				.synced_commits
				.iter()
				.any(|commit| commit == requested_from);
		if !matches_from {
			return None;
		}
	}
	if persisted.report.synced_record_paths.is_empty()
		|| !persisted
			.report
			.synced_record_paths
			.iter()
			.all(|record_path| root.join(record_path).is_file())
	{
		return None;
	}
	Some(persisted.report)
}

fn clear_sync_release_report(root: &Path) {
	let path = sync_release_cache_path(root, &monochange_core::cohort::CohortSelector::Default);
	if path.is_file() {
		let _ = fs::remove_file(path);
	}
}

async fn execute_sync_release_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
) -> MonochangeResult<Option<String>> {
	let from =
		string_step_input(state.step_inputs, "from").filter(|value| !value.trim().is_empty());
	let mode_override = match string_step_input(state.step_inputs, "mode")
		.filter(|value| !value.trim().is_empty())
	{
		Some(value) => Some(value.parse::<monochange_core::SyncMode>()?),
		None => None,
	};
	let report = release_cut::execute_sync_release(
		state.root,
		state.loaded_cohorts,
		from.as_deref(),
		mode_override,
		state.dry_run,
	)
	.await?;
	if !state.dry_run && report.status == "completed" {
		save_sync_release_report(state.root, from.as_deref(), &report).await?;
	}
	context.sync_report = Some(report);
	Ok(None)
}

#[allow(clippy::too_many_arguments)]
async fn execute_open_sync_request_step(
	state: &StepExecutionState<'_>,
	context: &mut CliContext,
	no_verify_default: bool,
	stage_all_default: bool,
	backend_default: ReleaseBackend,
	hosted_auth_default: monochange_core::HostedCommitAuth,
	hosted_url: Option<&str>,
) -> MonochangeResult<Option<String>> {
	let mut source = state.configuration.source.clone().ok_or_else(|| {
		MonochangeError::Config("`OpenSyncRequest` requires `[source]` configuration".to_string())
	})?;
	let from =
		string_step_input(state.step_inputs, "from").filter(|value| !value.trim().is_empty());
	let mode_override = match string_step_input(state.step_inputs, "mode")
		.filter(|value| !value.trim().is_empty())
	{
		Some(value) => Some(value.parse::<monochange_core::SyncMode>()?),
		None => None,
	};

	if context.sync_report.is_none() {
		let report = if !state.dry_run
			&& let Some(cached) =
				maybe_load_sync_release_report(state.root, from.as_deref(), mode_override).await
		{
			cached
		} else {
			release_cut::execute_sync_release(
				state.root,
				state.loaded_cohorts,
				from.as_deref(),
				mode_override,
				state.dry_run,
			)
			.await?
		};
		context.sync_report = Some(report);
	}

	let report = context
		.sync_report
		.as_ref()
		.expect("sync report must exist before opening sync request")
		.clone();

	if matches!(report.status.as_str(), "skipped" | "up_to_date") {
		context.command_logs.push(format!(
			"skipped OpenSyncRequest: sync status is `{}`",
			report.status
		));
		return Ok(None);
	}

	// `--mode` overrides the configured mode, and the provider merges by mode.
	source.pull_requests.sync.mode = report.mode;
	let request = release_cut::build_sync_change_request(&source, &report);
	let dry_run = context.dry_run;
	let no_verify =
		parse_boolean_step_input(state.step_inputs, "no_verify")?.unwrap_or(no_verify_default);
	let stage_all =
		parse_boolean_step_input(state.step_inputs, "stage_all")?.unwrap_or(stage_all_default);
	let backend = resolve_release_backend(state.step_inputs, "backend", backend_default)?;

	let result = match backend {
		ReleaseBackend::Local => {
			if dry_run {
				build_release_request_result(dry_run, &request, || unreachable!())?
			} else {
				git_support::git_checkout_branch_at(state.root, &request.head_branch, None).await?;
				let head_commit = release_cut::commit_sync_release_local(
					state.root,
					&report,
					&request.commit_message,
					no_verify,
					stage_all,
				)
				.await?;
				git_support::git_push_branch_force(state.root, &request.head_branch, no_verify)
					.await?;
				publish_pushed_source_change_request(&source, &request, &head_commit)
					.await?
					.into()
			}
		}
		ReleaseBackend::Hosted => {
			let options = hosted_commit_options_from_step(
				state.step_inputs,
				ConfiguredHostedSettings {
					auth: hosted_auth_default,
					url: hosted_url,
					oidc_audience: None,
				},
			)?;
			let commit_report = Box::pin(hosted_commit_sync_release(
				state.root, dry_run, &source, &report, &request, stage_all, &options,
			))
			.await?;
			context.release_commit_report = Some(commit_report);
			Box::pin(hosted_release_request_result(
				dry_run,
				&options,
				&request,
				&report.changed_files,
			))
			.await?
		}
	};

	if !dry_run {
		clear_sync_release_report(state.root);
	}
	context.record_release_request(request, result);

	Ok(None)
}

struct CliTelemetry<'a> {
	sink: TelemetrySink,
	cli_command: &'a CliCommandDefinition,
	dry_run: bool,
	show_diff: bool,
	progress_format: ProgressFormat,
	started_at: Instant,
}

impl<'a> CliTelemetry<'a> {
	fn new(
		sink: TelemetrySink,
		cli_command: &'a CliCommandDefinition,
		dry_run: bool,
		show_diff: bool,
		progress_format: ProgressFormat,
		started_at: Instant,
	) -> Self {
		Self {
			sink,
			cli_command,
			dry_run,
			show_diff,
			progress_format,
			started_at,
		}
	}

	fn capture_command(&self, outcome: TelemetryOutcome, error: Option<&MonochangeError>) {
		self.sink.capture_command(CommandTelemetry {
			command_name: &self.cli_command.name,
			dry_run: self.dry_run,
			show_diff: self.show_diff,
			progress_format: telemetry_progress_format(self.progress_format),
			step_count: self.cli_command.steps.len(),
			duration: self.started_at.elapsed(),
			outcome,
			error,
		});
	}

	fn capture_step(
		&self,
		step_index: usize,
		step: &CliStepDefinition,
		skipped: bool,
		duration: Duration,
		outcome: TelemetryOutcome,
		error: Option<&MonochangeError>,
	) {
		self.sink.capture_step(StepTelemetry {
			command_name: &self.cli_command.name,
			step_index,
			step_kind: step.kind_name(),
			skipped,
			duration,
			outcome,
			error,
		});
	}
}

pub(crate) fn should_execute_cli_step_with_configuration(
	step: &CliStepDefinition,
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<bool> {
	let Some(condition) = step.when() else {
		return Ok(true);
	};
	evaluate_cli_step_condition(condition, context, configuration, step_inputs)
}

fn steps_reference_release_file_diffs(steps: &[CliStepDefinition]) -> bool {
	steps.iter().any(step_references_release_file_diffs)
}

fn step_references_release_file_diffs(step: &CliStepDefinition) -> bool {
	let mentions_file_diffs = |value: &str| value.contains("file_diffs");
	let inputs_mention_file_diffs = step.inputs().values().any(|value| {
		match value {
			CliStepInputValue::String(value) => mentions_file_diffs(value),
			CliStepInputValue::List(values) => {
				values.iter().any(|value| mentions_file_diffs(value))
			}
			CliStepInputValue::Inherited | CliStepInputValue::Boolean(_) => false,
		}
	});

	if step.when().is_some_and(mentions_file_diffs) || inputs_mention_file_diffs {
		return true;
	}

	match step {
		CliStepDefinition::Command {
			command,
			dry_run_command,
			variables,
			..
		} => {
			mentions_file_diffs(command)
				|| dry_run_command.as_deref().is_some_and(mentions_file_diffs)
				|| variables.as_ref().is_some_and(|variables| {
					variables.keys().any(|value| mentions_file_diffs(value))
				})
		}
		_ => false,
	}
}

fn evaluate_cli_step_condition(
	condition: &str,
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<bool> {
	let trimmed = condition.trim();

	if trimmed.is_empty() {
		return Ok(false);
	}

	if let Some(result) = evaluate_fast_cli_step_condition(trimmed, context, step_inputs) {
		return Ok(result);
	}

	let condition_inputs = cli_step_condition_inputs(context, step_inputs);
	let include_config = trimmed.contains("config");
	let template_context = build_cli_template_context_inner(
		context,
		configuration,
		&condition_inputs,
		None,
		include_config,
	);

	if let Some(path) = parse_direct_template_reference(trimmed) {
		let Some(value) = lookup_template_value_in_map(&template_context, path) else {
			return Err(MonochangeError::Config(format!(
				"failed to evaluate `when` condition `{condition}`: unknown template path `{path}`"
			)));
		};

		return parse_template_as_boolean(value, condition);
	}

	let normalized = normalize_when_expression(trimmed);
	let jinja_context = minijinja::Value::from_serialize(&template_context);
	let rendered = render_jinja_template(&normalized, &jinja_context)?;
	parse_string_as_boolean(&rendered, condition)
}

fn cli_step_condition_inputs(
	context: &CliContext,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
	let mut inputs = context.inputs.clone();
	inputs.extend(step_inputs.clone());
	inputs
}

fn evaluate_fast_cli_step_condition(
	condition: &str,
	context: &CliContext,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> Option<bool> {
	let expression = trim_template_expression(condition)?;

	if expression.contains('(') || expression.contains(')') {
		return None;
	}

	let inputs = cli_step_condition_inputs(context, step_inputs);
	let mut saw_operand = false;

	for or_group in expression.split("||") {
		let mut group_value = true;

		for operand in or_group.split("&&") {
			saw_operand = true;

			if !group_value {
				break;
			}

			group_value = evaluate_fast_cli_condition_operand(operand, context, &inputs)?;
		}

		if group_value {
			return Some(true);
		}
	}

	if saw_operand { Some(false) } else { None }
}

fn trim_template_expression(condition: &str) -> Option<&str> {
	let trimmed = condition.trim();
	let inner = trimmed
		.strip_prefix("{{")
		.and_then(|value| value.strip_suffix("}}"))
		.unwrap_or(trimmed)
		.trim();

	if inner.is_empty() { None } else { Some(inner) }
}

fn evaluate_fast_cli_condition_operand(
	operand: &str,
	context: &CliContext,
	inputs: &BTreeMap<String, Vec<String>>,
) -> Option<bool> {
	let operand = operand.trim();

	if operand.is_empty() {
		return None;
	}

	if let Some(operand) = operand.strip_prefix('!') {
		return Some(!evaluate_fast_cli_condition_operand(
			operand, context, inputs,
		)?);
	}

	if let Some(operand) = operand.strip_prefix("not ") {
		return Some(!evaluate_fast_cli_condition_operand(
			operand, context, inputs,
		)?);
	}

	if let Some(name) = operand.strip_prefix("inputs.") {
		return parse_fast_condition_input(name, inputs);
	}

	evaluate_fast_changeset_count_comparison(operand, context)
}

fn parse_fast_condition_input(name: &str, inputs: &BTreeMap<String, Vec<String>>) -> Option<bool> {
	let values = inputs.get(name)?;

	match values.as_slice() {
		[] => Some(false),
		[value] => parse_string_as_boolean(value, name).ok(),
		_ => None,
	}
}

fn evaluate_fast_changeset_count_comparison(operand: &str, context: &CliContext) -> Option<bool> {
	let prepared = context.prepared_release.as_ref()?;
	let count = prepared.changeset_paths.len() as u64;

	for operator in [">=", "<=", "==", "!=", ">", "<"] {
		let Some((left, right)) = operand.split_once(operator) else {
			continue;
		};
		let variable = left.trim();

		if !matches!(variable, "number_of_changesets" | "changeset_count") {
			return None;
		}

		let expected = right.trim().parse::<u64>().ok()?;
		let matches = if operator == ">=" {
			count >= expected
		} else if operator == "<=" {
			count <= expected
		} else if operator == "==" {
			count == expected
		} else if operator == "!=" {
			count != expected
		} else if operator == ">" {
			count > expected
		} else {
			count < expected
		};

		return Some(matches);
	}

	None
}

fn parse_template_as_boolean(value: &serde_json::Value, condition: &str) -> MonochangeResult<bool> {
	match value {
		serde_json::Value::Bool(value) => Ok(*value),
		serde_json::Value::Number(value) => parse_string_as_boolean(&value.to_string(), condition),
		serde_json::Value::String(value) => parse_string_as_boolean(value, condition),
		serde_json::Value::Null => Ok(false),
		serde_json::Value::Array(values) => {
			match values.as_slice() {
				[value] => parse_template_as_boolean(value, condition),
				_ => {
					Err(MonochangeError::Config(format!(
						"`when` condition `{condition}` is not a scalar boolean value"
					)))
				}
			}
		}
		serde_json::Value::Object(_) => {
			Err(MonochangeError::Config(format!(
				"`when` condition `{condition}` is not a scalar boolean value"
			)))
		}
	}
}

pub(crate) fn normalize_when_expression(condition: &str) -> String {
	let expression = condition.replace("&&", " and ").replace("||", " or ");
	let mut normalized = String::with_capacity(expression.len());
	let mut chars = expression.chars().peekable();

	while let Some(ch) = chars.next() {
		if ch == '!' {
			if let Some('=') = chars.peek() {
				normalized.push('!');
				continue;
			}

			let previous_was_expression_boundary = normalized.chars().last().is_none_or(|prev| {
				prev.is_whitespace() || prev == '(' || prev == ',' || prev == '>' || prev == '<'
			});

			if previous_was_expression_boundary {
				normalized.push_str("not ");
			} else {
				normalized.push('!');
			}

			continue;
		}

		normalized.push(ch);
	}

	normalized
}

fn parse_string_as_boolean(value: &str, condition: &str) -> MonochangeResult<bool> {
	let value = value.trim().to_ascii_lowercase();

	if let Ok(number) = value.parse::<i64>() {
		return Ok(number != 0);
	}

	match value.as_str() {
		"true" => Ok(true),
		"false" | "0" | "" => Ok(false),
		other => {
			Err(MonochangeError::Config(format!(
				"`when` condition `{condition}` must be a boolean, got `{other}`"
			)))
		}
	}
}

#[derive(Clone, Copy)]
struct CommandStepOptions<'a> {
	command: &'a str,
	dry_run_command: Option<&'a str>,
	shell: &'a ShellConfig,
	step_id: Option<&'a str>,
	variables: Option<&'a BTreeMap<String, CommandVariable>>,
	step_inputs: &'a BTreeMap<String, Vec<String>>,
}

fn step_shows_progress(step: &CliStepDefinition) -> bool {
	step.show_progress().unwrap_or(true)
}

fn step_input_is_true(step_inputs: &BTreeMap<String, Vec<String>>, name: &str) -> bool {
	step_inputs
		.get(name)
		.and_then(|values| values.first())
		.is_some_and(|value| value == "true")
}

/// Whether a `Command` step ran its command or skipped it for a dry run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CommandStepOutcome {
	Ran,
	SkippedForDryRun,
}

fn run_cli_command_command(
	context: &mut CliContext,
	step: &CliStepDefinition,
	step_index: usize,
	progress: &mut ProgressReporter,
	show_progress: bool,
	options: CommandStepOptions<'_>,
) -> MonochangeResult<CommandStepOutcome> {
	let Some(command_to_run) = resolve_command_step_command(context, step, &options) else {
		return Ok(CommandStepOutcome::SkippedForDryRun);
	};
	let interpolated = interpolate_cli_command_command(
		context,
		command_to_run,
		options.variables,
		options.step_inputs,
	);
	let interactive = step_input_is_true(options.step_inputs, "interactive");
	let mut process_command = build_process_command(&context.root, options.shell, &interpolated)?;

	if show_progress && !interactive {
		progress.step_command(step_index, step, &render_command_for_error(&interpolated));
	}

	if interactive {
		// Let the command own the terminal: pause the spinner so it does
		// not animate over the command's own UI.
		progress.pause_spinner();
	}

	let streamed = progress.is_enabled() && show_progress && !interactive;
	let output = execute_process_command(
		&mut process_command,
		progress,
		show_progress && !interactive,
		interactive,
		step_index,
		step,
		&interpolated,
	)?;

	ensure_command_succeeded(&output, &interpolated, streamed)?;
	store_command_step_output(context, options.step_id, &output);
	log_command_step_output(context, &interpolated, &output);
	context.command_results.push(CommandStepResult {
		step: step.display_name().to_string(),
		id: options.step_id.map(ToString::to_string),
		command: render_command_for_error(&interpolated),
		status: "succeeded",
		exit_code: output.status.code(),
		stdout: String::from_utf8_lossy(&output.stdout).trim().to_string(),
		stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
	});

	Ok(CommandStepOutcome::Ran)
}

fn record_skipped_cli_step(
	context: &mut CliContext,
	step: &CliStepDefinition,
	step_index: usize,
	progress: &mut ProgressReporter,
	show_progress: bool,
) {
	if show_progress {
		let reason = step
			.when()
			.map(|condition| format!("when condition `{condition}` is false"));
		progress.step_skipped(step_index, step, step.when(), reason.as_deref());
	}

	let Some(condition) = step.when() else {
		return;
	};

	tracing::debug!(step = step.kind_name(), condition = %condition, "skipped CLI step");
	context.command_logs.push(format!(
		"skipped step `{}` because when condition `{condition}` is false",
		step.display_name()
	));
}

fn resolve_command_step_command<'a>(
	context: &mut CliContext,
	step: &CliStepDefinition,
	options: &CommandStepOptions<'a>,
) -> Option<&'a str> {
	if !context.dry_run {
		return Some(options.command);
	}

	if let Some(command) = options.dry_run_command {
		return Some(command);
	}

	let skipped = interpolate_cli_command_command(
		context,
		options.command,
		options.variables,
		options.step_inputs,
	);
	context
		.command_logs
		.push(format!("skipped command `{skipped}` (dry-run)"));
	context.command_results.push(CommandStepResult {
		step: step.display_name().to_string(),
		id: options.step_id.map(ToString::to_string),
		command: render_command_for_error(&skipped),
		status: "skipped",
		exit_code: None,
		stdout: String::new(),
		stderr: String::new(),
	});

	None
}

fn build_process_command(
	root: &Path,
	shell: &ShellConfig,
	interpolated: &str,
) -> MonochangeResult<ProcessCommand> {
	let mut process_command = if let Some(shell_binary) = shell.shell_binary() {
		let mut process_command = ProcessCommand::new(shell_binary);
		process_command.arg("-c").arg(interpolated);
		process_command
	} else {
		let parts = shlex::split(interpolated).ok_or_else(|| {
			MonochangeError::Config(format!("failed to parse command `{interpolated}`"))
		})?;
		let Some((program, args)) = parts.split_first() else {
			return Err(MonochangeError::Config(
				"command must not be empty".to_string(),
			));
		};
		let mut process_command = ProcessCommand::new(program);

		process_command.args(args);
		process_command
	};

	process_command.current_dir(root);

	Ok(process_command)
}

fn execute_process_command(
	process_command: &mut ProcessCommand,
	progress: &mut ProgressReporter,
	show_progress: bool,
	interactive: bool,
	step_index: usize,
	step: &CliStepDefinition,
	interpolated: &str,
) -> MonochangeResult<PreparedProcessOutput> {
	if interactive {
		// Let the command own the terminal: inherit stdio so it can read
		// input and render its own UI without spinner interference.
		let status = process_command.status().map_err(|error| {
			MonochangeError::Io(format!("failed to run command `{interpolated}`: {error}"))
		})?;
		return Ok(PreparedProcessOutput {
			status,
			stdout: Vec::new(),
			stderr: Vec::new(),
		});
	}

	if progress.is_enabled() && show_progress {
		return run_process_with_streaming(
			process_command,
			progress,
			step_index,
			step,
			interpolated,
		);
	}

	let output = process_command.output().map_err(|error| {
		MonochangeError::Io(format!("failed to run command `{interpolated}`: {error}"))
	})?;

	Ok(PreparedProcessOutput {
		status: output.status,
		stdout: output.stdout,
		stderr: output.stderr,
	})
}

fn ensure_command_succeeded(
	output: &PreparedProcessOutput,
	interpolated: &str,
	streamed: bool,
) -> MonochangeResult<()> {
	if output.status.success() {
		return Ok(());
	}

	let line_limit = streamed.then_some(STREAMED_FAILURE_OUTPUT_LINES);
	let details = render_process_failure_details(output, line_limit);
	let rendered_command = render_command_for_error(interpolated);

	Err(MonochangeError::Discovery(format!(
		"command `{rendered_command}` failed: {details}"
	)))
}

fn store_command_step_output(
	context: &mut CliContext,
	step_id: Option<&str>,
	output: &PreparedProcessOutput,
) {
	let Some(id) = step_id else {
		return;
	};

	let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
	let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
	context
		.step_outputs
		.insert(id.to_string(), CommandStepOutput { stdout, stderr });
}

fn log_command_step_output(
	context: &mut CliContext,
	interpolated: &str,
	output: &PreparedProcessOutput,
) {
	let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();

	if stdout.is_empty() {
		context.command_logs.push(format!("ran `{interpolated}`"));

		return;
	}

	context.command_logs.push(stdout);
}

struct PreparedProcessOutput {
	status: ExitStatus,
	stdout: Vec<u8>,
	stderr: Vec<u8>,
}

enum StreamEvent {
	Chunk(CommandStream, Vec<u8>),
	Closed(CommandStream),
}

fn run_process_with_streaming(
	process_command: &mut ProcessCommand,
	progress: &mut ProgressReporter,
	step_index: usize,
	step: &CliStepDefinition,
	interpolated: &str,
) -> MonochangeResult<PreparedProcessOutput> {
	process_command
		.stdin(Stdio::null())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped());
	let mut child = map_process_spawn_result(process_command.spawn(), interpolated)?;
	let stdout = take_process_stream(child.stdout.take(), "stdout", interpolated)?;
	let stderr = take_process_stream(child.stderr.take(), "stderr", interpolated)?;
	let (sender, receiver) = mpsc::channel();
	let stdout_handle = spawn_stream_reader(stdout, CommandStream::Stdout, sender.clone());
	let stderr_handle = spawn_stream_reader(stderr, CommandStream::Stderr, sender);
	let (stdout_buffer, stderr_buffer) = drain_stream_events(&receiver, progress, step_index, step);
	let status = map_process_wait_result(child.wait(), interpolated)?;
	let _ = stdout_handle.join();
	let _ = stderr_handle.join();
	Ok(PreparedProcessOutput {
		status,
		stdout: stdout_buffer,
		stderr: stderr_buffer,
	})
}

fn map_process_spawn_result(
	result: std::io::Result<std::process::Child>,
	interpolated: &str,
) -> MonochangeResult<std::process::Child> {
	result.map_err(|error| {
		MonochangeError::Io(format!("failed to run command `{interpolated}`: {error}"))
	})
}

fn take_process_stream<T>(
	stream: Option<T>,
	stream_name: &str,
	interpolated: &str,
) -> MonochangeResult<T> {
	stream.ok_or_else(|| {
		MonochangeError::Io(format!(
			"failed to capture {stream_name} for command `{interpolated}`"
		))
	})
}

fn drain_stream_events(
	receiver: &mpsc::Receiver<StreamEvent>,
	progress: &mut ProgressReporter,
	step_index: usize,
	step: &CliStepDefinition,
) -> (Vec<u8>, Vec<u8>) {
	drain_stream_events_with_heartbeat_timeout(
		receiver,
		progress,
		step_index,
		step,
		PROCESS_HEARTBEAT_INTERVAL,
	)
}

fn drain_stream_events_with_heartbeat_timeout(
	receiver: &mpsc::Receiver<StreamEvent>,
	progress: &mut ProgressReporter,
	step_index: usize,
	step: &CliStepDefinition,
	heartbeat_interval: Duration,
) -> (Vec<u8>, Vec<u8>) {
	let mut stdout_buffer = Vec::new();
	let mut stderr_buffer = Vec::new();
	let mut stdout_closed = false;
	let mut stderr_closed = false;
	let started_at = Instant::now();

	while !stdout_closed || !stderr_closed {
		match receiver.recv_timeout(heartbeat_interval) {
			Ok(StreamEvent::Chunk(stream, chunk)) => {
				match stream {
					CommandStream::Stdout => stdout_buffer.extend_from_slice(&chunk),
					CommandStream::Stderr => stderr_buffer.extend_from_slice(&chunk),
				}

				progress.log_command_output(
					step_index,
					step,
					stream,
					String::from_utf8_lossy(&chunk).as_ref(),
				);
			}
			Ok(StreamEvent::Closed(stream)) => {
				match stream {
					CommandStream::Stdout => stdout_closed = true,
					CommandStream::Stderr => stderr_closed = true,
				}
			}
			Err(mpsc::RecvTimeoutError::Timeout) => {
				progress.step_heartbeat(step_index, step, started_at.elapsed());
			}
			Err(mpsc::RecvTimeoutError::Disconnected) => break,
		}
	}

	(stdout_buffer, stderr_buffer)
}

fn map_process_wait_result(
	result: std::io::Result<ExitStatus>,
	interpolated: &str,
) -> MonochangeResult<ExitStatus> {
	result.map_err(|error| {
		MonochangeError::Io(format!(
			"failed to wait for command `{interpolated}`: {error}"
		))
	})
}

fn spawn_stream_reader(
	reader: impl Read + Send + 'static,
	stream: CommandStream,
	sender: mpsc::Sender<StreamEvent>,
) -> JoinHandle<()> {
	thread::spawn(move || {
		let mut reader = BufReader::new(reader);
		loop {
			let mut buffer = Vec::new();
			match reader.read_until(b'\n', &mut buffer) {
				Ok(0) | Err(_) => break,
				Ok(_) => {
					let _ = sender.send(StreamEvent::Chunk(stream, buffer));
				}
			}
		}

		let _ = sender.send(StreamEvent::Closed(stream));
	})
}

/// Describe a failed command's exit status and captured output.
///
/// When the output already streamed live under the step, `line_limit` keeps
/// only the last lines of each stream: enough to explain the failure in the
/// final diagnostic without printing a long build log a second time.
fn render_process_failure_details(
	output: &PreparedProcessOutput,
	line_limit: Option<usize>,
) -> String {
	let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
	let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
	let stdout = tail_process_output("stdout", &stdout, line_limit);
	let stderr = tail_process_output("stderr", &stderr, line_limit);

	match (stdout, stderr) {
		(None, None) => output.status.to_string(),
		(Some(stdout), None) => format!("{}\n{stdout}", output.status),
		(None, Some(stderr)) => format!("{}\n{stderr}", output.status),
		(Some(stdout), Some(stderr)) => format!("{}\n{stdout}\n\n{stderr}", output.status),
	}
}

fn tail_process_output(label: &str, text: &str, line_limit: Option<usize>) -> Option<String> {
	if text.is_empty() {
		return None;
	}

	let mut lines = text.lines().collect::<Vec<_>>();
	let Some(limit) = line_limit.filter(|limit| lines.len() > *limit) else {
		return Some(format!("{label}:\n{text}"));
	};
	let tail = lines.split_off(lines.len() - limit).join("\n");
	let total = lines.len() + limit;
	Some(format!(
		"{label} (last {limit} of {total} lines, full output above):\n{tail}"
	))
}

fn render_command_for_error(command: &str) -> String {
	command
		.replace('\r', "\\r")
		.replace('\n', "\\n")
		.replace('\t', "\\t")
}

fn cli_inputs_template_value(
	inputs: &BTreeMap<String, Vec<String>>,
) -> serde_json::Map<String, serde_json::Value> {
	inputs
		.iter()
		.map(|(input_name, input_values)| {
			(input_name.clone(), cli_input_template_value(input_values))
		})
		.collect()
}

fn cli_input_template_value(input_values: &[String]) -> serde_json::Value {
	if input_values.len() == 1 {
		let value = input_values.first().map_or("", String::as_str);

		if value == "true" || value == "false" {
			return serde_json::Value::Bool(value == "true");
		}

		return serde_json::Value::String(value.to_string());
	}

	if input_values.is_empty() {
		return serde_json::Value::Bool(false);
	}

	serde_json::Value::Array(
		input_values
			.iter()
			.cloned()
			.map(serde_json::Value::String)
			.collect(),
	)
}

fn ensure_template_context_config(
	template_context: &mut serde_json::Map<String, serde_json::Value>,
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
) {
	if template_context.contains_key("config") {
		return;
	}
	if let Some(configuration) = configuration {
		template_context.insert(
			"config".to_string(),
			serde_json::to_value(configuration).unwrap_or(serde_json::Value::Null),
		);
	} else if let Ok(configuration) = load_workspace_configuration(&context.root) {
		template_context.insert(
			"config".to_string(),
			serde_json::to_value(configuration).unwrap_or(serde_json::Value::Null),
		);
	}
}

pub(crate) fn build_cli_template_context_inner(
	context: &CliContext,
	configuration: Option<&monochange_core::WorkspaceConfiguration>,
	inputs: &BTreeMap<String, Vec<String>>,
	variables: Option<&BTreeMap<String, CommandVariable>>,
	include_config: bool,
) -> serde_json::Map<String, serde_json::Value> {
	let mut template_context = serde_json::Map::new();

	let project_root = context
		.root
		.canonicalize()
		.unwrap_or_else(|_| context.root.clone())
		.display()
		.to_string();
	template_context.insert(
		"project_root".to_string(),
		serde_json::Value::String(project_root),
	);
	template_context.insert(
		"config_path".to_string(),
		serde_json::Value::String(
			monochange_config::config_path(&context.root)
				.display()
				.to_string(),
		),
	);

	if include_config {
		ensure_template_context_config(&mut template_context, context, configuration);
	}

	template_context.insert(
		"version".to_string(),
		serde_json::Value::String(cli_command_variable_value(
			context,
			CommandVariable::Version,
		)),
	);
	template_context.insert(
		"group_version".to_string(),
		serde_json::Value::String(cli_command_variable_value(
			context,
			CommandVariable::GroupVersion,
		)),
	);
	template_context.insert(
		"released_packages".to_string(),
		serde_json::Value::String(cli_command_variable_value(
			context,
			CommandVariable::ReleasedPackages,
		)),
	);
	template_context.insert(
		"changed_files".to_string(),
		serde_json::Value::String(cli_command_variable_value(
			context,
			CommandVariable::ChangedFiles,
		)),
	);
	template_context.insert(
		"changesets".to_string(),
		serde_json::Value::String(cli_command_variable_value(
			context,
			CommandVariable::Changesets,
		)),
	);
	let effective_cohort = context
		.active_cohort
		.as_ref()
		.map(|cohort| cohort.id().to_string())
		.or_else(|| {
			inputs
				.get("cohort")
				.and_then(|values| values.first())
				.map(|value| value.trim().to_string())
				.filter(|value| !value.is_empty())
		})
		.unwrap_or_else(|| monochange_core::cohort::DEFAULT_COHORT_ID.to_string());
	template_context.insert(
		"cohort".to_string(),
		serde_json::Value::String(effective_cohort),
	);

	if let Some(prepared) = &context.prepared_release {
		template_context.insert(
			"released_packages_list".to_string(),
			serde_json::Value::Array(
				prepared
					.released_packages
					.iter()
					.cloned()
					.map(serde_json::Value::String)
					.collect(),
			),
		);
		let number_of_changesets = serde_json::Value::Number(serde_json::Number::from(
			prepared.changeset_paths.len() as u64,
		));
		template_context.insert(
			"number_of_changesets".to_string(),
			number_of_changesets.clone(),
		);
		template_context.insert("changeset_count".to_string(), number_of_changesets);
	}

	template_context.insert("release".to_string(), build_release_template_value(context));

	if let Some(path) = &context.release_manifest_path {
		let mut manifest_map = serde_json::Map::new();
		manifest_map.insert(
			"path".to_string(),
			serde_json::Value::String(path.display().to_string()),
		);
		template_context.insert(
			"manifest".to_string(),
			serde_json::Value::Object(manifest_map),
		);
	}

	if let Some(evaluation) = &context.changeset_policy_evaluation {
		let mut affected_map = serde_json::Map::new();
		affected_map.insert(
			"status".to_string(),
			serde_json::Value::String(evaluation.status.to_string()),
		);
		affected_map.insert(
			"summary".to_string(),
			serde_json::Value::String(evaluation.summary.clone()),
		);
		template_context.insert(
			"affected".to_string(),
			serde_json::Value::Object(affected_map),
		);
	}

	if let Some(report) = &context.retarget_report {
		template_context.insert(
			"retarget".to_string(),
			build_retarget_template_value(report),
		);
	}

	if let Some(report) = &context.sync_report
		&& let Ok(value) = serde_json::to_value(report)
	{
		template_context.insert("sync".to_string(), value);
	}

	if let Some(report) = &context.release_commit_report {
		template_context.insert(
			"release_commit".to_string(),
			build_release_commit_template_value(report),
		);
	}

	if let Some(report) = &context.package_publish_report {
		template_context.insert(
			"publish".to_string(),
			build_package_publish_template_value(report, context.rate_limit_report.as_ref()),
		);
	} else if let Some(report) = &context.rate_limit_report {
		template_context.insert(
			"publish_rate_limits".to_string(),
			serde_json::to_value(report).unwrap_or(serde_json::Value::Null),
		);
	}

	if !context.step_outputs.is_empty() {
		let mut steps_map = serde_json::Map::new();

		for (id, output) in &context.step_outputs {
			let mut output_map = serde_json::Map::new();
			output_map.insert(
				"stdout".to_string(),
				serde_json::Value::String(output.stdout.clone()),
			);
			output_map.insert(
				"stderr".to_string(),
				serde_json::Value::String(output.stderr.clone()),
			);
			steps_map.insert(id.clone(), serde_json::Value::Object(output_map));
		}

		template_context.insert("steps".to_string(), serde_json::Value::Object(steps_map));
	}

	let input_context = cli_inputs_template_value(inputs);
	template_context.insert(
		"inputs".to_string(),
		serde_json::Value::Object(input_context),
	);

	if let Some(variables) = variables {
		for (needle, variable) in variables {
			template_context.insert(
				needle.clone(),
				serde_json::Value::String(cli_command_variable_value(context, *variable)),
			);
		}
	}

	template_context
}

fn build_release_template_value(context: &CliContext) -> serde_json::Value {
	let Some(prepared) = &context.prepared_release else {
		return serde_json::Value::Null;
	};

	let mut release_map = serde_json::Map::new();
	release_map.insert(
		"version".to_string(),
		prepared
			.version
			.as_deref()
			.map_or(serde_json::Value::Null, |v| {
				serde_json::Value::String(v.to_string())
			}),
	);
	release_map.insert(
		"group_version".to_string(),
		prepared
			.group_version
			.as_deref()
			.map_or(serde_json::Value::Null, |v| {
				serde_json::Value::String(v.to_string())
			}),
	);
	release_map.insert(
		"dry_run".to_string(),
		serde_json::Value::Bool(prepared.dry_run),
	);
	release_map.insert(
		"released_packages".to_string(),
		serde_json::Value::Array(
			prepared
				.released_packages
				.iter()
				.cloned()
				.map(serde_json::Value::String)
				.collect(),
		),
	);
	release_map.insert(
		"changed_files".to_string(),
		serde_json::Value::Array(
			prepared
				.changed_files
				.iter()
				.map(|p| serde_json::Value::String(p.display().to_string()))
				.collect(),
		),
	);
	release_map.insert(
		"updated_changelogs".to_string(),
		serde_json::Value::Array(
			prepared
				.updated_changelogs
				.iter()
				.map(|p| serde_json::Value::String(p.display().to_string()))
				.collect(),
		),
	);
	release_map.insert(
		"deleted_changesets".to_string(),
		serde_json::Value::Array(
			prepared
				.deleted_changesets
				.iter()
				.map(|p| serde_json::Value::String(p.display().to_string()))
				.collect(),
		),
	);

	release_map.insert(
		"changeset_paths".to_string(),
		serde_json::Value::Array(
			prepared
				.changeset_paths
				.iter()
				.map(|p| serde_json::Value::String(p.display().to_string()))
				.collect(),
		),
	);
	let file_diffs = context
		.prepared_file_diffs
		.iter()
		.map(|file_diff| {
			serde_json::json!({
				"path": file_diff.path,
				"diff": file_diff.diff,
			})
		})
		.collect();
	release_map.insert(
		"file_diffs".to_string(),
		serde_json::Value::Array(file_diffs),
	);

	let targets: Vec<serde_json::Value> = prepared
		.release_targets
		.iter()
		.map(|target| {
			let mut target_map = serde_json::Map::new();
			target_map.insert(
				"id".to_string(),
				serde_json::Value::String(target.id.clone()),
			);
			target_map.insert(
				"version".to_string(),
				serde_json::Value::String(target.tag_name.clone()),
			);
			target_map.insert(
				"kind".to_string(),
				serde_json::Value::String(target.kind.to_string()),
			);
			target_map.insert("tag".to_string(), serde_json::Value::Bool(target.tag));
			serde_json::Value::Object(target_map)
		})
		.collect();
	release_map.insert("targets".to_string(), serde_json::Value::Array(targets));

	// The streams and named outputs this release rendered, so Command steps
	// can gate on audience rather than parsing changelog paths. A release that
	// owes an on-chain upgrade, a store submission, or an OTA patch is the
	// release that rendered the matching stream.
	let mut streams: Vec<&str> = prepared
		.changelogs
		.iter()
		.map(|changelog| changelog.stream.as_str())
		.collect();
	streams.sort_unstable();
	streams.dedup();
	release_map.insert(
		"streams".to_string(),
		serde_json::Value::Array(
			streams
				.into_iter()
				.map(|stream| serde_json::Value::String(stream.to_string()))
				.collect(),
		),
	);
	let mut outputs: Vec<&str> = prepared
		.changelogs
		.iter()
		.map(|changelog| changelog.output.as_str())
		.collect();
	outputs.sort_unstable();
	outputs.dedup();
	release_map.insert(
		"outputs".to_string(),
		serde_json::Value::Array(
			outputs
				.into_iter()
				.map(|output| serde_json::Value::String(output.to_string()))
				.collect(),
		),
	);

	serde_json::Value::Object(release_map)
}

fn build_retarget_template_value(report: &RetargetReleaseReport) -> serde_json::Value {
	serde_json::to_value(report).unwrap_or(serde_json::Value::Null)
}

fn build_release_commit_template_value(report: &CommitReleaseReport) -> serde_json::Value {
	serde_json::to_value(report).unwrap_or(serde_json::Value::Null)
}

fn build_package_publish_template_value(
	report: &package_publish::PackagePublishReport,
	rate_limit_report: Option<&monochange_core::PublishRateLimitReport>,
) -> serde_json::Value {
	let mut value = serde_json::to_value(report).unwrap_or(serde_json::Value::Null);

	if let Some(object) = value.as_object_mut() {
		object.insert(
			"summary".to_string(),
			serde_json::to_value(report.summary()).unwrap_or(serde_json::Value::Null),
		);

		if let Some(rate_limit_report) = rate_limit_report {
			object.insert(
				"rate_limits".to_string(),
				serde_json::to_value(rate_limit_report).unwrap_or(serde_json::Value::Null),
			);
		}
	}

	value
}

fn render_publish_command_json(
	format: OutputFormat,
	package_publish: Option<&package_publish::PackagePublishReport>,
	rate_limit_report: Option<&monochange_core::PublishRateLimitReport>,
	cohort: Option<&str>,
) -> MonochangeResult<String> {
	let mut value = serde_json::json!({
		"package_publish": package_publish.map(|report| {
			serde_json::json!({
				"mode": report.mode,
				"dry_run": report.dry_run,
				"summary": report.summary(),
				"packages": report.packages,
			})
		}),
		"publish_rate_limits": rate_limit_report,
	});

	insert_cohort(&mut value, cohort);
	format.render_json_value(&value, "combined publish output")
}

/// Name the released cohort in publication output. The default cohort is
/// omitted, so output without release cohorts is unchanged.
fn insert_cohort(value: &mut serde_json::Value, cohort: Option<&str>) {
	if let Some(cohort) = cohort
		&& let Some(object) = value.as_object_mut()
	{
		object.insert("cohort".to_string(), cohort.into());
	}
}

fn requested_ci_renderer(inputs: &BTreeMap<String, Vec<String>>) -> MonochangeResult<Option<&str>> {
	match inputs
		.get("ci")
		.and_then(|values| values.first())
		.map(String::as_str)
	{
		None => Ok(None),
		Some("github-actions") => Ok(Some("github-actions")),
		Some("gitlab-ci") => Ok(Some("gitlab-ci")),
		Some(other) => {
			Err(MonochangeError::Config(format!(
				"unsupported publish CI renderer `{other}`"
			)))
		}
	}
}

fn render_publish_rate_limit_ci_snippet(
	report: &monochange_core::PublishRateLimitReport,
	renderer: &str,
) -> MonochangeResult<String> {
	match renderer {
		"github-actions" => Ok(render_github_actions_publish_batches(report)),
		"gitlab-ci" => Ok(render_gitlab_ci_publish_batches(report)),
		other => {
			Err(MonochangeError::Config(format!(
				"unsupported publish CI renderer `{other}`"
			)))
		}
	}
}

fn render_github_actions_publish_batches(
	report: &monochange_core::PublishRateLimitReport,
) -> String {
	let mut lines = vec![
		"jobs:".to_string(),
		"  publish_batches:".to_string(),
		"    runs-on: ubuntu-latest".to_string(),
		"    strategy:".to_string(),
		"      fail-fast: false".to_string(),
		"      matrix:".to_string(),
		"        include:".to_string(),
	];

	for batch in &report.batches {
		lines.push(format!("          - registry: {}", batch.registry));
		lines.push(format!("            batch: {}", batch.batch_index));
		lines.push(format!(
			"            total_batches: {}",
			batch.total_batches
		));
		let packages = batch
			.packages
			.iter()
			.map(|package| format!("--package {package}"))
			.collect::<Vec<_>>()
			.join(" ");
		lines.push(format!("            packages: \"{packages}\""));

		if let Some(wait_seconds) = batch.recommended_wait_seconds {
			lines.push(format!("            wait_seconds: {wait_seconds}"));
		} else {
			lines.push("            wait_seconds: 0".to_string());
		}
	}

	lines.extend([
		"    steps:".to_string(),
		"      - name: publish planned batch".to_string(),
		"        run: |".to_string(),
		"          # For batches after the first, trigger a later workflow run instead of sleeping in CI.".to_string(),
		"          monochange publish packages ${{ matrix.packages }} --format json".to_string(),
	]);
	lines.join("\n")
}

fn render_gitlab_ci_publish_batches(report: &monochange_core::PublishRateLimitReport) -> String {
	let mut lines = vec![
		"publish_batches:".to_string(),
		"  stage: publish".to_string(),
		"  parallel:".to_string(),
		"    matrix:".to_string(),
	];

	for batch in &report.batches {
		let packages = batch
			.packages
			.iter()
			.map(|package| format!("--package {package}"))
			.collect::<Vec<_>>()
			.join(" ");
		lines.push("      -".to_string());
		lines.push(format!("        REGISTRY: \"{}\"", batch.registry));
		lines.push(format!("        BATCH: \"{}\"", batch.batch_index));
		lines.push(format!(
			"        TOTAL_BATCHES: \"{}\"",
			batch.total_batches
		));
		lines.push(format!("        PACKAGES: \"{packages}\""));

		lines.push(format!(
			"        WAIT_SECONDS: \"{}\"",
			batch.recommended_wait_seconds.unwrap_or_default()
		));
	}

	lines.extend([
		"  script:".to_string(),
		"    - '# For batches after the first, run a later pipeline instead of sleeping inside CI.'".to_string(),
		"    - monochange publish packages $PACKAGES --format json".to_string(),
	]);
	lines.join("\n")
}

fn selected_package_ids(inputs: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
	inputs
		.get("package")
		.into_iter()
		.flatten()
		.map(ToString::to_string)
		.collect()
}

fn selected_group_ids(inputs: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
	inputs
		.get("group")
		.into_iter()
		.flatten()
		.map(ToString::to_string)
		.collect()
}

fn selected_ecosystem_ids(
	inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<BTreeSet<Ecosystem>> {
	let ecosystems = inputs.get("ecosystem").into_iter().flatten();
	let mut result = BTreeSet::new();

	for value in ecosystems {
		result.insert(parse_ecosystem_input(value)?);
	}

	Ok(result)
}

fn parse_ecosystem_input(input: &str) -> MonochangeResult<Ecosystem> {
	match input.to_lowercase().as_str() {
		"cargo" => Ok(Ecosystem::Cargo),
		"npm" => Ok(Ecosystem::Npm),
		"deno" => Ok(Ecosystem::Deno),
		"dart" | "flutter" => Ok(Ecosystem::Dart),
		"python" => Ok(Ecosystem::Python),
		"go" => Ok(Ecosystem::Go),
		"swift" => Ok(Ecosystem::Swift),
		"cocoapods" => Ok(Ecosystem::CocoaPods),
		"gradle" => Ok(Ecosystem::Gradle),
		_ => {
			Err(MonochangeError::Config(format!(
				"unknown ecosystem `{input}`; expected one of: cargo, npm, deno, dart, flutter, python, go, swift, cocoapods, gradle"
			)))
		}
	}
}

fn boolean_step_input(step_inputs: &BTreeMap<String, Vec<String>>, name: &str) -> bool {
	step_inputs
		.get(name)
		.is_some_and(|values| values.iter().any(|value| value == "true"))
}

fn publish_packages_from_ref(inputs: &BTreeMap<String, Vec<String>>) -> String {
	string_step_input(inputs, "from").unwrap_or_else(|| "HEAD".to_string())
}

fn optional_publish_plan_readiness_artifact_path(
	inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<Option<PathBuf>> {
	optional_path_input(inputs, "readiness", "PlanPublishRateLimits")
}

fn optional_publish_resume_artifact_path(
	inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<Option<PathBuf>> {
	optional_path_input(inputs, "resume", "PublishPackages")
}

fn optional_publish_output_artifact_path(
	inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<Option<PathBuf>> {
	optional_path_input(inputs, "output", "PublishPackages")
}

fn optional_path_input(
	inputs: &BTreeMap<String, Vec<String>>,
	name: &str,
	step_name: &str,
) -> MonochangeResult<Option<PathBuf>> {
	let Some(path) = inputs.get(name).and_then(|values| values.first()) else {
		return Ok(None);
	};

	let trimmed = path.trim();

	if trimmed.is_empty() {
		let message = match name {
			"readiness" => "`--readiness <PATH>` must not be blank; run `monochange publish readiness --from HEAD --output <PATH>` first".to_string(),
			_ => format!("`{step_name}` received a blank `{name}` path"),
		};

		return Err(MonochangeError::Config(message));
	}

	Ok(Some(PathBuf::from(trimmed)))
}

/// Return the packages to plan, where an empty set means every package, or
/// `None` when the readiness artifact leaves nothing to plan.
async fn publish_rate_limit_selected_package_ids(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	inputs: &BTreeMap<String, Vec<String>>,
	mode: publish_rate_limits::PublishRateLimitMode,
) -> MonochangeResult<Option<BTreeSet<String>>> {
	let selected_packages = selected_package_ids(inputs);
	let Some(readiness_path) = optional_publish_plan_readiness_artifact_path(inputs)? else {
		return Ok(Some(selected_packages));
	};

	if mode != publish_rate_limits::PublishRateLimitMode::Publish {
		return Err(MonochangeError::Config(
			"`--readiness <PATH>` is only supported for publish rate-limit plans".to_string(),
		));
	}

	publish_readiness::publish_plan_package_filter_from_readiness_artifact(
		root,
		loaded,
		prepared_release,
		&selected_packages,
		&readiness_path,
	)
	.await
}

fn publish_rate_limit_mode_from_inputs(
	inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<publish_rate_limits::PublishRateLimitMode> {
	match inputs
		.get("mode")
		.and_then(|values| values.first())
		.map_or("publish", String::as_str)
	{
		"publish" => Ok(publish_rate_limits::PublishRateLimitMode::Publish),
		"placeholder" => Ok(publish_rate_limits::PublishRateLimitMode::Placeholder),
		other => {
			Err(MonochangeError::Config(format!(
				"unsupported publish plan mode `{other}`"
			)))
		}
	}
}

pub(crate) fn parse_boolean_step_input(
	inputs: &BTreeMap<String, Vec<String>>,
	name: &str,
) -> MonochangeResult<Option<bool>> {
	inputs
		.get(name)
		.and_then(|values| values.first())
		.map(|value| {
			match value.as_str() {
				"true" => Ok(true),
				"false" => Ok(false),
				other => {
					Err(MonochangeError::Config(format!(
						"invalid boolean value `{other}` for `{name}`"
					)))
				}
			}
		})
		.transpose()
}

/// Read the first string value of a step input, when it was provided.
/// Resolve the backend of a `CommitRelease` or `OpenReleaseRequest` step.
///
/// An explicit step input wins, then `MONOCHANGE_RELEASE_BACKEND`, then the
/// step definition. The environment variable lets a workflow move every
/// release step to the hosted backend without editing `monochange.toml`.
fn resolve_release_backend(
	inputs: &BTreeMap<String, Vec<String>>,
	name: &str,
	default: ReleaseBackend,
) -> MonochangeResult<ReleaseBackend> {
	select_release_backend(
		string_step_input(inputs, name).as_deref(),
		std::env::var("MONOCHANGE_RELEASE_BACKEND").ok().as_deref(),
		default,
	)
}

/// Pick a release backend from the step input, the environment override,
/// and the configured default, in that order.
pub(crate) fn select_release_backend(
	input: Option<&str>,
	environment: Option<&str>,
	default: ReleaseBackend,
) -> MonochangeResult<ReleaseBackend> {
	if let Some(backend) = input.and_then(|value| value.parse::<ReleaseBackend>().ok()) {
		return Ok(backend);
	}

	match environment.map(str::trim) {
		Some(value) if !value.is_empty() => {
			value.parse::<ReleaseBackend>().map_err(|error| {
				MonochangeError::Config(format!("MONOCHANGE_RELEASE_BACKEND: {error}"))
			})
		}
		_ => Ok(default),
	}
}

pub(crate) fn string_step_input(
	inputs: &BTreeMap<String, Vec<String>>,
	name: &str,
) -> Option<String> {
	inputs.get(name).and_then(|values| values.first()).cloned()
}

pub(crate) fn inferred_retarget_source_configuration(
	configured_source: Option<&SourceConfiguration>,
	discovery: &ReleaseRecordDiscovery,
	sync_provider: bool,
) -> Option<SourceConfiguration> {
	if let Some(source) = configured_source {
		return Some(source.clone());
	}

	if !sync_provider {
		return None;
	}

	let provider = discovery.record.provider.as_ref()?;
	Some(SourceConfiguration {
		provider: provider.kind,
		owner: provider.owner.clone(),
		repo: provider.repo.clone(),
		host: provider.host.clone(),
		api_url: None,
		releases: monochange_core::ProviderReleaseSettings::default(),
		pull_requests: monochange_core::ProviderMergeRequestSettings::default(),
	})
}

pub(crate) fn build_retarget_release_report(
	from: &str,
	target: &str,
	discovery: &ReleaseRecordDiscovery,
	is_descendant: bool,
	result: &RetargetResult,
) -> RetargetReleaseReport {
	RetargetReleaseReport {
		from: from.to_string(),
		target: target.to_string(),
		resolved_from_commit: discovery.resolved_commit.clone(),
		record_commit: result.record_commit.clone(),
		target_commit: result.target_commit.clone(),
		distance: discovery.distance,
		is_descendant,
		force: result.force,
		dry_run: result.dry_run,
		sync_provider: result.sync_provider,
		tags: result
			.git_tag_results
			.iter()
			.map(|tag_result| tag_result.tag_name.clone())
			.collect(),
		git_tag_results: result.git_tag_results.clone(),
		provider_results: result.provider_results.clone(),

		status: if result.dry_run {
			"dry_run".to_string()
		} else {
			"completed".to_string()
		},
	}
}

fn render_package_publish_report(
	text: &mut TextReport,
	report: &package_publish::PackagePublishReport,
	show_all_packages: bool,
) {
	let summary = report.summary();

	if show_all_packages && summary.total() > 0 {
		text.section("Details", Some(report.packages.len()));
		text.list(
			report.packages.iter().map(package_publish_detail_item),
			usize::MAX,
		);
	}

	// Failures and blocked packages sit closest to the summary because they
	// are the rows a reader has to act on.
	for (status, title) in [
		(
			package_publish::PackagePublishStatus::Planned,
			"Would publish",
		),
		(
			package_publish::PackagePublishStatus::Published,
			"Published",
		),
		(
			package_publish::PackagePublishStatus::Staged,
			"Staged awaiting approval",
		),
		(package_publish::PackagePublishStatus::Blocked, "Blocked"),
		(package_publish::PackagePublishStatus::Failed, "Failed"),
	] {
		render_publish_status_section(text, report, status, title);
	}

	render_deferred_publish_section(text, report);
	render_publish_status_section(
		text,
		report,
		package_publish::PackagePublishStatus::SkippedOutOfScope,
		"Out of scope for this ref",
	);

	if summary.staged > 0 {
		text.paragraph(
			"Approve staged packages with `npm stage list`, then `npm stage approve <stage-id>`.",
			Tone::Plain,
		);
	}

	let (outcome, line) = package_publish_outcome_line(report, summary);
	text.summary(
		outcome,
		&line,
		&package_publish_summary_details(report, summary),
	);
}

/// One package of `--show-all` publish details, with its facts on the
/// lines under the package.
fn package_publish_detail_item(package: &package_publish::PackagePublishOutcome) -> String {
	let mut lines = vec![
		format!(
			"{} {} via {} — {}",
			package.package,
			package.version,
			package.registry,
			package_publish_status_label(package.status),
		),
		format!("ecosystem: {}", package.ecosystem),
		format!("placeholder: {}", yes_no(package.placeholder)),
		format!("publish: {}", package.message),
	];

	if let Some(tag_run) = &package.deferred_to {
		lines.push(format!(
			"release tag: {} ({})",
			tag_run.tag, tag_run.git_ref
		));

		if let Some(command) = &tag_run.command {
			lines.push(format!("publish from tag: {command}"));
		}
	}

	append_package_publish_command_output_lines(&mut lines, package, "");
	lines.push(format!(
		"trusted publishing: {}",
		trusted_publishing_status_label(package.trusted_publishing.status)
	));
	lines.push(format!(
		"trust message: {}",
		package.trusted_publishing.message
	));

	if let Some(repository) = &package.trusted_publishing.repository {
		lines.push(format!("repository: {repository}"));
	}

	if let Some(workflow) = &package.trusted_publishing.workflow {
		lines.push(format!("workflow: {workflow}"));
	}

	if let Some(environment) = &package.trusted_publishing.environment {
		lines.push(format!("environment: {environment}"));
	}

	if let Some(setup_url) = &package.trusted_publishing.setup_url {
		lines.push(format!("setup: {setup_url}"));
		lines.push("next: open the setup URL, configure trusted publishing for this package, then rerun `monochange publish packages`".to_string());
	}

	lines.join("\n")
}

fn render_publish_status_section(
	text: &mut TextReport,
	report: &package_publish::PackagePublishReport,
	status: package_publish::PackagePublishStatus,
	title: &str,
) {
	let packages = report
		.packages
		.iter()
		.filter(|package| package.status == status)
		.collect::<Vec<_>>();

	if packages.is_empty() {
		return;
	}

	// Problems and out-of-scope packages need their message: it says what
	// went wrong, or which run publishes the package.
	let message_tone = match status {
		package_publish::PackagePublishStatus::Blocked
		| package_publish::PackagePublishStatus::Failed => Some(Tone::Error),
		package_publish::PackagePublishStatus::SkippedOutOfScope => Some(Tone::Muted),
		_ => None,
	};
	text.section(title, Some(packages.len()));
	let rows = packages
		.iter()
		.map(|package| {
			let mut row = vec![
				TableCell::new(&package.package, Tone::Heading),
				TableCell::new(&package.version, Tone::Value),
				TableCell::new(&package.registry, Tone::Muted),
			];

			if let Some(tone) = message_tone {
				row.push(TableCell::new(&package.message, tone));
			}

			row
		})
		.collect::<Vec<_>>();
	text.table(&rows);
}

/// Packages left for a run on their own release tag, with the tag each one
/// publishes from and the command that starts that run.
fn render_deferred_publish_section(
	text: &mut TextReport,
	report: &package_publish::PackagePublishReport,
) {
	let deferred = deferred_publish_runs(report);

	if deferred.is_empty() {
		return;
	}

	text.section("Deferred to release tags", Some(deferred.len()));
	let rows = deferred
		.iter()
		.map(|(package, tag_run)| {
			vec![
				TableCell::new(&package.package, Tone::Heading),
				TableCell::new(&package.version, Tone::Value),
				TableCell::new(&package.registry, Tone::Muted),
				TableCell::new(&tag_run.tag, Tone::Value),
			]
		})
		.collect::<Vec<_>>();
	text.table(&rows);

	for (package, tag_run) in deferred
		.iter()
		.filter(|(_, tag_run)| deferral_needs_workflow_change(tag_run) || tag_run.command.is_none())
	{
		let tone = if deferral_needs_workflow_change(tag_run) {
			Tone::Warning
		} else {
			Tone::Plain
		};
		text.paragraph(&package.message, tone);
	}

	let commands = deferred
		.iter()
		.filter_map(|(_, tag_run)| tag_run.command.clone())
		.collect::<Vec<_>>();

	if !commands.is_empty() {
		text.paragraph(
			"The registry only accepts these packages from a `push` or `workflow_dispatch` run on their release tag. Publish each one from its tag:",
			Tone::Plain,
		);
		text.list(commands, usize::MAX);
	}
}

/// Whether the run that deferred a package can never publish it from its tag
/// until the workflow changes, so the report shows what to change.
fn deferral_needs_workflow_change(deferral: &monochange_publish::PublishDeferral) -> bool {
	matches!(
		deferral.reason,
		monochange_publish::PublishDeferralReason::WrongEvent
			| monochange_publish::PublishDeferralReason::UnknownRef
	)
}

fn deferred_publish_runs(
	report: &package_publish::PackagePublishReport,
) -> Vec<(
	&package_publish::PackagePublishOutcome,
	&monochange_publish::PublishDeferral,
)> {
	report
		.packages
		.iter()
		.filter(|package| package.status == package_publish::PackagePublishStatus::DeferredToTag)
		.filter_map(|package| {
			package
				.deferred_to
				.as_ref()
				.map(|tag_run| (package, tag_run))
		})
		.collect()
}

/// Counts the summary line adds after its outcome, such as `16 already
/// published`.
fn package_publish_summary_details(
	report: &package_publish::PackagePublishReport,
	summary: package_publish::PackagePublishSummary,
) -> Vec<String> {
	let mut details = Vec::new();

	if summary.total() == 0 {
		return details;
	}

	if summary.already_exists > 0 {
		details.push(format!("{} already published", summary.already_exists));
	}

	if summary.blocked > 0 && (summary.failed > 0 || summary.planned > 0 || summary.published > 0) {
		details.push(format!("{} blocked", summary.blocked));
	}

	if summary.not_attempted > 0 {
		details.push(format!("{} not attempted", summary.not_attempted));
	}

	if summary.deferred > 0 {
		details.push(format!("{} deferred to release tags", summary.deferred));
	}

	if summary.out_of_scope > 0 {
		details.push(format!(
			"{} out of scope for this ref",
			summary.out_of_scope
		));
	}

	if report.dry_run {
		details.push("dry-run, no changes were made".to_string());
	}

	details
}

fn package_publish_outcome_line(
	report: &package_publish::PackagePublishReport,
	summary: package_publish::PackagePublishSummary,
) -> (Outcome, String) {
	let (outcome, line) = package_publish_run_outcome_line(report, summary);
	// A deferral that no run of this workflow can pick up leaves the package
	// unpublished until someone changes the workflow, so the run warns even
	// when everything else published.
	let stranded = deferred_publish_runs(report)
		.into_iter()
		.filter(|(_, tag_run)| deferral_needs_workflow_change(tag_run))
		.count();

	if stranded == 0 || outcome == Outcome::Failure {
		return (outcome, line);
	}

	(
		Outcome::Warning,
		format!(
			"{line}; {} left unpublished, and no run publishes {} until the workflow's trigger or `GITHUB_REF` is fixed",
			publish_package_count(report.mode, stranded),
			if stranded == 1 { "it" } else { "them" }
		),
	)
}

fn package_publish_run_outcome_line(
	report: &package_publish::PackagePublishReport,
	summary: package_publish::PackagePublishSummary,
) -> (Outcome, String) {
	let placeholder = report.mode == package_publish::PackagePublishRunMode::Placeholder;
	let count = |count: usize| publish_package_count(report.mode, count);

	if summary.total() == 0 {
		let line = if placeholder {
			"No packages matched placeholder publishing criteria"
		} else {
			"No packages matched publishing criteria"
		};
		return (Outcome::Neutral, line.to_string());
	}

	if summary.already_exists == summary.total() {
		let line = if placeholder {
			"No placeholder packages need publishing"
		} else {
			"No packages need publishing"
		};
		return (Outcome::Neutral, line.to_string());
	}

	if summary.failed > 0 {
		let line = if summary.published > 0 {
			format!(
				"Published {}; {} failed",
				count(summary.published),
				summary.failed
			)
		} else {
			format!("Publishing failed for {}", count(summary.failed))
		};
		return (Outcome::Failure, line);
	}

	if summary.planned > 0 {
		return (
			Outcome::Neutral,
			format!("Would publish {}", count(summary.planned)),
		);
	}

	if summary.published == 0 && summary.staged == 0 {
		return if summary.blocked > 0 {
			(
				Outcome::Warning,
				format!("Publishing blocked for {}", count(summary.blocked)),
			)
		} else {
			(Outcome::Neutral, "No packages were published".to_string())
		};
	}

	let line = match (summary.published, summary.staged) {
		(0, staged) => format!("Staged {} awaiting approval", count(staged)),
		(published, 0) => format!("Published {}", count(published)),
		(published, staged) => {
			format!(
				"Published {}; staged {} awaiting approval",
				count(published),
				count(staged)
			)
		}
	};
	let outcome = if summary.blocked > 0 {
		Outcome::Warning
	} else {
		Outcome::Success
	};

	(outcome, line)
}

fn publish_package_count(mode: package_publish::PackagePublishRunMode, count: usize) -> String {
	let placeholder = match mode {
		package_publish::PackagePublishRunMode::Placeholder => "placeholder ",
		package_publish::PackagePublishRunMode::Release => "",
	};
	let noun = if count == 1 { "package" } else { "packages" };
	format!("{count} {placeholder}{noun}")
}

fn package_publish_counts(
	report: &package_publish::PackagePublishReport,
	summary: package_publish::PackagePublishSummary,
) -> String {
	let package_noun = if summary.total() == 1 {
		"package"
	} else {
		"packages"
	};

	if summary.already_exists == summary.total() {
		let version_kind = match report.mode {
			package_publish::PackagePublishRunMode::Placeholder => "placeholder versions",
			package_publish::PackagePublishRunMode::Release => "selected versions",
		};
		return format!(
			"Checked {} {package_noun}. All {version_kind} already exist.",
			summary.total()
		);
	}

	let mut parts = vec![format!("Checked {} {package_noun}", summary.total())];

	if summary.already_exists > 0 {
		parts.push(if summary.already_exists == 1 {
			"1 package version already exists".to_string()
		} else {
			format!("{} package versions already exist", summary.already_exists)
		});
	}

	if summary.staged > 0 {
		parts.push(format!(
			"{} staged awaiting approval (`npm stage list`, then `npm stage approve <stage-id>`)",
			summary.staged
		));
	}

	if summary.blocked > 0 {
		parts.push(format!("{} blocked", summary.blocked));
	}

	if summary.failed > 0 {
		parts.push(format!("{} failed", summary.failed));
	}

	if summary.not_attempted > 0 {
		parts.push(format!("{} not attempted", summary.not_attempted));
	}

	if summary.deferred > 0 {
		parts.push(format!("{} deferred to release tags", summary.deferred));
	}

	if summary.out_of_scope > 0 {
		parts.push(format!(
			"{} out of scope for this ref",
			summary.out_of_scope
		));
	}

	if report.dry_run {
		parts.push("No changes were made".to_string());
	} else if summary.failed == 0 {
		parts.push("0 failed".to_string());
	}

	format!("{}.", parts.join(". "))
}

fn append_package_publish_command_output_lines(
	lines: &mut Vec<String>,
	package: &package_publish::PackagePublishOutcome,
	indent: &str,
) {
	if let Some(command) = &package.command {
		lines.push(format!("{indent}command: {command}"));
	}

	append_labeled_multiline_block(lines, "stdout", package.stdout.as_deref(), indent);
	append_labeled_multiline_block(lines, "stderr", package.stderr.as_deref(), indent);
}

fn append_labeled_multiline_block(
	lines: &mut Vec<String>,
	label: &str,
	value: Option<&str>,
	indent: &str,
) {
	let Some(value) = value else {
		return;
	};
	lines.push(format!("{indent}{label}:"));

	for output_line in value.lines() {
		lines.push(format!("{indent}  │ {output_line}"));
	}
}

fn append_package_publish_command_output_markdown_lines(
	lines: &mut Vec<String>,
	package: &package_publish::PackagePublishOutcome,
) {
	if let Some(command) = &package.command {
		lines.push(format!("- **Command:** `{command}`"));
	}

	append_markdown_output_block(lines, "stdout", package.stdout.as_deref());
	append_markdown_output_block(lines, "stderr", package.stderr.as_deref());
}

fn append_markdown_output_block(lines: &mut Vec<String>, label: &str, value: Option<&str>) {
	let Some(value) = value else {
		return;
	};
	lines.push(format!("- **{label}:**"));
	lines.push("  ```text".to_string());
	lines.extend(value.lines().map(|line| format!("  {line}")));
	lines.push("  ```".to_string());
}

fn render_package_publish_report_markdown(
	report: &package_publish::PackagePublishReport,
	show_all_packages: bool,
) -> Vec<String> {
	let summary = report.summary();
	let mut lines = vec![format!(
		"**{}**",
		package_publish_outcome_line(report, summary).1
	)];

	if summary.total() == 0 {
		return lines;
	}

	for package in report.packages.iter().filter(|package| {
		matches!(
			package.status,
			package_publish::PackagePublishStatus::Planned
				| package_publish::PackagePublishStatus::Published
		)
	}) {
		lines.push(format!(
			"- **`{}`** `{}` via `{}`",
			package.package, package.version, package.registry
		));
	}

	append_publish_problem_rows_markdown(
		&mut lines,
		report,
		package_publish::PackagePublishStatus::Failed,
		"Failed",
	);
	append_publish_problem_rows_markdown(
		&mut lines,
		report,
		package_publish::PackagePublishStatus::Blocked,
		"Blocked",
	);
	append_deferred_publish_rows_markdown(&mut lines, report);
	append_publish_problem_rows_markdown(
		&mut lines,
		report,
		package_publish::PackagePublishStatus::SkippedOutOfScope,
		"Out of scope for this ref",
	);
	lines.push(String::new());
	lines.push(package_publish_counts(report, summary));

	if !show_all_packages {
		return lines;
	}

	lines.push(String::new());
	lines.push("### Details".to_string());

	for package in &report.packages {
		lines.push(format!(
			"- **`{}`** `{}` via `{}` → {}",
			package.package,
			package.version,
			package.registry,
			package_publish_status_label(package.status)
		));
		lines.push(format!("- **Ecosystem:** {}", package.ecosystem));
		lines.push(format!(
			"- **Placeholder:** {}",
			yes_no(package.placeholder)
		));
		lines.push(format!("- **Publish:** {}", package.message));

		if let Some(tag_run) = &package.deferred_to {
			lines.push(format!("- **Release tag:** `{}`", tag_run.tag));

			if let Some(command) = &tag_run.command {
				lines.push(format!("- **Publish from tag:** `{command}`"));
			}
		}

		append_package_publish_command_output_markdown_lines(&mut lines, package);
		lines.push(format!(
			"- **Trusted publishing:** {}",
			trusted_publishing_status_label(package.trusted_publishing.status)
		));
		lines.push(format!(
			"- **Trust message:** {}",
			package.trusted_publishing.message
		));

		push_optional_markdown_code_detail(
			&mut lines,
			"Repository",
			package.trusted_publishing.repository.as_deref(),
		);
		push_optional_markdown_code_detail(
			&mut lines,
			"Workflow",
			package.trusted_publishing.workflow.as_deref(),
		);
		push_optional_markdown_code_detail(
			&mut lines,
			"Environment",
			package.trusted_publishing.environment.as_deref(),
		);

		if let Some(setup_url) = &package.trusted_publishing.setup_url {
			lines.push(format!("- **Setup:** `{setup_url}`"));
			lines.push(
				"- **Next:** open the setup URL, configure trusted publishing for this package, then rerun `monochange publish packages`"
					.to_string(),
			);
		}
	}

	lines
}

fn append_publish_problem_rows_markdown(
	lines: &mut Vec<String>,
	report: &package_publish::PackagePublishReport,
	status: package_publish::PackagePublishStatus,
	title: &str,
) {
	let packages = report
		.packages
		.iter()
		.filter(|package| package.status == status)
		.collect::<Vec<_>>();

	if packages.is_empty() {
		return;
	}

	lines.push(String::new());
	lines.push(format!("**{title}**"));
	lines.extend(packages.into_iter().map(|package| {
		format!(
			"- **`{}`** `{}` via `{}` — {}",
			package.package, package.version, package.registry, package.message
		)
	}));
}

fn append_deferred_publish_rows_markdown(
	lines: &mut Vec<String>,
	report: &package_publish::PackagePublishReport,
) {
	let deferred = deferred_publish_runs(report);

	if deferred.is_empty() {
		return;
	}

	lines.push(String::new());
	lines.push("**Deferred to release tags**".to_string());
	lines.extend(deferred.into_iter().map(|(package, tag_run)| {
		match (
			deferral_needs_workflow_change(tag_run),
			tag_run.command.as_deref(),
		) {
			(false, Some(command)) => {
				format!(
					"- **`{}`** `{}` via `{}` — publish from `{}` with `{command}`",
					package.package, package.version, package.registry, tag_run.tag
				)
			}
			_ => {
				format!(
					"- **`{}`** `{}` via `{}` — {}",
					package.package, package.version, package.registry, package.message
				)
			}
		}
	}));
}

fn package_publish_status_label(status: package_publish::PackagePublishStatus) -> &'static str {
	match status {
		package_publish::PackagePublishStatus::Planned => "planned",
		package_publish::PackagePublishStatus::Published => "published",
		package_publish::PackagePublishStatus::Staged => "staged (awaiting approval)",
		package_publish::PackagePublishStatus::SkippedExisting => "already exists",
		package_publish::PackagePublishStatus::SkippedExternal => "not attempted",
		package_publish::PackagePublishStatus::DeferredToTag => "deferred to its release tag",
		package_publish::PackagePublishStatus::SkippedOutOfScope => "out of scope for this ref",
		package_publish::PackagePublishStatus::Blocked => "blocked",
		package_publish::PackagePublishStatus::Failed => "failed",
	}
}

fn trusted_publishing_status_label(
	status: package_publish::TrustedPublishingStatus,
) -> &'static str {
	match status {
		package_publish::TrustedPublishingStatus::Disabled => "disabled",
		package_publish::TrustedPublishingStatus::Planned => "planned",
		package_publish::TrustedPublishingStatus::Configured => "configured",
		package_publish::TrustedPublishingStatus::ManualActionRequired => "manual-action-required",
	}
}

pub(crate) fn render_retarget_release_report(report: &RetargetReleaseReport) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());
	let count = |operation: RetargetOperation| {
		report
			.git_tag_results
			.iter()
			.filter(|tag_result| tag_result.operation == operation)
			.count()
	};
	let tags = |count: usize| plural(count, "release tag", "release tags");
	let target = short_commit_sha(&report.target_commit);
	let failed = count(RetargetOperation::Failed);
	let (outcome, headline) = if report.dry_run {
		(
			Outcome::Neutral,
			format!(
				"Would move {} to {target}",
				tags(count(RetargetOperation::Planned))
			),
		)
	} else if failed > 0 {
		(
			Outcome::Failure,
			format!("Could not move {} to {target}", tags(failed)),
		)
	} else {
		(
			Outcome::Success,
			format!(
				"Moved {} to {target}",
				tags(count(RetargetOperation::Moved))
			),
		)
	};

	let mut details = Vec::new();

	if report.force {
		details.push("forced".to_string());
	}

	if report.dry_run {
		details.push("dry-run".to_string());
	}

	text.summary(outcome, &headline, &details);
	let provider = if !report.sync_provider {
		"not synced".to_string()
	} else if let Some(provider_result) = report.provider_results.first() {
		format!("{} releases synced", provider_result.provider)
	} else {
		"nothing to sync".to_string()
	};

	text.fields(&[
		(
			"Ref",
			format!(
				"{} → {}",
				report.from,
				short_commit_sha(&report.resolved_from_commit)
			),
		),
		("Record commit", short_commit_sha(&report.record_commit)),
		(
			"Target",
			format!(
				"{target}{}",
				if report.is_descendant {
					" · descends from the record commit"
				} else {
					" · does not descend from the record commit"
				}
			),
		),
		("Provider", provider),
	]);

	if !report.git_tag_results.is_empty() {
		text.section("Tags", Some(report.git_tag_results.len()));
		let rows = report
			.git_tag_results
			.iter()
			.map(|tag_result| {
				vec![
					TableCell::new(&tag_result.tag_name, Tone::Heading),
					TableCell::new(
						retarget_operation_label(tag_result.operation).replace('_', " "),
						retarget_operation_tone(tag_result.operation),
					),
					TableCell::new(
						format!(
							"{} → {}",
							short_commit_sha(&tag_result.from_commit),
							short_commit_sha(&tag_result.to_commit)
						),
						Tone::Value,
					),
					TableCell::new(tag_result.message.clone().unwrap_or_default(), Tone::Muted),
				]
			})
			.collect::<Vec<_>>();
		text.table(&rows);
	}

	text.render()
}

fn retarget_operation_tone(operation: RetargetOperation) -> Tone {
	match operation {
		RetargetOperation::Planned => Tone::Accent,
		RetargetOperation::Moved => Tone::Success,
		RetargetOperation::AlreadyUpToDate | RetargetOperation::Skipped => Tone::Muted,
		RetargetOperation::Failed => Tone::Error,
	}
}

fn push_optional_markdown_code_detail(lines: &mut Vec<String>, label: &str, value: Option<&str>) {
	lines.extend(value.map(|value| format!("- **{label}:** `{value}`")));
}

pub(crate) fn retarget_operation_label(operation: RetargetOperation) -> &'static str {
	match operation {
		RetargetOperation::Planned => "planned",
		RetargetOperation::Moved => "moved",
		RetargetOperation::AlreadyUpToDate => "already_up_to_date",
		RetargetOperation::Skipped => "skipped",
		RetargetOperation::Failed => "failed",
	}
}

fn interpolate_cli_command_command(
	context: &CliContext,
	command: &str,
	variables: Option<&BTreeMap<String, CommandVariable>>,
	step_inputs: &BTreeMap<String, Vec<String>>,
) -> String {
	if !command_contains_template(command) {
		return command.to_string();
	}

	let include_config = command.contains("config");
	let template_context =
		build_command_interpolation_context(context, step_inputs, variables, include_config);
	let jinja_context = minijinja::Value::from_serialize(&template_context);
	render_jinja_template(command, &jinja_context).unwrap_or_else(|_| command.to_string())
}

/// Build the template context for rendering a command string.
///
/// The path-valued variables (`changed_files`, `changesets`) come from the
/// repository content a merged pull request controls, and a `Command` step may
/// opt into a shell. Each path is therefore quoted with POSIX single quotes,
/// which neutralize every shell metacharacter and which the no-shell path's
/// `shlex` lexer also decodes, so both execution modes reconstruct the same
/// arguments. Structured namespaces such as `release.*` deliberately stay
/// unquoted: a config author reading those has chosen the raw data.
fn build_command_interpolation_context(
	context: &CliContext,
	step_inputs: &BTreeMap<String, Vec<String>>,
	variables: Option<&BTreeMap<String, CommandVariable>>,
	include_config: bool,
) -> serde_json::Map<String, serde_json::Value> {
	let mut template_context =
		build_cli_template_context_inner(context, None, step_inputs, variables, include_config);

	if let Some(prepared) = &context.prepared_release {
		template_context.insert(
			"changed_files".to_string(),
			serde_json::Value::String(quote_command_paths(&prepared.changed_files)),
		);
		template_context.insert(
			"changesets".to_string(),
			serde_json::Value::String(quote_command_paths(&prepared.changeset_paths)),
		);
	}

	template_context
}

/// Quote one interpolated value so it survives `sh -c` and `shlex` splitting
/// with every character literal, including spaces and shell metacharacters.
fn quote_command_interpolation_value(value: &str) -> String {
	// A single quote cannot appear inside a single-quoted POSIX string; close
	// the string, escape the quote, and reopen it.
	format!("'{}'", value.replace('\'', "'\\''"))
}

/// Quote every path so a hostile changeset or changed-file name cannot
/// inject a command when the values land in a shell command string.
fn quote_command_paths(paths: &[std::path::PathBuf]) -> String {
	paths
		.iter()
		.map(|path| quote_command_interpolation_value(&path.display().to_string()))
		.collect::<Vec<_>>()
		.join(" ")
}

fn command_contains_template(command: &str) -> bool {
	command.contains("{{") || command.contains("{#") || command.contains("{%")
}

fn cli_command_variable_value(context: &CliContext, variable: CommandVariable) -> String {
	let version = context
		.prepared_release
		.as_ref()
		.and_then(|prepared| prepared.version.as_deref())
		.unwrap_or("");
	let group_version = context
		.prepared_release
		.as_ref()
		.and_then(|prepared| prepared.group_version.as_deref())
		.unwrap_or(version);

	match variable {
		CommandVariable::Version => version.to_string(),
		CommandVariable::GroupVersion => group_version.to_string(),
		CommandVariable::ReleasedPackages => {
			context
				.prepared_release
				.as_ref()
				.map(|prepared| prepared.released_packages.join(","))
				.unwrap_or_default()
		}
		CommandVariable::ChangedFiles => {
			context
				.prepared_release
				.as_ref()
				.map(|prepared| {
					prepared
						.changed_files
						.iter()
						.map(|path| path.display().to_string())
						.collect::<Vec<_>>()
						.join(" ")
				})
				.unwrap_or_default()
		}
		CommandVariable::Changesets => {
			context
				.prepared_release
				.as_ref()
				.map(|prepared| {
					prepared
						.changeset_paths
						.iter()
						.map(|path| path.display().to_string())
						.collect::<Vec<_>>()
						.join(" ")
				})
				.unwrap_or_default()
		}
	}
}

pub(crate) fn render_cli_command_result(
	cli_command: &CliCommandDefinition,
	context: &CliContext,
) -> String {
	if let Some(report) = &context.retarget_report {
		return render_retarget_release_report(report);
	}

	if let Some(report) = &context.sync_report {
		let mut rendered =
			release_cut::render_sync_release_report(report, OutputFormat::Text).unwrap_or_default();
		if let Some(request_result) = &context.release_request_result {
			rendered.push_str("\n- sync request: ");
			rendered.push_str(request_result);
		}
		return rendered;
	}

	let mut report = TextReport::new(TextTheme::for_stdout());
	let show_all_publish_details = boolean_step_input(&context.last_step_inputs, "show-all");

	// The log of what ran comes first and the results it produced follow,
	// so each report's summary line closes the output.
	if !context.command_logs.is_empty()
		&& (context.package_publish_report.is_none() || show_all_publish_details)
	{
		report.section("Log", None);
		let verbose = report.is_verbose();

		report.list(
			context
				.command_logs
				.iter()
				.map(|log| {
					if verbose {
						log.trim().to_string()
					} else {
						summarize_log(log)
					}
				})
				.filter(|log| !log.is_empty()),
			COMMAND_LOG_LIMIT,
		);
	}

	if let Some(rate_limits) = &context.rate_limit_report {
		if context.package_publish_report.is_some() {
			// Progress showed the plan before publishing began; only its
			// warnings still need attention once the packages are published.
			render_rate_limit_warnings(&mut report, rate_limits);
		} else {
			render_rate_limit_sections(&mut report, rate_limits);
		}
	}

	if let Some(prepared_release) = &context.prepared_release {
		render_prepared_release_summary(&mut report, prepared_release, context);
	} else {
		render_release_automation_sections(&mut report, context);
	}

	if let Some(publish_report) = &context.package_publish_report {
		render_package_publish_report(&mut report, publish_report, show_all_publish_details);
	}

	if let Some(evaluation) = &context.changeset_policy_evaluation {
		render_changeset_policy_sections(
			&mut report,
			evaluation,
			&context.affected_cohorts,
			&context.uncovered_cohorts,
		);
	}

	if report.is_empty() {
		render_completed_summary(&mut report, cli_command, context.dry_run);
	}

	report.render()
}

/// Items shown in a text list before it is truncated; JSON output always
/// carries the complete list.
const CHANGED_FILE_LIMIT: usize = 20;
const COMMAND_LOG_LIMIT: usize = 20;

fn render_completed_summary(
	report: &mut TextReport,
	cli_command: &CliCommandDefinition,
	dry_run: bool,
) {
	let details = if dry_run {
		vec!["dry-run".to_string()]
	} else {
		Vec::new()
	};

	report.summary(
		Outcome::Success,
		&format!("{} completed", cli_command.name),
		&details,
	);
}

fn render_prepared_release_summary(
	report: &mut TextReport,
	prepared_release: &PreparedRelease,
	context: &CliContext,
) {
	if let Some(path) = &context.release_manifest_path {
		report.fields(&[("Manifest", path.display().to_string())]);
	}

	if context.show_diff && !context.prepared_file_diffs.is_empty() {
		report.section("File diffs", Some(context.prepared_file_diffs.len()));

		for file_diff in &context.prepared_file_diffs {
			report.raw_block(&file_diff.display_diff);
		}
	}

	if !prepared_release.deleted_changesets.is_empty() {
		report.section(
			"Consumed changesets",
			Some(prepared_release.deleted_changesets.len()),
		);
		report.list(
			prepared_release
				.deleted_changesets
				.iter()
				.map(|path| path.display().to_string()),
			CHANGED_FILE_LIMIT,
		);
	}

	if !prepared_release.changed_files.is_empty() {
		report.section("Changed files", Some(prepared_release.changed_files.len()));
		report.list(
			prepared_release
				.changed_files
				.iter()
				.map(|path| path.display().to_string()),
			CHANGED_FILE_LIMIT,
		);
	}

	if !prepared_release.released_packages.is_empty() {
		report.section("Packages", Some(prepared_release.released_packages.len()));

		for line in wrap_names(&prepared_release.released_packages, PACKAGE_LINE_WIDTH) {
			report.indented(&line, Tone::Plain);
		}
	}

	if !prepared_release.release_targets.is_empty() {
		report.section("Releases", None);
		render_release_target_rows(report, &prepared_release.release_targets);
	}

	render_release_automation_sections(report, context);

	let mut details = Vec::new();

	if !prepared_release.released_packages.is_empty() {
		details.push(plural(
			prepared_release.released_packages.len(),
			"package",
			"packages",
		));
	}

	if context.dry_run {
		details.push("dry-run, no files were changed".to_string());
	} else if !prepared_release.changed_files.is_empty() {
		details.push(format!(
			"{} changed",
			plural(prepared_release.changed_files.len(), "file", "files")
		));
	}
	let (outcome, headline) = if prepared_release.release_targets.is_empty()
		&& prepared_release.released_packages.is_empty()
	{
		(Outcome::Neutral, "No release planned")
	} else if context.dry_run {
		(Outcome::Neutral, "Release preview")
	} else {
		(Outcome::Success, "Prepared release")
	};
	report.summary(outcome, headline, &details);
}

/// Release commit, provider releases, release request, and issue comments.
///
/// These results can exist without a prepared release, for example when
/// `publish-release` reads a committed release record, so they render on
/// their own instead of only inside the release summary.
fn render_release_automation_sections(report: &mut TextReport, context: &CliContext) {
	if !context.issue_comment_results.is_empty() {
		report.section("Issue comments", Some(context.issue_comment_results.len()));
		report.list(context.issue_comment_results.iter().cloned(), usize::MAX);
	}

	if let Some(commit_report) = &context.release_commit_report {
		render_release_commit_section(report, commit_report, &context.root);
	}

	if !context.release_results.is_empty() {
		report.section("Provider releases", Some(context.release_results.len()));
		report.list(context.release_results.iter().cloned(), usize::MAX);
	}

	if let Some(release_request_result) = &context.release_request_result {
		report.section("Release request", None);
		report.indented(release_request_result, Tone::Plain);
	}

	for warning in release_request_warning_lines(context.release_request.as_ref()) {
		report.paragraph(
			&format!("warning: {}", warning.trim_start_matches("- ")),
			Tone::Warning,
		);
	}
}

fn render_release_target_rows(report: &mut TextReport, targets: &[ReleaseTarget]) {
	let mut rows = Vec::with_capacity(targets.len());

	for target in targets {
		let mut traits = vec![target.kind.to_string()];

		if target.tag {
			traits.push("tag".to_string());
		}

		if target.release {
			traits.push("release".to_string());
		}

		rows.push(vec![
			TableCell::new(&target.id, Tone::Heading),
			TableCell::new(&target.tag_name, Tone::Value),
			TableCell::new(traits.join(" · "), Tone::Muted),
		]);
	}

	report.table(&rows);
}

fn render_release_commit_section(
	report: &mut TextReport,
	commit_report: &CommitReleaseReport,
	root: &Path,
) {
	report.section("Release commit", None);
	let commit = commit_report
		.commit
		.as_deref()
		.map_or_else(|| "(not created)".to_string(), short_commit_sha);
	report.table(&[vec![
		TableCell::new(commit, Tone::Value),
		TableCell::plain(&commit_report.subject),
	]]);
	let mut details = vec![plural(
		commit_report.tracked_paths.len(),
		"tracked path",
		"tracked paths",
	)];

	if commit_report.status != "completed" {
		details.push(commit_report.status.replace('_', "-"));
	}
	if let Some(verified) = commit_report.verified {
		details.push(if verified {
			"verified".to_string()
		} else {
			"not verified".to_string()
		});
	}
	report.indented(&details.join(" · "), Tone::Muted);
	let outside_changed_files = commit_report
		.tracked_paths
		.iter()
		.filter(|path| path.is_absolute())
		.map(|path| root_relative(root, path).display().to_string())
		.collect::<Vec<_>>();

	if !outside_changed_files.is_empty() {
		report.list(outside_changed_files, CHANGED_FILE_LIMIT);
	}
}

/// The full publish plan, when planning is the command's result.
fn render_rate_limit_sections(
	report: &mut TextReport,
	rate_limits: &monochange_core::PublishRateLimitReport,
) {
	if !rate_limits.windows.is_empty() {
		report.section("Publish rate limits", None);
	}

	for window in &rate_limits.windows {
		report.indented(
			&format!(
				"{} {}: {} pending, {} required, confidence {:?}",
				window.registry,
				window.operation,
				window.pending,
				plural(window.batches_required, "batch", "batches"),
				window.confidence
			),
			Tone::Plain,
		);
		let mut limits = Vec::new();

		if let Some(limit) = window.limit {
			limits.push(format!("limit {limit}"));
		}

		if let Some(window_seconds) = window.window_seconds {
			limits.push(format!("per {window_seconds}s"));
		}

		limits.push(window.notes.clone());
		report.indented(&format!("  {}", limits.join(" · ")), Tone::Muted);
	}

	if !rate_limits.batches.is_empty() {
		report.section("Planned batches", Some(rate_limits.batches.len()));

		for batch in &rate_limits.batches {
			report.indented(
				&format!(
					"{} batch {}/{}: {}",
					batch.registry,
					batch.batch_index,
					batch.total_batches,
					batch.packages.join(", ")
				),
				Tone::Plain,
			);

			if let Some(wait_seconds) = batch.recommended_wait_seconds {
				report.indented(
					&format!("  wait {wait_seconds}s before this batch"),
					Tone::Muted,
				);
			}
		}
	}

	render_rate_limit_warnings(report, rate_limits);

	if rate_limits.windows.is_empty() {
		report.summary(
			Outcome::Neutral,
			"No publish operations matched the current plan",
			&[],
		);
		return;
	}

	let pending = rate_limits
		.windows
		.iter()
		.map(|window| window.pending)
		.sum::<usize>();
	let outcome = if rate_limits.warnings.is_empty() {
		Outcome::Success
	} else {
		Outcome::Warning
	};
	report.summary(
		outcome,
		&format!(
			"Planned {}",
			plural(pending, "publish operation", "publish operations")
		),
		&[
			plural(rate_limits.batches.len(), "batch", "batches"),
			plural(rate_limits.windows.len(), "registry", "registries"),
		],
	);
}

fn render_rate_limit_warnings(
	report: &mut TextReport,
	rate_limits: &monochange_core::PublishRateLimitReport,
) {
	for warning in &rate_limits.warnings {
		report.paragraph(&format!("warning: {warning}"), Tone::Warning);
	}
}

fn render_changeset_policy_sections(
	report: &mut TextReport,
	evaluation: &ChangesetPolicyEvaluation,
	affected_cohorts: &[String],
	uncovered_cohorts: &[String],
) {
	if !affected_cohorts.is_empty() {
		let mut fields = vec![("Affected cohorts", affected_cohorts.join(", "))];

		if !uncovered_cohorts.is_empty() {
			fields.push(("Uncovered cohorts", uncovered_cohorts.join(", ")));
		}

		report.fields(&fields);
	}

	if !evaluation.matched_paths.is_empty() {
		report.section("Matched paths", Some(evaluation.matched_paths.len()));
		report.list(evaluation.matched_paths.iter().cloned(), CHANGED_FILE_LIMIT);
	}

	if !evaluation.changeset_paths.is_empty() {
		report.section("Changesets", Some(evaluation.changeset_paths.len()));
		report.list(
			evaluation.changeset_paths.iter().cloned(),
			CHANGED_FILE_LIMIT,
		);
	}

	if !evaluation.matched_skip_labels.is_empty() {
		report.fields(&[("Skip labels", evaluation.matched_skip_labels.join(", "))]);
	}

	let warnings = unique_lines(&evaluation.warnings);

	if !warnings.is_empty() {
		report.section("Warnings", Some(warnings.len()));
		report.list(
			warnings.iter().map(|warning| format!("▲ {warning}")),
			usize::MAX,
		);
	}

	let errors = unique_lines(&evaluation.errors);

	if !errors.is_empty() {
		report.section("Errors", Some(errors.len()));
		report.list(errors.iter().map(|error| format!("✖ {error}")), usize::MAX);
	}

	let outcome = match evaluation.status {
		ChangesetPolicyStatus::Failed => Outcome::Failure,
		ChangesetPolicyStatus::Passed | ChangesetPolicyStatus::Skipped => Outcome::Success,
		ChangesetPolicyStatus::NotRequired => Outcome::Neutral,
	};

	report.summary(
		outcome,
		&evaluation.summary,
		&[format!(
			"changeset policy {}",
			evaluation.status.to_string().replace('_', " ")
		)],
	);
}

/// The distinct lines of `lines`, in their original order.
fn unique_lines(lines: &[String]) -> Vec<&str> {
	let mut seen = BTreeSet::new();
	lines
		.iter()
		.map(String::as_str)
		.filter(|line| seen.insert(*line))
		.collect()
}

/// Width that package name lists wrap at in text output.
const PACKAGE_LINE_WIDTH: usize = 96;

/// Join names with commas, wrapping before a line would exceed `width`.
fn wrap_names(names: &[String], width: usize) -> Vec<String> {
	let mut lines = Vec::new();
	let mut line = String::new();

	for (index, name) in names.iter().enumerate() {
		let separator = if index + 1 == names.len() { "" } else { "," };
		let item = format!("{name}{separator}");

		if !line.is_empty() && display_width(&line) + 1 + display_width(&item) > width {
			lines.push(std::mem::take(&mut line));
		}

		if !line.is_empty() {
			line.push(' ');
		}

		line.push_str(&item);
	}

	if !line.is_empty() {
		lines.push(line);
	}

	lines
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct ReleaseVersionSummary<'a> {
	packages: Vec<&'a monochange_core::ReleaseDecision>,
	groups: Vec<&'a monochange_core::PlannedVersionGroup>,
}

struct ReleaseVersionPackages<'a> {
	packages: &'a [&'a monochange_core::ReleaseDecision],
}

struct ReleaseVersionGroups<'a> {
	groups: &'a [&'a monochange_core::PlannedVersionGroup],
}

struct DisplayVersion<'a, T: ?Sized>(&'a T);

impl<T> Serialize for DisplayVersion<'_, T>
where
	T: std::fmt::Display + ?Sized,
{
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		serializer.collect_str(self.0)
	}
}

impl Serialize for ReleaseVersionSummary<'_> {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		let mut state = serializer.serialize_struct("ReleaseVersionSummary", 2)?;
		state.serialize_field(
			"packages",
			&ReleaseVersionPackages {
				packages: &self.packages,
			},
		)?;
		state.serialize_field(
			"groups",
			&ReleaseVersionGroups {
				groups: &self.groups,
			},
		)?;
		state.end()
	}
}

impl Serialize for ReleaseVersionPackages<'_> {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		let mut map = serializer.serialize_map(Some(self.packages.len()))?;

		for decision in self.packages {
			if let Some(version) = &decision.planned_version {
				map.serialize_entry(decision.package_id.as_str(), &DisplayVersion(version))?;
			}
		}

		map.end()
	}
}

impl Serialize for ReleaseVersionGroups<'_> {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		let mut map = serializer.serialize_map(Some(self.groups.len()))?;

		for group in self.groups {
			if let Some(version) = &group.planned_version {
				map.serialize_entry(group.group_id.as_str(), &DisplayVersion(version))?;
			}
		}

		map.end()
	}
}

fn build_release_version_summary(prepared_release: &PreparedRelease) -> ReleaseVersionSummary<'_> {
	let mut packages = prepared_release
		.plan
		.decisions
		.iter()
		.filter(|decision| {
			decision.recommended_bump.is_release() && decision.planned_version.is_some()
		})
		.collect::<Vec<_>>();
	packages.sort_by(|left, right| left.package_id.cmp(&right.package_id));

	let mut groups = prepared_release
		.plan
		.groups
		.iter()
		.filter(|group| group.recommended_bump.is_release() && group.planned_version.is_some())
		.collect::<Vec<_>>();
	groups.sort_by(|left, right| left.group_id.cmp(&right.group_id));

	ReleaseVersionSummary { packages, groups }
}

fn render_release_version_summary_text(
	summary: &ReleaseVersionSummary<'_>,
	package_labels: &BTreeMap<String, String>,
) -> String {
	let mut report = TextReport::new(TextTheme::for_stdout());

	if summary.groups.is_empty() && summary.packages.is_empty() {
		report.summary(
			Outcome::Neutral,
			"No versions planned",
			&["add a changeset with `monochange create` to plan a release".to_string()],
		);

		return report.render();
	}

	let label = |package_id: &str| {
		package_labels
			.get(package_id)
			.cloned()
			.unwrap_or_else(|| package_id.to_string())
	};
	let mut details = Vec::new();

	if !summary.groups.is_empty() {
		details.push(plural(summary.groups.len(), "group", "groups"));
	}

	details.push(plural(summary.packages.len(), "package", "packages"));
	report.summary(Outcome::Success, "Next versions", &details);

	let grouped_ids = summary
		.groups
		.iter()
		.map(|group| group.group_id.as_str())
		.collect::<BTreeSet<_>>();

	if !summary.groups.is_empty() {
		report.section("Groups", None);
		let planned_groups = summary.groups.iter().filter_map(|group| {
			group
				.planned_version
				.as_ref()
				.map(|version| (group, version))
		});

		for (group, version) in planned_groups {
			report.table(&[vec![
				TableCell::new(&group.group_id, Tone::Heading),
				TableCell::new(version.to_string(), Tone::Value),
				TableCell::new(group.recommended_bump.to_string(), Tone::Muted),
			]]);
			let members = summary
				.packages
				.iter()
				.filter(|decision| decision.group_id.as_deref() == Some(group.group_id.as_str()))
				.map(|decision| label(&decision.package_id))
				.collect::<Vec<_>>();

			for line in wrap_names(&members, PACKAGE_LINE_WIDTH - 4) {
				report.indented(&format!("  {line}"), Tone::Muted);
			}
		}
	}

	let ungrouped = summary
		.packages
		.iter()
		.filter(|decision| {
			decision
				.group_id
				.as_deref()
				.is_none_or(|group_id| !grouped_ids.contains(group_id))
		})
		.filter_map(|decision| {
			decision.planned_version.as_ref().map(|version| {
				vec![
					TableCell::new(label(&decision.package_id), Tone::Heading),
					TableCell::new(version.to_string(), Tone::Value),
					TableCell::new(decision.recommended_bump.to_string(), Tone::Muted),
				]
			})
		})
		.collect::<Vec<_>>();

	if !ungrouped.is_empty() {
		report.section("Packages", None);
		report.table(&ungrouped);
	}

	report.render()
}

/// Map package record ids such as `cargo:crates/core/Cargo.toml` to the id
/// the package is configured under in monochange.toml, such as `core`.
fn configured_package_labels(
	configuration: &monochange_core::WorkspaceConfiguration,
	package_ids: impl IntoIterator<Item = String>,
) -> BTreeMap<String, String> {
	let configured_by_path = map_from_entries(
		configuration
			.packages
			.iter()
			.map(|package| (normalized_package_dir(&package.path), package.id.clone())),
	);
	map_from_entries(package_ids.into_iter().filter_map(|package_id| {
		let manifest = package_id
			.split_once(':')
			.map(|(_, path)| Path::new(path))?;
		let directory = normalized_package_dir(manifest.parent().unwrap_or(Path::new("")));
		let configured_id = configured_by_path.get(&directory)?.clone();
		Some((package_id, configured_id))
	}))
}

fn normalized_package_dir(path: &Path) -> String {
	let text = path.to_string_lossy().replace('\\', "/");
	let text = text.trim_start_matches("./").trim_end_matches('/');

	if text == "." {
		String::new()
	} else {
		text.to_string()
	}
}

fn render_release_version_summary_markdown(summary: &ReleaseVersionSummary<'_>) -> String {
	if summary.groups.is_empty() && summary.packages.is_empty() {
		return "No package or group versions were planned.".to_string();
	}

	let mut sections = Vec::with_capacity(
		usize::from(!summary.groups.is_empty()) + usize::from(!summary.packages.is_empty()),
	);

	if !summary.groups.is_empty() {
		let lines = summary
			.groups
			.iter()
			.filter_map(|group| {
				group
					.planned_version
					.as_ref()
					.map(|version| format!("- `{}`: `{version}`", group.group_id))
			})
			.collect::<Vec<_>>();
		sections.push(render_markdown_section("Group versions", &lines));
	}

	if !summary.packages.is_empty() {
		let lines = summary
			.packages
			.iter()
			.filter_map(|decision| {
				decision
					.planned_version
					.as_ref()
					.map(|version| format!("- `{}`: `{version}`", decision.package_id))
			})
			.collect::<Vec<_>>();

		sections.push(render_markdown_section("Package versions", &lines));
	}

	sections.join("\n\n")
}

fn render_display_versions_output(
	prepared_release: &PreparedRelease,
	configuration: &monochange_core::WorkspaceConfiguration,
	format: OutputFormat,
) -> MonochangeResult<String> {
	let summary = build_release_version_summary(prepared_release);

	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(&summary, "display versions")
		}
		OutputFormat::Markdown => Ok(render_release_version_summary_markdown(&summary)),
		OutputFormat::Text => {
			let labels = configured_package_labels(
				configuration,
				summary
					.packages
					.iter()
					.map(|decision| decision.package_id.clone()),
			);
			Ok(render_release_version_summary_text(&summary, &labels))
		}
	}
}

pub(crate) fn render_cli_command_markdown_result(
	cli_command: &CliCommandDefinition,
	context: &CliContext,
) -> String {
	if context.prepared_release.is_none()
		&& context.package_publish_report.is_none()
		&& context.rate_limit_report.is_none()
	{
		return render_cli_command_result(cli_command, context);
	}

	let dry_run = if context.dry_run { " (dry-run)" } else { "" };
	let mut sections = vec![format!("# `{}`{dry_run}", cli_command.name)];

	if let Some(report) = &context.package_publish_report {
		let title = match report.mode {
			package_publish::PackagePublishRunMode::Placeholder => "Placeholder publishing",
			package_publish::PackagePublishRunMode::Release => "Package publishing",
		};

		let rendered = render_package_publish_report_markdown(
			report,
			boolean_step_input(&context.last_step_inputs, "show-all"),
		);
		sections.push(render_markdown_section(title, &rendered));
	}

	if let Some(prepared_release) = &context.prepared_release {
		let mut summary = Vec::new();

		if let Some(version) = &prepared_release.version {
			summary.push(format!("- **Version:** `{version}`"));
		}

		if !prepared_release.released_packages.is_empty() {
			summary.push(format!(
				"- **Released packages:** {}",
				prepared_release
					.released_packages
					.iter()
					.map(|package| format!("`{package}`"))
					.collect::<Vec<_>>()
					.join(", ")
			));
		}

		if !summary.is_empty() {
			sections.push(render_markdown_section("Summary", &summary));
		}

		if !prepared_release.release_targets.is_empty() {
			let mut lines = Vec::new();

			for target in &prepared_release.release_targets {
				lines.push(format!(
					"- **{} `{}`** → `{}`",
					target.kind, target.id, target.tag_name
				));
				lines.push(format!(
					"  - tag: {} · release: {}",
					yes_no(target.tag),
					yes_no(target.release)
				));
			}

			sections.push(render_markdown_section("Release targets", &lines));
		}

		if let Some(path) = &context.release_manifest_path {
			sections.push(render_markdown_section(
				"Release manifest",
				&[format!("- `{}`", path.display())],
			));
		}

		if !context.release_results.is_empty() {
			let lines = context
				.release_results
				.iter()
				.map(|release| format!("- {release}"))
				.collect::<Vec<_>>();
			sections.push(render_markdown_section("Releases", &lines));
		}

		if let Some(release_commit_report) = &context.release_commit_report {
			sections.push(render_markdown_section(
				"Release commit",
				&render_release_commit_report_markdown(release_commit_report),
			));
		}

		if let Some(release_request_result) = &context.release_request_result {
			sections.push(render_markdown_section(
				"Release request",
				&[format!("- {release_request_result}")],
			));
		}

		let request_warnings = release_request_warning_lines(context.release_request.as_ref());

		if !request_warnings.is_empty() {
			sections.push(render_markdown_section(
				"Release request warnings",
				&request_warnings,
			));
		}

		if !context.issue_comment_results.is_empty() {
			let lines = context
				.issue_comment_results
				.iter()
				.map(|issue_comment| format!("- {issue_comment}"))
				.collect::<Vec<_>>();
			sections.push(render_markdown_section("Issue comments", &lines));
		}

		if !prepared_release.changed_files.is_empty() {
			let lines = prepared_release
				.changed_files
				.iter()
				.map(|path| format!("- `{}`", path.display()))
				.collect::<Vec<_>>();
			sections.push(render_markdown_section("Changed files", &lines));
		}

		if context.show_diff && !context.prepared_file_diffs.is_empty() {
			let mut lines = Vec::new();

			for file_diff in &context.prepared_file_diffs {
				lines.push(format!("### `{}`", file_diff.path.display()));
				lines.push("```diff".to_string());
				lines.extend(file_diff.display_diff.lines().map(ToString::to_string));
				lines.push("```".to_string());
				lines.push(String::new());
			}

			while lines.last().is_some_and(String::is_empty) {
				lines.pop();
			}

			sections.push(render_markdown_section("File diffs", &lines));
		}

		if !prepared_release.deleted_changesets.is_empty() {
			let lines = prepared_release
				.deleted_changesets
				.iter()
				.map(|path| format!("- `{}`", path.display()))
				.collect::<Vec<_>>();
			sections.push(render_markdown_section("Deleted changesets", &lines));
		}
	}

	let show_all_publish_details = boolean_step_input(&context.last_step_inputs, "show-all");

	if !context.command_logs.is_empty()
		&& (context.package_publish_report.is_none() || show_all_publish_details)
	{
		let lines = context
			.command_logs
			.iter()
			.map(|log| format!("- {log}"))
			.collect::<Vec<_>>();
		sections.push(render_markdown_section("Commands", &lines));
	}
	sections.join("\n\n")
}

/// Warn when the rendered release request body was shortened to fit a provider limit.
///
/// Reports before the next create call, because a body that keeps growing through
/// the update path is otherwise only discovered when the provider rejects a create.
fn release_request_warning_lines(linked: Option<&LinkedReleaseRequest>) -> Vec<String> {
	let Some(truncation) = linked.and_then(|linked| linked.request.body_truncation.as_ref()) else {
		return Vec::new();
	};
	vec![format!(
		"- release request body shortened to {} characters (from {}); {} release-note entries were dropped. Set `[source.pull_requests].max_body_chars` or `[source.pull_requests].body_style = \"summary\"` to control the limit.",
		truncation.max_chars, truncation.original_chars, truncation.dropped_entries
	)]
}

fn render_markdown_section(title: &str, lines: &[String]) -> String {
	if lines.is_empty() {
		return format!("## {title}");
	}

	format!("## {title}\n\n{}", lines.join("\n"))
}

fn render_release_commit_report_markdown(report: &CommitReleaseReport) -> Vec<String> {
	let mut lines = vec![format!("- **Subject:** {}", report.subject)];

	if let Some(commit) = &report.commit {
		lines.push(format!("- **Commit:** `{}`", short_commit_sha(commit)));
	}

	if !report.tracked_paths.is_empty() {
		lines.push("- **Tracked paths:**".to_string());
		lines.extend(
			report
				.tracked_paths
				.iter()
				.map(|path| format!("  - `{}`", path.display())),
		);
	}
	if let Some(verified) = report.verified {
		lines.push(format!("- **Verified:** {}", yes_no(verified)));
	}
	lines.push(format!("- **Status:** {}", report.status.replace('_', "-")));
	lines
}

fn yes_no(value: bool) -> &'static str {
	if value { "yes" } else { "no" }
}

fn cli_command_output_format(
	inputs: &BTreeMap<String, Vec<String>>,
) -> MonochangeResult<OutputFormat> {
	inputs
		.get("format")
		.and_then(|values| values.first())
		.map_or(Ok(OutputFormat::Text), |value| parse_output_format(value))
}

#[must_use = "the output format result must be checked"]
pub(crate) fn parse_output_format(value: &str) -> MonochangeResult<OutputFormat> {
	match value {
		"text" | "github-outputs" => Ok(OutputFormat::Text),
		"markdown" | "md" => Ok(OutputFormat::Markdown),
		"json" => Ok(OutputFormat::Json),
		"json-min" => Ok(OutputFormat::JsonMin),
		other => {
			Err(MonochangeError::Config(format!(
				"unsupported output format `{other}`"
			)))
		}
	}
}

#[must_use = "the change bump result must be checked"]
pub(crate) fn parse_change_bump(value: &str) -> MonochangeResult<ChangeBump> {
	match value {
		"none" => Ok(ChangeBump::None),
		"patch" => Ok(ChangeBump::Patch),
		"minor" => Ok(ChangeBump::Minor),
		"major" => Ok(ChangeBump::Major),
		other => {
			Err(MonochangeError::Config(format!(
				"unsupported bump `{other}`"
			)))
		}
	}
}

fn execute_create_change_file_step(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	step_inputs: &BTreeMap<String, Vec<String>>,
	progress: &mut ProgressReporter,
	step_index: usize,
	step: &CliStepDefinition,
	dry_run: bool,
) -> MonochangeResult<String> {
	// Dry runs show the changeset(s) that would be written.
	let render_preview = |planned_files: Vec<PlannedChangeFile>| {
		let mut text = TextReport::new(TextTheme::for_stdout());

		if let [planned] = planned_files.as_slice() {
			text.summary(
				Outcome::Neutral,
				&format!(
					"Would create changeset {}",
					root_relative(root, &planned.path).display()
				),
				&["dry-run, nothing was written".to_string()],
			);
			text.raw_block(&planned.content);

			return text.render();
		}

		text.summary(
			Outcome::Neutral,
			&format!(
				"Would create {} (auto-split across cohorts)",
				plural(planned_files.len(), "changeset", "changesets")
			),
			&["dry-run, nothing was written".to_string()],
		);

		for planned in &planned_files {
			text.section(
				&root_relative(root, &planned.path).display().to_string(),
				None,
			);
			text.raw_block(&planned.content);
		}

		text.render()
	};
	let is_interactive = step_input_is_true(step_inputs, "interactive");

	if is_interactive {
		let options = interactive::InteractiveOptions {
			caused_by: step_inputs.get("caused_by").cloned().unwrap_or_default(),
			reason: step_inputs
				.get("reason")
				.and_then(|values| values.first())
				.cloned(),
			details: step_inputs
				.get("details")
				.and_then(|values| values.first())
				.cloned(),
		};
		// Pause the spinner while the wizard owns the terminal, then restart
		// it for the actual file write so the loader only shows during work.
		let spinner_was_active = progress.pause_spinner();
		let result = interactive::run_interactive_change(configuration, &options)?;

		if spinner_was_active {
			let status = if dry_run {
				"rendering change file preview"
			} else {
				"writing change file"
			};

			progress.step_status(step_index, step, status);
		}

		let output_path = step_inputs
			.get("output")
			.and_then(|values| values.first())
			.map(PathBuf::from);

		if dry_run {
			let planned = workspace_ops::plan_interactive_change_files(
				root,
				&result,
				output_path.as_deref(),
			)?;
			Ok(render_preview(planned))
		} else {
			let paths = add_interactive_change_files(root, &result, output_path.as_deref())?;
			Ok(render_created_changesets(root, &paths))
		}
	} else {
		let package_refs = step_inputs.get("package").cloned().unwrap_or_default();

		if package_refs.is_empty() {
			return Err(MonochangeError::Config(
				"command `change` requires at least one `--package` value or `--interactive` mode"
					.to_string(),
			));
		}
		let bump = if let Some(value) = step_inputs.get("bump").and_then(|values| values.first()) {
			parse_change_bump(value)?
		} else if step_inputs
			.get("type")
			.and_then(|values| values.first())
			.is_some()
		{
			ChangeBump::None
		} else {
			ChangeBump::Patch
		};

		let version = step_inputs
			.get("version")
			.and_then(|values| values.first())
			.cloned();
		let reason = step_inputs
			.get("reason")
			.and_then(|values| values.first())
			.cloned()
			.ok_or_else(|| {
				MonochangeError::Config("command `change` requires a `--reason` value".to_string())
			})?;
		let change_type = step_inputs
			.get("type")
			.and_then(|values| values.first())
			.cloned();
		let details = step_inputs
			.get("details")
			.and_then(|values| values.first())
			.cloned();
		let caused_by = step_inputs.get("caused_by").cloned().unwrap_or_default();
		let output_path = step_inputs
			.get("output")
			.and_then(|values| values.first())
			.map(PathBuf::from);
		let request = AddChangeFileRequest::builder()
			.package_refs(&package_refs)
			.bump(bump.into())
			.reason(&reason)
			.version(version.as_deref())
			.change_type(change_type.as_deref())
			.caused_by(&caused_by)
			.details(details.as_deref())
			.output(output_path.as_deref())
			.build();

		if dry_run {
			let planned = plan_change_files(root, request)?;
			Ok(render_preview(planned))
		} else {
			let paths = add_change_files(root, request)?;
			Ok(render_created_changesets(root, &paths))
		}
	}
}
fn render_created_changesets(root: &Path, paths: &[PathBuf]) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());

	if let [single] = paths {
		text.summary(
			Outcome::Success,
			&format!(
				"Created changeset {}",
				root_relative(root, single).display()
			),
			&[],
		);

		return text.render();
	}

	text.summary(
		Outcome::Success,
		&format!(
			"Created {} (auto-split across cohorts)",
			plural(paths.len(), "changeset", "changesets")
		),
		&[],
	);
	text.list(
		paths
			.iter()
			.map(|path| root_relative(root, path).display().to_string()),
		usize::MAX,
	);
	text.render()
}

async fn execute_affected_packages_step(
	root: &Path,
	step_inputs: &BTreeMap<String, Vec<String>>,
	quiet: bool,
	progress: Option<&ProgressReporter>,
) -> MonochangeResult<ChangesetPolicyEvaluation> {
	let from_ref = step_inputs
		.get("from")
		.and_then(|values| values.first().cloned());
	let explicit_paths = step_inputs
		.get("changed_paths")
		.cloned()
		.unwrap_or_default();

	let changed_paths = match &from_ref {
		Some(rev) => {
			if !quiet
				&& !explicit_paths.is_empty()
				&& let Some(progress) = progress
			{
				progress.warning("--from takes priority; --changed-paths was ignored");
			}

			compute_changed_paths_since(root, rev)?
		}
		None => explicit_paths,
	};

	let labels = step_inputs.get("label").cloned().unwrap_or_default();
	let enforce = step_inputs
		.get("verify")
		.is_some_and(|values| values.iter().any(|v| v == "true"));
	let mut evaluation = affected_packages(root, &changed_paths, &labels).await?;

	if let Some(base_ref) = &from_ref {
		check_changeset_bump_alignment(root, base_ref, &mut evaluation)?;
	}

	evaluation.enforce = enforce;
	Ok(evaluation)
}

fn report_cli_step_failure(
	progress: &mut ProgressReporter,
	show_progress: bool,
	step_index: usize,
	step: &CliStepDefinition,
	elapsed: Duration,
	error: &MonochangeError,
) {
	if !show_progress {
		return;
	}

	progress.step_failed(step_index, step, elapsed, &error.render());
}

fn maybe_fail_enforced_changeset_policy(
	evaluation: &ChangesetPolicyEvaluation,
	quiet: bool,
	rendered: String,
) -> MonochangeResult<String> {
	match (
		evaluation.enforce,
		evaluation.status == ChangesetPolicyStatus::Failed,
	) {
		(true, true) => {
			if quiet {
				return Err(MonochangeError::Config(evaluation.summary.clone()));
			}

			Err(MonochangeError::Reported {
				output: rendered,
				diagnostic: evaluation.summary.clone(),
			})
		}
		_ => Ok(rendered),
	}
}

async fn save_prepared_release_artifact(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	context: &CliContext,
	prepared_release_path: Option<&Path>,
	cohort: &monochange_core::cohort::CohortSelector,
	cli_command: &CliCommandDefinition,
) -> MonochangeResult<()> {
	let Some(prepared_release) = &context.prepared_release else {
		return Ok(());
	};

	let save_result = save_prepared_release_execution_for_cohort(
		root,
		configuration,
		prepared_release,
		&context.handoff_changesets,
		context.cohort_fingerprint.as_ref(),
		&context.prepared_file_diffs,
		prepared_release_path,
		cohort,
		context
			.originating_command
			.as_deref()
			.unwrap_or(&cli_command.name),
		context.cut_context.cut_base_commit.as_deref(),
	)
	.await;

	match (prepared_release_path.is_some(), save_result) {
		(_, Ok(())) => Ok(()),
		(true, Err(error)) => Err(error),
		(false, Err(error)) => {
			tracing::debug!(%error, "failed to save prepared release artifact");
			Ok(())
		}
	}
}

fn resolve_command_output(
	cli_command: &CliCommandDefinition,
	context: &CliContext,
	dry_run: bool,
	output: Option<String>,
) -> MonochangeResult<String> {
	if let Some(all_plans) = &context.all_cohort_plans {
		let format = context.output_format;

		return match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				let entries: Vec<cohort::AllCohortPlanJsonEntry> = all_plans
					.iter()
					.map(|entry| {
						let manifest =
							build_release_manifest(cli_command, &entry.prepared_release, None);
						let mut plan = render_release_cli_command_json_value_for_cohort(
							&manifest,
							&entry.cohort,
							&ReleaseCliJsonSections {
								releases: &[],
								release_request: None,
								issue_comments: &[],
								release_commit: None,
								package_publish: None,
								publish_rate_limits: None,
								file_diffs: if context.show_diff {
									&entry.file_diffs
								} else {
									&[]
								},

								commands: &[],
							},
						);
						cohort::insert_handoff_changesets(&mut plan, &entry.handoff_changesets);
						cohort::AllCohortPlanJsonEntry {
							cohort: entry.cohort.id().to_string(),
							plan,
						}
					})
					.collect();

				format.render_json_value(&entries, "all-cohort release plan")
			}
			OutputFormat::Markdown => {
				Ok(cohort::render_all_cohort_plans_markdown(
					&cli_command.name,
					all_plans,
				))
			}
			OutputFormat::Text => Ok(cohort::render_all_cohort_plans_text(all_plans)),
		};
	}

	if let Some(prepared_release) = &context.prepared_release {
		let format = context.output_format;
		let cohort_selector = context
			.prepared_cohort
			.as_ref()
			.unwrap_or(&monochange_core::cohort::CohortSelector::Default);

		return match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				let manifest = build_release_manifest(cli_command, prepared_release, None);
				let sections = ReleaseCliJsonSections {
					releases: &context.release_requests,
					release_request: context.release_request.as_ref(),
					issue_comments: &context.issue_comment_plans,
					release_commit: context.release_commit_report.as_ref(),
					package_publish: context.package_publish_report.as_ref(),
					publish_rate_limits: context.rate_limit_report.as_ref(),

					file_diffs: if context.show_diff {
						&context.prepared_file_diffs
					} else {
						&[]
					},

					commands: &context.command_results,
				};

				// A `serde_json::Value` sorts its fields, so a manifest that gets no
				// additions is rendered directly to keep its own order.
				if sections.is_empty()
					&& context.handoff_changesets.is_empty()
					&& context.empty_cohort.is_none()
					&& context.current_release_request.is_none()
				{
					return render_release_manifest_json_for_cohort(
						format,
						&manifest,
						cohort_selector,
					);
				}

				let mut value = render_release_cli_command_json_value_for_cohort(
					&manifest,
					cohort_selector,
					&sections,
				);

				cohort::insert_handoff_changesets(&mut value, &context.handoff_changesets);

				if let Some(object) = value.as_object_mut() {
					if !context.release_requests.is_empty() {
						object.insert(
							"releases".to_string(),
							cohort::release_requests_json(
								&context.release_requests,
								context.latest_policy.as_ref(),
							),
						);
					}

					if let Some(report) = &context.empty_cohort {
						object.insert("empty_cohort".to_string(), json!(report));
					}

					if let Some(number) = context.current_release_request {
						object.insert(
							"current_release_request".to_string(),
							json!({ "cohort": cohort_selector.id(), "number": number }),
						);
					}
				}

				format.render_json_value(&value, "release command output")
			}
			OutputFormat::Markdown => Ok(render_cli_command_markdown_result(cli_command, context)),
			OutputFormat::Text => Ok(render_cli_command_result(cli_command, context)),
		};
	}

	if let Some(evaluation) = &context.changeset_policy_evaluation {
		let format = context.output_format;

		let rendered = match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				if context.affected_cohorts.is_empty() && context.uncovered_cohorts.is_empty() {
					format.render_json_value(evaluation, "changeset policy evaluation")?
				} else {
					let mut value = serde_json::to_value(evaluation).map_err(|error| {
						MonochangeError::Config(format!(
							"failed to serialize changeset policy evaluation: {error}"
						))
					})?;

					if let Some(object) = value.as_object_mut() {
						object.insert(
							"affected_cohorts".to_string(),
							serde_json::to_value(&context.affected_cohorts).unwrap_or_default(),
						);
						object.insert(
							"uncovered_cohorts".to_string(),
							serde_json::to_value(&context.uncovered_cohorts).unwrap_or_default(),
						);
					}

					format.render_json_value(&value, "changeset policy evaluation")?
				}
			}
			OutputFormat::Markdown | OutputFormat::Text => {
				render_cli_command_result(cli_command, context)
			}
		};

		return maybe_fail_enforced_changeset_policy(evaluation, context.quiet, rendered);
	}

	if let Some(report) = &context.changeset_diagnostics {
		let format = context.output_format;

		let rendered = match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				format.render_json_value(report, "changeset diagnostics")?
			}
			OutputFormat::Markdown | OutputFormat::Text => render_changeset_diagnostics(report),
		};

		return Ok(rendered);
	}

	if let Some(report) = &context.retarget_report {
		let format = context.output_format;

		let rendered = match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				format.render_json_value(report, "retarget report")?
			}
			OutputFormat::Markdown | OutputFormat::Text => render_retarget_release_report(report),
		};

		return Ok(rendered);
	}

	if let Some(report) = &context.sync_report {
		let format = context.output_format;
		let is_sync_request_command = cli_command
			.steps
			.iter()
			.any(|step| matches!(step, CliStepDefinition::OpenSyncRequest { .. }));

		let rendered = match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				if is_sync_request_command
					|| context.release_request.is_some()
					|| context.release_request_result.is_some()
				{
					format.render_json_value(
						&json!({
							"sync": report,
							"release_request": context.release_request,
							"release_request_result": context.release_request_result,
						}),
						"sync release report",
					)?
				} else {
					release_cut::render_sync_release_report(report, format)?
				}
			}
			OutputFormat::Markdown | OutputFormat::Text => {
				let mut text = release_cut::render_sync_release_report(report, format)?;
				if let Some(request_result) = &context.release_request_result {
					text.push_str("\n- sync request: ");
					text.push_str(request_result);
				}
				text
			}
		};

		return Ok(rendered);
	}

	if let Some(report) = &context.package_publish_report {
		let format = context.output_format;

		let rendered = match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				render_publish_command_json(
					format,
					Some(report),
					context.rate_limit_report.as_ref(),
					context.published_cohort.as_deref(),
				)?
			}
			OutputFormat::Markdown => render_cli_command_markdown_result(cli_command, context),
			OutputFormat::Text => render_cli_command_result(cli_command, context),
		};

		return Ok(rendered);
	}

	if let Some(report) = &context.rate_limit_report {
		if let Some(ci_renderer) = requested_ci_renderer(&context.last_step_inputs)? {
			return render_publish_rate_limit_ci_snippet(report, ci_renderer);
		}

		let format = context.output_format;

		let rendered = match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				render_publish_command_json(
					format,
					None,
					Some(report),
					context.published_cohort.as_deref(),
				)?
			}
			OutputFormat::Markdown | OutputFormat::Text => {
				render_cli_command_result(cli_command, context)
			}
		};

		return Ok(rendered);
	}

	if context.release_request.is_some()
		|| context.release_request_result.is_some()
		|| context.cut_context.skips_release()
	{
		let format = context.output_format;
		return match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				render_release_request_json(cli_command, context, dry_run)
			}
			OutputFormat::Markdown => Ok(render_cli_command_markdown_result(cli_command, context)),
			OutputFormat::Text => Ok(render_cli_command_result(cli_command, context)),
		};
	}

	if has_release_automation_results(context) {
		let format = context.output_format;

		return match format {
			OutputFormat::Json | OutputFormat::JsonMin => {
				let mut value = serde_json::Map::new();
				if let Some(cohort) = &context.published_cohort {
					value.insert("cohort".to_string(), json!(cohort));
				}

				value.insert(
					"releases".to_string(),
					cohort::release_requests_json(
						&context.release_requests,
						context.latest_policy.as_ref(),
					),
				);
				value.insert(
					"issue_comments".to_string(),
					serde_json::json!(context.issue_comment_plans),
				);
				if !context.command_results.is_empty() {
					value.insert(
						"commands".to_string(),
						serde_json::json!(context.command_results),
					);
				}

				format.render_json_value(&value, "release automation result")
			}
			OutputFormat::Markdown | OutputFormat::Text => {
				Ok(render_cli_command_result(cli_command, context))
			}
		};
	}
	if matches!(
		context.output_format,
		OutputFormat::Json | OutputFormat::JsonMin
	) && output.is_none()
		&& !context.command_results.is_empty()
	{
		return context.output_format.render_json_value(
			&serde_json::json!({
				"command": cli_command.name,
				"dry_run": dry_run,
				"commands": context.command_results,
			}),
			"command results",
		);
	}

	if !context.command_logs.is_empty() {
		let is_json = matches!(
			context.output_format,
			OutputFormat::Json | OutputFormat::JsonMin
		);
		let opens_release_request = cli_command
			.steps
			.iter()
			.any(|step| matches!(step, CliStepDefinition::OpenReleaseRequest { .. }));

		// A banner update without an open cut only leaves a log line.
		if is_json && opens_release_request {
			return render_release_request_json(cli_command, context, dry_run);
		}

		return Ok(render_cli_command_result(cli_command, context));
	}

	Ok(output.unwrap_or_else(|| {
		let mut report = TextReport::new(TextTheme::for_stdout());
		render_completed_summary(&mut report, cli_command, dry_run);
		report.render()
	}))
}

/// Render what `OpenReleaseRequest` did in a run without a prepared release.
fn render_release_request_json(
	cli_command: &CliCommandDefinition,
	context: &CliContext,
	dry_run: bool,
) -> MonochangeResult<String> {
	let mut value = json!({
		"command": cli_command.name,
		"dry_run": dry_run,
		"release_request": context.release_request,
		"release_request_result": context.release_request_result,
		"active_cut_pr": context.cut_context.active_cut_pr,
		"command_logs": context.command_logs,
	});

	if let Some(cut) = &context.cut_context.untagged_cut
		&& let Some(fields) = value.as_object_mut()
	{
		fields.insert("untagged_cut".to_string(), json!(cut));
	}

	context
		.output_format
		.render_json_value(&value, "release request result")
}

/// Provider releases and issue comments can be produced from a committed
/// release record, without a prepared release in this run.
fn has_release_automation_results(context: &CliContext) -> bool {
	!context.release_requests.is_empty()
		|| !context.release_results.is_empty()
		|| !context.issue_comment_plans.is_empty()
		|| !context.issue_comment_results.is_empty()
}
// patch-coverage:ignore-end
#[cfg(test)]
#[path = "__tests__/cli_runtime_tests.rs"]
mod tests;
