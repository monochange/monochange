use std::path::Path;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;

use monochange_core::CommitMessage;
use monochange_core::DiscoveryPathFilter;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::git::git_command_output;
use monochange_core::git::git_error_detail;
use monochange_core::git::git_stage_all_command;
use monochange_core::git::git_stage_paths_command;
use monochange_core::git::git_stderr_trimmed;
use monochange_core::git::git_stdout_trimmed;
use monochange_core::git::run_git_commit_message;
#[must_use = "the tag commit result must be checked"]
pub(crate) async fn resolve_git_tag_commit(
	root: &Path,
	tag_name: &str,
) -> MonochangeResult<String> {
	run_git_capture(
		root,
		&[
			"rev-parse",
			"--verify",
			&format!("refs/tags/{tag_name}^{{commit}}"),
		],
		&format!("release tag {tag_name} could not be found"),
	)
	.await
}

pub(crate) async fn git_is_ancestor(
	root: &Path,
	ancestor: &str,
	descendant: &str,
) -> MonochangeResult<bool> {
	let output = git_command_output(root, &["merge-base", "--is-ancestor", ancestor, descendant])
		.await
		.map_err(|error| {
			MonochangeError::Discovery(format!("failed to compare commit ancestry: {error}"))
		})?;

	match output.status.code() {
		Some(0) => Ok(true),
		Some(1) => Ok(false),
		_ => Err(MonochangeError::Discovery(git_stderr_trimmed(&output))),
	}
}

/// Atomically create or update multiple lightweight tags in a single `git update-ref --stdin` call.
pub(crate) async fn update_git_tags_batch(
	root: &Path,
	updates: &[(&str, &str)],
) -> MonochangeResult<()> {
	if updates.is_empty() {
		return Ok(());
	}

	let mut stdin_payload = String::new();
	for (tag_name, target_commit) in updates {
		stdin_payload.push_str("update refs/tags/");
		stdin_payload.push_str(tag_name);
		stdin_payload.push(' ');
		stdin_payload.push_str(target_commit);
		stdin_payload.push('\n');
	}

	let root = root.to_path_buf();
	let output = tokio::task::spawn_blocking(move || {
		use std::io::Write as _;
		use std::process::Stdio;

		let mut child = ProcessCommand::new(monochange_core::git::git_binary())
			.current_dir(&root)
			.args(["update-ref", "--stdin"])
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.stderr(Stdio::piped())
			.spawn()?;
		if let Some(mut stdin) = child.stdin.take() {
			stdin.write_all(stdin_payload.as_bytes())?;
		}
		child.wait_with_output()
	})
	.await
	.map_err(|error| MonochangeError::Io(format!("failed to join git update-ref task: {error}")))?
	.map_err(|error| {
		MonochangeError::Discovery(format!("failed to update release tags: {error}"))
	})?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to update release tags: {}",
			git_error_detail(&output)
		)));
	}

	Ok(())
}

/// Resolve all local `refs/tags/*` to their peeled commit SHAs in a single
/// `git for-each-ref` call.
#[must_use = "the tag commit map must be checked"]
pub(crate) async fn load_tag_commit_map(
	root: &Path,
) -> MonochangeResult<std::collections::HashMap<String, String>> {
	let output = run_git_capture(
		root,
		&[
			"for-each-ref",
			"--format=%(refname:short)%09%(*objectname)%09%(objectname)",
			"refs/tags",
		],
		"failed to list repository tags",
	)
	.await?;

	let mut tags = std::collections::HashMap::new();
	for line in output.lines().filter(|line| !line.is_empty()) {
		let mut parts = line.split('\t');
		let Some(name) = parts.next() else {
			continue;
		};
		let peeled = parts.next().unwrap_or_default();
		let direct = parts.next().unwrap_or_default();
		let commit = if peeled.is_empty() { direct } else { peeled };
		if !name.is_empty() && !commit.is_empty() {
			tags.insert(name.to_string(), commit.to_string());
		}
	}
	Ok(tags)
}

#[must_use = "the push result must be checked"]
pub(crate) async fn push_git_tags(root: &Path, tags: &[&str]) -> MonochangeResult<()> {
	push_git_tags_with_options(root, tags, true, "failed to push retargeted release tags").await
}

