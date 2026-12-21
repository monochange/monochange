#![allow(clippy::disallowed_methods)]
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use monochange_core::FloatingTagFormat;
use monochange_core::ReleaseOwnerKind;
use monochange_core::ReleaseRecord;
use monochange_core::ReleaseRecordDiscovery;
use monochange_core::ReleaseRecordTarget;
use monochange_core::VersionFormat;
use tempfile::TempDir;

use super::*;
use crate::git_support;

fn sample_tag_report(status: &str, operations: &[ReleaseTagOperation]) -> ReleaseTagReport {
	ReleaseTagReport {
		from: "HEAD".to_string(),
		resolved_from_commit: "def5678901234".to_string(),
		record_commit: "abc1234567890".to_string(),
		distance: 1,
		push: status != "dry_run",
		dry_run: status == "dry_run",
		tag_results: operations
			.iter()
			.enumerate()
			.map(|(index, operation)| {
				ReleaseTagResult {
					tag_name: format!("v1.{index}.0"),
					target_commit: "abc1234567890".to_string(),
					existing_commit: match operation {
						ReleaseTagOperation::AlreadyUpToDate => Some("abc1234567890".to_string()),
						ReleaseTagOperation::Created if index > 0 => {
							Some("0123456789abc".to_string())
						}

						_ => None,
					},

					operation: *operation,
					floating_results: if index == 0 {
						vec![
							ReleaseFloatingTagResult {
								tag_name: "v1".to_string(),
								previous_commit: Some("0123456789abc".to_string()),
							},
							ReleaseFloatingTagResult {
								tag_name: "v1.0".to_string(),
								previous_commit: None,
							},
						]
					} else {
						Vec::new()
					},
				}
			})
			.collect(),
		tags: BTreeMap::new(),
		status: status.to_string(),
	}
}

#[test]
fn release_tag_reports_end_with_what_happened_to_the_tags() {
	insta::assert_snapshot!(
		"release_tag_report_dry_run",
		text_release_tag_report(&sample_tag_report(
			"dry_run",
			&[ReleaseTagOperation::Planned]
		))
	);
	insta::assert_snapshot!(
		"release_tag_report_completed",
		text_release_tag_report(&sample_tag_report(
			"completed",
			&[
				ReleaseTagOperation::Created,
				ReleaseTagOperation::AlreadyUpToDate,
				ReleaseTagOperation::Created,
			]
		))
	);
	assert!(
		text_release_tag_report(&sample_tag_report(
			"already_up_to_date",
			&[ReleaseTagOperation::AlreadyUpToDate]
		))
		.lines()
		.last()
		.unwrap_or_default()
		.starts_with("✔ Release tags are already up to date · push enabled")
	);
	let none = text_release_tag_report(&sample_tag_report("no_tags_declared", &[]));
	assert!(
		none.lines()
			.last()
			.unwrap_or_default()
			.starts_with("• The release record declares no tags"),
		"{none}"
	);
	assert!(!none.contains("Tags ("), "{none}");
}

fn run_git_cmd(root: &Path, args: &[&str]) {
	let output = std::process::Command::new("git")
		.current_dir(root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
}

fn init_test_repo() -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	run_git_cmd(root, &["init", "--initial-branch", "main"]);
	run_git_cmd(root, &["config", "user.name", "monochange-tests"]);
	run_git_cmd(
		root,
		&["config", "user.email", "monochange-tests@example.com"],
	);
	run_git_cmd(root, &["config", "commit.gpgsign", "false"]);
	tempdir
}

