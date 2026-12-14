//! Change frame detection and management.
//!
//! A "change frame" defines the boundaries of what changes to analyze:
//! working directory vs last commit, branch vs main, PR vs target, etc.

use std::env;
use std::fmt;
use std::path::Path;
use std::process::Command;

use monochange_core::MonochangeError;
use serde::Deserialize;
use serde::Serialize;

/// Error type for frame detection failures.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
	/// Git operation failed
	#[error("git error: {0}")]
	Git(String),

	/// Environment detection failed
	#[error("environment error: {0}")]
	Environment(String),

	/// Invalid frame specification
	#[error("invalid frame: {0}")]
	InvalidFrame(String),
}

impl From<FrameError> for MonochangeError {
	fn from(e: FrameError) -> Self {
		MonochangeError::Discovery(e.to_string())
	}
}

/// The context for analyzing changes.
///
/// Determines what "base" and "head" mean for diff analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeFrame {
	/// Working directory changes vs HEAD.
	///
	/// Includes both staged and unstaged changes.
	WorkingDirectory,

	/// Branch comparison: base..head
	BranchRange {
		/// Base branch (e.g., "main")
		base: String,
		/// Head branch (e.g., "feature-branch")
		head: String,
	},

	/// PR comparison: `target..pr_branch`
	PullRequest {
		/// Target branch (e.g., "main")
		target: String,
		/// PR source branch
		pr_branch: String,
	},

	/// Staged changes only (for pre-commit hooks).
	StagedOnly,

	/// Custom revision range.
	CustomRange {
		/// Base revision
		base: String,
		/// Head revision
		head: String,
	},
}

impl fmt::Display for ChangeFrame {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::WorkingDirectory => write!(f, "working directory"),
			Self::BranchRange { base, head } | Self::CustomRange { base, head } => {
				write!(f, "{base}..{head}")
			}
			Self::PullRequest { target, pr_branch } => {
				write!(f, "PR: {target} <- {pr_branch}")
			}
			Self::StagedOnly => write!(f, "staged only"),
		}
	}
}

impl ChangeFrame {
	/// Detect the appropriate frame based on git state and environment.
	///
	/// Detection priority:
	/// 1. CI/CD environment variables (PR detection)
	/// 2. Branch vs default branch
	/// 3. Working directory changes
	///
	/// # Errors
	///
	/// Returns an error if git state cannot be determined.
	pub fn detect(repo_root: &Path) -> Result<Self, FrameError> {
		if let Some(pr_info) = detect_pr_environment(repo_root) {
			return Ok(Self::PullRequest {
				target: pr_info.target_branch,
				pr_branch: pr_info.source_branch,
			});
		}

		let current = get_current_branch(repo_root)?;
		let default = default_branch_name(repo_root).unwrap_or_else(|_| "main".to_string());

		if current != default {
			let merge_base = get_merge_base(repo_root, &default, &current)?;

			return Ok(Self::BranchRange {
				base: merge_base,
				head: current,
			});
		}

		Ok(Self::WorkingDirectory)
	}

	/// Get the git revision range for diff commands.
	///
	/// Returns a string suitable for `git diff` or `git log` commands.
	#[must_use]
	pub fn revision_range(&self) -> String {
		match self {
			Self::WorkingDirectory => "HEAD".to_string(),
			Self::BranchRange { base, head } | Self::CustomRange { base, head } => {
				format!("{base}..{head}")
			}
			Self::PullRequest { target, pr_branch } => format!("{target}...{pr_branch}"),
			Self::StagedOnly => "--staged".to_string(),
		}
	}

	/// Get the base revision for comparison.
	#[must_use]
	pub fn base_revision(&self) -> Option<&str> {
		match self {
			Self::WorkingDirectory | Self::StagedOnly => Some("HEAD"),
			Self::BranchRange { base, .. } | Self::CustomRange { base, .. } => Some(base.as_str()),
			Self::PullRequest { target, .. } => Some(target.as_str()),
		}
	}