#[must_use = "the push result must be checked"]
pub(crate) async fn push_git_tags_without_force(
	root: &Path,
	tags: &[&str],
) -> MonochangeResult<()> {
	push_git_tags_with_options(root, tags, false, "failed to push release tags").await
}

async fn push_git_tags_with_options(
	root: &Path,
	tags: &[&str],
	force: bool,
	error_message: &str,
) -> MonochangeResult<()> {
	let mut args = vec!["push"];

	if force {
		args.push("--force");
	}

	args.push("origin");

	let tag_refs: Vec<String> = tags
		.iter()
		.map(|tag| format!("refs/tags/{tag}:refs/tags/{tag}"))
		.collect();

	for tag_ref in &tag_refs {
		args.push(tag_ref.as_str());
	}

	run_git_status(root, &args, error_message).await
}

#[must_use = "the ref resolution result must be checked"]
pub(crate) async fn resolve_git_commit_ref(root: &Path, from: &str) -> MonochangeResult<String> {
	if from == "HEAD"
		&& let Ok(head) = monochange_core::git::git_head_commit(root).await
	{
		return Ok(head);
	}

	run_git_capture(
		root,
		&["rev-parse", "--verify", &format!("{from}^{{commit}}")],
		&format!("could not resolve ref `{from}` to a commit"),
	)
	.await
}

/// One first-parent commit that introduced or modified at least one durable
/// `.monochange/releases/<id>/release.json` file relative to its first parent
/// (or at a root / shallow-clone graft boundary).
#[derive(Debug)]
pub(crate) struct ReleaseRecordCommitCandidate {
	pub(crate) commit: String,
	pub(crate) files: Vec<String>,
}

const RELEASE_RECORD_COMMIT_MARKER: &str = "__MONOCHANGE_COMMIT__";

/// Find first-parent commits that contain added/modified release record files
/// in a single `git log` invocation.
///
/// Combining `--first-parent` with `-m` makes Git diff merge commits ONLY
/// against their first parent (so merging a branch cut before a release never
/// re-reports an older release record). `--root` includes root commits and
/// shallow-clone graft boundaries, while `--diff-filter=d` excludes commits
/// that only delete a record (such as release reverts).
#[must_use = "the release record candidate list must be checked"]
#[tracing::instrument(skip_all, fields(commit))]
pub(crate) async fn find_first_parent_release_record_commits(
	root: &Path,
	commit: &str,
) -> MonochangeResult<Vec<ReleaseRecordCommitCandidate>> {
	find_first_parent_release_record_commits_limited(root, commit, None).await
}

/// Variant of [`find_first_parent_release_record_commits`] that stops Git after
/// `max_count` matching commits when `Some(n)` is supplied.
#[must_use = "the release record candidate list must be checked"]
#[tracing::instrument(skip_all, fields(commit, max_count))]
pub(crate) async fn find_first_parent_release_record_commits_limited(
	root: &Path,
	commit: &str,
	max_count: Option<usize>,
) -> MonochangeResult<Vec<ReleaseRecordCommitCandidate>> {
	let format_arg = format!("--format={RELEASE_RECORD_COMMIT_MARKER}%H");
	let max_count_arg = max_count.map(|count| format!("--max-count={count}"));
	let mut args = vec![
		"-c",
		"core.quotepath=false",
		"log",
		"--first-parent",
		"-m",
		"--root",
		"--name-only",
		"--diff-filter=d",
	];
	if let Some(limit) = max_count_arg.as_deref() {
		args.push(limit);
	}
	args.push(format_arg.as_str());
	args.push(commit);
	args.push("--");
	args.push(".monochange/releases");

	let output = run_git_capture(
		root,
		&args,
		"failed to read first-parent release record ancestry",
	)
	.await?;

	let prefix = ".monochange/releases/";
	let suffix = "/release.json";
	let mut candidates = Vec::new();
	let mut current_commit: Option<String> = None;
	let mut current_files: Vec<String> = Vec::new();
	let mut seen_files: std::collections::HashSet<String> = std::collections::HashSet::new();

	for line in output.lines() {
		if let Some(sha) = line.strip_prefix(RELEASE_RECORD_COMMIT_MARKER) {
			if let Some(commit_sha) = current_commit.take()
				&& !current_files.is_empty()
			{
				candidates.push(ReleaseRecordCommitCandidate {
					commit: commit_sha,
					files: std::mem::take(&mut current_files),
				});
			}
			current_commit = Some(sha.trim().to_string());
			current_files.clear();
			seen_files.clear();
			continue;
		}

		let trimmed = line.trim();
		if trimmed.starts_with(prefix)
			&& trimmed.ends_with(suffix)
			&& seen_files.insert(trimmed.to_string())
		{
			current_files.push(trimmed.to_string());
		}
	}

	if let Some(commit_sha) = current_commit
		&& !current_files.is_empty()
	{
		candidates.push(ReleaseRecordCommitCandidate {
			commit: commit_sha,
			files: current_files,
		});
	}

	Ok(candidates)
}

