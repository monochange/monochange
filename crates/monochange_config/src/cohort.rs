//! Release cohort configuration parsing, structural validation, effective
//! settings resolution, and interim L3 guard checks.
//!
//! Workspaces without `[cohort.*]` tables place all owners in the implicit
//! `default` cohort with unchanged behavior.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;

use monochange_core::ChangelogOutputMode;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageDefinition;
use monochange_core::PackageType;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::WorkspaceConfiguration;
use monochange_core::cohort::CohortDefinition;
use monochange_core::cohort::CohortPullRequestOverrides;
use monochange_core::cohort::CrossCohortBumps;
use monochange_core::cohort::DEFAULT_COHORT_ID;
use monochange_core::cohort::validate_cohort_id;
use monochange_core::normalize_path;
use serde::Deserialize;
use serde::Serialize;
use toml_edit::Document;
use toml_edit::Item;
use toml_edit::TableLike;

use super::LabeledSpan;
use super::change_template_variables;
use super::config_diagnostic;
use super::config_field_label;
use super::config_section_label;
use super::find_section_field_range;
use super::find_section_header_range;
use super::range_to_span;

/// Default cut base branch template for named cohorts (and for any cohort when
/// multiple cohorts use `strategy = "cut"` without an explicit global template).
pub const DEFAULT_NAMED_COHORT_CUT_BRANCH_TEMPLATE: &str = "release/{{ cohort }}/{{ cut_id }}";

/// Repository-wide keys under `[source.pull_requests]` that cannot be
/// overridden inside `[cohort.<id>.pull_requests]`.
const REPOSITORY_WIDE_PULL_REQUEST_KEYS: &[&str] = &["enabled", "base", "branch_prefix", "sync"];

/// Raw `[cohort.<id>]` table deserialized from `monochange.toml`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "cohort_definition"))]
pub(crate) struct RawCohortDefinition {
	/// Non-empty list of package or group ids belonging to this cohort.
	pub(crate) members: Vec<String>,
	/// Optional override controlling whether GitHub marks this cohort's
	/// published release as `Latest`.
	#[serde(default)]
	pub(crate) latest: Option<bool>,
	/// Policy controlling dependency-graph bumps crossing into this cohort.
	#[serde(default)]
	pub(crate) cross_cohort_bumps: CrossCohortBumps,
	/// Per-cohort overrides layered onto `[source.pull_requests]`.
	#[serde(default)]
	pub(crate) pull_requests: CohortPullRequestOverrides,
}

/// Effective resolved state of one release cohort (`default` or a named
/// `[cohort.<id>]`).
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ResolvedCohort {
	/// Cohort identifier (`"default"` or a validated named cohort id).
	pub id: String,
	/// Sorted release owner ids (group ids and ungrouped package ids) owned by
	/// this cohort.
	pub members: Vec<String>,
	/// Effective pull request settings after inheriting `[source.pull_requests]`
	/// and applying any cohort-level overrides.
	pub pull_requests: ProviderMergeRequestSettings,
	/// Effective release branch (or cut branch template with `{{ cohort }}`
	/// rendered) for this cohort.
	pub release_branch: String,
	/// Whether GitHub should mark this cohort's published release as `Latest`.
	pub latest: bool,
	/// Policy controlling cross-cohort dependency bumps into this cohort.
	pub cross_cohort_bumps: CrossCohortBumps,
}

/// Fully validated workspace configuration paired with its parsed and resolved
/// release cohorts.
///
/// Keeping cohort state in this companion wrapper preserves source
/// compatibility for existing [`WorkspaceConfiguration`] struct literals while
/// ensuring cohort configuration is always parsed, validated, and available to
/// cohort-aware callers.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LoadedWorkspaceConfiguration {
	/// Validated workspace configuration.
	pub configuration: WorkspaceConfiguration,
	/// Declared named cohorts from `[cohort.<id>]`, sorted by cohort id.
	pub cohorts: Vec<CohortDefinition>,
	/// Effective cohorts in display order (`default` first when present,
	/// followed by named cohorts sorted by id).
	pub resolved_cohorts: Vec<ResolvedCohort>,
}

impl LoadedWorkspaceConfiguration {
	/// Return `true` when `monochange.toml` declares at least one `[cohort.*]`
	/// table.
	#[must_use]
	pub fn has_cohorts(&self) -> bool {
		!self.cohorts.is_empty()
	}

	/// Return the cohort id owning release owner `owner_id` (package or group id).
	#[must_use]
	pub fn cohort_for_owner(&self, owner_id: &str) -> &str {
		self.cohorts
			.iter()
			.find(|cohort| cohort.members.iter().any(|member| member == owner_id))
			.map_or(DEFAULT_COHORT_ID, |cohort| cohort.id.as_str())
	}

	/// Return the cohort id owning `package_id`, resolving through its group if
	/// the package belongs to a configured `[group.<id>]`.
	#[must_use]
	pub fn cohort_for_package(&self, package_id: &str) -> &str {
		let owner_id = self
			.configuration
			.group_for_package(package_id)
			.map_or(package_id, |group| group.id.as_str());

		self.cohort_for_owner(owner_id)
	}

	/// Return the cohort id owning a configured package or group target id.
	#[must_use]
	pub fn cohort_for_target(&self, target_id: &str) -> &str {
		if self.configuration.group_by_id(target_id).is_some() {
			self.cohort_for_owner(target_id)
		} else {
			self.cohort_for_package(target_id)
		}
	}

	/// Return the list of valid concrete cohort identifiers (`default` followed
	/// by declared named cohort ids in sorted order).
	#[must_use]
	pub fn valid_concrete_cohort_ids(&self) -> Vec<&str> {
		let mut ids = Vec::with_capacity(self.cohorts.len() + 1);
		ids.push(DEFAULT_COHORT_ID);
		ids.extend(self.cohorts.iter().map(|cohort| cohort.id.as_str()));
		ids
	}

	/// Return any active interim guard errors for this configuration.
	#[must_use]
	pub fn interim_guard_errors(&self) -> Vec<String> {
		cohort_interim_guard_errors(&self.configuration, &self.cohorts)
	}

	/// Fail if any active interim guard blocks validation or release planning.
	///
	/// # Errors
	///
	/// Returns [`MonochangeError::Config`] listing every applicable interim
	/// guard error when an unsupported cohort combination (such as
	/// `strategy = "cut"` before L9) is configured.
	#[must_use = "the guard result must be checked"]
	pub fn validate_interim_guards(&self) -> MonochangeResult<()> {
		validate_cohort_interim_guards(&self.configuration, &self.cohorts)
	}
}