	/// Get the head revision for comparison.
	#[must_use]
	pub fn head_revision(&self) -> Option<&str> {
		match self {
			Self::WorkingDirectory => None, // Working directory has no revision
			Self::BranchRange { head, .. } | Self::CustomRange { head, .. } => Some(head.as_str()),
			Self::PullRequest { pr_branch, .. } => Some(pr_branch.as_str()),
			Self::StagedOnly => Some("HEAD"),
		}
	}

	/// Check if this frame includes unstaged changes.
	#[must_use]
	pub fn includes_unstaged(&self) -> bool {
		matches!(self, Self::WorkingDirectory)
	}

	/// Check if this frame includes staged changes.
	#[must_use]
	pub fn includes_staged(&self) -> bool {
		matches!(self, Self::WorkingDirectory | Self::StagedOnly)
	}

	/// Get the list of changed files for this frame.
	///
	/// # Errors
	///
	/// Returns an error if git commands fail.
	pub fn changed_files(&self, repo_root: &Path) -> Result<Vec<std::path::PathBuf>, FrameError> {
		self.changed_files_for_paths(repo_root, &[])
	}

	/// Get the list of changed files for this frame, optionally scoped to `pathspecs`.
	///
	/// Passing configured package roots avoids scanning unrelated directory trees
	/// (such as large test fixture directories) when running `git ls-files --others`
	/// on a working-directory frame.
	///
	/// # Errors
	///
	/// Returns an error if git commands fail.
	pub fn changed_files_for_paths(
		&self,
		repo_root: &Path,
		pathspecs: &[std::path::PathBuf],
	) -> Result<Vec<std::path::PathBuf>, FrameError> {
		let pathspec_strings: Vec<String> = pathspecs
			.iter()
			.map(|path| path.to_string_lossy().into_owned())
			.collect();
		let pathspec_refs: Vec<&str> = pathspec_strings.iter().map(String::as_str).collect();

		let output = match self {
			Self::WorkingDirectory => {
				let mut diff_args: Vec<&str> = vec!["HEAD", "--diff-filter=ACMRTD"];
				let mut untracked_args: Vec<&str> =
					vec!["ls-files", "--others", "--exclude-standard"];
				if !pathspec_refs.is_empty() {
					diff_args.push("--");
					diff_args.extend(pathspec_refs.iter().copied());
					untracked_args.push("--");
					untracked_args.extend(pathspec_refs.iter().copied());
				}
				let (diff_res, untracked_res) = std::thread::scope(|scope| {
					let diff_handle = scope.spawn(|| run_git_diff_name_only(repo_root, &diff_args));
					let untracked_handle =
						scope.spawn(|| run_git_lines(repo_root, &untracked_args));
					let diff = diff_handle.join().unwrap_or_else(|_| {
						Err(FrameError::Git("git diff worker panicked".to_string()))
					});
					let untracked = untracked_handle.join().unwrap_or_else(|_| {
						Err(FrameError::Git("git ls-files worker panicked".to_string()))
					});
					(diff, untracked)
				});
				let mut changed = diff_res?;
				// patch-coverage:ignore-start -- working-directory tests cover untracked files; llvm-cov attributes the fallible extend expression inconsistently.
				changed.extend(untracked_res?);
				// patch-coverage:ignore-end
				changed.sort();
				changed.dedup();
				return Ok(changed);
			}
			Self::StagedOnly => {
				let mut args: Vec<&str> = vec!["--staged", "--diff-filter=ACMRTD"];
				if !pathspec_refs.is_empty() {
					args.push("--");
					args.extend(pathspec_refs.iter().copied());
				}
				run_git_diff_name_only(repo_root, &args)?
			}
			Self::BranchRange { base, head } | Self::CustomRange { base, head } => {
				let mut args: Vec<&str> = vec![base, head, "--diff-filter=ACMRTD"];
				if !pathspec_refs.is_empty() {
					args.push("--");
					args.extend(pathspec_refs.iter().copied());
				}
				run_git_diff_name_only(repo_root, &args)?
			}
			Self::PullRequest { .. } => {
				let range = self.revision_range();
				let mut args: Vec<&str> = vec![&range, "--diff-filter=ACMRTD"];
				if !pathspec_refs.is_empty() {
					args.push("--");
					args.extend(pathspec_refs.iter().copied());
				}
				run_git_diff_name_only(repo_root, &args)?
			}
		};

		Ok(output)
	}
}

