#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeLintCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_lint` is the ecosystem-agnostic manifest lint engine for monochange.
//!
//! Reach for this crate when you want to validate workspace manifests against registered lint suites, rules, and presets without coupling the engine to specific ecosystems.
//!
//! ## Why use it?
//!
//! - run one lint engine across every registered ecosystem suite
//! - keep the engine unaware of which ecosystems exist; ecosystem crates contribute suites, rules, presets, and parsed lint targets
//! - resolve rule and preset configuration through one registry
//!
//! ## Best for
//!
//! - enforcing manifest quality checks across multi-ecosystem monorepos
//! - building custom lint suites that plug into the shared lint pipeline
//! - applying the shared lint pipeline from CLI, CI, and automation surfaces
//!
//! ## Public entry points
//!
//! - `Linter` drives lint execution over registered suites
//! - `lint_workspace(workspace_root, configuration, reporter)` lints all suite targets in the workspace
//! - `LintSelection` narrows suites and rules; `LintRegistry` resolves rules and presets
//! <!-- {/monochangeLintCrateDocs} -->

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use glob::Pattern;
use ignore::gitignore::Gitignore;
use ignore::gitignore::GitignoreBuilder;
use monochange_core::WorkspaceConfiguration;
use monochange_core::lint::LintContext;
use monochange_core::lint::LintEdit;
use monochange_core::lint::LintFix;
use monochange_core::lint::LintPreset;
use monochange_core::lint::LintProgressReporter;
use monochange_core::lint::LintReport;
use monochange_core::lint::LintRule;
use monochange_core::lint::LintRuleConfig;
use monochange_core::lint::LintRuleRegistry;
use monochange_core::lint::LintSelector;
use monochange_core::lint::LintSeverity;
use monochange_core::lint::LintSuite;
use monochange_core::lint::LintTarget;
use monochange_core::lint::NoopLintProgressReporter;
use monochange_core::lint::WorkspaceLintSettings;

/// Optional filters applied when running the linter.
#[derive(Debug, Clone, Default)]
pub struct LintSelection {
	suites: BTreeSet<String>,
	only_rules: BTreeSet<String>,
}

impl LintSelection {
	/// Create an unconstrained selection.
	#[must_use]
	pub fn all() -> Self {
		Self::default()
	}

	/// Limit execution to the provided suites.
	#[must_use]
	pub fn with_suites(mut self, suites: impl IntoIterator<Item = impl Into<String>>) -> Self {
		self.suites = suites.into_iter().map(Into::into).collect();
		self
	}

	/// Limit execution to the provided rules.
	#[must_use]
	pub fn with_rules(mut self, rules: impl IntoIterator<Item = impl Into<String>>) -> Self {
		self.only_rules = rules.into_iter().map(Into::into).collect();
		self
	}

	#[must_use]
	pub fn allows_suite(&self, suite_id: &str) -> bool {
		self.suites.is_empty() || self.suites.contains(suite_id)
	}

	#[must_use]
	pub fn allows_rule(&self, rule_id: &str) -> bool {
		self.only_rules.is_empty() || self.only_rules.contains(rule_id)
	}
}

/// Registered lint suites, rules, and presets.
#[derive(Default)]
pub struct LintRegistry {
	rules: LintRuleRegistry,
	presets: BTreeMap<String, LintPreset>,
	suites: BTreeMap<String, Box<dyn LintSuite>>,
}

impl std::fmt::Debug for LintRegistry {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("LintRegistry")
			.field("rule_count", &self.rules.rules().len())
			.field("preset_count", &self.presets.len())
			.field("suite_count", &self.suites.len())
			.finish()
	}
}

impl LintRegistry {
	/// Build a registry from ecosystem-provided suites.
	#[must_use]
	pub fn new(suites: Vec<Box<dyn LintSuite>>) -> Self {
		let mut registry = Self::default();

		for suite in suites {
			registry.register_suite(suite);
		}

		registry
	}

	/// Register one suite.
	pub fn register_suite(&mut self, suite: Box<dyn LintSuite>) {
		let suite_id = suite.suite_id().to_string();

		for preset in suite.presets() {
			self.presets.insert(preset.id.clone(), preset);
		}

		for rule in suite.rules() {
			self.rules.register(rule);
		}

		self.suites.insert(suite_id, suite);
	}

	/// Return cloned rule metadata for display commands.
	#[must_use]
	pub fn rules(&self) -> Vec<LintRule> {
		self.rules
			.rules()
			.iter()
			.map(|rule| rule.rule().clone())
			.collect()
	}

	/// Return cloned preset metadata.
	#[must_use]
	pub fn presets(&self) -> Vec<LintPreset> {
		self.presets.values().cloned().collect()
	}

