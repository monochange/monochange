#![forbid(clippy::indexing_slicing)]

//! Cargo manifest lint suite.
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use monochange_core::MonochangeResult;
use monochange_core::PublishState;
use monochange_core::WorkspaceConfiguration;
use monochange_core::lint::LintCategory;
use monochange_core::lint::LintContext;
use monochange_core::lint::LintFix;
use monochange_core::lint::LintLocation;
use monochange_core::lint::LintMaturity;
use monochange_core::lint::LintOptionDefinition;
use monochange_core::lint::LintOptionKind;
use monochange_core::lint::LintPreset;
use monochange_core::lint::LintResult;
use monochange_core::lint::LintRule;
use monochange_core::lint::LintRuleConfig;
use monochange_core::lint::LintRuleRunner;
use monochange_core::lint::LintSeverity;
use monochange_core::lint::LintSuite;
use monochange_core::lint::LintTarget;
use monochange_core::lint::LintTargetMetadata;
use monochange_core::relative_to_root;
use toml_edit::DocumentMut;
use toml_edit::Item;
use toml_edit::value as toml_value;

use crate::discover_cargo_packages;

/// Return the shared Cargo lint suite.
#[must_use]
pub fn lint_suite() -> CargoLintSuite {
	CargoLintSuite
}

/// Cargo lint suite implementation.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoLintSuite;

#[derive(Debug, Clone)]
struct CargoLintFile {
	document: DocumentMut,
	workspace_package_names: Arc<BTreeSet<String>>,
	workspace_package_publishable: Arc<BTreeMap<String, bool>>,
	repo_url: Arc<String>,
	default_branch: Arc<String>,
}

impl LintSuite for CargoLintSuite {
	fn suite_id(&self) -> &'static str {
		"cargo"
	}

	fn validate_contents(&self, contents: &str) -> bool {
		contents.parse::<DocumentMut>().is_ok()
	}

	fn rules(&self) -> Vec<Box<dyn LintRuleRunner>> {
		vec![
			Box::new(DependencyFieldOrderRule::new()),
			Box::new(InternalDependencyWorkspaceRule::new()),
			Box::new(PublishableDependencyRule::new()),
			Box::new(RequiredPackageFieldsRule::new()),
			Box::new(SortedDependenciesRule::new()),
			Box::new(UnlistedPackagePrivateRule::new()),
			Box::new(ManifestRepositoryRule::new()),
		]
	}

	fn presets(&self) -> Vec<LintPreset> {
		vec![
			LintPreset::new(
				"cargo/baseline",
				"Cargo baseline",
				"Gentle Cargo manifest linting for onboarding existing workspaces",
				LintMaturity::Stable,
			)
			.with_rules(BTreeMap::from([
				(
					"cargo/dependency-field-order".to_string(),
					LintRuleConfig::Severity(LintSeverity::Off),
				),
				(
					"cargo/sorted-dependencies".to_string(),
					LintRuleConfig::Severity(LintSeverity::Off),
				),
				(
					"cargo/internal-dependency-workspace".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/publishable-dependencies".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/required-package-fields".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/unlisted-package-private".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/manifest-repository".to_string(),
					LintRuleConfig::Severity(LintSeverity::Off),
				),
			])),
			LintPreset::new(
				"cargo/recommended",
				"Cargo recommended",
				"Balanced Cargo manifest linting for most workspaces",
				LintMaturity::Stable,
			)
			.with_rules(BTreeMap::from([
				(
					"cargo/dependency-field-order".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/internal-dependency-workspace".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/publishable-dependencies".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/required-package-fields".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/sorted-dependencies".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/unlisted-package-private".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/manifest-repository".to_string(),
					LintRuleConfig::Severity(LintSeverity::Off),
				),
			])),
			LintPreset::new(
				"cargo/strict",
				"Cargo strict",
				"Opinionated Cargo manifest linting with style rules promoted to errors",
				LintMaturity::Strict,
			)
			.with_rules(BTreeMap::from([
				(
					"cargo/dependency-field-order".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/internal-dependency-workspace".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/publishable-dependencies".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/required-package-fields".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/sorted-dependencies".to_string(),
					LintRuleConfig::Severity(LintSeverity::Error),
				),
				(
					"cargo/unlisted-package-private".to_string(),
					LintRuleConfig::Severity(LintSeverity::Warning),
				),
				(
					"cargo/manifest-repository".to_string(),
					LintRuleConfig::Severity(LintSeverity::Off),
				),
			])),
		]
	}

	fn discovery_scan_mask(&self) -> u16 {
		monochange_core::WorkspaceDiscoveryScan::ecosystem_bit(monochange_core::Ecosystem::Cargo)
	}

	fn collect_targets(
		&self,
		workspace_root: &Path,
		configuration: &WorkspaceConfiguration,
	) -> MonochangeResult<Vec<LintTarget>> {
		let discovery = discover_cargo_packages(workspace_root)?;
		collect_cargo_lint_targets(
			workspace_root,
			configuration,
			discovery,
			std::collections::HashMap::new(),
		)
	}

	fn collect_targets_with_scan(
		&self,
		workspace_root: &Path,
		configuration: &WorkspaceConfiguration,
		scan: &monochange_core::WorkspaceDiscoveryScan,
	) -> MonochangeResult<Vec<LintTarget>> {
		let (discovery, cached_contents) =
			crate::discover_cargo_packages_from_manifests_with_contents(
				workspace_root,
				&scan.cargo_manifests,
			)?;
		collect_cargo_lint_targets(workspace_root, configuration, discovery, cached_contents)
	}
}

