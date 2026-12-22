use std::collections::BTreeMap;
use std::collections::BTreeSet;

use monochange_analysis::AnalysisConfig;
use monochange_analysis::ChangeFrame;
use monochange_core::CompatibilityAssessment;
use monochange_core::PackageRecord;
use monochange_core::cohort::CrossCohortBumps;
use monochange_graph::CohortHandoff;

use super::*;
use crate::changeset_policy::configuration_package_records;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::first_line_preview;
use crate::output::text::plural;

pub(crate) async fn diagnose_changesets(
	root: &Path,
	requested: &[String],
) -> MonochangeResult<ChangesetDiagnosticsReport> {
	let configuration = load_workspace_configuration(root)?;

	let changeset_paths = if requested.is_empty() {
		discover_changeset_paths(root, false)?
			.into_iter()
			.map(|path| root.join(path))
			.collect::<Vec<_>>()
	} else {
		let mut resolved = Vec::new();

		for path in requested {
			resolved.push(resolve_changeset_path(root, path)?);
		}

		resolved.sort();
		resolved.dedup();
		resolved
	};

	let loaded_changesets = load_diagnostic_changesets(root, &configuration, &changeset_paths)?;

	let mut changesets = build_prepared_changesets(root, loaded_changesets);

	if let Some(source) = configuration.source.as_ref() {
		hosted_sources::configured_hosted_source_adapter(source)
			.enrich_changeset_context(source, &mut changesets)
			.await;
	}

	let requested_changesets = changesets
		.iter()
		.map(|changeset| changeset.path.clone())
		.collect();

	Ok(ChangesetDiagnosticsReport {
		requested_changesets,
		changesets,
	})
}

pub(crate) fn load_diagnostic_changesets(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	changeset_paths: &[PathBuf],
) -> MonochangeResult<Vec<monochange_config::LoadedChangesetFile>> {
	let cohorts = monochange_config::load_declared_cohorts(root)?;
	load_diagnostic_changesets_with_cohorts(root, configuration, &cohorts, changeset_paths)
}

pub(crate) fn load_diagnostic_changesets_with_cohorts(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	cohorts: &[monochange_core::cohort::CohortDefinition],
	changeset_paths: &[PathBuf],
) -> MonochangeResult<Vec<monochange_config::LoadedChangesetFile>> {
	match load_diagnostic_changesets_with_packages(
		configuration,
		cohorts,
		changeset_paths,
		&configuration_package_records(configuration),
	) {
		Ok(loaded_changesets)
			if !diagnostics_need_discovered_package_versions(&loaded_changesets) =>
		{
			Ok(loaded_changesets)
		}
		Ok(_) | Err(_) => {
			let discovery = discover_workspace(root)?;
			load_diagnostic_changesets_with_packages(
				configuration,
				cohorts,
				changeset_paths,
				&discovery.packages,
			)
		}
	}
}

fn load_diagnostic_changesets_with_packages(
	configuration: &monochange_core::WorkspaceConfiguration,
	cohorts: &[monochange_core::cohort::CohortDefinition],
	changeset_paths: &[PathBuf],
	packages: &[PackageRecord],
) -> MonochangeResult<Vec<monochange_config::LoadedChangesetFile>> {
	let changeset_load_context = monochange_config::build_changeset_load_context_with_cohorts(
		configuration,
		packages,
		cohorts,
	);
	changeset_paths
		.iter()
		.map(|path| {
			monochange_config::load_changeset_file_with_context(path, &changeset_load_context)
		})
		.collect()
}

fn diagnostics_need_discovered_package_versions(
	loaded_changesets: &[monochange_config::LoadedChangesetFile],
) -> bool {
	loaded_changesets.iter().any(|changeset| {
		changeset
			.signals
			.iter()
			.any(|signal| signal.explicit_version.is_some() && signal.requested_bump.is_none())
	})
}

#[must_use = "the changeset path result must be checked"]
pub(crate) fn resolve_changeset_path(root: &Path, requested: &str) -> MonochangeResult<PathBuf> {
	let requested_is_absolute = Path::new(requested).is_absolute();

	let normalized = if requested_is_absolute {
		requested.to_string()
	} else {
		normalize_changed_path(requested)
	};

	if normalized.is_empty() {
		return Err(MonochangeError::Config(
			"changeset path cannot be empty".to_string(),
		));
	}

	let candidate = if requested_is_absolute {
		Path::new(requested)
	} else {
		Path::new(&normalized)
	};

	let candidates = if candidate.is_absolute() {
		vec![candidate.to_path_buf()]
	} else {
		let mut candidates = vec![root.join(candidate)];

		if !normalized.starts_with(CHANGESET_DIR) {
			candidates.push(root.join(CHANGESET_DIR).join(candidate));
		}

		candidates
	};

	for candidate in candidates {
		let Some(relative_candidate) = relative_to_root(root, &candidate) else {
			continue;
		};

		if !is_changeset_markdown_path(&relative_candidate.to_string_lossy()) {
			continue;
		}

		if candidate.exists() {
			return Ok(candidate);
		}
	}

	Err(MonochangeError::Config(format!(
		"requested changeset `{requested}` does not exist"
	)))
}

