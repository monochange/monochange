use std::fmt::Display;
use std::fmt::Write as FmtWrite;
use std::io::BufRead;
use std::io::BufReader;
use std::io::BufWriter;
use std::io::Read;
use std::io::Write as IoWrite;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

use tempfile::NamedTempFile;

use crate::CommitMessage;
use crate::MonochangeError;
use crate::MonochangeResult;

fn stable_process_path() -> Option<&'static std::ffi::OsStr> {
	static PATH: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
	PATH.get_or_init(resolve_stable_process_path).as_deref()
}

fn resolve_stable_process_path() -> Option<std::ffi::OsString> {
	resolve_process_path(
		std::env::var_os("PATH"),
		option_env!("PATH").map(std::ffi::OsString::from),
	)
}

fn resolve_process_path(
	current: Option<std::ffi::OsString>,
	fallback: Option<std::ffi::OsString>,
) -> Option<std::ffi::OsString> {
	if current.as_deref().is_some_and(path_contains_git) {
		return current;
	}

	fallback.filter(|path| path_contains_git(path)).or(current)
}

fn path_contains_git(path: &std::ffi::OsStr) -> bool {
	std::env::split_paths(path).any(|entry| entry.join(git_executable_name()).is_file())
}

#[cfg(windows)]
fn git_executable_name() -> &'static str {
	"git.exe"
}

#[cfg(not(windows))]
fn git_executable_name() -> &'static str {
	"git"
}

/// Return the resolved path to the `git` executable (cached once per process)
/// so repeated `Command::new` calls avoid linear `PATH` scans on every spawn.
#[must_use]
pub fn git_binary() -> &'static Path {
	static GIT_BIN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
	GIT_BIN
		.get_or_init(|| {
			if let Some(path_var) = stable_process_path() {
				for entry in std::env::split_paths(path_var) {
					let candidate = entry.join(git_executable_name());
					if candidate.is_file() {
						return candidate;
					}
				}
			}
			PathBuf::from(git_executable_name())
		})
		.as_path()
}

/// Build a `git` command scoped to `root` with conflicting git env removed.
#[must_use]
pub fn git_command(root: &Path) -> Command {
	let mut command = Command::new(git_binary());
	command.current_dir(root);

	if let Some(path) = stable_process_path() {
		command.env("PATH", path);
	}

	for variable in [
		"GIT_DIR",
		"GIT_WORK_TREE",
		"GIT_COMMON_DIR",
		"GIT_INDEX_FILE",
		"GIT_OBJECT_DIRECTORY",
		"GIT_ALTERNATE_OBJECT_DIRECTORIES",
	] {
		command.env_remove(variable);
	}

	command
}

/// Copy the repository's index to `destination`, so a temporary index starts
/// with the file times git already recorded.
///
/// Building an index from a tree alone makes the next `git add` read and hash
/// every file in the repository. From a copy, git only reads the files whose
/// size or time changed. The copy keeps the modification time of the original
/// because git compares it with file times to notice edits made in the same
/// instant as the last index write.
///
/// Returns `false`, and leaves no file at `destination`, when there is no
/// usable index to copy. Git then starts from an empty one.
#[must_use]
pub fn copy_git_index(root: &Path, destination: &Path) -> bool {
	let copied = copy_index_with_time(root, destination).is_some();

	if !copied {
		let _ = std::fs::remove_file(destination);
	}

	copied
}

fn copy_index_with_time(root: &Path, destination: &Path) -> Option<()> {
	// `--git-path` resolves linked worktrees and honours `GIT_INDEX_FILE`.
	let output = Command::new(git_binary())
		.current_dir(root)
		.args(["rev-parse", "--git-path", "index"])
		.output()
		.ok()
		.filter(|output| output.status.success())?;
	let index = root.join(String::from_utf8(output.stdout).ok()?.trim_end());
	let modified = std::fs::metadata(&index).ok()?.modified().ok()?;

	std::fs::copy(&index, destination).ok()?;
	std::fs::File::options()
		.write(true)
		.open(destination)
		.ok()?
		.set_modified(modified)
		.ok()
}

