#![forbid(clippy::indexing_slicing)]

//! Linting types and utilities for monochange.
//!
//! This module provides the shared types and contracts for monochange's
//! manifest-linting system. The runtime engine stays ecosystem-agnostic while
//! ecosystem crates provide suites, targets, and rule implementations.
use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;

use crate::BumpSeverity;

/// The severity level of a lint.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LintSeverity {
	/// The lint is disabled.
	#[default]
	Off,
	/// The lint produces a warning.
	Warning,
	/// The lint produces an error.
	Error,
}

impl LintSeverity {
	/// Return true if this severity is enabled (not Off).
	#[must_use]
	pub fn is_enabled(self) -> bool {
		matches!(self, Self::Warning | Self::Error)
	}

	/// Return true if this severity is Error.
	#[must_use]
	pub fn is_error(self) -> bool {
		matches!(self, Self::Error)
	}
}

impl std::fmt::Display for LintSeverity {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::Off => write!(f, "off"),
			Self::Warning => write!(f, "warning"),
			Self::Error => write!(f, "error"),
		}
	}
}

/// The category of a lint rule.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintCategory {
	/// Formatting and style issues.
	Style,
	/// Potential correctness issues.
	Correctness,
	/// Performance-related issues.
	Performance,
	/// Suspicious patterns that may indicate bugs.
	Suspicious,
	/// Best practice recommendations.
	BestPractice,
}

/// The maturity tier of a lint rule or preset.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LintMaturity {
	/// Stable, generally recommended lints.
	#[default]
	Stable,
	/// Opinionated lints that are useful for strict repositories.
	Strict,
	/// Experimental lints that may evolve quickly.
	Experimental,
}

/// The kind of a rule option.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintOptionKind {
	Boolean,
	String,
	StringList,
	Integer,
}

/// A documented rule option.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintOptionDefinition {
	pub name: String,
	pub description: String,
	pub kind: LintOptionKind,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub default_value: Option<serde_json::Value>,
}

impl LintOptionDefinition {
	/// Create a new option definition.
	#[must_use]
	pub fn new(
		name: impl Into<String>,
		description: impl Into<String>,
		kind: LintOptionKind,
	) -> Self {
		Self {
			name: name.into(),
			description: description.into(),
			kind,
			default_value: None,
		}
	}

	/// Attach a default value.
	#[must_use]
	pub fn with_default(mut self, value: serde_json::Value) -> Self {
		self.default_value = Some(value);
		self
	}
}

/// A lint rule definition.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintRule {
	/// The unique identifier for this rule (e.g., `cargo/sorted-dependencies`).
	pub id: String,
	/// The human-readable name of this rule.
	pub name: String,
	/// A description of what this rule checks for.
	pub description: String,
	/// The category this rule belongs to.
	pub category: LintCategory,
	/// How mature this rule is.
	pub maturity: LintMaturity,
	/// Whether this rule can be automatically fixed.
	pub autofixable: bool,
	/// Documented rule options.
	#[serde(default)]
	pub options: Vec<LintOptionDefinition>,
}

impl LintRule {
	/// Create a new lint rule.
	#[must_use]
	pub fn new(
		id: impl Into<String>,
		name: impl Into<String>,
		description: impl Into<String>,
		category: LintCategory,
		maturity: LintMaturity,
		autofixable: bool,
	) -> Self {
		Self {
			id: id.into(),
			name: name.into(),
			description: description.into(),
			category,
			maturity,
			autofixable,
			options: Vec::new(),
		}
	}

	/// Attach documented options.
	#[must_use]
	pub fn with_options(mut self, options: Vec<LintOptionDefinition>) -> Self {
		self.options = options;
		self
	}
}

/// A reusable lint preset.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintPreset {
	pub id: String,
	pub name: String,
	pub description: String,
	pub maturity: LintMaturity,
	#[serde(default)]
	pub rules: BTreeMap<String, LintRuleConfig>,
}

impl LintPreset {
	/// Create a new lint preset.
	#[must_use]
	pub fn new(
		id: impl Into<String>,
		name: impl Into<String>,
		description: impl Into<String>,
		maturity: LintMaturity,
	) -> Self {
		Self {
			id: id.into(),
			name: name.into(),
			description: description.into(),
			maturity,
			rules: BTreeMap::new(),
		}
	}

