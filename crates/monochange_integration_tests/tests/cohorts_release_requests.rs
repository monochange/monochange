//! End-to-end tests for each release cohort's own release pull request.
//!
//! Every provider and hosted app request goes to a local mock server, and the
//! hosted backend writes the commits. Tests of the local backend push to a bare
//! repository in a temporary directory.

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;

use httpmock::HttpMockRequest;
use httpmock::HttpMockResponse;
use httpmock::Method::GET;
use httpmock::Method::PATCH;
use httpmock::Method::POST;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output;
use monochange_test_helpers::git::git_output_trimmed;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

/// Request bodies a mock endpoint received.
type Received = Arc<Mutex<Vec<Value>>>;

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/cohorts-release-requests")
		.join(relative)
}

/// Run `program` in `root` without the developer's git settings or identity, and
/// without variables that point git at another repository.
fn isolated_command(program: impl AsRef<OsStr>, root: &Path) -> Command {
	let mut command = Command::new(program);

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

	let no_config = if cfg!(windows) { "NUL" } else { "/dev/null" };
	command
		.current_dir(root)
		.env("GIT_CONFIG_GLOBAL", no_config)
		.env("GIT_CONFIG_NOSYSTEM", "1")
		.env("GIT_AUTHOR_NAME", "Test User")
		.env("GIT_AUTHOR_EMAIL", "test@example.com")
		.env("GIT_COMMITTER_NAME", "Test User")
		.env("GIT_COMMITTER_EMAIL", "test@example.com");

	command
}

/// Copy the workspace fixture with `overlays` on top into a fresh repository
/// whose only commit is on `main`.
fn workspace(overlays: &[&str]) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture_path("workspace"), root);

	for overlay in overlays {
		copy_directory(&fixture_path(overlay), root);
	}

	let mut files = Vec::new();
	collect_files(root, &mut files);
	files.sort();
	git(root, &["init", "--quiet", "-b", "main"]);
	import_commit(root, "", &files);
	git(root, &["read-tree", "HEAD"]);

	tempdir
}

/// Like [`workspace`], with a later commit on `main` that has the files of
/// `overlay`.
fn later_workspace(overlays: &[&str], overlay: &str) -> TempDir {
	let tempdir = workspace(overlays);
	commit_overlay(tempdir.path(), overlay);

	tempdir
}

/// Commit the files of `overlay`, and nothing else, to `main`.
fn commit_overlay(root: &Path, overlay: &str) {
	let overlay = fixture_path(overlay);
	copy_directory(&overlay, root);
	let mut files = Vec::new();
	collect_files(&overlay, &mut files);
	files.sort();

	for file in &mut files {
		let relative = file
			.strip_prefix(&overlay)
			.unwrap_or_else(|error| panic!("relative path: {error}"));
		*file = root.join(relative);
	}

	import_commit(root, "from refs/heads/main^0\n", &files);
	git(root, &["read-tree", "HEAD"]);
}

fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) {
	for entry in std::fs::read_dir(directory).unwrap_or_else(|error| panic!("read dir: {error}")) {
		let path = entry
			.unwrap_or_else(|error| panic!("read entry: {error}"))
			.path();

		if path.is_dir() {
			collect_files(&path, files);
		} else {
			files.push(path);
		}
	}
}

/// Record `files` as one commit on `main`, after `parent` if it is not empty.
/// `git fast-import` takes the author from its input, so the test needs no git
/// identity or signing configuration.
fn import_commit(root: &Path, parent: &str, files: &[PathBuf]) {
	let mut stream = b"commit refs/heads/main\n\
		committer monochange tests <tests@example.com> 1788998400 +0000\n\
		data 7\nfixture\n"
		.to_vec();
	stream.extend(parent.bytes());

	for file in files {
		let relative = file
			.strip_prefix(root)
			.unwrap_or_else(|error| panic!("relative path: {error}"));
		let contents = std::fs::read(file).unwrap_or_else(|error| panic!("read file: {error}"));
		stream.extend(format!("M 100644 inline {}\n", relative.display()).bytes());
		stream.extend(format!("data {}\n", contents.len()).bytes());
		stream.extend(contents);
		stream.push(b'\n');
	}

	let mut import = isolated_command("git", root)
		.args(["fast-import", "--quiet"])
		.stdin(Stdio::piped())
		.spawn()
		.unwrap_or_else(|error| panic!("spawn fast-import: {error}"));
	import
		.stdin
		.take()
		.unwrap_or_else(|| panic!("fast-import stdin"))
		.write_all(&stream)
		.unwrap_or_else(|error| panic!("write fast-import stream: {error}"));
	let status = import
		.wait()
		.unwrap_or_else(|error| panic!("wait for fast-import: {error}"));
	assert!(status.success(), "git fast-import failed");
}

/// GitHub and the hosted app, both served by one mock server.
struct Host {
	server: MockServer,
	github_url: String,
	commits: Received,
	requests: Received,
	pull_updates: Received,
	releases: Received,
	/// Pull requests opened through the GitHub API instead of the hosted app.
	opened_pulls: Received,
	/// Lookups for a release request that is already current.
	current_lookups: Received,
	/// What GitHub answers to those lookups.
	current_response: Arc<Mutex<Value>>,
	/// The workflow's `MONOCHANGE_RELEASE_BACKEND`.
	release_backend: Option<&'static str>,
}

impl Host {
	/// Serve `pulls` as the open pull requests of the repository. Like Gitea,
	/// the mock ignores the branch filters, so the client must check them.
	fn new(pulls: &Value) -> Self {
		let server = MockServer::start();
		let commits = record(
			&server,
			"/api/release-commits",
			|_| json!({ "commit": "c0ffee", "verified": true, "status": "completed" }),
		);
		let requests = record(&server, "/api/release-requests", |_| {
			json!({
				"number": 7,
				"operation": "created",
				"url": "https://github.com/acme/cohorts/pull/7",
			})
		});
		let releases = record(
			&server,
			"/repos/acme/cohorts/releases",
			|_| json!({ "html_url": "https://github.com/acme/cohorts/releases/1" }),
		);
		let pull_updates = Received::default();
		let received = Arc::clone(&pull_updates);
		server.mock(|when, then| {
			when.method(PATCH).path_prefix("/repos/acme/cohorts/pulls/");
			then.respond_with(move |request| {
				let mut body = parse_body(request);
				body["path"] = request.uri().path().into();
				push(&received, body);

				json_response(&json!({}))
			});
		});
		server.mock(|when, then| {
			when.method(GET).path("/repos/acme/cohorts/pulls");
			then.status(200).json_body(pulls.clone());
		});
		server.mock(|when, then| {
			when.method(GET)
				.path_prefix("/repos/acme/cohorts/git/commits/");
			then.status(200).json_body(json!({
				"sha": "base",
				"message": "fixture",
				"verification": { "verified": true, "reason": "valid" },
				"tree": { "sha": "base-tree" },
				"parents": [],
			}));
		});
		let opened_pulls = record(
			&server,
			"/repos/acme/cohorts/pulls",
			|_| json!({ "number": 7, "node_id": "PR_7" }),
		);
		record(
			&server,
			"/repos/acme/cohorts/issues/7/labels",
			|_| json!([]),
		);
		let current_lookups = Received::default();
		let current_response = Arc::new(Mutex::new(json!({ "data": { "repository": {} } })));
		let lookups = Arc::clone(&current_lookups);
		let response = Arc::clone(&current_response);
		server.mock(|when, then| {
			when.method(POST).path("/graphql");
			then.respond_with(move |request| {
				let body = parse_body(request);

				if body["query"]
					.as_str()
					.is_some_and(|query| query.contains("mergeStateStatus"))
				{
					push(&lookups, body["variables"].clone());
				}

				json_response(
					&response
						.lock()
						.unwrap_or_else(|error| panic!("response: {error}")),
				)
			});
		});
		server.mock(|when, then| {
			when.method(POST).path("/repos/acme/cohorts/git/trees");
			then.status(201).json_body(json!({ "sha": "release-tree" }));
		});

		Self {
			github_url: server.base_url(),
			server,
			commits,
			requests,
			pull_updates,
			releases,
			opened_pulls,
			current_lookups,
			current_response,
			release_backend: None,
		}
	}