fn collect_cargo_lint_targets(
	workspace_root: &Path,
	configuration: &WorkspaceConfiguration,
	discovery: monochange_core::AdapterDiscovery,
	mut cached_contents: std::collections::HashMap<PathBuf, String>,
) -> MonochangeResult<Vec<LintTarget>> {
	use rayon::prelude::*;

	let workspace_package_names = Arc::new(
		discovery
			.packages
			.iter()
			.map(|package| package.name.clone())
			.collect::<BTreeSet<_>>(),
	);
	let workspace_package_publishable = Arc::new(
		discovery
			.packages
			.iter()
			.map(|package| {
				(
					package.name.clone(),
					!matches!(package.publish_state, PublishState::Private),
				)
			})
			.collect::<BTreeMap<_, _>>(),
	);

	let repo_url = Arc::new(configuration.source.as_ref().map_or_else(
		String::new,
		monochange_core::SourceConfiguration::repository_url,
	));
	let default_branch = Arc::new(configuration.source.as_ref().map_or_else(
		|| String::from("main"),
		|source| source.default_branch().to_string(),
	));

	let fixtures_dir = workspace_root.join("fixtures");
	let target_dir = workspace_root.join("target");
	let git_dir = workspace_root.join(".git");
	let configured_packages: std::collections::HashMap<&Path, &str> = configuration
		.packages
		.iter()
		.map(|package| (package.path.as_path(), package.id.as_str()))
		.collect();

	let lintable: Vec<(monochange_core::PackageRecord, Option<String>)> = discovery
		.packages
		.into_iter()
		.filter(|package| {
			!(package.manifest_path.starts_with(&fixtures_dir)
				|| package.manifest_path.starts_with(&target_dir)
				|| package.manifest_path.starts_with(&git_dir))
		})
		.map(|package| {
			let contents = cached_contents.remove(&package.manifest_path);
			(package, contents)
		})
		.collect();

	let parsed_targets = lintable
		.into_par_iter()
		.map(|(package, cached)| {
			let contents = if let Some(contents) = cached {
				contents
			} else {
				fs::read_to_string(&package.manifest_path).map_err(|error| {
					monochange_core::MonochangeError::IoSource {
						path: package.manifest_path.clone(),
						source: error,
					}
				})?
			};
			let document = contents.parse::<DocumentMut>().map_err(|error| {
				monochange_core::MonochangeError::Parse {
					path: package.manifest_path.clone(),
					source: Box::new(error),
				}
			})?;
			Ok((package, contents, document))
		})
		.collect::<MonochangeResult<Vec<_>>>()?;

	Ok(parsed_targets
		.into_iter()
		.map(|(package, contents, document)| {
			let manifest_dir = package.manifest_path.parent().unwrap_or(workspace_root);
			let configured_package = relative_to_root(workspace_root, manifest_dir)
				.and_then(|relative_dir| configured_packages.get(relative_dir.as_path()).copied());
			let package_id = configured_package.map(ToString::to_string);
			let group_id = configured_package.and_then(|package_id| {
				configuration
					.group_for_package(package_id)
					.map(|group| group.id.clone())
			});
			let relative_path = relative_to_root(workspace_root, &package.manifest_path)
				.unwrap_or_else(|| package.manifest_path.clone());
			let private = matches!(package.publish_state, PublishState::Private);

			LintTarget::new(
				workspace_root.to_path_buf(),
				package.manifest_path,
				contents,
				LintTargetMetadata {
					ecosystem: "cargo".to_string(),
					relative_path,
					package_name: Some(package.name),
					package_id,
					group_id,
					managed: configured_package.is_some(),
					private: Some(private),
					publishable: Some(!private),
				},
				Box::new(CargoLintFile {
					document,
					workspace_package_names: Arc::clone(&workspace_package_names),
					workspace_package_publishable: Arc::clone(&workspace_package_publishable),
					repo_url: Arc::clone(&repo_url),
					default_branch: Arc::clone(&default_branch),
				}),
			)
		})
		.collect())
}