/// Raw `[cohort.*]` wrapper used to load declared cohorts cheaply when
/// `WorkspaceConfiguration` has already been validated.
#[derive(Debug, Default, Deserialize)]
struct CohortSectionOnly {
	#[serde(default)]
	cohort: BTreeMap<String, RawCohortDefinition>,
}

/// Load declared `[cohort.*]` definitions from `monochange.toml` without
/// repeating full package/glob validation.
///
/// # Errors
///
/// Returns an I/O or TOML syntax error if `monochange.toml` exists but cannot
/// be read or parsed.
#[must_use = "the cohort list result must be checked"]
pub fn load_declared_cohorts(root: &Path) -> MonochangeResult<Vec<CohortDefinition>> {
	let path = super::config_path(root);

	let contents = match fs::read_to_string(&path) {
		Ok(contents) => contents,

		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
		Err(error) => {
			return Err(MonochangeError::Io(format!(
				"failed to read {}: {error}",
				path.display()
			)));
		}
	};

	let parsed = toml::from_str::<CohortSectionOnly>(&contents)
		.map_err(|error| super::toml_syntax_diagnostic(&path, &contents, &error))?;

	Ok(parsed
		.cohort
		.into_iter()
		.map(|(id, raw)| {
			let mut members = raw.members;
			members.sort();

			CohortDefinition {
				id,
				members,
				latest: raw.latest,
				cross_cohort_bumps: raw.cross_cohort_bumps,
				pull_requests: raw.pull_requests,
			}
		})
		.collect())
}

/// Return any active interim guard errors for `configuration` and `cohorts`.
///
/// Workspaces without declared `[cohort.*]` tables return an empty vector.
/// Rolling cohorts are supported from L4 onward; `strategy = "cut"` remains
/// guarded until L9 implements cohort-aware cuts.
#[must_use]
pub fn cohort_interim_guard_errors(
	configuration: &WorkspaceConfiguration,
	cohorts: &[CohortDefinition],
) -> Vec<String> {
	if cohorts.is_empty() {
		return Vec::new();
	}

	let mut errors = Vec::new();

	let base_is_cut = configuration
		.source
		.as_ref()
		.is_some_and(|source| source.pull_requests.strategy.is_cut());
	let mut cut_sources = Vec::new();

	if base_is_cut {
		cut_sources.push("`[source.pull_requests]`".to_string());
	}

	for cohort in cohorts {
		let effective_is_cut = cohort
			.pull_requests
			.strategy
			.as_ref()
			.map_or(base_is_cut, ReleasePullRequestStrategy::is_cut);

		if effective_is_cut {
			cut_sources.push(format!("`[cohort.{}.pull_requests]`", cohort.id));
		}
	}

	if !cut_sources.is_empty() {
		errors.push(format!(
			"release cohorts do not support `strategy = \"cut\"` yet (effective cut strategy configured via {})",
			cut_sources.join(", ")
		));
	}

	errors
}

/// Fail if any active L3 interim guard blocks validation or release planning.
///
/// # Errors
///
/// Returns [`MonochangeError::Config`] when `[cohort.*]` tables are declared
/// while cohort-scoped planning or cohort-aware cut strategy is not yet
/// enabled.
#[must_use = "the guard result must be checked"]
pub fn validate_cohort_interim_guards(
	configuration: &WorkspaceConfiguration,
	cohorts: &[CohortDefinition],
) -> MonochangeResult<()> {
	let errors = cohort_interim_guard_errors(configuration, cohorts);

	if errors.is_empty() {
		return Ok(());
	}

	Err(MonochangeError::Config(errors.join("\n")))
}

