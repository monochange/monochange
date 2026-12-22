use std::fs;
use std::io;

use super::*;

fn tempdir(context: &str) -> tempfile::TempDir {
	tempfile::tempdir().unwrap_or_else(|error| panic!("{context}: {error}"))
}

fn git(root: &Path, args: &[&str]) {
	let status = git_command(root)
		.args(["-c", "commit.gpgsign=false"])
		.args(args)
		.status()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(status.success(), "git {args:?} failed with {status}");
}

fn git_stdout(root: &Path, args: &[&str]) -> String {
	let output = git_command(root)
		.args(["-c", "commit.gpgsign=false"])
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed with {output:?}"
	);
	String::from_utf8_lossy(&output.stdout).to_string()
}

#[test]
fn git_commit_paths_stdin_command_reads_message_from_stdin() {
	let command = git_commit_paths_stdin_command(Path::new("."), true);
	let args = command
		.get_args()
		.map(|arg| arg.to_string_lossy().into_owned())
		.collect::<Vec<_>>();

	assert_eq!(args, vec!["commit", "--no-verify", "--file", "-"]);
}

#[test]
fn run_git_commit_message_reports_create_temp_file_diagnostics() {
	let tempdir = tempdir("create parent");
	let missing_nested_root = tempdir.path().join("missing-parent").join("repo");
	let error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(run_git_commit_message(
			&missing_nested_root,
			&CommitMessage {
				subject: "chore(release): prepare release".to_string(),
				body: Some("release body".to_string()),
			},
			"commit release pull request changes",
			false,
		))
		.err()
		.unwrap_or_else(|| panic!("expected commit failure"))
		.to_string();

	assert!(error.contains("could not create temporary git commit message file"));
	assert!(error.contains("phase: creating temporary commit message file"));
	assert!(error.contains("temporary message file: <not yet created>"));
}

#[test]
fn run_git_commit_message_reports_write_and_flush_diagnostics() {
	let tempdir = tempdir("create repo");
	let root = tempdir.path();
	let message = CommitMessage {
		subject: "chore(release): prepare release".to_string(),
		body: Some("release body".to_string()),
	};

	let write_error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(run_git_commit_message_with_io(
			root,
			&message,
			"commit release pull request changes",
			false,
			|_, _| Err(io::Error::other("write failed")),
			flush_git_commit_message_file,
		))
		.err()
		.unwrap_or_else(|| panic!("expected write failure"))
		.to_string();
	let flush_error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(run_git_commit_message_with_io(
			root,
			&message,
			"commit release pull request changes",
			false,
			|_, _| Ok(()),
			|_| Err(io::Error::other("flush failed")),
		))
		.err()
		.unwrap_or_else(|| panic!("expected flush failure"))
		.to_string();

	assert!(write_error.contains("could not write temporary git commit message file"));
	assert!(write_error.contains("phase: writing temporary commit message file"));
	assert!(write_error.contains("temporary message file:"));
	assert!(flush_error.contains("could not flush temporary git commit message file"));
	assert!(flush_error.contains("phase: flushing temporary commit message file"));
	assert!(flush_error.contains("temporary message file:"));
}

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::disallowed_methods)]
async fn run_commit_command_allow_nothing_to_commit_executes_git_commit() {
	let repo = tempdir("create git repo");
	git(repo.path(), &["init"]);
	git(repo.path(), &["config", "user.email", "test@example.com"]);
	git(repo.path(), &["config", "user.name", "Test User"]);
	git(repo.path(), &["config", "commit.gpgsign", "false"]);
	fs::write(repo.path().join("README.md"), "hello\n")
		.unwrap_or_else(|error| panic!("write README: {error}"));
	git(repo.path(), &["add", "README.md"]);

	let mut command = git_command(repo.path());
	command.args(["commit", "-m", "initial"]);
	run_commit_command_allow_nothing_to_commit(command, "commit changes")
		.await
		.unwrap_or_else(|error| panic!("commit changes: {error}"));

	let subject = git_stdout(repo.path(), &["log", "-1", "--pretty=%s"]);
	assert_eq!(subject.trim(), "initial");
}

fn committed_repo(files: &[(&str, &[u8])]) -> tempfile::TempDir {
	let repo = tempdir("create git repo");
	let root = repo.path();
	git(root, &["init", "--initial-branch", "main"]);
	git(root, &["config", "user.name", "monochange Tests"]);
	git(root, &["config", "user.email", "monochange@example.com"]);
	for (path, contents) in files {
		fs::write(root.join(path), contents)
			.unwrap_or_else(|error| panic!("write {path}: {error}"));
	}
	git(root, &["add", "."]);
	git(root, &["commit", "-m", "initial"]);

	repo
}

