//! End-to-end tests for release cohorts that freeze releases with
//! `strategy = "cut"` next to cohorts that keep a rolling release request.
//!
//! GitHub requests go to a local mock server and branches are pushed to a bare
//! repository in a temporary directory.

use std::collections::BTreeSet;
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
	/// Merge this `(base, head)` cut when the hosted app commits a release.
	merge_on_hosted_commit: Arc<Mutex<Option<(&'static str, &'static str)>>>,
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
			merge_on_hosted_commit: Arc::default(),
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

				json_response(&json!({
					"number": number,
					"node_id": format!("PR_{number}"),
					"html_url": format!("https://github.com/acme/cohorts/pull/{number}"),
				}))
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

				json_response(&json!({
					"number": number,
					"node_id": format!("PR_{number}"),
					"html_url": format!("https://github.com/acme/cohorts/pull/{number}"),
				}))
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
				json!({
					"number": 7,
					"operation": "created",
					"url": "https://github.com/acme/cohorts/pull/7",
				}),
			),
		] {
			let hosted = Arc::clone(&self.hosted);
			let merge = Arc::clone(&self.merge_on_hosted_commit);
			let merge_remote = remote.to_path_buf();
			self.server.mock(|when, then| {
				when.method(POST).path(path);
				then.respond_with(move |request| {
					lock(&hosted).push(parse_body(request));

					if let Some((base, head)) = lock(&merge).take() {
						fast_forward(&merge_remote, base, head);
					}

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
			then.status(200).json_body(json!({
				"data": {
					"repository": {},
					"enablePullRequestAutoMerge": { "pullRequest": { "number": 1 } },
				},
			}));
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
		self.command(root, args)
			.output()
			.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
	}

	fn command(&self, root: &Path, args: &[&str]) -> Command {
		let mut command = isolated_command(get_cargo_bin("monochange"), root);
		command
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
			.args(args);

		command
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

	/// Merge the open cut into `base` without tagging it. Return the checkout of
	/// `base`.
	fn merge_cut(&self, number: usize, base: &str, head: &str) -> PathBuf {
		let root = self.checkout();
		git(&root, &["checkout", "--quiet", base]);
		git(
			&root,
			&["merge", "--quiet", "--ff-only", &format!("origin/{head}")],
		);
		git(&root, &["push", "--quiet", "origin", base]);
		lock(&self.pulls)[number - 1]["state"] = "closed".into();

		root
	}

	/// Merge the open cut into `base`, tag it, and push the tags, without
	/// syncing anything back to `main`. Return the checkout of `base`.
	fn publish_cut(&self, number: usize, base: &str, head: &str) -> PathBuf {
		let root = self.merge_cut(number, base, head);
		self.run_ok(&root, &["step", "verify-release-branch", "--from", "HEAD"]);
		self.run_ok(&root, &["step", "tag-release", "--from", "HEAD"]);

		root
	}

	/// Squash the open pull request `number` onto `main`, as the merge queue does,
	/// and return the checkout of `main`.
	fn squash_into_main(&self, number: usize) -> PathBuf {
		let root = self.checkout();
		let (head, title) = {
			let pull = &mut lock(&self.pulls)[number - 1];
			pull["state"] = "closed".into();

			(pull["head"].clone(), pull["title"].clone())
		};
		let head = format!("origin/{}", head.as_str().unwrap_or_default());
		git(&root, &["merge", "--quiet", "--squash", &head]);
		commit_and_push(&root, title.as_str().unwrap_or_default());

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

/// Fast-forward `base` to `head` in the bare repository `remote`.
fn fast_forward(remote: &Path, base: &str, head: &str) {
	git(
		remote,
		&[
			"update-ref",
			&format!("refs/heads/{base}"),
			&format!("refs/heads/{head}"),
		],
	);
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

/// The fields of a JSON report that identify the pull request.
fn pull_request_link(report: &Value) -> Value {
	let mut request = report["release_request"].clone();

	if let Value::Object(fields) = &mut request {
		fields.retain(|name, _| matches!(name.as_str(), "number" | "url" | "head_branch"));
	}

	json!({ "release_request": request, "result": report["release_request_result"] })
}

/// The first run opens the pull request, and the second one, from another
/// checkout, updates it.
#[rstest]
fn json_output_links_the_release_request(
	#[values("backend", "frontend")] cohort: &str,
	#[values("local", "hosted")] backend: &'static str,
) {
	let mut repository = Repository::new(&[]);
	repository.release_backend = backend;
	let args = ["run", "release", "--cohort", cohort, "--format", "json"];
	let preview = repository.run_json(
		&repository.checkout(),
		&[&args[..], &["--dry-run"]].concat(),
	);
	let opened = repository.run_json(&repository.checkout(), &args);
	let updated = repository.run_json(&repository.checkout(), &args);

	assert_json_snapshot!(
		format!("linked_release_request_{cohort}_{backend}"),
		json!({
			"preview": pull_request_link(&preview),
			"opened": pull_request_link(&opened),
			"updated": pull_request_link(&updated),
		})
	);
}

#[test]
fn a_refreshed_cut_links_its_pull_request() {
	let repository = Repository::new(&[]);
	repository.release("client");
	repository.release("backend");
	let root = repository.checkout();
	copy_directory(&fixture_path("backend-follow-up"), &root);
	commit_and_push(&root, "follow up");
	let args = ["run", "release", "--refresh", "--pull-request", "2"];
	let report = repository.run_json(&root, &[&args[..], &["--format", "json"]].concat());

	assert_json_snapshot!(pull_request_link(&report));
}

/// The processes that the `release-pr` action starts, and a later banner update.
#[rstest]
#[case::without_cohorts("default", &WITHOUT_COHORTS)]
#[case::cohort("backend", &BACKEND_COHORT)]
fn separate_steps_link_the_release_request(#[case] name: &str, #[case] case: &CutCase) {
	let repository = Repository::new(case.overlays);
	let root = repository.checkout();
	repository.run_ok(&root, &case.step_args("prepare-release", &[]));
	repository.run_ok(&root, &case.step_args("commit-release", &[]));
	let opened = repository.run_json(&root, &case.step_args("open-release-request", &[]));
	let mut banner = repository.run_json(
		&repository.checkout(),
		&case.step_args("open-release-request", &["--banner-only"]),
	);
	redact_multiline(&mut banner);
	banner["active_cut_pr"]["head_sha"] = "[release commit]".into();

	assert_json_snapshot!(
		format!("separate_steps_link_{name}"),
		json!({ "opened": pull_request_link(&opened), "banner_only": banner })
	);
}

fn redact_multiline(value: &mut Value) {
	match value {
		Value::String(text) if text.contains('\n') => *text = "[multiline text]".to_string(),
		Value::Array(items) => items.iter_mut().for_each(redact_multiline),
		Value::Object(fields) => fields.values_mut().for_each(redact_multiline),
		_ => {}
	}
}

#[rstest]
#[case::cut_cohort("cut_cohort", &[], &["--cohort", "backend"])]
#[case::rolling_cohort("rolling_cohort", &[], &["--cohort", "frontend"])]
#[case::without_cohorts("without_cohorts", WITHOUT_COHORTS.overlays, &[])]
fn a_banner_update_without_an_open_cut_prints_json(
	#[case] name: &str,
	#[case] overlays: &[&str],
	#[case] cohort: &[&str],
	#[values(&[], &["--dry-run"])] dry_run: &[&str],
) {
	let repository = Repository::new(overlays);
	let root = repository.checkout();
	let args = [&["step", "open-release-request", "--banner-only"], cohort].concat();

	assert_snapshot!(
		format!("banner_without_cut_{name}_text"),
		repository.run_ok(&root, &args)
	);

	let mut report =
		repository.run_json(&root, &[&args[..], &["--format", "json"], dry_run].concat());

	assert_eq!(report["dry_run"], json!(!dry_run.is_empty()));
	report["dry_run"] = "[dry run]".into();
	assert_json_snapshot!(format!("banner_without_cut_{name}"), report);
	assert!(repository.pull_requests().is_empty());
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
		!body.contains("Updated `sdk-core` to 1.1.0"),
		"the release leaves out the version that `main` does not have yet: {body}"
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

/// The dependencies that make `client` hand its releases to the other cohorts:
/// `api` needs `sdk-core`, and `web` needs `sdk-js`.
const CLIENT_CONSUMERS: [&str; 2] = ["sdk-consumer", "web-consumer"];

/// Replace the hash of every commit in `root`, because they change on every run.
fn redact_commits(root: &Path, text: &str) -> String {
	git(root, &["log", "--all", "--format=%H"])
		.lines()
		.fold(text.to_string(), |text, commit| {
			text.replace(commit, "[commit]")
				.replace(&commit[..7], "[commit]")
		})
}

/// The files that `git` tracks at `revision` and `keep` selects, each under a
/// header with its path.
fn render_files(root: &Path, revision: &str, keep: impl Fn(&str) -> bool) -> String {
	git(root, &["ls-tree", "-r", "--name-only", revision])
		.lines()
		.filter(|path| keep(path))
		.map(|path| {
			let contents = git(root, &["show", &format!("{revision}:{path}")]);

			format!("=== {path} ===\n{}\n", redact_commits(root, &contents))
		})
		.collect::<Vec<_>>()
		.join("\n")
}

/// Every release record on `main`: which changesets it released, which files it
/// removed, and what it handed off. A cut also removes the files that an earlier
/// cut of its cohort released.
fn ledger(root: &Path) -> Vec<Value> {
	let mut records = git(root, &["ls-tree", "-r", "--name-only", "HEAD"])
		.lines()
		.filter(|path| path.ends_with("/release.json"))
		.map(|path| {
			let text = git(root, &["show", &format!("HEAD:{path}")]);
			let record: Value =
				serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"));
			let tags = record["release_targets"]
				.as_array()
				.into_iter()
				.flatten()
				.map(|target| target["tag_name"].clone())
				.collect::<Vec<_>>();

			json!({
				"cohort": record["cohort"],
				"tags": tags,
				"released_changesets": record["changesets"]
					.as_array()
					.into_iter()
					.flatten()
					.map(|changeset| changeset["path"].clone())
					.collect::<Vec<_>>(),
				"deleted_changesets": record["deleted_changesets"],
				"handoff_changesets": record["handoff_changesets"],
				"synced": record["synced_from_commit"].is_string(),
			})
		})
		.collect::<Vec<_>>();
	records.sort_by_key(|record| record["tags"].to_string());

	records
}

/// Every changeset that a commit of the repository ever added, on any branch.
fn all_changesets(root: &Path) -> Vec<String> {
	let added = git(
		root,
		&[
			"log",
			"--all",
			"--diff-filter=A",
			"--no-renames",
			"--format=",
			"--name-only",
			"--",
			".changeset",
		],
	);

	added
		.lines()
		.map(ToString::to_string)
		.collect::<BTreeSet<_>>()
		.into_iter()
		.collect()
}

/// The changesets of every record in `ledger`, sorted. One that was released
/// twice is listed twice.
fn released_changesets(ledger: &[Value]) -> Vec<String> {
	let mut released = ledger
		.iter()
		.flat_map(|record| {
			record["released_changesets"]
				.as_array()
				.into_iter()
				.flatten()
		})
		.filter_map(Value::as_str)
		.map(ToString::to_string)
		.collect::<Vec<_>>();
	released.sort();

	released
}

/// The pending changesets of each cohort in `cohorts list`.
fn listed_changesets(repository: &Repository, root: &Path) -> Vec<Value> {
	let list = repository.run_json(root, &["cohorts", "list", "--format", "json"]);

	list["cohorts"]
		.as_array()
		.into_iter()
		.flatten()
		.map(|cohort| json!([cohort["id"], cohort["pending_changesets"]["paths"]]))
		.collect()
}

/// Whether `cohort` has anything to release from `root`.
fn has_pending_changes(repository: &Repository, root: &Path, cohort: &str) -> bool {
	let output = repository.run(
		root,
		&[
			"step",
			"prepare-release",
			"--cohort",
			cohort,
			"--dry-run",
			"--format",
			"json",
		],
	);
	let error = String::from_utf8_lossy(&output.stderr);
	let nothing = format!("no releaseable packages were found for cohort `{cohort}`");
	assert_ne!(output.status.success(), error.contains(&nothing), "{error}");

	output.status.success()
}

/// Two cohorts cut and publish, one of them twice, and a rolling cohort releases,
/// all before one sync request returns the cuts and their handoffs to `main`.
#[test]
fn every_change_is_released_once_across_cuts_handoffs_and_one_sync() {
	let repository = Repository::new(&CLIENT_CONSUMERS);

	// Both cuts are open at the same time, and `client` hands off to `api` and `web`.
	repository.release("backend");
	repository.release("client");
	for (number, cohort) in [(1, "backend"), (2, "client")] {
		let published = repository.publish_cut(
			number,
			&format!("release/{cohort}/v1.1.0"),
			&format!("monochange/release/{cohort}/v1.1.0"),
		);
		repository.run_ok(&published, &["step", "publish-release"]);
	}

	// A second `backend` cut releases a new change without the handoff that only
	// exists in the `client` cut.
	let root = repository.checkout();
	copy_directory(&fixture_path("backend-follow-up"), &root);
	commit_and_push(&root, "follow up");
	repository.release("backend");
	repository.publish_cut(
		3,
		"release/backend/v1.2.0",
		"monochange/release/backend/v1.2.0",
	);

	// The rolling cohort releases straight from `main`, also without its handoff.
	repository.release("frontend");
	let root = repository.squash_into_main(4);
	repository.run_ok(&root, &["step", "tag-release", "--from", "HEAD"]);
	assert_eq!(
		git(&root, &["ls-tree", "--name-only", "HEAD", ".changeset/"]),
		".changeset/backend-priorities.md\n.changeset/backend-queue.md\n.changeset/client-retries.md",
		"`main` still holds what the cuts released"
	);

	for cohort in COHORTS {
		assert!(
			!has_pending_changes(&repository, &repository.checkout(), cohort),
			"{cohort} releases again before the sync"
		);
	}

	// One request brings the three cuts back.
	let root = repository.checkout();
	repository.run_ok(&root, &["step", "open-sync-request"]);
	assert_json_snapshot!("full_loop_pull_requests", repository.pull_requests());
	assert_snapshot!(
		"full_loop_sync_body",
		redact_commits(
			&root,
			lock(&repository.pulls)[4]["body"]
				.as_str()
				.unwrap_or_default()
		)
	);
	repository.squash_into_main(5);

	// `main` holds every version and both handoffs, and only those are pending.
	let root = repository.checkout();
	assert_json_snapshot!("full_loop_ledger", ledger(&root));
	assert_snapshot!(
		"full_loop_main",
		render_files(&root, "HEAD", |path| {
			path.starts_with(".changeset/")
				|| path.ends_with("Cargo.toml")
				|| path.ends_with("package.json")
				|| path.contains("CHANGELOG")
		})
	);

	for (cohort, pending) in [("backend", true), ("client", false), ("frontend", true)] {
		assert_eq!(
			has_pending_changes(&repository, &repository.checkout(), cohort),
			pending,
			"{cohort}"
		);
	}

	// Nothing is left to sync.
	let sync = repository.run_json(&root, &["step", "sync-release", "--format", "json"]);
	assert_eq!(sync["status"], "up_to_date");
	assert_eq!(git(&root, &["status", "--porcelain"]), "");

	// The next change continues from the synced versions, with the handoff.
	copy_directory(&fixture_path("backend-later"), &root);
	commit_and_push(&root, "later");
	assert_json_snapshot!(
		"full_loop_next_cut",
		plan(&repository, &repository.checkout(), "backend")
	);
}

/// `api` requires the version of `worker` that an earlier cut published.
#[test]
fn a_refreshed_cut_keeps_the_versions_that_are_not_synced() {
	let repository = Repository::new(&["worker-consumer"]);
	repository.release("backend");
	publish(&repository, 1);
	let root = repository.checkout();
	copy_directory(&fixture_path("backend-later"), &root);
	commit_and_push(&root, "later");
	let manifests = |root: &Path| {
		render_files(root, "HEAD", |path| {
			path.starts_with("crates/") && path.ends_with("Cargo.toml")
		})
	};

	let opened = repository.release("backend");
	assert_cargo_resolves(&opened);
	assert_snapshot!("unsynced_versions", manifests(&opened));

	// `main` moves, and a maintainer cuts again.
	copy_directory(&fixture_path("moved-main"), &root);
	commit_and_push(&root, "docs");
	let refreshed = repository.checkout();
	repository.run_ok(
		&refreshed,
		&["run", "release", "--refresh", "--pull-request", "2"],
	);
	assert_eq!(
		git(&refreshed, &["rev-parse", "HEAD~1"]),
		git(&root, &["rev-parse", "HEAD"])
	);
	assert_cargo_resolves(&refreshed);
	assert_eq!(manifests(&refreshed), manifests(&opened));

	// The request only announces the release of `api`.
	let body = lock(&repository.pulls)[1]["body"].to_string();
	assert!(body.contains("- package `api` -> `api/v1.2.0`"), "{body}");
	assert!(!body.contains("package `worker`"), "{body}");
	assert!(!body.contains("### worker"), "{body}");
}

/// Publish the open cut in pull request `number`.
fn publish(repository: &Repository, number: usize) {
	let [base, head] = {
		let pull = &lock(&repository.pulls)[number - 1];

		["base", "head"].map(|branch| pull[branch].as_str().unwrap_or_default().to_string())
	};

	repository.publish_cut(number, &base, &head);
}

/// Release `client` as a cut in pull request `number`, and publish it.
fn publish_client(repository: &Repository, number: usize) {
	repository.release("client");
	publish(repository, number);
}

/// Bring every published cut back to `main` in pull request `number`.
fn sync(repository: &Repository, number: usize) {
	repository.run_ok(&repository.checkout(), &["step", "open-sync-request"]);
	repository.squash_into_main(number);
}

/// Assert that Cargo accepts the constraints and versions checked out in `root`.
fn assert_cargo_resolves(root: &Path) {
	let output = isolated_command("cargo", root)
		.args(["metadata", "--offline", "--format-version", "1"])
		.output()
		.unwrap_or_else(|error| panic!("run cargo metadata: {error}"));

	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
}

/// A cut of one workspace shape: its fixture overlays, `--cohort` arguments, and
/// branches.
struct CutCase {
	overlays: &'static [&'static str],
	cohort: &'static [&'static str],
	base: &'static str,
	head: &'static str,
}

const WITHOUT_COHORTS: CutCase = CutCase {
	overlays: &["without-cohorts"],
	cohort: &[],
	base: "release/v1.1.0",
	head: "monochange/release/v1.1.0",
};

const BACKEND_COHORT: CutCase = CutCase {
	overlays: &[],
	cohort: &["--cohort", "backend"],
	base: "release/backend/v1.1.0",
	head: "monochange/release/backend/v1.1.0",
};

impl CutCase {
	/// Cut a release from `main`.
	fn cut(&self) -> Repository {
		let repository = Repository::new(self.overlays);
		repository.run_ok(&repository.checkout(), &self.release_args(&[]));

		repository
	}

	/// Cut a release and merge its pull request, but do not tag it. Return the
	/// release commit.
	fn merged(&self) -> (Repository, String) {
		let repository = self.cut();
		let root = repository.merge_cut(1, self.base, self.head);
		let commit = git(&root, &["rev-parse", "HEAD"]);

		(repository, commit)
	}

	fn release_args<'a>(&self, extra: &[&'a str]) -> Vec<&'a str> {
		let mut args = vec!["run", "release"];
		args.extend(self.cohort);
		args.extend(extra);

		args
	}
}

/// Push the changesets of `fixture` to `main`.
fn move_main(repository: &Repository, fixture: &str) {
	let root = repository.checkout();
	copy_directory(&fixture_path(fixture), &root);
	commit_and_push(&root, fixture);
}

#[rstest]
#[case::same_main(None)]
#[case::same_version(Some("backend-follow-up"))]
#[case::other_version(Some("backend-breaking"))]
fn a_scheduled_run_leaves_a_merged_untagged_cut_alone(
	#[values(&WITHOUT_COHORTS, &BACKEND_COHORT)] case: &CutCase,
	#[case] newer_changesets: Option<&str>,
) {
	let (repository, commit) = case.merged();

	if let Some(fixture) = newer_changesets {
		move_main(&repository, fixture);
	}

	let tips = repository.branch_tips();
	let root = repository.checkout();
	let main = git(&root, &["rev-parse", "HEAD"]);

	repository.run_ok(&root, &case.release_args(&[]));

	assert_eq!(
		git(&repository.remote(), &["rev-parse", case.base]),
		commit,
		"the merged release commit must stay on its frozen base branch"
	);
	assert_eq!(repository.branch_tips(), tips);
	assert_eq!(
		repository.pull_requests().len(),
		1,
		"no second pull request"
	);
	assert_eq!(git(&root, &["rev-parse", "HEAD"]), main);
	assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

#[rstest]
#[case::without_cohorts("without_cohorts", &WITHOUT_COHORTS)]
#[case::cohort("cohort", &BACKEND_COHORT)]
fn a_skipped_run_names_the_merged_cut_and_the_next_command(
	#[case] name: &str,
	#[case] case: &CutCase,
) {
	let (repository, commit) = case.merged();
	let root = repository.checkout();
	let redact = |text: &str| text.replace(&commit, "[release commit]");

	let output = repository.run(&root, &case.release_args(&[]));
	assert!(output.status.success());
	assert_snapshot!(
		format!("untagged_cut_text_{name}"),
		redact(&String::from_utf8_lossy(&output.stdout))
	);
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(stderr.contains("is merged but not tagged"), "{stderr}");

	for extra in [
		&["--format", "json"][..],
		&["--format", "json", "--dry-run"],
	] {
		let json = repository.run_json(&root, &case.release_args(extra));
		assert_eq!(json["untagged_cut"]["commit"], commit);
		assert_eq!(json["release_request"], Value::Null);
		assert_json_snapshot!(
			format!("untagged_cut_json_{name}"),
			serde_json::from_str::<Value>(&redact(&json["untagged_cut"].to_string()))
				.unwrap_or_else(|error| panic!("json: {error}"))
		);
	}

	// The suggested command is all that blocks the next cut.
	let release = repository.checkout();
	git(&release, &["checkout", "--quiet", case.base]);
	let command = format!("step tag-release --from {commit}");
	repository.run_ok(&release, &command.split(' ').collect::<Vec<_>>());
	move_main(&repository, "backend-follow-up");
	repository.run_ok(&repository.checkout(), &case.release_args(&[]));

	assert_eq!(
		git(&repository.remote(), &["rev-parse", case.base]),
		commit,
		"the tagged release stays on its branch"
	);
	assert_eq!(
		repository.pull_requests()[1]["base"],
		case.base.replace("v1.1.0", "v1.2.0")
	);
}

#[rstest]
#[case::refresh(&["--refresh"])]
#[case::numbered_refresh(&["--refresh", "--pull-request", "1"])]
#[case::from(&["--from", "HEAD"])]
fn an_explicit_run_fails_on_a_merged_untagged_cut(
	#[values(("without_cohorts", &WITHOUT_COHORTS), ("cohort", &BACKEND_COHORT))] workspace: (
		&str,
		&CutCase,
	),
	#[case] extra: &[&str],
) {
	let (name, case) = workspace;
	let (repository, commit) = case.merged();
	move_main(&repository, "backend-follow-up");
	let tips = repository.branch_tips();
	let is_numbered = extra.contains(&"--pull-request");

	// GitHub can report the pull request as open for a moment after the merge.
	if is_numbered {
		lock(&repository.pulls)[0]["state"] = "open".into();
	}

	let args = if is_numbered {
		[&["run", "release"], extra].concat()
	} else if extra.contains(&"--from") {
		let mut args = vec!["step", "prepare-release"];
		args.extend(case.cohort);
		args.extend(extra);
		args
	} else {
		case.release_args(extra)
	};
	let error = repository.run_err(&repository.checkout(), &args);

	let message = error
		.lines()
		.find(|line| line.contains("is merged but not tagged"))
		.unwrap_or_else(|| panic!("{error}"));
	assert_snapshot!(
		format!("untagged_cut_error_{name}"),
		message.replace(&commit, "[release commit]")
	);
	assert_eq!(repository.branch_tips(), tips);
	assert_eq!(repository.pull_requests().len(), 1);
}

impl CutCase {
	/// The arguments of one release step in its own process.
	fn step_args<'a>(&self, step: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
		let mut args = vec!["step", step, "--format", "json"];
		args.extend(self.cohort);
		args.extend(extra);

		args
	}
}

/// The processes that the `release-pr` action starts, in this order.
const ACTION_STEPS: [(&str, &[&str]); 4] = [
	("open-release-request", &["--dry-run"]),
	("prepare-release", &[]),
	("commit-release", &[]),
	("open-release-request", &[]),
];

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn separate_steps_skip_a_merged_untagged_cut(
	#[case] case: &CutCase,
	#[values("local", "hosted")] backend: &'static str,
) {
	let (mut repository, commit) = case.merged();
	repository.release_backend = backend;
	move_main(&repository, "backend-follow-up");
	let tips = repository.branch_tips();
	let root = repository.checkout();
	let main = git(&root, &["rev-parse", "HEAD"]);

	let results = ACTION_STEPS.map(|(step, extra)| {
		let output = repository.run(&root, &case.step_args(step, extra));
		let stderr = String::from_utf8_lossy(&output.stderr);
		let json = serde_json::from_slice::<Value>(&output.stdout).unwrap_or_default();

		json!({
			"step": [step, extra],
			"error": stderr.lines().find(|line| line.starts_with("error")),
			"warned": stderr.contains("is merged but not tagged"),
			"untagged_commit": json["untagged_cut"]["commit"],
			"active_cut_pr": json["active_cut_pr"],
			"release_request": json["release_request"],
		})
	});
	let skipped = ACTION_STEPS.map(|(step, extra)| {
		json!({
			"step": [step, extra],
			"error": null,
			"warned": true,
			"untagged_commit": commit,
			"active_cut_pr": null,
			"release_request": null,
		})
	});

	assert_eq!(json!(results), json!(skipped));
	assert_eq!(repository.branch_tips(), tips);
	assert_eq!(repository.pull_requests().len(), 1);
	assert!(lock(&repository.hosted).is_empty());
	assert_eq!(git(&root, &["rev-parse", "HEAD"]), main);
	assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

/// The `error[...]` line of a failed step.
fn error_line(error: &str) -> &str {
	error
		.lines()
		.find(|line| line.starts_with("error"))
		.unwrap_or_else(|| panic!("{error}"))
}

#[rstest]
#[case::refresh(&["--refresh"])]
#[case::numbered_refresh(&["--refresh", "--pull-request", "1"])]
#[case::from(&["--from", "HEAD"])]
fn an_explicit_separate_step_fails_on_a_merged_untagged_cut(
	#[values(("without_cohorts", &WITHOUT_COHORTS), ("cohort", &BACKEND_COHORT))] workspace: (
		&str,
		&CutCase,
	),
	#[values("commit-release", "open-release-request")] step: &str,
	#[case] extra: &[&str],
) {
	let (name, case) = workspace;
	let (repository, commit) = case.merged();
	let tips = repository.branch_tips();

	// GitHub can report the pull request as open for a moment after the merge.
	if extra.contains(&"--pull-request") {
		lock(&repository.pulls)[0]["state"] = "open".into();
	}

	let error = repository.run_err(&repository.checkout(), &case.step_args(step, extra));

	assert_snapshot!(
		format!("untagged_cut_error_{name}"),
		error_line(&error).replace(&commit, "[release commit]")
	);
	assert_eq!(repository.branch_tips(), tips);
	assert_eq!(repository.pull_requests().len(), 1);
}

/// The `release-pr` action matches on this text.
#[rstest]
#[case::commit("commit-release", "CommitRelease")]
#[case::open("open-release-request", "OpenReleaseRequest")]
fn a_step_without_a_prepared_release_keeps_its_error(
	#[case] step: &str,
	#[case] name: &str,
	#[values(&[], &["--dry-run"])] extra: &[&str],
) {
	let repository = Repository::new(&[]);
	let root = repository.checkout();
	let backend = BACKEND_COHORT.step_args(step, extra);
	let rolling = [&["step", step, "--cohort", "frontend"], extra].concat();
	let expected = format!(
		"error[config.invalid]: `{name}` requires a previous `PrepareRelease` step or a reusable prepared release artifact"
	);

	for args in [&backend, &rolling] {
		assert_eq!(error_line(&repository.run_err(&root, args)), expected);
	}

	git(&root, &["remote", "set-url", "origin", "../missing.git"]);

	for (args, checks_origin) in [(&backend, extra.is_empty()), (&rolling, false)] {
		let error = repository.run_err(&root, args);
		assert_eq!(error_line(&error), expected);
		assert_eq!(
			error.contains("failed to check `origin` for merged release cuts"),
			checks_origin,
			"{error}"
		);
	}

	git(&root, &["remote", "remove", "origin"]);
	assert_eq!(error_line(&repository.run_err(&root, &backend)), expected);
}

/// Prepare a release while its cut is open, and merge the cut afterwards.
fn prepared_before_the_merge(case: &CutCase) -> (Repository, PathBuf) {
	let repository = case.cut();
	let root = repository.checkout();
	repository.run_ok(&root, &case.step_args("prepare-release", &["--refresh"]));
	assert_ne!(git(&root, &["status", "--porcelain"]), "");
	fast_forward(&repository.remote(), case.base, case.head);
	lock(&repository.pulls)[0]["state"] = "closed".into();

	(repository, root)
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn a_release_prepared_before_the_merge_is_not_published(
	#[case] case: &CutCase,
	#[values("local", "hosted")] backend: &'static str,
	#[values(false, true)] refresh: bool,
) {
	let (mut repository, root) = prepared_before_the_merge(case);
	repository.release_backend = backend;
	let tips = repository.branch_tips();
	let extra: &[&str] = if refresh { &["--refresh"] } else { &[] };
	let commit = case.step_args("commit-release", extra);
	let open = case.step_args("open-release-request", extra);

	// The local backend only commits in the checkout, so it does not ask `origin`.
	if backend == "local" {
		let json = repository.run_json(&root, &commit);
		assert_eq!(json["untagged_cut"], Value::Null, "the leftover is used");
	} else if refresh {
		let error = repository.run_err(&root, &commit);
		assert!(error.contains("is merged but not tagged"), "{error}");
	} else {
		assert!(repository.run_json(&root, &commit)["untagged_cut"].is_object());
	}

	if refresh {
		let error = repository.run_err(&root, &open);
		assert!(error.contains("is merged but not tagged"), "{error}");
	} else {
		assert!(repository.run_json(&root, &open)["untagged_cut"].is_object());
	}

	assert_eq!(repository.branch_tips(), tips);
	assert_eq!(repository.pull_requests().len(), 1);
	assert!(lock(&repository.hosted).is_empty());
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn a_skipped_preparation_discards_the_earlier_one(#[case] case: &CutCase) {
	let (repository, root) = prepared_before_the_merge(case);
	let head = git(&root, &["rev-parse", "HEAD"]);

	for step in ["prepare-release", "commit-release", "open-release-request"] {
		let json = repository.run_json(&root, &case.step_args(step, &[]));
		assert!(json["untagged_cut"].is_object(), "{step}: {json}");
	}

	assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn a_prepared_release_needs_no_extra_request(#[case] case: &CutCase) {
	let repository = Repository::new(case.overlays);
	let root = repository.checkout();
	let trace = repository.directory.path().join("git-trace");
	let requests = |step: &str| {
		std::fs::write(&trace, "").unwrap_or_else(|error| panic!("clear trace: {error}"));
		let output = repository
			.command(&root, &case.step_args(step, &[]))
			.env("GIT_TRACE", &trace)
			.output()
			.unwrap_or_else(|error| panic!("run monochange: {error}"));
		let stderr = String::from_utf8_lossy(&output.stderr);
		assert!(output.status.success(), "{step}:\n{stderr}");

		std::fs::read_to_string(&trace)
			.unwrap_or_else(|error| panic!("read trace: {error}"))
			.lines()
			.filter(|line| line.contains("built-in: git ls-remote"))
			.count()
	};

	assert_eq!(requests("prepare-release"), 1);
	assert_eq!(requests("commit-release"), 0);
	assert_eq!(requests("open-release-request"), 1);
	assert_eq!(repository.pull_requests().len(), 1);
}

/// GitHub's merge methods rewrite the release commit, and more commits can follow
/// it. Only the commit that adds the release record can be tagged.
#[rstest]
#[case::merge_commit(&["merge", "--quiet", "--no-ff", "-m", "merge"])]
#[case::squash(&["merge", "--quiet", "--squash"])]
fn every_merge_method_is_noticed(#[case] merge: &[&str]) {
	let case = &BACKEND_COHORT;
	let repository = case.cut();
	let root = repository.checkout();
	git(&root, &["checkout", "--quiet", case.base]);
	let head = format!("origin/{}", case.head);
	git(&root, &[merge, &[head.as_str()]].concat());

	if merge.contains(&"--squash") {
		git(&root, &["commit", "--quiet", "-m", "squash"]);
	}

	let release = git(&root, &["rev-parse", "HEAD"]);
	git(
		&root,
		&["commit", "--quiet", "--allow-empty", "-m", "later"],
	);
	git(&root, &["push", "--quiet", "origin", case.base]);
	lock(&repository.pulls)[0]["state"] = "closed".into();

	let json = repository.run_json(
		&repository.checkout(),
		&case.release_args(&["--format", "json"]),
	);

	assert_eq!(json["untagged_cut"]["commit"], release);
	assert_eq!(repository.pull_requests().len(), 1);
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn an_abandoned_cut_branch_is_reused(#[case] case: &CutCase) {
	let repository = case.cut();
	lock(&repository.pulls)[0]["state"] = "closed".into();
	move_main(&repository, "backend-follow-up");

	repository.run_ok(&repository.checkout(), &case.release_args(&[]));

	let remote = repository.remote();
	assert_eq!(
		git(&remote, &["rev-parse", case.base]),
		git(&remote, &["rev-parse", "main"])
	);
	assert_eq!(
		git(&remote, &["rev-parse", &format!("{}^", case.head)]),
		git(&remote, &["rev-parse", "main"])
	);
	assert_eq!(repository.pull_requests().len(), 2);
}

#[test]
fn another_cohorts_merged_cut_does_not_block_a_cohort() {
	let (repository, commit) = BACKEND_COHORT.merged();

	repository.release("client");

	assert_eq!(
		git(&repository.remote(), &["rev-parse", BACKEND_COHORT.base]),
		commit
	);
	assert_eq!(
		repository.pull_requests()[1]["base"],
		"release/client/v1.1.0"
	);
}

/// A checkout like `fetch-depth: 1`: one commit of `main`, no other branch, and
/// no tags.
fn shallow_checkout(repository: &Repository, name: &str) -> PathBuf {
	let url = format!("file://{}", repository.remote().display());
	git(
		repository.directory.path(),
		&[
			"clone",
			"--quiet",
			"--depth",
			"1",
			"--single-branch",
			"--no-tags",
			&url,
			name,
		],
	);
	let root = repository.directory.path().join(name);
	git(&root, &["config", "user.name", "Test User"]);
	git(&root, &["config", "user.email", "test@example.com"]);

	root
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn a_shallow_checkout_still_notices_merged_cuts(#[case] case: &CutCase) {
	let (repository, commit) = case.merged();
	move_main(&repository, "backend-follow-up");
	let tips = repository.branch_tips();

	let root = shallow_checkout(&repository, "shallow");
	let json = repository.run_json(&root, &case.release_args(&["--format", "json"]));
	assert_eq!(json["untagged_cut"]["commit"], commit);

	// Once the release is tagged, a checkout without the tag would repeat it.
	let release = repository.checkout();
	git(&release, &["checkout", "--quiet", case.base]);
	repository.run_ok(&release, &["step", "tag-release", "--from", "HEAD"]);
	let error = repository.run_err(
		&shallow_checkout(&repository, "shallow-without-tags"),
		&case.release_args(&[]),
	);
	assert!(
		error.contains("exists on `origin` but not in this checkout")
			&& error.contains("git fetch --tags origin"),
		"{error}"
	);

	// The frozen base is deleted once the release is published.
	git(
		&repository.remote(),
		&["update-ref", "-d", &format!("refs/heads/{}", case.base)],
	);
	let error = repository.run_err(
		&shallow_checkout(&repository, "shallow-after-publish"),
		&case.release_args(&[]),
	);
	assert!(
		error.contains("exists on `origin` but not in this checkout"),
		"{error}"
	);
	assert_eq!(
		repository.branch_tips().lines().count(),
		tips.lines().count() - 1
	);
	assert_eq!(repository.pull_requests().len(), 1);
}

#[test]
fn only_cut_cohorts_need_a_readable_origin() {
	let repository = Repository::new(&[]);
	let root = repository.checkout();
	git(&root, &["remote", "set-url", "origin", "../missing.git"]);

	repository.run_ok(
		&root,
		&["run", "release", "--cohort", "backend", "--dry-run"],
	);
	let error = repository.run_err(&root, &["run", "release", "--cohort", "backend"]);
	assert!(
		error.contains("failed to check `origin` for merged release cuts"),
		"{error}"
	);
	assert!(repository.pull_requests().is_empty());

	repository.run_ok(&root, &["step", "prepare-release", "--cohort", "frontend"]);
}

/// The hook runs after git has read the remote branches and before it updates
/// them, which is the last moment for someone to merge the cut.
#[cfg(unix)]
#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn a_cut_merged_during_the_push_is_not_overwritten(#[case] case: &CutCase) {
	use std::os::unix::fs::PermissionsExt;

	let repository = case.cut();
	move_main(&repository, "backend-follow-up");
	let remote = repository.remote();
	let release = git(&remote, &["rev-parse", case.head]);
	let root = repository.checkout();
	let hook = root.join(".git/hooks/pre-push");
	std::fs::write(
		&hook,
		format!(
			"#!/bin/sh\ncat > /dev/null\nunset GIT_DIR\ngit --git-dir='{}' update-ref refs/heads/{} refs/heads/{}\n",
			remote.display(),
			case.base,
			case.head,
		),
	)
	.and_then(|()| std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)))
	.unwrap_or_else(|error| panic!("write hook: {error}"));

	let error = repository.run_err(&root, &case.release_args(&["--refresh"]));

	assert!(error.contains("neither branch was updated"), "{error}");

	for branch in [case.base, case.head] {
		assert_eq!(git(&remote, &["rev-parse", branch]), release);
	}
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn the_hosted_backend_never_receives_a_merged_untagged_cut(#[case] case: &CutCase) {
	let (mut repository, _) = case.merged();
	repository.release_backend = "hosted";
	move_main(&repository, "backend-follow-up");

	repository.run_ok(&repository.checkout(), &case.release_args(&[]));

	assert!(lock(&repository.hosted).is_empty());
}

#[rstest]
#[case::without_cohorts(&WITHOUT_COHORTS)]
#[case::cohort(&BACKEND_COHORT)]
fn a_cut_merged_after_the_hosted_commit_gets_no_second_pull_request(#[case] case: &CutCase) {
	let mut repository = case.cut();
	repository.release_backend = "hosted";
	move_main(&repository, "backend-follow-up");
	*lock(&repository.merge_on_hosted_commit) = Some((case.base, case.head));

	let error = repository.run_err(&repository.checkout(), &case.release_args(&["--refresh"]));

	assert!(error.contains("is merged but not tagged"), "{error}");
	assert_eq!(lock(&repository.hosted).len(), 1, "only the release commit");
}

/// Hosted workflows check out with `persist-credentials: false`, so git has no
/// login for a private repository.
#[test]
fn a_workflow_token_reads_a_private_origin() {
	let repository = Repository::new(&[]);
	let root = repository.checkout();
	let head = git(&root, &["rev-parse", "HEAD"]);
	let path = "/acme/cohorts.git/info/refs";
	let url = repository.server.url("/acme/cohorts.git");
	git(&root, &["remote", "set-url", "origin", &url]);
	let login = repository.server.mock(|when, then| {
		when.method(GET).path(path).header_missing("authorization");
		then.status(401)
			.header("www-authenticate", "Basic realm=\"GitHub\"");
	});
	// `x-access-token:workflow-token`
	let refs = repository.server.mock(|when, then| {
		when.method(GET).path(path).header(
			"authorization",
			"Basic eC1hY2Nlc3MtdG9rZW46d29ya2Zsb3ctdG9rZW4=",
		);
		let line = |text: String| format!("{:04x}{text}", text.len() + 4);
		then.status(200)
			.header(
				"content-type",
				"application/x-git-upload-pack-advertisement",
			)
			.body(format!(
				"{}0000{}0000",
				line("# service=git-upload-pack\n".to_string()),
				line(format!("{head} refs/heads/main\0agent=git/mock\n")),
			));
	});
	let prepare = |actions: Option<&str>| {
		let mut command =
			repository.command(&root, &["step", "prepare-release", "--cohort", "backend"]);
		command.env("GITHUB_SERVER_URL", repository.server.base_url());

		if let Some(actions) = actions {
			command.env("GITHUB_ACTIONS", actions);
		}

		command
			.output()
			.unwrap_or_else(|error| panic!("run monochange: {error}"))
	};

	let output = prepare(None);
	assert!(!output.status.success(), "the token is for workflows only");
	refs.assert_calls(0);

	let output = prepare(Some("true"));
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(output.status.success(), "{stderr}");
	assert!(login.calls() > 0);
	refs.assert_calls(1);
}

/// What `api` requires of `sdk-core`, and the version of `sdk-core` beside it.
fn sdk_versions(root: &Path) -> [String; 2] {
	let version = |path: &str| {
		let manifest = std::fs::read_to_string(root.join(path))
			.unwrap_or_else(|error| panic!("read {path}: {error}"));
		let (_, version) = manifest
			.rsplit_once("version = \"")
			.unwrap_or_else(|| panic!("no version in {path}"));

		version.split('"').next().unwrap_or_default().to_string()
	};

	[
		version("crates/api/Cargo.toml"),
		version("crates/sdk-core/Cargo.toml"),
	]
}

/// The pending changesets of each cohort in `cohorts list`, and the handoffs
/// that wait for the sync.
fn listed(repository: &Repository, root: &Path) -> Value {
	let list = repository.run_json(root, &["cohorts", "list", "--format", "json"]);
	let pending = list["cohorts"]
		.as_array()
		.into_iter()
		.flatten()
		.map(|entry| {
			let id = entry["id"].as_str().unwrap_or_default().to_string();

			(id, entry["pending_changesets"]["paths"].clone())
		})
		.collect::<serde_json::Map<_, _>>();

	json!({
		"pending_changesets": pending,
		"waiting_handoffs": list["waiting_handoffs"],
	})
}

/// A cut and a rolling cohort depend on a cut that is published but not synced.
/// Both release their own changes with the constraints they have, and release the
/// handoffs once the sync brought the new version.
#[test]
fn a_handoff_is_released_after_the_sync_brings_its_version() {
	let repository = Repository::new(&CLIENT_CONSUMERS);
	publish_client(&repository, 1);

	let root = repository.checkout();
	assert_snapshot!(
		"waiting_handoffs_list",
		repository.run_ok(&root, &["cohorts", "list"])
	);
	assert_json_snapshot!("waiting_handoffs", listed(&repository, &root));
	let affected = repository.run_json(
		&root,
		&["cohorts", "affected", "--since", "HEAD", "--format", "json"],
	);
	assert_eq!(affected["affected"], json!([]));
	assert_eq!(
		affected["waiting_handoffs"],
		listed(&repository, &root)["waiting_handoffs"]
	);
	let release = repository.run(
		&root,
		&["run", "release", "--cohort", "backend", "--dry-run"],
	);
	let warnings = String::from_utf8_lossy(&release.stderr);
	assert!(
		warnings.contains(
			"this release of cohort `backend` leaves out `.changeset/handoff-48972953cde4743b.md` from `v1.1.0`, which waits for the sync pull request"
		),
		"{warnings}"
	);

	// Before the sync, neither release mentions the new version.
	let backend = repository.release("backend");
	assert_eq!(sdk_versions(&backend), ["1.0.0", "1.0.0"]);
	assert_cargo_resolves(&backend);
	publish(&repository, 2);
	let frontend = repository.release("frontend");
	assert!(
		render_files(&frontend, "HEAD", |path| {
			path == "packages/web/package.json"
		})
		.contains("\"sdk-js\": \"^1.0.0\"")
	);
	repository.squash_into_main(3);

	for cohort in COHORTS {
		assert!(
			!has_pending_changes(&repository, &repository.checkout(), cohort),
			"{cohort} releases a handoff before the sync"
		);
	}

	// The sync brings the version and both handoffs in one commit.
	sync(&repository, 4);
	let root = repository.checkout();
	assert_eq!(sdk_versions(&root), ["1.0.0", "1.1.0"]);
	assert_cargo_resolves(&root);
	assert_json_snapshot!("synced_handoffs", listed(&repository, &root));
	let affected = repository.run_json(
		&root,
		&[
			"cohorts", "affected", "--since", "HEAD~1", "--format", "json",
		],
	);
	assert_eq!(affected["affected"], json!(COHORTS));

	let backend = repository.release("backend");
	assert_eq!(sdk_versions(&backend), ["1.1.0", "1.1.0"]);
	assert_cargo_resolves(&backend);
	publish(&repository, 5);
	repository.release("frontend");
	repository.squash_into_main(6);
	sync(&repository, 7);

	let root = repository.checkout();
	let records = ledger(&root);
	assert_eq!(
		sdk_versions(&root),
		["1.1.0", "1.1.0"],
		"main keeps the constraint that `api` released"
	);
	assert_cargo_resolves(&root);
	assert_json_snapshot!("handoffs_after_sync_ledger", records);
	assert_eq!(released_changesets(&records), all_changesets(&root));

	for cohort in COHORTS {
		assert!(!has_pending_changes(&repository, &root, cohort), "{cohort}");
	}
}

/// A cohort without changes of its own has nothing to release until the sync.
#[rstest]
#[case::cut("backend", ".changeset/backend-queue.md")]
#[case::rolling("frontend", ".changeset/frontend-dark-mode.md")]
fn a_consumer_without_changes_waits_for_the_sync(#[case] cohort: &str, #[case] own_change: &str) {
	let repository = Repository::new(&CLIENT_CONSUMERS);
	let root = repository.checkout();
	std::fs::remove_file(root.join(own_change))
		.unwrap_or_else(|error| panic!("remove {own_change}: {error}"));
	commit_and_push(&root, "drop a change");
	publish_client(&repository, 1);

	let root = repository.checkout();
	assert!(!has_pending_changes(&repository, &root, cohort));
	let preview = repository.run_ok(&root, &["preview", "--cohort", "all"]);
	assert!(
		preview.contains(&format!("Cohort `{cohort}` (0)")),
		"{preview}"
	);
	assert_eq!(
		listed(&repository, &root)["pending_changesets"][cohort],
		json!([])
	);

	sync(&repository, 2);
	assert!(has_pending_changes(
		&repository,
		&repository.checkout(),
		cohort
	));
}

/// `api` cannot require `sdk-core` 2.0.0 before `main` has it, and must require
/// it from then on.
#[test]
fn a_major_upstream_version_reaches_the_consumer_with_the_sync() {
	let repository = Repository::new(&["sdk-consumer", "client-major"]);
	publish_client(&repository, 1);

	let root = repository.release("backend");
	assert_eq!(sdk_versions(&root), ["1.0.0", "1.0.0"]);
	assert_cargo_resolves(&root);
	publish(&repository, 2);

	sync(&repository, 3);
	let root = repository.checkout();
	assert_eq!(sdk_versions(&root), ["2.0.0", "2.0.0"]);
	assert_cargo_resolves(&root);

	let root = repository.release("backend");
	assert_eq!(sdk_versions(&root), ["2.0.0", "2.0.0"]);
	assert_cargo_resolves(&root);
}

/// One sync brings the handoffs of two cuts, and one release uses both.
#[test]
fn two_upstream_cuts_hand_off_in_one_sync() {
	let repository = Repository::new(&["sdk-consumer"]);
	publish_client(&repository, 1);
	let root = repository.checkout();
	copy_directory(&fixture_path("client-follow-up"), &root);
	commit_and_push(&root, "follow up");
	publish_client(&repository, 2);
	assert_json_snapshot!(
		"two_waiting_handoffs",
		listed(&repository, &repository.checkout())
	);

	sync(&repository, 3);
	let root = repository.release("backend");
	assert_eq!(sdk_versions(&root), ["1.2.0", "1.2.0"]);
	assert_cargo_resolves(&root);
	publish(&repository, 4);
	sync(&repository, 5);

	let root = repository.checkout();
	let records = ledger(&root);
	assert_json_snapshot!("two_handoffs_ledger", records);
	assert!(!has_pending_changes(&repository, &root, "backend"));
}

/// A rolling release puts the version and the handoff on `main` together, so a
/// cut consumer has nothing to wait for.
#[test]
fn a_cut_consumer_uses_the_handoff_of_a_rolling_release() {
	let repository = Repository::new(&["sdk-consumer", "client-rolling"]);
	repository.release("client");
	let before = repository.release("backend");
	assert_eq!(sdk_versions(&before), ["1.0.0", "1.0.0"]);
	let root = repository.squash_into_main(1);
	repository.run_ok(&root, &["step", "tag-release", "--from", "HEAD"]);
	publish(&repository, 2);

	let root = repository.checkout();
	assert_eq!(listed(&repository, &root)["waiting_handoffs"], json!(null));
	let root = repository.release("backend");
	assert_eq!(sdk_versions(&root), ["1.1.0", "1.1.0"]);
	assert_cargo_resolves(&root);
	publish(&repository, 3);
	sync(&repository, 4);

	let root = repository.checkout();
	let records = ledger(&root);
	assert_eq!(released_changesets(&records), {
		let mut changesets = all_changesets(&root);
		changesets.retain(|path| !path.contains("frontend"));
		changesets
	});
	assert_cargo_resolves(&root);
}

/// `ignore` writes no handoff, but the version still only reaches the consumer's
/// constraint with the sync.
#[test]
fn an_ignoring_consumer_keeps_its_constraint_until_the_sync() {
	let repository = Repository::new(&["sdk-consumer", "backend-ignore"]);
	publish_client(&repository, 1);
	let list = listed(&repository, &repository.checkout());
	assert_eq!(
		list["pending_changesets"]["backend"],
		json!([".changeset/backend-queue.md"])
	);
	assert_eq!(list["waiting_handoffs"], json!(null));

	let root = repository.release("backend");
	assert_eq!(sdk_versions(&root), ["1.0.0", "1.0.0"]);
	assert_cargo_resolves(&root);

	sync(&repository, 3);
	let root = repository.checkout();
	assert_eq!(sdk_versions(&root), ["1.0.0", "1.1.0"]);
	assert_eq!(
		listed(&repository, &root)["pending_changesets"]["backend"],
		json!([".changeset/backend-queue.md"])
	);
}

#[test]
fn an_error_policy_stops_the_upstream_cut() {
	let repository = Repository::new(&["sdk-consumer", "backend-error"]);
	let branches = repository.branches();
	let error = repository.run_err(
		&repository.checkout(),
		&["run", "release", "--cohort", "client"],
	);

	assert!(error.contains("cross_cohort_bumps = \"error\""), "{error}");
	assert_eq!(repository.branches(), branches);
}

/// Two consumers open their requests before the sync brings their handoffs to
/// `main`, and merge them afterwards. The next releases use the handoffs.
#[test]
fn requests_that_outlive_a_sync_leave_their_handoffs_pending() {
	let repository = Repository::new(&CLIENT_CONSUMERS);
	publish_client(&repository, 1);
	repository.release("backend");
	repository.release("frontend");
	sync(&repository, 4);
	publish(&repository, 2);
	let root = repository.squash_into_main(3);
	repository.run_ok(&root, &["step", "tag-release", "--from", "HEAD"]);

	let root = repository.checkout();
	assert_json_snapshot!(
		"outlived_sync_pending",
		listed_changesets(&repository, &root)
	);

	repository.release("backend");
	publish(&repository, 5);
	repository.release("frontend");
	repository.squash_into_main(6);
	sync(&repository, 7);

	let root = repository.checkout();
	let records = ledger(&root);
	assert_json_snapshot!("outlived_sync_ledger", records);
	assert_eq!(released_changesets(&records), all_changesets(&root));

	for cohort in COHORTS {
		assert!(!has_pending_changes(&repository, &root, cohort), "{cohort}");
	}
}