fn cargo_file<'a>(ctx: &'a LintContext<'a>) -> Option<&'a CargoLintFile> {
	ctx.parsed_as::<CargoLintFile>()
}

fn location_from_span(
	manifest_path: &Path,
	contents: &str,
	span: Option<(usize, usize)>,
) -> LintLocation {
	let Some((start, end)) = span else {
		return LintLocation::new(manifest_path, 1, 1);
	};
	let prefix = &contents[..start.min(contents.len())];
	let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
	let column = prefix
		.rsplit('\n')
		.next()
		.map_or(1, |segment| segment.chars().count() + 1);
	LintLocation::new(manifest_path, line, column).with_span(start, end)
}

fn section_item<'a>(document: &'a DocumentMut, section: &str) -> Option<&'a Item> {
	document.get(section)
}

fn value_has_workspace_enabled(value: &Item) -> bool {
	match value {
		Item::Table(table) => {
			table
				.get("workspace")
				.is_some_and(|workspace| workspace.as_bool().is_some_and(|enabled| enabled))
		}
		Item::Value(raw) => {
			raw.as_inline_table()
				.and_then(|table| table.get("workspace"))
				.is_some_and(|workspace| workspace.as_bool().is_some_and(|enabled| enabled))
		}
		_ => false,
	}
}

fn preferred_dependency_order() -> [&'static str; 14] {
	[
		"workspace",
		"version",
		"default-features",
		"default_features",
		"features",
		"optional",
		"path",
		"registry",
		"registry-index",
		"package",
		"git",
		"branch",
		"tag",
		"rev",
	]
}

monochange_linting::declare_lint_rule! {
	DependencyFieldOrderRule,
	id: "cargo/dependency-field-order",
	name: "Dependency field order",
	description: "Enforces consistent ordering inside Cargo dependency tables",
	category: LintCategory::Style,
	maturity: LintMaturity::Stable,
	autofixable: true,
	options: vec![LintOptionDefinition::new(
		"fix",
		"apply an autofix that rewrites the dependency entry",
		LintOptionKind::Boolean,
	)],
}

impl DependencyFieldOrderRule {
	fn ordered_fields(table: &toml_edit::Table) -> Vec<&str> {
		let order = preferred_dependency_order();
		let mut keys = table
			.iter()
			.filter_map(|(key, _)| {
				order
					.iter()
					.position(|preferred| preferred == &key)
					.map(|pos| (key, pos))
			})
			.collect::<Vec<_>>();
		keys.sort_by_key(|(_, pos)| *pos);
		keys.into_iter().map(|(key, _)| key).collect()
	}

	/// Reorder `deps` inside `section` on a manifest copy.
	///
	/// Detection ran against the same document, so the section and dependency
	/// tables are known to exist; anything else is an invariant violation.
	fn reorder_section_dependencies(document: &mut DocumentMut, section: &str, deps: &[String]) {
		let section_table = document
			.get_mut(section)
			.and_then(Item::as_table_mut)
			.expect("detection verified the dependency section is a table");

		for dep_name in deps {
			let dep_table = section_table
				.get_mut(dep_name)
				.and_then(Item::as_table_mut)
				.expect("detection verified the dependency entry is a table");
			Self::reorder_fields(dep_table);
		}
	}