pub(crate) fn render_changeset_diagnostics(report: &ChangesetDiagnosticsReport) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());

	if report.changesets.is_empty() {
		text.summary(Outcome::Neutral, "No matching changesets found", &[]);

		return text.render();
	}

	text.summary(
		Outcome::Neutral,
		&plural(report.changesets.len(), "changeset", "changesets"),
		&[],
	);

	for changeset in &report.changesets {
		text.paragraph(&changeset.path.display().to_string(), Tone::Heading);

		match changeset.summary.as_deref() {
			Some(summary) => text.indented(summary, Tone::Plain),
			None => text.indented("(missing summary)", Tone::Warning),
		}

		if let Some(details) = &changeset.details {
			if text.is_verbose() {
				for line in details.trim().lines() {
					text.indented(line, Tone::Muted);
				}
			} else {
				text.indented(
					&first_line_preview(details, DETAILS_PREVIEW_WIDTH),
					Tone::Muted,
				);
			}
		}

		if !changeset.targets.is_empty() {
			let rows = changeset
				.targets
				.iter()
				.map(|target| {
					vec![
						TableCell::new(target.kind.to_string(), Tone::Muted),
						TableCell::new(&target.id, Tone::Heading),
						TableCell::new(
							target
								.bump
								.map_or_else(|| "auto".to_string(), |bump| bump.to_string()),
							Tone::Value,
						),
						TableCell::new(target.origin.clone(), Tone::Muted),
					]
				})
				.collect::<Vec<_>>();
			text.indented("", Tone::Plain);
			text.nested_table(&rows, 4);

			for target in &changeset.targets {
				if !target.caused_by.is_empty() {
					text.indented(
						&format!("  {} caused by {}", target.id, target.caused_by.join(", ")),
						Tone::Muted,
					);
				}

				if !target.evidence_refs.is_empty() {
					text.indented(
						&format!(
							"  {} evidence {}",
							target.id,
							target.evidence_refs.join(", ")
						),
						Tone::Muted,
					);
				}
			}
		}

		if let Some(context) = &changeset.context {
			let provenance = changeset_provenance(context);

			if !provenance.is_empty() {
				text.indented("", Tone::Plain);
				text.indented(&provenance.join(" · "), Tone::Muted);
			}
		}
	}

	text.render()
}

/// Width of the one-line preview of a changeset's details.
const DETAILS_PREVIEW_WIDTH: usize = 100;

fn changeset_provenance(context: &ChangesetContext) -> Vec<String> {
	let mut provenance = Vec::new();

	if let Some(introduced) = context
		.introduced
		.as_ref()
		.and_then(|revision| revision.commit.as_ref())
	{
		provenance.push(format!("introduced {}", introduced.short_sha));
	}

	if let Some(last_updated) = context
		.last_updated
		.as_ref()
		.and_then(|revision| revision.commit.as_ref())
	{
		provenance.push(format!("last updated {}", last_updated.short_sha));
	}
	let review_request = context
		.introduced
		.as_ref()
		.and_then(|revision| revision.review_request.as_ref())
		.or_else(|| {
			context
				.last_updated
				.as_ref()
				.and_then(|revision| revision.review_request.as_ref())
		});

	if let Some(review_request) = review_request {
		provenance.push(match &review_request.url {
			Some(url) => format!("review {} ({url})", review_request.id),
			None => format!("review {}", review_request.id),
		});
	}

	if !context.related_issues.is_empty() {
		provenance.push(format!(
			"related {}",
			context
				.related_issues
				.iter()
				.map(|issue| issue.id.as_str())
				.collect::<Vec<_>>()
				.join(", ")
		));
	}

	provenance
}

#[must_use = "the discovery result must be checked"]
pub(crate) fn discover_changeset_paths(
	root: &Path,
	allow_empty: bool,
) -> MonochangeResult<Vec<PathBuf>> {
	let changeset_dir = root.join(CHANGESET_DIR);

	if !changeset_dir.exists() {
		if allow_empty {
			return Ok(Vec::new());
		}
		return Err(MonochangeError::Config(format!(
			"no markdown changesets found under {CHANGESET_DIR}"
		)));
	}

	let mut changeset_paths = fs::read_dir(&changeset_dir)
		.map_err(|error| {
			MonochangeError::Io(format!(
				"failed to read {}: {error}",
				changeset_dir.display()
			))
		})?
		.filter_map(Result::ok)
		.map(|entry| entry.path())
		.filter(|path| path.extension().and_then(|value| value.to_str()) == Some("md"))
		.collect::<Vec<_>>();

	changeset_paths.sort();

	if changeset_paths.is_empty() && !allow_empty {
		return Err(MonochangeError::Config(format!(
			"no markdown changesets found under {CHANGESET_DIR}"
		)));
	}

	Ok(changeset_paths)
}