fn sample_cohort_record(
	target_id: &str,
	version: &str,
	cohort: Option<&str>,
) -> CohortReleaseRecord {
	let mut wrapped = CohortReleaseRecord::from(ReleaseRecord {
		schema_version: monochange_core::RELEASE_RECORD_SCHEMA_VERSION.to_string(),
		kind: monochange_core::RELEASE_RECORD_KIND.to_string(),
		created_at: "2026-12-21T00:00:00Z".to_string(),
		command: "release".to_string(),
		version: Some(version.to_string()),
		versions: BTreeMap::from([(target_id.to_string(), version.to_string())]),
		release_targets: vec![ReleaseRecordTarget {
			id: target_id.to_string(),
			kind: ReleaseOwnerKind::Package,
			version: version.to_string(),
			version_format: VersionFormat::Primary,
			tag: true,
			release: true,
			tag_name: format!("v{version}"),
			rendered_title: String::new(),
			rendered_changelog_title: String::new(),
			members: Vec::new(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec![target_id.to_string()],
		changed_files: Vec::new(),
		package_publications: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		changesets: Vec::new(),
		changelogs: Vec::new(),
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		cut_base_commit: None,
		synced_from_commit: None,
		provider: None,
	});
	wrapped.cohort = cohort.map(ToString::to_string);
	wrapped
}

fn write_record_file(root: &Path, dir_name: &str, contents: &str) {
	let path = root
		.join(".monochange/releases")
		.join(dir_name)
		.join("release.json");
	fs::create_dir_all(path.parent().expect("parent")).expect("create release dir");
	fs::write(&path, contents).expect("write release.json");
}

fn commit_all(root: &Path, message: &str) -> String {
	run_git_cmd(root, &["add", "."]);
	run_git_cmd(root, &["commit", "-m", message]);
	let output = std::process::Command::new("git")
		.current_dir(root)
		.args(["rev-parse", "HEAD"])
		.output()
		.expect("git rev-parse");
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[tokio::test]
async fn multi_record_commit_selects_matching_cohort_and_rejects_ambiguous_matches() {
	let tempdir = init_test_repo();
	let root = tempdir.path();

	// Place the backend record alphabetically before the default record to prove
	// discovery reads every record in the commit instead of taking only the first.
	let mut backend_record = sample_cohort_record("api", "2.0.0", Some("backend"));
	backend_record.handoff_changesets = vec![".changeset/handoff-api.md".to_string()];
	let default_record = sample_cohort_record("cli", "1.0.0", None);
	write_record_file(
		root,
		"aaa-backend",
		&serde_json::to_string_pretty(&backend_record).unwrap(),
	);
	write_record_file(
		root,
		"zzz-default",
		&serde_json::to_string_pretty(&default_record).unwrap(),
	);
	let first_commit = commit_all(root, "chore(release): default and backend");

	let default_discovery = discover_release_record(root, "HEAD").await.unwrap();
	assert_eq!(default_discovery.record_commit, first_commit);
	assert_eq!(default_discovery.distance, 0);
	assert_eq!(default_discovery.record.version.as_deref(), Some("1.0.0"));

	let backend = CohortSelector::named("backend").unwrap();
	let backend_discovery = discover_release_record_for_cohort(root, "HEAD", &backend)
		.await
		.unwrap();
	assert_eq!(backend_discovery.record_commit, first_commit);
	assert_eq!(backend_discovery.distance, 0);
	assert_eq!(backend_discovery.record.cohort.as_deref(), Some("backend"));
	assert_eq!(
		backend_discovery.record.handoff_changesets,
		vec![".changeset/handoff-api.md".to_string()]
	);
	assert_eq!(
		backend_discovery.record.record.version.as_deref(),
		Some("2.0.0")
	);

	let at_commit_backend =
		discover_release_record_at_commit(root, "HEAD", &first_commit, &backend)
			.await
			.unwrap()
			.expect("expected backend record at commit");
	assert_eq!(
		at_commit_backend.record.record.version.as_deref(),
		Some("2.0.0")
	);

	// A cohort with no matching record in the commit fails with a cohort-scoped message.
	let frontend = CohortSelector::named("frontend").unwrap();
	let missing_err = discover_release_record_for_cohort(root, "HEAD", &frontend)
		.await
		.unwrap_err();
	assert!(
		missing_err
			.to_string()
			.contains("no monochange release record for cohort `frontend`"),
		"{missing_err}"
	);
	assert!(
		discover_release_record_at_commit(root, "HEAD", &first_commit, &frontend)
			.await
			.unwrap()
			.is_none()
	);

	// A newer commit containing only a frontend record must not mask earlier
	// default/backend records when walking first-parent ancestry.
	let frontend_record = sample_cohort_record("web", "3.0.0", Some("frontend"));
	write_record_file(
		root,
		"ccc-frontend",
		&serde_json::to_string_pretty(&frontend_record).unwrap(),
	);
	let second_commit = commit_all(root, "chore(release): frontend");

	let walked_default = discover_release_record(root, "HEAD").await.unwrap();
	assert_eq!(walked_default.record_commit, first_commit);
	assert_eq!(walked_default.distance, 1);
	assert_eq!(walked_default.record.version.as_deref(), Some("1.0.0"));

	let walked_backend = discover_release_record_for_cohort(root, "HEAD", &backend)
		.await
		.unwrap();
	assert_eq!(walked_backend.record_commit, first_commit);
	assert_eq!(walked_backend.distance, 1);

	let head_frontend = discover_release_record_for_cohort(root, "HEAD", &frontend)
		.await
		.unwrap();
	assert_eq!(head_frontend.record_commit, second_commit);
	assert_eq!(head_frontend.distance, 0);

	// A commit with two records matching the same cohort must fail clearly and name both paths.
	let dup_one = sample_cohort_record("api", "2.1.0", Some("backend"));
	let dup_two = sample_cohort_record("worker", "2.2.0", Some("backend"));
	write_record_file(
		root,
		"dup-z",
		&serde_json::to_string_pretty(&dup_two).unwrap(),
	);
	write_record_file(
		root,
		"dup-a",
		&serde_json::to_string_pretty(&dup_one).unwrap(),
	);
	let dup_commit = commit_all(root, "chore(release): duplicate backend records");

	let dup_err = discover_release_record_for_cohort(root, "HEAD", &backend)
		.await
		.unwrap_err()
		.to_string();
	assert!(dup_err.contains("multiple release records"), "{dup_err}");
	assert!(dup_err.contains("cohort `backend`"), "{dup_err}");
	assert!(
		dup_err.contains(
			".monochange/releases/dup-a/release.json, .monochange/releases/dup-z/release.json"
		),
		"{dup_err}"
	);

	let dup_at_commit_err = discover_release_record_at_commit(root, "HEAD", &dup_commit, &backend)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		dup_at_commit_err.contains(".monochange/releases/dup-a/release.json"),
		"{dup_at_commit_err}"
	);
}

#[tokio::test]
async fn multi_record_commit_skips_malformed_json_and_errors_on_future_schema() {
	let tempdir = init_test_repo();
	let root = tempdir.path();

	let valid_record = sample_cohort_record("cli", "1.5.0", None);
	write_record_file(root, "aaa-broken", "{ not valid json");
	write_record_file(
		root,
		"zzz-valid",
		&serde_json::to_string_pretty(&valid_record).unwrap(),
	);
	commit_all(root, "chore(release): valid record alongside broken json");

	let discovered = discover_release_record(root, "HEAD").await.unwrap();
	assert_eq!(discovered.record.version.as_deref(), Some("1.5.0"));

	let mut future_value = serde_json::to_value(&valid_record).unwrap();
	future_value["schema_version"] = serde_json::json!("99.0");
	write_record_file(
		root,
		"future-schema",
		&serde_json::to_string_pretty(&future_value).unwrap(),
	);
	let future_commit = commit_all(root, "chore(release): future schema");

	let future_err = discover_release_record(root, "HEAD")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		future_err.contains("unsupported schema_version 99.0"),
		"{future_err}"
	);

	let future_at_err =
		discover_release_record_at_commit(root, "HEAD", &future_commit, &CohortSelector::Default)
			.await
			.unwrap_err()
			.to_string();
	assert!(
		future_at_err.contains("unsupported schema_version 99.0"),
		"{future_at_err}"
	);
}
