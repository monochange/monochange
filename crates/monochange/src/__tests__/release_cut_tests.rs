#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::process::Command;

use monochange_core::ChangelogFormat;
use monochange_core::CommitMessage;
use monochange_core::ReleaseManifestChangelog;
use monochange_core::ReleaseOwnerKind;
use monochange_core::ReleaseRecord;
use monochange_core::ReleaseRecordTarget;
use monochange_core::VersionFormat;
use monochange_core::VersionSource;
use tempfile::tempdir;

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn collect_unsynced_releases_skips_merged_and_on_disk_synced_records() {
	let repo = init_git_repo();
	let root = repo.path();

	// Create a release branch from main and commit a tagged release record.
	let main_base = git_rev(root, "HEAD");
	run_git(root, &["checkout", "-b", "release/v1.1.0"]);
	let record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&main_base),
		None,
		vec![PathBuf::from(".changeset/feat-a.md")],
		"## 1.1.0\n\n- Added feature A\n",
	);
	write_release_record_and_commit(root, &record, "chore(release): v1.1.0");
	let rel_commit = git_rev(root, "HEAD");
	run_git(root, &["tag", "v1.1.0"]);

	// Switch back to main and advance main so v1.1.0 is unmerged.
	run_git(root, &["checkout", "main"]);
	write_and_commit(root, "src/new.txt", "work", "feat: new work on main");

	let unsynced = collect_unsynced_published_releases(root, &["v1.1.0".to_string()])
		.await
		.unwrap_or_else(|error| panic!("collect unsynced: {error}"));
	assert_eq!(unsynced.len(), 1);
	assert_eq!(unsynced[0].tag_name, "v1.1.0");
	assert_eq!(unsynced[0].commit, rel_commit);

	let consumed = unsynced_consumed_changeset_paths(root, &unsynced);
	assert!(consumed.contains(&PathBuf::from(".changeset/feat-a.md")));

	let versioning =
		latest_unsynced_release_versioning(root, &["v1.1.0".to_string()], &CohortSelector::Default)
			.await
			.unwrap_or_else(|| panic!("expected unsynced release versioning"));
	assert_eq!(versioning.1.as_deref(), Some("1.1.0"));
	assert_eq!(versioning.2, "2026-06-01T00:00:00Z");

	// Once a synced copy of the record is written on disk (semantic_pr sync),
	// the tag is no longer reported as unsynced.
	let mut synced = record.clone();
	synced.synced_from_commit = Some(rel_commit);
	let record_paths = ReleasePaths::from_record(root, &synced);
	std::fs::create_dir_all(
		record_paths
			.absolute
			.parent()
			.unwrap_or_else(|| panic!("parent")),
	)
	.unwrap_or_else(|error| panic!("mkdir: {error}"));
	std::fs::write(
		&record_paths.absolute,
		serde_json::to_string_pretty(&synced).unwrap_or_else(|error| panic!("json: {error}")),
	)
	.unwrap_or_else(|error| panic!("write synced record: {error}"));

	let after_sync = collect_unsynced_published_releases(root, &["v1.1.0".to_string()])
		.await
		.unwrap_or_else(|error| panic!("collect after sync: {error}"));
	assert!(after_sync.is_empty());
}

#[tokio::test]
async fn unsynced_release_versioning_filters_by_cohort() {
	let repo = init_git_repo();
	let root = repo.path();
	let base_commit = git_rev(root, "HEAD");

	// Unsynced default cohort release tag.
	run_git(root, &["checkout", "-b", "release/v1.1.0"]);
	let default_record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		vec![],
		"## 1.1.0\n\n- default\n",
	);
	write_release_record_and_commit(root, &default_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);

	// Unsynced backend cohort release tag (newer than default).
	run_git(root, &["checkout", "main"]);
	run_git(root, &["checkout", "-b", "release/backend/v2.0.0"]);
	let mut backend_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"2.0.0",
			"backend/v2.0.0",
			"2026-06-02T00:00:00Z",
			Some(&base_commit),
			None,
			vec![],
			"## 2.0.0\n\n- backend\n",
		));
	backend_record.cohort = Some("backend".to_string());
	let backend_paths = ReleasePaths::from_record(root, &backend_record.record);
	std::fs::create_dir_all(
		backend_paths
			.absolute
			.parent()
			.unwrap_or_else(|| panic!("parent")),
	)
	.unwrap_or_else(|error| panic!("mkdir: {error}"));
	let backend_json = serde_json::to_string_pretty(&backend_record)
		.unwrap_or_else(|error| panic!("serialize backend record: {error}"));
	std::fs::write(&backend_paths.absolute, format!("{backend_json}\n"))
		.unwrap_or_else(|error| panic!("write backend record: {error}"));
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): backend v2.0.0"]);
	run_git(root, &["tag", "backend/v2.0.0"]);

	run_git(root, &["checkout", "main"]);
	write_and_commit(root, "src/new.txt", "work", "feat: new work on main");

	let tags = vec!["v1.1.0".to_string(), "backend/v2.0.0".to_string()];
	let backend = CohortSelector::named("backend").unwrap();
	let frontend = CohortSelector::named("frontend").unwrap();

	let default_versioning =
		latest_unsynced_release_versioning(root, &tags, &CohortSelector::Default)
			.await
			.expect("expected default unsynced versioning");
	assert_eq!(default_versioning.0, None);
	assert_eq!(default_versioning.1.as_deref(), Some("1.1.0"));
	assert_eq!(default_versioning.2, "2026-06-01T00:00:00Z");

	let backend_versioning = latest_unsynced_release_versioning(root, &tags, &backend)
		.await
		.expect("expected backend unsynced versioning");
	assert_eq!(backend_versioning.0, None);
	assert_eq!(backend_versioning.1.as_deref(), Some("2.0.0"));
	assert_eq!(backend_versioning.2, "2026-06-02T00:00:00Z");

	assert!(
		latest_unsynced_release_versioning(root, &tags, &frontend)
			.await
			.is_none()
	);
}

#[test]
fn carry_forward_unsynced_changelogs_preserves_order_and_deduplicates_versions() {
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = dir.path();
	std::fs::write(
		root.join("CHANGELOG.md"),
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
	)
	.unwrap_or_else(|error| panic!("write changelog: {error}"));

	let unsynced = vec![PublishedReleaseRecord {
		tag_name: "v1.1.0".to_string(),
		commit: "abc1234567890".to_string(),
		record_path: PathBuf::from(".monochange/releases/a/release.json"),
		record: sample_release_record(
			"1.1.0",
			"v1.1.0",
			"2026-06-01T00:00:00Z",
			None,
			None,
			Vec::new(),
			"## 1.1.0\n\n- Unsynced release\n",
		),
		cohort: None,
		handoff_changesets: Vec::new(),
	}];
	let new_section = "## 1.2.0\n\n- New release\n".to_string();
	let changelog_path = root.join("CHANGELOG.md");
	let changelog_updates = vec![monochange_changelog::ChangelogUpdate {
		owner_id: "core".to_string(),
		owner_kind: ReleaseOwnerKind::Package,
		output: "default".to_string(),
		stream: "default".to_string(),
		format: ChangelogFormat::Monochange,
		file: monochange_changelog::FileUpdate {
			path: changelog_path.clone(),
			content: format!("# Changelog\n\n{new_section}\n## 1.0.0\n\n- Initial\n").into_bytes(),
		},
		notes: monochange_core::ReleaseNotesDocument {
			title: "1.2.0".to_string(),
			summary: Vec::new(),
			sections: Vec::new(),
		},
		rendered: new_section,
	}];
	let mut file_updates = vec![FileUpdate {
		path: changelog_path.clone(),
		content: changelog_updates[0].file.content.clone(),
	}];

	carry_forward_unsynced_changelogs(root, &unsynced, &changelog_updates, &mut file_updates)
		.unwrap_or_else(|error| panic!("carry forward: {error}"));

	let text = String::from_utf8(file_updates[0].content.clone())
		.unwrap_or_else(|error| panic!("utf8: {error}"));
	let idx_120 = text
		.find("## 1.2.0")
		.unwrap_or_else(|| panic!("missing 1.2.0 in {text}"));
	let idx_110 = text
		.find("## 1.1.0")
		.unwrap_or_else(|| panic!("missing 1.1.0 in {text}"));
	let idx_100 = text
		.find("## 1.0.0")
		.unwrap_or_else(|| panic!("missing 1.0.0 in {text}"));
	assert!(
		idx_120 < idx_110 && idx_110 < idx_100,
		"unexpected order: {text}"
	);
}

#[test]
fn repository_relative_path_accepts_compatible_relative_and_absolute_layouts() {
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = dir.path();

	std::fs::create_dir_all(root.join("docs"))
		.unwrap_or_else(|error| panic!("create docs: {error}"));
	std::fs::write(root.join("docs/CHANGELOG.md"), "# Changelog\n")
		.unwrap_or_else(|error| panic!("write changelog: {error}"));

	assert_eq!(
		repository_relative_path(root, Path::new("docs/CHANGELOG.md"), "read")
			.unwrap_or_else(|error| panic!("relative path: {error}")),
		PathBuf::from("docs/CHANGELOG.md")
	);
	assert_eq!(
		repository_relative_path(root, &root.join("docs/CHANGELOG.md"), "read")
			.unwrap_or_else(|error| panic!("absolute path: {error}")),
		PathBuf::from("docs/CHANGELOG.md")
	);
	assert_eq!(
		repository_relative_path(root, Path::new("docs/new/CHANGELOG.md"), "write")
			.unwrap_or_else(|error| panic!("missing path: {error}")),
		PathBuf::from("docs/new/CHANGELOG.md")
	);
}

#[test]
fn repository_relative_path_rejects_paths_outside_repository() {
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let outside = tempdir().unwrap_or_else(|error| panic!("outside: {error}"));
	let root = dir.path();

	for path in [
		PathBuf::from("../outside.md"),
		PathBuf::from("nested/../../outside.md"),
		outside.path().join("outside.md"),
		PathBuf::new(),
	] {
		let error = repository_relative_path(root, &path, "write")
			.err()
			.unwrap_or_else(|| panic!("expected `{}` to be rejected", path.display()));
		assert!(
			error.to_string().contains("outside repository root"),
			"unexpected error for {}: {error}",
			path.display()
		);
	}
}

#[cfg(unix)]
#[test]
fn repository_relative_path_confines_symbolic_links_to_repository() {
	use std::os::unix::fs::symlink;

	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let outside = tempdir().unwrap_or_else(|error| panic!("outside: {error}"));
	let root = dir.path();
	std::fs::create_dir_all(root.join("real"))
		.unwrap_or_else(|error| panic!("create real: {error}"));
	std::fs::write(root.join("real/CHANGELOG.md"), "# Changelog\n")
		.unwrap_or_else(|error| panic!("write changelog: {error}"));

	symlink(root.join("real"), root.join("inside-link"))
		.unwrap_or_else(|error| panic!("inside symlink: {error}"));
	symlink(outside.path(), root.join("outside-link"))
		.unwrap_or_else(|error| panic!("outside symlink: {error}"));
	symlink(outside.path().join("missing"), root.join("dangling-link"))
		.unwrap_or_else(|error| panic!("dangling symlink: {error}"));

	assert_eq!(
		repository_relative_path(root, Path::new("inside-link/CHANGELOG.md"), "write")
			.unwrap_or_else(|error| panic!("inside symlink should be allowed: {error}")),
		PathBuf::from("inside-link/CHANGELOG.md")
	);

	for path in [
		PathBuf::from("outside-link/CHANGELOG.md"),
		PathBuf::from("dangling-link/CHANGELOG.md"),
	] {
		let error = repository_relative_path(root, &path, "write")
			.err()
			.unwrap_or_else(|| panic!("expected `{}` to be rejected", path.display()));
		assert!(
			error.to_string().contains("outside repository root")
				|| error
					.to_string()
					.contains("does not resolve inside repository root"),
			"unexpected error for {}: {error}",
			path.display()
		);
	}

	// A canonical absolute path still resolves when the repository root is
	// reached through a symbolic link.
	symlink(root, dir.path().join("root-link"))
		.unwrap_or_else(|error| panic!("root symlink: {error}"));
	let canonical_root =
		std::fs::canonicalize(root).unwrap_or_else(|error| panic!("canonicalize: {error}"));
	assert_eq!(
		repository_relative_path(
			&dir.path().join("root-link"),
			&canonical_root.join("real/CHANGELOG.md"),
			"read"
		)
		.unwrap_or_else(|error| panic!("canonical root path: {error}")),
		PathBuf::from("real/CHANGELOG.md")
	);
}

#[test]
fn unsynced_consumed_changeset_paths_ignores_paths_outside_repository() {
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let outside = tempdir().unwrap_or_else(|error| panic!("outside: {error}"));
	let root = dir.path();
	let record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		None,
		vec![
			PathBuf::from(".changeset/inside.md"),
			outside.path().join(".changeset/outside.md"),
			PathBuf::from("../escape.md"),
		],
		"## 1.1.0\n",
	);
	let unsynced = vec![PublishedReleaseRecord {
		tag_name: "v1.1.0".to_string(),
		commit: "abc123".to_string(),
		record_path: PathBuf::from(".monochange/releases/a/release.json"),
		record,
		cohort: None,
		handoff_changesets: Vec::new(),
	}];

	let consumed = unsynced_consumed_changeset_paths(root, &unsynced);
	assert_eq!(
		consumed,
		BTreeSet::from([PathBuf::from(".changeset/inside.md")])
	);
}

#[test]
fn carry_forward_unsynced_changelogs_rejects_unsafe_record_paths() {
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = dir.path();
	let mut record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		None,
		Vec::new(),
		"## 1.1.0\n\n- Unsynced release\n",
	);
	record.changelogs[0].path = PathBuf::from("../CHANGELOG.md");
	let unsynced = vec![PublishedReleaseRecord {
		tag_name: "v1.1.0".to_string(),
		commit: "abc123".to_string(),
		record_path: PathBuf::from(".monochange/releases/a/release.json"),
		record,
		cohort: None,
		handoff_changesets: Vec::new(),
	}];
	let mut file_updates = Vec::new();

	let error = carry_forward_unsynced_changelogs(root, &unsynced, &[], &mut file_updates)
		.err()
		.unwrap_or_else(|| panic!("expected unsafe changelog path to be rejected"));
	assert!(error.to_string().contains("outside repository root"));
	assert!(file_updates.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_validates_all_record_paths_before_mutating() {
	let repo = init_git_repo();
	let root = repo.path();
	let outside = tempdir().unwrap_or_else(|error| panic!("outside: {error}"));
	let outside_file = outside.path().join("keep.txt");
	std::fs::write(&outside_file, "keep").unwrap_or_else(|error| panic!("write outside: {error}"));

	write_and_commit(
		root,
		"monochange.toml",
		sample_monochange_toml(false),
		"chore: add monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add Cargo.toml",
	);
	write_and_commit(
		root,
		".changeset/feat-a.md",
		"---\ncore: minor\n---\nAdded feature A\n",
		"feat: add changeset",
	);
	let cut_base = git_rev(root, "HEAD");

	run_git(root, &["checkout", "-b", "release/v1.1.0"]);
	let record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&cut_base),
		None,
		vec![PathBuf::from(".changeset/feat-a.md"), outside_file.clone()],
		"## 1.1.0\n\n- Added feature A\n",
	);
	write_release_record_and_commit(root, &record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);
	run_git(root, &["checkout", "main"]);

	let config = monochange_config::load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load config: {error}"));
	let error = execute_sync_release(root, &config, None, Some(SyncMode::BookkeepingOnly), false)
		.await
		.err()
		.unwrap_or_else(|| panic!("expected unsafe record path to be rejected"));
	assert!(error.to_string().contains("outside repository root"));

	// Validation happens before any removal or record write.
	assert!(root.join(".changeset/feat-a.md").is_file());
	assert!(outside_file.is_file());
	assert!(!ReleasePaths::from_record(root, &record).absolute.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn commit_sync_release_local_rejects_changed_paths_outside_repository() {
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let outside = tempdir().unwrap_or_else(|error| panic!("outside: {error}"));
	let root = dir.path();
	let report = SyncReleaseReport {
		mode: SyncMode::BookkeepingOnly,
		status: "completed".to_string(),
		dry_run: false,
		cut_id: Some("v1.1.0".to_string()),
		synced_tags: vec!["v1.1.0".to_string()],
		synced_commits: vec!["abc123".to_string()],
		deleted_changesets: Vec::new(),
		updated_changelogs: Vec::new(),
		synced_record_paths: Vec::new(),
		updated_manifests: Vec::new(),
		changed_files: vec![outside.path().join("CHANGELOG.md")],
		..SyncReleaseReport::default()
	};

	let error = commit_sync_release_local(
		root,
		&report,
		&CommitMessage {
			subject: "chore(release): sync v1.1.0".to_string(),
			body: None,
		},
		false,
		false,
	)
	.await
	.err()
	.unwrap_or_else(|| panic!("expected outside changed path to be rejected"));
	assert!(error.to_string().contains("outside repository root"));
}

#[tokio::test(flavor = "multi_thread")]
async fn compute_cut_status_banner_counts_commits_and_filters_consumed_changesets() {
	let repo = init_git_repo();
	let root = repo.path();
	let base_commit = git_rev(root, "HEAD");

	write_and_commit(
		root,
		".changeset/consumed.md",
		"---\ncore: patch\n---\nconsumed\n",
		"chore: consumed changeset",
	);
	write_and_commit(
		root,
		".changeset/pending.md",
		"---\ncore: minor\n---\npending\n",
		"feat: pending changeset",
	);

	let metadata = CutMetadata {
		cut_id: "v1.1.0".to_string(),
		cut_base_branch: "release/v1.1.0".to_string(),
		cut_base_commit: base_commit,
		head_branch: "monochange/release/v1.1.0".to_string(),
		base_branch: "main".to_string(),
		release_commit: None,
		targets: vec!["core@1.1.0".to_string()],
	};
	let mut consumed = BTreeSet::new();
	consumed.insert(PathBuf::from(".changeset/consumed.md"));

	let banner = compute_cut_status_banner(root, &metadata, "HEAD", "/refresh", Some(&consumed))
		.await
		.unwrap_or_else(|error| panic!("compute banner: {error}"));
	assert!(
		banner.contains("**2 newer commits** (1 changeset) on `main`"),
		"unexpected banner: {banner}"
	);
	assert!(banner.contains(".changeset/pending.md"));
	assert!(!banner.contains(".changeset/consumed.md"));
	assert!(banner.contains("`/refresh`"));
}

const COHORT_BANNER_CONFIG: &str = r#"[defaults]
package_type = "cargo"

[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[package.api]
path = "crates/api"
additional_paths = ["deploy/api/**"]
ignored_paths = ["notes/**"]

[package.sdk-core]
path = "crates/sdk-core"

[package.sdk-web]
path = "crates/sdk-web"

[package.tool]
path = "crates/tool"

[group.sdk]
packages = ["sdk-core", "sdk-web"]

[cohort.backend]
members = ["api"]

[cohort.sdk-release]
members = ["sdk"]
"#;

/// Create a workspace with the cohorts `backend` (`api`), `sdk-release` (the
/// `sdk` group), and `default` (`tool`). Returns it with the cut base commit.
fn init_cohort_repo() -> (tempfile::TempDir, String) {
	let repo = init_git_repo();
	let root = repo.path();

	for package in ["api", "sdk-core", "sdk-web", "tool"] {
		let directory = root.join("crates").join(package);
		std::fs::create_dir_all(&directory).unwrap();
		std::fs::write(
			directory.join("Cargo.toml"),
			format!("[package]\nname = \"{package}\"\nversion = \"1.0.0\"\n"),
		)
		.unwrap();
	}

	std::fs::write(root.join("monochange.toml"), COHORT_BANNER_CONFIG).unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore: add workspace"]);
	let cut_base = git_rev(root, "HEAD");

	(repo, cut_base)
}

fn commit_files(root: &Path, files: &[(&str, &str)]) {
	for (path, contents) in files {
		let path = root.join(path);
		std::fs::create_dir_all(path.parent().unwrap()).unwrap();
		std::fs::write(path, contents).unwrap();
	}

	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "change files"]);
}