	/// Find a rule by id.
	#[must_use]
	pub fn find_rule(&self, id: &str) -> Option<LintRule> {
		self.rules.find(id).map(|rule| rule.rule().clone())
	}

	/// Find a preset by id.
	#[must_use]
	pub fn find_preset(&self, id: &str) -> Option<LintPreset> {
		self.presets.get(id).cloned()
	}
}

/// Run lint suites against workspace manifests.
#[derive(Debug)]
pub struct Linter {
	registry: LintRegistry,
	settings: WorkspaceLintSettings,
	selection: LintSelection,
}

impl Linter {
	/// Create a linter from registered suites and workspace settings.
	#[must_use]
	pub fn new(suites: Vec<Box<dyn LintSuite>>, settings: WorkspaceLintSettings) -> Self {
		Self {
			registry: LintRegistry::new(suites),
			settings,
			selection: LintSelection::all(),
		}
	}

	/// Override the current selection filters.
	#[must_use]
	pub fn with_selection(mut self, selection: LintSelection) -> Self {
		self.selection = selection;
		self
	}

	/// Access the rule and preset registry.
	#[must_use]
	pub fn registry(&self) -> &LintRegistry {
		&self.registry
	}

	/// Lint all suite targets in the workspace.
	#[must_use]
	pub fn lint_workspace(
		&self,
		workspace_root: &Path,
		configuration: &WorkspaceConfiguration,
		reporter: &dyn LintProgressReporter,
	) -> LintReport {
		let mut report = LintReport::new();
		self.warn_for_missing_presets(&mut report);
		let gitignore_filter =
			(!self.settings.disable_gitignore).then(|| build_gitignore_filter(workspace_root));

		let active_suites: Vec<&str> = self
			.registry
			.suites
			.keys()
			.filter(|suite_id| self.selection.allows_suite(suite_id))
			.map(String::as_str)
			.collect();
		reporter.planning_started(&active_suites);

		let mut total_files = 0usize;
		let mut total_rules = 0usize;
		let mut suite_targets: Vec<(String, Vec<LintTarget>, usize)> = Vec::new();

		for (suite_id, suite) in &self.registry.suites {
			if !self.selection.allows_suite(suite_id) {
				continue;
			}

			let targets = match suite.collect_targets(workspace_root, configuration) {
				Ok(targets) => targets,
				Err(error) => {
					report.warn(format!(
						"failed to collect lint targets for suite `{suite_id}`: {error}"
					));
					continue;
				}
			};

			let applicable_rules = suite
				.rules()
				.iter()
				.filter(|rule| self.selection.allows_rule(&rule.rule().id))
				.count();

			total_files += targets.len();
			total_rules += applicable_rules * targets.len();
			suite_targets.push((suite_id.clone(), targets, applicable_rules));
		}

		reporter.planning_finished(total_files, total_rules);

		for (suite_id, targets, rule_count) in &suite_targets {
			// Count the suite's own rules, not every registered rule.
			reporter.suite_started(suite_id, targets.len(), *rule_count);

			let mut suite_result_count = 0usize;
			let mut suite_fixable = 0usize;

			for target in targets {
				if !self.target_is_included(target, gitignore_filter.as_ref()) {
					continue;
				}

				let target_report = self.lint_target_with_reporter(target, reporter);
				suite_result_count += target_report.results.len();
				suite_fixable += target_report.autofixable().len();
				report.merge(target_report);
			}

			reporter.suite_finished(suite_id, suite_result_count, suite_fixable);
		}

		report
	}

	/// Apply autofixes from a lint report.
	#[must_use]
	pub fn apply_fixes(&self, report: &LintReport) -> BTreeMap<PathBuf, String> {
		let mut fixes_by_file: BTreeMap<PathBuf, Vec<LintFix>> = BTreeMap::new();
		let mut suites_by_file: BTreeMap<PathBuf, String> = BTreeMap::new();

		for result in report.autofixable() {
			if let Some(fix) = &result.fix {
				fixes_by_file
					.entry(result.location.file_path.clone())
					.or_default()
					.push(fix.clone());
				suites_by_file
					.entry(result.location.file_path.clone())
					.or_insert_with(|| result.rule_id.split('/').next().unwrap_or("").to_string());
			}
		}

		let mut fixed_files = BTreeMap::new();

		for (file_path, fixes) in fixes_by_file {
			let Ok(contents) = std::fs::read_to_string(&file_path) else {
				continue;
			};
			let fixed_contents = apply_fixes_to_content(&contents, &fixes);

			// Safety net: a whole-file rewrite replaces every byte of the
			// original manifest, so validate the result with the suite's own
			// parser before returning it. A malformed rewrite is skipped (with
			// a warning) rather than written, keeping the original file intact.
			let has_document_rewrite = fixes
				.iter()
				.flat_map(|fix| fix.edits.iter())
				.any(|edit| edit.span == (0, contents.len()));

			if has_document_rewrite
				&& !suites_by_file
					.get(&file_path)
					.and_then(|suite_id| self.registry.suites.get(suite_id))
					.is_none_or(|suite| suite.validate_contents(&fixed_contents))
			{
				let warning = format!(
					"skipping autofix for {}: the rewritten manifest failed validation; keeping the original contents",
					file_path.display()
				);
				tracing::warn!("{warning}");
				continue;
			}

			fixed_files.insert(file_path, fixed_contents);
		}

		fixed_files
	}