/// Count the first-parent commit distance from `ancestor` to `descendant`.
#[must_use = "the commit distance result must be checked"]
pub(crate) async fn first_parent_commit_distance(
	root: &Path,
	ancestor: &str,
	descendant: &str,
) -> MonochangeResult<usize> {
	if ancestor == descendant {
		return Ok(0);
	}

	let range = format!("{ancestor}..{descendant}");
	let output = run_git_capture(
		root,
		&["rev-list", "--first-parent", "--count", &range],
		"failed to compute first-parent distance to release record commit",
	)
	.await?;

	output.trim().parse::<usize>().map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse first-parent distance `{}`: {error}",
			output.trim()
		))
	})
}

pub(crate) async fn read_git_file_at_commit(
	root: &Path,
	commit: &str,
	path: &str,
) -> MonochangeResult<String> {
	run_git_capture(
		root,
		&["show", &format!("{commit}:{path}")],
		&format!("failed to read `{path}` at commit `{commit}`"),
	)
	.await
}

#[tracing::instrument(skip_all, fields(args = ?args))]
pub(crate) async fn run_git_capture(
	root: &Path,
	args: &[&str],
	error_message: &str,
) -> MonochangeResult<String> {
	let output = git_command_output(root, args)
		.await
		.map_err(|error| MonochangeError::Discovery(format!("{error_message}: {error}")))?;

	if !output.status.success() {
		let stderr = git_stderr_trimmed(&output);
		tracing::debug!(args = ?args, %stderr, "git command failed");

		return Err(MonochangeError::Discovery(git_error_message_with_detail(
			error_message,
			&stderr,
		)));
	}

	Ok(git_stdout_trimmed(&output))
}

pub(crate) async fn run_git_status(
	root: &Path,
	args: &[&str],
	error_message: &str,
) -> MonochangeResult<()> {
	run_git_capture(root, args, error_message).await.map(|_| ())
}

#[must_use = "the staging result must be checked"]
pub(crate) async fn git_stage_paths(
	root: &Path,
	tracked_paths: &[PathBuf],
) -> MonochangeResult<()> {
	let stageable_paths = resolve_stageable_release_paths(root, tracked_paths).await?;

	if stageable_paths.is_empty() {
		let skipped_count = tracked_paths.len();
		tracing::debug!(
			count = skipped_count,
			"no release commit paths required staging"
		);

		return Ok(());
	}

	let stageable_count = stageable_paths.len();
	tracing::debug!(
		count = stageable_count,
		?stageable_paths,
		"staging release commit paths"
	);

	run_git_process(
		git_stage_paths_command(root, &stageable_paths),
		"failed to stage release commit files",
	)
	.await
}