pub(crate) fn build_prepared_changesets(
	root: &Path,
	loaded_changesets: Vec<monochange_config::LoadedChangesetFile>,
) -> Vec<PreparedChangeset> {
	let normalized_root = monochange_core::normalize_path(root);
	let relative_paths = loaded_changesets
		.iter()
		.map(|changeset| {
			changeset
				.path
				.strip_prefix(root)
				.or_else(|_| changeset.path.strip_prefix(&normalized_root))
				.map_or_else(|_| root_relative(root, &changeset.path), Path::to_path_buf)
		})
		.collect::<Vec<_>>();

	let git_contexts = batch_load_changeset_contexts(root, &relative_paths);
	build_prepared_changesets_with_contexts(loaded_changesets, relative_paths, git_contexts)
}

pub(crate) fn spawn_changeset_contexts_load(
	root: &Path,
	relative_paths: Vec<PathBuf>,
) -> std::thread::JoinHandle<Vec<ChangesetContext>> {
	let root = root.to_path_buf();
	std::thread::spawn(move || batch_load_changeset_contexts(&root, &relative_paths))
}

pub(crate) fn build_prepared_changesets_with_contexts(
	loaded_changesets: Vec<monochange_config::LoadedChangesetFile>,
	relative_paths: Vec<PathBuf>,
	git_contexts: Vec<ChangesetContext>,
) -> Vec<PreparedChangeset> {
	let mut git_contexts = git_contexts.into_iter();

	loaded_changesets
		.into_iter()
		.zip(relative_paths)
		.map(|(changeset, relative_path)| {
			PreparedChangeset {
				path: relative_path,
				summary: changeset.summary,
				details: changeset.details,
				targets: changeset
					.targets
					.into_iter()
					.map(|target| {
						let monochange_config::LoadedChangesetTarget {
							id,
							kind,
							bump,
							explicit_version: _,
							origin,
							evidence_refs,
							change_type,
							caused_by,
						} = target;

						PreparedChangesetTarget {
							id,
							kind,
							bump,
							origin,
							evidence_refs,
							change_type,
							caused_by,
						}
					})
					.collect(),
				context: git_contexts.next(),
			}
		})
		.collect()
}

/// Load git context for all changesets in a batched git-log pass instead
/// of 2*N individual subprocess spawns.
#[tracing::instrument(skip_all, fields(count = relative_paths.len()))]
fn batch_load_changeset_contexts(root: &Path, relative_paths: &[PathBuf]) -> Vec<ChangesetContext> {
	if relative_paths.is_empty() {
		return Vec::new();
	}

	// Skip git operations entirely if there's no git repository.
	if !root.join(".git").exists() {
		return relative_paths
			.iter()
			.map(|_| {
				ChangesetContext {
					provider: HostingProviderKind::GenericGit,
					host: None,
					capabilities: HostingCapabilities::default(),
					introduced: None,
					last_updated: None,
					related_issues: Vec::new(),
				}
			})
			.collect();
	}

	let (introduced_map, last_updated_map) = batch_git_log(root, relative_paths);

	relative_paths
		.iter()
		.map(|path| {
			let path_str = path.to_string_lossy();

			ChangesetContext {
				provider: HostingProviderKind::GenericGit,
				host: None,
				capabilities: HostingCapabilities::default(),
				introduced: introduced_map.get(path_str.as_ref()).cloned(),
				last_updated: last_updated_map.get(path_str.as_ref()).cloned(),
				related_issues: Vec::new(),
			}
		})
		.collect()
}

fn run_changeset_git_log(
	root: &Path,
	rev_range: Option<&str>,
	scoped_paths: Option<&[PathBuf]>,
) -> Option<Vec<u8>> {
	let mut command = ProcessCommand::new(monochange_core::git::git_binary());
	command.current_dir(root).args([
		"-c",
		"diff.renames=false",
		"log",
		"--no-renames",
		"--format=%H%x1f%an%x1f%ae%x1f%aI%x1f%cI",
		"--name-status",
		// Existing pending changesets only need the commits that added or updated
		// them. Filtering out deletes, type changes, and other unrelated status
		// records keeps large history scans smaller without changing introduced or
		// last-updated attribution for files still present in `.changeset/`.
		"--diff-filter=AM",
	]);
	if let Some(range) = rev_range {
		command.arg(range);
	}
	command.arg("--");
	match scoped_paths {
		Some(paths) if !paths.is_empty() => {
			for path in paths {
				command.arg(root_relative(root, path));
			}
		}
		_ => {
			command.arg(".changeset/");
		}
	}

	let output = command.output().ok()?;
	output.status.success().then_some(output.stdout)
}

fn linear_history_split_commit(root: &Path) -> Option<String> {
	let output = ProcessCommand::new(monochange_core::git::git_binary())
		.current_dir(root)
		.args(["rev-list", "--parents", "HEAD"])
		.output()
		.ok()?;
	if !output.status.success() {
		return None;
	}
	let stdout = std::str::from_utf8(&output.stdout).ok()?;
	let mut commits = Vec::new();
	for line in stdout.lines() {
		let mut iter = line.split_whitespace();
		let sha = iter.next()?;
		let _first_parent = iter.next();
		if iter.next().is_some() {
			// History contains merge commits; keep single-pass ordering.
			return None;
		}
		commits.push(sha);
	}
	if commits.len() < 120 {
		return None;
	}
	// Recent commits carry larger `.changeset/` trees, so splitting at ~30%
	// from HEAD balances diff work across both halves.
	commits
		.get(commits.len() * 3 / 10)
		.map(|sha| (*sha).to_string())
}

