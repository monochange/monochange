//! The `ci check` subcommand.
//!
//! `decide` is only as safe as the `[ci]` configuration behind it: a root
//! package that no longer exists, a glob that matches nothing, or a workflow
//! that references a job id nobody configured all silently narrow CI coverage.
//! `ci check` fails with the full list of those problems instead.

use std::path::Path;

use clap::ArgMatches;
use monochange_config::CiDefault;
use monochange_config::CiJobPackage;
use monochange_config::CiSettings;
use monochange_config::load_ci_settings;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use regex::Regex;

use super::args;
use super::graph::WorkspaceGraph;
use super::graph::build_workspace_graph;
use super::graph::glob_match;

/// One configuration problem reported by `ci check`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CiCheckProblem {
	kind: &'static str,
	message: String,
}

/// Validate `[ci]` configuration and optional workflow wiring.
pub(super) fn run_ci_check_subcommand(
	root: &Path,
	matches: &ArgMatches,
) -> MonochangeResult<String> {
	let settings = load_ci_settings(root)?;
	super::emit_ci_deprecation_warnings(&settings);
	let graph = build_workspace_graph(root)?;
	let problems = collect_problems(root, &settings, &graph, matches);

	if problems.is_empty() {
		return render_success(&settings, &graph, matches);
	}

	let rendered = render_problems(&problems, matches);

	Err(MonochangeError::Diagnostic(rendered))
}

/// Collect every configuration problem in one pass.
fn collect_problems(
	root: &Path,
	settings: &CiSettings,
	graph: &WorkspaceGraph,
	matches: &ArgMatches,
) -> Vec<CiCheckProblem> {
	let mut problems = Vec::new();
	let identifiers = graph.package_identifiers();
	let tracked_files = tracked_files(root);

	for (job_id, job) in &settings.jobs {
		if !is_kebab_case(job_id) {
			problems.push(CiCheckProblem {
				kind: "job-id",
				message: format!("job id `{job_id}` is not kebab-case"),
			});
		}

		if job.packages.is_empty() && job.paths.is_empty() && !job.always {
			problems.push(CiCheckProblem {
				kind: "empty-job",
				message: format!(
					"job `{job_id}` sets none of `packages`, `paths`, or `always`; it would never run"
				),
			});
		}

		problems.extend(package_problems(job_id, &job.packages, &identifiers));
		problems.extend(path_problems(job_id, &job.paths, &tracked_files));
	}

	problems.extend(workflow_problems(root, settings, matches));

	problems
}

/// Validate one job's root package entries.
fn package_problems(
	job_id: &str,
	packages: &[CiJobPackage],
	identifiers: &[String],
) -> Vec<CiCheckProblem> {
	packages
		.iter()
		.filter_map(|entry| {
			let matched = identifiers
				.iter()
				.any(|identifier| glob_match(identifier, &entry.name));

			if matched {
				return None;
			}

			Some(CiCheckProblem {
				kind: "package",
				message: if entry.name.contains('*') || entry.name.contains('?') {
					format!(
						"job `{job_id}` package glob `{}` matches zero workspace packages",
						entry.name
					)
				} else {
					format!("job `{job_id}` names unknown root package `{}`", entry.name)
				},
			})
		})
		.collect()
}

/// Validate one job's path entries against the tracked file list.
fn path_problems(job_id: &str, paths: &[String], tracked_files: &[String]) -> Vec<CiCheckProblem> {
	paths
		.iter()
		.filter_map(|entry| {
			let matched = tracked_files.iter().any(|file| glob_match(file, entry));

			if matched {
				return None;
			}

			Some(CiCheckProblem {
				kind: "path",
				message: format!("job `{job_id}` path glob `{entry}` matches zero tracked files"),
			})
		})
		.collect()
}

