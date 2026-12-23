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

	let config = monochange_config::load_workspace_configuration(root)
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

	let config = monochange_config::load_workspace_configuration(root)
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
		config.source.as_ref().unwrap_or_else(|| panic!("source")),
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

	let config = monochange_config::load_workspace_configuration(root)
		.unwrap_or_else(|error| panic!("load config: {error}"));
	assert_eq!(config.defaults.version_source, Some(VersionSource::Tag));
	assert_eq!(config.packages[0].version_source, VersionSource::Tag);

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

	let config = monochange_config::load_workspace_configuration(root)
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
	let configuration = monochange_config::load_workspace_configuration(root)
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
