//! Tests for the `[ci]` configuration and migration modules.

use std::fs;

use tempfile::tempdir;

use super::*;
use crate::migrate_ci_configuration;

/// Write `contents` as `monochange.toml` inside a fresh temp directory.
fn config_dir(contents: &str) -> tempfile::TempDir {
	let dir = tempdir().unwrap();

	fs::write(dir.path().join("monochange.toml"), contents).unwrap();
	dir
}

#[test]
fn load_ci_settings_applies_defaults_and_parses_new_shape() {
	let empty = config_dir("");
	let defaults = load_ci_settings(empty.path()).unwrap();

	assert_eq!(defaults.default, CiDefault::Run);
	assert_eq!(defaults.rigor, CiRigor::Balanced);
	assert_eq!(defaults.model, CiModel::Off);
	assert_eq!(defaults.run_everything.after_skips_on_main, 5);
	assert_eq!(
		defaults.run_everything.events,
		vec!["schedule", "workflow_dispatch"]
	);
	assert_eq!(
		defaults.run_everything.branches,
		vec!["release/*", "monochange/release/*", "refs/tags/v*"]
	);
	assert_eq!(
		defaults.run_everything.paths,
		vec!["Cargo.lock", "rust-toolchain.toml", ".github/workflows/**"]
	);
	assert_eq!(defaults.ignore.paths, vec!["**/*.md", "docs/**"]);
	assert!(defaults.deprecation_warnings.is_empty());

	let full = config_dir(
		r#"
[ci]
default = "run"
rigor = "strict"

[ci.model]
provider = "openrouter"
name = "deepseek/deepseek-v4.1-flash"
api_key_env = "CUSTOM_OPENROUTER_KEY"
url = "https://example.test/v1/chat/completions"

[ci.run_everything]
events = ["schedule"]
branches = ["release/*"]
paths = ["Cargo.lock"]
after_skips_on_main = 3

[ci.ignore]
paths = ["docs/**"]

[ci.jobs.lint]
always = true

[ci.jobs.ios]
default = "skip"
rigor = "pedantic"
packages = ["leptoskit_ios", { name = "leptoskit", features = ["ios"] }]
paths = ["crates/leptoskit_ios/apple/**"]
"#,
	);
	let settings = load_ci_settings(full.path()).unwrap();

	assert_eq!(settings.default, CiDefault::Run);
	assert_eq!(settings.rigor, CiRigor::Strict);
	assert_eq!(
		settings.model,
		CiModel::Provider(CiModelProvider {
			provider: "openrouter".to_string(),
			name: Some("deepseek/deepseek-v4.1-flash".to_string()),
			api_key_env: Some("CUSTOM_OPENROUTER_KEY".to_string()),
			url: Some("https://example.test/v1/chat/completions".to_string()),
		})
	);
	assert_eq!(settings.run_everything.events, vec!["schedule"]);
	assert_eq!(settings.run_everything.branches, vec!["release/*"]);
	assert_eq!(settings.run_everything.paths, vec!["Cargo.lock"]);
	assert_eq!(settings.run_everything.after_skips_on_main, 3);
	assert_eq!(settings.ignore.paths, vec!["docs/**"]);
	assert!(settings.deprecation_warnings.is_empty());

	let ios = settings.jobs.get("ios").unwrap();
	assert_eq!(ios.default, Some(CiDefault::Skip));
	assert_eq!(ios.rigor, Some(CiRigor::Pedantic));
	assert_eq!(ios.paths, vec!["crates/leptoskit_ios/apple/**"]);
	assert_eq!(ios.packages.len(), 2);

	let account = config_dir("[ci]\nmodel = \"account\"\n");
	let account_settings = load_ci_settings(account.path()).unwrap();
	assert_eq!(account_settings.model, CiModel::Account);
	assert!(account_settings.deprecation_warnings.is_empty());

	let off = config_dir("[ci]\nmodel = \"off\"\n");
	let off_settings = load_ci_settings(off.path()).unwrap();
	assert_eq!(off_settings.model, CiModel::Off);
	assert!(off_settings.deprecation_warnings.is_empty());
}