/// Read many git objects as text with a single `git cat-file --batch` process.
///
/// `objects` accepts anything `git cat-file` resolves: object ids,
/// `<revision>:<path>`, or `:<path>` for the index. The result lines up with
/// `objects`. An entry is `None` when the object is missing, is not valid
/// UTF-8, or is larger than `max_bytes`; oversized objects are discarded while
/// streaming, so large assets never sit in memory.
///
/// # Errors
///
/// Returns an error when git cannot be started or fails.
pub fn read_git_texts(
	root: &Path,
	objects: &[String],
	max_bytes: u64,
) -> MonochangeResult<Vec<Option<String>>> {
	if objects.is_empty() {
		return Ok(Vec::new());
	}

	let mut child = Command::new(git_binary())
		.current_dir(root)
		.args(["cat-file", "--batch"])
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.map_err(|error| MonochangeError::Io(format!("failed to run git cat-file: {error}")))?;
	let (Some(stdin), Some(stdout), Some(mut stderr)) =
		(child.stdin.take(), child.stdout.take(), child.stderr.take())
	else {
		// patch-coverage:ignore-start -- every handle is piped above, so a missing one requires a broken standard library.
		return Err(MonochangeError::Io(
			"failed to open git cat-file pipes".to_string(),
		));
		// patch-coverage:ignore-end
	};

	// Git answers while requests are still being written, so requests and
	// errors need their own threads to keep every pipe moving.
	let (written, texts, detail) = std::thread::scope(|scope| {
		let writer = scope.spawn(move || write_batch_requests(stdin, objects));
		let errors = scope.spawn(move || {
			let mut detail = Vec::new();
			let _ = stderr.read_to_end(&mut detail);
			detail
		});
		let texts = read_batch_texts(BufReader::new(stdout), objects, max_bytes);

		(writer.join(), texts, errors.join().unwrap_or_default())
	});
	let status = child.wait().map_err(|error| {
		MonochangeError::Io(format!("failed to wait for git cat-file: {error}"))
	})?;

	if !status.success() {
		return Err(MonochangeError::Discovery(format!(
			"git cat-file failed: {}",
			String::from_utf8_lossy(&detail).trim()
		)));
	}

	let read_error =
		|error| MonochangeError::Io(format!("failed to read objects from git cat-file: {error}"));
	written
		.unwrap_or_else(|_| Err(std::io::Error::other("request writer panicked")))
		.map_err(read_error)?;
	texts.map_err(read_error)
}

/// A newline would end the request early and shift every later answer.
fn is_batch_request(object: &str) -> bool {
	!object.contains('\n')
}

fn write_batch_requests(stdin: impl IoWrite, objects: &[String]) -> std::io::Result<()> {
	let mut requests = BufWriter::new(stdin);

	for object in objects.iter().filter(|object| is_batch_request(object)) {
		writeln!(requests, "{object}")?;
	}

	requests.flush()
}

fn read_batch_texts(
	mut answers: impl BufRead,
	objects: &[String],
	max_bytes: u64,
) -> std::io::Result<Vec<Option<String>>> {
	objects
		.iter()
		.map(|object| {
			if is_batch_request(object) {
				read_batch_text(&mut answers, max_bytes)
			} else {
				Ok(None)
			}
		})
		.collect()
}

/// Read one answer: a `<id> <type> <size>` header, the contents, and a newline.
fn read_batch_text(answers: &mut impl BufRead, max_bytes: u64) -> std::io::Result<Option<String>> {
	let mut header = String::new();
	answers.read_line(&mut header)?;
	let header = header.trim_end();

	if header.ends_with(" missing") {
		return Ok(None);
	}

	let size = header
		.rsplit_once(' ')
		.and_then(|(_, size)| size.parse::<u64>().ok())
		.ok_or_else(|| std::io::Error::other(format!("unexpected header `{header}`")))?;

	if size > max_bytes {
		std::io::copy(&mut answers.by_ref().take(size + 1), &mut std::io::sink())?;
		return Ok(None);
	}

	let mut contents = Vec::new();
	answers.by_ref().take(size).read_to_end(&mut contents)?;
	answers.read_exact(&mut [0])?;

	Ok(String::from_utf8(contents).ok())
}

/// Build a `git checkout -B` command for `branch`.
#[must_use]
pub fn git_checkout_branch_command(root: &Path, branch: &str) -> Command {
	let mut command = git_command(root);
	command.arg("checkout").arg("-B").arg(branch);
	command
}

/// Build a `git add -A -- ...` command for the provided tracked paths.
#[must_use]
pub fn git_stage_paths_command(root: &Path, tracked_paths: &[PathBuf]) -> Command {
	let mut command = git_command(root);
	command.arg("add").arg("-A").arg("-f").arg("--");

	for path in tracked_paths {
		command.arg(path);
	}

	command
}

/// Build a `git add --all -- .` command for every non-ignored release change.
#[must_use]
pub fn git_stage_all_command(root: &Path) -> Command {
	let mut command = git_command(root);
	command.arg("add").arg("--all").arg("--").arg(".");
	command
}