	/// Answer lookups for a current release request with `response`.
	fn answer_current_lookups(&self, response: Value) {
		*self
			.current_response
			.lock()
			.unwrap_or_else(|error| panic!("response: {error}")) = response;
	}

	/// Send GitHub requests to `server` instead.
	fn redirect_github(mut self, server: &MockServer) -> Self {
		self.github_url = server.base_url();

		self
	}

	fn run(&self, root: &Path, args: &[&str]) -> Output {
		isolated_command(get_cargo_bin("monochange"), root)
			.env("NO_COLOR", "1")
			.env("MONOCHANGE_NO_PROGRESS", "1")
			.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
			.env("MONOCHANGE_HOSTED_URL", self.server.base_url())
			.env("MONOCHANGE_TOKEN", "hosted-token")
			.env("GITHUB_API_URL", &self.github_url)
			.env("GITHUB_TOKEN", "workflow-token")
			.env("GITHUB_REPOSITORY", "acme/cohorts")
			.env("GITHUB_RUN_ID", "77")
			.env("GITHUB_RUN_ATTEMPT", "1")
			.env_remove("ACTIONS_ID_TOKEN_REQUEST_URL")
			.env_remove("GH_TOKEN")
			.env_remove("RUST_LOG")
			.env_remove("MONOCHANGE_RELEASE_BACKEND")
			.envs(
				self.release_backend
					.map(|backend| ("MONOCHANGE_RELEASE_BACKEND", backend)),
			)
			.args(args)
			.output()
			.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
	}

	fn run_ok(&self, root: &Path, args: &[&str]) -> String {
		let output = self.run(root, args);
		let stderr = String::from_utf8_lossy(&output.stderr);
		assert!(output.status.success(), "{args:?} failed:\n{stderr}");

		String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("stdout utf8: {error}"))
	}

	fn run_json(&self, root: &Path, args: &[&str]) -> Value {
		let stdout = self.run_ok(root, args);

		serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("json: {error}\n{stdout}"))
	}

	fn run_err(&self, root: &Path, args: &[&str]) -> String {
		let output = self.run(root, args);
		assert!(!output.status.success(), "{args:?} unexpectedly succeeded");

		String::from_utf8(output.stderr).unwrap_or_else(|error| panic!("stderr utf8: {error}"))
	}

	/// Assert that nothing was written to GitHub or the hosted app.
	fn assert_no_writes(&self) {
		for (name, received) in [
			("release commits", &self.commits),
			("release requests", &self.requests),
			("pull request updates", &self.pull_updates),
			("releases", &self.releases),
			("pull requests", &self.opened_pulls),
		] {
			assert_eq!(take(received), Vec::<Value>::new(), "unexpected {name}");
		}
	}
}

/// Answer `POST path` with `respond` and keep every request body.
fn record(server: &MockServer, path: &str, respond: fn(&Value) -> Value) -> Received {
	let received = Received::default();
	let writer = Arc::clone(&received);
	server.mock(|when, then| {
		when.method(POST).path(path);
		then.respond_with(move |request| {
			let body = parse_body(request);
			let response = json_response(&respond(&body));
			push(&writer, body);

			response
		});
	});

	received
}

fn parse_body(request: &HttpMockRequest) -> Value {
	serde_json::from_slice(request.body_ref()).unwrap_or_else(|error| panic!("body: {error}"))
}

fn json_response(body: &Value) -> HttpMockResponse {
	HttpMockResponse::builder()
		.status(200)
		.header("content-type", "application/json")
		.body(body.to_string())
		.build()
}

fn push(received: &Received, body: Value) {
	received
		.lock()
		.unwrap_or_else(|error| panic!("received: {error}"))
		.push(body);
}

fn take(received: &Received) -> Vec<Value> {
	std::mem::take(
		&mut *received
			.lock()
			.unwrap_or_else(|error| panic!("received: {error}")),
	)
}

/// One open pull request marked as managed by `cohort`.
fn pull(number: u64, head: &str, base: &str, repo: &str, cohort: &str) -> Value {
	json!({
		"number": number,
		"html_url": format!("https://github.com/acme/cohorts/pull/{number}"),
		"node_id": format!("PR_{number}"),
		"title": "chore(release): prepare release",
		"body": format!("notes\n\n<!-- monochange:cohort-meta {{\"cohort\":\"{cohort}\"}} -->"),
		"base": { "ref": base },
		"head": { "ref": head, "sha": "abc", "repo": { "full_name": repo } },
		"labels": [],
	})
}

/// The open release pull request of every cohort, plus a fork's and one into
/// another base that both use the empty `mobile` cohort's branch.
fn every_cohort_pull() -> Value {
	json!([
		pull(
			1,
			"monochange/release/release-pr",
			"main",
			"acme/cohorts",
			"default"
		),
		pull(
			2,
			"monochange/release/backend",
			"main",
			"acme/cohorts",
			"backend"
		),
		pull(
			3,
			"monochange/release/mobile",
			"main",
			"fork/cohorts",
			"mobile"
		),
		pull(
			4,
			"monochange/release/mobile",
			"next",
			"acme/cohorts",
			"mobile"
		),
		pull(
			5,
			"monochange/release/mobile",
			"main",
			"acme/cohorts",
			"mobile"
		),
		pull(6, "monochange/release/sdk", "main", "acme/cohorts", "sdk"),
	])
}

fn redact_multiline(value: &mut Value) {
	match value {
		Value::String(text) if text.contains('\n') => *text = "[multiline text]".to_string(),
		Value::Array(items) => items.iter_mut().for_each(redact_multiline),
		Value::Object(fields) => fields.values_mut().for_each(redact_multiline),
		_ => {}
	}
}

/// Compare a release request body with a snapshot that hides the digests, which
/// change with every edit of the fixtures.
fn assert_body_snapshot(name: &str, body: &Value) {
	insta::with_settings!({ filters => [("v1:[0-9a-f]{64}", "[digest]")] }, {
		assert_snapshot!(name, body.as_str().unwrap_or_default());
	});
}

