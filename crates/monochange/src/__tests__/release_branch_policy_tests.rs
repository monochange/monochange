#![allow(clippy::disallowed_methods)]
use std::process::Command;

use monochange_core::CutBranchRetention;
use monochange_core::PrereleaseConfiguration;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::SourceProvider;
use serde_json::json;
use tempfile::tempdir;

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn commit_wrapper_enforces_policy_when_enabled() {
	let repo = init_git_repo();
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["checkout", "-b", "feature/demo"]);
	write_and_commit(repo.path(), "feature.txt", "feature", "feature commit");
	let mut source = source_configuration();
	source.releases.branches = vec!["release/*".to_string()];
	source.releases.enforce_for_commit = true;
	let error = verify_release_ref_for_commit(repo.path(), Some(&source), "HEAD")
		.await
		.err()
		.unwrap_or_else(|| panic!("expected commit verification error"));

	assert!(
		error
			.to_string()
			.contains("is not reachable from any configured release branch pattern [release/*]")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_accepts_published_cut_record_and_tag() {
	let repo = init_repo();
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&cut_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let report = verify_deleted_cut_retry(repo.path(), &cut_source_configuration(), "v1.1.0")
		.await
		.unwrap_or_else(|| panic!("expected deleted cut retry report"));

	assert_eq!(report.matched_branch, "release/v1.1.0 (deleted cut branch)");
	assert_eq!(
		report.commit,
		git_output(repo.path(), &["rev-parse", "v1.1.0"])
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_commit_without_release_metadata() {
	let repo = init_repo();
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_and_commit(
		repo.path(),
		"release.txt",
		"release",
		"chore: branch commit without release metadata",
	);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_record_without_release_tag() {
	let repo = init_repo();
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&cut_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_release_tag_pointing_elsewhere() {
	let repo = init_repo();
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&cut_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_record_from_an_ancestor_commit() {
	let repo = init_repo();
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&cut_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	write_and_commit(
		repo.path(),
		"release.txt",
		"release",
		"chore: release commit after the record",
	);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_synced_bookkeeping_record() {
	let repo = init_repo();
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	let mut record = release_record(Some(&cut_base), "v1.1.0", "1.1.0");
	record["synced_from_commit"] = json!(cut_base);
	write_release_record(repo.path(), &record, "v1.1.0");
	run_git(repo.path(), &["tag", "v1.1.0"]);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_recorded_base_that_is_not_an_ancestor() {
	let repo = init_repo();
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	run_git(repo.path(), &["checkout", "main"]);
	write_and_commit(
		repo.path(),
		"main-only.txt",
		"main",
		"feat: unrelated main commit",
	);
	let unrelated_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&unrelated_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_recorded_base_outside_the_configured_base() {
	let repo = init_repo();
	run_git(repo.path(), &["checkout", "-b", "side"]);
	write_and_commit(repo.path(), "side.txt", "side", "feat: side branch base");
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&cut_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_record_without_frozen_cut_base() {
	let repo = init_repo();
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(None, "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_cut_branch_outside_the_release_patterns() {
	let repo = init_repo();
	let cut_base = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some(&cut_base), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);
	let mut source = cut_source_configuration();
	source.releases.branches = vec!["main".to_string()];

	let error = deleted_cut_retry_error(repo.path(), &source, &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [main]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_cut_branch_retry_rejects_unresolvable_recorded_cut_base() {
	let repo = init_repo();
	run_git(repo.path(), &["checkout", "-b", "release/v1.1.0"]);
	write_release_record(
		repo.path(),
		&release_record(Some("does-not-exist"), "v1.1.0", "1.1.0"),
		"v1.1.0",
	);
	run_git(repo.path(), &["tag", "v1.1.0"]);
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["checkout", "main"]);
	run_git(repo.path(), &["branch", "-D", "release/v1.1.0"]);

	let error =
		deleted_cut_retry_error(repo.path(), &cut_source_configuration(), &release_commit).await;

	assert!(
		error.contains("is not reachable from any configured release branch pattern [release/*]"),
		"{error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_publish_from_requires_matching_checkout() {
	let repo = init_repo();
	let release_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["tag", "v1.0.0"]);
	write_and_commit(repo.path(), "next.txt", "next", "next commit");
	let head_commit = git_output(repo.path(), &["rev-parse", "HEAD"]);
	run_git(repo.path(), &["tag", "v2.0.0"]);

	verify_explicit_publish_from_matches_checkout(repo.path(), "HEAD")
		.await
		.unwrap_or_else(|error| panic!("HEAD should match checkout: {error}"));
	verify_explicit_publish_from_matches_checkout(repo.path(), &head_commit)
		.await
		.unwrap_or_else(|error| panic!("head commit should match checkout: {error}"));
	verify_explicit_publish_from_matches_checkout(repo.path(), "v2.0.0")
		.await
		.unwrap_or_else(|error| panic!("tag at head should match checkout: {error}"));

	let error = verify_explicit_publish_from_matches_checkout(repo.path(), "v1.0.0")
		.await
		.err()
		.unwrap_or_else(|| panic!("historical tag must require matching checkout"))
		.to_string();
	assert!(error.contains("explicit `from = \"v1.0.0\"`"), "{error}");
	assert!(
		error.contains("selects the release record and does not check out source"),
		"{error}"
	);
	assert!(
		error.contains(&crate::short_commit_sha(&release_commit)),
		"{error}"
	);
	assert!(
		error.contains(&crate::short_commit_sha(&head_commit)),
		"{error}"
	);
	assert!(
		error.contains("Check out the selected revision first"),
		"{error}"
	);
	assert!(error.contains("--dry-run"), "{error}");

	let missing = verify_explicit_publish_from_matches_checkout(repo.path(), "missing-ref")
		.await
		.err()
		.unwrap_or_else(|| panic!("missing ref must fail"))
		.to_string();
	assert!(
		missing.contains("could not resolve ref `missing-ref` to a commit"),
		"{missing}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_release_branch_pattern_is_reported() {
	let repo = init_repo();
	let mut source = cut_source_configuration();
	source.releases.branches = vec!["release/[".to_string()];
	let loaded = legacy_loaded_workspace(&source);

	let error = verify_release_ref_for_publish(
		repo.path(),
		&loaded,
		None,
		&PrereleaseConfiguration::default(),
		"HEAD",
	)
	.await
	.err()
	.unwrap_or_else(|| panic!("expected invalid branch pattern error"));

	assert!(
		error
			.to_string()
			.contains("invalid [source.releases].branches pattern `release/[`"),
		"{error}"
	);
}

fn legacy_loaded_workspace(source: &SourceConfiguration) -> LoadedWorkspaceConfiguration {
	LoadedWorkspaceConfiguration {
		configuration: monochange_core::WorkspaceConfiguration {
			root_path: std::path::PathBuf::new(),
			defaults: monochange_core::WorkspaceDefaults::default(),
			changelog: monochange_core::ChangelogSettings::default(),
			prerelease: monochange_core::PrereleaseConfiguration::default(),
			packages: Vec::new(),
			groups: Vec::new(),
			cli: Vec::new(),
			changesets: monochange_core::ChangesetSettings::default(),
			source: Some(source.clone()),
			lints: monochange_core::lint::WorkspaceLintSettings::default(),
			cargo: monochange_core::EcosystemSettings::default(),
			npm: monochange_core::EcosystemSettings::default(),
			deno: monochange_core::EcosystemSettings::default(),
			dart: monochange_core::EcosystemSettings::default(),
			python: monochange_core::EcosystemSettings::default(),
			go: monochange_core::EcosystemSettings::default(),
			swift: monochange_core::EcosystemSettings::default(),
			cocoapods: monochange_core::EcosystemSettings::default(),
			gradle: monochange_core::EcosystemSettings::default(),
			version_schemes: std::collections::BTreeMap::new(),
		},
		cohorts: Vec::new(),
		resolved_cohorts: Vec::new(),
	}
}

async fn verify_deleted_cut_retry(
	root: &Path,
	source: &SourceConfiguration,
	ref_name: &str,
) -> Option<ReleaseBranchVerificationReport> {
	let loaded = legacy_loaded_workspace(source);
	verify_release_ref_for_publish(
		root,
		&loaded,
		None,
		&PrereleaseConfiguration::default(),
		ref_name,
	)
	.await
	.unwrap_or_else(|error| panic!("expected deleted cut retry for `{ref_name}`: {error}"))
}

async fn deleted_cut_retry_error(
	root: &Path,
	source: &SourceConfiguration,
	ref_name: &str,
) -> String {
	let loaded = legacy_loaded_workspace(source);
	verify_release_ref_for_publish(
		root,
		&loaded,
		None,
		&PrereleaseConfiguration::default(),
		ref_name,
	)
	.await
	.err()
	.unwrap_or_else(|| panic!("expected deleted cut retry for `{ref_name}` to be rejected"))
	.to_string()
}

fn cut_source_configuration() -> SourceConfiguration {
	let mut source = source_configuration();
	source.releases.branches = vec!["release/*".to_string()];
	source.releases.enforce_for_publish = true;
	source.pull_requests.strategy = ReleasePullRequestStrategy::Cut;
	source.pull_requests.base = "main".to_string();
	source.pull_requests.cut.branch_template = "release/{{ cut_id }}".to_string();
	source.pull_requests.cut.retention = CutBranchRetention::Delete;
	source
}

fn source_configuration() -> SourceConfiguration {
	SourceConfiguration {
		provider: SourceProvider::GitHub,
		owner: "monochange".to_string(),
		repo: "monochange".to_string(),
		host: None,
		api_url: None,
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	}
}

fn release_record(
	cut_base_commit: Option<&str>,
	tag_name: &str,
	version: &str,
) -> serde_json::Value {
	let mut record = json!({
		"schema_version": monochange_core::RELEASE_RECORD_SCHEMA_VERSION,
		"kind": monochange_core::RELEASE_RECORD_KIND,
		"created_at": "2026-01-01T00:00:00Z",
		"command": "monochange release",
		"version": version,
		"release_targets": [{
			"id": "core",
			"kind": "group",
			"version": version,
			"version_format": "primary",
			"tag": true,
			"release": true,
			"tag_name": tag_name,
			"members": [],
		}],
		"released_packages": ["core"],
		"changed_files": [],
	});

	if let Some(cut_base_commit) = cut_base_commit {
		record["cut_base_commit"] = json!(cut_base_commit);
	}

	record
}

fn write_release_record(root: &Path, record: &serde_json::Value, tag_name: &str) {
	let contents = serde_json::to_string_pretty(record)
		.unwrap_or_else(|error| panic!("serialize release record: {error}"));
	let path = format!(".monochange/releases/{tag_name}/release.json");
	write_and_commit(root, &path, &contents, "chore(release): record");
}

fn init_git_repo() -> tempfile::TempDir {
	let repo = init_repo();
	run_git(repo.path(), &["checkout", "-b", "release/production"]);
	repo
}

fn init_repo() -> tempfile::TempDir {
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
	let absolute = root.join(path);

	if let Some(parent) = absolute.parent() {
		std::fs::create_dir_all(parent)
			.unwrap_or_else(|error| panic!("create {}: {error}", parent.display()));
	}

	std::fs::write(&absolute, contents).unwrap_or_else(|error| panic!("write {path}: {error}"));
	run_git(root, &["add", path]);
	run_git(root, &["commit", "-m", message]);
}

fn git_output(root: &Path, args: &[&str]) -> String {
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

#[test]
fn selective_prerelease_branches_union_with_stable_release_branches() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	std::fs::create_dir_all(root.join("crates/core")).expect("mkdir core");
	std::fs::create_dir_all(root.join(".monochange")).expect("mkdir .monochange");
	std::fs::write(
		root.join("crates/core/Cargo.toml"),
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\n",
	)
	.expect("write Cargo.toml");
	std::fs::write(
		root.join("monochange.toml"),
		r#"[defaults]
package_type = "cargo"

[package.core]
path = "crates/core"

[source]
provider = "github"
owner = "acme"
repo = "workspace"

[source.releases]
branches = ["main"]
"#,
	)
	.expect("write monochange.toml");
	std::fs::write(
		root.join(".monochange/overrides.toml"),
		r#"[package.core.prerelease]
channel = "rc"
branches = ["prerelease/*"]
"#,
	)
	.expect("write overrides.toml");

	let config = monochange_config::load_workspace_configuration(root).expect("load config");
	let effective = effective_prerelease_for_branch_policy(&config);
	assert!(effective.enabled);
	assert_eq!(
		effective.branches,
		vec!["main".to_string(), "prerelease/*".to_string()]
	);
}

fn init_cohort_policy_repo(config_toml: &str) -> tempfile::TempDir {
	let repo = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = repo.path();
	run_git(root, &["init", "-b", "main"]);
	run_git(root, &["config", "user.email", "monochange@example.com"]);
	run_git(root, &["config", "user.name", "monochange tests"]);
	run_git(root, &["config", "commit.gpgsign", "false"]);

	for (dir, name) in [
		("crates/cli", "cli"),
		("crates/api", "api"),
		("crates/sdk", "sdk"),
		("crates/web", "web"),
		("crates/custom", "custom"),
	] {
		let pkg_dir = root.join(dir);
		std::fs::create_dir_all(pkg_dir.join("src")).unwrap();
		std::fs::write(
			pkg_dir.join("Cargo.toml"),
			format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
		)
		.unwrap();
		std::fs::write(pkg_dir.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
	}

	std::fs::write(root.join("monochange.toml"), config_toml).unwrap();
	run_git(root, &["add", "."]);
	run_git(root, &["commit", "-m", "initial commit"]);
	repo
}

fn cohort_release_record(
	cohort: Option<&str>,
	cut_base_commit: Option<&str>,
	target_id: &str,
	version_format: &str,
	tag_name: &str,
	version: &str,
) -> serde_json::Value {
	let mut record = json!({
		"schema_version": monochange_core::RELEASE_RECORD_SCHEMA_VERSION,
		"kind": monochange_core::RELEASE_RECORD_KIND,
		"created_at": "2026-01-01T00:00:00Z",
		"command": "monochange release",
		"version": version,
		"release_targets": [{
			"id": target_id,
			"kind": "package",
			"version": version,
			"version_format": version_format,
			"tag": true,
			"release": true,
			"tag_name": tag_name,
			"members": [target_id],
		}],
		"released_packages": [target_id],
		"changed_files": [],
	});

	if let Some(cohort) = cohort {
		record["cohort"] = json!(cohort);
	}
	if let Some(cut_base_commit) = cut_base_commit {
		record["cut_base_commit"] = json!(cut_base_commit);
	}

	record
}

fn commit_deleted_cut(
	root: &Path,
	branch: &str,
	record: &serde_json::Value,
	record_dir: &str,
	tag_name: Option<&str>,
) -> String {
	run_git(root, &["checkout", "main"]);
	run_git(root, &["checkout", "-b", branch]);
	write_release_record(root, record, record_dir);
	let release_commit = git_output(root, &["rev-parse", "HEAD"]);
	if let Some(tag_name) = tag_name {
		run_git(root, &["tag", tag_name]);
	}
	run_git(root, &["checkout", "main"]);
	run_git(root, &["branch", "-D", branch]);
	release_commit
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_deleted_cut_retry_respects_overrides_implicit_default_and_allowed_branches() {
	// 1. Global cut + delete, implicit default (`cli`), `backend` inherits cut+delete,
	// `frontend` overrides rolling, `sdk` overrides retention = keep.
	let global_cut_toml = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["release/*"]
enforce_for_publish = true

[source.pull_requests]
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
retention = "delete"

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"

[package.api]
path = "crates/api"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.custom]
path = "crates/custom"
type = "cargo"

[cohort.backend]
members = ["api"]

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests.cut]
retention = "keep"

[cohort.frontend]
members = ["web"]

[cohort.frontend.pull_requests]
strategy = "rolling"

[cohort.custom]
members = ["custom"]

[cohort.custom.pull_requests.cut]
branch_template = "cuts/{{ cohort }}-{{ cut_id }}"
"#;
	let repo = init_cohort_policy_repo(global_cut_toml);
	let root = repo.path();
	let cut_base = git_output(root, &["rev-parse", "HEAD"]);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();

	let default_commit = commit_deleted_cut(
		root,
		"release/default/v1.1.0",
		&cohort_release_record(None, Some(&cut_base), "cli", "primary", "v1.1.0", "1.1.0"),
		"v1.1.0",
		Some("v1.1.0"),
	);
	let backend_commit = commit_deleted_cut(
		root,
		"release/backend/api-v1.1.0",
		&cohort_release_record(
			Some("backend"),
			Some(&cut_base),
			"api",
			"namespaced",
			"api/v1.1.0",
			"1.1.0",
		),
		"backend-api-v1.1.0",
		Some("api/v1.1.0"),
	);
	let sdk_commit = commit_deleted_cut(
		root,
		"release/sdk/sdk-v1.1.0",
		&cohort_release_record(
			Some("sdk"),
			Some(&cut_base),
			"sdk",
			"namespaced",
			"sdk/v1.1.0",
			"1.1.0",
		),
		"sdk-v1.1.0",
		Some("sdk/v1.1.0"),
	);
	let frontend_commit = commit_deleted_cut(
		root,
		"release/frontend/web-v1.1.0",
		&cohort_release_record(
			Some("frontend"),
			Some(&cut_base),
			"web",
			"namespaced",
			"web/v1.1.0",
			"1.1.0",
		),
		"frontend-web-v1.1.0",
		Some("web/v1.1.0"),
	);
	let custom_commit = commit_deleted_cut(
		root,
		"cuts/custom-custom-v1.1.0",
		&cohort_release_record(
			Some("custom"),
			Some(&cut_base),
			"custom",
			"namespaced",
			"custom/v1.1.0",
			"1.1.0",
		),
		"custom-v1.1.0",
		Some("custom/v1.1.0"),
	);

	// Implicit `default` resolves `release/default/v1.1.0` (multi-cut template, not `release/v1.1.0`).
	let default_report = verify_release_ref_for_publish(
		root,
		&loaded,
		None,
		&PrereleaseConfiguration::default(),
		"v1.1.0",
	)
	.await
	.unwrap()
	.unwrap();
	assert_eq!(default_report.commit, default_commit);
	assert_eq!(
		default_report.matched_branch,
		"release/default/v1.1.0 (deleted cut branch)"
	);

	// Named `backend` resolves `release/backend/api-v1.1.0` for both inferred and explicit cohort.
	let backend = CohortSelector::named("backend").unwrap();
	for expected in [None, Some(&backend)] {
		let report = verify_release_ref_for_publish(
			root,
			&loaded,
			expected,
			&PrereleaseConfiguration::default(),
			"api/v1.1.0",
		)
		.await
		.unwrap()
		.unwrap();
		assert_eq!(report.commit, backend_commit);
		assert_eq!(
			report.matched_branch,
			"release/backend/api-v1.1.0 (deleted cut branch)"
		);
	}

	// `sdk` (`retention = "keep"`) and `frontend` (`strategy = "rolling"`) are NEVER eligible.
	for (label, commit) in [
		("sdk keep", &sdk_commit),
		("frontend rolling", &frontend_commit),
	] {
		let err = verify_release_ref_for_publish(
			root,
			&loaded,
			None,
			&PrereleaseConfiguration::default(),
			commit,
		)
		.await
		.expect_err(label)
		.to_string();
		assert!(
			err.contains("is not reachable from any configured release branch pattern [release/*]"),
			"{label}: {err}"
		);
	}

	// `custom` cut branch (`cuts/custom-custom-v1.1.0`) is rejected under `["release/*"]`,
	// and accepted only when `[source.releases].branches` allows `cuts/custom-*`.
	let custom_rejected = verify_release_ref_for_publish(
		root,
		&loaded,
		None,
		&PrereleaseConfiguration::default(),
		&custom_commit,
	)
	.await
	.expect_err("custom cut branch must respect allowed branch patterns")
	.to_string();
	assert!(
		custom_rejected.contains("release/*"),
		"unexpected custom rejection: {custom_rejected}"
	);

	let mut custom_allowed_loaded = loaded.clone();
	custom_allowed_loaded
		.configuration
		.source
		.as_mut()
		.unwrap()
		.releases
		.branches = vec!["cuts/custom-*".to_string()];
	let custom_report = verify_release_ref_for_publish(
		root,
		&custom_allowed_loaded,
		None,
		&PrereleaseConfiguration::default(),
		"custom/v1.1.0",
	)
	.await
	.unwrap()
	.unwrap();
	assert_eq!(
		custom_report.matched_branch,
		"cuts/custom-custom-v1.1.0 (deleted cut branch)"
	);

	// Restricting allowed branches to `release/default/*` rejects `backend` while keeping `default`.
	let mut default_only_loaded = loaded.clone();
	default_only_loaded
		.configuration
		.source
		.as_mut()
		.unwrap()
		.releases
		.branches = vec!["release/default/*".to_string()];
	assert!(
		verify_release_ref_for_publish(
			root,
			&default_only_loaded,
			Some(&CohortSelector::Default),
			&PrereleaseConfiguration::default(),
			"v1.1.0",
		)
		.await
		.is_ok()
	);
	assert!(
		verify_release_ref_for_publish(
			root,
			&default_only_loaded,
			Some(&backend),
			&PrereleaseConfiguration::default(),
			"api/v1.1.0",
		)
		.await
		.is_err()
	);

	// 2. Global `rolling` + `keep`, with `[cohort.backend]` overriding `strategy = "cut"` + `retention = "delete"`.
	let global_rolling_toml = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["release/*"]
enforce_for_publish = true

[source.pull_requests]
strategy = "rolling"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
retention = "keep"

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"

[package.api]
path = "crates/api"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.custom]
path = "crates/custom"
type = "cargo"

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests]
strategy = "cut"

[cohort.backend.pull_requests.cut]
retention = "delete"
"#;
	let rolling_repo = init_cohort_policy_repo(global_rolling_toml);
	let rolling_root = rolling_repo.path();
	let rolling_cut_base = git_output(rolling_root, &["rev-parse", "HEAD"]);
	let rolling_loaded =
		monochange_config::load_workspace_configuration_with_cohorts(rolling_root).unwrap();

	let rolling_backend_commit = commit_deleted_cut(
		rolling_root,
		"release/backend/api-v1.1.0",
		&cohort_release_record(
			Some("backend"),
			Some(&rolling_cut_base),
			"api",
			"namespaced",
			"api/v1.1.0",
			"1.1.0",
		),
		"backend-api-v1.1.0",
		Some("api/v1.1.0"),
	);
	let rolling_default_commit = commit_deleted_cut(
		rolling_root,
		"release/v1.1.0",
		&cohort_release_record(
			None,
			Some(&rolling_cut_base),
			"cli",
			"primary",
			"v1.1.0",
			"1.1.0",
		),
		"v1.1.0",
		Some("v1.1.0"),
	);

	let override_report = verify_release_ref_for_publish(
		rolling_root,
		&rolling_loaded,
		None,
		&PrereleaseConfiguration::default(),
		&rolling_backend_commit,
	)
	.await
	.unwrap()
	.unwrap();
	assert_eq!(
		override_report.matched_branch,
		"release/backend/api-v1.1.0 (deleted cut branch)"
	);

	assert!(
		verify_release_ref_for_publish(
			rolling_root,
			&rolling_loaded,
			None,
			&PrereleaseConfiguration::default(),
			&rolling_default_commit,
		)
		.await
		.is_err(),
		"rolling default cohort must not qualify for deleted cut retry"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_deleted_cut_retry_rejects_sibling_mismatch_ambiguous_invalid_and_legacy_crossovers()
{
	let config_toml = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["release/*"]
enforce_for_publish = true

[source.pull_requests]
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
retention = "delete"

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"

[package.api]
path = "crates/api"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.custom]
path = "crates/custom"
type = "cargo"

[cohort.backend]
members = ["api"]

[cohort.sdk]
members = ["sdk"]
"#;
	let repo = init_cohort_policy_repo(config_toml);
	let root = repo.path();
	let cut_base = git_output(root, &["rev-parse", "HEAD"]);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();
	let backend = CohortSelector::named("backend").unwrap();
	let sdk = CohortSelector::named("sdk").unwrap();
	let ghost = CohortSelector::named("ghost").unwrap();

	// Same-version sibling deleted cuts (`1.1.0` for both `backend` and `sdk`).
	let backend_commit = commit_deleted_cut(
		root,
		"release/backend/api-v1.1.0",
		&cohort_release_record(
			Some("backend"),
			Some(&cut_base),
			"api",
			"namespaced",
			"api/v1.1.0",
			"1.1.0",
		),
		"backend-api-v1.1.0",
		Some("api/v1.1.0"),
	);
	let sdk_commit = commit_deleted_cut(
		root,
		"release/sdk/sdk-v1.1.0",
		&cohort_release_record(
			Some("sdk"),
			Some(&cut_base),
			"sdk",
			"namespaced",
			"sdk/v1.1.0",
			"1.1.0",
		),
		"sdk-v1.1.0",
		Some("sdk/v1.1.0"),
	);

	// Expected cohort mismatch must fail closed with no sibling fallback.
	assert!(
		verify_release_ref_for_publish(
			root,
			&loaded,
			Some(&sdk),
			&PrereleaseConfiguration::default(),
			&backend_commit,
		)
		.await
		.is_err()
	);
	assert!(
		verify_release_ref_for_publish(
			root,
			&loaded,
			Some(&backend),
			&PrereleaseConfiguration::default(),
			&sdk_commit,
		)
		.await
		.is_err()
	);

	// Ambiguous commit with both `default` and `backend` records fails closed (no default fallback).
	run_git(root, &["checkout", "main"]);
	run_git(root, &["checkout", "-b", "release/ambiguous"]);
	let default_rec =
		cohort_release_record(None, Some(&cut_base), "cli", "primary", "v1.1.0", "1.1.0");
	let backend_rec = cohort_release_record(
		Some("backend"),
		Some(&cut_base),
		"api",
		"namespaced",
		"api/v1.2.0",
		"1.2.0",
	);
	std::fs::create_dir_all(root.join(".monochange/releases/v1.1.0")).unwrap();
	std::fs::write(
		root.join(".monochange/releases/v1.1.0/release.json"),
		serde_json::to_string_pretty(&default_rec).unwrap(),
	)
	.unwrap();
	std::fs::create_dir_all(root.join(".monochange/releases/api-v1.2.0")).unwrap();
	std::fs::write(
		root.join(".monochange/releases/api-v1.2.0/release.json"),
		serde_json::to_string_pretty(&backend_rec).unwrap(),
	)
	.unwrap();
	run_git(root, &["add", ".monochange/releases"]);
	run_git(root, &["commit", "-m", "chore(release): ambiguous records"]);
	let ambiguous_commit = git_output(root, &["rev-parse", "HEAD"]);
	run_git(root, &["tag", "v1.1.0"]);
	run_git(root, &["tag", "api/v1.2.0"]);
	run_git(root, &["checkout", "main"]);
	run_git(root, &["branch", "-D", "release/ambiguous"]);

	for expected in [None, Some(&CohortSelector::Default), Some(&backend)] {
		assert!(
			verify_release_ref_for_publish(
				root,
				&loaded,
				expected,
				&PrereleaseConfiguration::default(),
				&ambiguous_commit,
			)
			.await
			.is_err(),
			"ambiguous commit must fail closed for expected={expected:?}"
		);
	}

	// Unknown / invalid record cohort identities fail closed.
	for (label, raw_cohort, tag_name) in [
		("unknown cohort", "ghost", "ghost/v1.1.0"),
		("reserved default", "default", "bad-default/v1.1.0"),
		("invalid format", "Bad_Id", "bad-format/v1.1.0"),
	] {
		let bad_commit = commit_deleted_cut(
			root,
			&format!("release/bad-{tag_name}"),
			&cohort_release_record(
				Some(raw_cohort),
				Some(&cut_base),
				"api",
				"namespaced",
				tag_name,
				"1.1.0",
			),
			&tag_name.replace('/', "-"),
			Some(tag_name),
		);
		assert!(
			verify_release_ref_for_publish(
				root,
				&loaded,
				None,
				&PrereleaseConfiguration::default(),
				&bad_commit,
			)
			.await
			.is_err(),
			"{label} must fail closed"
		);
	}

	// Unknown expected cohort fails immediately with config error.
	let unknown_expected = verify_release_ref_for_publish(
		root,
		&loaded,
		Some(&ghost),
		&PrereleaseConfiguration::default(),
		&backend_commit,
	)
	.await
	.expect_err("unknown expected cohort must fail")
	.to_string();
	assert!(
		unknown_expected.contains("unknown release cohort `ghost`"),
		"{unknown_expected}"
	);

	// Invalid cut branch template fails safe on deleted cut retry.
	let mut bad_template_loaded = loaded.clone();
	bad_template_loaded
		.resolved_cohorts
		.iter_mut()
		.find(|cohort| cohort.id == "backend")
		.unwrap()
		.pull_requests
		.cut
		.branch_template = "release/{{ unsupported }}/{{ cut_id }}".to_string();
	let bad_template_err = verify_release_ref_for_publish(
		root,
		&bad_template_loaded,
		None,
		&PrereleaseConfiguration::default(),
		&backend_commit,
	)
	.await
	.expect_err("invalid cut branch template must fail")
	.to_string();
	assert!(
		bad_template_err.contains("unsupported placeholder"),
		"{bad_template_err}"
	);

	// Legacy no-cohort workspace rejects named cohort record and named expected cohort,
	// while still accepting a legacy default deleted cut.
	let legacy_loaded = monochange_config::LoadedWorkspaceConfiguration {
		configuration: loaded.configuration.clone(),
		cohorts: Vec::new(),
		resolved_cohorts: Vec::new(),
	};
	assert!(
		verify_release_ref_for_publish(
			root,
			&legacy_loaded,
			None,
			&PrereleaseConfiguration::default(),
			&backend_commit,
		)
		.await
		.is_err(),
		"legacy workspace must reject named cohort record"
	);
	let legacy_expected_err = verify_release_ref_for_publish(
		root,
		&legacy_loaded,
		Some(&backend),
		&PrereleaseConfiguration::default(),
		"main",
	)
	.await
	.expect_err("legacy workspace must reject named expected cohort")
	.to_string();
	assert!(
		legacy_expected_err.contains("does not declare any release cohorts"),
		"{legacy_expected_err}"
	);

	let legacy_default_commit = commit_deleted_cut(
		root,
		"release/v2.0.0",
		&cohort_release_record(None, Some(&cut_base), "cli", "primary", "v2.0.0", "2.0.0"),
		"v2.0.0",
		Some("v2.0.0"),
	);
	let legacy_report = verify_release_ref_for_publish(
		root,
		&legacy_loaded,
		None,
		&PrereleaseConfiguration::default(),
		&legacy_default_commit,
	)
	.await
	.unwrap()
	.unwrap();
	assert_eq!(
		legacy_report.matched_branch,
		"release/v2.0.0 (deleted cut branch)"
	);

	// Missing `[source]` returns `Ok(None)`.
	let mut no_source = loaded.clone();
	no_source.configuration.source = None;
	assert_eq!(
		verify_release_ref_for_publish(
			root,
			&no_source,
			Some(&backend),
			&PrereleaseConfiguration::default(),
			"HEAD",
		)
		.await
		.unwrap(),
		None
	);
}