#[test]
fn read_git_texts_lines_up_answers_with_requests() {
	let repo = committed_repo(&[
		("empty.txt", b""),
		("exact.txt", b"12345678"),
		("large.txt", b"123456789"),
		("spaced name.txt", b"two\nlines\n"),
		("binary.dat", &[0xff, 0xfe]),
	]);
	let objects = [
		"HEAD:empty.txt",
		"HEAD:large.txt",
		"HEAD:exact.txt",
		"HEAD:missing.txt",
		"HEAD:two\nrequests",
		"HEAD:binary.dat",
		"HEAD:spaced name.txt",
	]
	.map(ToString::to_string);

	let texts = read_git_texts(repo.path(), &objects, 8)
		.unwrap_or_else(|error| panic!("read objects: {error}"));

	assert_eq!(
		texts,
		[
			Some(String::new()),
			None,
			Some("12345678".to_string()),
			None,
			None,
			None,
			None,
		]
	);
	let unlimited = read_git_texts(repo.path(), &objects, u64::MAX)
		.unwrap_or_else(|error| panic!("read objects: {error}"));
	assert_eq!(
		unlimited.last(),
		Some(&Some("two\nlines\n".to_string())),
		"names with spaces are one request"
	);
}

#[test]
fn read_git_texts_starts_git_only_when_there_is_something_to_read() {
	let not_a_repo = tempdir("create directory");

	let nothing = read_git_texts(not_a_repo.path(), &[], u64::MAX)
		.unwrap_or_else(|error| panic!("read nothing: {error}"));
	let failure = read_git_texts(not_a_repo.path(), &["HEAD:file.txt".to_string()], u64::MAX)
		.expect_err("a directory without a repository should fail");
	let missing_directory = read_git_texts(
		&not_a_repo.path().join("missing"),
		&["HEAD:file.txt".to_string()],
		u64::MAX,
	)
	.expect_err("a missing directory should fail");

	assert!(nothing.is_empty());
	assert!(failure.to_string().contains("git cat-file failed"));
	assert!(
		missing_directory
			.to_string()
			.contains("failed to run git cat-file")
	);
}

#[test]
fn read_batch_text_rejects_answers_it_does_not_understand() {
	let error = read_batch_text(&mut io::Cursor::new(b"not a header\n"), 8)
		.expect_err("an unknown header should fail");

	assert!(error.to_string().contains("unexpected header"));
}

#[test]
fn copied_index_still_notices_edits_made_in_the_instant_of_the_last_index_write() {
	let repo = committed_repo(&[("same-size.txt", b"before")]);
	let root = repo.path();
	let file = root.join("same-size.txt");
	let index = root.join(".git/index");
	let instant = fs::metadata(&index)
		.and_then(|metadata| metadata.modified())
		.unwrap_or_else(|error| panic!("index time: {error}"));
	let set_time = |path: &Path| {
		fs::File::options()
			.write(true)
			.open(path)
			.and_then(|file| file.set_modified(instant))
			.unwrap_or_else(|error| panic!("set time of {}: {error}", path.display()));
	};
	// Record the file with the time of the index itself, then edit it without
	// changing its size or time. Only the index time tells git to look inside.
	git(root, &["config", "core.trustctime", "false"]);
	git(root, &["config", "core.checkStat", "minimal"]);
	set_time(&file);
	git(root, &["update-index", "--refresh"]);
	set_time(&index);
	fs::write(&file, b"after!").unwrap_or_else(|error| panic!("edit file: {error}"));
	set_time(&file);

	let temporary = tempdir("create index directory");
	let copy = temporary.path().join("index");
	assert!(copy_git_index(root, &copy));

	let copied_time = fs::metadata(&copy)
		.and_then(|metadata| metadata.modified())
		.unwrap_or_else(|error| panic!("copied index time: {error}"));
	let changed = git_command(root)
		.env("GIT_INDEX_FILE", &copy)
		.args(["diff-files", "--name-only"])
		.output()
		.unwrap_or_else(|error| panic!("git diff-files: {error}"));
	assert_eq!(copied_time, instant);
	assert_eq!(String::from_utf8_lossy(&changed.stdout), "same-size.txt\n");
}

#[test]
fn copying_an_index_reports_when_there_is_none() {
	let not_a_repo = tempdir("create directory");
	let new_repo = tempdir("create git repo");
	git(new_repo.path(), &["init"]);
	let copy = not_a_repo.path().join("index");

	assert!(!copy_git_index(not_a_repo.path(), &copy));
	assert!(!copy_git_index(new_repo.path(), &copy));
	assert!(!copy.exists());
}