/// Parse the cohort marker that ends a release request body.
fn cohort_marker(body: &Value) -> Value {
	let body = body.as_str().unwrap_or_default();
	let (_, marker) = body
		.rsplit_once("<!-- monochange:cohort-meta ")
		.unwrap_or_else(|| panic!("no cohort marker: {body}"));
	let json = marker
		.strip_suffix(" -->")
		.unwrap_or_else(|| panic!("the marker does not end the body: {body}"));

	serde_json::from_str(json).unwrap_or_else(|error| panic!("marker: {error}\n{json}"))
}

/// Preview the release request of `cohort` and return its marker.
fn previewed_marker(host: &Host, root: &Path, cohort: &str, options: &[&str]) -> Value {
	let mut args = vec!["run", "release-pr", "--dry-run", "--format", "json"];
	args.extend(["--cohort", cohort]);
	args.extend(options);

	cohort_marker(&host.run_json(root, &args)["release_request"]["body"])
}

/// Open a release request for one cohort from a fresh checkout, as one job of a
/// workflow matrix does, and return the hosted commit and release request.
fn open_release_request(host: &Host, overlays: &[&str], cohort: &[&str]) -> (Value, Value) {
	let root = workspace(overlays);
	let mut args = vec!["run", "release-pr"];
	args.extend(cohort);
	host.run_ok(root.path(), &args);
	let mut commits = take(&host.commits);
	let mut requests = take(&host.requests);
	assert_eq!((commits.len(), requests.len()), (1, 1));

	(commits.remove(0), requests[0]["request"].take())
}

#[rstest]
#[case::explicit_overrides("backend")]
#[case::inherited_settings("sdk")]
#[case::default_cohort("default")]
fn each_cohort_opens_its_own_release_request(#[case] cohort: &str) {
	let host = Host::new(&every_cohort_pull());
	let (mut commit, mut request) = open_release_request(&host, &[], &["--cohort", cohort]);

	assert_eq!(commit["branch"], request["head_branch"]);
	assert_eq!(commit["base_branch"], request["base_branch"]);
	assert_eq!(commit["subject"], request["commit_message"]["subject"]);
	assert_body_snapshot(&format!("release_request_body_{cohort}"), &request["body"]);
	commit["base_commit"] = "[commit]".into();
	redact_multiline(&mut commit);
	redact_multiline(&mut request);
	assert_json_snapshot!(
		format!("release_request_{cohort}"),
		json!({ "commit": commit, "request": request })
	);

	assert!(take(&host.pull_updates).is_empty());
}

/// `js` and `swift` need the backend group and the default cohort, which both
/// have pending changes. Pending changes that a release does not need, such as
/// those of its development dependencies, are not listed.
#[rstest]
#[case::grouped_and_default_upstreams("sdk")]
#[case::build_dependency("backend")]
#[case::no_upstreams("default")]
fn release_requests_list_pending_upstream_cohorts(#[case] cohort: &str) {
	let host = Host::new(&json!([]));
	let (_, request) = open_release_request(&host, &["upstreams"], &["--cohort", cohort]);

	assert_body_snapshot(
		&format!("release_request_upstreams_{cohort}"),
		&request["body"],
	);
}

/// A later run compares a preview on the current base with the open release
/// request, which came from another checkout and another commit.
#[rstest]
#[case::default_cohort("default", false)]
#[case::named_cohort("backend", false)]
#[case::cohort_of_the_changeset("sdk", true)]
fn previews_reproduce_the_fingerprint_of_an_opened_release_request(
	#[case] cohort: &str,
	#[case] owns_the_edited_changeset: bool,
) {
	let host = Host::new(&json!([]));
	let (_, request) = open_release_request(&host, &["upstreams"], &["--cohort", cohort]);
	let opened = cohort_marker(&request["body"]);
	let later = workspace(&["upstreams", "unrelated-source"]);
	let edited = workspace(&["upstreams", "js-change-edited"]);
	let edited = previewed_marker(&host, edited.path(), cohort, &[]);

	assert_eq!(opened["cohort"], cohort);
	assert_eq!(previewed_marker(&host, later.path(), cohort, &[]), opened);
	assert_eq!(
		edited["changesets"] != opened["changesets"],
		owns_the_edited_changeset
	);
	assert_eq!(edited["writes"], opened["writes"]);
	host.assert_no_writes();
}

/// A preview cannot run lockfile commands, so it must predict what they write.
/// A release that wrote anything else has no fingerprint to compare.
#[rstest]
#[case::announced_lockfile(&["lockfile-command"], true)]
#[case::unannounced_file(&["lockfile-command", "lockfile-command-extra-file"], false)]
fn lockfile_commands_keep_only_reproducible_fingerprints(
	#[case] overlays: &[&str],
	#[case] is_reproducible: bool,
) {
	let host = Host::new(&json!([]));
	let root = workspace(overlays);
	let previewed = previewed_marker(&host, root.path(), "sdk", &[]);
	let (_, request) = open_release_request(&host, overlays, &["--cohort", "sdk"]);
	let opened = cohort_marker(&request["body"]);

	assert!(previewed["writes"].is_string(), "{previewed}");

	if is_reproducible {
		assert_eq!(opened, previewed);
	} else {
		assert_eq!(opened, json!({ "cohort": "sdk" }));
	}
}

/// Artifacts of other monochange versions still open a release request, whose
/// marker then only names the cohort.
#[test]
fn prepared_artifacts_only_pass_on_a_fingerprint_they_have() {
	let host = Host::new(&json!([]));
	let root = workspace(&[]);
	let artifact = root.path().join(".monochange/local/prepared.json");
	let options = ["--prepared-release", ".monochange/local/prepared.json"];
	let marker = || previewed_marker(&host, root.path(), "sdk", &options);
	let prepared = marker();
	let saved =
		std::fs::read_to_string(&artifact).unwrap_or_else(|error| panic!("read artifact: {error}"));
	let saved = serde_json::from_str::<Value>(&saved)
		.unwrap_or_else(|error| panic!("parse artifact: {error}"));

	assert!(prepared["changesets"].is_string(), "{prepared}");
	assert_eq!(marker(), prepared);

	for fingerprint in [
		Value::Null,
		json!({ "changesets": "v2:00", "writes": "v2:00" }),
		json!("--> injected"),
	] {
		let mut older = saved.clone();
		older["cohort_fingerprint"] = fingerprint;
		std::fs::write(&artifact, older.to_string())
			.unwrap_or_else(|error| panic!("write artifact: {error}"));

		assert_eq!(marker(), json!({ "cohort": "sdk" }));
	}

	let mut older = saved;
	older
		.as_object_mut()
		.unwrap_or_else(|| panic!("the artifact is an object"))
		.remove("cohort_fingerprint");
	std::fs::write(&artifact, older.to_string())
		.unwrap_or_else(|error| panic!("write artifact: {error}"));

	assert_eq!(marker(), json!({ "cohort": "sdk" }));
	host.assert_no_writes();
}