	fn lint_target_with_reporter(
		&self,
		target: &LintTarget,
		reporter: &dyn LintProgressReporter,
	) -> LintReport {
		let mut report = LintReport::new();
		let applicable_rules = self.registry.rules.applicable_rules(target);

		if applicable_rules.is_empty() {
			return report;
		}

		reporter.file_started(&target.manifest_path, applicable_rules.len());

		for rule in applicable_rules {
			let rule_id = rule.rule().id.as_str();

			if !self.selection.allows_rule(rule_id) {
				continue;
			}

			if target.metadata.package_name.is_some()
				&& !target.metadata.managed
				&& !rule_id.ends_with("/unlisted-package-private")
			{
				continue;
			}

			let config = self
				.resolve_rule_config(target, rule_id)
				.unwrap_or(LintRuleConfig::Severity(LintSeverity::Error));

			if !config.severity().is_enabled() {
				continue;
			}

			let ctx = LintContext {
				workspace_root: &target.workspace_root,
				manifest_path: &target.manifest_path,
				contents: &target.contents,
				metadata: &target.metadata,
				parsed: target.parsed.as_ref(),
			};

			reporter.file_rule_started(&target.manifest_path, rule_id);
			let mut rule_results = Vec::new();

			for mut result in rule.run(&ctx, &config) {
				result.severity = config.severity();
				fill_location_from_span(&mut result.location, &target.contents);
				rule_results.push(result);
			}

			reporter.file_rule_finished(&target.manifest_path, rule_id, rule_results.len());

			for result in rule_results {
				report.add(result);
			}
		}

		reporter.file_finished(&target.manifest_path, report.results.len());
		report
	}

	/// Lint a single target without progress reporting (convenience).
	#[allow(dead_code)]
	fn lint_target(&self, target: &LintTarget) -> LintReport {
		self.lint_target_with_reporter(target, &NoopLintProgressReporter)
	}

	fn resolve_rule_config(&self, target: &LintTarget, rule_id: &str) -> Option<LintRuleConfig> {
		let mut resolved = None;

		for preset_id in &self.settings.presets {
			resolved = merge_config(
				resolved,
				self.registry
					.presets
					.get(preset_id)
					.and_then(|preset| preset.rules.get(rule_id)),
			);
		}

		resolved = merge_config(resolved, self.settings.rules.get(rule_id));

		for scope in &self.settings.scopes {
			if !selector_matches(&scope.selector, target) {
				continue;
			}

			for preset_id in &scope.presets {
				resolved = merge_config(
					resolved,
					self.registry
						.presets
						.get(preset_id)
						.and_then(|preset| preset.rules.get(rule_id)),
				);
			}

			resolved = merge_config(resolved, scope.rules.get(rule_id));
		}

		resolved
	}

	fn warn_for_missing_presets(&self, report: &mut LintReport) {
		for preset_id in self.settings.presets.iter().chain(
			self.settings
				.scopes
				.iter()
				.flat_map(|scope| scope.presets.iter()),
		) {
			if !self.registry.presets.contains_key(preset_id) {
				report.warn(format!("unknown lint preset `{preset_id}`"));
			}
		}
	}

	fn target_is_included(
		&self,
		target: &LintTarget,
		gitignore_filter: Option<&Gitignore>,
	) -> bool {
		if gitignore_filter.is_some_and(|filter| {
			gitignore_path_is_excluded(filter, &target.workspace_root, &target.manifest_path)
		}) {
			return false;
		}

		let relative = target.metadata.relative_path.to_string_lossy();

		if !self.settings.include.is_empty()
			&& !self
				.settings
				.include
				.iter()
				.any(|pattern| lint_path_pattern_matches(pattern, relative.as_ref(), "include"))
		{
			return false;
		}

		if self
			.settings
			.exclude
			.iter()
			.any(|pattern| lint_path_pattern_matches(pattern, relative.as_ref(), "exclude"))
		{
			return false;
		}

		true
	}
}