fn changeset(target: &str) -> String {
	format!("---\n{target}: minor\n---\n\n# Change {target}\n")
}

fn cut_metadata(cut_base_commit: &str) -> CutMetadata {
	CutMetadata {
		cut_id: "v1.1.0".to_string(),
		cut_base_branch: "release/v1.1.0".to_string(),
		cut_base_commit: cut_base_commit.to_string(),
		head_branch: "monochange/release/v1.1.0".to_string(),
		base_branch: "main".to_string(),
		release_commit: None,
		targets: vec!["core@1.1.0".to_string()],
	}
}

async fn try_cohort_banner(root: &Path, cut_base: &str, cohort: &str) -> MonochangeResult<String> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();
	let cohort = CohortSelector::parse(cohort).unwrap();

	compute_cohort_cut_status_banner(
		root,
		&loaded,
		&cohort,
		&cut_metadata(cut_base),
		"refs/heads/main",
		"/refresh",
	)
	.await
}

/// Assert how many commits the banner of `cohort` counts, and its changesets.
async fn assert_cohort_banner(
	root: &Path,
	cut_base: &str,
	cohort: &str,
	commits: usize,
	changesets: &[&str],
) {
	let banner = try_cohort_banner(root, cut_base, cohort).await.unwrap();
	let counts = match commits {
		0 => "up to date with `main`".to_string(),
		1 => "**1 newer commit** (".to_string(),
		count => format!("**{count} newer commits** ("),
	};
	let listed = banner
		.lines()
		.filter_map(|line| line.strip_prefix("> - `")?.strip_suffix('`'))
		.collect::<Vec<_>>();

	assert!(banner.contains(&counts), "{cohort}: {banner}");
	assert_eq!(listed, changesets, "{cohort}: {banner}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_ignores_commits_of_other_cohorts() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();
	let sdk = changeset("sdk");

	commit_files(
		root,
		&[
			("crates/sdk-core/src/lib.rs", "one"),
			(".changeset/sdk.md", sdk.as_str()),
		],
	);
	commit_files(root, &[("crates/sdk-web/src/lib.rs", "two")]);
	commit_files(root, &[("README.md", "no package owns this")]);

	assert_cohort_banner(root, &cut_base, "backend", 0, &[]).await;
	assert_cohort_banner(root, &cut_base, "default", 0, &[]).await;
	assert_cohort_banner(root, &cut_base, "sdk-release", 2, &[".changeset/sdk.md"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_counts_a_shared_commit_once_for_each_cohort() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();
	let api = changeset("api");
	let tool = changeset("tool");

	commit_files(
		root,
		&[
			("crates/api/src/a.rs", "a"),
			("crates/api/src/b.rs", "b"),
			("crates/tool/src/lib.rs", "tool"),
			(".changeset/api.md", api.as_str()),
			(".changeset/tool.md", tool.as_str()),
		],
	);

	assert_cohort_banner(root, &cut_base, "backend", 1, &[".changeset/api.md"]).await;
	assert_cohort_banner(root, &cut_base, "default", 1, &[".changeset/tool.md"]).await;
	assert_cohort_banner(root, &cut_base, "sdk-release", 0, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_uses_configured_paths_groups_and_default_ownership() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();
	let member = changeset("sdk-web");
	let tool = changeset("tool");

	// `additional_paths` belong to the package, `ignored_paths` do not.
	commit_files(root, &[("deploy/api/service.yaml", "a")]);
	commit_files(root, &[("crates/api/notes/todo.md", "b")]);
	// A changeset alone counts for the cohort of its target. Files that planning
	// does not read are not changesets.
	commit_files(root, &[(".changeset/member.md", member.as_str())]);
	commit_files(root, &[(".changeset/tool \u{e9}.md", tool.as_str())]);
	commit_files(
		root,
		&[
			(".changeset/config.json", "{}"),
			(".changeset/archive/old.md", "not a changeset"),
		],
	);

	assert_cohort_banner(root, &cut_base, "backend", 1, &[]).await;
	assert_cohort_banner(root, &cut_base, "sdk-release", 1, &[".changeset/member.md"]).await;
	assert_cohort_banner(
		root,
		&cut_base,
		"default",
		1,
		&[".changeset/tool \u{e9}.md"],
	)
	.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_counts_merged_commits_without_the_merge_itself() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();

	run_git(root, &["checkout", "-b", "feature"]);
	commit_files(root, &[("crates/api/src/lib.rs", "feature")]);
	run_git(root, &["checkout", "main"]);
	commit_files(root, &[("crates/tool/src/lib.rs", "tool")]);
	run_git(root, &["merge", "--no-ff", "--no-edit", "feature"]);
	run_git(root, &["commit", "--allow-empty", "-m", "empty"]);

	assert_cohort_banner(root, &cut_base, "backend", 1, &[]).await;
	assert_cohort_banner(root, &cut_base, "default", 1, &[]).await;

	// A merge that changes a file on its own does count.
	run_git(root, &["checkout", "-b", "docs", "main"]);
	commit_files(root, &[("README.md", "docs")]);
	run_git(root, &["checkout", "main"]);
	run_git(root, &["merge", "--no-ff", "--no-commit", "docs"]);
	commit_files(root, &[("crates/api/src/lib.rs", "changed while merging")]);

	assert_cohort_banner(root, &cut_base, "backend", 2, &[]).await;
	assert_cohort_banner(root, &cut_base, "default", 1, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_lists_modified_changesets_but_not_consumed_or_deleted_ones() {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();
	let api = changeset("api");
	let edited = format!("{api}\nMore detail.\n");

	commit_files(
		root,
		&[
			(".changeset/deleted.md", api.as_str()),
			(".changeset/edited.md", api.as_str()),
			(".changeset/unchanged.md", api.as_str()),
		],
	);
	let cut_base = git_rev(root, "HEAD");

	std::fs::remove_file(root.join(".changeset/deleted.md")).unwrap();
	commit_files(
		root,
		&[
			(".changeset/edited.md", edited.as_str()),
			(".changeset/own-consumed.md", api.as_str()),
			(".changeset/legacy-consumed.md", api.as_str()),
		],
	);
	commit_files(root, &[(".changeset/own-consumed.md", edited.as_str())]);

	// One release belongs to the cohort, the other predates its cohorts.
	for (cohort, version, consumed) in [
		(Some("backend"), "1.2.0", ".changeset/own-consumed.md"),
		(None, "1.1.0", ".changeset/legacy-consumed.md"),
	] {
		run_git(root, &["checkout", "--detach", "main"]);
		let tag = format!("api/v{version}");
		let mut record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			version,
			&tag,
			"2026-06-01T00:00:00Z",
			Some(&cut_base),
			None,
			vec![PathBuf::from(consumed)],
			"## Release\n",
		));
		record.cohort = cohort.map(ToString::to_string);
		let paths = ReleasePaths::from_record(root, &record.record);
		let json = serde_json::to_string_pretty(&record).unwrap();
		std::fs::create_dir_all(paths.absolute.parent().unwrap()).unwrap();
		std::fs::write(&paths.absolute, json).unwrap();
		run_git(root, &["add", "-A"]);
		run_git(root, &["commit", "-m", "chore(release): api"]);
		run_git(root, &["tag", &tag]);
	}
	run_git(root, &["checkout", "main"]);

	assert_cohort_banner(root, &cut_base, "backend", 1, &[".changeset/edited.md"]).await;
	assert_cohort_banner(root, &cut_base, "default", 0, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_reads_changesets_from_the_base_ref() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();
	let api = changeset("api");
	let tool = changeset("tool");

	commit_files(
		root,
		&[
			(".changeset/removed.md", api.as_str()),
			(".changeset/retargeted.md", api.as_str()),
		],
	);
	// Neither another branch nor uncommitted edits change what `main` holds.
	run_git(root, &["checkout", "-b", "other"]);
	commit_files(root, &[(".changeset/other-branch.md", api.as_str())]);
	std::fs::remove_file(root.join(".changeset/removed.md")).unwrap();
	std::fs::write(root.join(".changeset/retargeted.md"), tool).unwrap();
	std::fs::write(root.join(".changeset/untracked.md"), api).unwrap();

	assert_cohort_banner(
		root,
		&cut_base,
		"backend",
		1,
		&[".changeset/removed.md", ".changeset/retargeted.md"],
	)
	.await;
	assert_cohort_banner(root, &cut_base, "default", 0, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_rejects_changesets_without_a_known_cohort() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();

	commit_files(root, &[(".changeset/broken.md", "no frontmatter")]);
	let error = try_cohort_banner(root, &cut_base, "backend")
		.await
		.unwrap_err();
	assert!(error.to_string().contains("broken.md"), "{error}");

	std::fs::write(root.join(".changeset/broken.md"), [0xff, 0xfe]).unwrap();
	run_git(root, &["commit", "-am", "binary changeset"]);
	let error = try_cohort_banner(root, &cut_base, "backend")
		.await
		.unwrap_err();
	assert!(error.to_string().contains("as text"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_without_cohorts_matches_the_workspace_banner() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();
	let (without_cohorts, _) = COHORT_BANNER_CONFIG.split_once("[cohort.backend]").unwrap();
	let sdk = changeset("sdk");

	commit_files(root, &[("monochange.toml", without_cohorts)]);
	commit_files(root, &[(".changeset/sdk.md", sdk.as_str())]);

	let metadata = cut_metadata(&cut_base);
	let expected = compute_cut_status_banner(root, &metadata, "refs/heads/main", "/refresh", None)
		.await
		.unwrap();
	let actual = try_cohort_banner(root, &cut_base, "default").await.unwrap();

	assert_eq!(actual, expected);
	assert!(actual.contains("**2 newer commits** (1 changeset)"));
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_supports_none_bookkeeping_semantic_and_merge_pr_bridge() {
	let repo = init_git_repo();
	let root = repo.path();

	write_and_commit(
		root,
		"monochange.toml",
		&sample_cohort_monochange_toml(),
		"chore: add cohort monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add Cargo.toml",
	);
	write_and_commit(
		root,
		"crates/api/Cargo.toml",
		"[package]\nname = \"api\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add api Cargo.toml",
	);
	write_and_commit(
		root,
		"src/lib.rs",
		"pub fn hello() {}\n",
		"chore: add src/lib.rs",
	);
	write_and_commit(
		root,
		"CHANGELOG.md",
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
		"docs: initial changelog",
	);
	write_and_commit(
		root,
		".changeset/feat-a.md",
		"---\ncore: minor\n---\nAdded feature A\n",
		"feat: add changeset",
	);
	let cut_base = git_rev(root, "HEAD");

	// Cut release v1.1.0 on a parallel branch and tag it. Records from older
	// monochange versions may hold absolute paths inside the workspace, so this
	// ordinary flow stores both the changeset and changelog paths that way.
	run_git(root, &["checkout", "-b", "release/v1.1.0"]);
	let mut record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&cut_base),
		None,
		vec![root.join(".changeset/feat-a.md")],
		"## 1.1.0\n\n- Added feature A\n",
	);
	record.changelogs[0].path = root.join("CHANGELOG.md");
	record.updated_changelogs = vec![root.join("CHANGELOG.md")];
	write_release_record_and_commit(root, &record, "chore(release): v1.1.0");
	let rel_commit = git_rev(root, "HEAD");
	run_git(root, &["tag", "v1.1.0"]);

	// Advance main independently with an unrelated file.
	run_git(root, &["checkout", "main"]);
	write_and_commit(
		root,
		"README.md",
		"updated on main\n",
		"docs: update readme",
	);

	let config = monochange_config::load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load config: {error}"));

	// 1. SyncMode::None skips cleanly.
	let skipped = execute_sync_release(root, &config, None, Some(SyncMode::None), false)
		.await
		.unwrap_or_else(|error| panic!("sync none: {error}"));
	assert_eq!(skipped.status, "skipped");
	assert!(skipped.changed_files.is_empty());

	// 2. Dry-run BookkeepingOnly reports planned edits without touching disk.
	let dry = execute_sync_release(root, &config, None, Some(SyncMode::BookkeepingOnly), true)
		.await
		.unwrap_or_else(|error| panic!("sync dry: {error}"));
	assert_eq!(dry.status, "dry_run");
	assert_eq!(
		dry.deleted_changesets,
		vec![PathBuf::from(".changeset/feat-a.md")]
	);
	assert_eq!(dry.updated_changelogs, vec![PathBuf::from("CHANGELOG.md")]);
	assert!(dry.updated_manifests.is_empty());
	assert!(root.join(".changeset/feat-a.md").is_file());

	// 3. Real MergePr sync updates manifests, deletes changesets, writes synced record,
	// and commits a two-parent bridge commit making `v1.1.0` an ancestor of `HEAD`.
	let merged = execute_sync_release(root, &config, None, Some(SyncMode::MergePr), false)
		.await
		.unwrap_or_else(|error| panic!("sync merge_pr: {error}"));
	assert_eq!(merged.status, "completed");
	assert_eq!(merged.synced_tags, vec!["v1.1.0".to_string()]);
	assert_eq!(merged.synced_commits, vec![rel_commit.clone()]);
	assert!(!root.join(".changeset/feat-a.md").exists());
	let cargo_toml = std::fs::read_to_string(root.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("read Cargo.toml: {error}"));
	assert!(cargo_toml.contains("version = \"1.1.0\""));
	let changelog = std::fs::read_to_string(root.join("CHANGELOG.md"))
		.unwrap_or_else(|error| panic!("read CHANGELOG.md: {error}"));
	assert!(changelog.contains("## 1.1.0"));

	// The durable record lands after the manifest work and marks the release
	// commit so a retry does not replay this tag.
	let synced_paths = ReleasePaths::from_record(root, &record);
	assert_eq!(
		merged.synced_record_paths,
		vec![synced_paths.relative.clone()]
	);
	let synced_record = std::fs::read_to_string(&synced_paths.absolute)
		.unwrap_or_else(|error| panic!("read synced record: {error}"));
	assert!(synced_record.contains(&format!("\"synced_from_commit\": \"{rel_commit}\"")));

	let sync_request = build_sync_change_request(
		config
			.configuration
			.source
			.as_ref()
			.unwrap_or_else(|| panic!("source")),
		&merged,
	);
	assert_eq!(sync_request.head_branch, "monochange/sync-release");
	assert_eq!(sync_request.base_branch, "main");
	assert!(sync_request.title.contains("v1.1.0"));
	assert!(sync_request.body.contains("merge_pr"));

	let text_report = render_sync_release_report(&merged, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render text: {error}"));
	assert!(text_report.contains("Sync release (completed, mode: merge_pr): v1.1.0"));
	let json_report = render_sync_release_report(&merged, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("render json: {error}"));
	assert!(json_report.contains("\"merge_pr\""));

	let bridge_sha = commit_sync_release_local(
		root,
		&merged,
		&CommitMessage {
			subject: "chore(release): sync v1.1.0".to_string(),
			body: None,
		},
		false,
		false,
	)
	.await
	.unwrap_or_else(|error| panic!("bridge commit: {error}"));
	assert!(!bridge_sha.is_empty());

	// Verify `v1.1.0` is now an ancestor of HEAD via the two-parent bridge commit!
	let status = Command::new("git")
		.current_dir(root)
		.args(["merge-base", "--is-ancestor", "v1.1.0", "HEAD"])
		.status()
		.unwrap_or_else(|error| panic!("merge-base: {error}"));
	assert!(
		status.success(),
		"expected v1.1.0 to be an ancestor of HEAD"
	);

	// Subsequent sync reports up_to_date.
	let up_to_date = execute_sync_release(root, &config, None, Some(SyncMode::SemanticPr), false)
		.await
		.unwrap_or_else(|error| panic!("sync up_to_date: {error}"));
	assert_eq!(up_to_date.status, "up_to_date");

	// Explicit --from pointing at the synced bookkeeping commit must fail.
	let synced_err = execute_sync_release(
		root,
		&config,
		Some("HEAD"),
		Some(SyncMode::SemanticPr),
		true,
	)
	.await
	.err()
	.unwrap_or_else(|| panic!("expected synced commit error"));
	assert!(
		synced_err
			.to_string()
			.contains("already a synced bookkeeping record commit")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_skips_tag_version_source_packages() {
	let repo = init_git_repo();
	let root = repo.path();
	write_and_commit(
		root,
		"monochange.toml",
		sample_monochange_toml(true),
		"chore: add monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"0.0.0-dev\"\nedition = \"2021\"\n",
		"chore: add versionless Cargo.toml",
	);
	write_and_commit(
		root,
		"src/lib.rs",
		"pub fn hello() {}\n",
		"chore: add src/lib.rs",
	);

	run_git(root, &["checkout", "-b", "release/v1.0.0"]);
	let record = sample_release_record(
		"1.0.0",
		"v1.0.0",
		"2026-06-01T00:00:00Z",
		None,
		None,
		Vec::new(),
		"## 1.0.0\n\n- Initial release\n",
	);
	write_release_record_and_commit(root, &record, "chore(release): v1.0.0");
	run_git(root, &["tag", "v1.0.0"]);
	run_git(root, &["checkout", "main"]);

	let config = monochange_config::load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load config: {error}"));
	assert_eq!(
		config.configuration.defaults.version_source,
		Some(VersionSource::Tag)
	);
	assert_eq!(
		config.configuration.packages[0].version_source,
		VersionSource::Tag
	);

	let report = execute_sync_release(root, &config, None, Some(SyncMode::SemanticPr), false)
		.await
		.unwrap_or_else(|error| panic!("sync: {error}"));
	assert!(report.updated_manifests.is_empty());
	let cargo_toml = std::fs::read_to_string(root.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("read Cargo.toml: {error}"));
	assert!(cargo_toml.contains("version = \"0.0.0-dev\""));
}

#[tokio::test(flavor = "multi_thread")]
async fn multi_release_sync_orders_records_carries_forward_untouched_changelogs_and_validates_from_ref()
 {
	let repo = init_git_repo();
	let root = repo.path();

	write_and_commit(
		root,
		"monochange.toml",
		&sample_cohort_monochange_toml(),
		"chore: add cohort monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add Cargo.toml",
	);
	write_and_commit(
		root,
		"crates/api/Cargo.toml",
		"[package]\nname = \"api\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add api Cargo.toml",
	);
	write_and_commit(
		root,
		"src/lib.rs",
		"pub fn hello() {}\n",
		"chore: add src/lib.rs",
	);
	write_and_commit(
		root,
		"CHANGELOG.md",
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
		"docs: initial changelog",
	);
	write_and_commit(
		root,
		".changeset/shared.md",
		"---\ncore: patch\n---\nShared change\n",
		"feat: add shared changeset",
	);
	let base_sha = git_rev(root, "HEAD");

	// Non-release tag on main is skipped when collecting unsynced releases.
	run_git(root, &["tag", "non-release-tag"]);

	// First cut release v1.1.0 with an extra duplicate tag on the same commit,
	// plus an extra empty changelog entry to verify empty entries are skipped.
	run_git(root, &["checkout", "-b", "release/v1.1.0"]);
	let mut record_1 = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_sha),
		None,
		vec![PathBuf::from(".changeset/shared.md")],
		"## 1.1.0\n\n- First release\n",
	);
	record_1.changelogs.push(ReleaseManifestChangelog {
		owner_id: "core".to_string(),
		owner_kind: ReleaseOwnerKind::Package,
		output: "empty".to_string(),
		stream: "default".to_string(),
		path: PathBuf::from("CHANGELOG.md"),
		format: ChangelogFormat::Monochange,
		notes: monochange_core::ReleaseNotesDocument {
			title: "1.1.0".to_string(),
			summary: Vec::new(),
			sections: Vec::new(),
		},
		rendered: "   ".to_string(),
	});
	write_release_record_and_commit(root, &record_1, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);
	run_git(root, &["tag", "a-v1.1.0-alias"]);

	// Ancestor-only tag (a follow-up commit after v1.1.0 without a release record at distance 0).
	write_and_commit(
		root,
		"docs.txt",
		"extra\n",
		"docs: follow-up on release branch",
	);
	run_git(root, &["tag", "v1.1.0-followup"]);

	// Second cut release v1.2.0 created later, referencing the same deleted changeset
	// and also carrying a second changelog file that isn't touched by a new prepare.
	run_git(root, &["checkout", "-b", "release/v1.2.0", "main"]);
	let mut record_2 = sample_release_record(
		"1.2.0",
		"v1.2.0",
		"2026-06-02T00:00:00Z",
		Some(&base_sha),
		None,
		vec![PathBuf::from(".changeset/shared.md")],
		"## 1.2.0\n\n- Second release\n",
	);
	record_2.changelogs.push(ReleaseManifestChangelog {
		owner_id: "core".to_string(),
		owner_kind: ReleaseOwnerKind::Package,
		output: "secondary".to_string(),
		stream: "default".to_string(),
		path: PathBuf::from("SECONDARY_CHANGELOG.md"),
		format: ChangelogFormat::Monochange,
		notes: monochange_core::ReleaseNotesDocument {
			title: "1.2.0".to_string(),
			summary: Vec::new(),
			sections: Vec::new(),
		},
		rendered: "## 1.2.0\n\n- Secondary notes\n".to_string(),
	});
	write_release_record_and_commit(root, &record_2, "chore(release): v1.2.0");
	run_git(root, &["tag", "v1.2.0"]);

	// Third untagged release commit v1.3.0 to exercise explicit `--from` insertion + sorting.
	run_git(root, &["checkout", "-b", "release/v1.3.0", "main"]);
	let record_3 = sample_release_record(
		"1.3.0",
		"v1.3.0",
		"2026-06-03T00:00:00Z",
		Some(&base_sha),
		None,
		Vec::new(),
		"## 1.3.0\n\n- Third untagged release\n",
	);
	write_release_record_and_commit(root, &record_3, "chore(release): v1.3.0");
	let untagged_sha = git_rev(root, "HEAD");

	// Return to main and place malformed JSON at record_1's path on disk to verify
	// `is_record_already_synced_on_disk` treats corrupt JSON as unsynced.
	run_git(root, &["checkout", "main"]);
	let corrupt_record_path = ReleasePaths::from_record(root, &record_1).absolute;
	std::fs::create_dir_all(corrupt_record_path.parent().unwrap()).unwrap();
	std::fs::write(&corrupt_record_path, "{not valid json").unwrap();

	let sorted_tags = vec![
		"v1.2.0".to_string(),
		"v1.1.0".to_string(),
		"a-v1.1.0-alias".to_string(),
		"v1.1.0-followup".to_string(),
		"non-release-tag".to_string(),
	];
	let unsynced = collect_unsynced_published_releases(root, &sorted_tags)
		.await
		.unwrap_or_else(|error| panic!("collect unsynced: {error}"));
	assert_eq!(unsynced.len(), 2);
	assert_eq!(unsynced[0].tag_name, "v1.1.0");
	assert_eq!(unsynced[1].tag_name, "v1.2.0");

	// Carry-forward with empty slice is a no-op.
	let mut empty_updates = Vec::new();
	carry_forward_unsynced_changelogs(root, &[], &[], &mut empty_updates).unwrap();
	assert!(empty_updates.is_empty());

	// Carry-forward across two releases merges chronologically into CHANGELOG.md
	// and also creates a FileUpdate for SECONDARY_CHANGELOG.md even when no current
	// release changelog update targets it.
	let mut carried_updates = Vec::new();
	carry_forward_unsynced_changelogs(root, &unsynced, &[], &mut carried_updates).unwrap();
	let main_changelog_update = carried_updates
		.iter()
		.find(|update| update.path == root.join("CHANGELOG.md"))
		.expect("expected carried CHANGELOG.md update");
	let main_changelog = String::from_utf8_lossy(&main_changelog_update.content).to_string();
	let pos_120 = main_changelog.find("## 1.2.0").expect("1.2.0 in changelog");
	let pos_110 = main_changelog.find("## 1.1.0").expect("1.1.0 in changelog");
	let pos_100 = main_changelog.find("## 1.0.0").expect("1.0.0 in changelog");
	assert!(pos_120 < pos_110 && pos_110 < pos_100);
	assert!(
		carried_updates
			.iter()
			.any(|update| update.path == root.join("SECONDARY_CHANGELOG.md"))
	);

	// Re-carrying a record whose version is already present on disk is idempotent.
	std::fs::write(root.join("CHANGELOG.md"), &main_changelog).unwrap();
	let mut idempotent_updates = Vec::new();
	carry_forward_unsynced_changelogs(root, &unsynced[..1], &[], &mut idempotent_updates).unwrap();
	assert!(idempotent_updates.is_empty());
	std::fs::write(
		root.join("CHANGELOG.md"),
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
	)
	.unwrap();

	// Clean up corrupt untracked file before running execute_sync_release.
	std::fs::remove_file(&corrupt_record_path).unwrap();

	let config = monochange_config::load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load config: {error}"));

	// Explicit --from pointing at a follow-up commit (distance != 0) is rejected.
	let distance_err = execute_sync_release(
		root,
		&config,
		Some("v1.1.0-followup"),
		Some(SyncMode::SemanticPr),
		true,
	)
	.await
	.expect_err("non-zero distance ref should fail");
	assert!(
		distance_err.to_string().contains("at distance 1"),
		"unexpected error: {distance_err}"
	);

	// Explicit --from pointing at an untagged release commit includes and sorts it with tagged releases.
	let report = execute_sync_release(
		root,
		&config,
		Some(&untagged_sha),
		Some(SyncMode::SemanticPr),
		false,
	)
	.await
	.unwrap_or_else(|error| panic!("sync with untagged from_ref: {error}"));
	assert_eq!(report.synced_tags, vec!["v1.1.0", "v1.2.0", &untagged_sha]);
	let synced_changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
	assert!(synced_changelog.contains("## 1.3.0"));
	assert!(synced_changelog.contains("## 1.2.0"));
	assert!(synced_changelog.contains("## 1.1.0"));

	// `commit_sync_release_local` with stage_all = true commits cleanly.
	let commit_sha = commit_sync_release_local(
		root,
		&report,
		&CommitMessage {
			subject: "chore(release): sync multiple releases".to_string(),
			body: None,
		},
		true,
		false,
	)
	.await
	.unwrap_or_else(|error| panic!("stage_all commit: {error}"));
	assert!(!commit_sha.is_empty());

	// Release-record discovery on the coalesced multi-release sync commit
	// succeeds deterministically and selects the first git-path record.
	let mut expected_paths = report.synced_record_paths.clone();
	expected_paths.sort();
	let first_record_json = std::fs::read_to_string(root.join(&expected_paths[0])).unwrap();
	let first_record: ReleaseRecord = serde_json::from_str(&first_record_json).unwrap();
	let discovered = crate::release_record::discover_release_record(root, "HEAD")
		.await
		.unwrap_or_else(|error| panic!("discover after multi-release sync: {error}"));
	assert_eq!(discovered.record_commit, commit_sha);
	assert_eq!(discovered.distance, 0);
	assert_eq!(discovered.record.version, first_record.version);
	assert_eq!(
		discovered.record.synced_from_commit,
		first_record.synced_from_commit
	);

	// Render text report for SyncMode::None with empty synced tags.
	let skipped = execute_sync_release(root, &config, None, Some(SyncMode::None), false)
		.await
		.unwrap();
	let skipped_text = render_sync_release_report(&skipped, OutputFormat::Text).unwrap();
	assert!(skipped_text.contains("mode: none): none"));
}

fn sample_monochange_toml(tag_version_source: bool) -> &'static str {
	if tag_version_source {
		r#"[defaults]
version_source = "tag"

[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.releases]
branches = ["release/*"]

[source.pull_requests]
strategy = "cut"
base = "main"

[package.core]
path = "."
type = "cargo"
version_format = "primary"
tag = true
release = true
"#
	} else {
		r#"[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.releases]
branches = ["release/*"]

[source.pull_requests]
strategy = "cut"
base = "main"

[package.core]
path = "."
type = "cargo"
version_format = "primary"
tag = true
release = true
"#
	}
}

fn sample_release_record(
	version: &str,
	tag_name: &str,
	created_at: &str,
	cut_base_commit: Option<&str>,
	synced_from_commit: Option<&str>,
	deleted_changesets: Vec<PathBuf>,
	rendered_changelog: &str,
) -> ReleaseRecord {
	let mut versions = BTreeMap::new();
	versions.insert("core".to_string(), version.to_string());
	ReleaseRecord {
		schema_version: monochange_core::RELEASE_RECORD_SCHEMA_VERSION.to_string(),
		kind: monochange_core::RELEASE_RECORD_KIND.to_string(),
		created_at: created_at.to_string(),
		command: "release-pr".to_string(),
		version: Some(version.to_string()),
		versions,
		release_targets: vec![ReleaseRecordTarget {
			id: "core".to_string(),
			kind: ReleaseOwnerKind::Package,
			version: version.to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Primary,
			tag_name: tag_name.to_string(),
			members: Vec::new(),
			rendered_title: tag_name.to_string(),
			rendered_changelog_title: version.to_string(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec!["core".to_string()],
		changed_files: vec![PathBuf::from("Cargo.toml"), PathBuf::from("CHANGELOG.md")],
		package_publications: Vec::new(),
		updated_changelogs: vec![PathBuf::from("CHANGELOG.md")],
		deleted_changesets,
		changesets: Vec::new(),
		changelogs: vec![ReleaseManifestChangelog {
			owner_id: "core".to_string(),
			owner_kind: ReleaseOwnerKind::Package,
			output: "default".to_string(),
			stream: "default".to_string(),
			path: PathBuf::from("CHANGELOG.md"),
			format: ChangelogFormat::Monochange,
			notes: monochange_core::ReleaseNotesDocument {
				title: version.to_string(),
				summary: Vec::new(),
				sections: Vec::new(),
			},
			rendered: rendered_changelog.to_string(),
		}],
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		cut_base_commit: cut_base_commit.map(ToString::to_string),
		synced_from_commit: synced_from_commit.map(ToString::to_string),
		provider: None,
	}
}

fn write_release_record_and_commit(root: &Path, record: &ReleaseRecord, message: &str) {
	let paths = ReleasePaths::from_record(root, record);
	std::fs::create_dir_all(paths.absolute.parent().unwrap_or_else(|| panic!("parent")))
		.unwrap_or_else(|error| panic!("mkdir: {error}"));
	let json = serde_json::to_string_pretty(record)
		.unwrap_or_else(|error| panic!("serialize record: {error}"));
	std::fs::write(&paths.absolute, format!("{json}\n"))
		.unwrap_or_else(|error| panic!("write record: {error}"));
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", message]);
}

fn init_git_repo() -> tempfile::TempDir {
	let repo = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	run_git(repo.path(), &["init", "-b", "main"]);
	run_git(
		repo.path(),
		&["config", "user.email", "monochange@example.com"],
	);
	run_git(repo.path(), &["config", "user.name", "monochange tests"]);
	run_git(repo.path(), &["config", "commit.gpgsign", "false"]);
	write_and_commit(repo.path(), "README.md", "root", "initial commit");
	repo
}

fn write_and_commit(root: &Path, path: &str, contents: &str, message: &str) {
	let full = root.join(path);
	if let Some(parent) = full.parent() {
		std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("mkdir: {error}"));
	}
	std::fs::write(full, contents).unwrap_or_else(|error| panic!("write {path}: {error}"));
	run_git(root, &["add", path]);
	run_git(root, &["commit", "-m", message]);
}

fn git_rev(root: &Path, rev: &str) -> String {
	let output = Command::new("git")
		.current_dir(root)
		.args(["rev-parse", rev])
		.output()
		.unwrap_or_else(|error| panic!("git rev-parse {rev}: {error}"));
	assert!(output.status.success());
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn run_git(root: &Path, args: &[&str]) {
	let output = Command::new("git")
		.current_dir(root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_writes_v0_12_for_legacy_records_and_preserves_v0_13_for_handoff_records()
 {
	let repo = init_git_repo();
	let root = repo.path();

	write_and_commit(
		root,
		"monochange.toml",
		sample_monochange_toml(false),
		"chore: add monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\n",
		"chore: add Cargo.toml",
	);
	let base_commit = git_rev(root, "HEAD");

	// Legacy cut release commit (v0.12 shape, no cohort or handoff_changesets), discovered via tag.
	run_git(root, &["checkout", "-b", "release/v1.1.0", &base_commit]);
	let mut legacy_record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 1.1.0\n\n- Legacy cut release\n",
	);
	legacy_record.schema_version =
		crate::release_artifacts::LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION.to_string();
	write_release_record_and_commit(root, &legacy_record, "chore(release): prepare v1.1.0");
	let legacy_commit = git_rev(root, "HEAD");
	run_git(root, &["tag", "v1.1.0", &legacy_commit]);

	// Cut release commit carrying v0.13 handoff_changesets on the default cohort, synced via explicit `from`.
	run_git(root, &["checkout", "-b", "release/v1.2.0", &base_commit]);
	let handoff_base = sample_release_record(
		"1.2.0",
		"v1.2.0",
		"2026-06-02T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 1.2.0\n\n- Cut release with handoff\n",
	);
	let handoff_record = monochange_core::cohort::CohortReleaseRecord {
		record: handoff_base.clone(),
		cohort: None,
		handoff_changesets: vec![".changeset/handoff-mobile.md".to_string()],
	};
	let handoff_paths = ReleasePaths::from_record(root, &handoff_base);
	std::fs::create_dir_all(
		handoff_paths
			.absolute
			.parent()
			.unwrap_or_else(|| panic!("parent")),
	)
	.unwrap_or_else(|error| panic!("mkdir: {error}"));
	let handoff_json =
		crate::release_artifacts::serialize_durable_cohort_release_record(&handoff_record)
			.unwrap_or_else(|error| panic!("serialize handoff record: {error}"));
	std::fs::write(&handoff_paths.absolute, format!("{handoff_json}\n"))
		.unwrap_or_else(|error| panic!("write handoff record: {error}"));
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): prepare v1.2.0"]);
	let handoff_commit = git_rev(root, "HEAD");

	run_git(root, &["checkout", "main"]);
	let configuration = monochange_config::load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load config: {error}"));

	// Sync both the tagged legacy v1.1.0 commit (collected from tags) and the untagged
	// v1.2.0 handoff commit (discovered via explicit `from`).
	let report = execute_sync_release(
		root,
		&configuration,
		Some(&handoff_commit),
		Some(SyncMode::BookkeepingOnly),
		false,
	)
	.await
	.unwrap_or_else(|error| panic!("sync releases: {error}"));
	assert_eq!(report.status, "completed");

	// Legacy synced record keeps schema_version "0.12" and omits cohort/handoff fields.
	let synced_legacy_path = ReleasePaths::from_record(root, &legacy_record).absolute;
	let synced_legacy_json = std::fs::read_to_string(&synced_legacy_path)
		.unwrap_or_else(|error| panic!("read synced legacy record: {error}"));
	let synced_legacy_value: serde_json::Value = serde_json::from_str(&synced_legacy_json)
		.unwrap_or_else(|error| panic!("parse synced legacy record: {error}"));
	assert_eq!(
		synced_legacy_value["schema_version"],
		serde_json::json!(crate::release_artifacts::LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION)
	);
	assert_eq!(
		synced_legacy_value["synced_from_commit"],
		serde_json::json!(legacy_commit)
	);
	assert!(synced_legacy_value.get("cohort").is_none());
	assert!(synced_legacy_value.get("handoff_changesets").is_none());
	let parsed_synced_legacy =
		monochange_core::cohort::parse_cohort_release_record_json(&synced_legacy_json)
			.unwrap_or_else(|error| panic!("parse migrated synced legacy record: {error}"));
	assert_eq!(
		parsed_synced_legacy.record.schema_version,
		monochange_core::RELEASE_RECORD_SCHEMA_VERSION
	);
	assert_eq!(
		parsed_synced_legacy.record.synced_from_commit.as_deref(),
		Some(legacy_commit.as_str())
	);

	// Synced v1.2.0 record carrying handoff_changesets must remain v0.13 and keep its handoff metadata.
	let synced_handoff_path = ReleasePaths::from_record(root, &handoff_base).absolute;
	let synced_handoff_json = std::fs::read_to_string(&synced_handoff_path)
		.unwrap_or_else(|error| panic!("read synced handoff record: {error}"));
	let synced_handoff_value: serde_json::Value = serde_json::from_str(&synced_handoff_json)
		.unwrap_or_else(|error| panic!("parse synced handoff record: {error}"));
	assert_eq!(
		synced_handoff_value["schema_version"],
		serde_json::json!(monochange_core::RELEASE_RECORD_SCHEMA_VERSION)
	);
	assert_eq!(
		synced_handoff_value["synced_from_commit"],
		serde_json::json!(handoff_commit)
	);
	assert!(synced_handoff_value.get("cohort").is_none());
	assert_eq!(
		synced_handoff_value["handoff_changesets"],
		serde_json::json!([".changeset/handoff-mobile.md"])
	);
	let parsed_synced_handoff =
		monochange_core::cohort::parse_cohort_release_record_json(&synced_handoff_json)
			.unwrap_or_else(|error| panic!("parse synced handoff record: {error}"));
	assert_eq!(
		parsed_synced_handoff.handoff_changesets,
		vec![".changeset/handoff-mobile.md".to_string()]
	);
}

fn cohort_record_relative_path(
	root: &Path,
	record: &monochange_core::cohort::CohortReleaseRecord,
) -> PathBuf {
	let selector = match record.cohort.as_deref() {
		Some(cohort_id) => CohortSelector::named(cohort_id).unwrap(),
		None => CohortSelector::Default,
	};
	ReleasePaths::from_record_for_cohort(root, &record.record, &selector).relative
}

fn write_cohort_release_record_and_commit(
	root: &Path,
	record: &monochange_core::cohort::CohortReleaseRecord,
	message: &str,
) -> String {
	let relative = cohort_record_relative_path(root, record);
	let absolute = root.join(&relative);
	std::fs::create_dir_all(absolute.parent().expect("parent")).unwrap();
	let json = serde_json::to_string_pretty(record).unwrap();
	std::fs::write(&absolute, format!("{json}\n")).unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", message]);
	git_rev(root, "HEAD")
}

#[tokio::test(flavor = "multi_thread")]
async fn collect_unsynced_all_cohorts_handles_mixed_records_aliases_exclusions_and_handoffs() {
	let repo = init_git_repo();
	let root = repo.path();

	// Merged release tag on main must be excluded.
	let merged_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.0.0",
		"v1.0.0",
		"2026-05-01T00:00:00Z",
		None,
		None,
		vec![PathBuf::from(".changeset/merged.md")],
		"## 1.0.0\n",
	));
	write_cohort_release_record_and_commit(root, &merged_record, "chore(release): v1.0.0");
	run_git(root, &["tag", "v1.0.0"]);
	let base_commit = git_rev(root, "HEAD");

	// Non-release tag on main.
	run_git(root, &["tag", "non-release"]);

	// 1. Legacy/default unsynced release with an alias tag and a stale follow-up tag.
	run_git(root, &["checkout", "-b", "release/v1.1.0", &base_commit]);
	let legacy_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		vec![
			PathBuf::from(".changeset/legacy.md"),
			PathBuf::from(".changeset/shared.md"),
		],
		"## 1.1.0\n",
	));
	let legacy_commit =
		write_cohort_release_record_and_commit(root, &legacy_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);
	run_git(root, &["tag", "-a", "v1.1.0-alias", "-m", "alias"]);
	write_and_commit(root, "docs/followup.txt", "extra\n", "docs: follow-up");
	run_git(root, &["tag", "v1.1.0-followup"]);

	// 2. Named `sdk-release` unsynced release (chronologically between legacy and backend).
	run_git(
		root,
		&["checkout", "-b", "release/sdk-release/v1.0.0", &base_commit],
	);
	let mut sdk_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.0.0",
		"sdk-release/v1.0.0",
		"2026-06-01T12:00:00Z",
		Some(&base_commit),
		None,
		vec![
			PathBuf::from(".changeset/sdk.md"),
			PathBuf::from(".changeset/shared.md"),
		],
		"## 1.0.0\n",
	));
	sdk_record.cohort = Some("sdk-release".to_string());
	let sdk_commit = write_cohort_release_record_and_commit(
		root,
		&sdk_record,
		"chore(release): sdk-release v1.0.0",
	);
	run_git(root, &["tag", "sdk-release/v1.0.0"]);

	// 3. Named `backend` unsynced release carrying `handoff_changesets` and a floating alias.
	run_git(
		root,
		&["checkout", "-b", "release/backend/v2.0.0", &base_commit],
	);
	let mut backend_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"2.0.0",
			"backend/v2.0.0",
			"2026-06-02T00:00:00Z",
			Some(&base_commit),
			None,
			vec![PathBuf::from(".changeset/backend.md")],
			"## 2.0.0\n",
		));
	backend_record.cohort = Some("backend".to_string());
	backend_record.handoff_changesets = vec![".changeset/handoff-sdk.md".to_string()];
	let backend_commit = write_cohort_release_record_and_commit(
		root,
		&backend_record,
		"chore(release): backend v2.0.0",
	);
	run_git(root, &["tag", "backend/v2.0.0"]);
	run_git(root, &["tag", "backend/v2"]);

	// 4. On-disk-synced named cohort release must be excluded.
	run_git(
		root,
		&["checkout", "-b", "release/backend/v1.9.0", &base_commit],
	);
	let mut on_disk_synced_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"1.9.0",
			"backend/v1.9.0",
			"2026-05-15T00:00:00Z",
			Some(&base_commit),
			None,
			vec![PathBuf::from(".changeset/already-synced.md")],
			"## 1.9.0\n",
		));
	on_disk_synced_record.cohort = Some("backend".to_string());
	let on_disk_synced_commit = write_cohort_release_record_and_commit(
		root,
		&on_disk_synced_record,
		"chore(release): backend v1.9.0",
	);
	run_git(root, &["tag", "backend/v1.9.0"]);

	// 5. Tag pointing directly at a coalesced multi-cohort sync commit must be excluded.
	run_git(root, &["checkout", "-b", "sync/coalesced", &base_commit]);
	let mut synced_a = sample_release_record(
		"0.9.0",
		"v0.9.0",
		"2026-04-01T00:00:00Z",
		Some(&base_commit),
		Some("1111111111111111111111111111111111111111"),
		Vec::new(),
		"## 0.9.0\n",
	);
	synced_a.synced_from_commit = Some("1111111111111111111111111111111111111111".to_string());
	let mut synced_b = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"0.8.0",
		"backend/v0.8.0",
		"2026-04-02T00:00:00Z",
		Some(&base_commit),
		Some("2222222222222222222222222222222222222222"),
		Vec::new(),
		"## 0.8.0\n",
	));
	synced_b.cohort = Some("backend".to_string());
	let synced_a_path = ReleasePaths::from_record(root, &synced_a).absolute;
	let synced_b_path = root.join(cohort_record_relative_path(root, &synced_b));
	std::fs::create_dir_all(synced_a_path.parent().unwrap()).unwrap();
	std::fs::create_dir_all(synced_b_path.parent().unwrap()).unwrap();
	std::fs::write(
		&synced_a_path,
		serde_json::to_string_pretty(&synced_a).unwrap(),
	)
	.unwrap();
	std::fs::write(
		&synced_b_path,
		serde_json::to_string_pretty(&synced_b).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): coalesced sync"]);
	run_git(root, &["tag", "sync/v0.9.0"]);

	// Return to main and write the on-disk synced marker for backend/v1.9.0.
	run_git(root, &["checkout", "main"]);
	write_and_commit(root, "src/work.txt", "main\n", "feat: advance main");
	let mut disk_marker = on_disk_synced_record.clone();
	disk_marker.record.synced_from_commit = Some(on_disk_synced_commit);
	let disk_marker_path = root.join(cohort_record_relative_path(root, &disk_marker));
	std::fs::create_dir_all(disk_marker_path.parent().unwrap()).unwrap();
	std::fs::write(
		&disk_marker_path,
		serde_json::to_string_pretty(&disk_marker).unwrap(),
	)
	.unwrap();

	let tags = vec![
		"backend/v2.0.0".to_string(),
		"backend/v2".to_string(),
		"v1.1.0".to_string(),
		"v1.1.0-alias".to_string(),
		"v1.1.0-followup".to_string(),
		"sdk-release/v1.0.0".to_string(),
		"backend/v1.9.0".to_string(),
		"sync/v0.9.0".to_string(),
		"v1.0.0".to_string(),
		"non-release".to_string(),
		"missing-tag".to_string(),
	];

	let all_unsynced = collect_unsynced_published_releases_all_cohorts(root, &tags)
		.await
		.unwrap();
	assert_eq!(
		all_unsynced
			.iter()
			.map(|item| {
				(
					item.tag_name.as_str(),
					item.commit.as_str(),
					item.cohort.as_deref(),
					item.handoff_changesets.as_slice(),
				)
			})
			.collect::<Vec<_>>(),
		vec![
			("v1.1.0", legacy_commit.as_str(), None, &[][..]),
			(
				"sdk-release/v1.0.0",
				sdk_commit.as_str(),
				Some("sdk-release"),
				&[][..],
			),
			(
				"backend/v2.0.0",
				backend_commit.as_str(),
				Some("backend"),
				&[".changeset/handoff-sdk.md".to_string()][..],
			),
		]
	);
	assert_eq!(
		all_unsynced[0].record_path,
		cohort_record_relative_path(root, &legacy_record)
	);
	assert_eq!(
		all_unsynced[1].record_path,
		cohort_record_relative_path(root, &sdk_record)
	);
	assert_eq!(
		all_unsynced[2].record_path,
		cohort_record_relative_path(root, &backend_record)
	);

	// Consumed changesets include deduplicated deleted_changesets across all
	// cohorts, but never handoff_changesets created by a release.
	let consumed = unsynced_consumed_changeset_paths(root, &all_unsynced);
	assert_eq!(
		consumed,
		BTreeSet::from([
			PathBuf::from(".changeset/backend.md"),
			PathBuf::from(".changeset/legacy.md"),
			PathBuf::from(".changeset/sdk.md"),
			PathBuf::from(".changeset/shared.md"),
		])
	);
	assert!(!consumed.contains(&PathBuf::from(".changeset/handoff-sdk.md")));

	// Legacy default-only and explicit per-cohort callers keep their exact semantics.
	let default_only = collect_unsynced_published_releases(root, &tags)
		.await
		.unwrap();
	assert_eq!(
		default_only
			.iter()
			.map(|item| item.tag_name.as_str())
			.collect::<Vec<_>>(),
		vec!["v1.1.0"]
	);

	let backend_selector = CohortSelector::named("backend").unwrap();
	let backend_only =
		collect_unsynced_published_releases_for_cohort(root, &tags, &backend_selector)
			.await
			.unwrap();
	assert_eq!(
		backend_only
			.iter()
			.map(|item| item.tag_name.as_str())
			.collect::<Vec<_>>(),
		vec!["backend/v2.0.0"]
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn collect_unsynced_all_cohorts_rejects_ambiguous_multi_cohort_and_invalid_cohort_records() {
	let repo = init_git_repo();
	let root = repo.path();
	let base_commit = git_rev(root, "HEAD");

	// Commit containing both a default record and a backend record.
	run_git(root, &["checkout", "-b", "release/ambiguous", &base_commit]);
	let default_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 1.1.0\n",
	));
	let mut backend_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"2.0.0",
			"backend/v2.0.0",
			"2026-06-01T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 2.0.0\n",
		));
	backend_record.cohort = Some("backend".to_string());
	let default_path = root.join(cohort_record_relative_path(root, &default_record));
	let backend_path = root.join(cohort_record_relative_path(root, &backend_record));
	std::fs::create_dir_all(default_path.parent().unwrap()).unwrap();
	std::fs::create_dir_all(backend_path.parent().unwrap()).unwrap();
	std::fs::write(
		&default_path,
		serde_json::to_string_pretty(&default_record).unwrap(),
	)
	.unwrap();
	std::fs::write(
		&backend_path,
		serde_json::to_string_pretty(&backend_record).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): ambiguous"]);
	run_git(root, &["tag", "ambiguous/v1.0.0"]);

	// A second valid release tag to exercise the parallel JoinSet path too.
	run_git(root, &["checkout", "-b", "release/clean", &base_commit]);
	let mut clean_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"1.0.0",
			"sdk/v1.0.0",
			"2026-06-02T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 1.0.0\n",
		));
	clean_record.cohort = Some("sdk".to_string());
	write_cohort_release_record_and_commit(root, &clean_record, "chore(release): sdk v1.0.0");
	run_git(root, &["tag", "sdk/v1.0.0"]);

	// A commit with an invalid cohort identifier fails path construction cleanly.
	run_git(
		root,
		&["checkout", "-b", "release/invalid-cohort", &base_commit],
	);
	let mut invalid_cohort_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"3.0.0",
			"bad/v3.0.0",
			"2026-06-03T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 3.0.0\n",
		));
	invalid_cohort_record.cohort = Some("../escape".to_string());
	let invalid_path = root.join(".monochange/releases/invalid-cohort/release.json");
	std::fs::create_dir_all(invalid_path.parent().unwrap()).unwrap();
	std::fs::write(
		&invalid_path,
		serde_json::to_string_pretty(&invalid_cohort_record).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): invalid cohort"]);
	run_git(root, &["tag", "bad/v3.0.0"]);

	run_git(root, &["checkout", "main"]);
	write_and_commit(root, "src/main.txt", "advance\n", "feat: advance main");

	// Single-candidate path rejects ambiguous release commit.
	let single_err =
		collect_unsynced_published_releases_all_cohorts(root, &["ambiguous/v1.0.0".to_string()])
			.await
			.unwrap_err()
			.to_string();
	assert!(
		single_err.contains("release records for more than one cohort"),
		"{single_err}"
	);

	// Multi-candidate JoinSet path also rejects ambiguous release commit.
	let multi_err = collect_unsynced_published_releases_all_cohorts(
		root,
		&["sdk/v1.0.0".to_string(), "ambiguous/v1.0.0".to_string()],
	)
	.await
	.unwrap_err()
	.to_string();
	assert!(
		multi_err.contains("release records for more than one cohort"),
		"{multi_err}"
	);

	// Explicit default and named cohort lookups still resolve their own record.
	let default_hits = collect_unsynced_published_releases(root, &["ambiguous/v1.0.0".to_string()])
		.await
		.unwrap();
	assert_eq!(default_hits.len(), 1);
	assert_eq!(default_hits[0].cohort, None);

	let backend = CohortSelector::named("backend").unwrap();
	let backend_hits = collect_unsynced_published_releases_for_cohort(
		root,
		&["ambiguous/v1.0.0".to_string()],
		&backend,
	)
	.await
	.unwrap();
	assert_eq!(backend_hits.len(), 1);
	assert_eq!(backend_hits[0].cohort.as_deref(), Some("backend"));

	// Invalid cohort id in a record is rejected cleanly.
	let invalid_err =
		collect_unsynced_published_releases_all_cohorts(root, &["bad/v3.0.0".to_string()])
			.await
			.unwrap_err()
			.to_string();
	assert!(invalid_err.contains("invalid cohort id"), "{invalid_err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn collect_unsynced_all_cohorts_bounds_concurrency_and_orders_many_candidates_deterministically()
 {
	let repo = init_git_repo();
	let root = repo.path();
	let base_commit = git_rev(root, "HEAD");

	let mut tags = Vec::new();
	for index in (0..10).rev() {
		let cohort = match index % 3 {
			0 => None,
			1 => Some("backend"),
			_ => Some("sdk-release"),
		};
		let version = format!("1.{index}.0");
		let tag = match cohort {
			Some(name) => format!("{name}/v{version}"),
			None => format!("v{version}"),
		};
		// Share timestamps between pairs to exercise tag_name tie-breaking too.
		let day = 1 + (index / 2);
		let created_at = format!("2026-06-{day:02}T00:00:00Z");

		run_git(
			root,
			&[
				"checkout",
				"-b",
				&format!("release/batch-{index}"),
				&base_commit,
			],
		);
		let mut record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			&version,
			&tag,
			&created_at,
			Some(&base_commit),
			None,
			vec![PathBuf::from(format!(".changeset/item-{index}.md"))],
			&format!("## {version}\n"),
		));
		record.cohort = cohort.map(ToString::to_string);
		write_cohort_release_record_and_commit(root, &record, &format!("chore(release): {tag}"));
		run_git(root, &["tag", &tag]);
		let alias = format!("{tag}-alias");
		run_git(root, &["tag", &alias]);

		tags.push(tag);
		tags.push(alias);
	}

	run_git(root, &["checkout", "main"]);
	write_and_commit(root, "src/work.txt", "main\n", "feat: advance main");

	let unsynced = collect_unsynced_published_releases_all_cohorts(root, &tags)
		.await
		.unwrap();
	assert_eq!(unsynced.len(), 10);
	assert_eq!(
		unsynced
			.iter()
			.map(|item| item.tag_name.as_str())
			.collect::<Vec<_>>(),
		vec![
			"backend/v1.1.0",
			"v1.0.0",
			"sdk-release/v1.2.0",
			"v1.3.0",
			"backend/v1.4.0",
			"sdk-release/v1.5.0",
			"backend/v1.7.0",
			"v1.6.0",
			"sdk-release/v1.8.0",
			"v1.9.0",
		]
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_banner_filters_moved_ownership_consumed_notes_and_keeps_handoffs_and_skips_stale_tags()
 {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();
	let api = changeset("api");
	let tool = changeset("tool");
	let cut_base = git_rev(root, "HEAD");

	// All four changesets target `api` (currently owned by `backend`), plus one
	// for `tool` (owned by `default`) that will be fully consumed.
	commit_files(
		root,
		&[
			(".changeset/moved-from-sdk.md", api.as_str()),
			(".changeset/moved-from-legacy.md", api.as_str()),
			(".changeset/handoff-for-api.md", api.as_str()),
			(".changeset/pending-api.md", api.as_str()),
			(".changeset/tool-consumed.md", tool.as_str()),
		],
	);

	// 1. An unsynced `sdk-release` release consumed `.changeset/moved-from-sdk.md`
	// (when `api` previously belonged to `sdk-release`), generated
	// `.changeset/handoff-for-api.md` as a handoff (NOT a deleted changeset),
	// has an alias tag, and has a stale follow-up tag on a later commit.
	run_git(root, &["checkout", "--detach", "main"]);
	let mut sdk_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.2.0",
		"sdk-release/v1.2.0",
		"2026-06-01T00:00:00Z",
		Some(&cut_base),
		None,
		vec![PathBuf::from(".changeset/moved-from-sdk.md")],
		"## 1.2.0\n",
	));
	sdk_record.cohort = Some("sdk-release".to_string());
	sdk_record.handoff_changesets = vec![".changeset/handoff-for-api.md".to_string()];
	write_cohort_release_record_and_commit(root, &sdk_record, "chore(release): sdk-release 1.2.0");
	run_git(root, &["tag", "sdk-release/v1.2.0"]);
	run_git(root, &["tag", "sdk-release/v1"]);
	write_and_commit(root, "docs/sdk-followup.txt", "stale\n", "docs: follow-up");
	run_git(root, &["tag", "sdk-release/v1.2.0-followup"]);

	// 2. An unsynced legacy (`default`) release consumed `.changeset/moved-from-legacy.md`
	// and `.changeset/tool-consumed.md`.
	run_git(root, &["checkout", "--detach", "main"]);
	let legacy_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-02T00:00:00Z",
		Some(&cut_base),
		None,
		vec![
			PathBuf::from(".changeset/moved-from-legacy.md"),
			PathBuf::from(".changeset/tool-consumed.md"),
		],
		"## 1.1.0\n",
	));
	write_cohort_release_record_and_commit(root, &legacy_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);

	run_git(root, &["checkout", "main"]);

	// `backend` skips notes consumed by `sdk-release` (moved ownership) and by
	// legacy `default`, while keeping both the pending note and the handoff note.
	assert_cohort_banner(
		root,
		&cut_base,
		"backend",
		1,
		&[".changeset/handoff-for-api.md", ".changeset/pending-api.md"],
	)
	.await;
	// `default`'s only changeset was consumed, leaving 0 commits and 0 pending notes.
	assert_cohort_banner(root, &cut_base, "default", 0, &[]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_tagged_record_fails_all_cohort_banner_while_scoped_and_default_skip_it() {
	let (repo, cut_base) = init_cohort_repo();
	let root = repo.path();
	let api = changeset("api");
	let backend = CohortSelector::named("backend").unwrap();

	commit_files(root, &[(".changeset/pending-api.md", api.as_str())]);

	// Single unsupported tagged release record (exercises the single-candidate path).
	run_git(root, &["checkout", "--detach", "main"]);
	let mut unsupported_value = serde_json::to_value(sample_release_record(
		"9.0.0",
		"unsupported/v9.0.0",
		"2026-06-03T00:00:00Z",
		Some(&cut_base),
		None,
		Vec::new(),
		"## 9.0.0\n",
	))
	.unwrap();
	unsupported_value["schema_version"] = serde_json::json!("99.0");
	let unsupported_path = root.join(".monochange/releases/unsupported/release.json");
	std::fs::create_dir_all(unsupported_path.parent().unwrap()).unwrap();
	std::fs::write(
		&unsupported_path,
		serde_json::to_string_pretty(&unsupported_value).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): unsupported"]);
	run_git(root, &["tag", "unsupported/v9.0.0"]);
	run_git(root, &["checkout", "main"]);

	let single_tags = vec!["unsupported/v9.0.0".to_string()];
	let single_all_err = collect_unsynced_published_releases_all_cohorts(root, &single_tags)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		single_all_err.contains("unsupported schema_version 99.0"),
		"{single_all_err}"
	);
	let single_banner_err = try_cohort_banner(root, &cut_base, "backend")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		single_banner_err.contains("unsupported schema_version 99.0"),
		"{single_banner_err}"
	);
	assert!(
		collect_unsynced_published_releases(root, &single_tags)
			.await
			.unwrap()
			.is_empty()
	);
	assert!(
		collect_unsynced_published_releases_for_cohort(root, &single_tags, &backend)
			.await
			.unwrap()
			.is_empty()
	);

	// Add valid default and backend releases alongside the unsupported tag
	// (exercises the concurrent JoinSet path).
	run_git(root, &["checkout", "--detach", "main"]);
	let default_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&cut_base),
		None,
		Vec::new(),
		"## 1.1.0\n",
	));
	write_cohort_release_record_and_commit(root, &default_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);

	run_git(root, &["checkout", "--detach", "main"]);
	let mut backend_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"2.0.0",
			"backend/v2.0.0",
			"2026-06-02T00:00:00Z",
			Some(&cut_base),
			None,
			Vec::new(),
			"## 2.0.0\n",
		));
	backend_record.cohort = Some("backend".to_string());
	write_cohort_release_record_and_commit(root, &backend_record, "chore(release): backend 2.0.0");
	run_git(root, &["tag", "backend/v2.0.0"]);
	run_git(root, &["checkout", "main"]);

	let mixed_tags = vec![
		"unsupported/v9.0.0".to_string(),
		"v1.1.0".to_string(),
		"backend/v2.0.0".to_string(),
	];
	let mixed_all_err = collect_unsynced_published_releases_all_cohorts(root, &mixed_tags)
		.await
		.unwrap_err()
		.to_string();
	assert!(
		mixed_all_err.contains("unsupported schema_version 99.0"),
		"{mixed_all_err}"
	);
	let mixed_banner_err = try_cohort_banner(root, &cut_base, "backend")
		.await
		.unwrap_err()
		.to_string();
	assert!(
		mixed_banner_err.contains("unsupported schema_version 99.0"),
		"{mixed_banner_err}"
	);

	let default_valid = collect_unsynced_published_releases(root, &mixed_tags)
		.await
		.unwrap();
	assert_eq!(
		default_valid
			.iter()
			.map(|item| item.tag_name.as_str())
			.collect::<Vec<_>>(),
		vec!["v1.1.0"]
	);

	let backend_valid = collect_unsynced_published_releases_for_cohort(root, &mixed_tags, &backend)
		.await
		.unwrap();
	assert_eq!(
		backend_valid
			.iter()
			.map(|item| item.tag_name.as_str())
			.collect::<Vec<_>>(),
		vec!["backend/v2.0.0"]
	);
}