	/// Add rules to the preset.
	#[must_use]
	pub fn with_rules(mut self, rules: BTreeMap<String, LintRuleConfig>) -> Self {
		self.rules = rules;
		self
	}
}

/// A location within a file where a lint was triggered.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintLocation {
	/// The path to the file.
	pub file_path: PathBuf,
	/// The 1-indexed line number.
	pub line: usize,
	/// The 1-indexed column number.
	pub column: usize,
	/// The byte span (start, end) within the file, if available.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub span: Option<(usize, usize)>,
}

impl LintLocation {
	/// Create a new lint location.
	#[must_use]
	pub fn new(file_path: impl Into<PathBuf>, line: usize, column: usize) -> Self {
		Self {
			file_path: file_path.into(),
			line,
			column,
			span: None,
		}
	}

	/// Add a byte span to this location.
	#[must_use]
	pub fn with_span(mut self, start: usize, end: usize) -> Self {
		self.span = Some((start, end));
		self
	}
}

/// A single edit operation for fixing a lint.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintEdit {
	/// The byte span (start, end) within the file to replace.
	pub span: (usize, usize),
	/// The replacement text.
	pub replacement: String,
}

impl LintEdit {
	/// Create a new lint edit.
	#[must_use]
	pub fn new(span: (usize, usize), replacement: impl Into<String>) -> Self {
		Self {
			span,
			replacement: replacement.into(),
		}
	}
}

/// An autofix suggestion for a lint result.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintFix {
	/// A human-readable description of the fix.
	pub description: String,
	/// The edit operations to apply.
	pub edits: Vec<LintEdit>,
}

impl LintFix {
	/// Create a new lint fix with a single edit.
	#[must_use]
	pub fn single(
		description: impl Into<String>,
		span: (usize, usize),
		replacement: impl Into<String>,
	) -> Self {
		Self {
			description: description.into(),
			edits: vec![LintEdit::new(span, replacement)],
		}
	}

	/// Create a new lint fix with multiple edits.
	#[must_use]
	pub fn multiple(description: impl Into<String>, edits: Vec<LintEdit>) -> Self {
		Self {
			description: description.into(),
			edits,
		}
	}

	/// Create a lint fix that rewrites an entire file.
	///
	/// The edit span covers every byte of the original content, so the
	/// `replacement` must be the complete serialized manifest for the target
	/// file (for example `document.to_string()` after mutating a parsed copy).
	/// Never pass a fragment here: a fragment replacement would delete all
	/// unrelated content when the fix is applied. Use [`LintFix::single`] for
	/// targeted edits that replace only the text covered by their span.
	#[must_use]
	pub fn document(
		description: impl Into<String>,
		replacement: impl Into<String>,
		contents_len: usize,
	) -> Self {
		Self::single(description, (0, contents_len), replacement)
	}
}

/// A single lint result.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LintResult {
	/// The ID of the rule that triggered this lint.
	pub rule_id: String,
	/// The location where the lint was triggered.
	pub location: LintLocation,
	/// The human-readable message.
	pub message: String,
	/// The severity of this lint.
	pub severity: LintSeverity,
	/// The autofix suggestion, if available.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub fix: Option<LintFix>,
}

impl LintResult {
	/// Create a new lint result.
	#[must_use]
	pub fn new(
		rule_id: impl Into<String>,
		location: LintLocation,
		message: impl Into<String>,
		severity: LintSeverity,
	) -> Self {
		Self {
			rule_id: rule_id.into(),
			location,
			message: message.into(),
			severity,
			fix: None,
		}
	}

	/// Add a fix to this lint result.
	#[must_use]
	pub fn with_fix(mut self, fix: LintFix) -> Self {
		self.fix = Some(fix);
		self
	}
}