/// Run a single `git log` pass (or a 2-way disjoint partition on deep linear
/// histories) covering `.changeset/` and return both the introduced and
/// last-updated revision maps.
#[tracing::instrument(skip_all, fields(count = paths.len()))]
fn batch_git_log(
	root: &Path,
	paths: &[PathBuf],
) -> (
	std::collections::HashMap<String, ChangesetRevision>,
	std::collections::HashMap<String, ChangesetRevision>,
) {
	use std::collections::HashMap;

	if paths.is_empty() {
		return (HashMap::new(), HashMap::new());
	}

	let parallel_ok = paths.len() >= 64
		&& std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get) >= 2;
	if parallel_ok && let Some(mid) = linear_history_split_commit(root) {
		let top_range = format!("{mid}..HEAD");
		let (top, bottom) = std::thread::scope(|scope| {
			let top_handle = scope.spawn(|| run_changeset_git_log(root, Some(&top_range), None));
			let bottom_out = run_changeset_git_log(root, Some(&mid), None);
			let top_out = top_handle.join().ok().flatten();
			(top_out, bottom_out)
		});
		if let (Some(top_bytes), Some(bottom_bytes)) = (top, bottom)
			&& let (Ok(top_str), Ok(bottom_str)) = (
				std::str::from_utf8(&top_bytes),
				std::str::from_utf8(&bottom_bytes),
			) {
			return parse_batch_git_log_chunks(&[top_str, bottom_str], paths);
		}
	}

	let scoped = (paths.len() <= 64).then_some(paths);
	let Some(stdout) = run_changeset_git_log(root, None, scoped) else {
		return (HashMap::new(), HashMap::new());
	};

	parse_batch_git_log_bytes(&stdout, paths)
}

fn parse_batch_git_log_bytes(
	stdout: &[u8],
	paths: &[PathBuf],
) -> (
	std::collections::HashMap<String, ChangesetRevision>,
	std::collections::HashMap<String, ChangesetRevision>,
) {
	use std::collections::HashMap;

	let Ok(stdout) = std::str::from_utf8(stdout) else {
		return (HashMap::new(), HashMap::new());
	};
	parse_batch_git_log_output(stdout, paths)
}

fn parse_batch_git_log_output(
	stdout: &str,
	paths: &[PathBuf],
) -> (
	std::collections::HashMap<String, ChangesetRevision>,
	std::collections::HashMap<String, ChangesetRevision>,
) {
	parse_batch_git_log_chunks(&[stdout], paths)
}

fn parse_batch_git_log_chunks(
	chunks: &[&str],
	paths: &[PathBuf],
) -> (
	std::collections::HashMap<String, ChangesetRevision>,
	std::collections::HashMap<String, ChangesetRevision>,
) {
	use std::borrow::Cow;
	use std::collections::HashMap;
	use std::collections::HashSet;

	let wanted_owned: Vec<Cow<'_, str>> = paths.iter().map(|p| p.to_string_lossy()).collect();
	let wanted_paths: HashSet<&str> = wanted_owned.iter().map(Cow::as_ref).collect();

	// Parse the git log output. Format is blocks separated by blank lines:
	// <sha>\x1f<name>\x1f<email>\x1f<author_date>\x1f<commit_date>
	// <status>\t<filename>
	//
	// (blank line between commits)
	let mut introduced = HashMap::with_capacity(wanted_paths.len());
	let mut last_updated = HashMap::with_capacity(wanted_paths.len());

	for stdout in chunks {
		let mut current_fields: Option<[&str; 5]> = None;

		for line in stdout.lines() {
			let trimmed = line.trim();

			if trimmed.is_empty() {
				continue;
			}

			if trimmed.contains('\u{1f}') {
				let mut parts = trimmed.split('\u{1f}');
				current_fields = match (
					parts.next(),
					parts.next(),
					parts.next(),
					parts.next(),
					parts.next(),
					parts.next(),
				) {
					(
						Some(sha),
						Some(author_name),
						Some(author_email),
						Some(authored_at),
						Some(committed_at),
						None,
					) => Some([sha, author_name, author_email, authored_at, committed_at]),
					_ => None,
				};
				continue;
			}

			let Some([sha, author_name, author_email, authored_at, committed_at]) = current_fields
			else {
				continue;
			};

			let Some((status, file_path)) = trimmed.split_once('\t') else {
				continue;
			};

			if !wanted_paths.contains(file_path) {
				continue;
			}

			let needs_last_updated = !last_updated.contains_key(file_path);
			let is_added = status == "A";
			if !needs_last_updated && !is_added {
				continue;
			}

			let revision = ChangesetRevision {
				actor: Some(HostedActorRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					id: None,
					login: None,
					display_name: Some(author_name.to_string()),
					url: None,
					source: HostedActorSourceKind::CommitAuthor,
				}),
				commit: Some(HostedCommitRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					sha: sha.to_string(),
					short_sha: short_commit_sha(sha),
					url: None,
					author_name: Some(author_name.to_string()),
					author_email: Some(author_email.to_string()),
					authored_at: Some(authored_at.to_string()),
					committed_at: Some(committed_at.to_string()),
				}),
				review_request: None,
			};

			if needs_last_updated && is_added {
				let key = file_path.to_string();
				last_updated.insert(key.clone(), revision.clone());
				introduced.insert(key, revision);
			} else if needs_last_updated {
				last_updated.insert(file_path.to_string(), revision);
			} else if is_added {
				introduced.insert(file_path.to_string(), revision);
			}
		}
	}

	(introduced, last_updated)
}