	/// Rebuild `table` with keys in the preferred dependency order, keeping
	/// each key's value (including its formatting and comments) intact.
	fn reorder_fields(table: &mut toml_edit::Table) {
		let order = preferred_dependency_order();
		let mut items: Vec<(String, Item)> = table
			.iter()
			.map(|(key, value)| (key.to_string(), value.clone()))
			.collect();

		for (key, _) in &items {
			table.remove(key);
		}

		items.sort_by_key(|(key, _)| {
			order
				.iter()
				.position(|preferred| preferred == key)
				.unwrap_or(order.len())
		});

		for (key, value) in items {
			table.insert(&key, value);
		}
	}
}

impl LintRuleRunner for DependencyFieldOrderRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};
		let mut results = Vec::new();

		for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
			let Some(item) = section_item(&file.document, section) else {
				continue;
			};
			let Some(table) = item.as_table() else {
				continue;
			};

			let mut offending_deps = Vec::new();

			for (dep_name, value) in table {
				let Some(dep_table) = value.as_table() else {
					continue;
				};
				let actual = dep_table.iter().map(|(key, _)| key).collect::<Vec<_>>();
				let expected = Self::ordered_fields(dep_table);

				if actual != expected {
					offending_deps.push(dep_name.to_string());
				}
			}

			if offending_deps.is_empty() {
				continue;
			}

			// Fix by mutating a copy of the parsed manifest and serializing
			// the whole document. A whole-file rewrite cannot lose unrelated
			// content the way a mis-targeted span replacement would, and
			// toml_edit keeps the surrounding formatting intact.
			let shared_fix = if config.bool_option("fix", true) {
				let mut document = file.document.clone();
				Self::reorder_section_dependencies(&mut document, section, &offending_deps);
				Some(LintFix::document(
					"reorder dependency fields",
					document.to_string(),
					ctx.contents.len(),
				))
			} else {
				None
			};

			for dep_name in offending_deps {
				let location = location_from_span(ctx.manifest_path, ctx.contents, None);
				let mut result = LintResult::new(
					self.rule.id.clone(),
					location,
					format!(
						"dependency `{dep_name}` has fields in the wrong order; put workspace/version first, then default-features, then features"
					),
					config.severity(),
				);

				if let Some(fix) = &shared_fix {
					result = result.with_fix(fix.clone());
				}

				results.push(result);
			}
		}

		results
	}
}

monochange_linting::declare_lint_rule! {
	InternalDependencyWorkspaceRule,
	id: "cargo/internal-dependency-workspace",
	name: "Internal dependency workspace",
	description: "Requires workspace = true for internal Cargo dependencies",
	category: LintCategory::Correctness,
	maturity: LintMaturity::Stable,
	autofixable: true,
	options: vec![
		LintOptionDefinition::new(
			"require_workspace",
			"require internal dependencies to use workspace = true",
			LintOptionKind::Boolean,
		),
		LintOptionDefinition::new(
			"fix",
			"apply an autofix when a dependency can be rewritten safely",
			LintOptionKind::Boolean,
		),
	],
}

impl InternalDependencyWorkspaceRule {
	/// Rewrite `deps` inside `section` to `{ workspace = true }` on a
	/// manifest copy.
	///
	/// Detection ran against the same document, so the section exists and
	/// contains every dependency; anything else is an invariant violation.
	fn rewrite_internal_dependencies(document: &mut DocumentMut, section: &str, deps: &[String]) {
		let section_table = document
			.get_mut(section)
			.and_then(Item::as_table_mut)
			.expect("detection verified the dependency section is a table");

		for dep_name in deps {
			let dep_item = section_table
				.get_mut(dep_name)
				.expect("detection verified the dependency entry exists");
			let mut workspace_table = toml_edit::InlineTable::new();
			workspace_table.insert("workspace", toml_edit::Value::from(true));
			*dep_item = Item::Value(workspace_table.into());
		}
	}
}

impl LintRuleRunner for InternalDependencyWorkspaceRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		if !config.bool_option("require_workspace", true) {
			return Vec::new();
		}

		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};
		let mut results = Vec::new();

		for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
			let Some(item) = section_item(&file.document, section) else {
				continue;
			};
			let Some(table) = item.as_table() else {
				continue;
			};

			let mut offending_deps = Vec::new();

			for (dep_name, value) in table {
				if !file.workspace_package_names.contains(dep_name) {
					continue;
				}

				if value_has_workspace_enabled(value) {
					continue;
				}

				offending_deps.push(dep_name.to_string());
			}

			if offending_deps.is_empty() {
				continue;
			}

			let shared_fix = if config.bool_option("fix", true) {
				let mut document = file.document.clone();
				Self::rewrite_internal_dependencies(&mut document, section, &offending_deps);
				Some(LintFix::document(
					"rewrite internal dependency to workspace = true",
					document.to_string(),
					ctx.contents.len(),
				))
			} else {
				None
			};

			for dep_name in offending_deps {
				let location = location_from_span(ctx.manifest_path, ctx.contents, None);
				let mut result = LintResult::new(
					self.rule.id.clone(),
					location,
					format!("internal dependency `{dep_name}` should use workspace = true"),
					config.severity(),
				);

				if let Some(fix) = &shared_fix {
					result = result.with_fix(fix.clone());
				}

				results.push(result);
			}
		}

		results
	}
}

