#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]

//! <!-- {=monochangeChangelogCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_changelog` renders changelogs, release notes, and named audience-stream outputs from structured release data.
//!
//! Reach for this crate when you need to turn resolved changesets, git provenance, and release targets into Markdown (`monochange` or `keep_a_changelog`), plain text, or JSON release-note artifacts.
//!
//! ## Why use it?
//!
//! - keep changelog template evaluation, section ordering, and threshold collapsing in one reusable crate
//! - route changesets cleanly across audience streams (`default` and custom streams) and named `[changelog.outputs.*]` artifacts
//! - update existing cumulative changelog files newest-first while preserving file headers and introductions
//!
//! ## Best for
//!
//! - rendering package and group changelogs during release planning and preparation
//! - exporting standalone current-release notes in Markdown, JSON, or plain text
//! - applying `[changelog.style]` and `[group.<id>.changelog].include` rules deterministically
//!
//! ## Public entry points
//!
//! - `build_changelog_updates(...)` computes all planned changelog and named-output updates for a release
//! - `insert_changelog_section(current, version, section, initial_header)` inserts a new release entry above earlier versions
//! - `changelog_contains_version(current, version)` checks whether a changelog already records a version
//! - `render_jinja_template(...)` and `render_message_template(...)` evaluate minijinja entry and fallback templates
//! <!-- {/monochangeChangelogCrateDocs} -->

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use minijinja::Environment;
use minijinja::UndefinedBehavior;
use monochange_core::BumpSeverity;
use monochange_core::ChangeSignal;
use monochange_core::ChangelogFormat;
use monochange_core::ChangelogOutputDefinition;
use monochange_core::ChangelogOutputMode;
use monochange_core::ChangelogSettings;
use monochange_core::ChangelogStyle;
use monochange_core::ChangelogTarget;
use monochange_core::ChangesetTargetKind;
use monochange_core::GroupChangelogInclude;
use monochange_core::HostedActorRef;
use monochange_core::HostedIssueRef;
use monochange_core::HostedIssueRelationshipKind;
use monochange_core::HostedReviewRequestRef;
use monochange_core::MetadataStyle;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageLabelStyle;
use monochange_core::PackageRecord;
use monochange_core::PreparedChangeset;
use monochange_core::PreparedChangesetTarget;
use monochange_core::ReleaseNoteEntryStyle;
use monochange_core::ReleaseNotePackage;
use monochange_core::ReleaseNoteProvenance;
use monochange_core::ReleaseNoteReference;
use monochange_core::ReleaseNotesDocument;
use monochange_core::ReleaseNotesEntry;
use monochange_core::ReleaseNotesSection;
use monochange_core::ReleaseOwnerKind;
use monochange_core::ReleasePlan;
use monochange_core::VersionFormat;
use monochange_core::relative_to_root;
use monochange_core::render_release_note_entry_markdown;
use monochange_core::render_structured_release_notes;
use monochange_core::render_structured_release_notes_with;
use typed_builder::TypedBuilder;