#[test]
fn cut_execution_context_clears_numbered_refresh_target_when_cohort_changes() {
	let backend = CohortSelector::named("backend").unwrap();
	let sdk = CohortSelector::named("sdk").unwrap();
	let target = VerifiedNumberedCutTarget {
		number: 20,
		head_branch: "monochange/release/backend/v1.0.1".to_string(),
		base_branch: "release/backend/v1.0.1".to_string(),
		head_sha: Some("0000000000000000000000000000000000000020".to_string()),
		metadata: monochange_hosting::cut::CohortCutMetadata {
			cut: monochange_hosting::cut::CutMetadata {
				cut_id: "v1.0.1".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: "release/backend/v1.0.1".to_string(),
				head_branch: "monochange/release/backend/v1.0.1".to_string(),
				cut_base_commit: "1111111111111111111111111111111111111111".to_string(),
				release_commit: None,
				targets: vec!["api@1.0.1".to_string()],
			},
			cohort: Some(monochange_core::cohort::CohortId::new("backend").unwrap()),
		},
	};
	let mut context = CutExecutionContext {
		cohort: Some(backend.clone()),
		cut_base_commit: Some("abc1234".to_string()),
		active_cut_pr_checked: true,
		active_cut_pr: None,
		numbered_refresh_target: Some(target.clone()),
		sticky_banner_body: None,
		untagged_cut: None,
	};

	context.scope_to_cohort(&backend);
	assert_eq!(context.numbered_refresh_target, Some(target));
	assert_eq!(context.cut_base_commit.as_deref(), Some("abc1234"));

	context.scope_to_cohort(&sdk);
	assert_eq!(context.cohort, Some(sdk));
	assert_eq!(context.numbered_refresh_target, None);
	assert_eq!(context.cut_base_commit, None);
	assert!(!context.active_cut_pr_checked);
}