monochange_linting::declare_lint_rule! {
	PublishableDependencyRule,
	id: "cargo/publishable-dependencies",
	name: "Publishable dependencies",
	description: "Requires publishable Cargo packages to avoid dependencies on unpublished workspace packages",
	category: LintCategory::Correctness,
	maturity: LintMaturity::Stable,
	autofixable: false,
	options: vec![],
}

impl LintRuleRunner for PublishableDependencyRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		if !config.severity().is_enabled() || ctx.metadata.publishable != Some(true) {
			return Vec::new();
		}

		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};
		let mut results = Vec::new();

		for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
			let Some(item) = section_item(&file.document, section) else {
				continue;
			};
			let Some(table) = item.as_table() else {
				continue;
			};

			for (dep_name, value) in table {
				if file
					.workspace_package_publishable
					.get(dep_name)
					.copied()
					.unwrap_or(true)
				{
					continue;
				}
				let span = value.span().map(|span| (span.start, span.end));
				let location = location_from_span(ctx.manifest_path, ctx.contents, span);
				results.push(LintResult::new(
					self.rule.id.clone(),
					location,
					format!(
						"publishable Cargo package depends on unpublished workspace package `{dep_name}` in [{section}]"
					),
					config.severity(),
				));
			}
		}

		results
	}
}

monochange_linting::declare_lint_rule! {
	RequiredPackageFieldsRule,
	id: "cargo/required-package-fields",
	name: "Required package fields",
	description: "Requires selected fields in the [package] table",
	category: LintCategory::Correctness,
	maturity: LintMaturity::Stable,
	autofixable: false,
	options: vec![LintOptionDefinition::new(
		"fields",
		"list of package fields that must be present",
		LintOptionKind::StringList,
	)],
}

impl LintRuleRunner for RequiredPackageFieldsRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};
		let Some(package) = file.document.get("package") else {
			return Vec::new();
		};
		let Some(table) = package.as_table() else {
			return Vec::new();
		};

		config
			.string_list_option("fields")
			.unwrap_or_else(|| {
				vec![
					"description".to_string(),
					"license".to_string(),
					"repository".to_string(),
				]
			})
			.into_iter()
			.filter(|field| !table.contains_key(field))
			.map(|field| {
				LintResult::new(
					self.rule.id.clone(),
					LintLocation::new(ctx.manifest_path, 1, 1),
					format!("missing required package field `{field}`"),
					config.severity(),
				)
			})
			.collect()
	}
}

monochange_linting::declare_lint_rule! {
	SortedDependenciesRule,
	id: "cargo/sorted-dependencies",
	name: "Sorted dependencies",
	description: "Requires Cargo dependency tables to be alphabetically sorted",
	category: LintCategory::Style,
	maturity: LintMaturity::Stable,
	autofixable: true,
	options: vec![LintOptionDefinition::new(
		"fix",
		"apply an autofix that rewrites the dependency section",
		LintOptionKind::Boolean,
	)],
}

impl SortedDependenciesRule {
	/// Sort `section` alphabetically on a manifest copy.
	///
	/// Detection ran against the same document, so the section exists and is
	/// a table; anything else is an invariant violation.
	fn sort_section_dependencies(document: &mut DocumentMut, section: &str) {
		let section_table = document
			.get_mut(section)
			.and_then(Item::as_table_mut)
			.expect("detection verified the dependency section is a table");
		let mut items: Vec<(String, Item)> = section_table
			.iter()
			.map(|(key, value)| (key.to_string(), value.clone()))
			.collect();

		for (key, _) in &items {
			section_table.remove(key);
		}

		items.sort_by(|(left, _), (right, _)| left.cmp(right));

		for (key, value) in items {
			section_table.insert(&key, value);
		}
	}
}

