#![allow(clippy::disallowed_methods)]
use std::fs;
use std::process::Stdio;

use tempfile::tempdir;

use super::*;

fn git(root: &Path, args: &[&str]) {
	let output = monochange_core::git::git_command(root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed: {}{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
}

fn git_output(root: &Path, args: &[&str]) -> String {
	let output = monochange_core::git::git_command(root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed: {}{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8(output.stdout)
		.unwrap_or_else(|error| panic!("git stdout utf8: {error}"))
		.trim()
		.to_string()
}

fn init_git_repo(root: &Path) {
	git(root, &["init", "-b", "main"]);
	git(root, &["config", "user.name", "monochange tests"]);
	git(root, &["config", "user.email", "monochange@example.com"]);
	git(root, &["config", "commit.gpgsign", "false"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn git_stage_paths_returns_ok_when_all_paths_are_non_stageable() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	fs::write(root.join(".gitignore"), ".monochange/\n")
		.unwrap_or_else(|error| panic!("write .gitignore: {error}"));
	fs::write(root.join("tracked.txt"), "tracked\n")
		.unwrap_or_else(|error| panic!("write tracked file: {error}"));
	fs::create_dir_all(root.join(".monochange/releases"))
		.unwrap_or_else(|error| panic!("create release state: {error}"));
	fs::write(root.join(".monochange/releases/release.json"), "{}\n")
		.unwrap_or_else(|error| panic!("write release state: {error}"));
	init_git_repo(root);
	git(root, &["add", "."]);

	git(root, &["add", "-f", ".monochange/releases/release.json"]);
	git(root, &["commit", "-m", "initial"]);
	fs::create_dir_all(root.join(".monochange/local"))
		.unwrap_or_else(|error| panic!("create .monochange: {error}"));
	fs::write(root.join(".monochange/local/release-manifest.json"), "{}\n")
		.unwrap_or_else(|error| panic!("write release manifest: {error}"));
	fs::write(
		root.join(".monochange/releases/release.json"),
		"{\"released\":true}\n",
	)
	.unwrap_or_else(|error| panic!("update release state: {error}"));
	fs::write(root.join("untracked.txt"), "untracked\n")
		.unwrap_or_else(|error| panic!("write untracked file: {error}"));

	git_stage_paths(
		root,
		&[
			PathBuf::from(".monochange/local/release-manifest.json"),
			PathBuf::from(".monochange/releases/release.json"),
			PathBuf::from("untracked.txt"),
			PathBuf::from(".changeset/missing.md"),
		],
	)
	.await
	.unwrap_or_else(|error| panic!("git stage paths: {error}"));

	assert_eq!(
		git_output(root, &["diff", "--cached", "--name-only"]),
		".monochange/releases/release.json\nuntracked.txt"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn git_changed_paths_lists_what_stage_all_would_commit() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	init_git_repo(root);
	fs::write(root.join(".gitignore"), "/target\n")
		.unwrap_or_else(|error| panic!("write gitignore: {error}"));
	fs::write(root.join("kept.txt"), "kept\n")
		.unwrap_or_else(|error| panic!("write kept: {error}"));
	fs::write(root.join("edited.txt"), "before\n")
		.unwrap_or_else(|error| panic!("write edited: {error}"));
	fs::write(root.join("removed.txt"), "removed\n")
		.unwrap_or_else(|error| panic!("write removed: {error}"));
	git(root, &["add", "."]);
	git(root, &["commit", "-m", "initial"]);

	fs::write(root.join("edited.txt"), "after\n")
		.unwrap_or_else(|error| panic!("edit file: {error}"));
	fs::remove_file(root.join("removed.txt"))
		.unwrap_or_else(|error| panic!("remove file: {error}"));
	fs::write(root.join("staged.txt"), "staged\n")
		.unwrap_or_else(|error| panic!("write staged: {error}"));
	git(root, &["add", "staged.txt"]);
	fs::write(root.join("untracked.txt"), "untracked\n")
		.unwrap_or_else(|error| panic!("write untracked: {error}"));
	fs::create_dir_all(root.join("target"))
		.unwrap_or_else(|error| panic!("create target: {error}"));
	fs::write(root.join("target/ignored.txt"), "ignored\n")
		.unwrap_or_else(|error| panic!("write ignored: {error}"));

	let paths = git_changed_paths(root)
		.await
		.unwrap_or_else(|error| panic!("list changed paths: {error}"));

	assert_eq!(
		paths,
		["edited.txt", "removed.txt", "staged.txt", "untracked.txt"]
			.map(PathBuf::from)
			.to_vec()
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn git_checkout_branch_and_first_parent_commit_handle_start_points_and_root_commits() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	init_git_repo(root);
	fs::write(root.join("README.md"), "first\n")
		.unwrap_or_else(|error| panic!("write first: {error}"));
	git(root, &["add", "."]);
	git(root, &["commit", "-m", "root commit"]);
	let root_sha = git_output(root, &["rev-parse", "HEAD"]);

	assert_eq!(
		git_first_parent_commit(root, &root_sha)
			.await
			.unwrap_or_else(|error| panic!("root parent: {error}")),
		None
	);

	fs::write(root.join("README.md"), "second\n")
		.unwrap_or_else(|error| panic!("write second: {error}"));
	git(root, &["add", "."]);
	git(root, &["commit", "-m", "second commit"]);
	let second_sha = git_output(root, &["rev-parse", "HEAD"]);

	assert_eq!(
		git_first_parent_commit(root, &second_sha)
			.await
			.unwrap_or_else(|error| panic!("second parent: {error}")),
		Some(root_sha.clone())
	);

	git_checkout_branch_at(root, "release/v1.0.0", Some(&root_sha))
		.await
		.unwrap_or_else(|error| panic!("checkout at start point: {error}"));
	assert_eq!(
		git_output(root, &["rev-parse", "--abbrev-ref", "HEAD"]),
		"release/v1.0.0"
	);
	assert_eq!(git_output(root, &["rev-parse", "HEAD"]), root_sha);

	// Non-git directory surfaces a git status error cleanly and returns empty merged tags.
	let non_git = tempdir_non_git();
	assert!(git_changed_paths(non_git.path()).await.is_err());
	assert!(
		git_merged_tags(non_git.path(), "HEAD")
			.await
			.unwrap_or_else(|error| panic!("merged tags in non-git dir: {error}"))
			.is_empty()
	);
}

fn tempdir_non_git() -> tempfile::TempDir {
	tempdir().unwrap_or_else(|error| panic!("non-git tempdir: {error}"))
}

#[tokio::test]
async fn checked_out_branch_separates_detached_heads_from_git_failures() {
	let tempdir = tempdir().unwrap();
	let root = tempdir.path();
	init_git_repo(root);

	let branch = git_checked_out_branch(root).await.unwrap();
	assert_eq!(branch.as_deref(), Some("main"));

	let tree = git_output(root, &["write-tree"]);
	let commit = git_output(root, &["commit-tree", &tree, "-m", "initial"]);
	git(root, &["update-ref", "--no-deref", "HEAD", &commit]);
	assert_eq!(git_checked_out_branch(root).await.unwrap(), None);

	fs::write(root.join(".git/HEAD"), "not a ref\n").unwrap();
	let error = git_checked_out_branch(root).await.unwrap_err().to_string();
	assert!(
		error.contains("failed to read the checked-out branch"),
		"{error}"
	);
}