// patch-coverage:ignore-start -- thin git command wrapper covered by git_support integration tests.
#[must_use = "the staging result must be checked"]
pub(crate) async fn git_stage_all(root: &Path) -> MonochangeResult<()> {
	run_git_process(
		git_stage_all_command(root),
		"failed to stage release commit files",
	)
	.await
}
// patch-coverage:ignore-end
/// Decide which release paths `git add` must stage, asking git about every
/// path in two batched calls instead of one call per path.
///
/// The per-path rules match the original sequential form: paths the discovery
/// filter ignores never stage; missing paths stage only when git still tracks
/// them (staging a deletion); `.monochange/releases` paths always stage; and
/// any other path stages when git tracks it or has not ignored it.
pub(crate) async fn resolve_stageable_release_paths(
	root: &Path,
	tracked_paths: &[PathBuf],
) -> MonochangeResult<Vec<PathBuf>> {
	/// What a path needs from git before it can stage.
	enum Pending {
		/// A path that no longer exists stages only when git tracks it.
		TrackedOnly,
		/// An existing path outside `.monochange/releases` stages when git
		/// tracks it, and otherwise when git has not ignored it.
		TrackedOrUnignored,
	}

	let path_filter = DiscoveryPathFilter::new(root);
	let mut pending = Vec::<(&PathBuf, Pending)>::new();
	let mut stageable_paths = Vec::with_capacity(tracked_paths.len());

	for path in tracked_paths {
		let relative = root_relative_path(root, path);

		if !relative.starts_with(".monochange/releases")
			&& release_path_is_ignored_by_filter(root, relative, &path_filter)
		{
			tracing::debug!(path = %path.display(), "skipping non-stageable release path");
			continue;
		}

		if !root.join(path).exists() {
			pending.push((path, Pending::TrackedOnly));
		} else if relative.starts_with(".monochange/releases") {
			stageable_paths.push(path.clone());
		} else {
			pending.push((path, Pending::TrackedOrUnignored));
		}
	}

	if pending.is_empty() {
		return Ok(stageable_paths);
	}

	let mut queried_paths = Vec::with_capacity(pending.len());
	for (path, _) in &pending {
		queried_paths.push((*path).clone());
	}
	let tracked = git_tracked_paths(root, &queried_paths).await?;

	// Untracked existing paths still need the ignore check; ask about all of
	// them in one call.
	let mut untracked_unignored_queries = Vec::new();
	for (path, requirement) in &pending {
		if matches!(requirement, Pending::TrackedOrUnignored)
			&& !tracked.contains(&git_path_key(root, path))
		{
			untracked_unignored_queries.push((*path).clone());
		}
	}
	let ignored = if untracked_unignored_queries.is_empty() {
		std::collections::HashSet::new()
	} else {
		git_ignored_paths(root, &untracked_unignored_queries).await?
	};

	// Preserve the input order the sequential form produced.
	for (path, requirement) in pending {
		let path_key = git_path_key(root, path);
		let stageable = match requirement {
			Pending::TrackedOnly => tracked.contains(&path_key),
			Pending::TrackedOrUnignored => {
				tracked.contains(&path_key) || !ignored.contains(&path_key)
			}
		};

		if stageable {
			stageable_paths.push(path.clone());
		} else {
			tracing::debug!(path = %path.display(), "skipping non-stageable release path");
		}
	}

	Ok(stageable_paths)
}

fn release_path_is_ignored_by_filter(
	root: &Path,
	relative: &Path,
	path_filter: &DiscoveryPathFilter,
) -> bool {
	!path_filter.allows(&root.join(relative))
}

fn root_relative_path<'a>(root: &Path, path: &'a Path) -> &'a Path {
	if path.is_absolute() {
		path.strip_prefix(root).unwrap_or(path)
	} else {
		path
	}
}

/// The key a path compares under in git path listings: root-relative with
/// git's forward-slash separators, regardless of how the caller built the
/// path. Absolute paths inside the repository and `\\`-separated Windows
/// paths then match the same entry git prints.
fn git_path_key(root: &Path, path: &Path) -> String {
	root_relative_path(root, path)
		.to_string_lossy()
		.replace('\\', "/")
}

/// Report which of `paths` git tracks, in one `git ls-files` run.
///
/// `ls-files` reads the index, so deleted-but-tracked paths are still
/// reported, matching the per-path `--error-unmatch` check it replaces.
#[must_use = "the tracked paths result must be checked"]
async fn git_tracked_paths(
	root: &Path,
	paths: &[PathBuf],
) -> MonochangeResult<std::collections::HashSet<String>> {
	let mut args = vec!["ls-files".to_string(), "--".to_string()];
	args.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
	let args = args.iter().map(String::as_str).collect::<Vec<_>>();
	let output = git_command_output(root, &args).await.map_err(|error| {
		MonochangeError::Discovery(format!("failed to inspect tracked git paths: {error}"))
	})?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"failed to inspect tracked git paths: {}",
			git_error_detail(&output)
		)));
	}

	let stdout = String::from_utf8_lossy(&output.stdout);
	Ok(stdout
		.lines()
		.filter(|line| !line.is_empty())
		.map(str::to_string)
		.collect())
}