pub(crate) fn short_commit_sha(sha: &str) -> String {
	sha.chars().take(7).collect()
}

/// Whether planning compares source code to find changes that need a larger
/// bump.
///
/// The comparison may refresh git's index and store snapshots of uncommitted
/// files in the git object database, so read-only commands skip it.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum SourceAnalysis {
	Run,
	Skip,
}

#[tracing::instrument(skip_all)]
pub(crate) fn build_release_plan_from_signals_for_cohort(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	discovery: &DiscoveryReport,
	change_signals: &[ChangeSignal],
	source_analysis: SourceAnalysis,
) -> MonochangeResult<(ReleasePlan, Vec<CohortHandoff>)> {
	if !loaded.has_cohorts() {
		return build_release_plan_from_signals_inner(
			&loaded.configuration,
			discovery,
			change_signals,
			source_analysis,
			None,
		);
	}

	let mut package_cohorts = BTreeMap::new();
	let mut package_labels = BTreeMap::new();

	for package in &discovery.packages {
		let config_id = package
			.metadata
			.get("config_id")
			.map_or(package.name.as_str(), String::as_str);
		let cohort_id = loaded.cohort_for_package(config_id);
		package_cohorts.insert(package.id.clone(), cohort_id.to_string());
		package_labels.insert(package.id.clone(), config_id.to_string());
	}

	let cross_cohort_bumps = loaded
		.cohorts
		.iter()
		.map(|cohort| (cohort.id.clone(), cohort.cross_cohort_bumps))
		.collect();
	let scope = monochange_graph::CohortPropagationScope {
		package_cohorts: &package_cohorts,
		package_labels: &package_labels,
	};

	build_release_plan_from_signals_inner(
		&loaded.configuration,
		discovery,
		change_signals,
		source_analysis,
		Some((&scope, &cross_cohort_bumps)),
	)
}

fn build_release_plan_from_signals_inner(
	configuration: &monochange_core::WorkspaceConfiguration,
	discovery: &DiscoveryReport,
	change_signals: &[ChangeSignal],
	source_analysis: SourceAnalysis,
	cohort_rules: Option<(
		&monochange_graph::CohortPropagationScope<'_>,
		&BTreeMap<String, CrossCohortBumps>,
	)>,
) -> MonochangeResult<(ReleasePlan, Vec<CohortHandoff>)> {
	#[cfg(feature = "cargo")]
	let rust_provider = RustSemverProvider;
	#[cfg(feature = "cargo")]
	let providers: [&dyn CompatibilityProvider; 1] = [&rust_provider];
	#[cfg(feature = "cargo")]
	let compatibility_evidence = collect_assessments(&providers, &discovery.packages, change_signals);
	#[cfg(not(feature = "cargo"))]
	let compatibility_evidence = Vec::new();

	let (semantic_evidence, semantic_warnings) = match source_analysis {
		SourceAnalysis::Run => {
			semantic_compatibility_evidence(
				&discovery.workspace_root,
				configuration,
				&discovery.packages,
				change_signals,
			)
		}
		SourceAnalysis::Skip => (Vec::new(), Vec::new()),
	};
	let mut compatibility_evidence = compatibility_evidence;
	compatibility_evidence.extend(semantic_evidence);

	let (compatibility_evidence, advisory_warnings) =
		enforce_classification_policy(configuration, change_signals, compatibility_evidence);
	let bump_propagations =
		monochange_config::package_bump_propagations(configuration, &discovery.packages);

	let (mut plan, handoffs) = if let Some((scope, cross_cohort_bumps)) = cohort_rules {
		let planned = monochange_graph::build_release_plan_with_cohort_handoffs(
			&discovery.workspace_root,
			&discovery.packages,
			&discovery.dependencies,
			&discovery.version_groups,
			change_signals,
			&compatibility_evidence,
			configuration.defaults.parent_bump,
			&bump_propagations,
			configuration.defaults.strict_version_conflicts,
			scope,
			cross_cohort_bumps,
		)?;

		(planned.plan, planned.handoffs)
	} else {
		let plan = build_release_plan(
			&discovery.workspace_root,
			&discovery.packages,
			&discovery.dependencies,
			&discovery.version_groups,
			change_signals,
			&compatibility_evidence,
			configuration.defaults.parent_bump,
			&bump_propagations,
			configuration.defaults.strict_version_conflicts,
		)?;

		(plan, Vec::new())
	};

	plan.warnings.extend(semantic_warnings);
	plan.warnings.extend(advisory_warnings);

	Ok((plan, handoffs))
}