impl LintRuleRunner for SortedDependenciesRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};
		let mut results = Vec::new();

		for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
			let Some(item) = section_item(&file.document, section) else {
				continue;
			};
			let Some(table) = item.as_table() else {
				continue;
			};

			let keys = table.iter().map(|(key, _)| key).collect::<Vec<_>>();
			let mut sorted_keys = keys.clone();
			sorted_keys.sort_unstable();

			if keys == sorted_keys {
				continue;
			}

			let shared_fix = if config.bool_option("fix", true) {
				let mut document = file.document.clone();
				Self::sort_section_dependencies(&mut document, section);
				Some(LintFix::document(
					"sort dependency section alphabetically",
					document.to_string(),
					ctx.contents.len(),
				))
			} else {
				None
			};

			let location = location_from_span(ctx.manifest_path, ctx.contents, None);
			let mut result = LintResult::new(
				self.rule.id.clone(),
				location,
				format!("dependencies in `{section}` are not sorted alphabetically"),
				config.severity(),
			);

			if let Some(fix) = &shared_fix {
				result = result.with_fix(fix.clone());
			}

			results.push(result);
		}

		results
	}
}

monochange_linting::declare_lint_rule! {
	UnlistedPackagePrivateRule,
	id: "cargo/unlisted-package-private",
	name: "Unlisted package must be private",
	description: "Requires unmanaged Cargo packages to declare publish = false",
	category: LintCategory::Correctness,
	maturity: LintMaturity::Stable,
	autofixable: true,
	options: vec![LintOptionDefinition::new(
		"fix",
		"apply an autofix that inserts publish = false",
		LintOptionKind::Boolean,
	)],
}

impl LintRuleRunner for UnlistedPackagePrivateRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		if ctx.metadata.managed || ctx.metadata.publishable != Some(true) {
			return Vec::new();
		}

		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};
		let span = Some((0, ctx.contents.len()));
		let location = location_from_span(ctx.manifest_path, ctx.contents, span);
		let mut result = LintResult::new(
			self.rule.id.clone(),
			location,
			"unmanaged Cargo packages must set publish = false or be declared in monochange.toml",
			config.severity(),
		);

		if config.bool_option("fix", true) {
			let mut rewritten = file.document.clone();

			if let Some(package) = rewritten.get_mut("package").and_then(Item::as_table_mut) {
				package.insert("publish", toml_value(false));
			}

			result = result.with_fix(LintFix::document(
				"insert publish = false",
				rewritten.to_string(),
				ctx.contents.len(),
			));
		}

		vec![result]
	}
}

fn expected_repo_url(repo_url: &str, default_branch: &str, relative_path: &Path) -> String {
	if relative_path.as_os_str().is_empty() || relative_path == Path::new(".") {
		repo_url.to_string()
	} else {
		format!(
			"{repo_url}/tree/{default_branch}/{}",
			relative_path.display()
		)
	}
}

/// Resolve the repository value that a workspace member would inherit from
/// the root `Cargo.toml` when using `repository = { workspace = true }`.
///
/// Looks for `workspace.package.repository` first, then falls back to
/// `package.repository` at the root. Returns `None` if the root manifest
/// cannot be read or does not declare a repository value.
fn inherited_workspace_repository(workspace_root: &Path) -> Option<String> {
	let root_manifest = workspace_root.join("Cargo.toml");
	let contents = fs::read_to_string(&root_manifest).ok()?;
	let document = contents.parse::<DocumentMut>().ok()?;

	let workspace_package = document
		.get("workspace")
		.and_then(|w| w.as_table())
		.and_then(|w| w.get("package"))
		.and_then(|p| p.as_table());

	if let Some(table) = workspace_package
		&& let Some(repo) = table.get("repository").and_then(Item::as_str)
	{
		return Some(repo.to_string());
	}

	document
		.get("package")
		.and_then(|p| p.as_table())
		.and_then(|p| p.get("repository"))
		.and_then(Item::as_str)
		.map(String::from)
}

