use std::path::Path;
use std::path::PathBuf;

use monochange_analysis::AnalysisConfig;
use monochange_analysis::ChangeAnalysis;
use monochange_analysis::ChangeFrame;
use monochange_analysis::DetectionLevel;
use monochange_analysis::ReleaseTrajectoryRefs;
use monochange_config::load_workspace_configuration;
use monochange_config::resolve_package_reference;
use monochange_core::EffectiveReleaseIdentity;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::ReleaseOwnerKind;
use serde::Serialize;

use crate::OutputFormat;
use crate::discover_workspace;
use crate::git_support::resolve_git_commit_ref;
use crate::git_support::run_git_capture;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;
use crate::release_artifacts::latest_release_tag_in;

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct AnalyzePackageSelection {
	requested_reference: String,
	package_id: String,
	package_record_id: String,
	package_name: String,
	ecosystem: monochange_core::Ecosystem,
	manifest_path: PathBuf,
	version_group_id: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct AnalyzeRefs {
	release: Option<String>,
	main: String,
	head: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct AnalyzeFrames {
	release_to_main: Option<ChangeAnalysis>,
	main_to_head: ChangeAnalysis,
	release_to_head: Option<ChangeAnalysis>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct AnalyzeReport {
	package: AnalyzePackageSelection,
	release_identity: Option<EffectiveReleaseIdentity>,
	first_release: bool,
	refs: AnalyzeRefs,
	frames: AnalyzeFrames,
	warnings: Vec<String>,
}

pub(crate) async fn render_analyze_report(
	root: &Path,
	package_reference: &str,
	release_ref: Option<&str>,
	main_ref: Option<&str>,
	head_ref: Option<&str>,
	detection_level: &str,
	format: OutputFormat,
) -> MonochangeResult<String> {
	let detection_level = parse_detection_level(detection_level)?;
	let refs = (release_ref, main_ref, head_ref);
	let report = build_report(root, package_reference, refs, detection_level).await?;

	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format.render_json_value(&report, "analyze report")
		}
		OutputFormat::Markdown | OutputFormat::Text => Ok(render_text_report(&report)),
	}
}

async fn build_report(
	root: &Path,
	package_reference: &str,
	refs: (Option<&str>, Option<&str>, Option<&str>),
	detection_level: DetectionLevel,
) -> MonochangeResult<AnalyzeReport> {
	let (release_ref, main_ref, head_ref) = refs;
	let configuration = load_workspace_configuration(root)?;
	let selected_package = resolve_selected_package(root, &configuration, package_reference)?;
	let selected_package_id = preferred_package_id(&selected_package);
	let selected_manifest_path = selected_package
		.relative_manifest_path(root)
		.unwrap_or_else(|| selected_package.manifest_path.clone());
	let release_identity = configuration.effective_release_identity(&selected_package_id);
	let tag_ecosystem = configuration
		.package_by_id(&selected_package_id)
		.map_or(selected_package.ecosystem.as_str(), |package| {
			package.package_type.as_str()
		});

	let main_ref = match main_ref {
		Some(main_ref) => main_ref.to_string(),
		None => default_branch_name(root).await?,
	};

	let head_ref = head_ref.map_or_else(|| "HEAD".to_string(), ToString::to_string);

	let resolved_release_ref = match release_ref {
		Some(release_ref) => Some(release_ref.to_string()),
		None => {
			latest_release_tag_for_identity(root, release_identity.as_ref(), tag_ecosystem).await?
		}
	};

	let config = AnalysisConfig {
		detection_level,
		..AnalysisConfig::default()
	};
	let session = monochange_analysis::AnalysisSession::new(root, config)?
		.with_package_filter(Some(vec![selected_package_id.clone()]));
	let mut warnings = Vec::new();
	let (first_release, frames) = if let Some(release_ref) = &resolved_release_ref {
		let refs = ReleaseTrajectoryRefs {
			release_ref: release_ref.clone(),
			main_ref: main_ref.clone(),
			head_ref: head_ref.clone(),
		};
		let trajectory =
			monochange_analysis::analyze_release_trajectory_for_refs_in_session(&session, &refs)?;
		warnings.extend(trajectory.warnings);
		(
			false,
			AnalyzeFrames {
				release_to_main: Some(filter_change_analysis(
					trajectory.frames.release_to_main,
					&selected_package_id,
				)),
				main_to_head: filter_change_analysis(
					trajectory.frames.main_to_head,
					&selected_package_id,
				),
				release_to_head: Some(filter_change_analysis(
					trajectory.frames.release_to_head,
					&selected_package_id,
				)),
			},
		)
	} else {
		warnings.push(first_release_warning(
			&selected_package_id,
			&main_ref,
			&head_ref,
			release_identity.as_ref(),
		));
		let main_to_head =
			analyze_package_range(&session, &main_ref, &head_ref, &selected_package_id)?;
		(
			true,
			AnalyzeFrames {
				release_to_main: None,
				main_to_head,
				release_to_head: None,
			},
		)
	};

	Ok(AnalyzeReport {
		package: AnalyzePackageSelection {
			requested_reference: package_reference.to_string(),
			package_id: selected_package_id,
			package_record_id: selected_package.id,
			package_name: selected_package.name,
			ecosystem: selected_package.ecosystem,
			manifest_path: selected_manifest_path,
			version_group_id: selected_package.version_group_id,
		},
		release_identity,
		first_release,
		refs: AnalyzeRefs {
			release: resolved_release_ref,
			main: main_ref,
			head: head_ref,
		},
		frames,
		warnings,
	})
}

fn analyze_package_range(
	session: &monochange_analysis::AnalysisSession,
	base: &str,
	head: &str,
	selected_package_id: &str,
) -> MonochangeResult<ChangeAnalysis> {
	let frame = ChangeFrame::CustomRange {
		base: base.to_string(),
		head: head.to_string(),
	};
	let analysis = session.analyze(&frame)?;

	Ok(filter_change_analysis(analysis, selected_package_id))
}

fn parse_detection_level(value: &str) -> MonochangeResult<DetectionLevel> {
	match value {
		"basic" => Ok(DetectionLevel::Basic),
		"signature" => Ok(DetectionLevel::Signature),
		"semantic" => Ok(DetectionLevel::Semantic),
		_ => {
			Err(MonochangeError::Config(format!(
				"unknown detection level `{value}`; expected one of: basic, signature, semantic"
			)))
		}
	}
}

fn preferred_package_id(package: &PackageRecord) -> String {
	package
		.metadata
		.get("config_id")
		.cloned()
		.unwrap_or_else(|| package.id.clone())
}

fn parse_origin_head_branch(symbolic_ref: &str) -> Option<String> {
	let branch = symbolic_ref.trim();
	let branch = branch.strip_prefix("origin/").unwrap_or(branch);

	match branch {
		"" | "HEAD" => None,
		_ => Some(branch.to_string()),
	}
}

async fn default_branch_name(root: &Path) -> MonochangeResult<String> {
	let result = run_git_capture(
		root,
		&["rev-parse", "--abbrev-ref", "origin/HEAD"],
		"failed to determine default branch from origin/HEAD",
	)
	.await
	.ok()
	.and_then(|symbolic_ref| parse_origin_head_branch(&symbolic_ref));

	match result {
		Some(branch) => Ok(branch),
		None => fallback_default_branch(root).await,
	}
}

async fn fallback_default_branch(root: &Path) -> MonochangeResult<String> {
	for branch in ["main", "master"] {
		if resolve_git_commit_ref(root, branch).await.is_ok() {
			return Ok(branch.to_string());
		}
	}

	Err(MonochangeError::Discovery(
		"could not determine default branch".to_string(),
	))
}

fn resolve_selected_package(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	package_reference: &str,
) -> MonochangeResult<PackageRecord> {
	if let Some(definition) = configuration.package_by_id(package_reference)
		&& definition.package_type != monochange_core::PackageType::GitHubActions
	{
		let registry = crate::workspace_ops::build_ecosystem_registry();
		let path = root.join(&definition.path);
		if let Ok(Some(mut package)) =
			registry.load_configured(root, &path, definition.package_type.into())
		{
			package.rebase_id(root);
			package
				.metadata
				.insert("config_id".to_string(), definition.id.clone());
			if let Some(group) = configuration
				.groups
				.iter()
				.find(|group| group.packages.iter().any(|member| member == &definition.id))
			{
				package.version_group_id = Some(group.id.clone());
			}
			return Ok(package);
		}
	}

	let discovery = discover_workspace(root)?;
	let selected_record_id =
		resolve_package_reference(package_reference, root, &discovery.packages)?;
	Ok(discovery
		.packages
		.iter()
		.find(|package| package.id == selected_record_id)
		.cloned()
		.expect("resolved package should exist in discovery packages"))
}

fn has_no_git_tags_fast(root: &Path) -> bool {
	let git_dir = root.join(".git");
	if !git_dir.is_dir() {
		return false;
	}
	let tags_dir = git_dir.join("refs/tags");
	let has_loose_tags = tags_dir.is_dir()
		&& std::fs::read_dir(&tags_dir)
			.ok()
			.and_then(|mut entries| entries.next())
			.is_some();
	if has_loose_tags {
		return false;
	}
	let packed_has_tags = std::fs::read_to_string(git_dir.join("packed-refs"))
		.is_ok_and(|contents| contents.contains("refs/tags/"));
	!packed_has_tags
}

async fn latest_release_tag_for_identity(
	root: &Path,
	release_identity: Option<&EffectiveReleaseIdentity>,
	ecosystem: &str,
) -> MonochangeResult<Option<String>> {
	let Some(release_identity) = release_identity else {
		return Ok(None);
	};

	if !release_identity.tag {
		return Ok(None);
	}

	if has_no_git_tags_fast(root) {
		return Ok(None);
	}

	let ecosystem = if release_identity.owner_kind == ReleaseOwnerKind::Group {
		"group"
	} else {
		ecosystem
	};

	let tag_output = run_git_capture(
		root,
		&["tag", "--list", "--sort=-v:refname"],
		"failed to list git tags for release baseline resolution",
	)
	.await?;
	let tags = tag_output
		.lines()
		.map(str::trim)
		.filter(|tag| !tag.is_empty())
		.map(str::to_string)
		.collect::<Vec<_>>();

	Ok(latest_release_tag_in(
		&tags,
		&release_identity.owner_id,
		ecosystem,
		&release_identity.version_format,
	)
	.map(|(tag, _)| tag.to_string()))
}

fn first_release_warning(
	selected_package_id: &str,
	main_ref: &str,
	head_ref: &str,
	release_identity: Option<&EffectiveReleaseIdentity>,
) -> String {
	let Some(release_identity) = release_identity else {
		return format!(
			"package `{selected_package_id}` has no configured release identity; analyzing only `{main_ref} -> {head_ref}`"
		);
	};

	format!(
		"no prior release tag found for {} `{}`; treating `{selected_package_id}` as a first release and analyzing only `{main_ref} -> {head_ref}`",
		release_owner_label(release_identity.owner_kind),
		release_identity.owner_id,
	)
}

fn release_owner_label(owner_kind: ReleaseOwnerKind) -> &'static str {
	if owner_kind == ReleaseOwnerKind::Group {
		"group"
	} else {
		"package"
	}
}