/// Information about a PR environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrEnvironment {
	/// Source branch of the PR
	pub source_branch: String,
	/// Target branch of the PR
	pub target_branch: String,
	/// PR number if available
	pub pr_number: Option<String>,
	/// Provider (GitHub, GitLab, etc.)
	pub provider: String,
}

/// Detect PR environment from common CI/CD variables.
fn detect_pr_environment(repo_root: &Path) -> Option<PrEnvironment> {
	let pr_info = detect_raw_pr_environment()?;
	let target_branch = resolve_pr_target_branch(repo_root, &pr_info.target_branch)?;
	let source_branch = resolve_pr_source_branch(repo_root, &pr_info.source_branch)?;

	Some(PrEnvironment {
		source_branch,
		target_branch,
		pr_number: pr_info.pr_number,
		provider: pr_info.provider,
	})
}

fn detect_raw_pr_environment() -> Option<PrEnvironment> {
	if let Ok(event_name) = env::var("GITHUB_EVENT_NAME")
		&& (event_name == "pull_request" || event_name == "pull_request_target")
	{
		return Some(PrEnvironment {
			source_branch: env::var("GITHUB_HEAD_REF").ok()?,
			target_branch: env::var("GITHUB_BASE_REF").ok()?,
			pr_number: env::var("GITHUB_EVENT_NUMBER").ok(),
			provider: "github".to_string(),
		});
	}

	if env::var("GITLAB_CI").is_ok() {
		let source = env::var("CI_MERGE_REQUEST_SOURCE_BRANCH_NAME")
			.or_else(|_| env::var("CI_COMMIT_REF_NAME"))
			.ok()?;
		let target = env::var("CI_MERGE_REQUEST_TARGET_BRANCH_NAME")
			.or_else(|_| env::var("CI_DEFAULT_BRANCH"))
			.ok()?;

		return Some(PrEnvironment {
			source_branch: source,
			target_branch: target,
			pr_number: env::var("CI_MERGE_REQUEST_IID").ok(),
			provider: "gitlab".to_string(),
		});
	}

	if env::var("CIRCLECI").is_ok() {
		return Some(PrEnvironment {
			source_branch: env::var("CIRCLE_BRANCH").ok()?,
			target_branch: env::var("CIRCLE_TARGET_BRANCH")
				.or_else(|_| env::var("CIRCLE_DEFAULT_BRANCH"))
				.unwrap_or_else(|_| "main".to_string()),
			pr_number: env::var("CIRCLE_PR_NUMBER").ok(),
			provider: "circleci".to_string(),
		});
	}

	if env::var("TRAVIS").is_ok() {
		let pr = env::var("TRAVIS_PULL_REQUEST").ok();
		let is_pr = pr.as_deref() != Some("false");

		if is_pr {
			return Some(PrEnvironment {
				source_branch: env::var("TRAVIS_PULL_REQUEST_BRANCH").ok()?,
				target_branch: env::var("TRAVIS_BRANCH").ok()?,
				pr_number: pr,
				provider: "travis".to_string(),
			});
		}
	}

	if env::var("TF_BUILD").is_ok() {
		let reason = env::var("BUILD_REASON").ok()?;

		if reason == "PullRequest" {
			return Some(PrEnvironment {
				source_branch: env::var("SYSTEM_PULLREQUEST_SOURCEBRANCH")
					.ok()?
					.trim_start_matches("refs/heads/")
					.to_string(),
				target_branch: env::var("SYSTEM_PULLREQUEST_TARGETBRANCH")
					.ok()?
					.trim_start_matches("refs/heads/")
					.to_string(),
				pr_number: env::var("SYSTEM_PULLREQUEST_PULLREQUESTNUMBER").ok(),
				provider: "azure".to_string(),
			});
		}
	}

	if env::var("BUILDKITE").is_ok() {
		return Some(PrEnvironment {
			source_branch: env::var("BUILDKITE_BRANCH").ok()?,
			target_branch: env::var("BUILDKITE_PULL_REQUEST_BASE_BRANCH")
				.or_else(|_| env::var("BUILDKITE_DEFAULT_BRANCH"))
				.unwrap_or_else(|_| "main".to_string()),
			pr_number: env::var("BUILDKITE_PULL_REQUEST").ok(),
			provider: "buildkite".to_string(),
		});
	}

	None
}

