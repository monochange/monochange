use std::fs;

use super::*;

#[test]
fn release_record_migration_reports_end_with_the_migration_outcome() {
	let record = |path: &str, status: ReleaseRecordMigrationStatus| {
		ReleaseRecordMigrationEntry {
			path: path.to_string(),
			status,
			from_schema_version: "1".to_string(),
			to_schema_version: "2".to_string(),
		}
	};
	let mut report = ReleaseRecordMigrationReport {
		dry_run: true,
		current_schema_version: "2".to_string(),
		scanned: 2,
		migrated: 1,
		unchanged: 1,
		records: vec![
			record(
				".monochange/releases/a/release.json",
				ReleaseRecordMigrationStatus::WouldMigrate,
			),
			record(
				".monochange/releases/b/release.json",
				ReleaseRecordMigrationStatus::Current,
			),
		],
	};
	insta::assert_snapshot!(
		"release_record_migration_dry_run",
		text_release_record_migration_report(&report)
	);

	report.dry_run = false;
	report.records[0].status = ReleaseRecordMigrationStatus::Migrated;
	assert!(
		text_release_record_migration_report(&report)
			.lines()
			.last()
			.unwrap_or_default()
			.starts_with("✔ Migrated 1 of 2 release records to schema 2")
	);

	report.migrated = 0;
	report.records.clear();
	assert_eq!(
		text_release_record_migration_report(&report),
		"✔ Release records already use schema 2 · 2 release records checked"
	);
}

#[test]
fn migrate_ci_config_prints_dry_run_diff_and_rewrites_in_place_preserving_comments() {
	let dir = tempfile::tempdir().unwrap();
	let root = dir.path();

	// Missing monochange.toml returns a configuration error.
	assert!(
		migrate_ci_config(root, true)
			.unwrap_err()
			.to_string()
			.contains("no monochange.toml found")
	);

	let legacy = r#"# Workspace settings
[defaults]
package_type = "cargo"

# Gatekeeper settings
[ci]
provider = "openrouter" # remote model
model = "deepseek/deepseek-v4.1-flash"
ai_can_skip = false
max_skips_on_main = 3
ignore_paths = ["**/*.md"]

# Keep job comment
[ci.jobs.unit]
packages = ["app"]
"#;
	fs::write(root.join("monochange.toml"), legacy).unwrap();

	let dry_run = migrate_ci_config(root, true).unwrap();
	assert!(dry_run.changed);
	assert!(dry_run.dry_run);
	let diff = dry_run.diff.as_deref().unwrap();
	assert!(diff.contains("--- a/monochange.toml"));
	assert!(diff.contains("+++ b/monochange.toml"));
	assert!(diff.contains("-ai_can_skip = false"));
	assert!(diff.contains("+rigor = \"strict\""));
	assert!(diff.contains("+[ci.model]"));
	assert!(diff.contains("+[ci.run_everything]"));
	assert!(diff.contains("+[ci.ignore]"));
	assert_eq!(
		fs::read_to_string(root.join("monochange.toml")).unwrap(),
		legacy
	);

	let dry_text = render_ci_config_migration_report(&dry_run, OutputFormat::Text).unwrap();
	assert!(dry_text.contains("Would migrate"));
	assert!(dry_text.contains("Diff"));
	assert!(dry_text.contains("--- a/monochange.toml"));

	let json_out = render_ci_config_migration_report(&dry_run, OutputFormat::Json).unwrap();
	assert!(json_out.contains("\"changed\": true"));

	let applied = migrate_ci_config(root, false).unwrap();
	assert!(applied.changed);
	let applied_text = render_ci_config_migration_report(&applied, OutputFormat::Text).unwrap();
	assert!(applied_text.contains("Migrated"));

	let rewritten = fs::read_to_string(root.join("monochange.toml")).unwrap();
	assert!(rewritten.contains("# Workspace settings"));
	assert!(rewritten.contains("# Gatekeeper settings"));
	assert!(rewritten.contains("# remote model"));
	assert!(rewritten.contains("# Keep job comment"));
	assert!(rewritten.contains("[ci.model]"));
	assert!(rewritten.contains("[ci.run_everything]"));
	assert!(rewritten.contains("[ci.ignore]"));

	let settings = monochange_config::load_ci_settings(root).unwrap();
	assert!(settings.deprecation_warnings.is_empty());

	// Second run is a no-op.
	let noop = migrate_ci_config(root, false).unwrap();
	assert!(!noop.changed);
	let noop_text = render_ci_config_migration_report(&noop, OutputFormat::Text).unwrap();
	assert!(noop_text.contains("already up to date"));
}