pub type PackageChangelogTargets = BTreeMap<String, ChangelogTarget>;
pub type GroupChangelogTargets = BTreeMap<String, ChangelogTarget>;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ReleaseTarget {
	pub id: String,
	pub kind: ReleaseOwnerKind,
	pub version: String,
	pub tag: bool,
	pub release: bool,
	pub version_format: VersionFormat,
	pub tag_name: String,
	pub members: Vec<String>,
	pub rendered_title: String,
	pub rendered_changelog_title: String,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct FileUpdate {
	pub path: PathBuf,
	pub content: Vec<u8>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ChangelogUpdate {
	pub file: FileUpdate,
	pub owner_id: String,
	pub owner_kind: ReleaseOwnerKind,
	/// Stable destination name used by provider release-note selection.
	pub output: String,
	/// Audience stream rendered into the update.
	pub stream: String,
	pub format: ChangelogFormat,
	pub notes: ReleaseNotesDocument,
	pub rendered: String,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ReleaseNoteChange {
	pub package_id: String,
	pub package_name: String,
	pub package_labels: Vec<String>,
	pub source_path: Option<String>,
	pub summary: String,
	pub details: Option<String>,
	pub bump: BumpSeverity,
	pub change_type: Option<String>,
	pub stream: String,
	pub context: Option<String>,
	pub changeset_path: Option<String>,
	pub change_owner: Option<String>,
	pub change_owner_link: Option<String>,
	pub review_request: Option<String>,
	pub review_request_link: Option<String>,
	pub introduced_commit: Option<String>,
	pub introduced_commit_link: Option<String>,
	pub last_updated_commit: Option<String>,
	pub last_updated_commit_link: Option<String>,
	pub related_issues: Option<String>,
	pub related_issue_links: Option<String>,
	pub closed_issues: Option<String>,
	pub closed_issue_links: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Default)]
struct RenderedChangesetContext {
	context: String,
	changeset_path: String,
	change_owner: Option<String>,
	change_owner_link: Option<String>,
	review_request: Option<String>,
	review_request_link: Option<String>,
	introduced_commit: Option<String>,
	introduced_commit_link: Option<String>,
	last_updated_commit: Option<String>,
	last_updated_commit_link: Option<String>,
	related_issues: Option<String>,
	related_issue_links: Option<String>,
	closed_issues: Option<String>,
	closed_issue_links: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
struct GroupReleaseNoteKey {
	source_path: Option<String>,
	summary: String,
	details: Option<String>,
	bump: BumpSeverity,
	change_type: Option<String>,
	context: Option<String>,
}

fn root_relative(root: &Path, path: &Path) -> PathBuf {
	let relative = relative_to_root(root, path).unwrap_or_else(|| path.to_path_buf());

	if relative.as_os_str().is_empty() {
		PathBuf::from(".")
	} else {
		relative
	}
}

#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct ChangelogBuildContext<'a> {
	pub root: &'a Path,
	pub configuration: &'a monochange_core::WorkspaceConfiguration,
	pub packages: &'a [PackageRecord],
	pub plan: &'a ReleasePlan,
	pub change_signals: &'a [ChangeSignal],
	pub changesets: &'a [PreparedChangeset],
	pub changelog_targets: &'a (PackageChangelogTargets, GroupChangelogTargets),
	pub release_targets: &'a [ReleaseTarget],
}

#[tracing::instrument(skip_all)]
pub fn build_changelog_updates(
	context: ChangelogBuildContext<'_>,
) -> MonochangeResult<Vec<ChangelogUpdate>> {
	let package_changelog_targets = &context.changelog_targets.0;
	let group_changelog_targets = &context.changelog_targets.1;

	if package_changelog_targets.is_empty()
		&& group_changelog_targets.is_empty()
		&& context.configuration.changelog.outputs.is_empty()
	{
		return Ok(Vec::new());
	}

	let packages_by_id: std::collections::HashMap<&str, &PackageRecord> = context
		.packages
		.iter()
		.map(|package| (package.id.as_str(), package))
		.collect();
	let package_changelog_titles: std::collections::HashMap<&str, &str> = context
		.release_targets
		.iter()
		.flat_map(|rt| {
			let title = rt.rendered_changelog_title.as_str();
			match rt.kind {
				ReleaseOwnerKind::Package => vec![(rt.id.as_str(), title)],
				ReleaseOwnerKind::Group => {
					rt.members
						.iter()
						.map(|member| (member.as_str(), title))
						.collect()
				}
			}
		})
		.collect();

	let changeset_context_by_path = context
		.changesets
		.iter()
		.map(|changeset| {
			(
				changeset.path.clone(),
				build_rendered_changeset_context(
					context.root,
					changeset,
					context.configuration.changelog.style.metadata_style,
				),
			)
		})
		.collect::<BTreeMap<_, _>>();
	let changeset_targets_by_path = context
		.changesets
		.iter()
		.map(|changeset| (changeset.path.clone(), changeset.targets.clone()))
		.collect::<BTreeMap<_, _>>();
	let release_note_changes = context
		.change_signals
		.iter()
		.filter_map(|signal| {
			build_release_note_change(
				signal,
				&packages_by_id,
				context.root,
				&context.configuration.changelog,
				&changeset_context_by_path,
			)
		})
		.fold(
			BTreeMap::<String, Vec<ReleaseNoteChange>>::new(),
			|mut acc, change| {
				acc.entry(change.package_id.clone())
					.or_default()
					.push(change);
				acc
			},
		);
	let default_release_note_changes = release_note_changes_for_stream(
		&release_note_changes,
		monochange_core::DEFAULT_CHANGELOG_STREAM,
	);

	let group_definitions_by_id = context
		.configuration
		.groups
		.iter()
		.map(|group| (group.id.as_str(), group))
		.collect::<BTreeMap<_, _>>();
	let package_definitions_by_record_id = context
		.packages
		.iter()
		.filter_map(|package| {
			package.metadata.get("config_id").and_then(|config_id| {
				context
					.configuration
					.package_by_id(config_id)
					.map(|definition| (package.id.as_str(), definition))
			})
		})
		.collect::<BTreeMap<_, _>>();

	let mut updates = Vec::new();

	for decision in context
		.plan
		.decisions
		.iter()
		.filter(|decision| decision.recommended_bump.is_release())
	{
		let Some(changelog_target) = package_changelog_targets.get(&decision.package_id) else {
			continue;
		};
		let Some(package) = packages_by_id.get(decision.package_id.as_str()).copied() else {
			continue;
		};
		let Some(planned_version) = decision.planned_version.as_ref() else {
			continue;
		};
		let package_id = config_package_id(package);

		let package_definition = package_definitions_by_record_id
			.get(decision.package_id.as_str())
			.copied();
		let group_definition = decision
			.group_id
			.as_deref()
			.and_then(|group_id| group_definitions_by_id.get(group_id).copied());
		// For group members, per-package changelogs should only include changes
		// from changesets that directly target this package (kind=Package),
		// not changes propagated from group-level targeting (kind=Group).
		// Changes from group-targeted changesets appear in the group changelog instead,
		// unless the group has none.
		let package_changes = if group_definition
			.is_some_and(|group| group_changelog_targets.contains_key(group.id.as_str()))
		{
			filter_direct_package_changes(
				default_release_note_changes.get(&decision.package_id),
				&package_id,
				&changeset_targets_by_path,
			)
		} else {
			default_release_note_changes
				.get(&decision.package_id)
				.cloned()
		};

		let changes = package_release_note_changes(
			context.configuration,
			package_definition,
			group_definition,
			decision,
			package,
			package_changes.as_ref(),
			&planned_version.to_string(),
		);
		let changelog_title = package_changelog_titles
			.get(package_id.as_str())
			.map_or_else(|| planned_version.to_string(), |title| (*title).to_string());
		let document = build_release_notes_document(
			&package_id,
			&changelog_title,
			Vec::new(),
			&context.configuration.changelog,
			&changes,
		);
		let release_notes_style = context
			.configuration
			.changelog
			.release_notes
			.resolve(&context.configuration.changelog.style);
		let rendered = render_changelog_release_notes(
			changelog_target.format,
			&document,
			&release_notes_style,
			&context.configuration.changelog.templates,
			&package_id,
			&planned_version.to_string(),
		);
		let notes = legacy_release_notes_document(
			&document,
			&release_notes_style,
			&context.configuration.changelog.templates,
			&package_id,
			&planned_version.to_string(),
		);
		let initial_header = render_package_initial_changelog_header(
			context,
			changelog_target,
			&package_id,
			package,
			group_definition,
			planned_version,
		);
		let next_changelog = append_changelog_section(
			&changelog_target.path,
			&rendered,
			Some(initial_header.as_str()),
		)?;
		updates.push(ChangelogUpdate {
			file: FileUpdate {
				path: changelog_target.path.clone(),
				content: next_changelog.into_bytes(),
			},
			owner_id: package_id,
			owner_kind: ReleaseOwnerKind::Package,
			output: monochange_core::DEFAULT_CHANGELOG_OUTPUT.to_string(),
			stream: monochange_core::DEFAULT_CHANGELOG_STREAM.to_string(),
			format: changelog_target.format,
			notes,
			rendered,
		});
	}

	for planned_group in context
		.plan
		.groups
		.iter()
		.filter(|group| group.recommended_bump.is_release())
	{
		let Some(changelog_target) = group_changelog_targets.get(&planned_group.group_id) else {
			continue;
		};
		let Some(planned_version) = planned_group.planned_version.as_ref() else {
			continue;
		};
		let member_ids = context
			.configuration
			.groups
			.iter()
			.find(|group| group.id == planned_group.group_id)
			.map(|group| {
				group
					.packages
					.iter()
					.filter(|member_id| {
						!context
							.configuration
							.is_package_prerelease_detached(member_id, &planned_group.group_id)
					})
					.cloned()
					.collect::<Vec<_>>()
			})
			.unwrap_or_default();
		let group_definition = group_definitions_by_id
			.get(planned_group.group_id.as_str())
			.copied();
		let complete_changes = group_release_note_changes(
			context.configuration,
			group_definition,
			planned_group,
			&default_release_note_changes,
			&changeset_targets_by_path,
			context.packages,
			&planned_version.to_string(),
			GroupChangeSelection::CompleteRelease,
		);
		let changelog_title = context
			.release_targets
			.iter()
			.find(|rt| rt.kind == ReleaseOwnerKind::Group && rt.id == planned_group.group_id)
			.map_or_else(
				|| planned_version.to_string(),
				|rt| rt.rendered_changelog_title.clone(),
			);

		let release_notes_style = context
			.configuration
			.changelog
			.release_notes
			.resolve(&context.configuration.changelog.style);
		let document = build_release_notes_document(
			&planned_group.group_id,
			&changelog_title,
			group_release_summary(&planned_group.group_id),
			&context.configuration.changelog,
			&complete_changes,
		);
		let rendered = render_changelog_release_notes(
			changelog_target.format,
			&document,
			&release_notes_style,
			&context.configuration.changelog.templates,
			&planned_group.group_id,
			&planned_version.to_string(),
		);
		let notes = legacy_release_notes_document(
			&document,
			&release_notes_style,
			&context.configuration.changelog.templates,
			&planned_group.group_id,
			&planned_version.to_string(),
		);
		// The changelog file is a curated document, so it honors the group's
		// `include` filter. Provider bodies above describe the whole release:
		// a filter that hides internal notes from a file must not publish a
		// release that claims nothing happened.
		let file_rendered = if group_definition
			.is_some_and(|group| group.changelog_include != GroupChangelogInclude::All)
		{
			let file_changes = group_release_note_changes(
				context.configuration,
				group_definition,
				planned_group,
				&default_release_note_changes,
				&changeset_targets_by_path,
				context.packages,
				&planned_version.to_string(),
				GroupChangeSelection::RespectInclude,
			);
			let file_document = build_release_notes_document(
				&planned_group.group_id,
				&changelog_title,
				group_release_summary(&planned_group.group_id),
				&context.configuration.changelog,
				&file_changes,
			);
			render_changelog_release_notes(
				changelog_target.format,
				&file_document,
				&release_notes_style,
				&context.configuration.changelog.templates,
				&planned_group.group_id,
				&planned_version.to_string(),
			)
		} else {
			rendered.clone()
		};
		let initial_header = render_group_initial_changelog_header(
			context,
			changelog_target,
			planned_group,
			group_definition,
			planned_version,
			&member_ids,
		);
		let next_changelog = append_changelog_section(
			&changelog_target.path,
			&file_rendered,
			Some(initial_header.as_str()),
		)?;
		updates.push(ChangelogUpdate {
			file: FileUpdate {
				path: changelog_target.path.clone(),
				content: next_changelog.into_bytes(),
			},
			owner_id: planned_group.group_id.clone(),
			owner_kind: ReleaseOwnerKind::Group,
			output: monochange_core::DEFAULT_CHANGELOG_OUTPUT.to_string(),
			stream: monochange_core::DEFAULT_CHANGELOG_STREAM.to_string(),
			format: changelog_target.format,
			notes,
			rendered,
		});
	}
	updates.extend(build_named_changelog_updates(
		context,
		&release_note_changes,
		&changeset_targets_by_path,
	)?); // patch-coverage:ignore-start patch-coverage:ignore-end -- `?` close is instrumented inconsistently; success and error paths are covered.

	validate_changelog_update_paths(&updates)?;
	Ok(dedup_changelog_updates(updates))
}

fn validate_changelog_update_paths(updates: &[ChangelogUpdate]) -> MonochangeResult<()> {
	let mut owners_by_path = BTreeMap::new();

	for update in updates {
		let identity = (
			update.output.as_str(),
			update.owner_kind,
			update.owner_id.as_str(),
		);

		if let Some(previous) = owners_by_path.insert(&update.file.path, identity)
			&& previous != identity
		{
			return Err(MonochangeError::Config(format!(
				"changelog outputs `{}` and `{}` both render to `{}`; configure unique output paths",
				previous.0,
				update.output,
				update.file.path.display()
			)));
		}
	}

	Ok(())
}

fn build_named_changelog_updates(
	context: ChangelogBuildContext<'_>,
	release_note_changes: &BTreeMap<String, Vec<ReleaseNoteChange>>,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
) -> MonochangeResult<Vec<ChangelogUpdate>> {
	let mut updates = Vec::new();

	for (output_id, output) in &context.configuration.changelog.outputs {
		let stream_changes = release_note_changes_for_stream(release_note_changes, &output.stream);

		for target_id in &output.targets {
			if let Some(package_definition) = context.configuration.package_by_id(target_id) {
				if let Some(update) = build_named_package_changelog_update(
					context,
					output_id,
					output,
					package_definition,
					&stream_changes,
					changeset_targets_by_path,
				)? {
					updates.push(update);
				}
				continue;
			}

			if let Some(group_definition) = context.configuration.group_by_id(target_id)
				&& let Some(update) = build_named_group_changelog_update(
					context,
					output_id,
					output,
					group_definition,
					&stream_changes,
					changeset_targets_by_path,
				)? {
				updates.push(update);
			}
		}
	}

	Ok(updates)
}

fn build_named_package_changelog_update(
	context: ChangelogBuildContext<'_>,
	output_id: &str,
	output: &ChangelogOutputDefinition,
	package_definition: &monochange_core::PackageDefinition,
	stream_changes: &BTreeMap<String, Vec<ReleaseNoteChange>>,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
) -> MonochangeResult<Option<ChangelogUpdate>> {
	let Some(package) = context.packages.iter().find(|package| {
		package
			.metadata
			.get("config_id")
			.is_some_and(|config_id| config_id == &package_definition.id)
	}) else {
		return Ok(None);
	};
	let Some(decision) = context.plan.decisions.iter().find(|decision| {
		decision.package_id == package.id && decision.recommended_bump.is_release()
	}) else {
		return Ok(None);
	};
	let Some(planned_version) = decision.planned_version.as_ref() else {
		return Ok(None);
	};
	let group_definition = decision
		.group_id
		.as_deref()
		.and_then(|group_id| context.configuration.group_by_id(group_id));
	let direct_changes = if group_definition.is_some() {
		filter_direct_package_changes(
			stream_changes.get(&decision.package_id),
			&package_definition.id,
			changeset_targets_by_path,
		)
	} else {
		stream_changes.get(&decision.package_id).cloned()
	};

	if direct_changes.as_ref().is_none_or(Vec::is_empty) {
		return Ok(None);
	}

	let changes = package_release_note_changes(
		context.configuration,
		Some(package_definition),
		group_definition,
		decision,
		package,
		direct_changes.as_ref(),
		&planned_version.to_string(),
	);
	let title = release_target_changelog_title(
		context.release_targets,
		&package_definition.id,
		ReleaseOwnerKind::Package,
		planned_version.to_string(),
	);
	let document = build_release_notes_document(
		&package_definition.id,
		&title,
		Vec::new(),
		&context.configuration.changelog,
		&changes,
	);
	let path = render_named_output_path(
		context.root,
		output,
		&package_definition.path,
		&package_definition.id,
		&planned_version.to_string(),
	)?;
	let target = ChangelogTarget {
		path,
		format: output.format,
		initial_header: output.initial_header.clone(),
	};
	let initial_header = render_package_initial_changelog_header(
		context,
		&target,
		&package_definition.id,
		package,
		group_definition,
		planned_version,
	);

	build_named_changelog_update(
		context,
		output_id,
		output,
		package_definition.id.clone(),
		ReleaseOwnerKind::Package,
		target,
		&planned_version.to_string(),
		&document,
		&initial_header,
	)
	.map(Some)
}

fn build_named_group_changelog_update(
	context: ChangelogBuildContext<'_>,
	output_id: &str,
	output: &ChangelogOutputDefinition,
	group_definition: &monochange_core::GroupDefinition,
	stream_changes: &BTreeMap<String, Vec<ReleaseNoteChange>>,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
) -> MonochangeResult<Option<ChangelogUpdate>> {
	let Some(planned_group) =
		context.plan.groups.iter().find(|group| {
			group.group_id == group_definition.id && group.recommended_bump.is_release()
		})
	else {
		return Ok(None);
	};
	let Some(planned_version) = planned_group.planned_version.as_ref() else {
		return Ok(None);
	};
	let changes = group_release_note_changes(
		context.configuration,
		Some(group_definition),
		planned_group,
		stream_changes,
		changeset_targets_by_path,
		context.packages,
		&planned_version.to_string(),
		GroupChangeSelection::RespectInclude,
	);

	if !changes.iter().any(|change| change.source_path.is_some()) {
		return Ok(None);
	}

	let title = release_target_changelog_title(
		context.release_targets,
		&group_definition.id,
		ReleaseOwnerKind::Group,
		planned_version.to_string(),
	);
	let document = build_release_notes_document(
		&group_definition.id,
		&title,
		group_release_summary(&group_definition.id),
		&context.configuration.changelog,
		&changes,
	);
	let path = render_named_output_path(
		context.root,
		output,
		Path::new("."),
		&group_definition.id,
		&planned_version.to_string(),
	)?;
	let target = ChangelogTarget {
		path,
		format: output.format,
		initial_header: output.initial_header.clone(),
	};
	let initial_header = render_group_initial_changelog_header(
		context,
		&target,
		planned_group,
		Some(group_definition),
		planned_version,
		&group_definition.packages,
	);

	build_named_changelog_update(
		context,
		output_id,
		output,
		group_definition.id.clone(),
		ReleaseOwnerKind::Group,
		target,
		&planned_version.to_string(),
		&document,
		&initial_header,
	)
	.map(Some)
}

fn release_target_changelog_title(
	release_targets: &[ReleaseTarget],
	owner_id: &str,
	owner_kind: ReleaseOwnerKind,
	fallback: String,
) -> String {
	release_targets
		.iter()
		.find(|target| {
			(target.kind == owner_kind && target.id == owner_id)
				|| (owner_kind == ReleaseOwnerKind::Package
					&& target.kind == ReleaseOwnerKind::Group
					&& target.members.iter().any(|member| member == owner_id))
		})
		.map_or(fallback, |target| target.rendered_changelog_title.clone())
}

fn render_named_output_path(
	root: &Path,
	output: &ChangelogOutputDefinition,
	owner_path: &Path,
	owner_id: &str,
	version: &str,
) -> MonochangeResult<PathBuf> {
	let owner_path = owner_path.to_string_lossy();
	let rendered = output
		.path
		.replace("{{ path }}", &owner_path)
		.replace("{{path}}", &owner_path)
		.replace("{{ id }}", owner_id)
		.replace("{{id}}", owner_id)
		.replace("{{ version }}", version)
		.replace("{{version}}", version);

	if rendered.contains("{{") || rendered.contains("}}") {
		return Err(MonochangeError::Config(format!(
			"changelog output path `{}` contains an unsupported template variable",
			output.path
		)));
	}

	let path = PathBuf::from(rendered);

	Ok(if path.is_absolute() {
		path
	} else {
		root.join(path)
	})
}

#[allow(clippy::too_many_arguments)]
fn build_named_changelog_update(
	context: ChangelogBuildContext<'_>,
	output_id: &str,
	output: &ChangelogOutputDefinition,
	owner_id: String,
	owner_kind: ReleaseOwnerKind,
	target: ChangelogTarget,
	version: &str,
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	initial_header: &str,
) -> MonochangeResult<ChangelogUpdate> {
	let style = context
		.configuration
		.changelog
		.release_notes
		.resolve(&context.configuration.changelog.style);
	let rendered = render_changelog_release_notes(
		output.format,
		document,
		&style,
		&context.configuration.changelog.templates,
		&owner_id,
		version,
	);
	let notes = legacy_release_notes_document(
		document,
		&style,
		&context.configuration.changelog.templates,
		&owner_id,
		version,
	);

	let file_content = match output.mode {
		ChangelogOutputMode::Append => {
			append_changelog_section(&target.path, &rendered, Some(initial_header))?
		}
		_ => format!("{rendered}\n"),
	};

	Ok(ChangelogUpdate {
		file: FileUpdate {
			path: target.path,
			content: file_content.into_bytes(),
		},
		owner_id,
		owner_kind,
		output: output_id.to_string(),
		stream: output.stream.clone(),
		format: output.format,
		notes,
		rendered,
	})
}

fn default_initial_changelog_header(format: ChangelogFormat) -> &'static str {
	if format == ChangelogFormat::KeepAChangelog {
		return monochange_core::DEFAULT_INITIAL_CHANGELOG_HEADER_KEEP_A_CHANGELOG;
	}

	monochange_core::DEFAULT_INITIAL_CHANGELOG_HEADER_MONOCHANGE
}

fn render_package_initial_changelog_header(
	context: ChangelogBuildContext<'_>,
	changelog_target: &ChangelogTarget,
	owner_id: &str,
	package: &PackageRecord,
	group_definition: Option<&monochange_core::GroupDefinition>,
	planned_version: &semver::Version,
) -> String {
	let mut metadata = initial_changelog_header_metadata(context, changelog_target);
	let package_dir = package
		.manifest_path
		.parent()
		.unwrap_or(package.manifest_path.as_path());
	let package_path = monochange_core::normalize_path(package_dir)
		.strip_prefix(monochange_core::normalize_path(context.root))
		.map_or_else(|_| package_dir.to_path_buf(), Path::to_path_buf);
	metadata.insert("package", package.name.clone());
	metadata.insert("package_id", owner_id.to_string());
	metadata.insert("package_name", package.name.clone());
	metadata.insert("package_path", package_path.to_string_lossy().to_string());
	metadata.insert("release_owner", owner_id.to_string());
	metadata.insert("release_owner_kind", "package".to_string());
	metadata.insert("version", planned_version.to_string());
	metadata.insert("new_version", planned_version.to_string());
	metadata.insert(
		"current_version",
		package
			.current_version
			.as_ref()
			.map(ToString::to_string)
			.unwrap_or_default(),
	);

	if let Some(group) = group_definition {
		metadata.insert("group", group.id.clone());
		metadata.insert("group_id", group.id.clone());
		metadata.insert("group_name", group.id.clone());
	}

	render_initial_changelog_header(changelog_target, &metadata)
}

fn render_group_initial_changelog_header(
	context: ChangelogBuildContext<'_>,
	changelog_target: &ChangelogTarget,
	planned_group: &monochange_core::PlannedVersionGroup,
	group_definition: Option<&monochange_core::GroupDefinition>,
	planned_version: &semver::Version,
	member_ids: &[String],
) -> String {
	let mut metadata = initial_changelog_header_metadata(context, changelog_target);
	let group_id =
		group_definition.map_or_else(|| planned_group.group_id.clone(), |group| group.id.clone());
	metadata.insert("group", group_id.clone());
	metadata.insert("group_id", group_id.clone());
	metadata.insert("group_name", group_id.clone());
	metadata.insert("member_count", member_ids.len().to_string());
	metadata.insert("members", member_ids.join(", "));
	metadata.insert("release_owner", group_id);
	metadata.insert("release_owner_kind", "group".to_string());
	metadata.insert("version", planned_version.to_string());
	metadata.insert("new_version", planned_version.to_string());
	render_initial_changelog_header(changelog_target, &metadata)
}

fn initial_changelog_header_metadata(
	context: ChangelogBuildContext<'_>,
	changelog_target: &ChangelogTarget,
) -> BTreeMap<&'static str, String> {
	let config_path = context.configuration.root_path.join("monochange.toml");
	let changelog_path = root_relative(context.root, &changelog_target.path);
	let workspace_root = monochange_core::normalize_path(context.root);
	let mut metadata = BTreeMap::new();
	metadata.insert("monochange_version", env!("CARGO_PKG_VERSION").to_string());
	metadata.insert("config_path", config_path.to_string_lossy().to_string());
	metadata.insert(
		"monochange_config_path",
		config_path.to_string_lossy().to_string(),
	);
	metadata.insert(
		"workspace_root",
		workspace_root.to_string_lossy().to_string(),
	);
	metadata.insert(
		"changelog_path",
		changelog_path.to_string_lossy().to_string(),
	);
	metadata.insert("changelog_format", format!("{:?}", changelog_target.format));
	metadata
}