/// `cohorts affected` must select exactly the cohorts whose release request
/// would now be different.
#[rstest]
#[case::grouped_upstream("api-change", &["backend", "sdk"])]
#[case::default_upstream("docs-change", &["default", "sdk"])]
#[case::transitive_upstream("mobile-change", &["backend", "mobile", "sdk"])]
#[case::no_downstream("js-change", &["sdk"])]
fn affected_cohorts_are_those_whose_release_request_changes(
	#[case] changeset: &str,
	#[case] expected: &[&str],
) {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&["upstreams"]);
	let root = root.path();
	let bodies = || {
		["default", "backend", "mobile", "sdk"].map(|cohort| {
			let args = [
				"run",
				"release-pr",
				"--dry-run",
				"--format",
				"json",
				"--cohort",
				cohort,
			];
			let body = host.run_json(root, &args)["release_request"]["body"].take();

			(cohort, body)
		})
	};
	let before = bodies();
	std::fs::remove_file(root.join(format!(".changeset/{changeset}.md")))
		.unwrap_or_else(|error| panic!("remove changeset: {error}"));
	let changed = before
		.into_iter()
		.zip(bodies())
		.filter(|(before, after)| before != after)
		.map(|((cohort, _), _)| cohort)
		.collect::<Vec<_>>();
	let report = host.run_json(
		root,
		&["cohorts", "affected", "--since", "HEAD", "--format", "json"],
	);

	assert_eq!(changed, expected);
	assert_eq!(report["affected"], json!(expected));
	host.assert_no_writes();
}

#[test]
fn workspaces_without_cohorts_open_an_unchanged_release_request() {
	let host = Host::new(&json!([]));
	let (mut commit, mut request) = open_release_request(&host, &["no-cohorts"], &[]);

	assert_snapshot!(
		"release_request_body_no_cohorts",
		request["body"].as_str().unwrap_or_default()
	);
	commit["base_commit"] = "[commit]".into();
	redact_multiline(&mut commit);
	redact_multiline(&mut request);
	assert_json_snapshot!(
		"release_request_no_cohorts",
		json!({ "commit": commit, "request": request })
	);
}

#[test]
fn dry_run_previews_the_cohort_release_request_without_writes() {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&[]);
	let report = host.run_json(
		root.path(),
		&[
			"run",
			"release-pr",
			"--cohort",
			"backend",
			"--dry-run",
			"--format",
			"json",
		],
	);
	let request = &report["release_request"];

	assert_eq!(report["manifest"]["cohort"], "backend");
	assert_eq!(request["head_branch"], "monochange/release/backend");
	assert_eq!(request["title"], "release(backend): ship backend");
	assert_eq!(
		request["labels"],
		json!(["backend-release", "release:backend"])
	);
	assert_eq!(
		report["release_commit"]["subject"],
		"release(backend): backend"
	);
	host.assert_no_writes();
}

#[test]
fn empty_cohort_closes_only_its_own_managed_pull_request() {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&[]);
	let report = host.run_json(
		root.path(),
		&[
			"run",
			"release-pr",
			"--cohort",
			"mobile",
			"--format",
			"json",
		],
	);

	assert_json_snapshot!("empty_cohort_closed", report["empty_cohort"]);
	assert_eq!(
		take(&host.pull_updates),
		vec![json!({ "state": "closed", "path": "/repos/acme/cohorts/pulls/5" })]
	);
	host.assert_no_writes();
}

#[test]
fn empty_cohort_dry_run_previews_the_close() {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&[]);
	let args = ["run", "release-pr", "--cohort", "mobile", "--dry-run"];
	let text = host.run_ok(root.path(), &args);

	assert!(
		text.contains("dry-run acme/cohorts would close any open release request monochange/release/mobile -> main: cohort `mobile` has nothing to release"),
		"{text}"
	);
	host.assert_no_writes();
}

#[rstest]
#[case::no_pull_request(json!([]), "(no pull request)")]
#[case::other_cohorts_and_forks(
	json!([
		pull(2, "monochange/release/backend", "main", "acme/cohorts", "backend"),
		pull(3, "monochange/release/mobile", "main", "fork/cohorts", "mobile"),
		pull(4, "monochange/release/mobile", "next", "acme/cohorts", "mobile"),
	]),
	"(no pull request)"
)]
#[case::unmanaged_branch(
	json!([pull(5, "monochange/release/mobile", "main", "acme/cohorts", "backend")]),
	"#5 (left open)"
)]
fn empty_cohort_leaves_every_other_pull_request_open(#[case] pulls: Value, #[case] expected: &str) {
	let host = Host::new(&pulls);
	let root = workspace(&[]);

	for _ in 0..2 {
		let text = host.run_ok(root.path(), &["run", "release-pr", "--cohort", "mobile"]);
		assert!(text.contains(expected), "{text}");
	}

	host.assert_no_writes();
}

#[rstest]
#[case::command_branch_collision("collision", &[], &["run", "backend", "--cohort", "default"])]
#[case::disabled_pull_requests("disabled", &["disabled"], &["run", "release-pr", "--cohort", "backend"])]
#[case::missing_cohort("missing_cohort", &[], &["run", "release-pr"])]
#[case::body_limit("body_limit", &["small-body-limit"], &["run", "release-pr", "--cohort", "backend"])]
fn unsafe_release_requests_fail_before_any_write(
	#[case] name: &str,
	#[case] overlays: &[&str],
	#[case] args: &[&str],
) {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(overlays);
	let error = host.run_err(root.path(), args);

	assert_snapshot!(format!("unsafe_release_request_{name}"), error);
	host.assert_no_writes();
}

#[rstest]
#[case::named_cohort("monochange/release/sdk")]
#[case::default_cohort_step_command("monochange/release/release")]
#[case::default_cohort_workflow("monochange/release/release-pr")]
fn release_requests_refuse_another_cohorts_release_branch(#[case] branch: &str) {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&[]);
	let reference = format!("refs/heads/{branch}");
	git(root.path(), &["symbolic-ref", "HEAD", &reference]);
	git(root.path(), &["update-ref", &reference, "main"]);
	let error = host.run_err(root.path(), &["run", "release-pr", "--cohort", "backend"]);

	assert!(
		error.contains(&format!("cannot release cohort `backend` from `{branch}`")),
		"{error}"
	);
	host.assert_no_writes();
}

#[test]
fn release_requests_open_from_a_detached_checkout() {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&[]);
	git(root.path(), &["update-ref", "--no-deref", "HEAD", "main"]);
	host.run_ok(root.path(), &["run", "release-pr", "--cohort", "backend"]);
	let commits = take(&host.commits);
	let requests = take(&host.requests);

	assert_eq!((commits.len(), requests.len()), (1, 1));
	assert_eq!(commits[0]["branch"], "monochange/release/backend");
	assert_eq!(
		requests[0]["request"]["head_branch"],
		"monochange/release/backend"
	);
}

#[test]
fn a_failed_pull_request_lookup_fails_the_command() {
	let failing = MockServer::start();
	failing.mock(|when, then| {
		when.method(GET).path("/repos/acme/cohorts/pulls");
		then.status(403)
			.json_body(json!({ "message": "forbidden" }));
	});
	let root = workspace(&[]);
	let host = Host::new(&json!([])).redirect_github(&failing);
	let error = host.run_err(root.path(), &["run", "release-pr", "--cohort", "mobile"]);

	assert!(error.contains("status 403"), "{error}");
	host.assert_no_writes();
}