/// Report which of `paths` git ignores, in one `git check-ignore` run.
///
/// `check-ignore` exits 1 when no path is ignored and prints each ignored
/// path otherwise; both carry the same information as the per-path quiet
/// check it replaces.
#[must_use = "the ignored paths result must be checked"]
async fn git_ignored_paths(
	root: &Path,
	paths: &[PathBuf],
) -> MonochangeResult<std::collections::HashSet<String>> {
	let mut args = vec!["check-ignore".to_string(), "--".to_string()];
	args.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
	let args = args.iter().map(String::as_str).collect::<Vec<_>>();
	let output = git_command_output(root, &args).await.map_err(|error| {
		MonochangeError::Discovery(format!("failed to inspect ignored git paths: {error}"))
	})?;

	match output.status.code() {
		Some(0 | 1) => {}
		_ => {
			return Err(MonochangeError::Discovery(format!(
				"failed to inspect ignored git paths: {}",
				git_error_detail(&output)
			)));
		}
	}

	let stdout = String::from_utf8_lossy(&output.stdout);
	Ok(stdout
		.lines()
		.filter(|line| !line.is_empty())
		.map(str::to_string)
		.collect())
}

#[must_use = "the commit result must be checked"]
pub(crate) async fn git_commit_paths(
	root: &Path,
	message: &CommitMessage,
	no_verify: bool,
) -> MonochangeResult<()> {
	run_git_commit_message(root, message, "create release commit", no_verify).await
}

/// List every path `git add --all` would put into the next commit, relative
/// to `root`, without touching the index.
///
/// Tracked changes, staged or not, come from `git diff HEAD`; renames are
/// split into a deletion and an addition so every path is reported on its
/// own. Untracked files are included unless `.gitignore` excludes them.
#[must_use = "the changed paths must be used"]
pub(crate) async fn git_changed_paths(root: &Path) -> MonochangeResult<Vec<PathBuf>> {
	let tracked = run_git_capture(
		root,
		&[
			"diff",
			"--name-only",
			"--no-renames",
			"--relative",
			"-z",
			"HEAD",
		],
		"failed to list changed release files",
	)
	.await?;
	let untracked = run_git_capture(
		root,
		&["ls-files", "--others", "--exclude-standard", "-z"],
		"failed to list untracked release files",
	)
	.await?;
	let mut paths = tracked
		.split('\0')
		.chain(untracked.split('\0'))
		.filter(|path| !path.is_empty())
		.map(PathBuf::from)
		.collect::<Vec<_>>();
	paths.sort();
	paths.dedup();

	Ok(paths)
}

#[must_use = "the HEAD commit result must be checked"]
pub(crate) async fn git_head_commit(root: &Path) -> MonochangeResult<String> {
	monochange_core::git::git_head_commit(root).await
}

/// Return the set of tag names reachable as ancestors of `target_ref`.
#[must_use = "the merged tag set must be checked"]
pub(crate) async fn git_merged_tags(
	root: &Path,
	target_ref: &str,
) -> MonochangeResult<std::collections::BTreeSet<String>> {
	let output = git_command_output(root, &["tag", "--merged", target_ref])
		.await
		.map_err(|error| {
			MonochangeError::Discovery(format!("failed to list merged tags: {error}"))
		})?;

	if !output.status.success() {
		return Ok(std::collections::BTreeSet::new());
	}

	let stdout = String::from_utf8_lossy(&output.stdout);
	Ok(stdout
		.lines()
		.map(str::trim)
		.filter(|line| !line.is_empty())
		.map(str::to_string)
		.collect())
}

/// Count the number of commits in `from..to`.
#[must_use = "the commit count result must be checked"]
pub(crate) async fn git_commit_count_between(
	root: &Path,
	from: &str,
	to: &str,
) -> MonochangeResult<usize> {
	let range = format!("{from}..{to}");
	let raw = run_git_capture(
		root,
		&["rev-list", "--count", &range],
		"failed to count commits between refs",
	)
	.await?;
	raw.trim().parse::<usize>().map_err(|error| {
		MonochangeError::Discovery(format!(
			"failed to parse commit count `{raw}` for `{range}`: {error}"
		))
	})
}