fn render_initial_changelog_header(
	changelog_target: &ChangelogTarget,
	metadata: &BTreeMap<&'static str, String>,
) -> String {
	let template = changelog_target
		.initial_header
		.as_deref()
		.filter(|header| !header.trim().is_empty())
		.unwrap_or_else(|| default_initial_changelog_header(changelog_target.format));
	render_message_template(template, metadata)
}

fn append_changelog_section(
	path: &Path,
	section: &str,
	initial_header: Option<&str>,
) -> MonochangeResult<String> {
	let current = if path.exists() {
		fs::read_to_string(path).map_err(|error| {
			MonochangeError::Io(format!("failed to read {}: {error}", path.display()))
		})?
	} else {
		String::new()
	};

	Ok(insert_changelog_section(&current, section, initial_header))
}

/// Insert a rendered release `section` into existing changelog text `current`.
///
/// New sections are inserted above the first release heading so the changelog
/// stays ordered newest-first. When `current` is empty, `initial_header` is
/// prepended when provided.
#[must_use]
pub fn insert_changelog_section(
	current: &str,
	section: &str,
	initial_header: Option<&str>,
) -> String {
	let current = current.trim_end();
	let section = section.trim();

	if current.is_empty() {
		let Some(initial_header) = initial_header
			.map(str::trim)
			.filter(|header| !header.is_empty())
		else {
			return format!("{section}\n");
		};

		return format!("{initial_header}\n\n{section}\n");
	}

	let Some(offset) = current
		.lines()
		.scan(0usize, |start, line| {
			let offset = *start;
			*start += line.len() + 1;
			Some((offset, line))
		})
		.find_map(|(offset, line)| is_release_heading(line).then_some(offset))
	else {
		return format!("{current}\n\n{section}\n");
	};

	let prefix = current[..offset].trim_end();
	let suffix = current[offset..].trim_start();
	let mut content = String::new();

	if !prefix.is_empty() {
		content.push_str(prefix);
		content.push_str("\n\n");
	}

	content.push_str(section);
	content.push('\n');

	if !suffix.is_empty() {
		content.push('\n');
		content.push_str(suffix);
		content.push('\n');
	}

	content
}