#[rstest]
#[case::latest_cohort("record-sdk")]
#[case::other_cohort("record-backend")]
#[case::default_cohort("record-default")]
fn publish_release_sends_make_latest_from_the_record_cohort(#[case] record: &str) {
	let host = Host::new(&json!([]));
	let root = workspace(&[record]);
	let preview = host.run_json(
		root.path(),
		&["step", "publish-release", "--dry-run", "--format", "json"],
	);
	host.assert_no_writes();
	host.run_ok(root.path(), &["step", "publish-release"]);
	let sent = take(&host.releases)
		.iter()
		.map(|release| json!([release["tag_name"], release["make_latest"]]))
		.collect::<Vec<_>>();
	let planned = preview["releases"]
		.as_array()
		.unwrap_or_else(|| panic!("releases: {preview}"))
		.iter()
		.map(|release| json!([release["tag_name"], release["make_latest"]]))
		.collect::<Vec<_>>();

	assert_json_snapshot!(
		format!("publish_release_{}", record.replace('-', "_")),
		json!({ "cohort": preview["cohort"], "planned": planned, "sent": sent })
	);
}

#[rstest]
#[case::pull_requests("record-pull-requests")]
#[case::no_known_pull_requests("record-default")]
fn published_releases_name_their_cohort_and_pull_requests(#[case] record: &str) {
	let host = Host::new(&json!([]));
	let root = workspace(&[record]);
	let preview = host.run_json(
		root.path(),
		&["step", "publish-release", "--dry-run", "--format", "json"],
	);
	host.run_ok(root.path(), &["step", "publish-release"]);
	let bodies = |releases: &[Value]| {
		releases
			.iter()
			.map(|release| {
				let text = |field: &str| release[field].as_str().unwrap_or_default().to_string();

				format!("{}\n---\n{}", text("tag_name"), text("body"))
			})
			.collect::<Vec<_>>()
			.join("\n===\n")
	};
	let sent = bodies(&take(&host.releases));
	let planned = preview["releases"]
		.as_array()
		.unwrap_or_else(|| panic!("releases: {preview}"));

	assert_eq!(bodies(planned), sent);
	assert_snapshot!(
		format!("published_release_bodies_{}", record.replace('-', "_")),
		sent
	);
}

#[test]
fn publish_release_omits_make_latest_without_cohorts() {
	let host = Host::new(&json!([]));
	let root = workspace(&["no-cohorts", "record-default"]);
	let preview = host.run_json(
		root.path(),
		&["step", "publish-release", "--dry-run", "--format", "json"],
	);
	host.run_ok(root.path(), &["step", "publish-release"]);
	let sent = take(&host.releases);

	assert_eq!(preview.get("cohort"), None);
	assert_eq!(preview["releases"][0].get("make_latest"), None);
	assert_eq!(sent.len(), 1);
	assert_eq!(sent[0].get("make_latest"), None);
	assert_snapshot!(
		"published_release_body_without_cohorts",
		sent[0]["body"].as_str().unwrap_or_default()
	);
}

/// Prepare and publish `cohort` in one workflow run. The committed release
/// record belongs to another cohort, so reading it instead of the prepared
/// release changes the result.
#[rstest]
#[case::latest_cohort("sdk", &["prepared-publish", "record-backend"], &["--cohort", "sdk"])]
#[case::other_cohort("backend", &["prepared-publish", "record-sdk"], &["--cohort", "backend"])]
#[case::default_cohort("default", &["prepared-publish", "record-sdk"], &["--cohort", "default"])]
#[case::implicitly_latest_default_cohort(
	"default_latest",
	&["prepared-publish-default-latest", "record-sdk"],
	&["--cohort", "default"]
)]
#[case::no_cohorts("no_cohorts", &["prepared-publish-no-cohorts", "record-sdk"], &[])]
fn publish_release_uses_the_cohort_prepared_in_the_same_workflow(
	#[case] name: &str,
	#[case] overlays: &[&str],
	#[case] cohort: &[&str],
) {
	let host = Host::new(&json!([]));
	let root = workspace(overlays);
	let mut args = vec!["run", "prepare-and-publish", "--format", "json"];
	args.extend(cohort);
	let mut dry_run_args = args.clone();
	dry_run_args.push("--dry-run");

	let preview = host.run_json(root.path(), &dry_run_args);
	host.assert_no_writes();
	let published = host.run_json(root.path(), &args);
	let sent = take(&host.releases);

	let results = json!({
		"planned": {
			"cohort": preview["manifest"].get("cohort"),
			"releases": make_latest_by_tag(&preview["releases"]),
		},
		"published": {
			"cohort": published["manifest"].get("cohort"),
			"releases": make_latest_by_tag(&published["releases"]),
		},
		"sent": make_latest_by_tag(&sent.into()),
	});

	assert_json_snapshot!(format!("prepared_publish_{name}"), results);
	host.assert_no_writes();
}

/// Name each release with its `make_latest`, or `"[omitted]"` without one.
fn make_latest_by_tag(releases: &Value) -> Value {
	releases
		.as_array()
		.unwrap_or_else(|| panic!("releases: {releases}"))
		.iter()
		.map(|release| {
			let make_latest = release.get("make_latest").cloned();

			json!([
				release["tag_name"],
				make_latest.unwrap_or_else(|| "[omitted]".into())
			])
		})
		.collect()
}

#[rstest]
#[case::named("record-backend", Some("backend"))]
#[case::default("record-default", None)]
fn tag_and_publish_reports_name_the_record_cohort(
	#[case] record: &str,
	#[case] expected: Option<&str>,
) {
	let host = Host::new(&json!([]));
	let root = workspace(&[record]);

	for args in [
		&["step", "tag-release", "--from", "HEAD"][..],
		&["step", "publish-packages"][..],
		&["step", "plan-publish-rate-limits"][..],
	] {
		let mut args = args.to_vec();
		args.extend(["--dry-run", "--format", "json"]);
		let report = host.run_json(root.path(), &args);
		assert_eq!(
			report.get("cohort").and_then(Value::as_str),
			expected,
			"{args:?}: {report}"
		);
	}

	host.assert_no_writes();
}

fn commit_message(commit: &Value) -> String {
	format!(
		"{}\n\n{}",
		commit["subject"].as_str().unwrap_or_default(),
		commit["body"].as_str().unwrap_or_default()
	)
}

/// The line that the hosted app adds after the body of its pull requests.
fn app_footer() -> String {
	format!(
		"\n\n<!-- monochange-release-pr:v1:{} -->",
		"0123456789abcdef".repeat(4)
	)
}

/// Add `text` to the body of `request`.
fn append_to_body(request: &mut Value, text: &str) {
	let body = request["body"]
		.as_str()
		.unwrap_or_else(|| panic!("body: {request}"));
	request["body"] = format!("{body}{text}").into();
}