fn resolve_pr_target_branch(repo_root: &Path, branch: &str) -> Option<String> {
	resolve_revision_alias(repo_root, &[branch.to_string(), format!("origin/{branch}")])
}

fn resolve_pr_source_branch(repo_root: &Path, branch: &str) -> Option<String> {
	let mut candidates = vec![branch.to_string(), format!("origin/{branch}")];

	if is_detached_head(repo_root) {
		candidates.push("HEAD".to_string());
	}

	resolve_revision_alias(repo_root, &candidates)
}

fn resolve_revision_alias(repo_root: &Path, candidates: &[String]) -> Option<String> {
	for candidate in candidates {
		if revision_exists(repo_root, candidate) {
			return Some(candidate.clone());
		}
	}

	None
}

fn revision_exists(repo_root: &Path, revision: &str) -> bool {
	let Ok(output) = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(["rev-parse", "--verify", revision])
		.output()
	else {
		return false;
	};

	output.status.success()
}

fn is_detached_head(repo_root: &Path) -> bool {
	let Ok(output) = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(["branch", "--show-current"])
		.output()
	else {
		return false;
	};

	output.status.success() && String::from_utf8_lossy(&output.stdout).trim().is_empty()
}

fn get_current_branch(repo_root: &Path) -> Result<String, FrameError> {
	let git_dir = repo_root.join(".git");
	if git_dir.is_dir()
		&& let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD"))
		&& let Some(branch) = head.trim().strip_prefix("ref: refs/heads/")
		&& !branch.is_empty()
	{
		return Ok(branch.to_string());
	}

	let output = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(["branch", "--show-current"])
		.output()
		.map_err(|e| FrameError::Git(format!("failed to run git branch: {e}")))?;

	if !output.status.success() {
		return Err(FrameError::Git("git branch command failed".to_string()));
	}

	let branch = String::from_utf8(output.stdout)
		.map_err(|e| FrameError::Git(format!("invalid utf-8: {e}")))?
		.trim()
		.to_string();

	if branch.is_empty() {
		// Detached HEAD - try to get from env or use short sha
		return get_branch_from_env().or_else(|_| get_short_sha(repo_root));
	}

	Ok(branch)
}

pub(crate) fn default_branch_name(repo_root: &Path) -> Result<String, FrameError> {
	let git_dir = repo_root.join(".git");
	if git_dir.is_dir() {
		let origin_head_path = git_dir.join("refs/remotes/origin/HEAD");
		if let Ok(origin_head) = std::fs::read_to_string(&origin_head_path)
			&& let Some(branch) = origin_head.trim().strip_prefix("ref: refs/remotes/origin/")
			&& !branch.is_empty()
		{
			return Ok(branch.to_string());
		}

		let packed_has_origin_head = std::fs::read_to_string(git_dir.join("packed-refs"))
			.is_ok_and(|contents| contents.contains("refs/remotes/origin/HEAD"));
		if !packed_has_origin_head && !origin_head_path.exists() {
			for branch in ["main", "master"] {
				if git_dir.join("refs/heads").join(branch).is_file() {
					return Ok(branch.to_string());
				}
			}
		}
	}

	let output = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(["rev-parse", "--abbrev-ref", "origin/HEAD"])
		.output();

	if let Ok(output) = output
		&& output.status.success()
	{
		let branch = String::from_utf8(output.stdout)
			.map_err(|e| FrameError::Git(format!("invalid utf-8: {e}")))?
			.trim()
			.trim_start_matches("origin/")
			.to_string();

		if !branch.is_empty() {
			return Ok(branch);
		}
	}

	for branch in ["main", "master"] {
		let output = Command::new(monochange_core::git::git_binary())
			.current_dir(repo_root)
			.args(["rev-parse", "--verify", branch])
			.output();

		if let Ok(output) = output
			&& output.status.success()
		{
			return Ok(branch.to_string());
		}
	}

	Err(FrameError::Git(
		"could not determine default branch".to_string(),
	))
}