/// Keep compatibility evidence out of release planning for packages whose
/// classification is advisory, and warn when that evidence would have raised
/// the changeset bump.
///
/// # Why this exists
///
/// `classification_enforced = false` promises that classified `SemVer` evidence
/// cannot decide a release on its own, yet the planner escalates every
/// assessment it receives, so a patch changeset released as breaking whenever
/// the branch diff carried an export rename. Withholding the evidence keeps
/// the changeset in charge for advisory packages, while the warning records
/// what the evidence suggested so the bump can still be raised by hand.
fn enforce_classification_policy(
	configuration: &monochange_core::WorkspaceConfiguration,
	change_signals: &[ChangeSignal],
	evidence: Vec<CompatibilityAssessment>,
) -> (Vec<CompatibilityAssessment>, Vec<String>) {
	let requested_by_package = change_signals
		.iter()
		.filter_map(|signal| {
			signal
				.requested_bump
				.map(|bump| (signal.package_id.as_str(), bump))
		})
		.collect::<BTreeMap<_, _>>();
	let mut kept = Vec::new();
	let mut advisory_severity_by_package = BTreeMap::<String, BumpSeverity>::new();

	for assessment in evidence {
		// Packages without a configured identity keep the default enforced
		// policy, matching `unwrap_or(true)` in the identity resolver.
		let enforced = configuration
			.effective_release_identity(&assessment.package_id)
			.is_none_or(|identity| identity.classification_enforced);

		if enforced {
			kept.push(assessment);
			continue;
		}

		let severity = advisory_severity_by_package
			.entry(assessment.package_id.clone())
			.or_insert(BumpSeverity::None);

		if assessment.severity > *severity {
			*severity = assessment.severity;
		}
	}

	let mut warnings = Vec::new();

	for (package_id, severity) in advisory_severity_by_package {
		let requested = requested_by_package
			.get(package_id.as_str())
			.copied()
			.unwrap_or(BumpSeverity::Patch);

		if severity > requested {
			warnings.push(format!(
				"compatibility evidence suggests a {severity} release for `{package_id}` but classification is advisory (`classification_enforced = false`); the changeset bump was kept",
			));
		}
	}

	(kept, warnings)
}

fn semantic_compatibility_evidence(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	packages: &[PackageRecord],
	change_signals: &[ChangeSignal],
) -> (Vec<CompatibilityAssessment>, Vec<String>) {
	let frame = match ChangeFrame::detect(root) {
		Ok(frame) => frame,
		Err(error) => {
			if !root.join(".git").exists() {
				return (Vec::new(), Vec::new());
			}
			return (
				Vec::new(),
				vec![format!(
					"semantic SemVer analysis was skipped because the change frame could not be detected: {error}"
				)],
			);
		}
	};

	let changed_files = semantic_guardrail_pathspecs(configuration)
		.map_or_else(
			|| frame.changed_files(root),
			|pathspecs| frame.changed_files_for_paths(root, &pathspecs),
		)
		.unwrap_or_default();

	if !has_semantic_guardrail_candidate(&changed_files) {
		return (Vec::new(), Vec::new());
	}

	let session = monochange_analysis::AnalysisSession::new_with_configuration(
		root,
		configuration.clone(),
		AnalysisConfig::default(),
	);
	let analysis = match session.analyze(&frame) {
		Ok(analysis) => analysis,
		Err(error) => {
			return (
				Vec::new(),
				vec![format!(
					"semantic SemVer analysis was skipped because semantic analysis failed: {error}"
				)],
			);
		}
	};
	let changeset_packages = change_signals
		.iter()
		.map(|signal| signal.package_id.as_str())
		.collect::<BTreeSet<_>>();
	let semantic_package_targets = semantic_package_targets(packages, &changeset_packages);
	let mut warnings = Vec::new();
	let evidence = analysis
		.package_analyses
		.values()
		.filter_map(|package_analysis| {
			let Some(target_package_id) = semantic_package_targets
				.get(package_analysis.package_id.as_str())
				.map(String::as_str)
			else {
				if !package_analysis.semantic_changes.is_empty() {
					warnings.push(format!(
						"semantic SemVer analysis found changes for `{}` but no pending changeset targets that package",
						package_analysis.package_id
					));
				}
				return None;
			};
			let analyzer_id = package_analysis
				.analyzer_id
				.as_deref()
				.unwrap_or("semantic-analysis");
			let provider_id = format!("semantic-analysis:{analyzer_id}");
			monochange_semver::semantic_changes_assessment(
				target_package_id,
				&provider_id,
				&package_analysis.semantic_changes,
			)
		})
		.collect();

	(evidence, warnings)
}