#[tokio::test(flavor = "multi_thread")]
async fn read_unsynced_handoff_blob_reads_exact_bytes_and_rejects_unsafe_entries() {
	let repo = init_git_repo();
	let root = repo.path();

	let exact_contents =
		"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n";
	let handoff_rel = PathBuf::from(".changeset/handoff-0123456789abcdef.md");
	write_and_commit(
		root,
		".changeset/handoff-0123456789abcdef.md",
		exact_contents,
		"add handoff",
	);
	let valid_commit = git_rev(root, "HEAD");

	// Exact bytes including trailing newline are preserved for both 100644 and 100755 blobs.
	let read = read_unsynced_handoff_blob(root, &valid_commit, &handoff_rel)
		.await
		.expect("read exact handoff blob");
	assert_eq!(read, exact_contents);

	// A path that resolves to the same workspace file but differs from the
	// normalized Git entry path must be refused as a mismatched regular blob.
	let dot_path_err = read_unsynced_handoff_blob(
		root,
		&valid_commit,
		Path::new("./.changeset/handoff-0123456789abcdef.md"),
	)
	.await
	.expect_err("dot-prefixed Git path mismatch must be refused")
	.to_string();
	assert!(
		dot_path_err.contains("expected a regular file blob")
			&& dot_path_err.contains("found `100644 blob`"),
		"{dot_path_err}"
	);

	run_git(
		root,
		&[
			"update-index",
			"--chmod=+x",
			".changeset/handoff-0123456789abcdef.md",
		],
	);
	run_git(root, &["commit", "-m", "mark handoff executable"]);
	let exec_commit = git_rev(root, "HEAD");
	let read_exec = read_unsynced_handoff_blob(root, &exec_commit, &handoff_rel)
		.await
		.expect("read 100755 executable handoff blob");
	assert_eq!(read_exec, exact_contents);

	// Invalid commit SHA exercises the `git ls-tree` failure path.
	let invalid_commit_err = read_unsynced_handoff_blob(
		root,
		"deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
		&handoff_rel,
	)
	.await
	.expect_err("invalid commit must fail")
	.to_string();
	assert!(
		invalid_commit_err.contains("failed to inspect handoff changeset"),
		"{invalid_commit_err}"
	);

	// Missing blob fails clearly.
	let missing_err = read_unsynced_handoff_blob(
		root,
		&valid_commit,
		Path::new(".changeset/handoff-ffffffffffffffff.md"),
	)
	.await
	.expect_err("missing blob must fail")
	.to_string();
	assert!(missing_err.contains("was not found"), "{missing_err}");

	// Traversal path fails before touching git.
	assert!(
		read_unsynced_handoff_blob(root, &valid_commit, Path::new("../outside.md"))
			.await
			.is_err()
	);

	// Directory/tree entry fails clearly.
	let tree_err = read_unsynced_handoff_blob(root, &valid_commit, Path::new(".changeset"))
		.await
		.expect_err("tree entry must fail")
		.to_string();
	assert!(
		tree_err.contains("expected a regular file blob"),
		"{tree_err}"
	);

	// Non-UTF-8 blob fails clearly.
	std::fs::write(
		root.join(".changeset/handoff-1111111111111111.md"),
		[0xff_u8, 0xfe, 0x00],
	)
	.expect("write invalid utf8");
	run_git(root, &["add", ".changeset/handoff-1111111111111111.md"]);
	run_git(root, &["commit", "-m", "add binary blob"]);
	let binary_commit = git_rev(root, "HEAD");
	let utf8_err = read_unsynced_handoff_blob(
		root,
		&binary_commit,
		Path::new(".changeset/handoff-1111111111111111.md"),
	)
	.await
	.expect_err("binary blob must fail")
	.to_string();
	assert!(utf8_err.contains("not valid UTF-8"), "{utf8_err}");

	// Symlink (120000) blob in git tree is rejected.
	#[cfg(unix)]
	{
		std::os::unix::fs::symlink(
			"../README.md",
			root.join(".changeset/handoff-2222222222222222.md"),
		)
		.expect("create symlink");
		run_git(root, &["add", ".changeset/handoff-2222222222222222.md"]);
		run_git(root, &["commit", "-m", "add symlink handoff"]);
		let symlink_commit = git_rev(root, "HEAD");
		let symlink_err = read_unsynced_handoff_blob(
			root,
			&symlink_commit,
			Path::new(".changeset/handoff-2222222222222222.md"),
		)
		.await
		.expect_err("git symlink blob must fail")
		.to_string();
		assert!(
			symlink_err.contains("expected a regular file blob"),
			"{symlink_err}"
		);
	}
}