fn get_merge_base(repo_root: &Path, base: &str, head: &str) -> Result<String, FrameError> {
	let output = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(["merge-base", base, head])
		.output()
		.map_err(|e| FrameError::Git(format!("failed to run git merge-base: {e}")))?;

	if !output.status.success() {
		// If merge-base fails, just use the base branch
		return Ok(base.to_string());
	}

	let sha = String::from_utf8(output.stdout)
		.map_err(|e| FrameError::Git(format!("invalid utf-8: {e}")))?
		.trim()
		.to_string();

	Ok(sha)
}

fn get_branch_from_env() -> Result<String, FrameError> {
	for var in [
		"GITHUB_REF_NAME",
		"CI_COMMIT_REF_NAME",
		"CIRCLE_BRANCH",
		"TRAVIS_BRANCH",
		"BUILDKITE_BRANCH",
		"BITBUCKET_BRANCH",
	] {
		if let Ok(branch) = env::var(var) {
			return Ok(branch);
		}
	}

	Err(FrameError::Environment(
		"could not determine branch from environment".to_string(),
	))
}

fn get_short_sha(repo_root: &Path) -> Result<String, FrameError> {
	let output = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(["rev-parse", "--short", "HEAD"])
		.output()
		.map_err(|e| FrameError::Git(format!("failed to run git rev-parse: {e}")))?;

	if !output.status.success() {
		return Err(FrameError::Git("git rev-parse command failed".to_string()));
	}

	let sha = String::from_utf8(output.stdout)
		.map_err(|e| FrameError::Git(format!("invalid utf-8: {e}")))?
		.trim()
		.to_string();

	Ok(sha)
}

fn run_git_diff_name_only(
	repo_root: &Path,
	args: &[&str],
) -> Result<Vec<std::path::PathBuf>, FrameError> {
	let mut cmd = Command::new(monochange_core::git::git_binary());
	cmd.current_dir(repo_root).arg("diff").arg("--name-only");
	cmd.args(args);

	let output = cmd
		.output()
		.map_err(|e| FrameError::Git(format!("failed to run git diff: {e}")))?;

	if !output.status.success() {
		return Err(FrameError::Git("git diff command failed".to_string()));
	}

	let stdout = String::from_utf8(output.stdout)
		.map_err(|e| FrameError::Git(format!("invalid utf-8: {e}")))?;

	let files: Vec<std::path::PathBuf> = stdout
		.lines()
		.filter(|line| !line.is_empty())
		.map(std::path::PathBuf::from)
		.collect();

	Ok(files)
}

fn run_git_lines(repo_root: &Path, args: &[&str]) -> Result<Vec<std::path::PathBuf>, FrameError> {
	let output = Command::new(monochange_core::git::git_binary())
		.current_dir(repo_root)
		.args(args)
		.output()
		.map_err(|error| FrameError::Git(format!("failed to run git {args:?}: {error}")))?;

	if !output.status.success() {
		return Err(FrameError::Git(format!("git {args:?} failed")));
	}

	String::from_utf8(output.stdout)
		.map_err(|error| FrameError::Git(format!("invalid utf-8 from git {args:?}: {error}")))
		.map(|stdout| {
			stdout
				.lines()
				.filter(|line| !line.is_empty())
				.map(std::path::PathBuf::from)
				.collect()
		})
}

#[cfg(test)]
#[path = "__tests__/frame_tests.rs"]
mod tests;