/// Attach an actionable help message when a TOML deserialization error rejects
/// an unknown key inside `[cohort.<id>]`, `[cohort.<id>.pull_requests]`, or
/// `[cohort.<id>.pull_requests.cut]`.
pub(crate) fn unknown_cohort_key_help(
	contents: &str,
	span: &Range<usize>,
	message: &str,
) -> Option<String> {
	let unknown_key = extract_unknown_field_name(message)?;
	let context = find_cohort_table_context_for_span(contents, span)?;

	match context {
		CohortKeyContext::Cohort => {
			Some(
				"supported keys under `[cohort.<id>]` are `members`, `latest`, `cross_cohort_bumps`, and `pull_requests`"
					.to_string(),
			)
		}
		CohortKeyContext::PullRequests => {
			if REPOSITORY_WIDE_PULL_REQUEST_KEYS.contains(&unknown_key) {
				Some(format!(
					"`{unknown_key}` is repository-wide and cannot be overridden per cohort; configure it under `[source.pull_requests]` instead"
				))
			} else {
				Some(
					"supported keys under `[cohort.<id>.pull_requests]` are `strategy`, `title`, `commit_subject`, `labels`, `auto_merge`, `verified_commits`, `body_style`, `max_body_chars`, and `cut`"
						.to_string(),
				)
			}
		}
		CohortKeyContext::PullRequestsCut => {
			Some(
				"supported keys under `[cohort.<id>.pull_requests.cut]` are `branch_template`, `trigger`, `source_commit`, `refresh_command`, `status_banner`, and `retention`"
					.to_string(),
			)
		}
	}
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum CohortKeyContext {
	Cohort,
	PullRequests,
	PullRequestsCut,
}

fn extract_unknown_field_name(message: &str) -> Option<&str> {
	let rest = message.strip_prefix("unknown field `")?;
	let end = rest.find('`')?;
	rest.get(..end)
}

fn find_cohort_table_context_for_span(
	contents: &str,
	span: &Range<usize>,
) -> Option<CohortKeyContext> {
	let document = Document::parse(contents).ok()?;
	let cohorts = document.get("cohort")?.as_table_like()?;

	for (_, cohort_item) in cohorts.iter() {
		let Some(cohort_table) = cohort_item.as_table_like() else {
			continue;
		};

		if let Some(pull_requests_item) = cohort_table.get("pull_requests")
			&& let Some(pull_requests_table) = pull_requests_item.as_table_like()
		{
			if let Some(cut_item) = pull_requests_table.get("cut")
				&& let Some(cut_table) = cut_item.as_table_like()
				&& table_contains_key_span(cut_table, span)
			{
				return Some(CohortKeyContext::PullRequestsCut);
			}

			if table_contains_key_span(pull_requests_table, span) {
				return Some(CohortKeyContext::PullRequests);
			}
		}

		if table_contains_key_span(cohort_table, span) {
			return Some(CohortKeyContext::Cohort);
		}
	}

	None
}

fn table_contains_key_span(table: &dyn TableLike, span: &Range<usize>) -> bool {
	table.iter().any(|(key, _)| {
		table
			.key(key)
			.and_then(toml_edit::Key::span)
			.is_some_and(|key_span| key_span == *span)
	})
}

/// Parse, structurally validate, and resolve `[cohort.*]` configuration.
///
/// Validates:
/// - cohort id syntax and reserved ids (`default`, `release`, `all`)
/// - non-empty, known, non-duplicate `members`
/// - invariant 1: disjoint ownership across cohorts
/// - invariant 2: groups are atomic (members of a group cannot be listed directly)
/// - invariant 3: shared Cargo `[workspace.package].version` and shared `versioned_files`
/// - invariant 4: one writer per changelog path and no cross-cohort append-mode outputs
/// - invariant 6: at most one cohort sets `latest = true`
/// - invariant 7: unique cut branch templates including `{{ cohort }}` when >1 cohort cuts
/// - per-cohort `[cohort.<id>.pull_requests]` field validity
pub(crate) fn build_and_validate_cohorts(
	root: &Path,
	contents: &str,
	raw_cohorts: BTreeMap<String, RawCohortDefinition>,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<(Vec<CohortDefinition>, Vec<ResolvedCohort>)> {
	let explicit_source_cut_branch_template = has_explicit_source_cut_branch_template(contents);
	let package_ids: BTreeSet<&str> = configuration
		.packages
		.iter()
		.map(|package| package.id.as_str())
		.collect();
	let group_ids: BTreeSet<&str> = configuration
		.groups
		.iter()
		.map(|group| group.id.as_str())
		.collect();
	let package_to_group: BTreeMap<&str, &str> = configuration
		.groups
		.iter()
		.flat_map(|group| {
			group
				.packages
				.iter()
				.map(move |package_id| (package_id.as_str(), group.id.as_str()))
		})
		.collect();

	// Precompute group -> cohort ownership so invariant 2 errors can name the
	// group's assigned cohort when applicable.
	let mut group_to_cohort = BTreeMap::<String, String>::new();

	for (cohort_id, raw) in &raw_cohorts {
		for member in &raw.members {
			if group_ids.contains(member.as_str()) {
				group_to_cohort
					.entry(member.clone())
					.or_insert_with(|| cohort_id.clone());
			}
		}
	}

	let mut cohorts = Vec::with_capacity(raw_cohorts.len());
	let mut owner_to_cohort = BTreeMap::<String, String>::new();
	let mut explicit_latest_cohorts = Vec::<String>::new();

	for (id, raw) in raw_cohorts {
		validate_cohort_id(&id).map_err(|error| {
			config_diagnostic(
				contents,
				error.to_string(),
				vec![config_section_label(
					contents,
					"cohort",
					&id,
					"invalid cohort id",
				)],
				Some(
					"use lowercase ASCII letters and digits separated by single `-` or `_` characters, and do not declare reserved ids (`default`, `release`, `all`)"
						.to_string(),
				),
			)
		})?;

		if raw.members.is_empty() {
			return Err(config_diagnostic(
				contents,
				format!("cohort `{id}` must declare at least one package or group in `members`"),
				vec![config_field_label(
					contents,
					"cohort",
					&id,
					"members",
					"empty cohort members list",
				)],
				Some(
					"add one or more configured package or group ids to `members`, or remove the empty `[cohort.<id>]` table"
						.to_string(),
				),
			));
		}

		for member in &raw.members {
			if let Some(&group_id) = package_to_group.get(member.as_str()) {
				let group_location = match group_to_cohort.get(group_id).map(String::as_str) {
					Some(assigned_cohort) if assigned_cohort == id => {
						format!("group `{group_id}` is already assigned to cohort `{id}`")
					}

					Some(assigned_cohort) => {
						format!("group `{group_id}` belongs to cohort `{assigned_cohort}`")
					}
					None => {
						format!(
							"group `{group_id}` belongs to the implicit `{DEFAULT_COHORT_ID}` cohort"
						)
					}
				};

				return Err(config_diagnostic(
					contents,
					format!(
						"cohort `{id}` cannot list package `{member}` directly because it belongs to group `{group_id}` ({group_location})"
					),
					vec![cohort_member_label(
						contents,
						&id,
						member,
						"member of an atomic version group",
					)],
					Some(format!(
						"groups are atomic across cohorts; assign `{group_id}` to one cohort instead of listing `{member}`"
					)),
				));
			}

			if !package_ids.contains(member.as_str()) && !group_ids.contains(member.as_str()) {
				return Err(config_diagnostic(
					contents,
					format!("cohort `{id}` references unknown package or group `{member}`"),
					vec![cohort_member_label(
						contents,
						&id,
						member,
						"unknown package or group id",
					)],
					Some(
						"reference a configured `[package.<id>]` or `[group.<id>]` in `members`"
							.to_string(),
					),
				));
			}

			if let Some(existing_cohort) = owner_to_cohort.insert(member.clone(), id.clone()) {
				if existing_cohort == id {
					return Err(config_diagnostic(
						contents,
						format!("cohort `{id}` lists `{member}` more than once in `members`"),
						vec![cohort_member_label(
							contents,
							&id,
							member,
							"duplicate cohort member",
						)],
						Some(format!("list `{member}` once in `[cohort.{id}].members`")),
					));
				}

				return Err(config_diagnostic(
					contents,
					format!(
						"owner `{member}` is assigned to both cohort `{existing_cohort}` and cohort `{id}`"
					),
					vec![
						cohort_member_label(
							contents,
							&existing_cohort,
							member,
							"first cohort assignment",
						),
						cohort_member_label(contents, &id, member, "conflicting cohort assignment"),
					],
					Some(format!(
						"each package or group may belong to at most one cohort; remove `{member}` from either `[cohort.{existing_cohort}]` or `[cohort.{id}]`"
					)),
				));
			}
		}

		validate_cohort_pull_request_overrides(contents, &id, &raw.pull_requests, configuration)?;

		if raw.latest == Some(true) {
			explicit_latest_cohorts.push(id.clone());
		}

		let mut sorted_members = raw.members;
		sorted_members.sort();

		cohorts.push(CohortDefinition {
			id,
			members: sorted_members,
			latest: raw.latest,
			cross_cohort_bumps: raw.cross_cohort_bumps,
			pull_requests: raw.pull_requests,
		});
	}

	// Invariant 6: at most one cohort may set `latest = true`.
	if explicit_latest_cohorts.len() > 1 {
		let labels = explicit_latest_cohorts
			.iter()
			.map(|cohort_id| {
				config_field_label(
					contents,
					"cohort",
					cohort_id,
					"latest",
					"sets `latest = true`",
				)
			})
			.collect();
		let joined = explicit_latest_cohorts
			.iter()
			.map(|cohort_id| format!("`{cohort_id}`"))
			.collect::<Vec<_>>()
			.join(", ");

		return Err(config_diagnostic(
			contents,
			format!("at most one cohort may set `latest = true`, but found multiple: {joined}"),
			labels,
			Some(
				"keep `latest = true` on at most one cohort and set `latest = false` (or omit `latest`) on the others"
					.to_string(),
			),
		));
	}

	if !cohorts.is_empty() {
		validate_shared_cargo_workspace_versions(
			root,
			contents,
			configuration,
			&owner_to_cohort,
			&package_to_group,
		)?;
		validate_shared_versioned_files(
			root,
			contents,
			configuration,
			&owner_to_cohort,
			&package_to_group,
		)?;
		validate_changelog_writers(
			root,
			contents,
			configuration,
			&owner_to_cohort,
			&package_to_group,
		)?;
	}

	let resolved_cohorts = resolve_cohorts(
		contents,
		configuration,
		&cohorts,
		&owner_to_cohort,
		&package_to_group,
		explicit_source_cut_branch_template,
	)?;

	Ok((cohorts, resolved_cohorts))
}

fn validate_cohort_pull_request_overrides(
	contents: &str,
	cohort_id: &str,
	overrides: &CohortPullRequestOverrides,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<()> {
	let base_pr = configuration
		.source
		.as_ref()
		.map_or_else(ProviderMergeRequestSettings::default, |source| {
			source.pull_requests.clone()
		});
	let base_branch = base_pr.base.trim();

	if let Some(title) = &overrides.title
		&& title.trim().is_empty()
	{
		return Err(cohort_pr_diagnostic(
			contents,
			cohort_id,
			Some("title"),
			format!("[cohort.{cohort_id}.pull_requests].title must not be empty"),
			"provide a non-empty title template or omit `title` to inherit `[source.pull_requests].title`",
		));
	}

	if let Some(commit_subject) = &overrides.commit_subject
		&& commit_subject.trim().is_empty()
	{
		return Err(cohort_pr_diagnostic(
			contents,
			cohort_id,
			Some("commit_subject"),
			format!("[cohort.{cohort_id}.pull_requests].commit_subject must not be empty"),
			"provide a non-empty commit subject template or omit `commit_subject` to inherit `[source.pull_requests].commit_subject`",
		));
	}

	if let Some(labels) = &overrides.labels
		&& labels.iter().any(|label| label.trim().is_empty())
	{
		return Err(cohort_pr_diagnostic(
			contents,
			cohort_id,
			Some("labels"),
			format!("[cohort.{cohort_id}.pull_requests].labels must not include empty values"),
			"remove empty strings from `labels`",
		));
	}

	if overrides.max_body_chars == Some(0) {
		return Err(cohort_pr_diagnostic(
			contents,
			cohort_id,
			Some("max_body_chars"),
			format!("[cohort.{cohort_id}.pull_requests].max_body_chars must be greater than 0"),
			"set `max_body_chars` to a positive integer or omit it to inherit `[source.pull_requests].max_body_chars`",
		));
	}

	if let Some(cut) = &overrides.cut {
		if let Some(branch_template) = &cut.branch_template {
			if branch_template.trim().is_empty() {
				return Err(cohort_pr_cut_diagnostic(
					contents,
					cohort_id,
					Some("branch_template"),
					format!(
						"[cohort.{cohort_id}.pull_requests.cut].branch_template must not be empty"
					),
					"set a non-empty branch template such as `release/{{ cohort }}/{{ cut_id }}`",
				));
			}

			if branch_template.trim() == base_branch {
				return Err(cohort_pr_cut_diagnostic(
					contents,
					cohort_id,
					Some("branch_template"),
					format!(
						"[cohort.{cohort_id}.pull_requests.cut].branch_template must not equal [source.pull_requests].base (`{base_branch}`)"
					),
					"choose a cut branch template distinct from the base branch, such as `release/{{ cohort }}/{{ cut_id }}`",
				));
			}
		}

		if let Some(refresh_command) = &cut.refresh_command
			&& refresh_command.trim().is_empty()
		{
			return Err(cohort_pr_cut_diagnostic(
				contents,
				cohort_id,
				Some("refresh_command"),
				format!("[cohort.{cohort_id}.pull_requests.cut].refresh_command must not be empty"),
				"set a non-empty refresh command such as `/refresh` or omit it to inherit `[source.pull_requests.cut].refresh_command`",
			));
		}
	}

	Ok(())
}

/// Invariant 3a: Cargo packages inheriting `[workspace.package].version` from
/// the same Cargo workspace root must belong to the same cohort.
fn validate_shared_cargo_workspace_versions(
	root: &Path,
	contents: &str,
	configuration: &WorkspaceConfiguration,
	owner_to_cohort: &BTreeMap<String, String>,
	package_to_group: &BTreeMap<&str, &str>,
) -> MonochangeResult<()> {
	let mut inheriting_by_workspace_root =
		BTreeMap::<PathBuf, Vec<(&PackageDefinition, &str)>>::new();

	for package in &configuration.packages {
		if package.package_type != PackageType::Cargo {
			continue;
		}

		let manifest_path = root.join(&package.path).join("Cargo.toml");

		if !cargo_manifest_inherits_workspace_version(&manifest_path) {
			continue;
		}

		let Some(workspace_manifest) =
			find_cargo_workspace_manifest(root, &root.join(&package.path))
		else {
			continue;
		};

		let cohort_id = resolve_package_cohort(&package.id, owner_to_cohort, package_to_group);
		inheriting_by_workspace_root
			.entry(workspace_manifest)
			.or_default()
			.push((package, cohort_id));
	}

	for (workspace_manifest, entries) in inheriting_by_workspace_root {
		let distinct_cohorts: BTreeSet<&str> = entries.iter().map(|(_, cohort)| *cohort).collect();

		if distinct_cohorts.len() <= 1 {
			continue;
		}

		let relative_manifest = display_relative_path(root, &workspace_manifest);
		let details = entries
			.iter()
			.map(|(package, cohort)| format!("`{}` (cohort `{cohort}`)", package.id))
			.collect::<Vec<_>>()
			.join(", ");
		let labels = entries
			.iter()
			.map(|(package, _)| {
				config_section_label(
					contents,
					"package",
					&package.id,
					"inherits `[workspace.package].version`",
				)
			})
			.collect();

		return Err(config_diagnostic(
			contents,
			format!(
				"cargo packages inheriting `[workspace.package].version` from `{relative_manifest}` must belong to the same cohort, but span multiple cohorts: {details}"
			),
			labels,
			Some(
				"place all Cargo packages sharing `[workspace.package].version` in the same cohort, or give independent cohorts explicit package versions in their Cargo.toml"
					.to_string(),
			),
		));
	}

	Ok(())
}

fn cargo_manifest_inherits_workspace_version(manifest_path: &Path) -> bool {
	let Ok(contents) = fs::read_to_string(manifest_path) else {
		return false;
	};
	let Ok(parsed) = toml::from_str::<toml::Value>(&contents) else {
		return false;
	};

	parsed
		.get("package")
		.and_then(toml::Value::as_table)
		.and_then(|package| package.get("version"))
		.and_then(toml::Value::as_table)
		.and_then(|version| version.get("workspace"))
		.and_then(toml::Value::as_bool)
		.unwrap_or(false)
}

fn find_cargo_workspace_manifest(root: &Path, package_dir: &Path) -> Option<PathBuf> {
	let normalized_root = normalize_path(root);
	let mut current = Some(normalize_path(package_dir));

	while let Some(directory) = current {
		let candidate = directory.join("Cargo.toml");

		if candidate.is_file()
			&& let Ok(contents) = fs::read_to_string(&candidate)
			&& let Ok(parsed) = toml::from_str::<toml::Value>(&contents)
			&& parsed.get("workspace").is_some()
		{
			return Some(candidate);
		}

		if directory == normalized_root {
			break;
		}

		current = directory.parent().map(Path::to_path_buf);
	}

	None
}

/// Invariant 3b: Packages or groups that share a resolved `versioned_files`
/// path (including glob matches) must belong to the same cohort.
fn validate_shared_versioned_files(
	root: &Path,
	contents: &str,
	configuration: &WorkspaceConfiguration,
	owner_to_cohort: &BTreeMap<String, String>,
	package_to_group: &BTreeMap<&str, &str>,
) -> MonochangeResult<()> {
	let mut owners_by_path = BTreeMap::<PathBuf, BTreeSet<(String, String, String, String)>>::new();
	let mut glob_patterns = BTreeSet::<&str>::new();

	for package in &configuration.packages {
		for versioned_file in &package.versioned_files {
			if monochange_core::workspace_glob_has_magic(&versioned_file.path) {
				glob_patterns.insert(versioned_file.path.as_str());
			}
		}
	}

	for group in &configuration.groups {
		for versioned_file in &group.versioned_files {
			if monochange_core::workspace_glob_has_magic(&versioned_file.path) {
				glob_patterns.insert(versioned_file.path.as_str());
			}
		}
	}

	let glob_matches = if glob_patterns.is_empty() {
		BTreeMap::new()
	} else {
		monochange_core::workspace_glob_files_many(root, glob_patterns)?
	};

	for package in &configuration.packages {
		let cohort_id = resolve_package_cohort(&package.id, owner_to_cohort, package_to_group);

		for versioned_file in &package.versioned_files {
			for resolved in
				resolve_versioned_file_targets(root, &versioned_file.path, &glob_matches)
			{
				owners_by_path.entry(resolved).or_default().insert((
					"package".to_string(),
					package.id.clone(),
					format!("package `{}`", package.id),
					cohort_id.to_string(),
				));
			}
		}
	}

	for group in &configuration.groups {
		let cohort_id = resolve_owner_cohort(&group.id, owner_to_cohort);

		for versioned_file in &group.versioned_files {
			for resolved in
				resolve_versioned_file_targets(root, &versioned_file.path, &glob_matches)
			{
				owners_by_path.entry(resolved).or_default().insert((
					"group".to_string(),
					group.id.clone(),
					format!("group `{}`", group.id),
					cohort_id.to_string(),
				));
			}
		}
	}

	for (shared_path, writers) in owners_by_path {
		let distinct_cohorts: BTreeSet<&str> = writers
			.iter()
			.map(|(_, _, _, cohort)| cohort.as_str())
			.collect();

		if distinct_cohorts.len() <= 1 {
			continue;
		}

		let display_path = display_relative_path(root, &shared_path);
		let details = writers
			.iter()
			.map(|(_, _, label, cohort)| format!("{label} (cohort `{cohort}`)"))
			.collect::<Vec<_>>()
			.join(", ");
		let mut seen_labels = BTreeSet::new();
		let labels = writers
			.iter()
			.filter(|(kind, id, ..)| seen_labels.insert((kind.as_str(), id.as_str())))
			.map(|(kind, id, ..)| {
				config_section_label(contents, kind, id, "writes shared `versioned_files` entry")
			})
			.collect();

		return Err(config_diagnostic(
			contents,
			format!(
				"versioned file `{display_path}` is shared across multiple cohorts: {details}"
			),
			labels,
			Some(
				"keep owners that update the same `versioned_files` path in one cohort, remove the shared entry, or set `ignore_ecosystem_versioned_files = true` on packages that should not inherit it"
					.to_string(),
			),
		));
	}

	Ok(())
}

fn resolve_versioned_file_targets(
	root: &Path,
	pattern: &str,
	glob_matches: &BTreeMap<String, Vec<PathBuf>>,
) -> Vec<PathBuf> {
	if monochange_core::workspace_glob_has_magic(pattern) {
		if let Some(matches) = glob_matches.get(pattern)
			&& !matches.is_empty()
		{
			return matches
				.iter()
				.map(|path| normalize_workspace_target_path(root, path))
				.collect();
		}

		let normalized_pattern = normalize_relative_pattern(pattern);
		return vec![normalize_workspace_target_path(
			root,
			Path::new(normalized_pattern),
		)];
	}

	vec![normalize_workspace_target_path(root, Path::new(pattern))]
}

fn normalize_relative_pattern(pattern: &str) -> &str {
	let mut current = pattern;

	while let Some(stripped) = current.strip_prefix("./") {
		current = stripped;
	}

	current
}

/// Invariant 4: Each changelog path can be written only by owners of one
/// cohort, and append-mode named outputs cannot span multiple cohorts.
fn validate_changelog_writers(
	root: &Path,
	contents: &str,
	configuration: &WorkspaceConfiguration,
	owner_to_cohort: &BTreeMap<String, String>,
	package_to_group: &BTreeMap<&str, &str>,
) -> MonochangeResult<()> {
	let mut writers_by_path =
		BTreeMap::<PathBuf, BTreeSet<(String, String, String, String)>>::new();

	for package in &configuration.packages {
		let Some(changelog) = &package.changelog else {
			continue;
		};
		let cohort_id = resolve_package_cohort(&package.id, owner_to_cohort, package_to_group);
		let path = normalize_workspace_target_path(root, &changelog.path);

		writers_by_path.entry(path).or_default().insert((
			"package".to_string(),
			package.id.clone(),
			format!("package `{}`", package.id),
			cohort_id.to_string(),
		));
	}

	for group in &configuration.groups {
		let Some(changelog) = &group.changelog else {
			continue;
		};
		let cohort_id = resolve_owner_cohort(&group.id, owner_to_cohort);
		let path = normalize_workspace_target_path(root, &changelog.path);

		writers_by_path.entry(path).or_default().insert((
			"group".to_string(),
			group.id.clone(),
			format!("group `{}`", group.id),
			cohort_id.to_string(),
		));
	}

	for (output_id, output) in &configuration.changelog.outputs {
		let mut output_cohorts = BTreeSet::<&str>::new();

		for target_id in &output.targets {
			let cohort_id = if configuration.group_by_id(target_id).is_some() {
				resolve_owner_cohort(target_id, owner_to_cohort)
			} else {
				resolve_package_cohort(target_id, owner_to_cohort, package_to_group)
			};

			output_cohorts.insert(cohort_id);

			let owner_path = configuration
				.package_by_id(target_id)
				.map_or_else(|| Path::new("."), |package| package.path.as_path());
			let rendered_path =
				render_named_output_path_pattern(root, &output.path, owner_path, target_id);

			writers_by_path.entry(rendered_path).or_default().insert((
				"changelog.outputs".to_string(),
				output_id.clone(),
				format!("changelog output `{output_id}` (target `{target_id}`)"),
				cohort_id.to_string(),
			));
		}

		if output.mode == ChangelogOutputMode::Append && output_cohorts.len() > 1 {
			let cohort_list = output_cohorts
				.iter()
				.map(|cohort| format!("`{cohort}`"))
				.collect::<Vec<_>>()
				.join(", ");

			return Err(config_diagnostic(
				contents,
				format!(
					"append-mode changelog output `{output_id}` spans multiple cohorts ({cohort_list})"
				),
				vec![config_section_label(
					contents,
					"changelog.outputs",
					output_id,
					"append-mode output spans cohorts",
				)],
				Some(
					"split `[changelog.outputs.<id>]` so each append-mode output targets owners from a single cohort"
						.to_string(),
				),
			));
		}
	}

	for (changelog_path, writers) in writers_by_path {
		let distinct_cohorts: BTreeSet<&str> = writers
			.iter()
			.map(|(_, _, _, cohort)| cohort.as_str())
			.collect();

		if distinct_cohorts.len() <= 1 {
			continue;
		}

		let display_path = display_relative_path(root, &changelog_path);
		let details = writers
			.iter()
			.map(|(_, _, label, cohort)| format!("{label} (cohort `{cohort}`)"))
			.collect::<Vec<_>>()
			.join(", ");
		let mut seen_labels = BTreeSet::new();
		let labels = writers
			.iter()
			.filter(|(kind, id, ..)| seen_labels.insert((kind.as_str(), id.as_str())))
			.map(|(kind, id, ..)| {
				config_section_label(contents, kind, id, "writes shared changelog path")
			})
			.collect();

		return Err(config_diagnostic(
			contents,
			format!(
				"changelog path `{display_path}` is written by multiple cohorts: {details}"
			),
			labels,
			Some(
				"give each cohort its own changelog path or move owners sharing that changelog into the same cohort"
					.to_string(),
			),
		));
	}

	Ok(())
}

fn normalize_workspace_target_path(root: &Path, path: &Path) -> PathBuf {
	let base = normalize_path(root);
	let full = if path.is_absolute() {
		path.to_path_buf()
	} else {
		base.join(path)
	};

	canonicalize_existing_ancestor(&full)
}

fn canonicalize_existing_ancestor(path: &Path) -> PathBuf {
	if let Ok(canonical) = fs::canonicalize(path) {
		return canonical;
	}

	let lexical = clean_lexical_path(path);
	let mut suffix = Vec::new();
	let mut current = lexical.as_path();

	while let Some(parent) = current.parent() {
		if let Some(name) = current.file_name() {
			suffix.push(name.to_os_string());
		}

		if let Ok(mut canonical) = fs::canonicalize(parent) {
			for component in suffix.into_iter().rev() {
				canonical.push(component);
			}

			return canonical;
		}

		current = parent;
	}

	lexical
}

fn clean_lexical_path(path: &Path) -> PathBuf {
	use std::path::Component;

	let mut cleaned = PathBuf::new();

	for component in path.components() {
		match component {
			Component::CurDir => {}
			Component::ParentDir => {
				if !cleaned.pop() {
					cleaned.push(component.as_os_str());
				}
			}
			other => cleaned.push(other.as_os_str()),
		}
	}

	cleaned
}

fn render_named_output_path_pattern(
	root: &Path,
	template: &str,
	owner_path: &Path,
	owner_id: &str,
) -> PathBuf {
	let owner_path_str = owner_path.to_string_lossy();
	let rendered = template
		.replace("{{ path }}", &owner_path_str)
		.replace("{{path}}", &owner_path_str)
		.replace("{{ id }}", owner_id)
		.replace("{{id}}", owner_id)
		.replace("{{ version }}", "{{version}}");

	normalize_workspace_target_path(root, Path::new(&rendered))
}

fn resolve_cohorts(
	contents: &str,
	configuration: &WorkspaceConfiguration,
	cohorts: &[CohortDefinition],
	owner_to_cohort: &BTreeMap<String, String>,
	package_to_group: &BTreeMap<&str, &str>,
	explicit_source_cut_branch_template: bool,
) -> MonochangeResult<Vec<ResolvedCohort>> {
	let base_pr = configuration
		.source
		.as_ref()
		.map_or_else(ProviderMergeRequestSettings::default, |source| {
			source.pull_requests.clone()
		});

	let mut default_members: Vec<String> = configuration
		.groups
		.iter()
		.map(|group| group.id.as_str())
		.chain(
			configuration
				.packages
				.iter()
				.filter(|package| !package_to_group.contains_key(package.id.as_str()))
				.map(|package| package.id.as_str()),
		)
		.filter(|owner_id| !owner_to_cohort.contains_key(*owner_id))
		.map(str::to_string)
		.collect();
	default_members.sort();

	let include_default = cohorts.is_empty() || !default_members.is_empty();
	let default_is_cut = include_default && base_pr.strategy.is_cut();
	let named_cutting_count = cohorts
		.iter()
		.filter(|cohort| {
			cohort
				.pull_requests
				.strategy
				.unwrap_or(base_pr.strategy)
				.is_cut()
		})
		.count();
	let total_cutting_count = named_cutting_count + usize::from(default_is_cut);

	let latest_cohort_id = resolve_latest_cohort_id(
		configuration,
		cohorts,
		owner_to_cohort,
		package_to_group,
		include_default,
	);

	let mut resolved = Vec::with_capacity(cohorts.len() + usize::from(include_default));

	if include_default {
		let mut effective_pr = base_pr.clone();

		if !explicit_source_cut_branch_template && total_cutting_count > 1 {
			effective_pr.cut.branch_template = DEFAULT_NAMED_COHORT_CUT_BRANCH_TEMPLATE.to_string();
		}

		if total_cutting_count > 1
			&& effective_pr.strategy.is_cut()
			&& !template_contains_cohort(&effective_pr.cut.branch_template)
		{
			return Err(config_diagnostic(
				contents,
				format!(
					"multiple cohorts use `strategy = \"cut\"`, so `[source.pull_requests.cut].branch_template` (`{}`) must include `{{{{ cohort }}}}`",
					effective_pr.cut.branch_template
				),
				vec![source_cut_branch_template_label(contents)],
				Some(
					"include `{{ cohort }}` in `[source.pull_requests.cut].branch_template` (for example `release/{{ cohort }}/{{ cut_id }}`) so cut branches cannot collide across cohorts"
						.to_string(),
				),
			));
		}

		let release_branch = effective_release_branch(DEFAULT_COHORT_ID, &effective_pr);

		resolved.push(ResolvedCohort {
			id: DEFAULT_COHORT_ID.to_string(),
			members: default_members,
			pull_requests: effective_pr,
			release_branch,
			latest: latest_cohort_id.as_deref() == Some(DEFAULT_COHORT_ID),
			cross_cohort_bumps: CrossCohortBumps::Handoff,
		});
	}

	for cohort in cohorts {
		let mut effective_pr = cohort.pull_requests.apply_to(&base_pr);
		let cohort_set_branch_template = cohort
			.pull_requests
			.cut
			.as_ref()
			.and_then(|cut| cut.branch_template.as_ref())
			.is_some();

		if !cohort_set_branch_template && !explicit_source_cut_branch_template {
			effective_pr.cut.branch_template = DEFAULT_NAMED_COHORT_CUT_BRANCH_TEMPLATE.to_string();
		}

		if total_cutting_count > 1
			&& effective_pr.strategy.is_cut()
			&& !template_contains_cohort(&effective_pr.cut.branch_template)
		{
			return Err(cohort_pr_cut_diagnostic(
				contents,
				&cohort.id,
				Some("branch_template"),
				format!(
					"multiple cohorts use `strategy = \"cut\"`, so cohort `{}` effective cut `branch_template` (`{}`) must include `{{{{ cohort }}}}`",
					cohort.id, effective_pr.cut.branch_template
				),
				"set `[cohort.<id>.pull_requests.cut].branch_template = \"release/{{ cohort }}/{{ cut_id }}\"` on each cutting cohort so cut branches cannot collide",
			));
		}

		let release_branch = effective_release_branch(&cohort.id, &effective_pr);

		resolved.push(ResolvedCohort {
			id: cohort.id.clone(),
			members: cohort.members.clone(),
			pull_requests: effective_pr,
			release_branch,
			latest: latest_cohort_id.as_deref() == Some(cohort.id.as_str()),
			cross_cohort_bumps: cohort.cross_cohort_bumps,
		});
	}

	Ok(resolved)
}

fn resolve_latest_cohort_id(
	configuration: &WorkspaceConfiguration,
	cohorts: &[CohortDefinition],
	owner_to_cohort: &BTreeMap<String, String>,
	package_to_group: &BTreeMap<&str, &str>,
	include_default: bool,
) -> Option<String> {
	if let Some(explicit) = cohorts.iter().find(|cohort| cohort.latest == Some(true)) {
		return Some(explicit.id.clone());
	}

	let primary_cohort = configuration
		.groups
		.iter()
		.find(|group| group.version_format.is_primary())
		.map(|group| resolve_owner_cohort(&group.id, owner_to_cohort))
		.or_else(|| {
			configuration
				.packages
				.iter()
				.find(|package| package.version_format.is_primary())
				.map(|package| {
					resolve_package_cohort(&package.id, owner_to_cohort, package_to_group)
				})
		});

	if let Some(cohort_id) = primary_cohort {
		if cohort_id == DEFAULT_COHORT_ID {
			return include_default.then(|| DEFAULT_COHORT_ID.to_string());
		}

		let opted_out = cohorts
			.iter()
			.find(|cohort| cohort.id == cohort_id)
			.is_some_and(|cohort| cohort.latest == Some(false));

		return (!opted_out).then(|| cohort_id.to_string());
	}

	include_default.then(|| DEFAULT_COHORT_ID.to_string())
}

fn effective_release_branch(
	cohort_id: &str,
	pull_requests: &ProviderMergeRequestSettings,
) -> String {
	if pull_requests.strategy.is_cut() {
		return render_cohort_variable(&pull_requests.cut.branch_template, cohort_id);
	}

	let prefix = pull_requests.branch_prefix.trim_end_matches('/');

	if cohort_id == DEFAULT_COHORT_ID {
		format!("{prefix}/release")
	} else {
		format!("{prefix}/{cohort_id}")
	}
}

fn template_contains_cohort(template: &str) -> bool {
	change_template_variables(template)
		.iter()
		.any(|variable| variable == "cohort")
}

/// Replace any `{{ cohort }}` placeholder (allowing whitespace around `cohort`)
/// while leaving other template variables such as `{{ cut_id }}` intact.
fn render_cohort_variable(template: &str, cohort_id: &str) -> String {
	let mut rendered = String::with_capacity(template.len() + cohort_id.len());
	let mut remaining = template;

	while let Some(open) = remaining.find("{{") {
		let Some(prefix) = remaining.get(..open) else {
			break;
		};
		rendered.push_str(prefix);

		let Some(after_open) = remaining.get(open + 2..) else {
			rendered.push_str("{{");

			return rendered;
		};
		let Some(close) = after_open.find("}}") else {
			rendered.push_str("{{");
			rendered.push_str(after_open);

			return rendered;
		};
		let inner = after_open.get(..close).unwrap_or_default();

		if inner.trim() == "cohort" {
			rendered.push_str(cohort_id);
		} else {
			rendered.push_str("{{");
			rendered.push_str(inner);
			rendered.push_str("}}");
		}

		remaining = after_open.get(close + 2..).unwrap_or_default();
	}

	rendered.push_str(remaining);
	rendered
}

fn has_explicit_source_cut_branch_template(contents: &str) -> bool {
	let Ok(document) = Document::parse(contents) else {
		return false;
	};

	document
		.get("source")
		.and_then(Item::as_table_like)
		.and_then(|source| source.get("pull_requests"))
		.and_then(Item::as_table_like)
		.and_then(|pull_requests| pull_requests.get("cut"))
		.and_then(Item::as_table_like)
		.is_some_and(|cut| cut.contains_key("branch_template"))
}

fn resolve_owner_cohort<'a>(
	owner_id: &str,
	owner_to_cohort: &'a BTreeMap<String, String>,
) -> &'a str {
	owner_to_cohort
		.get(owner_id)
		.map_or(DEFAULT_COHORT_ID, String::as_str)
}

fn resolve_package_cohort<'a>(
	package_id: &str,
	owner_to_cohort: &'a BTreeMap<String, String>,
	package_to_group: &BTreeMap<&str, &str>,
) -> &'a str {
	let owner_id = package_to_group
		.get(package_id)
		.copied()
		.unwrap_or(package_id);

	resolve_owner_cohort(owner_id, owner_to_cohort)
}