/// List `.changeset/*.md` files added or modified in `from..to` that still exist at `to`.
#[must_use = "the added changesets list must be checked"]
pub(crate) async fn git_added_changesets_between(
	root: &Path,
	from: &str,
	to: &str,
) -> MonochangeResult<Vec<String>> {
	let range = format!("{from}..{to}");
	let output = run_git_capture(
		root,
		&[
			"diff",
			"--name-only",
			"--diff-filter=AM",
			&range,
			"--",
			".changeset",
		],
		"failed to list changesets added between refs",
	)
	.await?;

	let mut paths = output
		.lines()
		.map(str::trim)
		.filter(|line| {
			line.starts_with(".changeset/")
				&& Path::new(line)
					.extension()
					.is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
		})
		.map(str::to_string)
		.collect::<Vec<_>>();
	paths.sort();
	paths.dedup();
	Ok(paths)
}

/// Count the commits in `from..to` that change at least one path accepted by
/// `touches`. Paths are relative to `root`.
///
/// A merge commit only counts for paths that differ from all of its parents,
/// because the merged commits already account for everything else.
#[must_use = "the commit count result must be checked"]
pub(crate) async fn git_count_commits_touching(
	root: &Path,
	from: &str,
	to: &str,
	touches: impl Fn(&str) -> bool,
) -> MonochangeResult<usize> {
	let range = format!("{from}..{to}");
	let output = run_git_capture(
		root,
		&[
			"log",
			"-z",
			"--raw",
			"-c",
			"--no-renames",
			"--relative",
			"--no-show-signature",
			"--format=%H",
			"--end-of-options",
			&range,
			"--",
		],
		"failed to list commits between refs",
	)
	.await?;
	let mut fields = output.split('\0');
	let mut count = 0;
	let mut is_counted = false;

	// Each commit id is followed by `:<modes> <blobs> <status>` and path pairs.
	while let Some(field) = fields.next() {
		let field = field.trim_start_matches('\n');

		if field.starts_with(':') {
			if fields.next().is_some_and(&touches) && !is_counted {
				is_counted = true;
				count += 1;
			}
		} else if !field.is_empty() {
			is_counted = false;
		}
	}

	Ok(count)
}

/// List the changesets that `to` adds or modifies compared with `from`, each
/// with the id of its blob at `to`. Paths are relative to `root`.
///
/// Like planning, this only considers markdown files directly in `.changeset`.
#[must_use = "the changeset list must be checked"]
pub(crate) async fn git_changeset_blobs_between(
	root: &Path,
	from: &str,
	to: &str,
) -> MonochangeResult<Vec<(String, String)>> {
	let output = run_git_capture(
		root,
		&[
			"diff-tree",
			"-r",
			"-z",
			"--raw",
			"--no-renames",
			"--no-abbrev",
			"--relative",
			"--diff-filter=AM",
			"--end-of-options",
			from,
			to,
			"--",
			".changeset",
		],
		"failed to list changesets added between refs",
	)
	.await?;
	let mut fields = output.split_terminator('\0');
	let mut changesets = Vec::new();

	while let (Some(header), Some(path)) = (fields.next(), fields.next()) {
		let is_changeset = Path::new(path).parent() == Some(Path::new(".changeset"))
			&& Path::new(path)
				.extension()
				.is_some_and(|extension| extension == "md");

		// `:<old mode> <new mode> <old blob> <new blob> <status>`
		if is_changeset && let Some(blob) = header.split(' ').nth(3) {
			changesets.push((path.to_string(), blob.to_string()));
		}
	}

	Ok(changesets)
}

/// Create or force-point a local git branch at `commit`.
#[must_use = "the branch update result must be checked"]
pub(crate) async fn git_create_or_update_branch(
	root: &Path,
	branch: &str,
	commit: &str,
) -> MonochangeResult<()> {
	run_git_status(
		root,
		&["branch", "-f", branch, commit],
		&format!("failed to update branch `{branch}` to `{commit}`"),
	)
	.await
}

