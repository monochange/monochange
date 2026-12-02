//! Shared helpers for the `ci` unit tests.

use std::path::Path;
use std::process::Command as ProcessCommand;

use monochange_core::MonochangeResult;

use crate::run_with_args_in_dir;

/// GitHub Actions context `ci decide` reads when the matching flag is absent.
///
/// The `test` job on `main` exports these. An inherited `GITHUB_REF=refs/heads/main`
/// applies the main-branch rigor floor even when a test passes `--branch` for a
/// pull request, because main detection accepts either the branch or the full ref.
const GITHUB_ACTIONS_CONTEXT: &[&str] = &[
	"GITHUB_EVENT_NAME",
	"GITHUB_REF_NAME",
	"GITHUB_REF",
	"GITHUB_SHA",
	"GITHUB_OUTPUT",
];

/// Run `action` with the runner's GitHub Actions context removed.
///
/// `env` is applied after that removal, so a test can still set `GITHUB_REF` when
/// it is exercising the main-branch floor. One `temp_env` scope covers both: nesting
/// another scope deadlocks on `temp_env`'s process-wide lock.
pub(super) fn without_github_actions_context<T>(
	env: &[(&str, Option<&str>)],
	action: impl FnOnce() -> T,
) -> T {
	let mut updates: Vec<(&str, Option<&str>)> = GITHUB_ACTIONS_CONTEXT
		.iter()
		.copied()
		.map(|name| (name, None))
		.collect();

	for &(key, value) in env {
		if let Some(existing) = updates.iter_mut().find(|(name, _)| *name == key) {
			existing.1 = value;
		} else {
			updates.push((key, value));
		}
	}

	temp_env::with_vars(updates, action)
}

/// Run `monochange` with `args` inside `root`.
///
/// GitHub Actions context inherited from the test process is removed. Pass those
/// variables through [`run_mc_with_env`] when the test needs them.
pub(super) fn run_mc(root: &Path, args: &[&str]) -> MonochangeResult<String> {
	run_mc_with_env(root, args, &[])
}

/// Run `monochange` with `args` inside `root` and explicit environment overrides.
pub(super) fn run_mc_with_env(
	root: &Path,
	args: &[&str],
	env: &[(&str, Option<&str>)],
) -> MonochangeResult<String> {
	without_github_actions_context(env, || execute_mc(root, args))
}

/// Invoke the in-process CLI. Caller has already isolated the process environment.
fn execute_mc(root: &Path, args: &[&str]) -> MonochangeResult<String> {
	let runtime = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.unwrap();
	let mut full_args = vec![std::ffi::OsString::from("monochange")];

	full_args.extend(args.iter().map(std::ffi::OsString::from));

	runtime.block_on(run_with_args_in_dir("monochange", full_args, root))
}

/// Initialise a git repository with an `origin` remote.
pub(super) fn init_git_repo_with_origin(root: &Path, origin_url: &str) {
	ProcessCommand::new("git")
		.current_dir(root)
		.args(["init"])
		.output()
		.unwrap();
	ProcessCommand::new("git")
		.current_dir(root)
		.args(["remote", "add", "origin", origin_url])
		.output()
		.unwrap();
}