/// Configuration for a single lint rule.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[allow(variant_size_differences)]
pub enum LintRuleConfig {
	/// Simple severity configuration (e.g., `"error"`, `"warning"`, or `"off"`).
	Severity(LintSeverity),
	/// Detailed configuration with options.
	Detailed {
		/// The severity level.
		level: LintSeverity,
		/// Additional rule-specific options.
		#[serde(flatten)]
		options: BTreeMap<String, serde_json::Value>,
	},
}

impl LintRuleConfig {
	/// Get the severity level from this configuration.
	#[must_use]
	pub fn severity(&self) -> LintSeverity {
		match self {
			Self::Severity(severity) => *severity,
			Self::Detailed { level, .. } => *level,
		}
	}

	/// Get an option value by key.
	pub fn option(&self, key: &str) -> Option<&serde_json::Value> {
		match self {
			Self::Severity(_) => None,
			Self::Detailed { options, .. } => options.get(key),
		}
	}

	/// Get a boolean option value.
	pub fn bool_option(&self, key: &str, default: bool) -> bool {
		self.option(key)
			.and_then(serde_json::Value::as_bool)
			.unwrap_or(default)
	}

	/// Get a string option value.
	pub fn string_option(&self, key: &str) -> Option<String> {
		self.option(key).and_then(|v| v.as_str()).map(String::from)
	}

	/// Get a string list option value.
	pub fn string_list_option(&self, key: &str) -> Option<Vec<String>> {
		self.option(key).and_then(|v| v.as_array()).map(|arr| {
			arr.iter()
				.filter_map(|value| value.as_str().map(String::from))
				.collect()
		})
	}

	/// Clone this config while overriding the severity.
	#[must_use]
	pub fn with_severity(&self, severity: LintSeverity) -> Self {
		match self {
			Self::Severity(_) => Self::Severity(severity),
			Self::Detailed { options, .. } => {
				Self::Detailed {
					level: severity,
					options: options.clone(),
				}
			}
		}
	}

	/// Merge another config into this one, preferring values from `other`.
	#[must_use]
	pub fn merged_with(&self, other: &Self) -> Self {
		match (self, other) {
			(_, Self::Severity(severity)) => Self::Severity(*severity),
			(Self::Severity(_), Self::Detailed { level, options }) => {
				Self::Detailed {
					level: *level,
					options: options.clone(),
				}
			}
			(
				Self::Detailed {
					options: left_options,
					..
				},
				Self::Detailed {
					level: right_level,
					options: right_options,
				},
			) => {
				let mut merged = left_options.clone();
				merged.extend(right_options.clone());
				Self::Detailed {
					level: *right_level,
					options: merged,
				}
			}
		}
	}
}

impl Default for LintRuleConfig {
	fn default() -> Self {
		Self::Severity(LintSeverity::Off)
	}
}

/// Selector used to scope lint settings to a subset of manifest targets.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct LintSelector {
	#[serde(default)]
	pub ecosystems: Vec<String>,
	#[serde(default)]
	pub paths: Vec<String>,
	#[serde(default)]
	pub package_ids: Vec<String>,
	#[serde(default)]
	pub group_ids: Vec<String>,
	#[serde(default)]
	pub managed: Option<bool>,
	#[serde(default)]
	pub private: Option<bool>,
	#[serde(default)]
	pub publishable: Option<bool>,
}