fn filter_change_analysis(
	mut analysis: ChangeAnalysis,
	selected_package_id: &str,
) -> ChangeAnalysis {
	analysis
		.package_analyses
		.retain(|package_id, _| package_id == selected_package_id);
	analysis
}

fn render_text_report(report: &AnalyzeReport) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());
	let package_id = &report.package.package_id;
	let change_count = report
		.frames
		.main_to_head
		.package_analyses
		.get(package_id)
		.map_or(0, |analysis| analysis.semantic_changes.len());
	let mut details = vec![format!(
		"{} {} → {}",
		plural(change_count, "semantic change", "semantic changes"),
		report.refs.main,
		report.refs.head
	)];

	if report.first_release {
		details.push("first release".to_string());
	}

	text.summary(
		Outcome::Success,
		&format!("Analyzed {package_id}"),
		&details,
	);

	let mut fields = vec![
		(
			"Package",
			format!("{package_id} ({})", report.package.package_name),
		),
		("Ecosystem", report.package.ecosystem.as_str().to_string()),
		(
			"Manifest",
			report.package.manifest_path.display().to_string(),
		),
	];

	if let Some(version_group_id) = &report.package.version_group_id {
		fields.push(("Version group", version_group_id.clone()));
	}

	if let Some(release_identity) = &report.release_identity {
		fields.push((
			"Released as",
			format!(
				"{} {}",
				release_owner_label(release_identity.owner_kind),
				release_identity.owner_id
			),
		));
	}

	fields.push((
		"Refs",
		format!(
			"release {} · main {} · head {}",
			report.refs.release.as_deref().unwrap_or("none"),
			report.refs.main,
			report.refs.head
		),
	));
	text.fields(&fields);

	render_frame_section(
		&mut text,
		"main → head",
		&report.frames.main_to_head,
		package_id,
	);

	if let Some(release_to_main) = &report.frames.release_to_main {
		render_frame_section(&mut text, "release → main", release_to_main, package_id);
	}

	if let Some(release_to_head) = &report.frames.release_to_head {
		render_frame_section(&mut text, "release → head", release_to_head, package_id);
	}

	if !report.warnings.is_empty() {
		text.section("Warnings", Some(report.warnings.len()));
		text.list(
			report.warnings.iter().map(|warning| format!("▲ {warning}")),
			usize::MAX,
		);
	}

	text.render()
}