fn fill_location_from_span(location: &mut monochange_core::lint::LintLocation, contents: &str) {
	if location.line != 1 || location.column != 1 {
		return;
	}

	let Some((start, _)) = location.span else {
		return;
	};
	let Some((line, column)) = line_column_for_offset(contents, start) else {
		return;
	};
	location.line = line;
	location.column = column;
}

fn line_column_for_offset(contents: &str, offset: usize) -> Option<(usize, usize)> {
	if offset > contents.len() || !contents.is_char_boundary(offset) {
		return None;
	}

	let mut line = 1usize;
	let mut column = 1usize;

	for character in contents[..offset].chars() {
		if character == '\n' {
			line += 1;
			column = 1;
		} else {
			column += 1;
		}
	}

	Some((line, column))
}

fn lint_path_pattern_matches(pattern: &str, relative_path: &str, kind: &str) -> bool {
	Pattern::new(pattern).map_or_else(
		|error| {
			tracing::warn!(pattern, kind, error = %error, "invalid lint path pattern");
			false
		},
		|pattern| pattern.matches(relative_path),
	)
}

fn build_gitignore_filter(workspace_root: &Path) -> Gitignore {
	let mut builder = GitignoreBuilder::new(workspace_root);
	for path in [
		workspace_root.join(".gitignore"),
		workspace_root.join(".git/info/exclude"),
	] {
		if path.is_file() {
			let _ = builder.add(path);
		}
	}
	builder.build().unwrap_or_else(|_| Gitignore::empty())
}

fn gitignore_path_is_excluded(
	filter: &Gitignore,
	workspace_root: &Path,
	manifest_path: &Path,
) -> bool {
	manifest_path
		.strip_prefix(workspace_root)
		.ok()
		.is_some_and(|relative| {
			filter
				.matched_path_or_any_parents(relative, false)
				.is_ignore()
		})
}

fn merge_config(
	current: Option<LintRuleConfig>,
	next: Option<&LintRuleConfig>,
) -> Option<LintRuleConfig> {
	match (current, next) {
		(None, None) => None,
		(Some(config), None) => Some(config),
		(None, Some(config)) => Some(config.clone()),
		(Some(current), Some(next)) => Some(current.merged_with(next)),
	}
}

fn selector_matches(selector: &LintSelector, target: &LintTarget) -> bool {
	if !selector.ecosystems.is_empty()
		&& !selector
			.ecosystems
			.iter()
			.any(|ecosystem| ecosystem == &target.metadata.ecosystem)
	{
		return false;
	}

	if !selector.paths.is_empty() {
		let relative = target.metadata.relative_path.to_string_lossy();
		let matches_path = selector.paths.iter().any(|pattern| {
			Pattern::new(pattern).map_or_else(
				|error| {
					tracing::warn!(pattern, error = %error, "invalid lint scope path pattern");
					false
				},
				|pattern| pattern.matches(relative.as_ref()),
			)
		});

		if !matches_path {
			return false;
		}
	}

	if !selector.package_ids.is_empty()
		&& !target
			.metadata
			.package_id
			.as_ref()
			.is_some_and(|package_id| {
				selector
					.package_ids
					.iter()
					.any(|candidate| candidate == package_id)
			}) {
		return false;
	}

	if !selector.group_ids.is_empty()
		&& !target.metadata.group_id.as_ref().is_some_and(|group_id| {
			selector
				.group_ids
				.iter()
				.any(|candidate| candidate == group_id)
		}) {
		return false;
	}

	if let Some(managed) = selector.managed
		&& target.metadata.managed != managed
	{
		return false;
	}

	if let Some(private) = selector.private
		&& target.metadata.private != Some(private)
	{
		return false;
	}

	if let Some(publishable) = selector.publishable
		&& target.metadata.publishable != Some(publishable)
	{
		return false;
	}

	true
}

fn apply_fixes_to_content(contents: &str, fixes: &[LintFix]) -> String {
	let edits = non_overlapping_edits(contents, fixes);
	let mut result = contents.to_string();

	for edit in edits {
		result.replace_range(edit.span.0..edit.span.1, &edit.replacement);
	}

	result
}

fn non_overlapping_edits<'a>(contents: &str, fixes: &'a [LintFix]) -> Vec<&'a LintEdit> {
	let mut edits: Vec<_> = fixes.iter().flat_map(|fix| fix.edits.iter()).collect();
	edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.0));

	let mut next_allowed_start = contents.len();
	let mut retained = Vec::new();

	for edit in edits {
		let (start, end) = edit.span;

		if start > end
			|| end > contents.len()
			|| end > next_allowed_start
			|| !contents.is_char_boundary(start)
			|| !contents.is_char_boundary(end)
		{
			continue;
		}
		next_allowed_start = start;
		retained.push(edit);
	}

	retained
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
