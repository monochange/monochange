//! End-to-end tests for release cohorts that freeze releases with
//! `strategy = "cut"` next to cohorts that keep a rolling release request.
//!
//! GitHub requests go to a local mock server and branches are pushed to a bare
//! repository in a temporary directory.

use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

use httpmock::HttpMockRequest;
use httpmock::HttpMockResponse;
use httpmock::Method::DELETE;
use httpmock::Method::GET;
use httpmock::Method::PATCH;
use httpmock::Method::POST;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const COHORTS: [&str; 3] = ["backend", "client", "frontend"];
const PULLS: &str = "/repos/acme/cohorts/pulls";

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/cohorts-cuts")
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

fn git(root: &Path, args: &[&str]) -> String {
	let output = isolated_command("git", root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed:\n{}",
		String::from_utf8_lossy(&output.stderr)
	);

	String::from_utf8(output.stdout)
		.unwrap_or_else(|error| panic!("git stdout utf8: {error}"))
		.trim_end()
		.to_string()
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
	value
		.lock()
		.unwrap_or_else(|error| panic!("mock state: {error}"))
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

/// The pull requests of the mocked GitHub repository.
type Pulls = Arc<Mutex<Vec<Value>>>;

/// GitHub's view of `pull` right now, with the branch tips of `remote`.
fn view(remote: &Path, pull: &Value) -> Value {
	let branch = |name: &Value| {
		let name = name.as_str().unwrap_or_default();

		json!({
			"ref": name,
			"sha": git(remote, &["rev-parse", &format!("refs/heads/{name}")]),
			"repo": { "full_name": "acme/cohorts" },
		})
	};
	let number = &pull["number"];

	json!({
		"number": number,
		"node_id": format!("PR_{number}"),
		"html_url": format!("https://github.com/acme/cohorts/pull/{number}"),
		"state": pull["state"],
		"title": pull["title"],
		"body": pull["body"],
		"head": branch(&pull["head"]),
		"base": branch(&pull["base"]),
		"labels": [],
	})
}

/// A bare `origin` with one commit on `main`, and the GitHub repository that
/// serves its pull requests.
struct Repository {
	directory: TempDir,
	server: MockServer,
	pulls: Pulls,
	deleted_refs: Arc<Mutex<Vec<String>>>,
	/// Request bodies that the hosted monochange app received.
	hosted: Pulls,
	/// The workflow's `MONOCHANGE_RELEASE_BACKEND`.
	release_backend: &'static str,
}

impl Repository {
	/// Commit the workspace fixture, with `overlays` on top, to `main`.
	fn new(overlays: &[&str]) -> Self {
		let directory = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let repository = Self {
			server: MockServer::start(),
			pulls: Pulls::default(),
			deleted_refs: Arc::default(),
			hosted: Pulls::default(),
			release_backend: "local",
			directory,
		};
		let remote = repository.remote();
		git(
			repository.directory.path(),
			&["init", "--quiet", "--bare", "-b", "main", "origin.git"],
		);
		let seed = repository.clone_into("seed");
		git(&seed, &["checkout", "--quiet", "-B", "main"]);
		copy_directory(&fixture_path("workspace"), &seed);

		for overlay in overlays {
			copy_directory(&fixture_path(overlay), &seed);
		}

		commit_and_push(&seed, "initial");
		repository.serve_pulls(&remote);

		repository
	}

	fn remote(&self) -> PathBuf {
		self.directory.path().join("origin.git")
	}

	fn serve_pulls(&self, remote: &Path) {
		let list = Arc::clone(&self.pulls);
		let list_remote = remote.to_path_buf();
		self.server.mock(|when, then| {
			when.method(GET).path(PULLS);
			then.respond_with(move |request| {
				let query = request.query_params_map();
				// GitHub returns only the requested branches, if there are any.
				let matches = |parameter: &str, branch: &Value| {
					query.get(parameter).is_none_or(|expected| {
						let name = expected.trim_start_matches("acme:");
						branch.as_str() == Some(name)
					})
				};
				let open = lock(&list)
					.iter()
					.filter(|pull| {
						pull["state"] == "open"
							&& matches("head", &pull["head"])
							&& matches("base", &pull["base"])
					})
					.map(|pull| view(&list_remote, pull))
					.collect::<Vec<_>>();

				json_response(&json!(open))
			});
		});
		let read = Arc::clone(&self.pulls);
		let read_remote = remote.to_path_buf();
		self.server.mock(|when, then| {
			when.method(GET).path_prefix(format!("{PULLS}/"));
			then.respond_with(move |request| {
				json_response(&view(
					&read_remote,
					&lock(&read)[pull_index(request.uri().path())],
				))
			});
		});
		let create = Arc::clone(&self.pulls);
		self.server.mock(|when, then| {
			when.method(POST).path(PULLS);
			then.respond_with(move |request| {
				let mut pulls = lock(&create);
				let mut pull = parse_body(request);
				let number = pulls.len() + 1;
				pull["number"] = number.into();
				pull["state"] = "open".into();
				pulls.push(pull);

				json_response(&json!({ "number": number, "node_id": format!("PR_{number}") }))
			});
		});
		let update = Arc::clone(&self.pulls);
		self.server.mock(|when, then| {
			when.method(PATCH).path_prefix(format!("{PULLS}/"));
			then.respond_with(move |request| {
				let pull = &mut lock(&update)[pull_index(request.uri().path())];

				if let Value::Object(fields) = parse_body(request) {
					for (field, value) in fields {
						pull[field] = value;
					}
				}

				let number = &pull["number"];

				json_response(&json!({ "number": number, "node_id": format!("PR_{number}") }))
			});
		});
		self.server.mock(|when, then| {
			when.method(POST).path_prefix("/repos/acme/cohorts/issues/");
			then.status(200).json_body(json!([]));
		});
		self.server.mock(|when, then| {
			when.method(POST).path("/repos/acme/cohorts/releases");
			then.status(201)
				.json_body(json!({ "html_url": "https://github.com/acme/cohorts/releases/1" }));
		});
		let deleted = Arc::clone(&self.deleted_refs);
		self.server.mock(|when, then| {
			when.method(DELETE)
				.path_prefix("/repos/acme/cohorts/git/refs/heads/");
			then.respond_with(move |request| {
				lock(&deleted).push(
					request
						.uri()
						.path()
						.replace("/repos/acme/cohorts/git/refs/heads/", ""),
				);

				json_response(&json!({}))
			});
		});
		for (path, response) in [
			(
				"/api/release-commits",
				json!({ "commit": "c0ffee", "verified": true, "status": "completed" }),
			),
			(
				"/api/release-requests",
				json!({ "number": 7, "operation": "created" }),
			),
		] {
			let hosted = Arc::clone(&self.hosted);
			self.server.mock(|when, then| {
				when.method(POST).path(path);
				then.respond_with(move |request| {
					lock(&hosted).push(parse_body(request));

					json_response(&response)
				});
			});
		}
		self.server.mock(|when, then| {
			when.method(GET)
				.path_prefix("/repos/acme/cohorts/git/commits/");
			then.status(200).json_body(json!({
				"sha": "base",
				"message": "initial",
				"verification": { "verified": true, "reason": "valid" },
				"tree": { "sha": "base-tree" },
				"parents": [],
			}));
		});
		self.server.mock(|when, then| {
			when.method(POST).path("/repos/acme/cohorts/git/trees");
			then.status(201).json_body(json!({ "sha": "release-tree" }));
		});
		// No checks ran, so `latest_green` falls back to the checked-out commit.
		self.server.mock(|when, then| {
			when.method(POST).path("/graphql");
			then.status(200)
				.json_body(json!({ "data": { "repository": {} } }));
		});
	}

	fn clone_into(&self, name: &str) -> PathBuf {
		git(
			self.directory.path(),
			&["clone", "--quiet", "origin.git", name],
		);
		let clone = self.directory.path().join(name);
		// The CLI commits in these clones, and CI has no global git identity.
		git(&clone, &["config", "user.name", "Test User"]);
		git(&clone, &["config", "user.email", "test@example.com"]);

		clone
	}

	/// Clone `main` into a new directory, as every CI job does.
	fn checkout(&self) -> PathBuf {
		let entries = std::fs::read_dir(self.directory.path())
			.unwrap_or_else(|error| panic!("read dir: {error}"));

		self.clone_into(&format!("checkout-{}", entries.count()))
	}

	fn run(&self, root: &Path, args: &[&str]) -> Output {
		isolated_command(get_cargo_bin("monochange"), root)
			.env("NO_COLOR", "1")
			.env("MONOCHANGE_NO_PROGRESS", "1")
			.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
			.env("GITHUB_API_URL", self.server.base_url())
			.env("GITHUB_TOKEN", "workflow-token")
			.env("GITHUB_REPOSITORY", "acme/cohorts")
			.env("MONOCHANGE_HOSTED_URL", self.server.base_url())
			.env("MONOCHANGE_TOKEN", "hosted-token")
			.env("MONOCHANGE_RELEASE_BACKEND", self.release_backend)
			.env_remove("ACTIONS_ID_TOKEN_REQUEST_URL")
			.env_remove("GH_TOKEN")
			.env_remove("GITHUB_ACTIONS")
			.env_remove("RUST_LOG")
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

	/// Release `cohort` from a new checkout of `main`, and return that checkout.
	fn release(&self, cohort: &str) -> PathBuf {
		let root = self.checkout();
		self.run_ok(&root, &["run", "release", "--cohort", cohort]);

		root
	}

	/// Merge the open cut into `base`, tag it, and push the tags, without
	/// syncing anything back to `main`. Return the checkout of `base`.
	fn publish_cut(&self, number: usize, base: &str, head: &str) -> PathBuf {
		let root = self.checkout();
		git(&root, &["checkout", "--quiet", base]);
		git(
			&root,
			&["merge", "--quiet", "--ff-only", &format!("origin/{head}")],
		);
		git(&root, &["push", "--quiet", "origin", base]);
		lock(&self.pulls)[number - 1]["state"] = "closed".into();
		self.run_ok(&root, &["step", "verify-release-branch", "--from", "HEAD"]);
		self.run_ok(&root, &["step", "tag-release", "--from", "HEAD"]);

		root
	}

	/// Every branch of `origin` with its commit subject.
	fn branches(&self) -> Vec<String> {
		git(
			&self.remote(),
			&[
				"for-each-ref",
				"--format=%(refname:short) %(subject)",
				"refs/heads",
			],
		)
		.lines()
		.map(ToString::to_string)
		.collect()
	}

	/// The commit of every branch of `origin`.
	fn branch_tips(&self) -> String {
		git(&self.remote(), &["for-each-ref", "refs/heads"])
	}

	/// Every pull request without its body.
	fn pull_requests(&self) -> Vec<Value> {
		lock(&self.pulls)
			.iter()
			.map(|pull| {
				json!({
					"number": pull["number"],
					"state": pull["state"],
					"title": pull["title"],
					"head": pull["head"],
					"base": pull["base"],
				})
			})
			.collect()
	}
}

fn pull_index(path: &str) -> usize {
	path.rsplit('/')
		.next()
		.and_then(|number| number.parse::<usize>().ok())
		.unwrap_or_else(|| panic!("pull request number in {path}"))
		- 1
}

fn commit_and_push(root: &Path, subject: &str) {
	git(root, &["add", "--all"]);
	git(root, &["commit", "--quiet", "-m", subject]);
	git(root, &["push", "--quiet", "origin", "HEAD:main"]);
}

/// Keep the parts of a dry-run release that identify what one cohort releases.
fn plan(repository: &Repository, root: &Path, cohort: &str) -> Value {
	let release = repository.run_json(
		root,
		&[
			"run",
			"release",
			"--cohort",
			cohort,
			"--dry-run",
			"--format",
			"json",
		],
	);
	let manifest = &release["manifest"];
	let request = &release["release_request"];
	let tags = manifest["release_targets"]
		.as_array()
		.into_iter()
		.flatten()
		.map(|target| target["tag_name"].clone())
		.collect::<Vec<_>>();

	json!({
		"tags": tags,
		"changed_files": manifest["changed_files"],
		"release_request": {
			"title": request["title"],
			"head": request["head_branch"],
			"base": request["base_branch"],
			"labels": request["labels"],
		},
	})
}

#[test]
fn validate_and_list_accept_cut_and_rolling_cohorts_together() {
	let repository = Repository::new(&[]);
	let root = repository.checkout();

	repository.run_ok(&root, &["step", "validate"]);
	assert_json_snapshot!(repository.run_json(&root, &["cohorts", "list", "--format", "json"]));
}

#[rstest]
#[case::cut_packages("backend")]
#[case::cut_group("client")]
#[case::rolling("frontend")]
fn a_dry_run_plans_one_cohort(#[case] cohort: &str) {
	let repository = Repository::new(&[]);
	let root = repository.checkout();
	let branches = repository.branch_tips();

	assert_json_snapshot!(
		format!("dry_run_plan_{cohort}"),
		plan(&repository, &root, cohort)
	);
	assert_eq!(git(&root, &["status", "--porcelain"]), "");
	assert_eq!(repository.branch_tips(), branches);
}

#[test]
fn an_all_cohorts_dry_run_plans_cut_and_rolling_cohorts() {
	let repository = Repository::new(&[]);
	let root = repository.checkout();

	assert_snapshot!(repository.run_ok(
		&root,
		&["step", "prepare-release", "--cohort", "all", "--dry-run"]
	));
}

#[test]
fn a_cut_writes_only_its_cohorts_branches_record_and_changesets() {
	let repository = Repository::new(&[]);
	let main = git(&repository.remote(), &["rev-parse", "main"]);
	let root = repository.release("backend");

	assert_json_snapshot!(json!({
		"branches": repository.branches(),
		"commit": git(&root, &["show", "--format=", "--name-status", "HEAD"])
			.lines()
			.map(|line| line.replace('\t', " "))
			.collect::<Vec<_>>(),
		"pull_requests": repository.pull_requests(),
	}));

	let remote = repository.remote();
	assert_eq!(git(&remote, &["rev-parse", "main"]), main);
	assert_eq!(
		git(&remote, &["rev-parse", "release/backend/v1.1.0"]),
		main,
		"the cut is frozen at the commit it was prepared from"
	);
}

#[test]
fn every_cohort_keeps_its_own_release_request_when_versions_match() {
	let repository = Repository::new(&[]);

	for cohort in COHORTS {
		repository.release(cohort);
	}

	assert_json_snapshot!(json!({
		"branches": repository.branches(),
		"pull_requests": repository.pull_requests(),
	}));

	// Open cuts stay frozen: another run only rewrites their status banner.
	let tips = repository.branch_tips();

	for cohort in ["backend", "client"] {
		repository.release(cohort);
	}

	assert_eq!(repository.branch_tips(), tips);
	assert_eq!(repository.pull_requests().len(), COHORTS.len());
}

#[test]
fn the_hosted_backend_receives_the_cohorts_cut() {
	let mut repository = Repository::new(&[]);
	repository.release_backend = "hosted";
	let main = git(&repository.remote(), &["rev-parse", "main"]);

	repository.release("client");

	let mut hosted = std::mem::take(&mut *lock(&repository.hosted));
	assert_eq!(hosted.len(), 2);
	let request = hosted.remove(1)["request"].take();
	let commit = hosted.remove(0);
	assert_json_snapshot!(json!({
		"commit": {
			"branch": commit["branch"],
			"base_branch": commit["base_branch"],
			"cut_base_branch": commit["cut_base_branch"],
			"subject": commit["subject"],
		},
		"request": {
			"head_branch": request["head_branch"],
			"base_branch": request["base_branch"],
			"title": request["title"],
			"labels": request["labels"],
		},
	}));
	assert_eq!(commit["base_commit"], main);
	assert_eq!(repository.branches(), ["main initial"]);
}

#[test]
fn refreshing_one_cut_leaves_the_other_cohorts_alone() {
	let repository = Repository::new(&[]);

	for cohort in COHORTS {
		repository.release(cohort);
	}

	let tips = |cohorts: &str| {
		repository
			.branch_tips()
			.lines()
			.filter(|line| line.contains("backend") == (cohorts == "backend"))
			.map(ToString::to_string)
			.collect::<Vec<_>>()
	};
	let root = repository.checkout();
	copy_directory(&fixture_path("backend-follow-up"), &root);
	commit_and_push(&root, "follow up");
	let (backend, others) = (tips("backend"), tips("others"));

	// The cohort comes from the numbered pull request.
	repository.run_ok(
		&root,
		&["run", "release", "--refresh", "--pull-request", "1"],
	);

	assert_ne!(tips("backend"), backend);
	assert_eq!(tips("others"), others);
	assert_eq!(repository.pull_requests().len(), COHORTS.len());
	assert_eq!(
		git(&root, &["log", "-1", "--format=%s"]),
		"chore(release): backend v1.1.0"
	);
}

#[test]
fn a_second_cut_before_the_sync_skips_released_changesets() {
	let repository = Repository::new(&[]);
	let before = repository.checkout();
	let frontend = plan(&repository, &before, "frontend");
	repository.release("backend");
	let published = repository.publish_cut(
		1,
		"release/backend/v1.1.0",
		"monochange/release/backend/v1.1.0",
	);

	// Publishing removes the frozen branch of the released cohort only.
	repository.run_ok(&published, &["step", "publish-release"]);
	assert_eq!(*lock(&repository.deleted_refs), ["release/backend/v1.1.0"]);

	// `main` still holds the released changeset and version.
	let root = repository.checkout();
	let pending = |root: &Path| {
		let list = repository.run_json(root, &["cohorts", "list", "--format", "json"]);
		list["cohorts"][0]["pending_changesets"]["paths"].clone()
	};
	assert!(root.join(".changeset/backend-queue.md").is_file());
	assert_eq!(pending(&root), json!([]));
	assert_eq!(plan(&repository, &root, "frontend"), frontend);

	copy_directory(&fixture_path("backend-follow-up"), &root);
	commit_and_push(&root, "follow up");
	assert_eq!(pending(&root), json!([".changeset/backend-priorities.md"]));
	assert_eq!(plan(&repository, &root, "frontend"), frontend);

	let affected = repository.run_json(
		&root,
		&[
			"cohorts", "affected", "--since", "HEAD~1", "--format", "json",
		],
	);
	assert_eq!(affected["affected"], json!(["backend"]));

	repository.run_ok(&root, &["run", "release", "--cohort", "backend"]);
	assert_json_snapshot!(json!({
		"branches": repository.branches(),
		"pull_requests": repository.pull_requests(),
	}));
	insta::with_settings!({ filters => [(r"\[[0-9a-f]{7}\]\([^)]*\)", "[commit]")] }, {
		assert_snapshot!(
			"second_cut_changelog",
			std::fs::read_to_string(root.join("crates/api/CHANGELOG.md"))
				.unwrap_or_else(|error| panic!("read changelog: {error}"))
		);
	});
	assert_eq!(
		git(&root, &["ls-tree", "--name-only", "HEAD", ".changeset/"]),
		".changeset/client-retries.md\n.changeset/frontend-dark-mode.md"
	);
}

/// `api` needs `sdk-core`, which the `client` cohort releases.
#[test]
fn a_published_cut_is_not_an_unreleased_upstream() {
	let repository = Repository::new(&["sdk-consumer"]);
	let request_body = || {
		let release = repository.run_json(
			&repository.checkout(),
			&[
				"run",
				"release",
				"--cohort",
				"backend",
				"--dry-run",
				"--format",
				"json",
			],
		);

		release["release_request"]["body"].to_string()
	};
	assert!(request_body().contains("unreleased changes in upstream cohorts"));

	repository.release("client");
	repository.publish_cut(
		1,
		"release/client/v1.1.0",
		"monochange/release/client/v1.1.0",
	);

	let body = request_body();
	assert!(
		!body.contains("unreleased changes in upstream cohorts"),
		"{body}"
	);
	assert!(
		body.contains("Updated `sdk-core` to 1.1.0"),
		"the handoff of the published cut is planned before the sync: {body}"
	);
}

#[rstest]
#[case::cut_from_the_head("client", "monochange/release/backend/v1.1.0")]
#[case::cut_from_the_frozen_base("client", "release/backend/v1.1.0")]
#[case::rolling_from_the_head("frontend", "monochange/release/backend/v1.1.0")]
fn a_cohort_is_not_released_from_another_cohorts_cut(#[case] cohort: &str, #[case] branch: &str) {
	let repository = Repository::new(&[]);
	repository.release("backend");
	let tips = repository.branch_tips();
	let root = repository.checkout();
	git(&root, &["checkout", "--quiet", branch]);
	let head = git(&root, &["rev-parse", "HEAD"]);

	let error = repository.run_err(&root, &["run", "release", "--cohort", cohort]);

	assert!(
		error.contains(&format!(
			"cannot release cohort `{cohort}` from `{branch}`, the release branch of cohort `backend`; check out `main` first"
		)),
		"{error}"
	);
	assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
	assert_eq!(repository.branch_tips(), tips);
}

#[test]
fn a_cut_cohort_without_changes_leaves_release_requests_alone() {
	let repository = Repository::new(&[]);
	repository.release("backend");
	let root = repository.publish_cut(
		1,
		"release/backend/v1.1.0",
		"monochange/release/backend/v1.1.0",
	);
	git(&root, &["checkout", "--quiet", "main"]);

	for dry_run in [true, false] {
		let mut args = vec!["run", "release", "--cohort", "backend"];
		args.extend(dry_run.then_some("--dry-run"));
		let output = repository.run_ok(&root, &args);
		assert!(
			output.contains(
				"skipped OpenReleaseRequest: cohort `backend` has nothing to release, and frozen cuts are not closed automatically"
			),
			"{output}"
		);
	}

	assert_eq!(repository.pull_requests().len(), 1);
}

#[test]
fn the_default_cohort_can_cut_while_a_named_cohort_rolls() {
	let repository = Repository::new(&["default-cut"]);

	for cohort in ["default", "client", "frontend"] {
		repository.release(cohort);
	}

	assert_json_snapshot!(json!({
		"branches": repository.branches(),
		"pull_requests": repository.pull_requests(),
	}));

	let root = repository.checkout();
	git(&root, &["checkout", "--quiet", "monochange/release/v1.1.0"]);
	let error = repository.run_err(&root, &["run", "release", "--cohort", "frontend"]);
	assert!(
		error.contains("the release branch of cohort `default`"),
		"{error}"
	);
}