monochange_linting::declare_lint_rule! {
	ManifestRepositoryRule,
	id: "cargo/manifest-repository",
	name: "Manifest repository must point to the correct subdirectory",
	description: "Requires the repository field to point to the correct monorepo subdirectory on the default branch. For root-level packages this is the base repository URL; for packages in subdirectories it includes the relative path.",
	category: LintCategory::Correctness,
	maturity: LintMaturity::Stable,
	autofixable: true,
	options: vec![
		LintOptionDefinition::new(
			"allow_workspace_inheritance",
			"skip manifests that use `repository = { workspace = true }` instead of resolving the inherited value and validating it against the expected URL",
			LintOptionKind::Boolean,
		),
	],
}

impl LintRuleRunner for ManifestRepositoryRule {
	fn rule(&self) -> &LintRule {
		&self.rule
	}

	fn run(&self, ctx: &LintContext<'_>, config: &LintRuleConfig) -> Vec<LintResult> {
		let Some(file) = cargo_file(ctx) else {
			return Vec::new();
		};

		if file.repo_url.is_empty() {
			return Vec::new();
		}

		let relative_dir = relative_to_root(ctx.workspace_root, ctx.manifest_path)
			.and_then(|p| p.parent().map(Path::to_path_buf))
			.unwrap_or_else(|| Path::new(".").to_path_buf());

		let expected = expected_repo_url(&file.repo_url, &file.default_branch, &relative_dir);

		let package = file.document.get("package");
		let Some(package_table) = package.and_then(|p| p.as_table()) else {
			return Vec::new();
		};

		let repo_item = package_table.get("repository");

		match repo_item {
			None => {
				let location = LintLocation::new(ctx.manifest_path, 1, 1);
				let mut doc = file.document.clone();
				if let Some(pkg) = doc.get_mut("package").and_then(Item::as_table_mut) {
					pkg.insert("repository", toml_value(&expected));
				}

				let result = LintResult::new(
					self.rule.id.clone(),
					location,
					"manifest is missing the repository field".to_string(),
					config.severity(),
				)
				.with_fix(LintFix::document(
					"insert repository field",
					doc.to_string(),
					ctx.contents.len(),
				));
				vec![result]
			}
			Some(item) => {
				// Resolve `repository = { workspace = true }` against the root
				// manifest's `workspace.package.repository` (falling back to
				// `package.repository`). Skip when the user opts out via
				// `allow_workspace_inheritance = true`.
				if let Some(table) = item.as_inline_table()
					&& table.get("workspace").and_then(toml_edit::Value::as_bool) == Some(true)
				{
					if config.bool_option("allow_workspace_inheritance", false) {
						return Vec::new();
					}

					let Some(inherited) = inherited_workspace_repository(ctx.workspace_root) else {
						return Vec::new();
					};

					if inherited == expected {
						return Vec::new();
					}

					let span = item.span().map(|s| (s.start, s.end));
					let location = location_from_span(ctx.manifest_path, ctx.contents, span);
					let result = LintResult::new(
						self.rule.id.clone(),
						location,
						format!(
							"workspace-inherited repository resolves to \"{inherited}\" but should be \"{expected}\""
						),
						config.severity(),
					)
					.with_fix(document_repository_fix(
						&file.document,
						&expected,
						ctx.contents.len(),
					));
					return vec![result];
				}

				let current = item.as_str().unwrap_or("");
				if current == expected {
					return Vec::new();
				}

				let span = item.span().map(|s| (s.start, s.end));
				let location = location_from_span(ctx.manifest_path, ctx.contents, span);
				let result = LintResult::new(
					self.rule.id.clone(),
					location,
					format!("repository field is \"{current}\" but should be \"{expected}\""),
					config.severity(),
				)
				.with_fix(document_repository_fix(
					&file.document,
					&expected,
					ctx.contents.len(),
				));
				vec![result]
			}
		}
	}
}

/// Build a whole-file rewrite that sets `package.repository` to `expected`.
///
/// Mutating a copy of the parsed manifest and serializing the document keeps
/// every unrelated field, table, and comment intact. This works regardless of
/// how the repository value is written (plain string, inline table, or a
/// `[package.repository]` section), unlike a span replacement, which cannot
/// cover key/value pairs safely.
fn document_repository_fix(document: &DocumentMut, expected: &str, contents_len: usize) -> LintFix {
	let mut doc = document.clone();

	if let Some(pkg) = doc.get_mut("package").and_then(Item::as_table_mut) {
		pkg.insert("repository", toml_value(expected));
	}

	LintFix::document("fix repository field", doc.to_string(), contents_len)
}

#[cfg(test)]
#[path = "__tests__/mod_tests.rs"]
mod tests;