#[test]
fn durable_consumed_changeset_paths_on_disk_reads_records_and_errors_on_corrupt_or_unreadable() {
	let dir = tempdir().expect("tempdir");
	let root = dir.path();

	// Missing `.monochange/releases` returns empty.
	assert!(
		durable_consumed_changeset_paths_on_disk(root)
			.expect("missing releases dir")
			.is_empty()
	);

	// Entries without `release.json` (plain files or empty dirs) and old records
	// omitting `deleted_changesets` are allowed.
	let rel_a = root.join(".monochange/releases/frontend-aaaa/release.json");
	std::fs::create_dir_all(rel_a.parent().expect("parent")).expect("mkdir");
	std::fs::write(
		&rel_a,
		serde_json::json!({
			"deleted_changesets": [
				".changeset/handoff-0123456789abcdef.md",
				root.join(".changeset/handoff-fedcba9876543210.md"),
				"../escape.md"
			]
		})
		.to_string(),
	)
	.expect("write record a");
	std::fs::write(root.join(".monochange/releases/README.md"), "notes").expect("write readme");
	std::fs::create_dir_all(root.join(".monochange/releases/empty-entry")).expect("mkdir empty");
	let legacy = root.join(".monochange/releases/legacy-bbbb/release.json");
	std::fs::create_dir_all(legacy.parent().expect("parent")).expect("mkdir legacy");
	std::fs::write(&legacy, "{}").expect("write legacy record without deleted_changesets");

	let consumed =
		durable_consumed_changeset_paths_on_disk(root).expect("valid durable records should parse");
	assert_eq!(
		consumed,
		BTreeSet::from([
			PathBuf::from(".changeset/handoff-0123456789abcdef.md"),
			PathBuf::from(".changeset/handoff-fedcba9876543210.md"),
		])
	);

	// Malformed `release.json` returns an actionable error instead of silently
	// treating it as unconsumed.
	let corrupt = root.join(".monochange/releases/corrupt/release.json");
	std::fs::create_dir_all(corrupt.parent().expect("parent")).expect("mkdir corrupt");
	std::fs::write(&corrupt, "not json").expect("write corrupt");
	let parse_err = durable_consumed_changeset_paths_on_disk(root)
		.expect_err("corrupt release.json must error")
		.to_string();
	assert!(
		parse_err.contains("failed to parse durable release record")
			&& parse_err.contains("corrupt/release.json"),
		"{parse_err}"
	);
	std::fs::remove_dir_all(corrupt.parent().expect("parent")).expect("cleanup corrupt");

	// Unreadable `release.json` (directory at the file path) returns an actionable IO error.
	let unreadable = root.join(".monochange/releases/unreadable/release.json");
	std::fs::create_dir_all(&unreadable).expect("mkdir unreadable release.json");
	let io_err = durable_consumed_changeset_paths_on_disk(root)
		.expect_err("unreadable release.json must error")
		.to_string();
	assert!(
		io_err.contains("failed to read durable release record")
			&& io_err.contains("unreadable/release.json"),
		"{io_err}"
	);

	// `.monochange/releases` being a regular file instead of a directory returns
	// an actionable IO error rather than silently treating it as empty.
	let file_dir = tempdir().expect("file_dir tempdir");
	let file_root = file_dir.path();
	std::fs::create_dir_all(file_root.join(".monochange")).expect("mkdir .monochange");
	std::fs::write(file_root.join(".monochange/releases"), "not a directory")
		.expect("write regular file at .monochange/releases");
	let dir_err = durable_consumed_changeset_paths_on_disk(file_root)
		.expect_err(".monochange/releases file must error")
		.to_string();
	assert!(
		dir_err.contains("failed to read durable release records directory")
			&& dir_err.contains(".monochange/releases"),
		"{dir_err}"
	);
}