fn display_relative_path(root: &Path, path: &Path) -> String {
	let normalized_root = clean_lexical_path(&normalize_path(root));
	let normalized_path = clean_lexical_path(&normalize_path(path));
	let relative = normalized_path
		.strip_prefix(&normalized_root)
		.unwrap_or(&normalized_path);

	relative.to_string_lossy().replace('\\', "/")
}

fn cohort_member_label(
	contents: &str,
	cohort_id: &str,
	member_id: &str,
	label: &'static str,
) -> LabeledSpan {
	let span = find_cohort_member_range(contents, cohort_id, member_id)
		.or_else(|| find_section_field_range(contents, "cohort", cohort_id, "members"))
		.or_else(|| find_section_header_range(contents, "cohort", cohort_id))
		.unwrap_or(0..0);

	LabeledSpan::new_with_span(Some(label.to_string()), range_to_span(span))
}

fn find_cohort_member_range(
	contents: &str,
	cohort_id: &str,
	member_id: &str,
) -> Option<Range<usize>> {
	let document = Document::parse(contents).ok()?;
	let cohorts = document.get("cohort")?.as_table_like()?;
	let cohort = cohorts.get(cohort_id)?.as_table_like()?;
	let members = cohort.get("members")?.as_array()?;

	members
		.iter()
		.find(|value| value.as_str() == Some(member_id))
		.and_then(toml_edit::Value::span)
}