/// Items listed per frame before the list points at `--format json`.
const FRAME_LIST_LIMIT: usize = 20;

fn render_frame_section(
	text: &mut TextReport,
	label: &str,
	analysis: &ChangeAnalysis,
	selected_package_id: &str,
) {
	let package_analysis = analysis.package_analyses.get(selected_package_id);
	text.section(
		label,
		Some(package_analysis.map_or(0, |analysis| analysis.semantic_changes.len())),
	);
	text.indented(&format!("frame {}", analysis.frame), Tone::Muted);
	let mut warnings = analysis.warnings.clone();

	match package_analysis {
		None => {
			text.indented(
				&format!("No semantic changes detected for `{selected_package_id}` in this frame."),
				Tone::Plain,
			);
		}
		Some(package_analysis) => {
			let rows = package_analysis
				.semantic_changes
				.iter()
				.map(|change| {
					vec![
						TableCell::plain(&change.summary),
						TableCell::new(change.file_path.display().to_string(), Tone::Muted),
					]
				})
				.collect::<Vec<_>>();
			text.table(&rows);
			if !package_analysis.changed_files.is_empty() {
				text.indented(
					&format!(
						"{}:",
						plural(
							package_analysis.changed_files.len(),
							"changed file",
							"changed files"
						)
					),
					Tone::Muted,
				);
				text.list(
					package_analysis
						.changed_files
						.iter()
						.map(|changed_file| format!("  {}", changed_file.display())),
					FRAME_LIST_LIMIT,
				);
			}

			warnings.splice(0..0, package_analysis.warnings.iter().cloned());
		}
	}

	text.list(
		warnings.iter().map(|warning| format!("▲ {warning}")),
		usize::MAX,
	);
}

#[cfg(test)]
#[path = "__tests__/analyze_tests.rs"]
mod tests;