/// Compare workflow references against configured job ids.
fn workflow_problems(
	root: &Path,
	settings: &CiSettings,
	matches: &ArgMatches,
) -> Vec<CiCheckProblem> {
	let Some(workflows) = matches.get_many::<String>("workflow") else {
		return Vec::new();
	};

	let mut problems = Vec::new();
	let mut referenced: Vec<String> = Vec::new();

	for relative in workflows {
		let path = root.join(relative.as_str());

		match std::fs::read_to_string(&path) {
			Ok(contents) => {
				problems.extend(fail_safe_problems(relative, &contents, settings));
				referenced.extend(referenced_job_ids(&contents));
			}

			Err(error) => {
				problems.push(CiCheckProblem {
					kind: "workflow",
					message: format!("could not read workflow `{}`: {error}", path.display()),
				});
			}
		}
	}

	referenced.sort();
	referenced.dedup();

	for job_id in &referenced {
		if !settings.jobs.contains_key(job_id) {
			problems.push(CiCheckProblem {
				kind: "workflow",
				message: format!(
					"workflow references job `{job_id}` through `decisions` but `[ci.jobs.{job_id}]` is not configured"
				),
			});
		}
	}

	for job_id in settings.jobs.keys() {
		if !referenced.contains(job_id) {
			problems.push(CiCheckProblem {
				kind: "workflow",
				message: format!(
					"configured job `{job_id}` is never referenced by the scanned workflows"
				),
			});
		}
	}

	problems
}

/// Extract job ids referenced through the `decisions` output.
///
/// Matches `fromJSON(needs.<job>.outputs.decisions)['<id>']` and the dot
/// accessor form; a plain regex scan is enough because workflow expressions
/// are line-oriented.
static DECISIONS_BRACKET_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
	Regex::new(r#"fromJSON\(needs\.([A-Za-z0-9_-]+)\.outputs\.decisions\)\[['"]([^'"]+)['"]\]"#)
		.unwrap_or_else(|error| panic!("decisions bracket regex must compile: {error}"))
});
static DECISIONS_DOT_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
	Regex::new(r"fromJSON\(needs\.([A-Za-z0-9_-]+)\.outputs\.decisions\)\.([A-Za-z0-9_-]+)")
		.unwrap_or_else(|error| panic!("decisions dot regex must compile: {error}"))
});
static NEEDS_DECISIONS_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
	Regex::new(r"needs\.([A-Za-z0-9_-]+)\.outputs\.decisions")
		.unwrap_or_else(|error| panic!("decisions needs regex must compile: {error}"))
});
static WORKFLOW_IF_KEY_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
	Regex::new(r"^(\s*)(?:-\s+)?if:\s*(.*)$")
		.unwrap_or_else(|error| panic!("workflow if regex must compile: {error}"))
});

fn referenced_job_ids(workflow_text: &str) -> Vec<String> {
	let mut ids: Vec<String> = DECISIONS_BRACKET_RE
		.captures_iter(workflow_text)
		.filter_map(|captures| captures.get(2).map(|id| id.as_str().to_string()))
		.collect();

	ids.extend(
		DECISIONS_DOT_RE
			.captures_iter(workflow_text)
			.filter_map(|captures| captures.get(2).map(|id| id.as_str().to_string())),
	);

	ids
}

/// Require every `decisions` reference to carry the guards matching its job default.
///
/// - `default = "run"` and `always = true` jobs fail open on gate errors and
///   run on `run-all`:
///   `!cancelled() && (needs.<gate>.result != 'success' || needs.<gate>.outputs.run-all == 'true' || fromJSON(needs.<gate>.outputs.decisions)['<id>'])`
/// - `default = "skip"` jobs stay skipped when the gate fails:
///   `!cancelled() && needs.<gate>.result == 'success' && fromJSON(needs.<gate>.outputs.decisions)['<id>']`
fn fail_safe_problems(
	workflow: &str,
	contents: &str,
	settings: &CiSettings,
) -> Vec<CiCheckProblem> {
	let bracket = &*DECISIONS_BRACKET_RE;
	let dot = &*DECISIONS_DOT_RE;
	let needs_decisions = &*NEEDS_DECISIONS_RE;

	workflow_conditions(contents)
		.into_iter()
		.flat_map(|condition| {
			let mut refs: Vec<(String, Option<String>)> = bracket
				.captures_iter(&condition.expression)
				.filter_map(|captures| {
					Some((
						captures.get(1)?.as_str().to_string(),
						Some(captures.get(2)?.as_str().to_string()),
					))
				})
				.collect();

			refs.extend(
				dot.captures_iter(&condition.expression)
					.filter_map(|captures| {
						Some((
							captures.get(1)?.as_str().to_string(),
							Some(captures.get(2)?.as_str().to_string()),
						))
					}),
			);

			if refs.is_empty() {
				refs.extend(
					needs_decisions
						.captures_iter(&condition.expression)
						.filter_map(|captures| Some((captures.get(1)?.as_str().to_string(), None))),
				);
			}

			refs.sort();
			refs.dedup();

			refs.into_iter()
				.filter_map(|(gate, job_id)| {
					validate_condition_for_job(
						workflow,
						&condition,
						&gate,
						job_id.as_deref(),
						settings,
					)
				})
				.collect::<Vec<_>>()
		})
		.collect()
}