fn find_cohort_pr_range(
	contents: &str,
	cohort_id: &str,
	field: Option<&str>,
) -> Option<Range<usize>> {
	let document = Document::parse(contents).ok()?;
	let cohorts = document.get("cohort")?.as_table_like()?;
	let cohort = cohorts.get(cohort_id)?.as_table_like()?;
	let pull_requests_item = cohort.get("pull_requests")?;

	if let Some(field) = field
		&& let Some(pull_requests) = pull_requests_item.as_table_like()
		&& let Some(span) = pull_requests
			.get_key_value(field)
			.and_then(|(key, value)| value.span().or_else(|| key.span()))
	{
		return Some(span);
	}

	pull_requests_item
		.span()
		.or_else(|| cohort.key("pull_requests").and_then(toml_edit::Key::span))
}

fn find_cohort_pr_cut_range(
	contents: &str,
	cohort_id: &str,
	field: Option<&str>,
) -> Option<Range<usize>> {
	let document = Document::parse(contents).ok()?;
	let cohorts = document.get("cohort")?.as_table_like()?;
	let cohort = cohorts.get(cohort_id)?.as_table_like()?;
	let pull_requests = cohort.get("pull_requests")?.as_table_like()?;
	let cut_item = pull_requests.get("cut")?;

	if let Some(field) = field
		&& let Some(cut) = cut_item.as_table_like()
		&& let Some(span) = cut
			.get_key_value(field)
			.and_then(|(key, value)| value.span().or_else(|| key.span()))
	{
		return Some(span);
	}

	cut_item
		.span()
		.or_else(|| pull_requests.key("cut").and_then(toml_edit::Key::span))
}