/// GitHub's description of an open release request that has the given details
/// and whose checks are still running, for a base branch that is at `base`.
fn open_pull(request: &Value, message: &str, base: &str) -> Value {
	let labels = request["labels"]
		.as_array()
		.unwrap_or_else(|| panic!("labels: {request}"))
		.iter()
		.map(|label| json!({ "name": label }))
		.collect::<Vec<_>>();

	json!({ "data": { "repository": {
		"nameWithOwner": "acme/cohorts",
		"pullRequests": { "nodes": [{
			"number": 7,
			"state": "OPEN",
			"isDraft": false,
			"isCrossRepository": false,
			"title": request["title"],
			"body": request["body"],
			"headRefName": request["head_branch"],
			"headRefOid": "c0ffee",
			"headRepository": { "nameWithOwner": "acme/cohorts" },
			"baseRefName": request["base_branch"],
			"baseRef": {
				"target": { "oid": base },
				"branchProtectionRule": null,
				"refUpdateRule": null,
				"rules": { "pageInfo": { "hasNextPage": false }, "nodes": [] },
			},
			"mergeable": "MERGEABLE",
			"mergeStateStatus": "BLOCKED",
			"autoMergeRequest": null,
			"labels": { "nodes": labels },
			"commits": { "nodes": [{ "commit": { "oid": "c0ffee", "message": message } }] },
		}] },
	} } })
}

/// Publish the `backend` release request with `command` from an earlier state of
/// `main`, and serve it as an open pull request while `main` is at the commit of
/// `root`. The body has the hosted app's footer if the app published it.
fn serve_published_pull(host: &Host, root: &Path, command: &str) -> Value {
	let earlier = workspace(&["current-request"]);
	let remote = add_remote(earlier.path());
	let args = ["run", command, "--cohort", "backend", "--format", "json"];
	let mut report = host.run_json(earlier.path(), &args);
	let request = &mut report["release_request"];
	let pushed = git_output(
		remote.path(),
		&["for-each-ref", "--format=%(contents)", "refs/heads"],
	);
	let message = if pushed.is_empty() {
		commit_message(&request["commit_message"])
	} else {
		pushed.trim_end().to_string()
	};

	if !take(&host.requests).is_empty() {
		append_to_body(request, &app_footer());
	}

	for received in [&host.commits, &host.opened_pulls, &host.current_lookups] {
		take(received);
	}

	let base = git_output_trimmed(root, &["rev-parse", "main"]);
	let response = open_pull(request, &message, &base);
	host.answer_current_lookups(response.clone());

	response
}

/// Let the local backend commit and push from `root`, and return its remote.
fn add_remote(root: &Path) -> TempDir {
	let remote = TempDir::new().unwrap_or_else(|error| panic!("remote: {error}"));
	let path = remote
		.path()
		.to_str()
		.unwrap_or_else(|| panic!("remote path"));
	git(remote.path(), &["init", "--quiet", "--bare"]);
	git(root, &["remote", "add", "origin", path]);

	remote
}

/// `main` moved, but nothing that the release request depends on did.
#[rstest]
#[case::hosted("hosted")]
#[case::hosted_without_commit_step("hosted-direct")]
#[case::hosted_with_every_change("hosted-stage-all")]
#[case::local("local")]
#[case::local_without_commit_step("local-direct")]
fn current_release_requests_are_left_alone(#[case] command: &str) {
	let host = Host::new(&json!([]));
	let root = later_workspace(&["current-request"], "unrelated-source");
	let root = root.path();
	let remote = add_remote(root);
	serve_published_pull(&host, root, command);
	let base = git_output(root, &["show-ref", "--head"]);
	let args = ["run", command, "--cohort", "backend", "--format", "json"];
	let report = host.run_json(root, &args);

	assert_eq!(
		report["current_release_request"],
		json!({ "cohort": "backend", "number": 7 })
	);
	assert_eq!(
		report["release_request"]["head_branch"],
		"monochange/release/backend"
	);
	assert_eq!(report["release_request"]["number"], 7);
	assert_eq!(
		report["release_request"]["url"],
		"https://github.com/acme/cohorts/pull/7"
	);
	assert_eq!(report["manifest"]["cohort"], "backend");
	assert_eq!(report["release_commit"], Value::Null);
	assert_eq!(take(&host.current_lookups).len(), 1);
	host.assert_no_writes();

	// No commit, branch, or push, but the prepared files are still there.
	assert_eq!(git_output(root, &["show-ref", "--head"]), base);
	assert_eq!(git_output(remote.path(), &["for-each-ref"]), "");
	assert_eq!(git_output(root, &["diff", "--cached", "--name-only"]), "");
	assert_snapshot!(
		"current_release_request_prepared_files",
		git_output(root, &["status", "--porcelain", "--untracked-files=all"])
	);

	// Running it again reuses the prepared release and still finds it current.
	let text = host.run_ok(root, &["run", command, "--cohort", "backend"]);
	assert!(
		text.contains("acme/cohorts #7 (skipped) via github: cohort `backend` is already current"),
		"{text}"
	);
	host.assert_no_writes();
}

/// The prepared files of a skipped release only work for the same inputs. After
/// those changed, planning again would miss the changesets that the first run
/// deleted, and close the release request or replace it with a partial one.
#[rstest]
#[case::moved_base_hosted("hosted", "unrelated-source", true)]
#[case::moved_base_local("local", "unrelated-source", true)]
#[case::new_changeset("hosted", "backend-change-added", false)]
#[case::committed_new_changeset("local-direct", "backend-change-added", true)]
fn stale_prepared_files_never_change_the_release_request(
	#[case] command: &str,
	#[case] overlay: &str,
	#[case] is_committed: bool,
) {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&["current-request"]);
	let root = root.path();
	let remote = add_remote(root);
	let published = Host::new(&json!([]));
	host.answer_current_lookups(serve_published_pull(&published, root, command));
	let args = ["run", command, "--cohort", "backend"];

	for _ in 0..2 {
		let text = host.run_ok(root, &args);
		assert!(text.contains("#7 (skipped)"), "{text}");
	}

	if is_committed {
		commit_overlay(root, overlay);
	} else {
		copy_directory(&fixture_path(overlay), root);
	}

	let refs = git_output(root, &["show-ref", "--head"]);
	let files = git_output(root, &["status", "--porcelain", "--untracked-files=all"]);
	let error = host.run_err(root, &args);
	assert_snapshot!(
		"stale_prepared_files",
		error.lines().next().unwrap_or_default()
	);
	assert_eq!(host.run_err(root, &args), error);

	// A split workflow would open the same incomplete release request.
	host.run_err(root, &["step", "prepare-release", "--cohort", "backend"]);
	host.run_err(
		root,
		&["step", "open-release-request", "--cohort", "backend"],
	);

	// A preview replaces the saved release, which must not lift the guard.
	host.run_ok(root, &[&args[..], &["--dry-run"]].concat());
	assert_eq!(host.run_err(root, &args), error);

	host.assert_no_writes();
	assert_eq!(git_output(root, &["show-ref", "--head"]), refs);
	assert_eq!(git_output(remote.path(), &["for-each-ref"]), "");
	assert_eq!(
		git_output(root, &["status", "--porcelain", "--untracked-files=all"]),
		files
	);
}