pub(crate) fn has_semantic_guardrail_candidate(changed_files: &[PathBuf]) -> bool {
	changed_files.iter().any(|path| {
		let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
			return false;
		};
		matches!(
			extension,
			"cjs"
				| "dart" | "js"
				| "jsx" | "json"
				| "mjs" | "rs"
				| "toml" | "ts"
				| "tsx" | "yaml"
				| "yml"
		)
	})
}

pub(crate) fn semantic_guardrail_pathspecs(
	configuration: &monochange_core::WorkspaceConfiguration,
) -> Option<Vec<PathBuf>> {
	if configuration.packages.is_empty() {
		return None;
	}

	let mut pathspecs = BTreeSet::new();
	for package in &configuration.packages {
		pathspecs.insert(normalized_git_pathspec(&package.path)?);
		for additional in &package.additional_paths {
			pathspecs.insert(literal_glob_pathspec_prefix(additional)?);
		}
	}

	Some(pathspecs.into_iter().collect())
}

fn normalized_git_pathspec(path: &Path) -> Option<PathBuf> {
	let mut normalized = PathBuf::new();
	for component in path.components() {
		match component {
			std::path::Component::CurDir => {}
			std::path::Component::Normal(part) => normalized.push(part),
			std::path::Component::ParentDir
			| std::path::Component::RootDir
			| std::path::Component::Prefix(_) => return None,
		}
	}

	if normalized.as_os_str().is_empty() {
		return None;
	}

	Some(normalized)
}

fn literal_glob_pathspec_prefix(pattern: &str) -> Option<PathBuf> {
	let trimmed = pattern.trim();
	if trimmed.is_empty() || trimmed.starts_with('!') {
		return None;
	}

	let mut prefix = PathBuf::new();
	for segment in trimmed.split('/') {
		if segment.is_empty() || segment == "." {
			continue;
		}
		if segment == ".." {
			return None;
		}
		if segment.contains(['*', '?', '[', '{']) {
			break;
		}
		prefix.push(segment);
	}

	if prefix.as_os_str().is_empty() {
		return None;
	}

	Some(prefix)
}

fn semantic_package_targets(
	packages: &[PackageRecord],
	changeset_packages: &BTreeSet<&str>,
) -> BTreeMap<String, String> {
	let mut targets = BTreeMap::new();

	for package in packages {
		if !changeset_packages.contains(package.id.as_str()) {
			continue;
		}

		targets.insert(package.id.clone(), package.id.clone());
		targets.insert(package.name.clone(), package.id.clone());
	}

	targets
}

pub(crate) fn canonical_change_packages(
	root: &Path,
	package_refs: &[String],
	configuration: &monochange_core::WorkspaceConfiguration,
	packages: &[PackageRecord],
) -> MonochangeResult<Vec<String>> {
	let mut canonical_packages = Vec::new();

	for package_ref in package_refs {
		let canonical_key = if configuration
			.groups
			.iter()
			.any(|group| group.id == *package_ref)
			|| configuration
				.packages
				.iter()
				.any(|package| package.id == *package_ref)
		{
			package_ref.clone()
		} else {
			let package_id = resolve_package_reference(package_ref, root, packages)?;
			let package = packages
				.iter()
				.find(|package| package.id == package_id)
				.ok_or_else(|| {
					MonochangeError::Config(format!("failed to resolve package `{package_ref}`"))
				})?;
			package
				.metadata
				.get("config_id")
				.cloned()
				.unwrap_or_else(|| package.name.clone())
		};

		if !canonical_packages.contains(&canonical_key) {
			canonical_packages.push(canonical_key);
		}
	}

	Ok(canonical_packages)
}

pub(crate) fn released_package_names(
	packages: &[PackageRecord],
	plan: &ReleasePlan,
) -> Vec<String> {
	let package_by_id = packages
		.iter()
		.map(|package| (package.id.as_str(), package))
		.collect::<BTreeMap<_, _>>();
	let mut released_packages = plan
		.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
		.filter_map(|decision| {
			package_by_id
				.get(decision.package_id.as_str())
				.map(|package| package.name.clone())
		})
		.collect::<Vec<_>>();
	released_packages.sort();
	released_packages.dedup();
	released_packages
}

pub type PackageChangelogTargets = BTreeMap<String, ChangelogTarget>;
pub type GroupChangelogTargets = BTreeMap<String, ChangelogTarget>;