/// A scoped lint override.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct LintScopeConfig {
	#[serde(default)]
	pub name: Option<String>,
	#[serde(default, rename = "match")]
	pub selector: LintSelector,
	#[serde(default, rename = "use")]
	pub presets: Vec<String>,
	#[serde(default)]
	pub rules: BTreeMap<String, LintRuleConfig>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct ChangesetSummaryLintSettings {
	/// Require the first non-empty body line to be a markdown heading.
	#[serde(default)]
	pub required: bool,
	/// Require the summary heading to use this markdown level.
	#[serde(default)]
	pub heading_level: Option<usize>,
	#[serde(default)]
	pub min_length: Option<usize>,
	#[serde(default)]
	pub max_length: Option<usize>,
	/// Maximum length for summary heading text.
	/// Defaults to 60 when the first line is a markdown heading.
	/// When the first line is not a heading, `max_length` applies instead.
	#[serde(default)]
	pub max_heading_length: Option<usize>,
	#[serde(default)]
	pub forbid_trailing_period: bool,
	#[serde(default)]
	pub forbid_conventional_commit_prefix: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct ChangesetScopedLintSettings {
	#[serde(default)]
	pub required_sections: Vec<String>,
	#[serde(default)]
	pub min_body_chars: Option<usize>,
	#[serde(default)]
	pub max_body_chars: Option<usize>,
	#[serde(default)]
	pub require_code_block: bool,
	#[serde(default)]
	pub required_bump: Option<BumpSeverity>,
	#[serde(default)]
	pub forbidden_headings: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct ChangesetLintSettings {
	#[serde(default)]
	pub no_section_headings: bool,
	#[serde(default)]
	pub summary: ChangesetSummaryLintSettings,
	#[serde(default)]
	pub bump: BTreeMap<BumpSeverity, ChangesetScopedLintSettings>,
	#[serde(default)]
	pub types: BTreeMap<String, ChangesetScopedLintSettings>,
}

/// Top-level workspace lint settings from `monochange.toml`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct WorkspaceLintSettings {
	#[serde(default, rename = "use")]
	pub presets: Vec<String>,
	#[serde(default)]
	pub include: Vec<String>,
	#[serde(default)]
	pub exclude: Vec<String>,
	#[serde(default)]
	pub disable_gitignore: bool,
	#[serde(default)]
	pub rules: BTreeMap<String, LintRuleConfig>,
	#[serde(default)]
	pub scopes: Vec<LintScopeConfig>,
}

/// Metadata attached to a lint target.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct LintTargetMetadata {
	pub ecosystem: String,
	pub relative_path: PathBuf,
	#[serde(default)]
	pub package_name: Option<String>,
	#[serde(default)]
	pub package_id: Option<String>,
	#[serde(default)]
	pub group_id: Option<String>,
	#[serde(default)]
	pub managed: bool,
	#[serde(default)]
	pub private: Option<bool>,
	#[serde(default)]
	pub publishable: Option<bool>,
}

/// A parsed manifest ready for lint execution.
pub struct LintTarget {
	pub workspace_root: PathBuf,
	pub manifest_path: PathBuf,
	pub contents: String,
	pub metadata: LintTargetMetadata,
	pub parsed: Box<dyn Any>,
}

impl std::fmt::Debug for LintTarget {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("LintTarget")
			.field("workspace_root", &self.workspace_root)
			.field("manifest_path", &self.manifest_path)
			.field("metadata", &self.metadata)
			.field("contents_len", &self.contents.len())
			.field("parsed", &"<opaque>")
			.finish()
	}
}

impl LintTarget {
	/// Create a new lint target.
	#[must_use]
	pub fn new(
		workspace_root: impl Into<PathBuf>,
		manifest_path: impl Into<PathBuf>,
		contents: impl Into<String>,
		metadata: LintTargetMetadata,
		parsed: Box<dyn Any>,
	) -> Self {
		Self {
			workspace_root: workspace_root.into(),
			manifest_path: manifest_path.into(),
			contents: contents.into(),
			metadata,
			parsed,
		}
	}
}

/// A collection of lint results.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
pub struct LintReport {
	/// The results of the lint run.
	pub results: Vec<LintResult>,
	/// Any warnings encountered during linting.
	pub warnings: Vec<String>,
	/// The number of errors found.
	pub error_count: usize,
	/// The number of warnings found.
	pub warning_count: usize,
}

impl LintReport {
	/// Create a new empty lint report.
	#[must_use]
	pub fn new() -> Self {
		Self::default()
	}

	/// Add a result to the report.
	pub fn add(&mut self, result: LintResult) {
		match result.severity {
			LintSeverity::Error => self.error_count += 1,
			LintSeverity::Warning => self.warning_count += 1,
			LintSeverity::Off => {}
		}

		self.results.push(result);
	}

	/// Add a warning message.
	pub fn warn(&mut self, message: impl Into<String>) {
		self.warnings.push(message.into());
	}

	/// Return true if there are any errors.
	#[must_use]
	pub fn has_errors(&self) -> bool {
		self.error_count > 0
	}