#[test]
fn load_ci_settings_maps_every_legacy_key_with_deprecation_warnings() {
	// 1. provider = "graph" -> model = "off"
	let graph = config_dir("[ci]\nprovider = \"graph\"\n");
	let settings = load_ci_settings(graph.path()).unwrap();
	assert_eq!(settings.model, CiModel::Off);
	assert_eq!(settings.deprecation_warnings.len(), 1);
	assert!(settings.deprecation_warnings[0].contains(r#"provider = "graph""#));
	assert!(settings.deprecation_warnings[0].contains(r#"model = "off""#));

	// 2. provider = "graph" + legacy model string
	let graph_with_model = config_dir("[ci]\nprovider = \"graph\"\nmodel = \"deepseek-v4.1\"\n");
	let settings = load_ci_settings(graph_with_model.path()).unwrap();
	assert_eq!(settings.model, CiModel::Off);
	assert_eq!(settings.deprecation_warnings.len(), 2);

	// 3. provider = "openrouter" without model -> [ci.model] provider + strict rigor default
	let provider_only = config_dir("[ci]\nprovider = \"openrouter\"\n");
	let settings = load_ci_settings(provider_only.path()).unwrap();
	assert_eq!(settings.rigor, CiRigor::Strict);
	assert_eq!(
		settings.model,
		CiModel::Provider(CiModelProvider {
			provider: "openrouter".to_string(),
			name: None,
			api_key_env: None,
			url: None,
		})
	);
	assert_eq!(settings.deprecation_warnings.len(), 2);
	assert!(settings.deprecation_warnings[0].contains("[ci.model]"));
	assert!(settings.deprecation_warnings[1].contains(r#"rigor = "strict""#));

	// 4. provider + model string -> [ci.model] provider / name + strict rigor default
	let provider_and_model =
		config_dir("[ci]\nprovider = \"openrouter\"\nmodel = \"deepseek/deepseek-v4.1-flash\"\n");
	let settings = load_ci_settings(provider_and_model.path()).unwrap();
	assert_eq!(settings.rigor, CiRigor::Strict);
	assert_eq!(
		settings.model,
		CiModel::Provider(CiModelProvider {
			provider: "openrouter".to_string(),
			name: Some("deepseek/deepseek-v4.1-flash".to_string()),
			api_key_env: None,
			url: None,
		})
	);
	assert_eq!(settings.deprecation_warnings.len(), 2);
	assert!(settings.deprecation_warnings[0].contains("[ci.model]"));
	assert!(settings.deprecation_warnings[0].contains("name"));
	assert!(settings.deprecation_warnings[1].contains(r#"rigor = "strict""#));

	// 5. ai_can_skip = true -> rigor = "balanced"
	let skip_true = config_dir("[ci]\nai_can_skip = true\n");
	let settings = load_ci_settings(skip_true.path()).unwrap();
	assert_eq!(settings.rigor, CiRigor::Balanced);
	assert_eq!(settings.deprecation_warnings.len(), 1);
	assert!(settings.deprecation_warnings[0].contains("ai_can_skip = true"));
	assert!(settings.deprecation_warnings[0].contains(r#"rigor = "balanced""#));

	// 6. ai_can_skip = false -> rigor = "strict"
	let skip_false = config_dir("[ci]\nai_can_skip = false\n");
	let settings = load_ci_settings(skip_false.path()).unwrap();
	assert_eq!(settings.rigor, CiRigor::Strict);
	assert_eq!(settings.deprecation_warnings.len(), 1);
	assert!(settings.deprecation_warnings[0].contains("ai_can_skip = false"));
	assert!(settings.deprecation_warnings[0].contains(r#"rigor = "strict""#));

	// 7. max_skips_on_main, unconditional_*, ignore_paths
	let legacy_lists = config_dir(
		r#"
[ci]
max_skips_on_main = 3
unconditional_events = ["schedule"]
unconditional_branches = ["release/*"]
unconditional_paths = ["Cargo.lock"]
ignore_paths = ["**/*.txt"]
"#,
	);
	let settings = load_ci_settings(legacy_lists.path()).unwrap();
	assert_eq!(settings.run_everything.after_skips_on_main, 3);
	assert_eq!(settings.run_everything.events, vec!["schedule"]);
	assert_eq!(settings.run_everything.branches, vec!["release/*"]);
	assert_eq!(settings.run_everything.paths, vec!["Cargo.lock"]);
	assert_eq!(settings.ignore.paths, vec!["**/*.txt"]);
	assert_eq!(settings.deprecation_warnings.len(), 5);

	let joined = settings.deprecation_warnings.join("\n");
	for (old_key, new_key) in [
		("max_skips_on_main", "run_everything.after_skips_on_main"),
		("unconditional_events", "run_everything.events"),
		("unconditional_branches", "run_everything.branches"),
		("unconditional_paths", "run_everything.paths"),
		("ignore_paths", "ignore.paths"),
	] {
		assert!(
			joined.contains(old_key) && joined.contains(new_key),
			"missing warning mapping `{old_key}` -> `{new_key}` in:\n{joined}"
		);
	}
}

#[test]
fn load_ci_settings_rejects_every_legacy_and_new_key_conflict() {
	let cases = [
		(
			"[ci]\nprovider = \"graph\"\nmodel = \"off\"\n",
			"provider",
			"model",
		),
		(
			"[ci]\nprovider = \"openrouter\"\nmodel = \"account\"\n",
			"provider",
			"model",
		),
		(
			"[ci]\nprovider = \"openrouter\"\n[ci.model]\nprovider = \"openrouter\"\n",
			"provider",
			"[ci.model]",
		),
		(
			"[ci]\nai_can_skip = true\nrigor = \"balanced\"\n",
			"ai_can_skip",
			"rigor",
		),
		(
			"[ci]\nai_can_skip = false\nrigor = \"strict\"\n",
			"ai_can_skip",
			"rigor",
		),
		(
			"[ci]\nmax_skips_on_main = 3\n[ci.run_everything]\nafter_skips_on_main = 5\n",
			"max_skips_on_main",
			"run_everything.after_skips_on_main",
		),
		(
			"[ci]\nunconditional_events = [\"schedule\"]\n[ci.run_everything]\nevents = [\"schedule\"]\n",
			"unconditional_events",
			"run_everything.events",
		),
		(
			"[ci]\nunconditional_branches = [\"release/*\"]\n[ci.run_everything]\nbranches = [\"release/*\"]\n",
			"unconditional_branches",
			"run_everything.branches",
		),
		(
			"[ci]\nunconditional_paths = [\"Cargo.lock\"]\n[ci.run_everything]\npaths = [\"Cargo.lock\"]\n",
			"unconditional_paths",
			"run_everything.paths",
		),
		(
			"[ci]\nignore_paths = [\"docs/**\"]\n[ci.ignore]\npaths = [\"docs/**\"]\n",
			"ignore_paths",
			"ignore.paths",
		),
	];

	for (toml_source, old_name, new_name) in cases {
		let dir = config_dir(toml_source);
		let error = load_ci_settings(dir.path()).unwrap_err().to_string();

		assert!(
			error.contains(old_name) && error.contains(new_name),
			"conflict error must name both `{old_name}` and `{new_name}`, got: {error}"
		);
	}
}

#[test]
fn load_ci_settings_rejects_invalid_model_and_provider_values() {
	let bad_legacy_provider = config_dir("[ci]\nprovider = \"bogus\"\n");
	assert!(
		load_ci_settings(bad_legacy_provider.path())
			.unwrap_err()
			.to_string()
			.contains("unsupported `[ci]` provider `bogus`")
	);

	let bad_model_string = config_dir("[ci]\nmodel = \"deepseek-v4.1\"\n");
	let bad_model_err = load_ci_settings(bad_model_string.path())
		.unwrap_err()
		.to_string();
	assert!(bad_model_err.contains("unsupported `[ci].model` value `deepseek-v4.1`"));
	assert!(
		bad_model_err.contains(r#"[ci.model] provider = ..., name = "deepseek-v4.1""#),
		"missing fix hint in error: {bad_model_err}"
	);

	for bad_url in [
		"http://example.test/v1/chat/completions",
		"file:///etc/passwd",
		"https://",
		"https://   ",
		"https:///v1/chat/completions",
		"https://?query=only",
		"https://#fragment",
		"https://bad host/v1",
		"aéééééé",
		"",
	] {
		let dir = config_dir(&format!(
			"[ci.model]\nprovider = \"openrouter\"\nurl = \"{bad_url}\"\n"
		));
		let err = load_ci_settings(dir.path()).unwrap_err().to_string();
		assert!(
			err.contains("[ci.model].url") && err.contains("https://"),
			"expected `[ci.model].url` https error for `{bad_url}`, got: {err}"
		);
	}

	// Surrounding whitespace is trimmed and mixed-case `https://` schemes are accepted.
	let trimmed_url_dir = config_dir(
		"[ci.model]\nprovider = \"openrouter\"\nurl = \"  https://example.test/v1/chat/completions  \"\n",
	);
	let trimmed_settings = load_ci_settings(trimmed_url_dir.path()).unwrap();
	assert_eq!(
		trimmed_settings.model,
		CiModel::Provider(CiModelProvider {
			provider: "openrouter".to_string(),
			name: None,
			api_key_env: None,
			url: Some("https://example.test/v1/chat/completions".to_string()),
		})
	);

	let mixed_scheme_dir = config_dir(
		"[ci.model]\nprovider = \"openrouter\"\nurl = \"HtTpS://example.test/v1/chat/completions\"\n",
	);
	let mixed_settings = load_ci_settings(mixed_scheme_dir.path()).unwrap();
	assert_eq!(
		mixed_settings.model,
		CiModel::Provider(CiModelProvider {
			provider: "openrouter".to_string(),
			name: None,
			api_key_env: None,
			url: Some("HtTpS://example.test/v1/chat/completions".to_string()),
		})
	);

	let bad_model_type = config_dir("[ci]\nmodel = 42\n");
	assert!(
		load_ci_settings(bad_model_type.path())
			.unwrap_err()
			.to_string()
			.contains(r#""off", "account", or a `[ci.model]` table"#)
	);

	let graph_in_model_table = config_dir("[ci.model]\nprovider = \"graph\"\n");
	let graph_err = load_ci_settings(graph_in_model_table.path())
		.unwrap_err()
		.to_string();
	assert!(graph_err.contains("unsupported `[ci.model]` provider `graph`"));
	assert!(graph_err.contains(r#"`[ci].model = "off"`"#));

	let unknown_table_provider = config_dir("[ci.model]\nprovider = \"mystery\"\n");
	assert!(
		load_ci_settings(unknown_table_provider.path())
			.unwrap_err()
			.to_string()
			.contains("unsupported `[ci.model]` provider `mystery`")
	);
}

#[test]
fn ci_default_and_rigor_helpers_order_format_and_parse_values() {
	assert_eq!(CiDefault::Run.to_string(), "run");
	assert_eq!(CiDefault::Skip.to_string(), "skip");

	assert!(CiRigor::Lenient < CiRigor::Balanced);
	assert!(CiRigor::Balanced < CiRigor::Strict);
	assert!(CiRigor::Strict < CiRigor::Pedantic);

	for (text, expected) in [
		("lenient", Some(CiRigor::Lenient)),
		("BALANCED", Some(CiRigor::Balanced)),
		(" strict ", Some(CiRigor::Strict)),
		("Pedantic", Some(CiRigor::Pedantic)),
		("unknown", None),
	] {
		assert_eq!(CiRigor::parse(text), expected);
	}

	assert_eq!(CiRigor::Lenient.to_string(), "lenient");
	assert_eq!(CiRigor::Balanced.to_string(), "balanced");
	assert_eq!(CiRigor::Strict.to_string(), "strict");
	assert_eq!(CiRigor::Pedantic.to_string(), "pedantic");
}

#[test]
fn migrate_ci_configuration_round_trips_and_preserves_comments_and_other_tables() {
	let legacy = r#"# Workspace header comment
[defaults]
package_type = "cargo"

[package.app]
path = "crates/app"

# CI gatekeeper settings
[ci]
# Model routing comment
provider = "openrouter" # use openrouter
model = "deepseek/deepseek-v4.1-flash" # fast model
# Keep strict gating
ai_can_skip = false # do not allow model to skip graph runs
max_skips_on_main = 3 # reset after 3 skips
unconditional_events = ["schedule", "workflow_dispatch"]
unconditional_branches = ["release/*"]
unconditional_paths = ["Cargo.lock"]
ignore_paths = ["**/*.md", "docs/**"]

# Job rules
[ci.jobs.test]
packages = ["app"]
"#;

	let before = parse_ci_settings_from_str(legacy).unwrap();
	assert!(!before.deprecation_warnings.is_empty());

	let migration = migrate_ci_configuration(legacy).unwrap();
	assert!(migration.changed);
	assert!(migration.migrated.contains("# Workspace header comment"));
	assert!(migration.migrated.contains("[package.app]"));
	assert!(migration.migrated.contains("# CI gatekeeper settings"));
	assert!(migration.migrated.contains("# Model routing comment"));
	assert!(migration.migrated.contains("# use openrouter"));
	assert!(migration.migrated.contains("# fast model"));
	assert!(migration.migrated.contains("# Keep strict gating"));
	assert!(
		migration
			.migrated
			.contains("# do not allow model to skip graph runs")
	);
	assert!(migration.migrated.contains("# reset after 3 skips"));
	assert!(migration.migrated.contains("# Job rules"));
	assert!(migration.migrated.contains(r#"rigor = "strict""#));
	assert!(migration.migrated.contains("[ci.model]"));
	assert!(migration.migrated.contains("[ci.run_everything]"));
	assert!(migration.migrated.contains("[ci.ignore]"));

	let after = parse_ci_settings_from_str(&migration.migrated).unwrap();
	assert!(after.deprecation_warnings.is_empty());
	assert_eq!(after.default, before.default);
	assert_eq!(after.rigor, before.rigor);
	assert_eq!(after.model, before.model);
	assert_eq!(after.run_everything, before.run_everything);
	assert_eq!(after.ignore, before.ignore);
	assert_eq!(after.jobs, before.jobs);

	// Running migration a second time is a no-op.
	let second = migrate_ci_configuration(&migration.migrated).unwrap();
	assert!(!second.changed);
	assert_eq!(second.migrated, migration.migrated);
}

#[test]
fn migrate_ci_configuration_handles_graph_provider_partial_tables_and_no_ci() {
	let graph_legacy = "[ci]\nprovider = \"graph\"\nmodel = \"unused-model\"\nai_can_skip = true\n";
	let migrated = migrate_ci_configuration(graph_legacy).unwrap();
	assert!(migrated.changed);
	assert!(migrated.migrated.contains(r#"model = "off""#));
	assert!(migrated.migrated.contains(r#"rigor = "balanced""#));
	assert!(!migrated.migrated.contains("unused-model"));

	// Partial migration merges into an existing `[ci.run_everything]` table.
	let partial = "[ci]\nunconditional_events = [\"schedule\"]\n\n[ci.run_everything]\nafter_skips_on_main = 2\n";
	let migrated = migrate_ci_configuration(partial).unwrap();
	assert!(migrated.changed);
	let parsed = parse_ci_settings_from_str(&migrated.migrated).unwrap();
	assert!(parsed.deprecation_warnings.is_empty());
	assert_eq!(parsed.run_everything.events, vec!["schedule"]);
	assert_eq!(parsed.run_everything.after_skips_on_main, 2);

	// No `[ci]` table is a no-op.
	let no_ci = "[defaults]\npackage_type = \"cargo\"\n";
	let migrated = migrate_ci_configuration(no_ci).unwrap();
	assert!(!migrated.changed);
	assert_eq!(migrated.migrated, no_ci);

	// Conflicts fail cleanly instead of overwriting.
	let conflict = "[ci]\nai_can_skip = true\nrigor = \"strict\"\n";
	assert!(migrate_ci_configuration(conflict).is_err());
}

#[test]
fn legacy_ai_provider_without_ai_can_skip_defaults_to_strict_and_migrates_explicitly() {
	// Legacy AI provider without `rigor` or `ai_can_skip` defaults to `strict`.
	let legacy_ai = "[ci]\nprovider = \"openrouter\"\nmodel = \"deepseek/deepseek-v4.1-flash\"\n";
	let loaded = parse_ci_settings_from_str(legacy_ai).unwrap();
	assert_eq!(loaded.rigor, CiRigor::Strict);
	assert!(
		loaded
			.deprecation_warnings
			.iter()
			.any(|warning| warning.contains(r#"defaults to `rigor = "strict"`"#)),
		"expected warning naming strict default, got: {:?}",
		loaded.deprecation_warnings
	);

	let migrated = migrate_ci_configuration(legacy_ai).unwrap();
	assert!(migrated.changed);
	assert!(
		migrated.migrated.contains(r#"rigor = "strict""#),
		"expected explicit rigor = strict in migrated output:\n{}",
		migrated.migrated
	);
	let reparsed = parse_ci_settings_from_str(&migrated.migrated).unwrap();
	assert!(reparsed.deprecation_warnings.is_empty());
	assert_eq!(reparsed.rigor, CiRigor::Strict);

	// Explicit `rigor` with legacy AI provider is preserved (not overwritten).
	let explicit_rigor = "[ci]\nprovider = \"openrouter\"\nrigor = \"lenient\"\n";
	let loaded_explicit = parse_ci_settings_from_str(explicit_rigor).unwrap();
	assert_eq!(loaded_explicit.rigor, CiRigor::Lenient);
	assert!(
		!loaded_explicit
			.deprecation_warnings
			.iter()
			.any(|warning| warning.contains(r#"defaults to `rigor = "strict"`"#)),
		"unexpected default-strict warning when rigor is explicit: {:?}",
		loaded_explicit.deprecation_warnings
	);
	let migrated_explicit = migrate_ci_configuration(explicit_rigor).unwrap();
	let reparsed_explicit = parse_ci_settings_from_str(&migrated_explicit.migrated).unwrap();
	assert_eq!(reparsed_explicit.rigor, CiRigor::Lenient);
	assert!(reparsed_explicit.deprecation_warnings.is_empty());

	// Legacy `provider = "graph"` and new-shape `[ci.model]` still default to `balanced`.
	let legacy_graph = "[ci]\nprovider = \"graph\"\n";
	let loaded_graph = parse_ci_settings_from_str(legacy_graph).unwrap();
	assert_eq!(loaded_graph.rigor, CiRigor::Balanced);
	let migrated_graph = migrate_ci_configuration(legacy_graph).unwrap();
	assert!(!migrated_graph.migrated.contains("rigor"));

	let new_shape = "[ci.model]\nprovider = \"openrouter\"\n";
	let loaded_new = parse_ci_settings_from_str(new_shape).unwrap();
	assert_eq!(loaded_new.rigor, CiRigor::Balanced);
	assert!(loaded_new.deprecation_warnings.is_empty());
}

#[test]
fn migrate_ci_configuration_preserves_inline_subtables_and_handles_inline_and_dotted_ci() {
	// Inline `run_everything` holding new keys next to legacy `unconditional_events`
	// must NOT drop existing values or comments.
	let inline_run_everything = r#"
[ci]
# Keep existing inline run_everything settings
run_everything = { paths = ["Cargo.lock"], after_skips_on_main = 3 } # important comment
unconditional_events = ["schedule"]

[ci.jobs.test]
packages = ["app"]
"#;
	let migrated = migrate_ci_configuration(inline_run_everything).unwrap();
	assert!(migrated.changed);
	assert!(
		migrated
			.migrated
			.contains("# Keep existing inline run_everything settings"),
		"lost leading comment:\n{}",
		migrated.migrated
	);
	assert!(
		migrated.migrated.contains("# important comment"),
		"lost inline trailing comment:\n{}",
		migrated.migrated
	);
	let parsed = parse_ci_settings_from_str(&migrated.migrated).unwrap();
	assert!(parsed.deprecation_warnings.is_empty());
	assert_eq!(parsed.run_everything.paths, vec!["Cargo.lock"]);
	assert_eq!(parsed.run_everything.after_skips_on_main, 3);
	assert_eq!(parsed.run_everything.events, vec!["schedule"]);

	// Inline `ignore` table empty + legacy `ignore_paths` merges cleanly.
	let inline_ignore = "[ci]\n# keep ignore comment\nignore = {}\nignore_paths = [\"docs/**\"]\n";
	let migrated_ignore = migrate_ci_configuration(inline_ignore).unwrap();
	assert!(migrated_ignore.changed);
	assert!(migrated_ignore.migrated.contains("# keep ignore comment"));
	let parsed_ignore = parse_ci_settings_from_str(&migrated_ignore.migrated).unwrap();
	assert!(parsed_ignore.deprecation_warnings.is_empty());
	assert_eq!(parsed_ignore.ignore.paths, vec!["docs/**"]);

	// Inline `ci = { ... }` with legacy keys must NOT claim "already up to date".
	let inline_ci_legacy = "ci = { provider = \"graph\", ai_can_skip = false }\n";
	let inline_err = migrate_ci_configuration(inline_ci_legacy)
		.unwrap_err()
		.to_string();
	assert!(
		inline_err.contains("inline `ci = { ... }`"),
		"expected inline ci error, got: {inline_err}"
	);

	// Inline `ci = { ... }` with NO legacy keys is a no-op.
	let inline_ci_clean = "ci = { default = \"run\", rigor = \"strict\" }\n";
	let clean_migration = migrate_ci_configuration(inline_ci_clean).unwrap();
	assert!(!clean_migration.changed);

	// Dotted `ci.provider = "graph"` migrates cleanly.
	let dotted_graph = "ci.provider = \"graph\"\n";
	let migrated_dotted = migrate_ci_configuration(dotted_graph).unwrap();
	assert!(migrated_dotted.changed);
	let parsed_dotted = parse_ci_settings_from_str(&migrated_dotted.migrated).unwrap();
	assert!(parsed_dotted.deprecation_warnings.is_empty());
	assert_eq!(parsed_dotted.model, CiModel::Off);

	// Dotted `ci.provider = "openrouter"` expands cleanly into standard tables + `rigor = "strict"`.
	let dotted_ai = "ci.provider = \"openrouter\"\nci.model = \"deepseek/deepseek-v4.1-flash\"\n";
	let migrated_dotted_ai = migrate_ci_configuration(dotted_ai).unwrap();
	assert!(migrated_dotted_ai.changed);
	let parsed_dotted_ai = parse_ci_settings_from_str(&migrated_dotted_ai.migrated).unwrap();
	assert!(parsed_dotted_ai.deprecation_warnings.is_empty());
	assert_eq!(parsed_dotted_ai.rigor, CiRigor::Strict);
	assert_eq!(
		parsed_dotted_ai.model,
		CiModel::Provider(CiModelProvider {
			provider: "openrouter".to_string(),
			name: Some("deepseek/deepseek-v4.1-flash".to_string()),
			api_key_env: None,
			url: None,
		})
	);
}

#[test]
fn load_ci_settings_rejects_contradictory_feature_selections() {
	let all_features_and_features = config_dir(
		"[ci.jobs.nightly]\npackages = [{ name = \"leptoskit\", all_features = true, features = [\"nightly\"] }]\n",
	);
	let error = load_ci_settings(all_features_and_features.path()).unwrap_err();

	assert!(
		error.to_string().contains(
			"job `nightly` package `leptoskit` sets `all_features = true` together with `features` or `default_features`"
		),
		"unexpected error: {error}"
	);

	let all_features_and_defaults = config_dir(
		"[ci.jobs.nightly]\npackages = [{ name = \"leptoskit\", all_features = true, default_features = true }]\n",
	);
	let error = load_ci_settings(all_features_and_defaults.path()).unwrap_err();

	assert!(
		error.to_string().contains(
			"job `nightly` package `leptoskit` sets `all_features = true` together with `features` or `default_features`"
		),
		"unexpected error: {error}"
	);

	let glob_with_features = config_dir(
		"[ci.jobs.nightly]\npackages = [{ name = \"leptoskit_plugin_*\", features = [\"nightly\"] }]\n",
	);
	let error = load_ci_settings(glob_with_features.path()).unwrap_err();

	assert!(
		error.to_string().contains(
			"job `nightly` package `leptoskit_plugin_*` combines a glob with a feature selection"
		),
		"unexpected error: {error}"
	);

	let unknown_table_field =
		config_dir("[ci.jobs.nightly]\npackages = [{ name = \"leptoskit\", extra = true }]\n");
	let error = load_ci_settings(unknown_table_field.path()).unwrap_err();

	assert!(
		error.to_string().contains("unknown field"),
		"unexpected error: {error}"
	);

	let wrong_entry_type = config_dir("[ci.jobs.nightly]\npackages = [1]\n");
	let error = load_ci_settings(wrong_entry_type.path()).unwrap_err();

	assert!(
		error
			.to_string()
			.contains("a package name string or a feature-selection table"),
		"unexpected error: {error}"
	);
}
