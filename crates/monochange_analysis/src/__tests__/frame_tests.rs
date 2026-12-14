use std::fs;

use monochange_test_helpers::git::git;
use temp_env::with_vars;
use tempfile::tempdir;

use super::*;

fn init_repo() -> tempfile::TempDir {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	fs::write(tempdir.path().join("README.md"), "hello\n")
		.unwrap_or_else(|error| panic!("write fixture: {error}"));

	git(tempdir.path(), &["init"]);
	git(tempdir.path(), &["config", "user.name", "monochange-tests"]);
	git(
		tempdir.path(),
		&["config", "user.email", "monochange-tests@example.com"],
	);
	git(tempdir.path(), &["add", "."]);
	git(tempdir.path(), &["commit", "-m", "initial"]);
	git(tempdir.path(), &["branch", "-M", "main"]);

	tempdir
}

#[test]
fn detect_uses_github_pr_environment_when_refs_exist() {
	let tempdir = init_repo();
	git(tempdir.path(), &["branch", "feature-branch"]);

	let frame = with_vars(
		[
			("GITHUB_EVENT_NAME", Some("pull_request")),
			("GITHUB_HEAD_REF", Some("feature-branch")),
			("GITHUB_BASE_REF", Some("main")),
		],
		|| ChangeFrame::detect(tempdir.path()),
	)
	.unwrap_or_else(|error| panic!("detect frame: {error}"));

	assert_eq!(
		frame,
		ChangeFrame::PullRequest {
			target: "main".to_string(),
			pr_branch: "feature-branch".to_string(),
		}
	);
}

#[test]
fn changed_files_for_paths_scopes_working_staged_and_branch_diffs() {
	let tempdir = init_repo();
	let root = tempdir.path();

	fs::create_dir_all(root.join("crates/a")).unwrap_or_else(|error| panic!("mkdir a: {error}"));
	fs::create_dir_all(root.join("fixtures/b")).unwrap_or_else(|error| panic!("mkdir b: {error}"));
	fs::write(root.join("crates/a/lib.rs"), "pub fn a() {}\n")
		.unwrap_or_else(|error| panic!("write a: {error}"));
	fs::write(root.join("fixtures/b/lib.rs"), "pub fn b() {}\n")
		.unwrap_or_else(|error| panic!("write b: {error}"));
	git(root, &["add", "."]);
	git(root, &["commit", "-m", "add packages"]);

	// Modify tracked file in crates/a and add untracked file in fixtures/b.
	fs::write(root.join("crates/a/lib.rs"), "pub fn a() -> usize { 1 }\n")
		.unwrap_or_else(|error| panic!("edit a: {error}"));
	fs::write(root.join("fixtures/b/untracked.rs"), "pub fn u() {}\n")
		.unwrap_or_else(|error| panic!("write untracked: {error}"));

	let scoped = ChangeFrame::WorkingDirectory
		.changed_files_for_paths(root, &[std::path::PathBuf::from("crates/a")])
		.unwrap_or_else(|error| panic!("scoped working diff: {error}"));
	assert_eq!(scoped, vec![std::path::PathBuf::from("crates/a/lib.rs")]);

	let unscoped = ChangeFrame::WorkingDirectory
		.changed_files_for_paths(root, &[])
		.unwrap_or_else(|error| panic!("unscoped working diff: {error}"));
	assert!(unscoped.contains(&std::path::PathBuf::from("crates/a/lib.rs")));
	assert!(unscoped.contains(&std::path::PathBuf::from("fixtures/b/untracked.rs")));

	git(root, &["add", "crates/a/lib.rs", "fixtures/b/untracked.rs"]);
	let staged = ChangeFrame::StagedOnly
		.changed_files_for_paths(root, &[std::path::PathBuf::from("crates/a")])
		.unwrap_or_else(|error| panic!("scoped staged diff: {error}"));
	assert_eq!(staged, vec![std::path::PathBuf::from("crates/a/lib.rs")]);

	git(root, &["commit", "-m", "update both"]);
	let range = ChangeFrame::BranchRange {
		base: "HEAD~1".to_string(),
		head: "HEAD".to_string(),
	}
	.changed_files_for_paths(root, &[std::path::PathBuf::from("crates/a")])
	.unwrap_or_else(|error| panic!("scoped branch diff: {error}"));
	assert_eq!(range, vec![std::path::PathBuf::from("crates/a/lib.rs")]);
}