/// Return whether `current` already contains a release heading for `version`.
#[must_use]
pub fn changelog_contains_version(current: &str, version: &str) -> bool {
	let version = version.trim();

	if version.is_empty() {
		return false;
	}

	current.lines().any(|line| {
		let Some(heading) = line.strip_prefix("## ") else {
			return false;
		};

		heading
			.split(|character: char| {
				!character.is_ascii_alphanumeric()
					&& character != '.'
					&& character != '-'
					&& character != '+'
			})
			.any(|candidate| {
				let candidate = candidate.trim_matches('.');
				candidate == version
					|| candidate
						.strip_prefix('v')
						.is_some_and(|stripped| stripped == version)
			})
	})
}

/// Returns whether `line` is the heading of an earlier release section.
///
/// New sections are inserted above the first release heading so a changelog
/// reads newest first. The heading text comes from the owner's configurable
/// changelog version title, and the built-in namespaced title leads with the
/// owner id (`## core [1.2.3](…) (2026-04-06)`), so the text before the version
/// says nothing about whether a heading is a release. Every planned version
/// renders as a valid semantic version, so a level-two heading that contains
/// one marks a release, while intro headings such as `## Unreleased` do not.
fn is_release_heading(line: &str) -> bool {
	let Some(heading) = line.strip_prefix("## ") else {
		return false;
	};

	heading
		.split(|character: char| !character.is_ascii_digit() && character != '.')
		.any(|candidate| semver::Version::parse(candidate.trim_matches('.')).is_ok())
}

fn dedup_changelog_updates(updates: Vec<ChangelogUpdate>) -> Vec<ChangelogUpdate> {
	updates
		.into_iter()
		.fold(
			BTreeMap::<PathBuf, ChangelogUpdate>::new(),
			|mut acc, update| {
				acc.insert(update.file.path.clone(), update);
				acc
			},
		)
		.into_values()
		.collect()
}

fn build_release_note_change(
	signal: &ChangeSignal,
	packages_by_id: &std::collections::HashMap<&str, &PackageRecord>,
	root: &Path,
	changelog: &ChangelogSettings,
	changeset_context_by_path: &BTreeMap<PathBuf, RenderedChangesetContext>,
) -> Option<ReleaseNoteChange> {
	let summary = signal.notes.clone()?;
	let package = packages_by_id.get(signal.package_id.as_str()).copied()?;
	let package_id = config_package_id(package);
	let source_path = root_relative(root, &signal.source_path);
	let rendered_context = changeset_context_by_path.get(&source_path);
	Some(ReleaseNoteChange {
		package_id: signal.package_id.clone(),
		package_name: package_id.clone(),
		package_labels: Vec::new(),
		source_path: Some(source_path.display().to_string()),
		summary,
		details: signal.details.clone(),
		bump: signal.requested_bump.unwrap_or(BumpSeverity::Patch),
		change_type: signal.change_type.clone(),
		stream: changelog
			.stream_for_type(signal.change_type.as_deref())
			.to_string(),
		context: rendered_context.map(|context| context.context.clone()),
		changeset_path: rendered_context.map(|context| context.changeset_path.clone()),
		change_owner: rendered_context.and_then(|context| context.change_owner.clone()),
		change_owner_link: rendered_context.and_then(|context| context.change_owner_link.clone()),
		review_request: rendered_context.and_then(|context| context.review_request.clone()),
		review_request_link: rendered_context
			.and_then(|context| context.review_request_link.clone()),
		introduced_commit: rendered_context.and_then(|context| context.introduced_commit.clone()),
		introduced_commit_link: rendered_context
			.and_then(|context| context.introduced_commit_link.clone()),
		last_updated_commit: rendered_context
			.and_then(|context| context.last_updated_commit.clone()),
		last_updated_commit_link: rendered_context
			.and_then(|context| context.last_updated_commit_link.clone()),
		related_issues: rendered_context.and_then(|context| context.related_issues.clone()),
		related_issue_links: rendered_context
			.and_then(|context| context.related_issue_links.clone()),
		closed_issues: rendered_context.and_then(|context| context.closed_issues.clone()),
		closed_issue_links: rendered_context.and_then(|context| context.closed_issue_links.clone()),
	})
}

fn release_note_changes_for_stream(
	changes: &BTreeMap<String, Vec<ReleaseNoteChange>>,
	stream: &str,
) -> BTreeMap<String, Vec<ReleaseNoteChange>> {
	changes
		.iter()
		.filter_map(|(package, changes)| {
			let filtered = changes
				.iter()
				.filter(|change| change.stream == stream)
				.cloned()
				.collect::<Vec<_>>();
			(!filtered.is_empty()).then_some((package.clone(), filtered))
		})
		.collect()
}

fn format_metadata_line(style: MetadataStyle, text: &str) -> String {
	match style {
		MetadataStyle::Blockquote => format!("> {text}"),
		MetadataStyle::Plain | MetadataStyle::Inline => text.to_string(),
		MetadataStyle::Omit | _ => String::new(),
	}
}

fn build_rendered_changeset_context(
	root: &Path,
	changeset: &PreparedChangeset,
	metadata_style: MetadataStyle,
) -> RenderedChangesetContext {
	let changeset_path = root_relative(root, &changeset.path).display().to_string();
	let mut rendered = RenderedChangesetContext {
		changeset_path: changeset_path.clone(),
		..RenderedChangesetContext::default()
	};
	let mut lines = Vec::new();
	let Some(context) = changeset.context.as_ref() else {
		rendered.context = lines.join("\n");

		return rendered;
	};

	let primary_revision = context
		.introduced
		.as_ref()
		.or(context.last_updated.as_ref());

	if let Some(actor) = primary_revision.and_then(|revision| revision.actor.as_ref()) {
		let label = render_actor_label(actor);
		let link = render_markdown_link(&label, actor.url.as_deref());
		rendered.change_owner = Some(label.clone());
		rendered.change_owner_link = Some(link.clone());

		if metadata_style != MetadataStyle::Omit {
			let prefix = format!("_Owner:_ {link}");
			lines.push(format_metadata_line(metadata_style, &prefix));
		}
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
		let label = render_review_request_label(review_request);
		let link = render_markdown_link(&label, review_request.url.as_deref());
		rendered.review_request = Some(label.clone());
		rendered.review_request_link = Some(link.clone());

		if metadata_style != MetadataStyle::Omit {
			let prefix = format!("_Review:_ {link}");
			lines.push(format_metadata_line(metadata_style, &prefix));
		}
	}

	// In Inline mode, omit commit links when a review request (PR/MR) link is
	// available — the PR already identifies the change.
	let include_commits =
		!matches!(metadata_style, MetadataStyle::Inline) || review_request.is_none();

	if let Some(commit) = context
		.introduced
		.as_ref()
		.and_then(|revision| revision.commit.as_ref())
	{
		let label = commit.short_sha.clone();
		let link = render_markdown_link(&format!("`{label}`"), commit.url.as_deref());
		rendered.introduced_commit = Some(label);
		rendered.introduced_commit_link = Some(link.clone());

		if include_commits && metadata_style != MetadataStyle::Omit {
			let prefix = format!("_Introduced in:_ {link}");
			lines.push(format_metadata_line(metadata_style, &prefix));
		}
	}

	let introduced_sha = context
		.introduced
		.as_ref()
		.and_then(|revision| revision.commit.as_ref())
		.map(|commit| commit.sha.as_str());

	if let Some(commit) = context
		.last_updated
		.as_ref()
		.and_then(|revision| revision.commit.as_ref())
		.filter(|commit| Some(commit.sha.as_str()) != introduced_sha)
	{
		let label = commit.short_sha.clone();
		let link = render_markdown_link(&format!("`{label}`"), commit.url.as_deref());
		rendered.last_updated_commit = Some(label);
		rendered.last_updated_commit_link = Some(link.clone());

		if include_commits && metadata_style != MetadataStyle::Omit {
			let prefix = format!("_Last updated in:_ {link}");
			lines.push(format_metadata_line(metadata_style, &prefix));
		}
	}

	let closed_issues = context
		.related_issues
		.iter()
		.filter(|issue| issue.relationship == HostedIssueRelationshipKind::ClosedByReviewRequest)
		.collect::<Vec<_>>();

	if !closed_issues.is_empty() {
		let labels = render_issue_labels(&closed_issues);
		let issue_links = render_issue_links(&closed_issues);
		rendered.closed_issues = Some(labels.clone());
		rendered.closed_issue_links = Some(issue_links.clone());

		if metadata_style != MetadataStyle::Omit {
			let prefix = format!("_Closed issues:_ {issue_links}");
			lines.push(format_metadata_line(metadata_style, &prefix));
		}
	}

	let related_issues = context
		.related_issues
		.iter()
		.filter(|issue| issue.relationship != HostedIssueRelationshipKind::ClosedByReviewRequest)
		.collect::<Vec<_>>();

	if !related_issues.is_empty() {
		let labels = render_issue_labels(&related_issues);
		let issue_links = render_issue_links(&related_issues);
		rendered.related_issues = Some(labels.clone());
		rendered.related_issue_links = Some(issue_links.clone());

		if metadata_style != MetadataStyle::Omit {
			let prefix = format!("_Related issues:_ {issue_links}");
			lines.push(format_metadata_line(metadata_style, &prefix));
		}
	}

	rendered.context = match metadata_style {
		MetadataStyle::Inline => lines.join(" · "),
		MetadataStyle::Blockquote | MetadataStyle::Plain | MetadataStyle::Omit | _ => {
			lines.join("\n")
		}
	};

	rendered
}