/// The suggested ways out: another cohort is not affected, a restored checkout
/// releases everything, and a committed deletion empties the cohort.
#[test]
fn stale_prepared_files_only_stop_their_cohort_until_they_are_gone() {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&["current-request"]);
	let root = root.path();
	host.answer_current_lookups(serve_published_pull(&Host::new(&json!([])), root, "hosted"));
	let args = ["run", "hosted", "--cohort", "backend"];
	host.run_ok(root, &args);
	commit_overlay(root, "backend-change-added");
	host.run_err(root, &args);
	host.assert_no_writes();

	host.run_ok(root, &["run", "hosted", "--cohort", "sdk"]);
	assert_eq!(take(&host.commits)[0]["branch"], "monochange/release/sdk");
	assert_eq!(take(&host.requests).len(), 1);

	git(root, &["restore", "."]);
	git(root, &["clean", "--quiet", "-d", "--force"]);
	host.run_ok(root, &args);
	assert_eq!(take(&host.commits).len(), 1);
	let request = take(&host.requests)[0]["request"].take();
	let body = request["body"].as_str().unwrap_or_default();
	assert!(body.contains("Add streaming health endpoint"), "{body}");
	assert!(body.contains("Retry failed jobs"), "{body}");
	host.assert_no_writes();
}

#[test]
fn workspaces_without_cohorts_ignore_deleted_changesets() {
	let host = Host::new(&json!([]));
	let root = workspace(&["no-cohorts"]);
	std::fs::remove_file(root.path().join(".changeset/api-change.md"))
		.unwrap_or_else(|error| panic!("remove changeset: {error}"));
	host.run_ok(root.path(), &["run", "release-pr"]);

	assert_eq!(take(&host.commits).len(), 1);
	assert_eq!(take(&host.requests).len(), 1);
}

#[test]
fn only_a_committed_changeset_deletion_closes_the_release_request() {
	let host = Host::new(&every_cohort_pull());
	let root = workspace(&["current-request"]);
	let root = root.path();
	let changeset = ".changeset/api-change.md";
	let args = ["run", "hosted", "--cohort", "backend"];
	std::fs::remove_file(root.join(changeset))
		.unwrap_or_else(|error| panic!("remove changeset: {error}"));
	let error = host.run_err(root, &args);
	assert!(error.contains(changeset), "{error}");
	host.assert_no_writes();

	import_commit(
		root,
		&format!("from refs/heads/main^0\nD {changeset}\n"),
		&[],
	);
	git(root, &["read-tree", "HEAD"]);
	host.run_ok(root, &args);

	assert_eq!(
		take(&host.pull_updates),
		vec![json!({ "state": "closed", "path": "/repos/acme/cohorts/pulls/2" })]
	);
	host.assert_no_writes();
}

/// The hosted app's own commit and release request must match what a later run
/// compares them with.
#[rstest]
#[case::overridden_settings("backend")]
#[case::pending_upstreams("sdk")]
#[case::default_cohort("default")]
fn published_release_requests_are_current_until_their_cohort_changes(#[case] cohort: &str) {
	let host = Host::new(&json!([]));
	let args = ["run", "release-pr", "--cohort", cohort];
	let (commit, mut request) = open_release_request(&host, &["upstreams"], &args[2..]);
	append_to_body(&mut request, &app_footer());
	let message = commit_message(&commit);
	take(&host.current_lookups);

	let later = later_workspace(&["upstreams"], "unrelated-source");
	let base = git_output_trimmed(later.path(), &["rev-parse", "HEAD"]);
	host.answer_current_lookups(open_pull(&request, &message, &base));
	host.run_ok(later.path(), &args);
	assert_eq!(
		take(&host.current_lookups),
		vec![json!({
			"owner": "acme",
			"repo": "cohorts",
			"head": request["head_branch"],
			"base": "main",
		})]
	);
	host.assert_no_writes();

	let changed = later_workspace(&["upstreams"], "js-change-edited");
	let base = git_output_trimmed(changed.path(), &["rev-parse", "HEAD"]);
	host.answer_current_lookups(open_pull(&request, &message, &base));
	host.run_ok(changed.path(), &args);
	let expected = usize::from(cohort == "sdk");
	assert_eq!(take(&host.commits).len(), expected);
	assert_eq!(take(&host.requests).len(), expected);
}

/// Anything that GitHub does not clearly confirm is published.
#[rstest]
#[case::moved_base("/baseRef/target/oid", json!("0ther"))]
#[case::edited_title("/title", json!("edited"))]
#[case::edited_commit("/commits/nodes/0/commit/message", json!("edited"))]
#[case::missing_label("/labels/nodes", json!([]))]
#[case::conflict("/mergeable", json!("CONFLICTING"))]
#[case::behind("/mergeStateStatus", json!("BEHIND"))]
#[case::unknown_state("/mergeStateStatus", json!("UNKNOWN"))]
fn uncertain_release_requests_are_published(#[case] path: &str, #[case] value: Value) {
	let host = Host::new(&json!([]));
	let root = workspace(&["current-request"]);
	let mut response = serve_published_pull(&host, root.path(), "hosted");
	*response
		.pointer_mut(&format!("/data/repository/pullRequests/nodes/0{path}"))
		.unwrap_or_else(|| panic!("no {path}")) = value;
	host.answer_current_lookups(response);
	let args = ["run", "hosted", "--cohort", "backend", "--format", "json"];
	let report = host.run_json(root.path(), &args);

	assert_eq!(report.get("current_release_request"), None);
	assert_eq!(report["release_commit"]["commit"], "c0ffee");
	assert_eq!(take(&host.commits).len(), 1);
	assert_eq!(take(&host.requests).len(), 1);
	assert_eq!(take(&host.current_lookups).len(), 1);
}

/// Only the body that the hosted app left behind is the requested one.
#[rstest]
#[case::malformed_footer(|body: &str| body.replace(":0123", ":XYZ"))]
#[case::duplicate_footer(|body: &str| format!("{body}{}", app_footer()))]
#[case::text_after_the_footer(|body: &str| format!("{body}\n\nedited"))]
#[case::text_before_the_footer(|body: &str| body.replace(&app_footer(), &format!("\nedited{}", app_footer())))]
#[case::edited_notes(|body: &str| body.replace("backend", "edited"))]
fn edited_hosted_release_requests_are_published(#[case] edit: fn(&str) -> String) {
	let host = Host::new(&json!([]));
	let root = workspace(&["current-request"]);
	let mut response = serve_published_pull(&host, root.path(), "hosted");
	let body = &mut response["data"]["repository"]["pullRequests"]["nodes"][0]["body"];
	let published = body.as_str().unwrap_or_default().to_string();
	let edited = edit(&published);
	assert!(published.ends_with(&app_footer()), "{published}");
	assert_ne!(edited, published);
	*body = edited.into();
	host.answer_current_lookups(response);
	host.run_ok(root.path(), &["run", "hosted", "--cohort", "backend"]);

	assert_eq!(take(&host.commits).len(), 1);
	assert_eq!(take(&host.requests).len(), 1);
	assert_eq!(take(&host.current_lookups).len(), 1);
}