	/// Return true if there are any errors or warnings.
	#[must_use]
	pub fn has_issues(&self) -> bool {
		self.error_count > 0 || self.warning_count > 0
	}

	/// Merge another report into this one.
	pub fn merge(&mut self, other: Self) {
		self.results.extend(other.results);
		self.warnings.extend(other.warnings);
		self.error_count += other.error_count;
		self.warning_count += other.warning_count;
	}

	/// Return all autofixable results.
	#[must_use]
	pub fn autofixable(&self) -> Vec<&LintResult> {
		self.results
			.iter()
			.filter(|result| result.fix.is_some())
			.collect()
	}
}

/// A trait for reporting lint progress in real time.
pub trait LintProgressReporter: Send + Sync {
	/// Called when lint planning begins with the suites that will run.
	fn planning_started(&self, suites: &[&str]);

	/// Called when planning finishes with total files and rules discovered.
	fn planning_finished(&self, total_files: usize, total_rules: usize);

	/// Called when a suite starts linting.
	fn suite_started(&self, suite_id: &str, file_count: usize, rule_count: usize);

	/// Called when a suite finishes linting.
	fn suite_finished(&self, suite_id: &str, result_count: usize, fixable_count: usize);

	/// Called when a file starts being checked.
	fn file_started(&self, file_path: &Path, rule_count: usize);

	/// Called when a specific rule starts on a file.
	fn file_rule_started(&self, file_path: &Path, rule_id: &str);

	/// Called when a specific rule finishes on a file.
	fn file_rule_finished(&self, file_path: &Path, rule_id: &str, result_count: usize);

	/// Called when a file finishes being checked.
	fn file_finished(&self, file_path: &Path, result_count: usize);

	/// Called when autofix starts.
	fn fix_started(&self, file_count: usize);

	/// Called when a fix is applied to a file.
	fn fix_applied(&self, file_path: &Path, description: &str);

	/// Called when autofix finishes.
	fn fix_finished(&self, files_fixed: usize);

	/// Called with the final summary.
	fn summary(&self, errors: usize, warnings: usize, fixable: usize, fixed: bool);
}

/// A progress reporter that does nothing (default).
#[derive(Debug, Clone, Copy)]
pub struct NoopLintProgressReporter;

impl LintProgressReporter for NoopLintProgressReporter {
	fn planning_started(&self, _suites: &[&str]) {}

	fn planning_finished(&self, _total_files: usize, _total_rules: usize) {}

	fn suite_started(&self, _suite_id: &str, _file_count: usize, _rule_count: usize) {}

	fn suite_finished(&self, _suite_id: &str, _result_count: usize, _fixable_count: usize) {}

	fn file_started(&self, _file_path: &Path, _rule_count: usize) {}

	fn file_rule_started(&self, _file_path: &Path, _rule_id: &str) {}

	fn file_rule_finished(&self, _file_path: &Path, _rule_id: &str, _result_count: usize) {}

	fn file_finished(&self, _file_path: &Path, _result_count: usize) {}

	fn fix_started(&self, _file_count: usize) {}

	fn fix_applied(&self, _file_path: &Path, _description: &str) {}

	fn fix_finished(&self, _files_fixed: usize) {}

	fn summary(&self, _errors: usize, _warnings: usize, _fixable: usize, _fixed: bool) {}
}

/// The input to a lint rule.
pub struct LintContext<'a> {
	/// The workspace root path.
	pub workspace_root: &'a Path,
	/// The package manifest path being linted.
	pub manifest_path: &'a Path,
	/// The raw contents of the manifest file.
	pub contents: &'a str,
	/// Shared metadata about the lint target.
	pub metadata: &'a LintTargetMetadata,
	/// The parsed document for this target.
	pub parsed: &'a dyn Any,
}

impl LintContext<'_> {
	/// Downcast the parsed document to a concrete type.
	pub fn parsed_as<T: Any>(&self) -> Option<&T> {
		self.parsed.downcast_ref::<T>()
	}
}

impl std::fmt::Debug for LintContext<'_> {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("LintContext")
			.field("workspace_root", &self.workspace_root)
			.field("manifest_path", &self.manifest_path)
			.field("contents_len", &self.contents.len())
			.field("metadata", &self.metadata)
			.finish()
	}
}