fn render_actor_label(actor: &HostedActorRef) -> String {
	if let Some(login) = actor.login.as_deref() {
		format!("@{login}")
	} else if let Some(display_name) = actor.display_name.as_deref() {
		display_name.to_string()
	} else {
		"unknown".to_string()
	}
}

fn render_review_request_label(review_request: &HostedReviewRequestRef) -> String {
	match review_request.kind {
		monochange_core::HostedReviewRequestKind::PullRequest => {
			format!("PR {}", review_request.id)
		}
		monochange_core::HostedReviewRequestKind::MergeRequest => {
			format!("MR {}", review_request.id)
		}
	}
}

fn render_markdown_link(label: &str, url: Option<&str>) -> String {
	url.map_or_else(|| label.to_string(), |url| format!("[{label}]({url})"))
}

fn render_issue_labels(issues: &[&HostedIssueRef]) -> String {
	issues
		.iter()
		.map(|issue| issue.id.clone())
		.collect::<Vec<_>>()
		.join(", ")
}

fn render_issue_links(issues: &[&HostedIssueRef]) -> String {
	issues
		.iter()
		.map(|issue| render_markdown_link(&issue.id, issue.url.as_deref()))
		.collect::<Vec<_>>()
		.join(", ")
}

fn render_package_empty_update_message(
	configuration: &monochange_core::WorkspaceConfiguration,
	package_definition: Option<&monochange_core::PackageDefinition>,
	group_definition: Option<&monochange_core::GroupDefinition>,
	package: &PackageRecord,
	decision: &monochange_core::ReleaseDecision,
	planned_version: &str,
) -> String {
	let template = select_empty_update_message(
		package_definition.and_then(|definition| definition.empty_update_message.as_deref()),
		group_definition.and_then(|definition| definition.empty_update_message.as_deref()),
		configuration.defaults.empty_update_message.as_deref(),
		if group_definition.is_some() {
			"No package-specific changes were recorded; `{{ package }}` was updated to {{ version }} as part of group `{{ group }}`."
		} else {
			"No package-specific changes were recorded; `{{ package }}` was updated to {{ version }}."
		},
	);
	let mut metadata = BTreeMap::new();
	metadata.insert("package", package.name.clone());
	metadata.insert("package_name", package.name.clone());
	metadata.insert("package_id", decision.package_id.clone());
	metadata.insert("group", decision.group_id.clone().unwrap_or_default());
	metadata.insert("group_name", decision.group_id.clone().unwrap_or_default());
	metadata.insert("group_id", decision.group_id.clone().unwrap_or_default());
	metadata.insert("version", planned_version.to_string());
	metadata.insert("new_version", planned_version.to_string());
	metadata.insert(
		"previous_version",
		package
			.current_version
			.as_ref()
			.map_or_else(String::new, ToString::to_string),
	);
	metadata.insert(
		"current_version",
		package
			.current_version
			.as_ref()
			.map_or_else(String::new, ToString::to_string),
	);
	metadata.insert("bump", decision.recommended_bump.to_string());
	metadata.insert("trigger", decision.trigger_type.clone());
	metadata.insert("ecosystem", package.ecosystem.to_string());
	metadata.insert(
		"release_owner",
		decision
			.group_id
			.clone()
			.unwrap_or_else(|| decision.package_id.clone()),
	);
	metadata.insert(
		"release_owner_kind",
		if decision.group_id.is_some() {
			"group".to_string()
		} else {
			"package".to_string()
		},
	);
	metadata.insert("reasons", decision.reasons.join("; "));
	render_message_template(template, &metadata)
}

fn render_group_empty_update_message(
	configuration: &monochange_core::WorkspaceConfiguration,
	group_definition: Option<&monochange_core::GroupDefinition>,
	planned_group: &monochange_core::PlannedVersionGroup,
	planned_version: &str,
	packages: &[PackageRecord],
) -> String {
	let template = select_empty_update_message(
		group_definition.and_then(|definition| definition.empty_update_message.as_deref()),
		None,
		configuration.defaults.empty_update_message.as_deref(),
		"No package-specific changes were recorded; group `{{ group }}` was updated to {{ version }}.",
	);
	let previous_version = planned_group.members.iter().find_map(|member_id| {
		packages
			.iter()
			.find(|package| package.id == *member_id)
			.and_then(|package| package.current_version.as_ref())
			.map(ToString::to_string)
	});
	let mut metadata = BTreeMap::new();
	metadata.insert("group", planned_group.group_id.clone());
	metadata.insert("group_name", planned_group.group_id.clone());
	metadata.insert("group_id", planned_group.group_id.clone());
	metadata.insert("version", planned_version.to_string());
	metadata.insert("new_version", planned_version.to_string());
	metadata.insert(
		"previous_version",
		previous_version.clone().unwrap_or_default(),
	);
	metadata.insert("current_version", previous_version.unwrap_or_default());
	metadata.insert("bump", planned_group.recommended_bump.to_string());
	metadata.insert("members", planned_group.members.join(", "));
	metadata.insert("member_count", planned_group.members.len().to_string());
	metadata.insert("release_owner", planned_group.group_id.clone());
	metadata.insert("release_owner_kind", "group".to_string());
	render_message_template(template, &metadata)
}

fn select_empty_update_message<'value>(
	primary: Option<&'value str>,
	secondary: Option<&'value str>,
	default_value: Option<&'value str>,
	built_in_default: &'value str,
) -> &'value str {
	primary
		.filter(|message| !message.trim().is_empty())
		.or_else(|| secondary.filter(|message| !message.trim().is_empty()))
		.or_else(|| default_value.filter(|message| !message.trim().is_empty()))
		.unwrap_or(built_in_default)
}

pub fn render_jinja_template(
	template: &str,
	context: &minijinja::Value,
) -> MonochangeResult<String> {
	render_jinja_template_with_behavior(template, context, UndefinedBehavior::Lenient)
}

fn render_jinja_template_strict(
	template: &str,
	context: &minijinja::Value,
) -> MonochangeResult<String> {
	render_jinja_template_with_behavior(template, context, UndefinedBehavior::Strict)
}

fn render_jinja_template_with_behavior(
	template_source: &str,
	context: &minijinja::Value,
	undefined_behavior: UndefinedBehavior,
) -> MonochangeResult<String> {
	thread_local! {
		static LENIENT_ENV: std::cell::RefCell<Environment<'static>> = std::cell::RefCell::new({
			let mut env = Environment::new();
			env.set_undefined_behavior(UndefinedBehavior::Lenient);
			env
		});
		static STRICT_ENV: std::cell::RefCell<Environment<'static>> = std::cell::RefCell::new({
			let mut env = Environment::new();
			env.set_undefined_behavior(UndefinedBehavior::Strict);
			env
		});
	}

	let render_with_env =
		|cell: &std::cell::RefCell<Environment<'static>>| -> MonochangeResult<String> {
			if let Ok(tmpl) = cell.borrow().get_template(template_source) {
				return tmpl.render(context).map_err(|error| {
					MonochangeError::Config(format!("template rendering failed: {error}"))
				});
			}

			let compiled = cell
				.borrow_mut()
				.add_template_owned(template_source.to_owned(), template_source.to_owned())
				.is_ok();
			let env = cell.borrow();
			if compiled && let Ok(tmpl) = env.get_template(template_source) {
				tmpl.render(context).map_err(|error| {
					MonochangeError::Config(format!("template rendering failed: {error}"))
				})
			} else {
				// Template failed to compile on insert; fall back to render_str for the exact error.
				env.render_str(template_source, context).map_err(|error| {
					MonochangeError::Config(format!("template rendering failed: {error}"))
				})
			}
		};

	match undefined_behavior {
		UndefinedBehavior::Lenient => LENIENT_ENV.with(render_with_env),
		UndefinedBehavior::Strict => STRICT_ENV.with(render_with_env),
		_ => {
			let mut env = Environment::new();
			env.set_undefined_behavior(undefined_behavior);
			env.render_str(template_source, context).map_err(|error| {
				MonochangeError::Config(format!("template rendering failed: {error}"))
			})
		}
	}
}

pub fn render_message_template(template: &str, metadata: &BTreeMap<&str, String>) -> String {
	let context = minijinja::Value::from_serialize(metadata);
	render_jinja_template(template, &context).unwrap_or_else(|_| template.to_string())
}