/// The backend that opens the release request decides whether its body may have
/// the hosted app's footer. The one that commits the release does not. Without the
/// footer, the same release request is current for every backend.
#[rstest]
#[case::hosted_step("hosted", None, true)]
#[case::hosted_step_input("hosted-request", None, true)]
#[case::hosted_environment("local", Some("hosted"), true)]
#[case::hosted_environment_without_commit_step("local-direct", Some("hosted"), true)]
#[case::local("local", None, false)]
#[case::local_without_commit_step("local-direct", None, false)]
#[case::only_the_commit_is_hosted("hosted-commit", None, false)]
#[case::local_environment("hosted-direct", Some("local"), false)]
fn only_hosted_release_requests_may_have_the_app_footer(
	#[case] command: &str,
	#[case] release_backend: Option<&'static str>,
	#[case] is_current: bool,
) {
	let mut host = Host::new(&json!([]));
	host.release_backend = release_backend;
	let root = workspace(&["current-request"]);
	let root = root.path();
	let _remote = add_remote(root);
	let mut unsigned = serve_published_pull(&host, root, command);
	let pull = &mut unsigned["data"]["repository"]["pullRequests"]["nodes"][0];
	let body = pull["body"].as_str().unwrap_or_default();
	pull["body"] = body.trim_end_matches(&app_footer()).into();
	let mut signed = unsigned.clone();
	append_to_body(
		&mut signed["data"]["repository"]["pullRequests"]["nodes"][0],
		&app_footer(),
	);
	let args = ["run", command, "--cohort", "backend", "--format", "json"];

	host.answer_current_lookups(unsigned);
	let report = host.run_json(root, &args);
	assert_eq!(report["current_release_request"]["number"], 7);
	host.assert_no_writes();

	host.answer_current_lookups(signed);
	let report = host.run_json(root, &args);
	assert_eq!(report.get("current_release_request").is_some(), is_current);
	assert_eq!(take(&host.current_lookups).len(), 2);

	if is_current {
		host.assert_no_writes();
	} else {
		assert_eq!(take(&host.opened_pulls).len(), 1);
	}
}

#[test]
fn outdated_release_requests_are_committed_and_pushed_locally() {
	let host = Host::new(&json!([]));
	let root = workspace(&["current-request"]);
	let remote = add_remote(root.path());
	host.run_ok(root.path(), &["run", "local", "--cohort", "backend"]);

	assert_eq!(take(&host.current_lookups).len(), 1);
	assert_eq!(take(&host.opened_pulls).len(), 1);
	assert_eq!(
		git_output_trimmed(
			remote.path(),
			&["log", "--format=%s", "-1", "monochange/release/backend"]
		),
		"release(backend): backend"
	);
}

/// These workflows publish more than the prepared release, or were asked to, so
/// they must not even ask whether the release request is current.
#[rstest]
#[case::refresh_flag("refresh", &["--refresh"], 1)]
#[case::refresh_step("refresh-step", &[], 1)]
#[case::command_between("command-between", &[], 1)]
#[case::command_after("command-after", &[], 1)]
#[case::commit_only("commit-only", &[], 0)]
#[case::request_of_another_cohort("other-cohort", &[], 0)]
#[case::invalid_request("invalid-request", &[], 0)]
fn other_workflows_publish_a_current_release_request(
	#[case] command: &str,
	#[case] options: &[&str],
	#[case] requests: usize,
) {
	let host = Host::new(&json!([]));
	let root = workspace(&["current-request"]);

	if requests > 0 {
		serve_published_pull(&host, root.path(), command);
	}

	let mut args = vec!["run", command, "--cohort", "backend"];
	args.extend(options);
	host.run(root.path(), &args);

	assert_eq!(take(&host.commits).len(), 1);
	assert_eq!(take(&host.requests).len(), requests);
	assert_eq!(take(&host.current_lookups), Vec::<Value>::new());
}

/// A file that `stage_all` adds is not part of the fingerprint. Neither is what
/// other steps of the command that prepared the release changed.
#[rstest]
#[case::other_changes("hosted-stage-all", None)]
#[case::artifact_of_another_command("hosted", Some("command-between"))]
fn unknown_changes_are_published(#[case] command: &str, #[case] prepared_by: Option<&str>) {
	let host = Host::new(&json!([]));
	let root = workspace(&["current-request"]);
	let root = root.path();
	serve_published_pull(&host, root, command);

	if let Some(other) = prepared_by {
		host.run_ok(root, &["run", other, "--cohort", "backend"]);
		take(&host.commits);
		take(&host.requests);
	} else {
		copy_directory(&fixture_path("unrelated-source"), root);
	}

	host.run_ok(root, &["run", command, "--cohort", "backend"]);

	assert_eq!(take(&host.commits).len(), 1);
	assert_eq!(take(&host.requests).len(), 1);
	assert_eq!(take(&host.current_lookups), Vec::<Value>::new());
}

#[rstest]
#[case::dry_run(&["current-request"], &["run", "hosted", "--cohort", "backend", "--dry-run"], 0)]
#[case::empty_cohort(&["current-request"], &["run", "hosted", "--cohort", "mobile"], 0)]
#[case::no_cohorts(&["no-cohorts"], &["run", "release-pr"], 1)]
#[case::no_fingerprint(
	&["lockfile-command", "lockfile-command-extra-file"],
	&["run", "release-pr", "--cohort", "sdk"],
	1
)]
fn other_releases_do_not_look_for_a_current_release_request(
	#[case] overlays: &[&str],
	#[case] args: &[&str],
	#[case] published: usize,
) {
	let host = Host::new(&json!([]));
	let root = workspace(overlays);
	host.run_ok(root.path(), args);

	assert_eq!(take(&host.commits).len(), published);
	assert_eq!(take(&host.requests).len(), published);
	assert_eq!(take(&host.current_lookups), Vec::<Value>::new());
}

#[test]
fn a_failed_current_lookup_warns_and_publishes() {
	let failing = MockServer::start();
	failing.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(403)
			.json_body(json!({ "message": "forbidden" }));
	});
	failing.mock(|when, then| {
		when.path_prefix("/repos/acme/cohorts/git/");
		then.status(200).json_body(json!({
			"sha": "base",
			"message": "fixture",
			"verification": { "verified": true, "reason": "valid" },
			"tree": { "sha": "base-tree" },
			"parents": [],
		}));
	});
	let root = workspace(&["current-request"]);
	let host = Host::new(&json!([])).redirect_github(&failing);
	let output = host.run(root.path(), &["run", "hosted", "--cohort", "backend"]);
	let stderr = String::from_utf8_lossy(&output.stderr);

	assert!(output.status.success(), "{stderr}");
	assert!(
		stderr
			.contains("could not check whether the release request of cohort `backend` is current"),
		"{stderr}"
	);
	assert!(stderr.contains("status 403"), "{stderr}");
	assert!(!stderr.contains("workflow-token"), "{stderr}");
	assert_eq!(take(&host.commits).len(), 1);
	assert_eq!(take(&host.requests).len(), 1);
}