/// A lint rule that can be executed.
pub trait LintRuleRunner: Send + Sync {
	/// Get the rule definition.
	fn rule(&self) -> &LintRule;

	/// Check if this rule applies to the given target.
	fn applies_to(&self, _target: &LintTarget) -> bool {
		true
	}

	/// Run this rule and return any lint results.
	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult>;
}

/// A collection of rules and target discovery for one manifest family.
pub trait LintSuite: Send + Sync {
	/// Return the suite identifier, typically matching the ecosystem name.
	fn suite_id(&self) -> &'static str;

	/// Return the rules provided by this suite.
	fn rules(&self) -> Vec<Box<dyn LintRuleRunner>>;

	/// Return built-in presets contributed by this suite.
	fn presets(&self) -> Vec<LintPreset> {
		Vec::new()
	}

	/// Return the [`crate::WorkspaceDiscoveryScan`] bitmask needed by this suite,
	/// or `0` if the suite does not use the shared workspace scan.
	fn discovery_scan_mask(&self) -> u16 {
		0
	}

	/// Discover and parse lint targets for this suite.
	fn collect_targets(
		&self,
		workspace_root: &Path,
		configuration: &crate::WorkspaceConfiguration,
	) -> crate::MonochangeResult<Vec<LintTarget>>;

	/// Discover and parse lint targets using a shared [`crate::WorkspaceDiscoveryScan`].
	fn collect_targets_with_scan(
		&self,
		workspace_root: &Path,
		configuration: &crate::WorkspaceConfiguration,
		_scan: &crate::WorkspaceDiscoveryScan,
	) -> crate::MonochangeResult<Vec<LintTarget>> {
		self.collect_targets(workspace_root, configuration)
	}

	/// Check whether `contents` is a syntactically valid manifest for this suite.
	///
	/// This is a safety net for autofixes: before a whole-file rewrite is
	/// written, the resulting content is validated with the suite's manifest
	/// parser. A fix that would replace a valid manifest with unparseable
	/// content is skipped instead of applied, so a malformed autofix can never
	/// destroy a package manifest. Return `true` when the suite has no parser
	/// available.
	fn validate_contents(&self, contents: &str) -> bool {
		let _ = contents;
		true
	}
}

/// A registry of lint rules.
#[derive(Default)]
pub struct LintRuleRegistry {
	rules: Vec<Box<dyn LintRuleRunner>>,
}

impl std::fmt::Debug for LintRuleRegistry {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("LintRuleRegistry")
			.field("rule_count", &self.rules.len())
			.finish()
	}
}

impl LintRuleRegistry {
	/// Create a new empty registry.
	#[must_use]
	pub fn new() -> Self {
		Self::default()
	}

	/// Register a lint rule.
	pub fn register(&mut self, rule: Box<dyn LintRuleRunner>) {
		self.rules.push(rule);
	}

	/// Get all registered rules.
	#[must_use]
	pub fn rules(&self) -> &[Box<dyn LintRuleRunner>] {
		&self.rules
	}

	/// Find a rule by ID.
	pub fn find(&self, id: &str) -> Option<&dyn LintRuleRunner> {
		self.rules
			.iter()
			.find(|rule| rule.rule().id == id)
			.map(AsRef::as_ref)
	}

	/// Find all rules that apply to a given target.
	#[must_use]
	pub fn applicable_rules(&self, target: &LintTarget) -> Vec<&dyn LintRuleRunner> {
		self.rules
			.iter()
			.filter(|rule| rule.applies_to(target))
			.map(AsRef::as_ref)
			.collect()
	}
}

impl std::fmt::Display for LintResult {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		let fix_indicator = if self.fix.is_some() { " [fixable]" } else { "" };
		write!(
			f,
			"{}: {} at {}:{}:{}{}",
			self.severity,
			self.message,
			self.location.file_path.display(),
			self.location.line,
			self.location.column,
			fix_indicator
		)
	}
}

#[cfg(test)]
#[path = "__tests__/lint_tests.rs"]
mod tests;