fn package_release_note_changes(
	configuration: &monochange_core::WorkspaceConfiguration,
	package_definition: Option<&monochange_core::PackageDefinition>,
	group_definition: Option<&monochange_core::GroupDefinition>,
	decision: &monochange_core::ReleaseDecision,
	package: &PackageRecord,
	direct_changes: Option<&Vec<ReleaseNoteChange>>,
	planned_version: &str,
) -> Vec<ReleaseNoteChange> {
	let mut changes = direct_changes.cloned().unwrap_or_default();

	if changes.is_empty() {
		changes.push(ReleaseNoteChange {
			package_id: decision.package_id.clone(),
			package_name: config_package_id(package),
			package_labels: Vec::new(),
			source_path: None,
			summary: render_package_empty_update_message(
				configuration,
				package_definition,
				group_definition,
				package,
				decision,
				planned_version,
			),
			details: None,
			bump: decision.recommended_bump,
			change_type: None,
			stream: monochange_core::DEFAULT_CHANGELOG_STREAM.to_string(),
			context: None,
			changeset_path: None,
			change_owner: None,
			change_owner_link: None,
			review_request: None,
			review_request_link: None,
			introduced_commit: None,
			introduced_commit_link: None,
			last_updated_commit: None,
			last_updated_commit_link: None,
			related_issues: None,
			related_issue_links: None,
			closed_issues: None,
			closed_issue_links: None,
		});
	}

	changes
}

/// Which member changes a group release-notes document is built from.
///
/// A group has two audiences. The changelog file is a curated document that
/// honors the group's `include` filter, while a provider release body
/// announces the release and must describe every change that shipped.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum GroupChangeSelection {
	/// Honor the group's `include` filter. Used for changelog files.
	RespectInclude,
	/// Keep every member change. Used for provider release bodies.
	CompleteRelease,
}

#[allow(clippy::too_many_arguments)]
fn group_release_note_changes(
	configuration: &monochange_core::WorkspaceConfiguration,
	group_definition: Option<&monochange_core::GroupDefinition>,
	planned_group: &monochange_core::PlannedVersionGroup,
	release_note_changes: &BTreeMap<String, Vec<ReleaseNoteChange>>,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
	packages: &[PackageRecord],
	planned_version: &str,
	selection: GroupChangeSelection,
) -> Vec<ReleaseNoteChange> {
	let unfiltered_changes = planned_group
		.members
		.iter()
		.flat_map(|member_id| {
			release_note_changes
				.get(member_id)
				.into_iter()
				.flatten()
				.cloned()
		})
		.collect::<Vec<_>>();
	let mut changes = unfiltered_changes
		.iter()
		.filter_map(|change| {
			route_group_release_note_change(
				change,
				group_definition,
				planned_group,
				changeset_targets_by_path,
				selection,
			)
		})
		.collect::<Vec<_>>();

	if changes.is_empty() {
		let summary = if unfiltered_changes.is_empty() {
			render_group_empty_update_message(
				configuration,
				group_definition,
				planned_group,
				planned_version,
				packages,
			)
		} else {
			render_group_filtered_update_message(&planned_group.group_id)
		};

		changes.push(ReleaseNoteChange {
			package_id: planned_group.group_id.clone(),
			package_name: planned_group.group_id.clone(),
			package_labels: Vec::new(),
			source_path: None,
			summary,
			details: None,
			bump: planned_group.recommended_bump,
			change_type: None,
			stream: monochange_core::DEFAULT_CHANGELOG_STREAM.to_string(),
			context: None,
			changeset_path: None,
			change_owner: None,
			change_owner_link: None,
			review_request: None,
			review_request_link: None,
			introduced_commit: None,
			introduced_commit_link: None,
			last_updated_commit: None,
			last_updated_commit_link: None,
			related_issues: None,
			related_issue_links: None,
			closed_issues: None,
			closed_issue_links: None,
		});
	} else {
		changes = aggregate_group_release_note_changes(changes);
	}

	changes
}

pub fn filter_group_release_note_change(
	change: &ReleaseNoteChange,
	group_definition: Option<&monochange_core::GroupDefinition>,
	planned_group: &monochange_core::PlannedVersionGroup,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
) -> Option<ReleaseNoteChange> {
	route_group_release_note_change(
		change,
		group_definition,
		planned_group,
		changeset_targets_by_path,
		GroupChangeSelection::RespectInclude,
	)
}

/// Route one member change into a group document.
///
/// A changeset that names the group directly is always grouped under the group
/// id. A changeset that names members is included unless the group's `include`
/// filter rejects it, which only applies to the changelog file.
fn route_group_release_note_change(
	change: &ReleaseNoteChange,
	group_definition: Option<&monochange_core::GroupDefinition>,
	planned_group: &monochange_core::PlannedVersionGroup,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
	selection: GroupChangeSelection,
) -> Option<ReleaseNoteChange> {
	let source_path = change.source_path.as_ref().map(PathBuf::from)?;
	let targets = changeset_targets_by_path.get(&source_path)?;
	if targets.iter().any(|target| {
		target.kind == ChangesetTargetKind::Group && target.id == planned_group.group_id
	}) {
		let mut change = change.clone();
		change.package_name.clone_from(&planned_group.group_id);

		return Some(change);
	}

	let in_group_targets = targets
		.iter()
		.filter(|target| {
			target.kind == ChangesetTargetKind::Package
				&& group_definition
					.is_some_and(|group| group.packages.iter().any(|member| member == &target.id))
		})
		.map(|target| target.id.clone())
		.collect::<BTreeSet<_>>();

	if in_group_targets.is_empty() {
		return None;
	}

	if selection == GroupChangeSelection::CompleteRelease {
		return Some(change.clone());
	}

	let default_include = GroupChangelogInclude::All;
	let include = group_definition.map_or(&default_include, |group| &group.changelog_include);

	if group_changelog_include_allows(include, &in_group_targets) {
		Some(change.clone())
	} else {
		None
	}
}

pub fn group_changelog_include_allows(
	include: &GroupChangelogInclude,
	in_group_targets: &BTreeSet<String>,
) -> bool {
	match include {
		GroupChangelogInclude::All => true,
		GroupChangelogInclude::GroupOnly => false,
		GroupChangelogInclude::Selected(selected) => {
			in_group_targets
				.iter()
				.all(|package_id| selected.contains(package_id))
		}
	}
}

/// Filter changes for a per-package changelog to only include changes from
/// changesets that directly target this package (kind=Package), excluding
/// changes propagated from group-level targeting (kind=Group).
///
/// Group-level changes are already rendered in the group changelog, so
/// including them in each member's per-package changelog would duplicate
/// content across all member changelogs.
///
/// `config_id` is the package's configuration ID (e.g., "core" from
/// `[package.core]`), used to match against `PreparedChangesetTarget.id`
/// which also uses config IDs.
pub fn filter_direct_package_changes(
	changes: Option<&Vec<ReleaseNoteChange>>,
	config_id: &str,
	changeset_targets_by_path: &BTreeMap<PathBuf, Vec<PreparedChangesetTarget>>,
) -> Option<Vec<ReleaseNoteChange>> {
	let changes = changes?;
	let mut filtered = Vec::new();

	for change in changes {
		let is_direct = match change.source_path.as_ref() {
			Some(source_path) => {
				let path = PathBuf::from(source_path);
				match changeset_targets_by_path.get(&path) {
					Some(targets) => {
						targets
							.iter()
							.any(|t| t.kind == ChangesetTargetKind::Package && t.id == config_id)
					}
					None => true, // Unknown source: include by default
				}
			}
			None => true, // No source path: include by default
		};

		if is_direct {
			filtered.push(change.clone());
		}
	}

	Some(filtered)
}

pub fn render_group_filtered_update_message(group_id: &str) -> String {
	format!(
		"No group-facing notes were recorded for this release. Member packages were updated as part of the synchronized group `{group_id}` version, but their changes are not configured for inclusion in this changelog."
	)
}

fn aggregate_group_release_note_changes(changes: Vec<ReleaseNoteChange>) -> Vec<ReleaseNoteChange> {
	let mut aggregated = Vec::<ReleaseNoteChange>::new();
	let mut indexes = BTreeMap::<GroupReleaseNoteKey, usize>::new();

	for change in changes {
		let key = GroupReleaseNoteKey {
			source_path: change.source_path.clone(),
			summary: change.summary.clone(),
			details: change.details.clone(),
			bump: change.bump,
			change_type: change.change_type.clone(),
			context: change.context.clone(),
		};

		if let Some(index) = indexes.get(&key).copied() {
			if let Some(entry) = aggregated.get_mut(index)
				&& !entry
					.package_labels
					.iter()
					.any(|label| label == &change.package_name)
			{
				entry.package_labels.push(change.package_name.clone());

				entry.package_name = entry.package_labels.join(", ");
			}
			continue;
		}

		let mut change = change;
		change.package_labels = vec![change.package_name.clone()];
		change.package_name = change.package_labels.join(", ");
		indexes.insert(key, aggregated.len());
		aggregated.push(change);
	}

	aggregated
}

fn group_release_summary(group_name: &str) -> Vec<String> {
	vec![format!("Grouped release for `{group_name}`.")]
}

fn build_release_notes_document(
	target_id: &str,
	version: &str,
	summary: Vec<String>,
	changelog: &ChangelogSettings,
	changes: &[ReleaseNoteChange],
) -> ReleaseNotesDocument<ReleaseNotesEntry> {
	ReleaseNotesDocument {
		title: version.to_string(),
		summary,
		sections: build_release_note_sections(target_id, changelog, changes),
	}
}

/// Identity shared by every entry a single changeset produces.
///
/// One changeset can target several packages with different change types, and
/// every target renders the same summary and details. Two entries with the
/// same identity describe one change and must be merged rather than repeated
/// in whichever section each target happened to route to.
///
/// Entries without a source path are synthesized messages (empty-update and
/// group-fallback text), so they are never merged: two packages legitimately
/// produce similar synthesized text for unrelated releases.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
struct ReleaseNoteIdentity {
	source_path: Option<String>,
	summary: String,
	details: Option<String>,
}

impl ReleaseNoteIdentity {
	fn from_entry(entry: &ReleaseNotesEntry) -> Self {
		Self {
			source_path: entry.provenance.source_path.clone(),
			summary: entry.summary.clone(),
			details: entry.details_markdown.clone(),
		}
	}

	/// Whether this identity identifies one specific changeset.
	///
	/// Only merged entries describe a known changeset; synthesized messages
	/// have no source path and stay separate per package.
	fn is_mergeable(&self) -> bool {
		self.source_path.is_some()
	}
}

