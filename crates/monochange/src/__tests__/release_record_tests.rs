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
		cohort: None,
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

fn run_git_cmd(root: &Path, args: &[&str]) -> String {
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
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn init_test_repo() -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	run_git_cmd(tempdir.path(), &["init", "--initial-branch", "main"]);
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
	let tree = run_git_cmd(root, &["write-tree"]);
	let parent = std::process::Command::new("git")
		.current_dir(root)
		.args(["rev-parse", "--verify", "HEAD"])
		.output()
		.ok()
		.filter(|output| output.status.success())
		.map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());

	let mut cmd = std::process::Command::new("git");
	cmd.current_dir(root)
		.env("GIT_AUTHOR_NAME", "monochange-tests")
		.env("GIT_AUTHOR_EMAIL", "monochange-tests@example.com")
		.env("GIT_AUTHOR_DATE", "2026-12-21T00:00:00Z")
		.env("GIT_COMMITTER_NAME", "monochange-tests")
		.env("GIT_COMMITTER_EMAIL", "monochange-tests@example.com")
		.env("GIT_COMMITTER_DATE", "2026-12-21T00:00:00Z")
		.arg("commit-tree")
		.arg(&tree);
	if let Some(parent_sha) = parent {
		cmd.arg("-p").arg(parent_sha);
	}
	let output = cmd
		.args(["-m", message])
		.output()
		.unwrap_or_else(|error| panic!("git commit-tree: {error}"));
	assert!(
		output.status.success(),
		"git commit-tree failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let commit = String::from_utf8_lossy(&output.stdout).trim().to_string();
	run_git_cmd(root, &["update-ref", "HEAD", &commit]);
	commit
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
async fn newest_release_record_follows_any_cohort_and_rejects_mixed_commits() {
	let tempdir = init_test_repo();
	let root = tempdir.path();
	let write = |directory: &str, package: &str, cohort: Option<&str>| {
		let record = sample_cohort_record(package, "1.0.0", cohort);
		write_record_file(
			root,
			directory,
			&serde_json::to_string_pretty(&record).unwrap(),
		);
	};

	write("default", "cli", None);
	let default_commit = commit_all(root, "chore(release): default");
	let newest = discover_newest_release_record(root, "HEAD").await.unwrap();
	assert_eq!(newest.record_commit, default_commit);
	assert_eq!(newest.record.cohort, None);

	write("backend", "api", Some("backend"));
	let backend_commit = commit_all(root, "chore(release): backend");
	let newest = discover_newest_release_record(root, "HEAD").await.unwrap();
	assert_eq!(newest.record_commit, backend_commit);
	assert_eq!(newest.record.cohort.as_deref(), Some("backend"));

	let report =
		render_release_tag_report_for_discovery(root, newest, OutputFormat::Json, false, true)
			.await
			.unwrap();
	let report: serde_json::Value = serde_json::from_str(&report).unwrap();
	assert_eq!(report["cohort"], "backend");
	let rendered = render_release_record_discovery(root, "HEAD", OutputFormat::Json)
		.await
		.unwrap();
	let rendered: serde_json::Value = serde_json::from_str(&rendered).unwrap();
	assert_eq!(rendered["record"]["cohort"], "backend");

	// Interleaved paths must not make one repeated cohort look like several.
	write("mixed-a", "api", Some("backend"));
	write("mixed-b", "web", Some("frontend"));
	write("mixed-c", "worker", Some("backend"));
	commit_all(root, "chore(release): mixed");
	let mixed = discover_newest_release_record(root, "HEAD")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		mixed.contains("release records for more than one cohort"),
		"{mixed}"
	);

	write("shared-a", "api", Some("backend"));
	write("shared-b", "cli", None);
	let shared_commit = commit_all(root, "chore(release): shared");
	let shared = discover_newest_release_record(root, "HEAD").await.unwrap();
	assert_eq!(shared.record_commit, shared_commit);
	assert_eq!(shared.record.cohort, None);

	write("twice-a", "api", Some("backend"));
	write("twice-b", "worker", Some("backend"));
	commit_all(root, "chore(release): twice");
	let twice = discover_newest_release_record(root, "HEAD")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		twice.contains("multiple release records matching cohort `backend`"),
		"{twice}"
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

#[tokio::test]
async fn coalesced_synced_multi_record_commit_resolves_deterministically_and_rejects_conflicts() {
	let tempdir = init_test_repo();
	let root = tempdir.path();

	let synced_record =
		|target_id: &str, version: &str, cohort: Option<&str>, synced_from: &str| {
			let mut record = sample_cohort_record(target_id, version, cohort);
			if cohort.is_none() {
				record.record.schema_version = "0.12".to_string();
			}
			record.record.synced_from_commit = Some(synced_from.to_string());
			record
		};

	// 1. Coalesced sync commit with two default v0.12 records and distinct
	// `synced_from_commit` SHAs preserves pre-L2 first git-path selection.
	let default_first = synced_record(
		"sdk",
		"1.2.3",
		None,
		"1111111111111111111111111111111111111111",
	);
	let default_second = synced_record(
		"sdk",
		"1.2.4",
		None,
		"2222222222222222222222222222222222222222",
	);
	write_record_file(
		root,
		"aaa-sync-123",
		&serde_json::to_string_pretty(&default_first).unwrap(),
	);
	write_record_file(
		root,
		"bbb-sync-124",
		&serde_json::to_string_pretty(&default_second).unwrap(),
	);
	let default_sync_commit = commit_all(root, "chore(release): sync default releases");

	let legacy_default = discover_release_record(root, "HEAD").await.unwrap();
	assert_eq!(legacy_default.record_commit, default_sync_commit);
	assert_eq!(legacy_default.record.version.as_deref(), Some("1.2.3"));
	assert_eq!(
		legacy_default.record.synced_from_commit.as_deref(),
		Some("1111111111111111111111111111111111111111")
	);

	// 2. Coalesced sync commit with 3 named-cohort records alongside default
	// synced records resolves deterministically in cohort scope.
	let backend_one = synced_record(
		"api",
		"2.1.0",
		Some("backend"),
		"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
	);
	let backend_two = synced_record(
		"api",
		"2.2.0",
		Some("backend"),
		"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
	);
	let backend_three = synced_record(
		"api",
		"2.3.0",
		Some("backend"),
		"cccccccccccccccccccccccccccccccccccccccc",
	);
	let default_three = synced_record(
		"sdk",
		"1.2.5",
		None,
		"3333333333333333333333333333333333333333",
	);
	let default_four = synced_record(
		"sdk",
		"1.2.6",
		None,
		"4444444444444444444444444444444444444444",
	);
	write_record_file(
		root,
		"001-backend-210",
		&serde_json::to_string_pretty(&backend_one).unwrap(),
	);
	write_record_file(
		root,
		"002-backend-220",
		&serde_json::to_string_pretty(&backend_two).unwrap(),
	);
	write_record_file(
		root,
		"003-backend-230",
		&serde_json::to_string_pretty(&backend_three).unwrap(),
	);
	write_record_file(
		root,
		"004-default-125",
		&serde_json::to_string_pretty(&default_three).unwrap(),
	);
	write_record_file(
		root,
		"005-default-126",
		&serde_json::to_string_pretty(&default_four).unwrap(),
	);
	let mixed_sync_commit = commit_all(root, "chore(release): sync backend and default releases");

	let backend = CohortSelector::named("backend").unwrap();
	let backend_discovery = discover_release_record_for_cohort(root, "HEAD", &backend)
		.await
		.unwrap();
	assert_eq!(backend_discovery.record_commit, mixed_sync_commit);
	assert_eq!(backend_discovery.record.cohort.as_deref(), Some("backend"));
	assert_eq!(
		backend_discovery.record.record.version.as_deref(),
		Some("2.1.0")
	);

	let default_after_mixed = discover_release_record(root, "HEAD").await.unwrap();
	assert_eq!(default_after_mixed.record_commit, mixed_sync_commit);
	assert_eq!(default_after_mixed.record.version.as_deref(), Some("1.2.5"));

	// 3. Duplicate `synced_from_commit` for the same cohort is rejected.
	let dup_sync_a = synced_record(
		"api",
		"2.4.0",
		Some("backend"),
		"dddddddddddddddddddddddddddddddddddddddd",
	);
	let dup_sync_b = synced_record(
		"api",
		"2.4.1",
		Some("backend"),
		"dddddddddddddddddddddddddddddddddddddddd",
	);
	write_record_file(
		root,
		"dup-sync-a",
		&serde_json::to_string_pretty(&dup_sync_a).unwrap(),
	);
	write_record_file(
		root,
		"dup-sync-b",
		&serde_json::to_string_pretty(&dup_sync_b).unwrap(),
	);
	commit_all(root, "chore(release): duplicate synced_from_commit");
	let dup_sync_err = discover_release_record_for_cohort(root, "HEAD", &backend)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		dup_sync_err.contains("multiple release records"),
		"{dup_sync_err}"
	);

	// 4. Mixing one synced record and one non-sync record for the same cohort is rejected.
	let mixed_non_sync = sample_cohort_record("sdk", "1.3.0", None);
	let mixed_synced = synced_record(
		"sdk",
		"1.3.1",
		None,
		"5555555555555555555555555555555555555555",
	);
	write_record_file(
		root,
		"mix-a",
		&serde_json::to_string_pretty(&mixed_non_sync).unwrap(),
	);
	write_record_file(
		root,
		"mix-b",
		&serde_json::to_string_pretty(&mixed_synced).unwrap(),
	);
	commit_all(root, "chore(release): mixed sync and non-sync");
	let mixed_err = discover_release_record(root, "HEAD")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		mixed_err.contains("multiple release records"),
		"{mixed_err}"
	);

	// 5. Blank/whitespace `synced_from_commit` is treated as invalid and rejected.
	let blank_sync = synced_record("sdk", "1.4.0", None, "   ");
	let valid_sync = synced_record(
		"sdk",
		"1.4.1",
		None,
		"6666666666666666666666666666666666666666",
	);
	write_record_file(
		root,
		"blank-a",
		&serde_json::to_string_pretty(&blank_sync).unwrap(),
	);
	write_record_file(
		root,
		"blank-b",
		&serde_json::to_string_pretty(&valid_sync).unwrap(),
	);
	commit_all(root, "chore(release): blank synced_from_commit");
	let blank_err = discover_release_record(root, "HEAD")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		blank_err.contains("multiple release records"),
		"{blank_err}"
	);

	// 6. Future schema_version in the same commit is still rejected even when
	// valid coalesced synced records are present.
	let ok_sync_1 = synced_record(
		"sdk",
		"1.5.0",
		None,
		"7777777777777777777777777777777777777777",
	);
	let ok_sync_2 = synced_record(
		"sdk",
		"1.5.1",
		None,
		"8888888888888888888888888888888888888888",
	);
	let mut future_record = serde_json::to_value(&ok_sync_1).unwrap();
	future_record["schema_version"] = serde_json::json!("99.0");
	write_record_file(
		root,
		"fut-a",
		&serde_json::to_string_pretty(&ok_sync_1).unwrap(),
	);
	write_record_file(
		root,
		"fut-b",
		&serde_json::to_string_pretty(&ok_sync_2).unwrap(),
	);
	write_record_file(
		root,
		"fut-c",
		&serde_json::to_string_pretty(&future_record).unwrap(),
	);
	commit_all(root, "chore(release): coalesced sync with future schema");
	let future_err = discover_release_record(root, "HEAD")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		future_err.contains("unsupported schema_version 99.0"),
		"{future_err}"
	);
}