#[allow(clippy::too_many_arguments)]
fn sample_package_cohort_record(
	package_id: &str,
	version: &str,
	tag_name: &str,
	created_at: &str,
	cut_base_commit: Option<&str>,
	synced_from_commit: Option<&str>,
	deleted_changesets: Vec<PathBuf>,
	changelog_path: &str,
	rendered_changelog: &str,
	cohort: Option<&str>,
	handoff_changesets: Vec<&str>,
) -> monochange_core::cohort::CohortReleaseRecord {
	let mut versions = BTreeMap::new();
	versions.insert(package_id.to_string(), version.to_string());
	let record = ReleaseRecord {
		schema_version: monochange_core::RELEASE_RECORD_SCHEMA_VERSION.to_string(),
		kind: monochange_core::RELEASE_RECORD_KIND.to_string(),
		created_at: created_at.to_string(),
		command: "release-pr".to_string(),
		version: Some(version.to_string()),
		versions,
		release_targets: vec![ReleaseRecordTarget {
			id: package_id.to_string(),
			kind: ReleaseOwnerKind::Package,
			version: version.to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Namespaced,
			tag_name: tag_name.to_string(),
			members: Vec::new(),
			rendered_title: tag_name.to_string(),
			rendered_changelog_title: version.to_string(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec![package_id.to_string()],
		changed_files: vec![
			PathBuf::from(format!("crates/{package_id}/Cargo.toml")),
			PathBuf::from(changelog_path),
		],
		package_publications: Vec::new(),
		updated_changelogs: vec![PathBuf::from(changelog_path)],
		deleted_changesets,
		changesets: Vec::new(),
		changelogs: vec![ReleaseManifestChangelog {
			owner_id: package_id.to_string(),
			owner_kind: ReleaseOwnerKind::Package,
			output: "default".to_string(),
			stream: "default".to_string(),
			path: PathBuf::from(changelog_path),
			format: ChangelogFormat::Monochange,
			notes: monochange_core::ReleaseNotesDocument {
				title: version.to_string(),
				summary: Vec::new(),
				sections: Vec::new(),
			},
			rendered: rendered_changelog.to_string(),
		}],
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		cut_base_commit: cut_base_commit.map(ToString::to_string),
		synced_from_commit: synced_from_commit.map(ToString::to_string),
		provider: None,
	};
	monochange_core::cohort::CohortReleaseRecord {
		record,
		cohort: cohort.map(ToString::to_string),
		handoff_changesets: handoff_changesets
			.into_iter()
			.map(ToString::to_string)
			.collect(),
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_selects_mixed_named_and_default_cohorts_with_same_version_aliases_and_untagged_from()
 {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();

	for package in ["api", "sdk-core", "tool"] {
		write_and_commit(
			root,
			&format!("crates/{package}/src/lib.rs"),
			"pub fn ok() {}\n",
			&format!("chore: add {package} src"),
		);
		write_and_commit(
			root,
			&format!("crates/{package}/CHANGELOG.md"),
			"# Changelog\n\n## 1.0.0\n\n- Initial\n",
			&format!("docs: initial {package} changelog"),
		);
	}
	commit_files(
		root,
		&[
			(".changeset/tool.md", &changeset("tool")),
			(".changeset/api.md", &changeset("api")),
			(".changeset/sdk.md", &changeset("sdk-core")),
		],
	);

	// A merged release commit on main (no on-disk synced_from_commit marker)
	// verifies explicit --from skips already-merged release commits.
	let merged_record = sample_package_cohort_record(
		"tool",
		"1.0.0",
		"v1.0.0",
		"2026-05-01T00:00:00Z",
		None,
		None,
		Vec::new(),
		"crates/tool/CHANGELOG.md",
		"## 1.0.0\n\n- Initial\n",
		None,
		Vec::new(),
	);
	let merged_commit =
		write_cohort_release_record_and_commit(root, &merged_record, "chore(release): v1.0.0");
	run_git(root, &["tag", "v1.0.0"]);
	let base_commit = git_rev(root, "HEAD");

	// 1. Default cohort release at 1.1.0 with an alias tag and a follow-up commit.
	run_git(root, &["checkout", "-b", "release/v1.1.0", &base_commit]);
	let default_record = sample_package_cohort_record(
		"tool",
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		vec![PathBuf::from(".changeset/tool.md")],
		"crates/tool/CHANGELOG.md",
		"## 1.1.0\n\n- Tool release\n",
		None,
		Vec::new(),
	);
	let default_commit =
		write_cohort_release_record_and_commit(root, &default_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);
	run_git(root, &["tag", "-a", "v1", "-m", "default floating alias"]);
	write_and_commit(root, "docs/tool-followup.txt", "extra\n", "docs: follow-up");
	run_git(root, &["tag", "v1.1.0-followup"]);

	// 2. Named `backend` cohort release on the SAME semantic version 1.1.0 and
	// SAME timestamp (tie-broken by tag_name), with an alias tag and handoff metadata.
	run_git(
		root,
		&["checkout", "-b", "release/backend/v1.1.0", &base_commit],
	);
	let handoff = write_handoff(root, "sdk-core", "api", "1.1.0");
	let backend_record = sample_package_cohort_record(
		"api",
		"1.1.0",
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		vec![PathBuf::from(".changeset/api.md")],
		"crates/api/CHANGELOG.md",
		"## 1.1.0\n\n- Backend release\n",
		Some("backend"),
		vec![handoff.as_str()],
	);
	let backend_commit = write_cohort_release_record_and_commit(
		root,
		&backend_record,
		"chore(release): backend v1.1.0",
	);
	run_git(root, &["tag", "backend/v1.1.0"]);
	run_git(root, &["tag", "backend/v1"]);

	// 3. Untagged named `sdk-release` cohort release also on version 1.1.0.
	run_git(
		root,
		&["checkout", "-b", "release/sdk-release/v1.1.0", &base_commit],
	);
	let sdk_record = sample_package_cohort_record(
		"sdk-core",
		"1.1.0",
		"sdk-release/v1.1.0",
		"2026-06-02T00:00:00Z",
		Some(&base_commit),
		None,
		vec![PathBuf::from(".changeset/sdk.md")],
		"crates/sdk-core/CHANGELOG.md",
		"## 1.1.0\n\n- SDK release\n",
		Some("sdk-release"),
		Vec::new(),
	);
	let untagged_sdk_commit = write_cohort_release_record_and_commit(
		root,
		&sdk_record,
		"chore(release): sdk-release v1.1.0",
	);

	run_git(root, &["checkout", "main"]);
	write_and_commit(root, "README.md", "advance main\n", "docs: advance main");

	let config = monochange_config::load_workspace_configuration_with_cohorts(root)
		.expect("load cohort workspace config");
	assert!(config.has_cohorts());

	// Explicit --from pointing at an alias tag deduplicates against automatic discovery.
	let alias_dry = execute_sync_release(
		root,
		&config,
		Some("backend/v1"),
		Some(SyncMode::SemanticPr),
		true,
	)
	.await
	.expect("dry-run with alias --from");
	assert_eq!(alias_dry.status, "dry_run");
	assert_eq!(alias_dry.synced_tags, vec!["backend/v1.1.0", "v1.1.0"]);
	assert_eq!(
		alias_dry.synced_commits,
		vec![backend_commit.clone(), default_commit.clone()]
	);

	// Explicit --from pointing at an already-merged commit is skipped cleanly.
	let merged_dry = execute_sync_release(
		root,
		&config,
		Some("v1.0.0"),
		Some(SyncMode::SemanticPr),
		true,
	)
	.await
	.expect("dry-run with merged --from");
	assert_eq!(merged_dry.synced_tags, vec!["backend/v1.1.0", "v1.1.0"]);
	assert!(!merged_dry.synced_commits.contains(&merged_commit));

	// Coalesced sync with untagged named --from includes default + backend + sdk-release.
	let report = execute_sync_release(
		root,
		&config,
		Some(&untagged_sdk_commit),
		Some(SyncMode::SemanticPr),
		false,
	)
	.await
	.expect("coalesced multi-cohort sync");
	assert_eq!(report.status, "completed");
	assert_eq!(
		report.synced_tags,
		vec!["backend/v1.1.0", "v1.1.0", untagged_sdk_commit.as_str()]
	);
	assert_eq!(
		report.synced_commits,
		vec![
			backend_commit.clone(),
			default_commit.clone(),
			untagged_sdk_commit.clone(),
		]
	);

	// All three changesets deleted, changelogs replayed, manifests bumped to 1.1.0.
	assert!(!root.join(".changeset/tool.md").exists());
	assert!(!root.join(".changeset/api.md").exists());
	assert!(!root.join(".changeset/sdk.md").exists());
	assert!(root.join(&handoff).is_file());
	assert_eq!(
		report.created_handoff_changesets,
		vec![PathBuf::from(&handoff)]
	);
	for package in ["api", "sdk-core", "tool"] {
		let cargo_toml =
			std::fs::read_to_string(root.join(format!("crates/{package}/Cargo.toml"))).unwrap();
		assert!(
			cargo_toml.contains("version = \"1.1.0\""),
			"{package} Cargo.toml not bumped: {cargo_toml}"
		);
		let changelog =
			std::fs::read_to_string(root.join(format!("crates/{package}/CHANGELOG.md"))).unwrap();
		assert!(
			changelog.contains("## 1.1.0"),
			"{package} CHANGELOG.md missing 1.1.0: {changelog}"
		);
	}

	// Each cohort record lands at its own ReleasePaths::from_record_for_cohort path
	// and preserves cohort + handoff metadata.
	let expected_default_path = cohort_record_relative_path(root, &default_record);
	let expected_backend_path = cohort_record_relative_path(root, &backend_record);
	let expected_sdk_path = cohort_record_relative_path(root, &sdk_record);
	assert_eq!(
		report.synced_record_paths,
		vec![
			expected_backend_path.clone(),
			expected_default_path.clone(),
			expected_sdk_path.clone(),
		]
	);

	let synced_backend = monochange_core::cohort::parse_cohort_release_record_json(
		&std::fs::read_to_string(root.join(&expected_backend_path)).unwrap(),
	)
	.unwrap();
	assert_eq!(synced_backend.cohort.as_deref(), Some("backend"));
	assert_eq!(
		synced_backend.record.synced_from_commit.as_deref(),
		Some(backend_commit.as_str())
	);
	assert_eq!(synced_backend.handoff_changesets, vec![handoff.clone()]);

	let synced_default = monochange_core::cohort::parse_cohort_release_record_json(
		&std::fs::read_to_string(root.join(&expected_default_path)).unwrap(),
	)
	.unwrap();
	assert_eq!(synced_default.cohort, None);
	assert_eq!(
		synced_default.record.synced_from_commit.as_deref(),
		Some(default_commit.as_str())
	);

	let synced_sdk = monochange_core::cohort::parse_cohort_release_record_json(
		&std::fs::read_to_string(root.join(&expected_sdk_path)).unwrap(),
	)
	.unwrap();
	assert_eq!(synced_sdk.cohort.as_deref(), Some("sdk-release"));
	assert_eq!(
		synced_sdk.record.synced_from_commit.as_deref(),
		Some(untagged_sdk_commit.as_str())
	);

	// Repeat sync is a clean no-op for automatic discovery, untagged named --from,
	// tagged named --from, alias --from, and already-merged --from.
	for repeat_from in [
		None,
		Some(untagged_sdk_commit.as_str()),
		Some("backend/v1.1.0"),
		Some("backend/v1"),
		Some("v1"),
		Some("v1.0.0"),
	] {
		let repeat = execute_sync_release(
			root,
			&config,
			repeat_from,
			Some(SyncMode::SemanticPr),
			false,
		)
		.await
		.unwrap_or_else(|error| panic!("repeat sync ({repeat_from:?}) failed: {error}"));
		assert_eq!(repeat.status, "up_to_date", "from={repeat_from:?}");
		assert!(repeat.changed_files.is_empty(), "from={repeat_from:?}");
	}

	// Commit the coalesced multi-cohort sync onto main, then verify `--from HEAD`
	// rejects the coalesced sync-only commit.
	commit_sync_release_local(
		root,
		&report,
		&CommitMessage {
			subject: "chore(release): sync multi-cohort releases".to_string(),
			body: None,
		},
		false,
		false,
	)
	.await
	.expect("commit coalesced sync");

	let sync_only_err = execute_sync_release(
		root,
		&config,
		Some("HEAD"),
		Some(SyncMode::SemanticPr),
		false,
	)
	.await
	.expect_err("coalesced sync commit must be rejected by --from")
	.to_string();
	assert!(
		sync_only_err.contains("already a synced bookkeeping record commit"),
		"{sync_only_err}"
	);
}

fn sample_cohort_monochange_toml() -> String {
	format!(
		"{}\n[package.api]\npath = \"crates/api\"\ntype = \"cargo\"\n\n[cohort.backend]\nmembers = [\"api\"]\n",
		sample_monochange_toml(false)
	)
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_keeps_named_and_default_records_distinct_when_targets_and_version_match()
 {
	let repo = init_git_repo();
	let root = repo.path();

	write_and_commit(
		root,
		"monochange.toml",
		&sample_cohort_monochange_toml(),
		"chore: add cohort monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add Cargo.toml",
	);
	write_and_commit(
		root,
		"crates/api/Cargo.toml",
		"[package]\nname = \"api\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add api Cargo.toml",
	);
	let base_commit = git_rev(root, "HEAD");

	// Tagged default release for `core@1.1.0`.
	run_git(root, &["checkout", "-b", "release/v1.1.0", &base_commit]);
	let default_record = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 1.1.0\n\n- Default release\n",
	));
	let default_commit =
		write_cohort_release_record_and_commit(root, &default_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);

	// Untagged named `backend` release with the EXACT SAME target id (`core`) and
	// semantic version (`1.1.0`), ensuring --from shares ReleasePaths::from_record_for_cohort.
	run_git(
		root,
		&["checkout", "-b", "release/backend/v1.1.0", &base_commit],
	);
	let mut named_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"1.1.0",
			"backend/v1.1.0",
			"2026-06-02T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 1.1.0\n\n- Backend release\n",
		));
	named_record.cohort = Some("backend".to_string());
	let named_commit = write_cohort_release_record_and_commit(
		root,
		&named_record,
		"chore(release): backend v1.1.0",
	);

	run_git(root, &["checkout", "main"]);
	let config =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load config");
	assert!(config.has_cohorts());

	let report = execute_sync_release(
		root,
		&config,
		Some(&named_commit),
		Some(SyncMode::BookkeepingOnly),
		false,
	)
	.await
	.expect("sync matching version across default and named cohort");
	assert_eq!(report.status, "completed");

	let default_path = cohort_record_relative_path(root, &default_record);
	let named_path = cohort_record_relative_path(root, &named_record);
	assert_ne!(default_path, named_path);
	assert_eq!(
		report.synced_record_paths,
		vec![default_path.clone(), named_path.clone()]
	);

	let parsed_default = monochange_core::cohort::parse_cohort_release_record_json(
		&std::fs::read_to_string(root.join(&default_path)).unwrap(),
	)
	.unwrap();
	assert_eq!(parsed_default.cohort, None);
	assert_eq!(
		parsed_default.record.synced_from_commit.as_deref(),
		Some(default_commit.as_str())
	);

	let parsed_named = monochange_core::cohort::parse_cohort_release_record_json(
		&std::fs::read_to_string(root.join(&named_path)).unwrap(),
	)
	.unwrap();
	assert_eq!(parsed_named.cohort.as_deref(), Some("backend"));
	assert_eq!(
		parsed_named.record.synced_from_commit.as_deref(),
		Some(named_commit.as_str())
	);

	// Repeat sync skips both the tagged default record and the untagged named record.
	let repeat = execute_sync_release(
		root,
		&config,
		Some(&named_commit),
		Some(SyncMode::BookkeepingOnly),
		false,
	)
	.await
	.expect("repeat sync");
	assert_eq!(repeat.status, "up_to_date");
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_rejects_malformed_ambiguous_ancestor_and_sync_only_refs_before_mutation()
 {
	let repo = init_git_repo();
	let root = repo.path();

	write_and_commit(
		root,
		"monochange.toml",
		&sample_cohort_monochange_toml(),
		"chore: add cohort monochange.toml",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add Cargo.toml",
	);
	write_and_commit(
		root,
		"crates/api/Cargo.toml",
		"[package]\nname = \"api\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
		"chore: add api Cargo.toml",
	);
	write_and_commit(
		root,
		"src/lib.rs",
		"pub fn hello() {}\n",
		"chore: add src/lib.rs",
	);
	write_and_commit(
		root,
		"CHANGELOG.md",
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
		"docs: initial changelog",
	);
	write_and_commit(
		root,
		".changeset/pending.md",
		"---\ncore: minor\n---\nPending release change\n",
		"feat: add pending changeset",
	);
	let base_commit = git_rev(root, "HEAD");

	// Valid unsynced release `v1.1.0` that WOULD mutate disk if validation did not fail closed.
	run_git(root, &["checkout", "-b", "release/v1.1.0", &base_commit]);
	let valid_record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		vec![PathBuf::from(".changeset/pending.md")],
		"## 1.1.0\n\n- Valid release\n",
	);
	write_release_record_and_commit(root, &valid_record, "chore(release): v1.1.0");
	let valid_commit = git_rev(root, "HEAD");
	run_git(root, &["tag", "v1.1.0"]);

	// 1. Named cohort release followed by a follow-up commit (ancestor at distance 1).
	run_git(
		root,
		&["checkout", "-b", "release/backend/v1.2.0", &base_commit],
	);
	let mut named_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"1.2.0",
			"backend/v1.2.0",
			"2026-06-02T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 1.2.0\n",
		));
	named_record.cohort = Some("backend".to_string());
	write_cohort_release_record_and_commit(root, &named_record, "chore(release): backend v1.2.0");
	write_and_commit(root, "docs/followup.txt", "extra\n", "docs: follow-up");
	let named_followup_commit = git_rev(root, "HEAD");

	// 2. Commit with malformed JSON release record and no ancestor release.
	run_git(
		root,
		&["checkout", "-b", "bad/malformed-json", &base_commit],
	);
	let malformed_path = root.join(".monochange/releases/malformed/release.json");
	std::fs::create_dir_all(malformed_path.parent().unwrap()).unwrap();
	std::fs::write(&malformed_path, "{ not valid json").unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore: malformed release json"]);
	let malformed_json_commit = git_rev(root, "HEAD");

	// 3. Commit with invalid cohort id (`../escape`).
	run_git(
		root,
		&["checkout", "-b", "bad/invalid-cohort", &base_commit],
	);
	let mut invalid_cohort_record =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"1.3.0",
			"bad/v1.3.0",
			"2026-06-03T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 1.3.0\n",
		));
	invalid_cohort_record.cohort = Some("../escape".to_string());
	let invalid_cohort_path = root.join(".monochange/releases/invalid-cohort/release.json");
	std::fs::create_dir_all(invalid_cohort_path.parent().unwrap()).unwrap();
	std::fs::write(
		&invalid_cohort_path,
		serde_json::to_string_pretty(&invalid_cohort_record).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore: invalid cohort id"]);
	let invalid_cohort_commit = git_rev(root, "HEAD");

	// 4. Commit with unsupported schema_version.
	run_git(root, &["checkout", "-b", "bad/unsupported", &base_commit]);
	let mut unsupported_value = serde_json::to_value(sample_release_record(
		"9.0.0",
		"v9.0.0",
		"2026-06-04T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 9.0.0\n",
	))
	.unwrap();
	unsupported_value["schema_version"] = serde_json::json!("99.0");
	let unsupported_path = root.join(".monochange/releases/unsupported/release.json");
	std::fs::create_dir_all(unsupported_path.parent().unwrap()).unwrap();
	std::fs::write(
		&unsupported_path,
		serde_json::to_string_pretty(&unsupported_value).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore: unsupported schema"]);
	let unsupported_commit = git_rev(root, "HEAD");

	// 5. Ambiguous commit with both default and named non-sync records.
	run_git(root, &["checkout", "-b", "bad/ambiguous", &base_commit]);
	let ambig_default = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.4.0",
		"v1.4.0",
		"2026-06-05T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 1.4.0\n",
	));
	let mut ambig_backend =
		monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
			"1.4.0",
			"backend/v1.4.0",
			"2026-06-05T00:00:00Z",
			Some(&base_commit),
			None,
			Vec::new(),
			"## 1.4.0\n",
		));
	ambig_backend.cohort = Some("backend".to_string());
	let ambig_default_path = root.join(cohort_record_relative_path(root, &ambig_default));
	let ambig_backend_path = root.join(cohort_record_relative_path(root, &ambig_backend));
	std::fs::create_dir_all(ambig_default_path.parent().unwrap()).unwrap();
	std::fs::create_dir_all(ambig_backend_path.parent().unwrap()).unwrap();
	std::fs::write(
		&ambig_default_path,
		serde_json::to_string_pretty(&ambig_default).unwrap(),
	)
	.unwrap();
	std::fs::write(
		&ambig_backend_path,
		serde_json::to_string_pretty(&ambig_backend).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore: ambiguous mixed cohorts"]);
	let ambiguous_commit = git_rev(root, "HEAD");

	// 6. Sync-only commit for a named cohort on a separate branch.
	run_git(root, &["checkout", "-b", "bad/sync-only", &base_commit]);
	let mut sync_only = monochange_core::cohort::CohortReleaseRecord::from(sample_release_record(
		"1.5.0",
		"backend/v1.5.0",
		"2026-06-06T00:00:00Z",
		Some(&base_commit),
		Some(&valid_commit),
		Vec::new(),
		"## 1.5.0\n",
	));
	sync_only.cohort = Some("backend".to_string());
	let sync_only_commit =
		write_cohort_release_record_and_commit(root, &sync_only, "chore(release): sync backend");

	run_git(root, &["checkout", "main"]);
	let config =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load config");
	assert!(config.has_cohorts());

	let assert_unmutated = || {
		assert!(root.join(".changeset/pending.md").is_file());
		let cargo_toml = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
		assert!(cargo_toml.contains("version = \"1.0.0\""));
		let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
		assert!(!changelog.contains("## 1.1.0"));
		assert!(!root.join(".monochange/releases").exists());
	};

	let cases: Vec<(&str, &str)> = vec![
		("no-such-ref", "could not resolve ref"),
		(
			named_followup_commit.as_str(),
			"at distance 1; `sync-release` requires a release commit or tag",
		),
		(
			malformed_json_commit.as_str(),
			"no monochange release record found in first-parent ancestry",
		),
		(invalid_cohort_commit.as_str(), "invalid cohort id"),
		(
			unsupported_commit.as_str(),
			"unsupported schema_version 99.0",
		),
		(
			ambiguous_commit.as_str(),
			"release records for more than one cohort",
		),
		(
			sync_only_commit.as_str(),
			"already a synced bookkeeping record commit",
		),
	];

	for (from_ref, expected_error) in cases {
		let error = execute_sync_release(
			root,
			&config,
			Some(from_ref),
			Some(SyncMode::SemanticPr),
			false,
		)
		.await
		.expect_err(&format!("expected `{from_ref}` to be rejected"))
		.to_string();
		assert!(
			error.contains(expected_error),
			"from_ref={from_ref}: expected `{expected_error}`, got `{error}`"
		);
		assert_unmutated();
	}

	// An unmerged tag pointing at an ambiguous commit also fails closed before
	// mutating any other valid unsynced release.
	run_git(root, &["tag", "ambiguous/v1.4.0", &ambiguous_commit]);
	let tagged_ambig_err =
		execute_sync_release(root, &config, None, Some(SyncMode::SemanticPr), false)
			.await
			.expect_err("ambiguous tagged commit must reject before mutation")
			.to_string();
	assert!(
		tagged_ambig_err.contains("release records for more than one cohort"),
		"{tagged_ambig_err}"
	);
	assert_unmutated();

	// Removing the ambiguous tag lets the valid unsynced release sync cleanly.
	run_git(root, &["tag", "-d", "ambiguous/v1.4.0"]);
	let report = execute_sync_release(root, &config, None, Some(SyncMode::SemanticPr), false)
		.await
		.expect("valid sync after removing ambiguous tag");
	assert_eq!(report.status, "completed");
	assert_eq!(report.synced_tags, vec!["v1.1.0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_sync_release_preserves_legacy_behavior_without_cohorts_and_enables_strict_selection_with_cohorts()
 {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();

	for package in ["api", "tool"] {
		write_and_commit(
			root,
			&format!("crates/{package}/src/lib.rs"),
			"pub fn ok() {}\n",
			&format!("chore: add {package} src"),
		);
		write_and_commit(
			root,
			&format!("crates/{package}/CHANGELOG.md"),
			"# Changelog\n\n## 1.0.0\n\n- Initial\n",
			&format!("docs: initial {package} changelog"),
		);
	}
	commit_files(
		root,
		&[
			(".changeset/tool.md", &changeset("tool")),
			(".changeset/api.md", &changeset("api")),
		],
	);
	let base_commit = git_rev(root, "HEAD");

	// 1. Valid unsynced default release `v1.1.0`.
	run_git(root, &["checkout", "-b", "release/v1.1.0", &base_commit]);
	let default_record = sample_package_cohort_record(
		"tool",
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		Some(&base_commit),
		None,
		vec![PathBuf::from(".changeset/tool.md")],
		"crates/tool/CHANGELOG.md",
		"## 1.1.0\n\n- Tool release\n",
		None,
		Vec::new(),
	);
	write_cohort_release_record_and_commit(root, &default_record, "chore(release): v1.1.0");
	run_git(root, &["tag", "v1.1.0"]);

	// 2. Valid unsynced named `backend` release `backend/v1.1.0`.
	run_git(
		root,
		&["checkout", "-b", "release/backend/v1.1.0", &base_commit],
	);
	let backend_record = sample_package_cohort_record(
		"api",
		"1.1.0",
		"backend/v1.1.0",
		"2026-06-02T00:00:00Z",
		Some(&base_commit),
		None,
		vec![PathBuf::from(".changeset/api.md")],
		"crates/api/CHANGELOG.md",
		"## 1.1.0\n\n- Backend release\n",
		Some("backend"),
		Vec::new(),
	);
	write_cohort_release_record_and_commit(root, &backend_record, "chore(release): backend v1.1.0");
	run_git(root, &["tag", "backend/v1.1.0"]);

	// 3. Unrelated unmerged tag with an unsupported schema version.
	run_git(
		root,
		&["checkout", "-b", "release/unsupported", &base_commit],
	);
	let mut unsupported_value = serde_json::to_value(sample_release_record(
		"9.0.0",
		"unsupported/v9.0.0",
		"2026-06-03T00:00:00Z",
		Some(&base_commit),
		None,
		Vec::new(),
		"## 9.0.0\n",
	))
	.unwrap();
	unsupported_value["schema_version"] = serde_json::json!("99.0");
	let unsupported_path = root.join(".monochange/releases/unsupported/release.json");
	std::fs::create_dir_all(unsupported_path.parent().unwrap()).unwrap();
	std::fs::write(
		&unsupported_path,
		serde_json::to_string_pretty(&unsupported_value).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): unsupported"]);
	run_git(root, &["tag", "unsupported/v9.0.0"]);

	run_git(root, &["checkout", "main"]);

	// Load both configured (with `[cohort.*]`) and unconfigured (without `[cohort.*]`)
	// views over the exact same mixed and malformed tag history.
	let configured =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load cohort");
	assert!(configured.has_cohorts());

	let (without_cohorts, _) = COHORT_BANNER_CONFIG.split_once("[cohort.backend]").unwrap();
	std::fs::write(root.join("monochange.toml"), without_cohorts).unwrap();
	let unconfigured = monochange_config::load_workspace_configuration_with_cohorts(root)
		.expect("load unconfigured");
	assert!(!unconfigured.has_cohorts());
	std::fs::write(root.join("monochange.toml"), COHORT_BANNER_CONFIG).unwrap();

	// Unconfigured workspace preserves legacy default-only behavior:
	// - skips the unrelated unsupported tag leniently
	// - ignores the named `backend` release record
	// - syncs only the `default` release `v1.1.0`
	let legacy_report =
		execute_sync_release(root, &unconfigured, None, Some(SyncMode::SemanticPr), false)
			.await
			.expect("unconfigured repo should ignore unsupported and named tags");
	assert_eq!(legacy_report.status, "completed");
	assert_eq!(legacy_report.synced_tags, vec!["v1.1.0"]);
	assert!(!root.join(".changeset/tool.md").exists());
	assert!(root.join(".changeset/api.md").is_file());
	assert!(
		std::fs::read_to_string(root.join("crates/tool/Cargo.toml"))
			.unwrap()
			.contains("version = \"1.1.0\"")
	);
	assert!(
		std::fs::read_to_string(root.join("crates/api/Cargo.toml"))
			.unwrap()
			.contains("version = \"1.0.0\"")
	);

	// Unconfigured explicit `--from` remains default-only and rejects named-only refs.
	let legacy_named_err = execute_sync_release(
		root,
		&unconfigured,
		Some("backend/v1.1.0"),
		Some(SyncMode::SemanticPr),
		false,
	)
	.await
	.expect_err("unconfigured --from must stay default-only")
	.to_string();
	assert!(
		legacy_named_err.contains("no monochange release record found in first-parent ancestry"),
		"{legacy_named_err}"
	);

	// Unconfigured explicit `--from` on an already-synced default release keeps
	// prior reapplication semantics rather than skipping as `up_to_date`.
	let legacy_reapply = execute_sync_release(
		root,
		&unconfigured,
		Some("v1.1.0"),
		Some(SyncMode::BookkeepingOnly),
		false,
	)
	.await
	.expect("unconfigured explicit --from keeps prior reapplication semantics");
	assert_eq!(legacy_reapply.status, "completed");
	assert_eq!(legacy_reapply.synced_tags, vec!["v1.1.0"]);

	// Reset working tree to clean `main` so configured sync runs on the exact same
	// starting state and tag history.
	run_git(root, &["checkout", "--", "."]);
	let releases_dir = root.join(".monochange/releases");
	if releases_dir.exists() {
		std::fs::remove_dir_all(&releases_dir).unwrap();
	}

	// Configured workspace fails closed on the unsupported tag before mutating disk.
	let configured_err =
		execute_sync_release(root, &configured, None, Some(SyncMode::SemanticPr), false)
			.await
			.expect_err("configured repo must fail closed on unsupported tag")
			.to_string();
	assert!(
		configured_err.contains("unsupported schema_version 99.0"),
		"{configured_err}"
	);
	assert!(root.join(".changeset/tool.md").is_file());
	assert!(root.join(".changeset/api.md").is_file());
	assert!(!root.join(".monochange/releases").exists());

	// Removing the unsupported tag lets configured sync select both default and named
	// releases, and explicit `--from` skips already-synced commits on repeat sync.
	run_git(root, &["tag", "-d", "unsupported/v9.0.0"]);
	let configured_report =
		execute_sync_release(root, &configured, None, Some(SyncMode::SemanticPr), false)
			.await
			.expect("configured repo syncs both default and named releases");
	assert_eq!(configured_report.status, "completed");
	assert_eq!(
		configured_report.synced_tags,
		vec!["v1.1.0", "backend/v1.1.0"]
	);
	assert!(
		std::fs::read_to_string(root.join("crates/tool/Cargo.toml"))
			.unwrap()
			.contains("version = \"1.1.0\"")
	);
	assert!(
		std::fs::read_to_string(root.join("crates/api/Cargo.toml"))
			.unwrap()
			.contains("version = \"1.1.0\"")
	);

	for repeat_from in [Some("v1.1.0"), Some("backend/v1.1.0")] {
		let repeat = execute_sync_release(
			root,
			&configured,
			repeat_from,
			Some(SyncMode::SemanticPr),
			false,
		)
		.await
		.expect("configured repeat --from skips already-synced commit");
		assert_eq!(repeat.status, "up_to_date", "from={repeat_from:?}");
		assert!(repeat.changed_files.is_empty(), "from={repeat_from:?}");
	}
}

/// Write a handoff changeset named after its contents and return its path.
fn write_handoff(root: &Path, target: &str, source: &str, version: &str) -> String {
	let contents = format!(
		"---\n{target}:\n  bump: patch\n  caused_by: [\"{source}\"]\n---\n\n# Updated `{source}` to {version}\n"
	);
	let name = monochange_graph::handoff_changeset_file_name(
		crate::prepared_release_cache::content_hash(contents.as_bytes()),
	);
	let path = format!(".changeset/{name}");
	std::fs::create_dir_all(root.join(".changeset")).unwrap();
	std::fs::write(root.join(&path), contents).unwrap();

	path
}

/// Commit a release of `package` on its own branch, tag it, and return to `main`.
fn publish_cohort_release(
	root: &Path,
	package: &str,
	cohort: Option<&str>,
	version: &str,
	created_at: &str,
	handoffs: Vec<&str>,
	changed_files: &[(&str, Option<&str>)],
) -> String {
	let tag = format!("{package}/v{version}");
	run_git(root, &["checkout", "-B", &format!("release/{tag}")]);
	let mut record = sample_package_cohort_record(
		package,
		version,
		&tag,
		created_at,
		None,
		None,
		Vec::new(),
		&format!("crates/{package}/CHANGELOG.md"),
		"",
		cohort,
		handoffs,
	);

	for (path, contents) in changed_files {
		let absolute = root.join(path);
		record.record.changed_files.push(PathBuf::from(path));

		if let Some(contents) = contents {
			std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
			std::fs::write(absolute, contents).unwrap();
		} else {
			std::fs::remove_file(absolute).unwrap();
		}
	}

	let commit = write_cohort_release_record_and_commit(root, &record, "chore(release): prepare");
	run_git(root, &["tag", &tag]);
	run_git(root, &["checkout", "main"]);

	commit
}

async fn sync_cohorts(root: &Path) -> MonochangeResult<SyncReleaseReport> {
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();

	execute_sync_release(root, &loaded, None, Some(SyncMode::SemanticPr), false).await
}

fn synced_release(tag: Option<&str>, cohort: &str, commit: &str) -> SyncedCohortRelease {
	SyncedCohortRelease {
		tag: tag.map(ToString::to_string),
		cohort: cohort.to_string(),
		commit: commit.to_string(),
	}
}

fn sync_source(title: Option<&str>) -> SourceConfiguration {
	let config = toml::from_str::<toml::Value>(sample_monochange_toml(false)).unwrap();
	let mut source: SourceConfiguration = config["source"].clone().try_into().unwrap();

	if let Some(title) = title {
		source.pull_requests.sync.title = title.to_string();
	}

	source
}

fn labels(tags: &[&str]) -> Vec<String> {
	tags.iter().map(ToString::to_string).collect()
}

const DEFAULT_SYNC_TITLE: &str = "chore(release): sync {{ cut_id }} to {{ base }}";

#[test]
fn cohort_sync_title_lists_tags_in_order_for_default_and_custom_templates() {
	let one = labels(&["v1.1.0"]);
	let two = labels(&["v1.1.0", "backend/v2.0.0"]);

	for (template, labels, expected) in [
		(
			DEFAULT_SYNC_TITLE,
			&one,
			"chore(release): sync v1.1.0 to main",
		),
		(
			DEFAULT_SYNC_TITLE,
			&two,
			"chore(release): sync v1.1.0, backend/v2.0.0 to main",
		),
		("sync {{ tag }}", &two, "sync v1.1.0, backend/v2.0.0"),
		("sync {{ version }}", &one, "sync 1.1.0"),
		("sync {{ version }}", &two, "sync 1.1.0, backend/v2.0.0"),
		("chore: sync releases", &two, "chore: sync releases"),
	] {
		assert_eq!(render_cohort_sync_title(template, "main", labels), expected);
	}

	for template in [DEFAULT_SYNC_TITLE, "sync {{ version }} ({{ tag }})"] {
		assert_eq!(
			render_cohort_sync_title(template, "main", &one),
			render_cut_or_sync_title(template, "v1.1.0", "main", None),
			"one release must read like a title without cohorts"
		);
	}
}

#[test]
fn cohort_sync_title_counts_the_tags_that_do_not_fit() {
	let tags = (0..40)
		.map(|index| format!("cohort-{index:02}/v1.0.0"))
		.collect::<Vec<_>>();
	let title = render_cohort_sync_title(DEFAULT_SYNC_TITLE, "main", &tags);
	assert_eq!(
		title,
		format!(
			"chore(release): sync {} and 28 more to main",
			tags[..12].join(", ")
		)
	);
	assert!(title.len() <= MAX_SYNC_TITLE_BYTES);

	// The next tag would not have fit.
	let longer = title.replace(" and 28 more", ", cohort-12/v1.0.0 and 27 more");
	assert!(longer.len() > MAX_SYNC_TITLE_BYTES);

	// A title of exactly the limit keeps every tag.
	let exact = labels(&["a", &"b".repeat(MAX_SYNC_TITLE_BYTES - "sync a, ".len())]);
	let title = render_cohort_sync_title("sync {{ tag }}", "main", &exact);
	assert_eq!(title.len(), MAX_SYNC_TITLE_BYTES);
	assert!(!title.contains("more"));

	// One tag always stays, however long it is.
	let long = labels(&[&"x".repeat(300), "y"]);
	assert_eq!(
		render_cohort_sync_title("sync {{ tag }}", "main", &long),
		format!("sync {} and 1 more", "x".repeat(300))
	);
}

#[test]
fn sync_request_and_reports_agree_and_stay_the_same_without_cohorts() {
	let source = sync_source(None);
	let mut report = SyncReleaseReport {
		status: "completed".to_string(),
		cut_id: Some("v1.1.0".to_string()),
		synced_tags: vec!["api/v1.1.0".to_string(), "v1.1.0".to_string()],
		synced_commits: vec!["a".repeat(40), "b".repeat(40)],
		..SyncReleaseReport::default()
	};

	let request = build_sync_change_request(&source, &report);
	assert_eq!(request.title, "chore(release): sync v1.1.0 to main");
	assert_eq!(
		request.body,
		"Synchronizes published release bookkeeping for `api/v1.1.0`, `v1.1.0` onto `main`.\n\n\
		 - Sync mode: `semantic_pr`\n\
		 - Deleted changesets: 0\n\
		 - Updated changelogs: 0\n\
		 - Synced release records: 0\n\
		 - Updated manifests: 0\n\
		 - Tagged release commits: `aaaaaaa`, `bbbbbbb`"
	);
	assert_eq!(
		render_sync_release_report(&report, OutputFormat::Text).unwrap(),
		"Sync release (completed, mode: semantic_pr): api/v1.1.0, v1.1.0\n\
		 - deleted changesets: 0\n\
		 - updated changelogs: 0\n\
		 - synced release records: 0\n\
		 - updated manifests: 0"
	);
	let json = serde_json::to_value(&report).unwrap();
	assert_eq!(
		json.as_object().unwrap().keys().collect::<Vec<_>>(),
		[
			"changed_files",
			"cut_id",
			"deleted_changesets",
			"dry_run",
			"mode",
			"status",
			"synced_commits",
			"synced_record_paths",
			"synced_tags",
			"updated_changelogs",
			"updated_manifests",
		]
	);
	assert_eq!(
		serde_json::from_value::<SyncReleaseReport>(json).unwrap(),
		report
	);

	// An untagged release synced by name is shown by its commit.
	report.releases = vec![
		synced_release(Some("api/v1.1.0"), "backend", &"a".repeat(40)),
		synced_release(None, "default", &"b".repeat(40)),
	];
	let request = build_sync_change_request(&source, &report);
	assert_eq!(
		request.title,
		"chore(release): sync api/v1.1.0, bbbbbbb to main"
	);
	assert_eq!(request.commit_message.subject, request.title);
	assert_eq!(request.commit_message.body.as_ref(), Some(&request.body));
	assert!(request.body.ends_with(
		"- Synced releases:\n  \
		 - `api/v1.1.0` (cohort `backend`, commit `aaaaaaa`)\n  \
		 - `bbbbbbb` (cohort `default`, commit `bbbbbbb`)"
	));
	assert_eq!(
		serde_json::to_value(&report).unwrap()["releases"][1],
		serde_json::json!({ "cohort": "default", "commit": "b".repeat(40) })
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_names_a_release_by_its_own_tag_instead_of_a_floating_one() {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();
	let commit = publish_cohort_release(
		root,
		"api",
		Some("backend"),
		"1.1.0",
		"2026-06-01T00:00:00Z",
		Vec::new(),
		&[],
	);
	run_git(root, &["tag", "latest", &commit]);
	run_git(root, &["tag", "stable", &commit]);

	let report = sync_cohorts(root).await.unwrap();

	assert_eq!(report.synced_tags, ["api/v1.1.0"]);
	assert_eq!(
		report.releases,
		[synced_release(Some("api/v1.1.0"), "backend", &commit)]
	);
}

#[test]
fn own_release_tag_prefers_the_primary_target_and_requires_the_release_commit() {
	let mut record = sample_release_record("1.1.0", "v1.1.0", "", None, None, Vec::new(), "");
	let mut namespaced = record.release_targets[0].clone();
	namespaced.version_format = VersionFormat::Namespaced;
	namespaced.tag_name = "core/v1.1.0".to_string();
	record.release_targets.insert(0, namespaced);
	let published = PublishedReleaseRecord {
		tag_name: "latest".to_string(),
		commit: "release".to_string(),
		record_path: PathBuf::new(),
		record,
		cohort: None,
		handoff_changesets: Vec::new(),
	};
	let tag = |primary: &str| {
		own_release_tag(
			&published,
			&[("v1.1.0", primary), ("core/v1.1.0", "release")]
				.map(|(tag, commit)| (tag.to_string(), commit.to_string()))
				.into(),
		)
	};

	assert_eq!(tag("release").as_deref(), Some("v1.1.0"));
	assert_eq!(tag("other").as_deref(), Some("core/v1.1.0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_recreates_only_pending_handoffs() {
	for (on_main, created) in [("missing", true), ("identical", false), ("consumed", false)] {
		let (repo, _) = init_cohort_repo();
		let root = repo.path();
		let handoff = write_handoff(root, "sdk-core", "api", "1.1.0");
		publish_cohort_release(
			root,
			"api",
			Some("backend"),
			"1.1.0",
			"2026-06-01T00:00:00Z",
			vec![handoff.as_str()],
			&[],
		);

		match on_main {
			"identical" => run_git(root, &["checkout", "release/api/v1.1.0", "--", &handoff]),
			"consumed" => {
				// A rolling cohort consumed the handoff before the cut was synced.
				let mut record = sample_package_cohort_record(
					"sdk-core",
					"1.0.1",
					"sdk-core/v1.0.1",
					"2026-06-02T00:00:00Z",
					None,
					None,
					vec![PathBuf::from(&handoff)],
					"crates/sdk-core/CHANGELOG.md",
					"",
					Some("sdk-release"),
					Vec::new(),
				);
				record.record.changed_files.clear();
				write_cohort_release_record_and_commit(root, &record, "chore(release): sdk");
			}
			_ => {}
		}

		let report = sync_cohorts(root).await.unwrap();

		assert_eq!(report.status, "completed", "{on_main}");
		assert_eq!(
			report.created_handoff_changesets.len(),
			usize::from(created),
			"{on_main}"
		);
		assert_eq!(
			root.join(&handoff).is_file(),
			on_main != "consumed",
			"{on_main}"
		);
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_rejects_bad_handoffs_before_writing() {
	for (case, expected) in [
		("conflict", "conflicting handoff changeset"),
		("forged", "content hash does not match its filename"),
		("unsafe", "lists invalid handoff changeset path"),
	] {
		let (repo, _) = init_cohort_repo();
		let root = repo.path();
		let mut handoff = write_handoff(root, "sdk-core", "api", "1.1.0");

		if case == "forged" {
			std::fs::write(root.join(&handoff), changeset("sdk-core")).unwrap();
		}

		if case == "unsafe" {
			handoff = ".changeset/../monochange.toml".to_string();
		}

		publish_cohort_release(
			root,
			"api",
			Some("backend"),
			"1.1.0",
			"2026-06-01T00:00:00Z",
			vec![handoff.as_str()],
			&[],
		);

		if case == "conflict" {
			std::fs::create_dir_all(root.join(".changeset")).unwrap();
			std::fs::write(root.join(&handoff), changeset("sdk-core")).unwrap();
		}

		let error = sync_cohorts(root).await.unwrap_err().to_string();

		assert!(error.contains(expected), "{case}: {error}");
		assert!(!root.join(".monochange/releases").exists(), "{case}");
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_keeps_the_newest_prerelease_state_of_each_cohort() {
	const BACKEND: &str = ".monochange/prerelease-state/backend.json";
	const DEFAULT: &str = ".monochange/prerelease-state.json";
	let (repo, _) = init_cohort_repo();
	let root = repo.path();

	for (package, cohort, version, day, path) in [
		("api", Some("backend"), "1.1.0-beta.0", 1, BACKEND),
		("api", Some("backend"), "1.1.0-beta.1", 2, BACKEND),
		("tool", None, "1.1.0-beta.0", 3, DEFAULT),
	] {
		publish_cohort_release(
			root,
			package,
			cohort,
			version,
			&format!("2026-06-0{day}T00:00:00Z"),
			Vec::new(),
			&[(path, Some(&format!("{package} {version}")))],
		);
	}

	let report = sync_cohorts(root).await.unwrap();
	assert_eq!(
		report.updated_prerelease_states,
		[PathBuf::from(BACKEND), PathBuf::from(DEFAULT)]
	);
	let state = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
	assert_eq!(state(BACKEND), "api 1.1.0-beta.1");
	assert_eq!(state(DEFAULT), "tool 1.1.0-beta.0");
	run_git(root, &["add", "-A"]);
	run_git(root, &["commit", "-m", "chore(release): sync"]);

	// An older release that is tagged late must not bring its state back.
	publish_cohort_release(
		root,
		"api",
		Some("backend"),
		"1.1.0-alpha.0",
		"2026-05-31T00:00:00Z",
		Vec::new(),
		&[(BACKEND, Some("api 1.1.0-alpha.0"))],
	);
	let late = sync_cohorts(root).await.unwrap();
	assert_eq!(late.synced_tags, ["api/v1.1.0-alpha.0"]);
	assert_eq!(late.updated_prerelease_states, Vec::<PathBuf>::new());
	assert_eq!(state(BACKEND), "api 1.1.0-beta.1");
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_does_not_restore_a_prerelease_series_that_already_ended() {
	const BACKEND: &str = ".monochange/prerelease-state/backend.json";
	let (repo, _) = init_cohort_repo();
	let root = repo.path();

	// The stable release was cut before the prerelease synced, so its record
	// lists no state change.
	for (version, day, files) in [
		("1.1.0-beta.0", 1, vec![(BACKEND, Some("api beta"))]),
		("1.1.0", 2, Vec::new()),
	] {
		publish_cohort_release(
			root,
			"api",
			Some("backend"),
			version,
			&format!("2026-06-0{day}T00:00:00Z"),
			Vec::new(),
			&files,
		);
	}

	let report = sync_cohorts(root).await.unwrap();

	assert_eq!(report.synced_tags, ["api/v1.1.0-beta.0", "api/v1.1.0"]);
	assert_eq!(report.updated_prerelease_states, Vec::<PathBuf>::new());
	assert!(!root.join(BACKEND).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_ignores_a_package_that_shares_another_cohorts_target_name() {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();
	// The `tool` package of the default cohort has the crate name `api`.
	commit_files(
		root,
		&[(
			"crates/tool/Cargo.toml",
			"[package]\nname = \"api\"\nversion = \"1.0.0\"\n",
		)],
	);
	publish_cohort_release(
		root,
		"api",
		Some("backend"),
		"1.1.0",
		"2026-06-01T00:00:00Z",
		Vec::new(),
		&[],
	);

	let report = sync_cohorts(root).await.unwrap();

	assert_eq!(
		report.updated_manifests,
		[PathBuf::from("crates/api/Cargo.toml")]
	);
}

/// The manifest of `tool`, which depends on the `sdk-core` of another cohort.
fn tool_manifest(version: &str, sdk_core: &str) -> String {
	format!(
		"[package]\nname = \"tool\"\nversion = \"{version}\"\n\n[dependencies]\nsdk-core = {{ path = \"../sdk-core\", version = \"{sdk_core}\" }}\n"
	)
}

/// Release `tool` with the constraint `sdk_core`, from the checked-out commit.
fn publish_tool(root: &Path, version: &str, sdk_core: &str) {
	publish_cohort_release(
		root,
		"tool",
		None,
		version,
		&format!("2026-06-01T0{}:00:00Z", version.as_bytes()[2] - b'0'),
		Vec::new(),
		&[(TOOL_MANIFEST, Some(&tool_manifest(version, sdk_core)))],
	);
}

const TOOL_MANIFEST: &str = "crates/tool/Cargo.toml";

/// Two unsynced releases of `tool` raised its constraint on `sdk-core`, or left
/// it alone.
#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_replays_the_constraints_that_releases_changed() {
	for (case, released, expected) in [
		("both from main", ["1.1.0", "1.2.0"], "1.2.0"),
		("second from first", ["1.1.0", "1.2.0"], "1.2.0"),
		("only the first", ["1.1.0", "1.1.0"], "1.1.0"),
		("no change", ["1.0.0", "1.0.0"], "1.0.0"),
		("changed on main", ["1.1.0", "1.2.0"], ">=1, <3"),
		("newer major", ["1.1.0", "1.2.0"], "2.0.0"),
	] {
		let (repo, _) = init_cohort_repo();
		let root = repo.path();
		commit_files(root, &[(TOOL_MANIFEST, &tool_manifest("1.0.0", "1.0.0"))]);
		publish_tool(root, "1.1.0", released[0]);

		if matches!(case, "second from first" | "only the first") {
			run_git(root, &["checkout", "release/tool/v1.1.0"]);
		}

		publish_tool(root, "1.2.0", released[1]);

		if case == "changed on main" {
			commit_files(root, &[(TOOL_MANIFEST, &tool_manifest("1.0.0", expected))]);
		}

		if case == "newer major" {
			publish_cohort_release(
				root,
				"sdk-core",
				Some("sdk-release"),
				"2.0.0",
				"2026-06-02T00:00:00Z",
				Vec::new(),
				&[],
			);
		}

		sync_cohorts(root)
			.await
			.unwrap_or_else(|error| panic!("{case}: {error}"));

		assert_eq!(
			std::fs::read_to_string(root.join(TOOL_MANIFEST)).unwrap(),
			tool_manifest("1.2.0", expected),
			"{case}"
		);
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_replays_constraints_of_a_package_with_tag_versions() {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();
	let config = COHORT_BANNER_CONFIG.replace(
		"[package.tool]\n",
		"[package.tool]\nversion_source = \"tag\"\n",
	);
	commit_files(
		root,
		&[
			("monochange.toml", &config),
			(TOOL_MANIFEST, &tool_manifest("0.0.0", "1.0.0")),
		],
	);
	publish_cohort_release(
		root,
		"tool",
		None,
		"1.1.0",
		"2026-06-01T00:00:00Z",
		Vec::new(),
		&[(TOOL_MANIFEST, Some(&tool_manifest("0.0.0", "1.1.0")))],
	);

	let report = sync_cohorts(root).await.unwrap();

	assert_eq!(report.updated_manifests, [PathBuf::from(TOOL_MANIFEST)]);
	assert_eq!(
		std::fs::read_to_string(root.join(TOOL_MANIFEST)).unwrap(),
		tool_manifest("0.0.0", "1.1.0")
	);
}

/// Only a later release of the same cohort may keep an older state from coming
/// back. Releases of one day can share a timestamp.
#[tokio::test(flavor = "multi_thread")]
async fn cohort_sync_restores_a_state_unless_its_cohort_released_later() {
	const BACKEND: &str = ".monochange/prerelease-state/backend.json";
	for (package, cohort, day, restored) in [
		("api", Some("backend"), 1, true),
		("api", Some("backend"), 2, true),
		("api", Some("backend"), 3, false),
		("tool", None, 3, true),
	] {
		let (repo, _) = init_cohort_repo();
		let root = repo.path();
		publish_cohort_release(
			root,
			"api",
			Some("backend"),
			"1.1.0-beta.1",
			"2026-06-02T00:00:00Z",
			Vec::new(),
			&[(BACKEND, Some("api beta.1"))],
		);
		let mut record = sample_package_cohort_record(
			package,
			"1.1.0-beta.0",
			&format!("{package}/v1.1.0-beta.0"),
			&format!("2026-06-0{day}T00:00:00Z"),
			None,
			None,
			Vec::new(),
			&format!("crates/{package}/CHANGELOG.md"),
			"",
			cohort,
			Vec::new(),
		);
		record.record.changed_files.clear();
		write_cohort_release_record_and_commit(root, &record, "chore(release): prepare");

		sync_cohorts(root).await.unwrap();

		assert_eq!(
			root.join(BACKEND).is_file(),
			restored,
			"{cohort:?} on day {day}"
		);
	}
}

#[test]
fn insert_higher_version_keeps_the_highest_in_any_order() {
	for versions in [
		["1.0.0", "1.2.0", "1.1.0"],
		["1.2.0", "1.1.0", "1.0.0"],
		["1.0.0", "1.1.0", "1.2.0"],
	] {
		let mut map = BTreeMap::new();

		for version in versions {
			insert_higher_version(&mut map, "core", &version.parse().unwrap());
		}

		assert_eq!(map["core"].to_string(), "1.2.0", "{versions:?}");
	}
}

#[test]
fn record_version_for_owner_reads_the_target_then_the_package_then_the_release() {
	let mut record = sample_release_record("1.1.0", "v1.1.0", "", None, None, Vec::new(), "");
	let mut sdk = record.release_targets[0].clone();
	sdk.id = "sdk".to_string();
	sdk.version = "2.0.0".to_string();
	record.release_targets.push(sdk);
	record
		.versions
		.insert("sdk-core".to_string(), "3.0.0".to_string());

	for (owner, version) in [
		("core", "1.1.0"),
		("sdk", "2.0.0"),
		("sdk-core", "3.0.0"),
		("unknown", "1.1.0"),
	] {
		assert_eq!(
			record_version_for_owner(&record, owner).as_deref(),
			Some(version),
			"{owner}"
		);
	}
}

/// Without cohorts, a sync that has nothing to write still says how it ran, and
/// does not report a manifest that already has the released version.
#[tokio::test(flavor = "multi_thread")]
async fn sync_reports_its_mode_and_dry_run_without_changes() {
	let repo = init_git_repo();
	let root = repo.path();
	write_and_commit(
		root,
		"monochange.toml",
		sample_monochange_toml(false),
		"chore: add configuration",
	);
	write_and_commit(
		root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.1.0\"\n",
		"chore: add package",
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();

	for dry_run in [true, false] {
		for (mode, status) in [
			(SyncMode::None, "skipped"),
			(SyncMode::MergePr, "up_to_date"),
		] {
			let report = execute_sync_release(root, &loaded, None, Some(mode), dry_run)
				.await
				.unwrap();

			assert_eq!(
				(report.mode, report.status.as_str(), report.dry_run),
				(mode, status, dry_run)
			);
		}
	}

	run_git(root, &["checkout", "-b", "release/v1.1.0"]);
	let mut record = sample_release_record(
		"1.1.0",
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		None,
		Vec::new(),
		"",
	);
	record.changelogs.clear();
	record.updated_changelogs.clear();
	write_release_record_and_commit(root, &record, "chore(release): prepare");
	run_git(root, &["tag", "v1.1.0"]);
	run_git(root, &["checkout", "main"]);

	let report = execute_sync_release(root, &loaded, None, Some(SyncMode::BookkeepingOnly), true)
		.await
		.unwrap();
	let semantic = execute_sync_release(root, &loaded, None, Some(SyncMode::SemanticPr), true)
		.await
		.unwrap();

	assert_eq!(semantic.synced_tags, ["v1.1.0"]);
	assert_eq!(semantic.updated_manifests, Vec::<PathBuf>::new());

	for (report, header) in [
		(
			&report,
			"Sync release (dry_run, mode: bookkeeping_only): v1.1.0",
		),
		(
			&semantic,
			"Sync release (dry_run, mode: semantic_pr): v1.1.0",
		),
	] {
		let rendered = render_sync_release_report(report, OutputFormat::Text).unwrap();
		assert_eq!(rendered.lines().next(), Some(header));
	}
}

/// Only `merge_pr` makes the release an ancestor of the base branch.
#[tokio::test(flavor = "multi_thread")]
async fn a_semantic_sync_commit_has_one_parent() {
	let (repo, _) = init_cohort_repo();
	let root = repo.path();
	let release = publish_cohort_release(
		root,
		"api",
		Some("backend"),
		"1.1.0",
		"2026-06-01T00:00:00Z",
		Vec::new(),
		&[],
	);
	let head = git_rev(root, "HEAD");
	let report = sync_cohorts(root).await.unwrap();
	assert_eq!(report.synced_commits, [release]);
	let message = CommitMessage {
		subject: "chore(release): sync".to_string(),
		body: None,
	};

	commit_sync_release_local(root, &report, &message, false, false)
		.await
		.unwrap();

	assert_eq!(git_rev(root, "HEAD^@"), head);
}

/// Only a missing path is safe to use without looking for symbolic links.
#[test]
fn repository_relative_path_rejects_a_path_that_cannot_be_inspected() {
	let repo = tempdir().unwrap();
	let error = repository_relative_path(repo.path(), Path::new("core\0/Cargo.toml"), "read")
		.unwrap_err()
		.to_string();

	assert!(
		error.contains("failed to inspect repository path"),
		"{error}"
	);
}