/// Resolve a git ref or revision to its full commit SHA.
#[must_use = "the resolved commit result must be checked"]
pub(crate) async fn git_rev_parse_commit(root: &Path, rev: &str) -> MonochangeResult<String> {
	run_git_capture(
		root,
		&["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
		&format!("failed to resolve git commit `{rev}`"),
	)
	.await
}

/// Checkout a local branch, creating or resetting it to `start_point` when provided.
#[must_use = "the checkout result must be checked"]
pub(crate) async fn git_checkout_branch_at(
	root: &Path,
	branch: &str,
	start_point: Option<&str>,
) -> MonochangeResult<()> {
	match start_point {
		Some(commit) => {
			run_git_status(
				root,
				&["checkout", "-B", branch, commit],
				&format!("failed to checkout branch `{branch}` at `{commit}`"),
			)
			.await
		}
		None => {
			run_git_status(
				root,
				&["checkout", "-B", branch],
				&format!("failed to checkout branch `{branch}`"),
			)
			.await
		}
	}
}

/// Whether the repository has a remote named `origin`.
#[must_use = "the remote lookup result must be checked"]
pub(crate) async fn git_has_origin(root: &Path) -> MonochangeResult<bool> {
	let remotes = run_git_capture(root, &["remote"], "failed to list git remotes").await?;

	Ok(remotes.lines().any(|remote| remote == "origin"))
}

/// Force-push a local branch to `origin`.
#[must_use = "the push result must be checked"]
pub(crate) async fn git_push_branch_force(
	root: &Path,
	branch: &str,
	no_verify: bool,
) -> MonochangeResult<()> {
	let mut args = vec!["push", "--force"];
	if no_verify {
		args.push("--no-verify");
	}
	args.push("origin");
	args.push(branch);
	run_git_status(
		root,
		&args,
		&format!("failed to push branch `{branch}` to origin"),
	)
	.await
}

/// Push the frozen base and the head branch of a release cut in one step.
///
/// Every branch comes with its last known commit on `origin`, or `None` if it did
/// not exist. When one of them has changed since, for example because the cut was
/// merged, neither branch is updated.
#[must_use = "the push result must be checked"]
pub(crate) async fn git_push_cut_branches(
	root: &Path,
	branches: [(&str, Option<&str>); 2],
	no_verify: bool,
) -> MonochangeResult<()> {
	let leases = branches.map(|(branch, expected)| {
		format!(
			"--force-with-lease=refs/heads/{branch}:{}",
			expected.unwrap_or_default()
		)
	});
	let refspecs = branches.map(|(branch, _)| format!("refs/heads/{branch}:refs/heads/{branch}"));
	let mut args = vec!["push", "--atomic"];
	args.extend(leases.iter().map(String::as_str));

	if no_verify {
		args.push("--no-verify");
	}

	args.push("origin");
	args.extend(refspecs.iter().map(String::as_str));
	let [(base, _), (head, _)] = branches;

	run_git_status(
		root,
		&args,
		&format!(
			"failed to push the release cut `{base}` and `{head}`; neither branch was updated. If one of them changed on `origin` during this run, start the release again"
		),
	)
	.await
}

/// Create a commit from the current Git index with explicit `parents` and move `HEAD` to it.
///
/// Used by `sync.mode = "merge_pr"` to construct a conflict-free two-parent bridge
/// commit `(main_head, C_rel)` whose tree matches the semantically synced workspace
/// while tying `C_rel` (and its tag) into `main`'s Git ancestry.
#[must_use = "the bridge commit result must be checked"]
pub(crate) async fn git_create_bridge_commit(
	root: &Path,
	parents: &[&str],
	message: &CommitMessage,
) -> MonochangeResult<String> {
	let tree = run_git_capture(root, &["write-tree"], "failed to write git tree").await?;
	let mut args = vec!["commit-tree".to_string(), tree];

	for parent in parents {
		args.push("-p".to_string());
		args.push((*parent).to_string());
	}

	args.push("-m".to_string());
	args.push(message.subject.clone());

	if let Some(body) = message
		.body
		.as_deref()
		.map(str::trim)
		.filter(|body| !body.is_empty())
	{
		args.push("-m".to_string());
		args.push(body.to_string());
	}

	let arg_refs = args.iter().map(String::as_str).collect::<Vec<_>>();
	let commit = run_git_capture(
		root,
		&arg_refs,
		"failed to create multi-parent sync bridge commit",
	)
	.await?;

	run_git_status(
		root,
		&["update-ref", "HEAD", &commit],
		"failed to advance HEAD to sync bridge commit",
	)
	.await?;

	Ok(commit)
}

/// Return the checked-out branch, or `None` when `HEAD` is detached.
///
/// # Errors
///
/// Returns an error when git cannot read `HEAD`, so callers never mistake a
/// broken repository for a detached checkout.
pub(crate) async fn git_checked_out_branch(root: &Path) -> MonochangeResult<Option<String>> {
	let output = git_command_output(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
		.await
		.map_err(|error| {
			MonochangeError::Io(format!("failed to read the checked-out branch: {error}"))
		})?;

	// With `--quiet`, exit status 1 is reserved for a detached `HEAD`.
	match output.status.code() {
		Some(0) => Ok(Some(git_stdout_trimmed(&output))),
		Some(1) => Ok(None),

		_ => {
			Err(MonochangeError::Discovery(format!(
				"failed to read the checked-out branch: {}",
				git_error_detail(&output)
			)))
		}
	}
}

/// Detach `HEAD` at `commit` so subsequent release preparation runs on that exact snapshot.
#[must_use = "the detached checkout result must be checked"]
pub(crate) async fn git_checkout_detached(root: &Path, commit: &str) -> MonochangeResult<()> {
	run_git_status(
		root,
		&["checkout", "--detach", commit],
		&format!("failed to checkout commit `{commit}`"),
	)
	.await
}

/// Add a detached temporary git worktree checked out at `commit`.
#[must_use = "the worktree add result must be checked"]
pub(crate) async fn git_worktree_add_detached(
	root: &Path,
	worktree_path: &Path,
	commit: &str,
) -> MonochangeResult<()> {
	let path_str = worktree_path.to_string_lossy();
	run_git_status(
		root,
		&["worktree", "add", "--detach", &path_str, commit],
		&format!(
			"failed to create temporary git worktree at `{}` for commit `{commit}`",
			worktree_path.display()
		),
	)
	.await
}

/// Best-effort removal of a temporary git worktree.
pub(crate) fn git_worktree_remove_force_sync(root: &Path, worktree_path: &Path) {
	let _ = ProcessCommand::new(monochange_core::git::git_binary())
		.current_dir(root)
		.args(["worktree", "remove", "--force"])
		.arg(worktree_path)
		.output();
}

/// Return `true` when the working tree has staged, unstaged, or untracked changes
/// outside `.monochange/local/`.
#[must_use = "the dirty worktree check must be checked"]
pub(crate) async fn git_has_uncommitted_changes(root: &Path) -> MonochangeResult<bool> {
	let output = git_command_output(
		root,
		&["status", "--short", "--untracked-files=all", "--porcelain"],
	)
	.await
	.map_err(|error| MonochangeError::Discovery(format!("failed to read git status: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"failed to read git status: {}",
			git_error_detail(&output)
		)));
	}

	let stdout = String::from_utf8_lossy(&output.stdout);
	Ok(stdout.lines().any(|line| {
		let path = line.get(3..).map(str::trim).unwrap_or_default();
		!path.is_empty() && !path.starts_with(".monochange/local/") && path != ".monochange/local"
	}))
}

/// Resolve the first parent commit of `rev`, returning `Ok(None)` for root commits.
#[must_use = "the parent commit lookup must be checked"]
pub(crate) async fn git_first_parent_commit(
	root: &Path,
	rev: &str,
) -> MonochangeResult<Option<String>> {
	let output = git_command_output(root, &["rev-parse", "--verify", &format!("{rev}^1")])
		.await
		.map_err(|error| {
			MonochangeError::Discovery(format!("failed to inspect parent of `{rev}`: {error}"))
		})?;

	if output.status.success() {
		Ok(Some(git_stdout_trimmed(&output)))
	} else {
		Ok(None)
	}
}

pub(crate) async fn run_git_process(
	command: ProcessCommand,
	error_message: &str,
) -> MonochangeResult<()> {
	let output = tokio::process::Command::from(command)
		.output()
		.await
		.map_err(|error| MonochangeError::Discovery(format!("{error_message}: {error}")))?;
	handle_git_process_output(&output, error_message)
}

fn git_error_message_with_detail(error_message: &str, stderr: &str) -> String {
	if error_message.is_empty() {
		return stderr.to_string();
	}

	if stderr.is_empty() {
		return error_message.to_string();
	}

	let mut detail = String::with_capacity(error_message.len() + 2 + stderr.len());
	detail.push_str(error_message);
	detail.push_str(": ");
	detail.push_str(stderr);
	detail
}

fn handle_git_process_output(
	output: &std::process::Output,
	error_message: &str,
) -> MonochangeResult<()> {
	if !output.status.success() {
		let stderr = git_error_detail(output);
		return Err(MonochangeError::Discovery(git_error_message_with_detail(
			error_message,
			&stderr,
		)));
	}

	Ok(())
}

#[cfg(test)]
#[path = "__tests__/git_support_tests.rs"]
mod tests;