#[tokio::test]
async fn direct_commit_any_cohort_preserves_metadata_skips_ancestors_and_rejects_ambiguous_commits()
{
	let tempdir = init_test_repo();
	let root = tempdir.path();

	// Commit with no release record returns Ok(None).
	fs::write(root.join("README.md"), "hello\n").unwrap();
	let plain_commit = commit_all(root, "chore: initial");
	assert!(
		discover_release_record_at_commit_any_cohort(root, "plain", &plain_commit)
			.await
			.unwrap()
			.is_none()
	);

	// Legacy default release commit.
	let default_record = sample_cohort_record("cli", "1.0.0", None);
	write_record_file(
		root,
		"default-100",
		&serde_json::to_string_pretty(&default_record).unwrap(),
	);
	let default_commit = commit_all(root, "chore(release): default 1.0.0");
	let discovered_default =
		discover_release_record_at_commit_any_cohort(root, "v1.0.0", &default_commit)
			.await
			.unwrap()
			.expect("expected default record at commit");
	assert_eq!(discovered_default.record_commit, default_commit);
	assert_eq!(discovered_default.distance, 0);
	assert_eq!(discovered_default.record.cohort, None);
	assert!(discovered_default.record.handoff_changesets.is_empty());

	// Named cohort release commit with handoff_changesets.
	let mut backend_record = sample_cohort_record("api", "2.0.0", Some("backend"));
	backend_record.handoff_changesets = vec![".changeset/handoff-sdk.md".to_string()];
	write_record_file(
		root,
		"backend-200",
		&serde_json::to_string_pretty(&backend_record).unwrap(),
	);
	let backend_commit = commit_all(root, "chore(release): backend 2.0.0");
	let discovered_backend =
		discover_release_record_at_commit_any_cohort(root, "backend/v2.0.0", &backend_commit)
			.await
			.unwrap()
			.expect("expected backend record at commit");
	assert_eq!(discovered_backend.record_commit, backend_commit);
	assert_eq!(discovered_backend.distance, 0);
	assert_eq!(discovered_backend.record.cohort.as_deref(), Some("backend"));
	assert_eq!(
		discovered_backend.record.handoff_changesets,
		vec![".changeset/handoff-sdk.md".to_string()]
	);

	// Follow-up commit without its own release record must not fall back to the ancestor.
	fs::write(root.join("README.md"), "follow-up\n").unwrap();
	let followup_commit = commit_all(root, "docs: follow-up");
	assert!(
		discover_release_record_at_commit_any_cohort(root, "followup", &followup_commit)
			.await
			.unwrap()
			.is_none()
	);

	// Malformed JSON alone returns Ok(None).
	write_record_file(root, "broken-only", "{ not valid json");
	let broken_commit = commit_all(root, "chore: broken record");
	assert!(
		discover_release_record_at_commit_any_cohort(root, "broken", &broken_commit)
			.await
			.unwrap()
			.is_none()
	);

	// Ambiguous commit with both default and named non-sync records must error
	// instead of silently choosing default over backend, while per-cohort and
	// newest-record lookups preserve their existing semantics.
	let mixed_default = sample_cohort_record("cli", "1.1.0", None);
	let mixed_backend = sample_cohort_record("api", "2.1.0", Some("backend"));
	write_record_file(
		root,
		"mixed-default",
		&serde_json::to_string_pretty(&mixed_default).unwrap(),
	);
	write_record_file(
		root,
		"mixed-backend",
		&serde_json::to_string_pretty(&mixed_backend).unwrap(),
	);
	let mixed_commit = commit_all(root, "chore(release): default and backend");
	let mixed_err = discover_release_record_at_commit_any_cohort(root, "mixed", &mixed_commit)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		mixed_err.contains("release records for more than one cohort"),
		"{mixed_err}"
	);
	assert!(
		mixed_err.contains(".monochange/releases/mixed-backend/release.json")
			&& mixed_err.contains(".monochange/releases/mixed-default/release.json"),
		"{mixed_err}"
	);

	let backend = CohortSelector::named("backend").unwrap();
	assert_eq!(
		discover_release_record_at_commit(root, "mixed", &mixed_commit, &CohortSelector::Default)
			.await
			.unwrap()
			.expect("explicit default lookup")
			.record
			.record
			.version
			.as_deref(),
		Some("1.1.0")
	);
	assert_eq!(
		discover_release_record_at_commit(root, "mixed", &mixed_commit, &backend)
			.await
			.unwrap()
			.expect("explicit backend lookup")
			.record
			.record
			.version
			.as_deref(),
		Some("2.1.0")
	);

	// Duplicate non-sync records for the same cohort fail clearly.
	let dup_a = sample_cohort_record("api", "2.2.0", Some("backend"));
	let dup_b = sample_cohort_record("worker", "2.3.0", Some("backend"));
	write_record_file(
		root,
		"dup-a",
		&serde_json::to_string_pretty(&dup_a).unwrap(),
	);
	write_record_file(
		root,
		"dup-b",
		&serde_json::to_string_pretty(&dup_b).unwrap(),
	);
	let dup_commit = commit_all(root, "chore(release): duplicate backend");
	let dup_err = discover_release_record_at_commit_any_cohort(root, "dup", &dup_commit)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		dup_err.contains("multiple release records matching cohort `backend`"),
		"{dup_err}"
	);

	// Coalesced synced commit spanning default and named cohorts resolves cleanly
	// so unsynced discovery can skip it as a sync commit.
	let mut sync_default = sample_cohort_record("cli", "1.2.0", None);
	sync_default.record.synced_from_commit = Some(default_commit.clone());
	let mut sync_backend = sample_cohort_record("api", "2.4.0", Some("backend"));
	sync_backend.record.synced_from_commit = Some(backend_commit.clone());
	write_record_file(
		root,
		"sync-default",
		&serde_json::to_string_pretty(&sync_default).unwrap(),
	);
	write_record_file(
		root,
		"sync-backend",
		&serde_json::to_string_pretty(&sync_backend).unwrap(),
	);
	let coalesced_sync_commit = commit_all(root, "chore(release): coalesced sync");
	let discovered_sync =
		discover_release_record_at_commit_any_cohort(root, "sync", &coalesced_sync_commit)
			.await
			.unwrap()
			.expect("expected coalesced sync record");
	assert!(discovered_sync.record.record.synced_from_commit.is_some());

	// Future schema version errors immediately.
	let mut future_value = serde_json::to_value(&default_record).unwrap();
	future_value["schema_version"] = serde_json::json!("99.0");
	write_record_file(
		root,
		"future-any",
		&serde_json::to_string_pretty(&future_value).unwrap(),
	);
	let future_commit = commit_all(root, "chore(release): future");
	let future_err = discover_release_record_at_commit_any_cohort(root, "future", &future_commit)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		future_err.contains("unsupported schema_version 99.0"),
		"{future_err}"
	);
}