/// Render a complete git commit message from the supplied monochange commit message.
#[must_use]
pub fn git_commit_message_text(message: &CommitMessage) -> String {
	match &message.body {
		Some(body) => format!("{}\n\n{}", message.subject, body),
		None => message.subject.clone(),
	}
}

/// Build a `git commit` command for the supplied monochange commit message.
#[must_use]
pub fn git_commit_paths_command(root: &Path, message: &CommitMessage, no_verify: bool) -> Command {
	let mut command = git_command(root);
	command.arg("commit");

	if no_verify {
		command.arg("--no-verify");
	}

	command.arg("--message").arg(&message.subject);

	if let Some(body) = &message.body {
		command.arg("--message").arg(body);
	}

	command
}

/// Build a `git commit` command that reads the full commit message from stdin.
#[must_use]
pub fn git_commit_paths_stdin_command(root: &Path, no_verify: bool) -> Command {
	let mut command = git_command(root);
	command.arg("commit");

	if no_verify {
		command.arg("--no-verify");
	}

	command.arg("--file").arg("-").stdin(Stdio::piped());
	command
}

/// Build a `git commit` command that reads the message from `message_file`.
#[must_use]
pub fn git_commit_file_command(root: &Path, message_file: &Path, no_verify: bool) -> Command {
	let mut command = git_command(root);
	command.arg("commit");

	if no_verify {
		command.arg("--no-verify");
	}

	command.arg("--file").arg(message_file);
	command
}

/// Build a force-with-lease push command for `branch`.
#[must_use]
pub fn git_push_branch_command(root: &Path, branch: &str, no_verify: bool) -> Command {
	let mut command = git_command(root);
	command.arg("push");

	if no_verify {
		command.arg("--no-verify");
	}

	command
		.arg("--force-with-lease")
		.arg("origin")
		.arg(format!("HEAD:{branch}"));
	command
}

/// Return the current branch name for the repository at `root`.
#[must_use = "the git branch result must be checked"]
pub async fn git_current_branch(root: &Path) -> MonochangeResult<String> {
	if let Some(branch) = read_current_branch_fast(root) {
		return Ok(branch);
	}

	let output = git_command_output(root, &["symbolic-ref", "--short", "HEAD"])
		.await
		.map_err(|error| {
			MonochangeError::Io(format!("failed to read current git branch: {error}"))
		})?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to read current git branch: {}",
			git_error_detail(&output)
		)));
	}

	Ok(git_stdout_trimmed(&output))
}

fn read_current_branch_fast(root: &Path) -> Option<String> {
	let git_dir = root.join(".git");
	if !git_dir.is_dir() {
		return None;
	}
	let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
	let branch = head.trim().strip_prefix("ref: refs/heads/")?.trim();
	(!branch.is_empty()).then(|| branch.to_string())
}

/// Return the full HEAD commit SHA for the repository at `root`.
#[must_use = "the HEAD commit result must be checked"]
pub async fn git_head_commit(root: &Path) -> MonochangeResult<String> {
	if let Some(sha) = read_head_commit_fast(root) {
		return Ok(sha);
	}

	let output = git_command_output(root, &["rev-parse", "HEAD"])
		.await
		.map_err(|error| MonochangeError::Io(format!("failed to read HEAD commit: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to read HEAD commit: {}",
			git_error_detail(&output)
		)));
	}

	Ok(git_stdout_trimmed(&output))
}

fn read_head_commit_fast(root: &Path) -> Option<String> {
	let git_dir = root.join(".git");
	if !git_dir.is_dir() {
		return None;
	}
	let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
	let trimmed = head.trim();
	if let Some(ref_path) = trimmed.strip_prefix("ref: ") {
		let ref_name = ref_path.trim();
		let ref_file = git_dir.join(ref_name);
		if let Ok(contents) = std::fs::read_to_string(ref_file) {
			let sha = contents.trim();
			if is_hex_commit_sha(sha) {
				return Some(sha.to_string());
			}
		}
		if let Ok(packed) = std::fs::read_to_string(git_dir.join("packed-refs")) {
			for line in packed.lines() {
				if line.starts_with('#') || line.starts_with('^') {
					continue;
				}
				if let Some((sha, name)) = line.split_once(' ')
					&& name.trim() == ref_name
					&& is_hex_commit_sha(sha)
				{
					return Some(sha.to_string());
				}
			}
		}
		return None;
	}

	is_hex_commit_sha(trimmed).then(|| trimmed.to_string())
}