fn cohort_pr_diagnostic(
	contents: &str,
	cohort_id: &str,
	field: Option<&str>,
	message: String,
	help: &str,
) -> MonochangeError {
	let span = find_cohort_pr_range(contents, cohort_id, field)
		.or_else(|| find_section_header_range(contents, "cohort", cohort_id))
		.unwrap_or(0..0);

	config_diagnostic(
		contents,
		message,
		vec![LabeledSpan::new_with_span(
			Some("invalid cohort pull request override".to_string()),
			range_to_span(span),
		)],
		Some(help.to_string()),
	)
}

fn cohort_pr_cut_diagnostic(
	contents: &str,
	cohort_id: &str,
	field: Option<&str>,
	message: String,
	help: &str,
) -> MonochangeError {
	let span = find_cohort_pr_cut_range(contents, cohort_id, field)
		.or_else(|| find_cohort_pr_range(contents, cohort_id, None))
		.or_else(|| find_section_header_range(contents, "cohort", cohort_id))
		.unwrap_or(0..0);

	config_diagnostic(
		contents,
		message,
		vec![LabeledSpan::new_with_span(
			Some("invalid cohort cut setting".to_string()),
			range_to_span(span),
		)],
		Some(help.to_string()),
	)
}

fn source_cut_branch_template_label(contents: &str) -> LabeledSpan {
	let span = Document::parse(contents)
		.ok()
		.and_then(|document| {
			let source = document.get("source")?.as_table_like()?;
			let pull_requests = source.get("pull_requests")?.as_table_like()?;
			let cut = pull_requests.get("cut")?.as_table_like()?;

			cut.get_key_value("branch_template")
				.and_then(|(key, value)| value.span().or_else(|| key.span()))
		})
		.unwrap_or(0..0);

	LabeledSpan::new_with_span(
		Some("missing `{{ cohort }}` placeholder".to_string()),
		range_to_span(span),
	)
}

#[cfg(test)]
#[path = "__tests__/cohort_tests.rs"]
mod tests;