pub(crate) fn resolve_changelog_targets(
	configuration: &monochange_core::WorkspaceConfiguration,
	packages: &[PackageRecord],
) -> MonochangeResult<(PackageChangelogTargets, GroupChangelogTargets)> {
	let mut package_targets = BTreeMap::new();
	let mut group_targets = BTreeMap::new();

	for package_definition in &configuration.packages {
		let package_id =
			resolve_package_reference(&package_definition.id, &configuration.root_path, packages)?;
		if let Some(changelog_path) = &package_definition.changelog {
			package_targets.insert(
				package_id,
				ChangelogTarget {
					path: resolve_config_path(&configuration.root_path, &changelog_path.path),
					format: changelog_path.format,
					initial_header: changelog_path.initial_header.clone(),
				},
			);
			continue;
		}
		if let Some(group) = configuration.group_for_package(&package_definition.id)
			&& let Some(group_changelog) = &group.changelog
			&& configuration.is_package_prerelease_detached(&package_definition.id, &group.id)
		{
			let pkg_cfg = configuration.effective_package_prerelease(&package_definition.id);
			if pkg_cfg.enabled && pkg_cfg.release_notes && !pkg_cfg.changelog {
				package_targets.insert(
					package_id,
					ChangelogTarget {
						path: resolve_config_path(
							&configuration.root_path,
							&package_definition.path.join("CHANGELOG.md"),
						),
						format: group_changelog.format,
						initial_header: None,
					},
				);
			}
		}
	}

	for group_definition in &configuration.groups {
		let Some(changelog_path) = &group_definition.changelog else {
			continue;
		};
		group_targets.insert(
			group_definition.id.clone(),
			ChangelogTarget {
				path: resolve_config_path(&configuration.root_path, &changelog_path.path),
				format: changelog_path.format,
				initial_header: changelog_path.initial_header.clone(),
			},
		);
	}

	Ok((package_targets, group_targets))
}

pub(crate) fn resolve_config_path(root: &Path, path: &Path) -> PathBuf {
	if path.is_absolute() {
		path.to_path_buf()
	} else {
		root.join(path)
	}
}

pub(crate) fn default_change_path_for_cohort(
	root: &Path,
	package_refs: &[String],
	cohort_id: &str,
	used_paths: &BTreeSet<PathBuf>,
) -> PathBuf {
	let timestamp = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |duration| duration.as_secs());
	let slug_source = package_refs.first().map_or("change", String::as_str);
	let mut slug = String::with_capacity(slug_source.len());

	for character in slug_source.chars() {
		if character.is_ascii_alphanumeric() {
			slug.push(character.to_ascii_lowercase());
		} else {
			slug.push('-');
		}
	}

	let slug = slug.trim_matches('-');
	let slug = if slug.is_empty() { "change" } else { slug };
	let directory = root.join(CHANGESET_DIR);
	let mut path = directory.join(format!("{timestamp}-{slug}-{cohort_id}.md"));
	let mut counter = 1;

	while (path.exists() || used_paths.contains(&path)) && counter < 100 {
		counter += 1;
		path = directory.join(format!("{timestamp}-{slug}-{cohort_id}-{counter}.md"));
	}

	path
}

pub(crate) fn split_change_output_path(base_output: &Path, cohort_id: &str) -> PathBuf {
	let Some(file_name) = base_output.file_name().and_then(|name| name.to_str()) else {
		return base_output.to_path_buf();
	};

	let suffixed = match file_name.rsplit_once('.') {
		Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
			format!("{stem}-{cohort_id}.{extension}")
		}

		_ => format!("{file_name}-{cohort_id}"),
	};

	base_output.with_file_name(suffixed)
}

pub(crate) fn default_change_path(root: &Path, package_refs: &[String]) -> PathBuf {
	default_change_path_for_ref(root, package_refs.first().map(String::as_str))
}

pub(crate) fn default_change_path_for_ref(root: &Path, package_ref: Option<&str>) -> PathBuf {
	let timestamp = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |duration| duration.as_secs());
	let slug_source = package_ref.unwrap_or("change");
	let mut slug = String::with_capacity(slug_source.len());

	for character in slug_source.chars() {
		if character.is_ascii_alphanumeric() {
			slug.push(character.to_ascii_lowercase());
		} else {
			slug.push('-');
		}
	}

	let slug = slug.trim_matches('-');
	let slug = if slug.is_empty() { "change" } else { slug };
	let directory = root.join(CHANGESET_DIR);
	let mut path = directory.join(format!("{timestamp}-{slug}.md"));
	// Two creations inside the same second produce the same timestamp name,
	// and the second write would silently replace the first changeset.
	// Disambiguate with a counter until an unused name is found.
	let mut counter = 1;

	while path.exists() && counter < 100 {
		counter += 1;
		path = directory.join(format!("{timestamp}-{slug}-{counter}.md"));
	}

	path
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_changeset_markdown(
	configuration: &monochange_core::WorkspaceConfiguration,
	package_refs: &[String],
	bump: BumpSeverity,
	version: Option<&str>,
	reason: &str,
	change_type: Option<&str>,
	caused_by: &[String],
	details: Option<&str>,
) -> MonochangeResult<String> {
	let mut rendered = String::from("---\n");

	for package in package_refs {
		push_change_target_markdown(
			&mut rendered,
			configuration,
			package,
			bump,
			version,
			change_type,
			caused_by,
		)?;
	}

	rendered.push_str("---\n\n# ");
	rendered.push_str(reason);
	rendered.push('\n');

	if let Some(details) = details.map(str::trim).filter(|value| !value.is_empty()) {
		rendered.push('\n');
		rendered.push_str(details);
		rendered.push('\n');
	}

	Ok(rendered)
}

#[cfg(test)]
#[path = "__tests__/changesets_tests.rs"]
mod tests;