fn is_hex_commit_sha(value: &str) -> bool {
	(value.len() == 40 || value.len() == 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[tracing::instrument(skip_all, fields(args = ?args))]
/// Run `git` with the supplied args and capture the raw process output.
#[must_use = "the command output must be checked"]
pub async fn git_command_output(root: &Path, args: &[&str]) -> std::io::Result<Output> {
	let mut command = git_command(root);
	command.args(args);
	tokio::process::Command::from(command).output().await
}

/// Return stdout as trimmed UTF-8 lossily decoded text.
#[must_use]
pub fn git_stdout_trimmed(output: &Output) -> String {
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Return stderr as trimmed UTF-8 lossily decoded text.
#[must_use]
pub fn git_stderr_trimmed(output: &Output) -> String {
	String::from_utf8_lossy(&output.stderr).trim().to_string()
}

/// Prefer stderr over stdout when rendering a git failure detail string.
#[must_use]
pub fn git_error_detail(output: &Output) -> String {
	let stdout = git_stdout_trimmed(output);
	let stderr = git_stderr_trimmed(output);

	if stderr.is_empty() { stdout } else { stderr }
}

/// Detect the standard `nothing to commit` git response.
#[must_use]
pub fn git_reports_nothing_to_commit(output: &Output) -> bool {
	git_stdout_trimmed(output).contains("nothing to commit")
		|| git_stderr_trimmed(output).contains("nothing to commit")
}

#[tracing::instrument(skip_all, fields(action))]
/// Run a prepared command and convert process failures into `MonochangeError`.
#[must_use = "the command result must be checked"]
pub async fn run_command(command: Command, action: &str) -> MonochangeResult<()> {
	let output = tokio::process::Command::from(command)
		.output()
		.await
		.map_err(|error| MonochangeError::Io(format!("failed to {action}: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to {action}: {}",
			git_error_detail(&output)
		)));
	}

	Ok(())
}

/// Run a `git commit` command with a commit message stored in a temporary file.
#[must_use = "the commit command result must be checked"]
pub async fn run_git_commit_message(
	root: &Path,
	message: &CommitMessage,
	action: &str,
	no_verify: bool,
) -> MonochangeResult<()> {
	run_git_commit_message_with_io(
		root,
		message,
		action,
		no_verify,
		|message_file, message_text| message_file.write_all(message_text.as_bytes()),
		flush_git_commit_message_file,
	)
	.await
}

fn flush_git_commit_message_file(message_file: &mut NamedTempFile) -> std::io::Result<()> {
	message_file.as_file_mut().sync_all()
}

async fn run_git_commit_message_with_io<WriteMessage, FlushMessage>(
	root: &Path,
	message: &CommitMessage,
	action: &str,
	no_verify: bool,
	write_message: WriteMessage,
	flush_message: FlushMessage,
) -> MonochangeResult<()>
where
	WriteMessage: FnOnce(&mut NamedTempFile, &str) -> std::io::Result<()>,
	FlushMessage: FnOnce(&mut NamedTempFile) -> std::io::Result<()>,
{
	let message_text = git_commit_message_text(message);
	let mut message_file =
		NamedTempFile::new_in(git_commit_message_temp_dir(root)).map_err(|error| {
			git_commit_create_temp_file_error(
				root,
				message,
				&message_text,
				action,
				no_verify,
				error,
			)
		})?;
	write_message(&mut message_file, &message_text).map_err(|error| {
		git_commit_write_temp_file_error(
			root,
			message,
			&message_text,
			action,
			no_verify,
			message_file.path(),
			error,
		)
	})?;

	flush_message(&mut message_file).map_err(|error| {
		git_commit_flush_temp_file_error(
			root,
			message,
			&message_text,
			action,
			no_verify,
			message_file.path(),
			error,
		)
	})?;

	let command = git_commit_file_command(root, message_file.path(), no_verify);
	let output = tokio::process::Command::from(command)
		.output()
		.await
		.map_err(|error| {
			MonochangeError::Io(format!(
				"failed to {action}: {error}\n{}",
				git_commit_message_diagnostics(
					root,
					message,
					&message_text,
					action,
					"spawning git commit with --file",
					no_verify,
					Some(message_file.path()),
				)
			))
		})?;

	if output.status.success() || git_reports_nothing_to_commit(&output) {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"failed to {action}: {}\n{}",
		git_error_detail(&output),
		git_commit_message_diagnostics(
			root,
			message,
			&message_text,
			action,
			"executing git commit with --file",
			no_verify,
			Some(message_file.path()),
		)
	)))
}