/// Where one change should render, after merging its duplicate targets.
struct RoutedReleaseNote {
	identity: ReleaseNoteIdentity,
	/// Configured section key, or `None` for an uncategorized change.
	section_key: Option<String>,
	/// Lowest priority value wins. Uncategorized changes rank last.
	priority: i8,
	entry: ReleaseNotesEntry,
}

fn build_release_note_sections(
	target_id: &str,
	changelog: &ChangelogSettings,
	changes: &[ReleaseNoteChange],
) -> Vec<ReleaseNotesSection<ReleaseNotesEntry>> {
	// Sort sections by priority (lower = earlier)
	let mut sorted_sections: Vec<(&str, &str, i8)> = changelog
		.sections
		.iter()
		.map(|(key, def)| (key.as_str(), def.heading.as_str(), def.priority))
		.collect::<Vec<_>>();
	sorted_sections.sort_by_key(|(_, _, priority)| *priority);

	let collapse_threshold = changelog.section_thresholds.collapse;
	let ignored_threshold = changelog.section_thresholds.ignored;

	let routed = merge_release_note_changes(target_id, changelog, &sorted_sections, changes);

	let mut section_entries: BTreeMap<String, Vec<ReleaseNotesEntry>> = BTreeMap::new();
	let mut uncategorized = Vec::<ReleaseNotesEntry>::new();

	for change in routed {
		match change.section_key {
			Some(section_key) => {
				section_entries
					.entry(section_key)
					.or_default()
					.push(change.entry);
			}
			None => uncategorized.push(change.entry),
		}
	}

	// Build sections in priority order
	let mut sections = Vec::new();

	for (section_key, heading, priority) in &sorted_sections {
		if *priority > ignored_threshold {
			continue;
		}

		if let Some(entries) = section_entries.remove(*section_key)
			&& !entries.is_empty()
		{
			sections.push(ReleaseNotesSection {
				title: heading.to_string(),
				collapsed: *priority >= collapse_threshold,
				entries,
			});
		}
	}

	if !uncategorized.is_empty() {
		sections.push(ReleaseNotesSection {
			title: "Changed".to_string(),
			collapsed: false,
			entries: uncategorized,
		});
	}

	if sections.is_empty() {
		sections.push(ReleaseNotesSection {
			title: "Changed".to_string(),
			collapsed: false,
			entries: vec![ReleaseNotesEntry {
				summary: "Prepare release".to_string(),
				details_markdown: None,
				packages: Vec::new(),
				change_type: None,
				bump: BumpSeverity::None,
				stream: monochange_core::DEFAULT_CHANGELOG_STREAM.to_string(),
				style: ReleaseNoteEntryStyle::Compact,
				provenance: ReleaseNoteProvenance::default(),
			}],
		});

		return sections;
	}

	sections
}

/// Route every change to one section, merging the duplicate targets a single
/// changeset produced.
///
/// The winning entry keeps the section of its most important target and lists
/// every package that changeset affected, so no package is lost when its own
/// section loses. Changes routed to an omitted section still contribute their
/// packages to a surviving entry instead of disappearing.
fn merge_release_note_changes(
	target_id: &str,
	changelog: &ChangelogSettings,
	sorted_sections: &[(&str, &str, i8)],
	changes: &[ReleaseNoteChange],
) -> Vec<RoutedReleaseNote> {
	let priority_of = |section_key: &str| {
		sorted_sections
			.iter()
			.find(|(key, ..)| key == &section_key)
			.map(|(_, _, priority)| *priority)
	};
	let ignored_threshold = changelog.section_thresholds.ignored;

	let mut routed = Vec::<RoutedReleaseNote>::new();

	for change in changes {
		let entry = release_notes_entry(change, target_id);
		let identity = ReleaseNoteIdentity::from_entry(&entry);

		if !identity.is_mergeable() {
			routed.push(RoutedReleaseNote {
				identity,
				section_key: None,
				priority: i8::MAX,
				entry,
			});
			continue;
		}

		let section_key = changelog
			.types
			.get(change.change_type.as_deref().unwrap_or(""))
			.map(|typ| typ.section.clone());
		// An omitted section cannot host the change, so its packages must ride
		// along with a section that still renders.
		let priority = section_key
			.as_deref()
			.and_then(priority_of)
			.filter(|priority| *priority <= ignored_threshold);

		match routed
			.iter_mut()
			.find(|existing| existing.identity == identity)
		{
			Some(existing) => {
				if let Some(priority) = priority
					&& priority < existing.priority
				{
					existing.section_key = section_key;
					existing.priority = priority;
					existing.entry.change_type.clone_from(&change.change_type);
				}
				merge_entry_packages(&mut existing.entry, entry);
			}
			None => {
				routed.push(RoutedReleaseNote {
					identity,
					section_key,
					priority: priority.unwrap_or(i8::MAX),
					entry,
				});
			}
		}
	}

	routed
}

/// Add `incoming` packages to `entry` without repeating a package already listed.
///
/// The identity that selected this merge already guarantees the two entries
/// share a source, summary, and details, so only the package list and the
/// severity still differ between targets of one changeset.
fn merge_entry_packages(entry: &mut ReleaseNotesEntry, incoming: ReleaseNotesEntry) {
	for package in incoming.packages {
		match entry
			.packages
			.iter_mut()
			.find(|existing| existing.name == package.name)
		{
			Some(existing) => existing.bump = existing.bump.max(package.bump),
			None => entry.packages.push(package),
		}
	}

	entry.bump = entry.bump.max(incoming.bump);
}

fn release_notes_entry(change: &ReleaseNoteChange, target_id: &str) -> ReleaseNotesEntry {
	let labels = if change.package_name == target_id {
		Vec::new()
	} else if change.package_labels.is_empty() {
		vec![change.package_name.clone()]
	} else {
		change.package_labels.clone()
	};

	let packages = labels
		.into_iter()
		.map(|name| ReleaseNotePackage::new(name, change.bump))
		.collect();
	ReleaseNotesEntry {
		summary: change.summary.clone(),
		details_markdown: change.details.clone(),
		packages,
		change_type: change.change_type.clone(),
		bump: change.bump,
		stream: change.stream.clone(),
		style: release_note_entry_style(change),
		provenance: release_note_provenance(change),
	}
}

fn release_note_entry_style(change: &ReleaseNoteChange) -> ReleaseNoteEntryStyle {
	release_note_entry_style_for(
		change.bump,
		change.change_type.as_deref(),
		change.details.as_deref(),
	)
}

fn release_note_entry_style_for(
	bump: BumpSeverity,
	change_type: Option<&str>,
	details: Option<&str>,
) -> ReleaseNoteEntryStyle {
	let is_breaking = bump == BumpSeverity::Major
		|| change_type.is_some_and(|change_type| matches!(change_type, "breaking" | "major"));
	let details_need_space = details.is_some_and(|details| {
		let lowercase = details.to_ascii_lowercase();
		details.contains("```") || details.contains('\n') || lowercase.contains("migration")
	});

	if is_breaking || details_need_space {
		ReleaseNoteEntryStyle::Expanded
	} else {
		ReleaseNoteEntryStyle::Compact
	}
}

fn release_note_provenance(change: &ReleaseNoteChange) -> ReleaseNoteProvenance {
	ReleaseNoteProvenance {
		source_path: change.source_path.clone(),
		changeset_path: change.changeset_path.clone(),
		change_owner: release_note_reference(
			change.change_owner.as_deref(),
			change.change_owner_link.as_deref(),
		),
		review_request: release_note_reference(
			change.review_request.as_deref(),
			change.review_request_link.as_deref(),
		),
		introduced_commit: release_note_reference(
			change.introduced_commit.as_deref(),
			change.introduced_commit_link.as_deref(),
		),
		last_updated_commit: release_note_reference(
			change.last_updated_commit.as_deref(),
			change.last_updated_commit_link.as_deref(),
		),
		related_issues: release_note_references(
			change.related_issues.as_deref(),
			change.related_issue_links.as_deref(),
		),
		closed_issues: release_note_references(
			change.closed_issues.as_deref(),
			change.closed_issue_links.as_deref(),
		),
	}
}

fn release_note_reference(
	label: Option<&str>,
	markdown_link: Option<&str>,
) -> Option<ReleaseNoteReference> {
	let label = label?.to_string();
	Some(ReleaseNoteReference {
		url: markdown_link.and_then(markdown_link_url),
		label,
	})
}

fn release_note_references(
	labels: Option<&str>,
	markdown_links: Option<&str>,
) -> Vec<ReleaseNoteReference> {
	let urls = markdown_links
		.into_iter()
		.flat_map(|links| links.split(", "))
		.map(markdown_link_url)
		.collect::<Vec<_>>();
	labels
		.into_iter()
		.flat_map(|labels| labels.split(", "))
		.enumerate()
		.map(|(index, label)| {
			ReleaseNoteReference {
				label: label.to_string(),
				url: urls.get(index).cloned().flatten(),
			}
		})
		.collect()
}

fn markdown_link_url(link: &str) -> Option<String> {
	let (_, url) = link.rsplit_once("](")?;
	url.strip_suffix(')').map(ToString::to_string)
}

fn render_changelog_release_notes(
	format: ChangelogFormat,
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	style: &ChangelogStyle,
	templates: &[String],
	target_id: &str,
	version: &str,
) -> String {
	if uses_default_change_templates(templates) {
		return render_structured_release_notes(format, document, style);
	}

	render_structured_release_notes_with(format, document, style, |entry, style| {
		render_configured_release_note_entry(entry, style, templates, target_id, version)
	})
}

fn legacy_release_notes_document(
	document: &ReleaseNotesDocument<ReleaseNotesEntry>,
	style: &ChangelogStyle,
	templates: &[String],
	target_id: &str,
	version: &str,
) -> ReleaseNotesDocument {
	ReleaseNotesDocument {
		title: document.title.clone(),
		summary: document.summary.clone(),
		sections: document
			.sections
			.iter()
			.map(|section| {
				ReleaseNotesSection {
					title: section.title.clone(),
					collapsed: section.collapsed,
					entries: section
						.entries
						.iter()
						.map(|entry| {
							render_configured_release_note_entry(
								entry, style, templates, target_id, version,
							)
						})
						.collect(),
				}
			})
			.collect(),
	}
}