/// Validate one `if:` expression against the expected guards for `job_id`.
fn validate_condition_for_job(
	workflow: &str,
	condition: &WorkflowCondition,
	gate: &str,
	job_id: Option<&str>,
	settings: &CiSettings,
) -> Option<CiCheckProblem> {
	let is_default_skip = job_id.map_or(settings.default == CiDefault::Skip, |id| {
		settings
			.jobs
			.get(id)
			.map_or(settings.default == CiDefault::Skip, |job| {
				!job.always && job.default.unwrap_or(settings.default) == CiDefault::Skip
			})
	});
	let id_label = job_id.unwrap_or("<id>");

	if is_default_skip {
		validate_default_skip_condition(workflow, condition, gate, id_label)
	} else {
		validate_default_run_condition(workflow, condition, gate, id_label)
	}
}

/// Validate an `if:` expression for a `default = "run"` or `always = true` job.
fn validate_default_run_condition(
	workflow: &str,
	condition: &WorkflowCondition,
	gate: &str,
	job_id: &str,
) -> Option<CiCheckProblem> {
	let run_all = format!("needs.{gate}.outputs.run-all == 'true'");
	let gate_result = format!("needs.{gate}.result != 'success'");
	let has_status_override = mentions_guard(&condition.expression, "always()")
		|| mentions_guard(&condition.expression, "!cancelled()");
	let mut missing = Vec::new();

	if !has_status_override {
		missing.push("a status-check override (`always()` or `!cancelled()`)".to_string());
	}

	if !mentions_guard(&condition.expression, &gate_result) {
		missing.push(format!("`{gate_result}`"));
	}

	if !mentions_guard(&condition.expression, &run_all) {
		missing.push(format!("`{run_all}`"));
	}

	if missing.is_empty() {
		return None;
	}

	let expected = format!(
		"!cancelled() && (needs.{gate}.result != 'success' || needs.{gate}.outputs.run-all == 'true' || fromJSON(needs.{gate}.outputs.decisions)['{job_id}'])"
	);

	Some(CiCheckProblem {
		kind: "workflow",
		message: format!(
			"workflow `{workflow}` line {} gates on `needs.{gate}.outputs.decisions` without {}; expected: `{expected}`",
			condition.line,
			missing.join(" and ")
		),
	})
}

/// Validate an `if:` expression for a `default = "skip"` (non-`always`) job.
fn validate_default_skip_condition(
	workflow: &str,
	condition: &WorkflowCondition,
	gate: &str,
	job_id: &str,
) -> Option<CiCheckProblem> {
	let gate_success = format!("needs.{gate}.result == 'success'");
	let gate_not_success = format!("needs.{gate}.result != 'success'");
	let run_all = format!("needs.{gate}.outputs.run-all == 'true'");
	let mut issues = Vec::new();

	if !mentions_guard(&condition.expression, "!cancelled()") {
		issues.push("missing `!cancelled()`".to_string());
	}

	if !mentions_guard(&condition.expression, &gate_success) {
		issues.push(format!("missing `{gate_success}`"));
	}

	if mentions_guard(&condition.expression, &gate_not_success) {
		issues.push(format!("must not contain `{gate_not_success}`"));
	}

	if mentions_guard(&condition.expression, &run_all) {
		issues.push(format!("must not contain `{run_all}`"));
	}

	if condition.expression.contains("||") {
		issues.push("must combine guards with `&&`, not `||`".to_string());
	}

	if issues.is_empty() {
		return None;
	}

	let expected = format!(
		"!cancelled() && needs.{gate}.result == 'success' && fromJSON(needs.{gate}.outputs.decisions)['{job_id}']"
	);

	Some(CiCheckProblem {
		kind: "workflow",
		message: format!(
			"workflow `{workflow}` line {} gates default-skip job `{job_id}` on `needs.{gate}.outputs.decisions` with invalid guard ({}); expected: `{expected}`",
			condition.line,
			issues.join("; ")
		),
	})
}

/// One workflow `if:` expression and the line it starts on.
struct WorkflowCondition {
	line: usize,
	expression: String,
}