/// Run a commit command and treat `nothing to commit` as success.
#[must_use = "the commit command result must be checked"]
pub async fn run_commit_command_allow_nothing_to_commit(
	command: Command,
	action: &str,
) -> MonochangeResult<()> {
	let output = tokio::process::Command::from(command)
		.output()
		.await
		.map_err(|error| MonochangeError::Io(format!("failed to {action}: {error}")))?;

	if output.status.success() || git_reports_nothing_to_commit(&output) {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"failed to {action}: {}",
		git_error_detail(&output)
	)))
}

fn git_commit_message_temp_dir(root: &Path) -> &Path {
	root.parent().unwrap_or(root)
}

fn git_commit_create_temp_file_error(
	root: &Path,
	message: &CommitMessage,
	message_text: &str,
	action: &str,
	no_verify: bool,
	error: impl Display,
) -> MonochangeError {
	MonochangeError::Io(format!(
		"failed to {action}: could not create temporary git commit message file: {error}\n{}",
		git_commit_message_diagnostics(
			root,
			message,
			message_text,
			action,
			"creating temporary commit message file",
			no_verify,
			None,
		)
	))
}

fn git_commit_write_temp_file_error(
	root: &Path,
	message: &CommitMessage,
	message_text: &str,
	action: &str,
	no_verify: bool,
	message_file: &Path,
	error: impl Display,
) -> MonochangeError {
	MonochangeError::Io(format!(
		"failed to {action}: could not write temporary git commit message file {}: {error}\n{}",
		message_file.display(),
		git_commit_message_diagnostics(
			root,
			message,
			message_text,
			action,
			"writing temporary commit message file",
			no_verify,
			Some(message_file),
		)
	))
}

fn git_commit_flush_temp_file_error(
	root: &Path,
	message: &CommitMessage,
	message_text: &str,
	action: &str,
	no_verify: bool,
	message_file: &Path,
	error: impl Display,
) -> MonochangeError {
	MonochangeError::Io(format!(
		"failed to {action}: could not flush temporary git commit message file {}: {error}\n{}",
		message_file.display(),
		git_commit_message_diagnostics(
			root,
			message,
			message_text,
			action,
			"flushing temporary commit message file",
			no_verify,
			Some(message_file),
		)
	))
}

fn git_commit_message_diagnostics(
	root: &Path,
	message: &CommitMessage,
	message_text: &str,
	action: &str,
	phase: &str,
	no_verify: bool,
	message_file: Option<&Path>,
) -> String {
	let body = message.body.as_deref().unwrap_or("");
	let message_file = message_file.map_or_else(
		|| "<not yet created>".to_string(),
		|path| path.display().to_string(),
	);
	let mut diagnostics = String::new();
	let _ = writeln!(diagnostics, "git commit diagnostics:");
	let _ = writeln!(diagnostics, "  action: {action}");
	let _ = writeln!(diagnostics, "  phase: {phase}");
	let _ = writeln!(diagnostics, "  repository: {}", root.display());
	let _ = writeln!(
		diagnostics,
		"  command: git commit --file <temporary-message-file>"
	);
	let _ = writeln!(diagnostics, "  temporary message file: {message_file}");
	let _ = writeln!(diagnostics, "  no_verify: {no_verify}");
	let _ = writeln!(diagnostics, "  subject bytes: {}", message.subject.len());
	let _ = writeln!(diagnostics, "  body bytes: {}", body.len());
	let _ = writeln!(diagnostics, "  full message bytes: {}", message_text.len());
	let _ = writeln!(diagnostics, "  subject: {}", message.subject);

	if message.body.is_some() {
		let _ = writeln!(diagnostics, "  body preview: {}", preview_text(body));
	} else {
		let _ = writeln!(diagnostics, "  body preview: <none>");
	}

	let _ = writeln!(
		diagnostics,
		"  full message preview: {}",
		preview_text(message_text)
	);
	let _ = writeln!(diagnostics, "suggested manual commit approaches:");
	let _ = writeln!(
		diagnostics,
		"  - write the commit message to a file and run `git commit --file <message-file>` from the repository root"
	);
	let _ = writeln!(
		diagnostics,
		"  - if a hook is failing, rerun the same command locally and inspect the hook output"
	);
	let _ = writeln!(
		diagnostics,
		"  - avoid passing very large release records with repeated `--message`/`-m` arguments because OS argv limits can reject them before git starts"
	);
	diagnostics
}

fn preview_text(text: &str) -> String {
	const PREVIEW_CHARS: usize = 240;
	let mut chars = text.chars();
	let preview = chars.by_ref().take(PREVIEW_CHARS).collect::<String>();

	if chars.next().is_some() {
		format!("{}…", preview.replace('\n', "\\n"))
	} else {
		preview.replace('\n', "\\n")
	}
}

#[cfg(test)]
#[path = "__tests__/git_tests.rs"]
mod tests;