fn uses_default_change_templates(templates: &[String]) -> bool {
	templates.is_empty()
		|| templates.len() == DEFAULT_CONFIGURED_CHANGE_TEMPLATES.len()
			&& templates
				.iter()
				.zip(DEFAULT_CONFIGURED_CHANGE_TEMPLATES)
				.all(|(configured, default)| configured == default)
}

fn render_configured_release_note_entry(
	entry: &ReleaseNotesEntry,
	style: &ChangelogStyle,
	templates: &[String],
	target_id: &str,
	version: &str,
) -> String {
	if uses_default_change_templates(templates) {
		return render_release_note_entry_markdown(entry, style);
	}

	for template in templates
		.iter()
		.map(String::as_str)
		.chain(DEFAULT_CHANGE_TEMPLATES)
	{
		if let Some(rendered) =
			apply_release_note_entry_template(template, entry, style, target_id, version)
		{
			return format_structured_labeled_entry(entry, &rendered, style);
		}
	}
	format_structured_labeled_entry(entry, &format!("- {}", entry.summary), style)
}

fn apply_release_note_entry_template(
	template: &str,
	entry: &ReleaseNotesEntry,
	style: &ChangelogStyle,
	target_id: &str,
	version: &str,
) -> Option<String> {
	let mut context = BTreeMap::<&str, String>::new();
	context.insert("summary", entry.summary.clone());
	context.insert(
		"package",
		if entry.packages.is_empty() {
			target_id.to_string()
		} else {
			entry
				.packages
				.iter()
				.map(|package| package.name.clone())
				.collect::<Vec<_>>()
				.join(", ")
		},
	);
	context.insert("version", version.to_string());
	context.insert("target_id", target_id.to_string());
	context.insert("bump", entry.bump.to_string());

	if let Some(value) = entry.details_markdown.as_ref() {
		context.insert("details", value.clone());
	}

	if let Some(value) = entry.change_type.as_ref() {
		context.insert("type", value.clone());
	}

	let rendered_context = render_release_note_context(entry, style);

	if !rendered_context.is_empty() {
		context.insert("context", rendered_context);
	}

	insert_provenance_template_values(&mut context, &entry.provenance);

	let jinja_context = minijinja::Value::from_serialize(&context);
	let rendered = render_jinja_template_strict(template, &jinja_context).ok()?;
	let rendered = rendered.trim().to_string();
	(!rendered.is_empty() && rendered != "-").then_some(rendered)
}

fn insert_provenance_template_values(
	context: &mut BTreeMap<&str, String>,
	provenance: &ReleaseNoteProvenance,
) {
	if let Some(value) = provenance.changeset_path.as_ref() {
		context.insert("changeset_path", value.clone());
	}

	insert_reference_template_values(
		context,
		"change_owner",
		"change_owner_link",
		provenance.change_owner.as_ref(),
	);
	insert_reference_template_values(
		context,
		"review_request",
		"review_request_link",
		provenance.review_request.as_ref(),
	);
	insert_reference_template_values(
		context,
		"introduced_commit",
		"introduced_commit_link",
		provenance.introduced_commit.as_ref(),
	);
	insert_reference_template_values(
		context,
		"last_updated_commit",
		"last_updated_commit_link",
		provenance.last_updated_commit.as_ref(),
	);
	insert_references_template_values(
		context,
		"related_issues",
		"related_issue_links",
		&provenance.related_issues,
	);
	insert_references_template_values(
		context,
		"closed_issues",
		"closed_issue_links",
		&provenance.closed_issues,
	);
}

fn insert_reference_template_values(
	context: &mut BTreeMap<&str, String>,
	label_key: &'static str,
	link_key: &'static str,
	reference: Option<&ReleaseNoteReference>,
) {
	let Some(reference) = reference else {
		return;
	};
	context.insert(label_key, reference.label.clone());
	context.insert(link_key, render_release_note_reference(reference));
}

fn insert_references_template_values(
	context: &mut BTreeMap<&str, String>,
	label_key: &'static str,
	link_key: &'static str,
	references: &[ReleaseNoteReference],
) {
	if references.is_empty() {
		return;
	}

	context.insert(
		label_key,
		references
			.iter()
			.map(|reference| reference.label.as_str())
			.collect::<Vec<_>>()
			.join(", "),
	);
	context.insert(
		link_key,
		references
			.iter()
			.map(render_release_note_reference)
			.collect::<Vec<_>>()
			.join(", "),
	);
}

/// Render the provenance block for one change.
///
/// Packages describe the change, so the `_Packages:_` line opens the block
/// directly above the owner line instead of appearing inline in the heading.
/// `Inline` joins the remaining provenance items into one line and leaves the
/// package line separate, so affected packages always read as their own column.
fn render_release_note_context(entry: &ReleaseNotesEntry, style: &ChangelogStyle) -> String {
	let package_line = render_affected_packages_metadata(entry, style);
	let mut metadata_lines = Vec::new();

	if let Some(reference) = entry.provenance.change_owner.as_ref() {
		metadata_lines.push(format!(
			"_Owner:_ {}",
			render_release_note_reference(reference)
		));
	}

	if let Some(reference) = entry.provenance.review_request.as_ref() {
		metadata_lines.push(format!(
			"_Review:_ {}",
			render_release_note_reference(reference)
		));
	} else {
		if let Some(reference) = entry.provenance.introduced_commit.as_ref() {
			metadata_lines.push(format!(
				"_Introduced in:_ {}",
				render_release_note_reference(reference)
			));
		}

		if let Some(reference) = entry.provenance.last_updated_commit.as_ref() {
			metadata_lines.push(format!(
				"_Last updated in:_ {}",
				render_release_note_reference(reference)
			));
		}
	}

	if !entry.provenance.closed_issues.is_empty() {
		metadata_lines.push(format!(
			"_Closed issues:_ {}",
			entry
				.provenance
				.closed_issues
				.iter()
				.map(render_release_note_reference)
				.collect::<Vec<_>>()
				.join(", ")
		));
	}

	if !entry.provenance.related_issues.is_empty() {
		metadata_lines.push(format!(
			"_Related issues:_ {}",
			entry
				.provenance
				.related_issues
				.iter()
				.map(render_release_note_reference)
				.collect::<Vec<_>>()
				.join(", ")
		));
	}

	let metadata = match style.metadata_style {
		MetadataStyle::Inline => metadata_lines.join(" · "),
		MetadataStyle::Blockquote => {
			metadata_lines
				.into_iter()
				.map(|line| format!("> {line}"))
				.collect::<Vec<_>>()
				.join("\n")
		}
		MetadataStyle::Plain => metadata_lines.join("\n"),
		MetadataStyle::Omit | _ => String::new(),
	};

	[package_line, Some(metadata)]
		.into_iter()
		.flatten()
		.filter(|line| !line.is_empty())
		.collect::<Vec<_>>()
		.join("\n")
}

/// Render the `_Packages:_` line for a change, if it has any packages.
fn render_affected_packages_metadata(
	entry: &ReleaseNotesEntry,
	style: &ChangelogStyle,
) -> Option<String> {
	if entry.packages.is_empty()
		|| style.package_label_style == PackageLabelStyle::Omit
		|| style.metadata_style == MetadataStyle::Omit
	{
		return None;
	}
	let packages = entry
		.packages
		.iter()
		.map(|package| {
			let name = match style.package_label_style {
				PackageLabelStyle::Badge => format!("*{}*", package.name),
				PackageLabelStyle::Inline | PackageLabelStyle::Omit | _ => {
					format!("_{}_", package.name)
				}
			};
			if style.package_bump_symbols {
				format!("{} {name}", package.symbol())
			} else {
				name
			}
		})
		.collect::<Vec<_>>()
		.join(", ");
	let line = format!("_Packages:_ {packages}");
	Some(match style.metadata_style {
		MetadataStyle::Blockquote => format!("> {line}"),
		_ => line,
	})
}

fn render_release_note_reference(reference: &ReleaseNoteReference) -> String {
	reference.url.as_deref().map_or_else(
		|| reference.label.clone(),
		|url| render_markdown_link(&reference.label, Some(url)),
	)
}

/// Insert the package line into a template-rendered entry that has no context
/// block to host it.
///
/// Templates that render `{{ context }}` already include the line, so this adds
/// nothing. A template that opens with a heading gets the line directly beneath
/// that heading, matching the built-in expanded layout: a reader learns what the
/// change affects before reading the body. Any other template receives the line
/// as its final provenance line.
fn format_structured_labeled_entry(
	entry: &ReleaseNotesEntry,
	rendered: &str,
	style: &ChangelogStyle,
) -> String {
	let Some(package_line) = render_affected_packages_metadata(entry, style) else {
		return rendered.to_string();
	};

	if rendered.contains(&package_line) {
		return rendered.to_string();
	}

	if let Some((heading, body)) = rendered.split_once('\n')
		&& heading.starts_with('#')
	{
		return format!("{heading}\n{package_line}\n{body}");
	}
	format!("{rendered}\n{package_line}")
}

fn config_package_id(package: &PackageRecord) -> String {
	package
		.metadata
		.get("config_id")
		.cloned()
		.unwrap_or_else(|| package.name.clone())
}

const DEFAULT_CHANGE_TEMPLATES: [&str; 3] = [
	"#### {{ summary }}\n\n{{ details }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ details }}",
	"- {{ summary }}",
];

const DEFAULT_CONFIGURED_CHANGE_TEMPLATES: [&str; 4] = [
	"#### {{ summary }}\n\n{{ details }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ details }}",
	"- {{ summary }}",
];

#[cfg(test)]
#[path = "__tests__/changelog_tests.rs"]
mod tests;