/// Collect `if:` expressions, including folded and literal block scalars.
///
/// Comments and non-`if:` lines are skipped: an `env:` value or a `run:`
/// script that mentions `decisions` is not a gated job and must not trigger a
/// fail-safe problem.
fn workflow_conditions(contents: &str) -> Vec<WorkflowCondition> {
	let if_key = &*WORKFLOW_IF_KEY_RE;
	let mut conditions = Vec::new();
	let mut lines = contents.lines().enumerate().peekable();

	while let Some((index, line)) = lines.next() {
		let Some(captures) = if_key.captures(line) else {
			continue;
		};
		let indent = captures.get(1).map_or(0, |indent| indent.as_str().len());
		let value = captures.get(2).map_or("", |value| value.as_str()).trim();

		if value.is_empty() || value.starts_with('#') {
			continue;
		}

		if !value.starts_with('>') && !value.starts_with('|') {
			conditions.push(WorkflowCondition {
				line: index + 1,
				expression: value.to_string(),
			});
			continue;
		}

		let mut expression = String::new();

		while let Some((_, next)) = lines.peek().copied() {
			let next_indent = next.len() - next.trim_start().len();

			if next.trim().is_empty() {
				lines.next();
				continue;
			}

			if next_indent <= indent {
				break;
			}

			let Some((_, next)) = lines.next() else {
				break;
			};
			let trimmed = next.trim();

			if trimmed.starts_with('#') {
				continue;
			}

			if !expression.is_empty() {
				expression.push(' ');
			}

			expression.push_str(trimmed);
		}

		if !expression.is_empty() {
			conditions.push(WorkflowCondition {
				line: index + 1,
				expression,
			});
		}
	}

	conditions
}

/// Match a guard with either quote style used in workflow expressions.
fn mentions_guard(line: &str, guard: &str) -> bool {
	line.contains(guard) || line.contains(&guard.replace('\'', "\""))
}

/// List files tracked by git, relative to the repository root.
fn tracked_files(root: &Path) -> Vec<String> {
	std::process::Command::new("git")
		.current_dir(root)
		.args(["ls-files"])
		.output()
		.ok()
		.filter(|output| output.status.success())
		.map(|output| {
			String::from_utf8_lossy(&output.stdout)
				.lines()
				.map(ToString::to_string)
				.collect()
		})
		.unwrap_or_default()
}

/// Test whether a job id is lowercase kebab-case.
fn is_kebab_case(job_id: &str) -> bool {
	!job_id.is_empty()
		&& job_id.chars().all(|character| {
			character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
		}) && !job_id.starts_with('-')
		&& !job_id.ends_with('-')
		&& !job_id.contains("--")
}

/// Render the success message for the requested format.
fn render_success(
	settings: &CiSettings,
	graph: &WorkspaceGraph,
	matches: &ArgMatches,
) -> MonochangeResult<String> {
	if args::format_arg(matches) == "json" {
		return serde_json::to_string_pretty(&serde_json::json!({
			"ok": true,
			"jobs": settings.jobs.keys().collect::<Vec<_>>(),
		}))
		.map_err(|error| {
			// patch-coverage:ignore-start -- serializing this json! value cannot fail in practice, and the
			// multi-line terminator carries a zero-count llvm-cov region.
			MonochangeError::Io(format!("failed to serialize check report: {error}"))
		}); // patch-coverage:ignore-end
	}

	Ok(format!(
		"ci configuration valid: {} job(s) checked (graph: {})",
		settings.jobs.len(),
		graph.source_label()
	))
}

/// Render every problem for the requested format.
fn render_problems(problems: &[CiCheckProblem], matches: &ArgMatches) -> String {
	if args::format_arg(matches) == "json" {
		let payload = serde_json::json!({
			"ok": false,
			"problems": problems
				.iter()
				.map(|problem| serde_json::json!({
					"kind": problem.kind,
					"message": problem.message,
				}))
				.collect::<Vec<_>>(),
		});

		return serde_json::to_string(&payload).unwrap_or_else(|_| "{\"ok\":false}".to_string());
	}

	let mut lines = vec![format!("ci check found {} problem(s):", problems.len())];

	lines.extend(
		problems
			.iter()
			.map(|problem| format!("  [{}] {}", problem.kind, problem.message)),
	);

	lines.join("\n")
}
