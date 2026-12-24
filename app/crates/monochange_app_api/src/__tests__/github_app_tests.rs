//! Tests for the monochange GitHub App identity and release-commit creation.
//!
//! The authenticated app identity determines the repository connection link,
//! and the hosted release-commit contract — including the hard failure when
//! GitHub does not verify a commit — stays pinned to observable behavior.

// The tokio test macro constructs its runtime with `expect`.
#![allow(clippy::disallowed_methods)]

use std::sync::OnceLock;

use httpmock::Method;
use httpmock::Mock;
use httpmock::MockServer;
use monochange_core::HostedCommitFile;
use monochange_core::HostedCommitRequest;
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs1::LineEnding;
use rsa::rand_core::OsRng;
use rstest::rstest;

use super::GitHubAppAuth;
use super::GitHubAppError;
use super::PendingPermission;
use super::PermissionLevels;
use super::PublishPullRequestOptions;
use super::RELEASE_TREE_INLINE_BYTES_PER_REQUEST;
use super::create_release_commit;
use super::create_release_tree;
use super::pending_permissions;

fn auth(server: &MockServer) -> GitHubAppAuth {
	static TEST_KEY: OnceLock<String> = OnceLock::new();
	let pem = TEST_KEY.get_or_init(|| {
		RsaPrivateKey::new(&mut OsRng, 2048)
			.unwrap()
			.to_pkcs1_pem(LineEnding::LF)
			.unwrap()
			.to_string()
	});
	GitHubAppAuth::new("123", pem, "test-only-webhook-secret", &server.base_url())
}

#[tokio::test]
async fn installation_link_uses_authenticated_app_slug_and_fixed_github_origin() {
	let server = MockServer::start();
	let metadata = server.mock(|when, then| {
		when.method(Method::GET)
			.path("/app")
			.header_exists("authorization")
			.header("accept", "application/vnd.github+json")
			.header("user-agent", "monochange");
		then.status(200).json_body(serde_json::json!({
			"slug": "monochange-test-app",
			"html_url": "https://untrusted.example/login",
		}));
	});

	assert_eq!(
		auth(&server)
			.installation_url(&reqwest::Client::new())
			.await
			.unwrap(),
		"https://github.com/apps/monochange-test-app/installations/new",
	);
	metadata.assert();
}

#[tokio::test]
async fn failed_app_lookup_preserves_status_instead_of_inventing_an_installation_link() {
	let server = MockServer::start();
	let metadata = server.mock(|when, then| {
		when.method(Method::GET).path("/app");
		then.status(401)
			.json_body(serde_json::json!({"message": "bad credentials"}));
	});

	assert!(matches!(
		auth(&server)
			.installation_url(&reqwest::Client::new())
			.await,
		Err(GitHubAppError::Status("read app metadata", status, _))
			if status == reqwest::StatusCode::UNAUTHORIZED
	));
	metadata.assert();
}

#[rstest]
#[case("")]
#[case("../another-app")]
#[case("valid?redirect=https://untrusted.example")]
#[case("valid#fragment")]
#[case("valid%2fanother")]
#[case("valid_app")]
#[case(" spaced ")]
#[tokio::test]
async fn invalid_app_slug_cannot_change_the_installation_url(#[case] slug: &str) {
	let server = MockServer::start();
	let metadata = server.mock(|when, then| {
		when.method(Method::GET).path("/app");
		then.status(200)
			.json_body(serde_json::json!({"slug": slug}));
	});

	assert!(matches!(
		auth(&server)
			.installation_url(&reqwest::Client::new())
			.await,
		Err(GitHubAppError::InvalidAppSlug)
	));
	metadata.assert();
}

#[tokio::test]
async fn malformed_metadata_is_an_error() {
	let server = MockServer::start();
	let metadata = server.mock(|when, then| {
		when.method(Method::GET).path("/app");
		then.status(200).json_body(serde_json::json!({"id": 123}));
	});

	assert!(matches!(
		auth(&server)
			.installation_url(&reqwest::Client::new())
			.await,
		Err(GitHubAppError::Http(_))
	));
	metadata.assert();
}

#[tokio::test]
async fn invalid_signing_key_fails_before_requesting_github() {
	let server = MockServer::start();
	let metadata = server.mock(|when, then| {
		when.method(Method::GET).path("/app");
		then.status(200)
			.json_body(serde_json::json!({"slug": "test-app"}));
	});
	let app = GitHubAppAuth::new(
		"123",
		"invalid-test-key",
		"test-only-secret",
		&server.base_url(),
	);

	assert!(matches!(
		app.installation_url(&reqwest::Client::new()).await,
		Err(GitHubAppError::Jwt(_))
	));
	metadata.assert_calls(0);
}

#[tokio::test]
async fn installation_account_recovers_the_stable_account_identity() {
	let server = MockServer::start();
	let lookup = server.mock(|when, then| {
		when.method(Method::GET)
			.path("/app/installations/1001")
			.header_exists("authorization");
		then.status(200).json_body(serde_json::json!({
			"id": 1001,
			"account": {"id": 5001, "login": "acme", "type": "Organization", "avatar_url": "https://avatars/acme.png"}
		}));
	});
	let account = auth(&server)
		.installation_account(&reqwest::Client::new(), 1001)
		.await
		.unwrap();
	lookup.assert();
	assert_eq!(account.external_id, 5001);
	assert_eq!(account.login, "acme");
	assert_eq!(account.account_type, "Organization");
	assert_eq!(
		account.avatar_url.as_deref(),
		Some("https://avatars/acme.png")
	);

	assert_eq!(account.provider, "github");
}

#[tokio::test]
async fn installation_account_failures_keep_github_status() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(Method::GET).path("/app/installations/404");
		then.status(404).body("Not Found");
	});
	let error = auth(&server)
		.installation_account(&reqwest::Client::new(), 404)
		.await
		.unwrap_err();
	assert!(matches!(
		error,
		GitHubAppError::Status("read installation", status, _) if status == reqwest::StatusCode::NOT_FOUND
	));
}

// ── Permission updates ──
fn levels(entries: &[(&str, &str)]) -> PermissionLevels {
	entries
		.iter()
		.map(|(name, level)| ((*name).to_string(), (*level).to_string()))
		.collect()
}

#[tokio::test]
async fn requested_and_installation_permissions_come_from_github() {
	let server = MockServer::start();
	let app = server.mock(|when, then| {
		when.method(Method::GET)
			.path("/app")
			.header_exists("authorization");
		then.status(200).json_body(serde_json::json!({
			"slug": "monochange",
			"permissions": {"actions": "write", "contents": "write", "metadata": "read"},
		}));
	});
	let installation = server.mock(|when, then| {
		when.method(Method::GET)
			.path("/app/installations/1001")
			.header_exists("authorization");
		then.status(200).json_body(serde_json::json!({
			"id": 1001,
			"account": {"id": 5001, "login": "acme", "type": "Organization"},
			"permissions": {"contents": "write", "metadata": "read"},
		}));
	});
	let auth = auth(&server);
	let http = reqwest::Client::new();

	assert_eq!(
		auth.requested_permissions(&http).await.unwrap(),
		levels(&[
			("actions", "write"),
			("contents", "write"),
			("metadata", "read")
		]),
	);
	assert_eq!(
		auth.installation_permissions(&http, 1001).await.unwrap(),
		levels(&[("contents", "write"), ("metadata", "read")]),
	);
	app.assert();
	installation.assert();
}

#[tokio::test]
async fn installation_permission_failures_keep_github_status() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(Method::GET).path("/app/installations/404");
		then.status(404).body("Not Found");
	});

	assert!(matches!(
		auth(&server)
			.installation_permissions(&reqwest::Client::new(), 404)
			.await,
		Err(GitHubAppError::Status("read installation", status, _))
			if status == reqwest::StatusCode::NOT_FOUND
	));
}

#[test]
fn pending_permissions_lists_new_and_raised_access_only() {
	let requested = levels(&[
		("actions", "write"),
		("checks", "read"),
		("contents", "write"),
		("issues", "write"),
		("metadata", "read"),
		("future", "someday"),
	]);
	let granted = levels(&[
		("checks", "write"),
		("contents", "write"),
		("issues", "read"),
		("metadata", "read"),
	]);

	assert_eq!(
		pending_permissions(&requested, &granted),
		vec![
			PendingPermission {
				name: "actions".to_string(),
				requested: "write".to_string(),
				granted: None,
			},
			PendingPermission {
				name: "issues".to_string(),
				requested: "write".to_string(),
				granted: Some("read".to_string()),
			},
		],
	);
	assert!(
		pending_permissions(
			&levels(&[("administration", "admin")]),
			&levels(&[("administration", "admin")])
		)
		.is_empty()
	);
}

// ── Hosted release commits ──
const RELEASE_BRANCH: &str = "monochange/release/release";
const BASE_COMMIT: &str = "base-sha";
const RELEASE_COMMIT: &str = "release-sha";

#[rstest]
#[case::create(None)]
#[case::fast_forward(Some(BASE_COMMIT))]
#[tokio::test]
async fn default_release_branch_is_rejected_before_every_write(
	#[case] head: Option<&str>,
	#[values(Some("main"), None)] base: Option<&str>,
) {
	let server = MockServer::start();
	mock_repository(&server, RELEASE_BRANCH);
	mock_branch(&server, RELEASE_BRANCH, head);
	let writes = mock_commit_writes(&server);
	let create_ref = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(201);
	});
	let update_ref = mock_branch_update(&server, RELEASE_BRANCH, false);

	assert!(
		create_commit(&server, &release_commit_request(RELEASE_BRANCH, base))
			.await
			.is_err()
	);
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	create_ref.assert_calls(0);
	update_ref.assert_calls(0);
}

#[rstest]
#[case::non_release("feature/work", "main")]
#[case::named_base(RELEASE_BRANCH, RELEASE_BRANCH)]
#[tokio::test]
async fn non_release_or_base_branch_is_rejected_before_every_write(
	#[case] branch: &str,
	#[case] base: &str,
	#[values(None, Some(BASE_COMMIT))] head: Option<&str>,
) {
	let server = MockServer::start();
	mock_repository(&server, "main");
	mock_branch(&server, branch, head);
	let writes = mock_commit_writes(&server);
	let create_ref = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(201);
	});
	let update_ref = mock_branch_update(&server, branch, false);

	assert!(
		create_commit(&server, &release_commit_request(branch, Some(base)))
			.await
			.is_err()
	);
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	create_ref.assert_calls(0);
	update_ref.assert_calls(0);
}

fn release_commit_request(branch: &str, base_branch: Option<&str>) -> HostedCommitRequest {
	HostedCommitRequest {
		provider: "github".to_string(),
		owner: "acme".to_string(),
		repository: "actions".to_string(),
		branch: branch.to_string(),
		base_branch: base_branch.map(String::from),
		base_commit: BASE_COMMIT.to_string(),
		subject: "chore(release): prepare release".to_string(),
		body: String::new(),
		files: vec![
			HostedCommitFile {
				path: ".monochange/releases/abc123/release.json".to_string(),
				content: Some("{}".to_string()),
			},
			HostedCommitFile {
				path: ".changeset/feature.md".to_string(),
				content: None,
			},
		],
		dry_run: false,
		idempotency_key: None,
		tree: None,
		cut_base_branch: None,
		additional_parents: Vec::new(),
		allow_base_ancestor: false,
	}
}

/// Serve a branch ref at `sha`, or a 404 when the branch does not exist.
fn mock_branch<'a>(server: &'a MockServer, branch: &str, sha: Option<&str>) -> Mock<'a> {
	let path = format!("/repos/acme/actions/git/ref/heads/{branch}");
	server.mock(|when, then| {
		when.method(Method::GET).path(path);

		match sha {
			Some(sha) => {
				then.status(200)
					.json_body(serde_json::json!({ "object": { "sha": sha } }));
			}
			None => {
				then.status(404);
			}
		}
	})
}

/// Answer a GitHub compare request with `status` (`ahead`, `behind`,
/// `diverged`, or `identical`).
fn mock_compare<'a>(
	server: &'a MockServer,
	ancestor: &str,
	descendant: &str,
	status: &str,
) -> Mock<'a> {
	let path = format!("/repos/acme/actions/compare/{ancestor}...{descendant}");
	let body = serde_json::json!({ "status": status });
	server.mock(move |when, then| {
		when.method(Method::GET).path(path.clone());
		then.status(200).json_body(body.clone());
	})
}

/// Serve the repository metadata with `default_branch`.
fn mock_repository<'a>(server: &'a MockServer, default_branch: &str) -> Mock<'a> {
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": default_branch }));
	})
}

/// The Git Database writes that create the release commit.
struct CommitWrites<'a> {
	blob: Mock<'a>,
	tree: Mock<'a>,
	commit: Mock<'a>,
}

fn mock_commit_writes(server: &MockServer) -> CommitWrites<'_> {
	mock_commit_writes_with(
		server,
		&serde_json::json!({ "sha": RELEASE_COMMIT, "verification": { "verified": true, "reason": "valid" } }),
	)
}

/// The Git Database writes, with GitHub answering the commit with `commit`.
fn mock_commit_writes_with<'a>(
	server: &'a MockServer,
	commit: &serde_json::Value,
) -> CommitWrites<'a> {
	CommitWrites {
		blob: server.mock(|when, then| {
			when.method(Method::POST)
				.path("/repos/acme/actions/git/blobs");
			then.status(201)
				.json_body(serde_json::json!({ "sha": "blob-sha" }));
		}),
		tree: server.mock(|when, then| {
			when.method(Method::POST)
				.path("/repos/acme/actions/git/trees")
				.json_body_includes(r#"{ "base_tree": "base-sha" }"#)
				.json_body_includes(
					r#"{ "tree": [
						{ "path": ".monochange/releases/abc123/release.json", "mode": "100644", "type": "blob", "content": "{}" },
						{ "path": ".changeset/feature.md", "mode": "100644", "type": "blob", "sha": null }
					] }"#,
				);
			then.status(201)
				.json_body(serde_json::json!({ "sha": "tree-sha" }));
		}),
		commit: server.mock(|when, then| {
			when.method(Method::POST)
				.path("/repos/acme/actions/git/commits")
				.json_body_includes(r#"{ "tree": "tree-sha", "parents": ["base-sha"] }"#);
			then.status(201).json_body(commit.clone());
		}),
	}
}

/// Accept a ref update that moves `branch` to the release commit.
fn mock_branch_update<'a>(server: &'a MockServer, branch: &str, force: bool) -> Mock<'a> {
	let path = format!("/repos/acme/actions/git/refs/heads/{branch}");
	server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(path)
			.json_body(serde_json::json!({ "sha": RELEASE_COMMIT, "force": force }));
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": RELEASE_COMMIT } }));
	})
}

async fn create_commit(
	server: &MockServer,
	request: &HostedCommitRequest,
) -> Result<(String, bool, Option<String>), GitHubAppError> {
	mock_repository(server, "main");

	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/git/commits/base-sha");
		then.json_body(serde_json::json!({"tree": {"sha": "base-tree-sha"}}));
	});
	for tree in ["base-tree-sha", "tree-sha"] {
		server.mock(|when, then| {
			when.method(Method::GET)
				.path(format!("/repos/acme/actions/git/trees/{tree}"));
			then.json_body(serde_json::json!({"tree": []}));
		});
	}

	create_release_commit(
		&reqwest::Client::new(),
		&server.base_url(),
		"installation-token",
		request,
	)
	.await
}

#[rstest]
#[tokio::test]
async fn first_release_commit_creates_the_release_branch(
	#[values(Some("main"), None)] base: Option<&str>,
) {
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, None);
	let writes = mock_commit_writes(&server);
	let create = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs")
			.json_body(serde_json::json!({
				"ref": "refs/heads/monochange/release/release",
				"sha": RELEASE_COMMIT,
			}));
		then.status(201);
	});

	let result = create_commit(&server, &release_commit_request(RELEASE_BRANCH, base))
		.await
		.unwrap();

	assert_eq!(
		result,
		(RELEASE_COMMIT.to_string(), true, Some("valid".to_string()))
	);
	writes.blob.assert_calls(0);
	writes.tree.assert();
	writes.commit.assert();
	create.assert();
}

#[rstest]
#[case::unsigned(
	serde_json::json!({ "sha": RELEASE_COMMIT, "verification": { "verified": false, "reason": "unsigned" } }),
	"unsigned"
)]
#[case::verification_missing(serde_json::json!({ "sha": RELEASE_COMMIT }), "unknown")]
#[tokio::test]
async fn unverified_release_commit_fails_without_moving_the_branch(
	#[case] commit: serde_json::Value,
	#[case] reason: &str,
) {
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some(BASE_COMMIT));
	let writes = mock_commit_writes_with(&server, &commit);
	let update = mock_branch_update(&server, RELEASE_BRANCH, false);

	let error = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::UnverifiedCommit(sha, actual) if sha == RELEASE_COMMIT && actual == reason
		),
		"{error}"
	);
	assert!(
		error
			.to_string()
			.contains("the release branch was not moved")
	);
	writes.commit.assert();
	update.assert_calls(0);
}

#[rstest]
#[tokio::test]
async fn release_branch_at_the_base_commit_is_fast_forwarded(
	#[values(Some("main"), None)] base: Option<&str>,
) {
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some(BASE_COMMIT));
	mock_commit_writes(&server);
	let update = mock_branch_update(&server, RELEASE_BRANCH, false);

	create_commit(&server, &release_commit_request(RELEASE_BRANCH, base))
		.await
		.unwrap();

	update.assert();
}

#[tokio::test]
async fn existing_release_branch_is_regenerated_from_the_current_base() {
	// Every push to the base branch prepares the release again; the previous
	// release commit is replaced, not built upon.
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some("previous-release-sha"));
	let base = mock_branch(&server, "main", Some(BASE_COMMIT));
	let repository = mock_repository(&server, "main");
	mock_commit_writes(&server);
	let diverged = mock_compare(&server, "previous-release-sha", RELEASE_COMMIT, "diverged");
	let update = mock_branch_update(&server, RELEASE_BRANCH, true);

	let (commit, verified, _) = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap();

	assert_eq!(commit, RELEASE_COMMIT);
	assert!(verified);
	base.assert();
	repository.assert();
	diverged.assert();
	update.assert();
}

#[tokio::test]
async fn stale_run_cannot_replace_the_release_branch() {
	// A newer push moved the base branch, so a newer run owns the release.
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some("newer-release-sha"));
	mock_branch(&server, "main", Some("newer-base-sha"));
	let writes = mock_commit_writes(&server);
	let update = mock_branch_update(&server, RELEASE_BRANCH, true);

	let error = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::BaseMoved(branch, actual, expected)

				if branch == "main" && actual == "newer-base-sha" && expected == BASE_COMMIT
		),
		"{error}"
	);
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	update.assert_calls(0);
}

#[tokio::test]
async fn missing_base_branch_cannot_replace_the_release_branch() {
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some("previous-release-sha"));
	mock_branch(&server, "main", None);
	let update = mock_branch_update(&server, RELEASE_BRANCH, true);

	let error = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::Status("read base branch ref", status, _)

				if *status == reqwest::StatusCode::NOT_FOUND
		),
		"{error}"
	);
	update.assert_calls(0);
}

#[rstest]
#[case::client_without_base_branch(RELEASE_BRANCH, None)]
#[case::base_branch_as_release_branch("main", Some("main"))]
#[tokio::test]
async fn release_branch_that_moved_is_never_force_updated(
	#[case] branch: &str,
	#[case] base_branch: Option<&str>,
) {
	let server = MockServer::start();
	mock_branch(&server, branch, Some("other-sha"));
	let update = mock_branch_update(&server, branch, true);

	let error = create_commit(&server, &release_commit_request(branch, base_branch))
		.await
		.unwrap_err();

	if base_branch.is_none() {
		assert!(
			matches!(&error, GitHubAppError::BranchMoved(moved, actual, expected)
			if moved == branch && actual == "other-sha" && expected == BASE_COMMIT),
			"{error}"
		);
	} else {
		assert!(
			matches!(&error, GitHubAppError::InvalidReleaseBranch(moved) if moved == branch),
			"{error}"
		);
	}
	update.assert_calls(0);
}

#[tokio::test]
async fn unreadable_release_branch_fails_before_writing() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/git/ref/heads/monochange/release/release");
		then.status(500).body("unavailable");
	});
	let writes = mock_commit_writes(&server);

	let error = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::Status("read release branch ref", status, body)

				if *status == reqwest::StatusCode::INTERNAL_SERVER_ERROR && body == "unavailable"
		),
		"{error}"
	);
	writes.blob.assert_calls(0);
}

#[tokio::test]
async fn rejected_fast_forward_reports_the_ref_update() {
	// GitHub refuses a non-forced update when the branch moved after the check.
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some(BASE_COMMIT));
	mock_commit_writes(&server);
	server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/git/refs/heads/monochange/release/release");
		then.status(422).body("Update is not a fast forward");
	});

	let error = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::Status("update release branch ref", status, _)

				if *status == reqwest::StatusCode::UNPROCESSABLE_ENTITY
		),
		"{error}"
	);
}

#[rstest]
#[case::not_a_release_branch("feature/work", "main")]
#[case::bare_release_name("release", "main")]
#[case::release_branch_is_the_default_branch(RELEASE_BRANCH, RELEASE_BRANCH)]
#[tokio::test]
async fn only_release_branches_that_are_not_the_default_branch_are_forced(
	#[case] branch: &str,
	#[case] default_branch: &str,
) {
	// A caller must not be able to name `main` (or any non-release branch)
	// and have it forced onto another branch's commit.
	let server = MockServer::start();
	mock_branch(&server, branch, Some("other-sha"));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	mock_repository(&server, default_branch);
	let writes = mock_commit_writes(&server);
	let update = mock_branch_update(&server, branch, true);

	let error = create_commit(&server, &release_commit_request(branch, Some("main")))
		.await
		.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::InvalidReleaseBranch(moved) if moved == branch
		),
		"{error}"
	);
	writes.blob.assert_calls(0);
	update.assert_calls(0);
}

#[tokio::test]
async fn unreadable_repository_metadata_refuses_to_force() {
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, Some("previous-release-sha"));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions");
		then.status(403).body("forbidden");
	});
	let update = mock_branch_update(&server, RELEASE_BRANCH, true);

	let error = create_commit(
		&server,
		&release_commit_request(RELEASE_BRANCH, Some("main")),
	)
	.await
	.unwrap_err();

	assert!(
		matches!(
			&error,
			GitHubAppError::Status("read repository", status, _)

				if *status == reqwest::StatusCode::FORBIDDEN
		),
		"{error}"
	);
	update.assert_calls(0);
}

fn release_pull_request() -> monochange_core::SourceChangeRequest {
	serde_json::from_value(serde_json::json!({
		"provider": "github", "repository": "acme/actions", "owner": "acme", "repo": "actions",
		"base_branch": "main", "head_branch": RELEASE_BRANCH,
		"title": "chore(release): prepare release", "body": "Prepared release",
		"labels": ["release"], "auto_merge": true,
		"commit_message": {"subject": "chore(release): prepare release"}
	}))
	.unwrap()
}

fn pull_response() -> serde_json::Value {
	serde_json::json!({
		"number": 42, "node_id": "PR_42", "html_url": "https://github.com/acme/actions/pull/42",
		"body": "An existing PR", "user": {"id": 123, "type": "Bot"},
		"head": {"ref": RELEASE_BRANCH, "repo": {"id": 999}},
		"base": {"ref": "main", "repo": {"id": 999}}
	})
}

const PR_BINDING_SECRET: &str = "test-only-release-pr-signing-key";

fn sign_pull(pull: &mut serde_json::Value, secret: &str) {
	let parsed: super::PullRequestResponse = serde_json::from_value(pull.clone()).unwrap();
	pull["body"] = parsed.signed_body(secret, "Prepared release").into();
}

async fn publish_pull(
	server: &MockServer,
	request: &monochange_core::SourceChangeRequest,
) -> Result<(u64, monochange_core::SourceChangeRequestOperation, String), GitHubAppError> {
	super::publish_release_pull_request(
		&reqwest::Client::new(),
		&server.base_url(),
		"installation-token",
		request,
		PR_BINDING_SECRET,
		999,
	)
	.await
}

#[rstest]
#[case::unmarked("unmarked")]
#[case::wrong_base("base")]
#[case::wrong_head("head")]
#[case::foreign_head_repository("head_repo")]
#[case::foreign_base_repository("base_repo")]
#[case::different_creator("creator")]
#[case::different_number("number")]
#[case::different_node("node")]
#[case::human_creator("human")]
#[case::forged_signature("forged")]
#[case::other_deployment_key("secret")]
#[tokio::test]
async fn unrelated_or_rebound_pull_requests_are_never_mutated(#[case] mismatch: &str) {
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut pull = pull_response();
	sign_pull(&mut pull, PR_BINDING_SECRET);
	match mismatch {
		"unmarked" => pull["body"] = "An unrelated pull request".into(),
		"base" => pull["base"]["ref"] = "production".into(),
		"head" => pull["head"]["ref"] = "feature/work".into(),
		"head_repo" => pull["head"]["repo"]["id"] = 1000.into(),
		"base_repo" => pull["base"]["repo"]["id"] = 1000.into(),
		"creator" => pull["user"]["id"] = 456.into(),
		"number" => pull["number"] = 43.into(),
		"node" => pull["node_id"] = "PR_43".into(),
		"human" => pull["user"]["type"] = "User".into(),
		"secret" => sign_pull(&mut pull, "another-test-only-deployment-key"),
		"forged" => {
			pull["body"] = format!("{}{} -->", super::RELEASE_PR_MARKER, "00".repeat(32)).into();
		}
		_ => unreachable!(),
	}
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([pull]));
	});
	let mutations = server.mock(|when, then| {
		when.method(Method::PATCH);
		then.json_body(pull_response());
	});
	let labels = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/issues/42/labels");
		then.status(200);
	});
	let auto_merge = server.mock(|when, then| {
		when.method(Method::POST).path("/graphql");
		then.json_body(
			serde_json::json!({"data": {"enablePullRequestAutoMerge": {"pullRequest": {"number": 42}}}}),
		);
	});

	assert!(matches!(
		publish_pull(&server, &release_pull_request()).await,
		Err(GitHubAppError::UnboundPullRequest)
	));
	mutations.assert_calls(0);
	labels.assert_calls(0);
	auto_merge.assert_calls(0);
}

#[rstest]
#[case::created(false)]
#[case::bound_update(true)]
#[tokio::test]
async fn only_created_or_authenticated_release_pull_requests_are_updated(#[case] existing: bool) {
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut pull = pull_response();
	sign_pull(&mut pull, PR_BINDING_SECRET);
	let listed = if existing {
		serde_json::json!([pull.clone()])
	} else {
		serde_json::json!([])
	};
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(listed);
	});
	let create = server.mock(|when, then| {
		when.method(Method::POST).path("/repos/acme/actions/pulls");
		then.status(201).json_body(pull_response());
	});
	let update = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/42")
			.json_body(
				serde_json::json!({"title": "chore(release): prepare release", "body": pull["body"], "base": "main"}),
			);
		then.json_body(pull.clone());
	});
	let labels = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/issues/42/labels");
		then.status(200);
	});
	let auto_merge = server.mock(|when, then| {
		when.method(Method::POST).path("/graphql");
		then.json_body(
			serde_json::json!({"data": {"enablePullRequestAutoMerge": {"pullRequest": {"number": 42}}}}),
		);
	});
	let (_, operation, _) = publish_pull(&server, &release_pull_request())
		.await
		.unwrap();
	assert_eq!(
		operation,
		if existing {
			monochange_core::SourceChangeRequestOperation::Updated
		} else {
			monochange_core::SourceChangeRequestOperation::Created
		}
	);
	create.assert_calls(usize::from(!existing));
	update.assert_calls(1);
	labels.assert_calls(1);
	auto_merge.assert_calls(1);
}

#[rstest]
#[case::truncated_root("truncated")]
#[case::truncated_github("truncated_github")]
#[case::ancestor_blob("ancestor")]
#[case::workflow_blob("workflows")]
#[tokio::test]
async fn workflow_security_tree_boundaries_must_be_complete_directories(
	#[case] invalid: &str,
	#[values(false, true)] uploaded_files: bool,
) {
	let server = MockServer::start();
	mock_branch(&server, RELEASE_BRANCH, None);
	let writes = mock_commit_writes(&server);
	let create_ref = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(201);
	});
	let update_ref = mock_branch_update(&server, RELEASE_BRANCH, false);
	let release_entries = match invalid {
		"truncated" => {
			serde_json::json!({
				"tree": [{"path": ".github", "sha": "github-tree", "type": "tree"}],
				"truncated": true,
			})
		}

		"ancestor" => {
			serde_json::json!({"tree": [{"path": ".github", "sha": "github-tree", "type": "blob"}]})
		}
		_ => {
			serde_json::json!({"tree": [{"path": ".github", "sha": "release-github-tree", "type": "tree"}]})
		}
	};
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/git/trees/base-tree-sha");
		then.json_body(
			serde_json::json!({"tree": [{"path": ".github", "sha": "github-tree", "type": "tree"}]}),
		);
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/git/trees/tree-sha");
		then.json_body(release_entries);
	});
	for tree in ["github-tree", "release-github-tree"] {
		let kind = if tree == "release-github-tree" && invalid == "workflows" {
			"blob"
		} else {
			"tree"
		};
		server.mock(|when, then| {
			when.method(Method::GET)
				.path(format!("/repos/acme/actions/git/trees/{tree}"));
			then.json_body(serde_json::json!({
				"tree": [{"path": "workflows", "sha": "workflow-tree", "type": kind}],
				"truncated": tree == "release-github-tree" && invalid == "truncated_github",
			}));
		});
	}
	let mut request = release_commit_request(RELEASE_BRANCH, Some("main"));
	if !uploaded_files {
		request.files.clear();
		request.tree = Some("tree-sha".to_owned());
	}
	let outcome = create_commit(&server, &request).await;
	assert!(
		matches!(&outcome, Err(GitHubAppError::WorkflowsChanged)),
		"{outcome:?}"
	);
	writes.commit.assert_calls(0);
	create_ref.assert_calls(0);
	update_ref.assert_calls(0);
}

#[tokio::test]
async fn ambiguous_release_pull_request_matches_are_not_adopted() {
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut pull = pull_response();
	sign_pull(&mut pull, PR_BINDING_SECRET);
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([pull.clone(), pull]));
	});
	assert!(matches!(
		publish_pull(&server, &release_pull_request()).await,
		Err(GitHubAppError::UnboundPullRequest)
	));
}

fn cut_pull_response(number: u64, head: &str, base: &str) -> serde_json::Value {
	serde_json::json!({
		"number": number,
		"node_id": format!("PR_{number}"),
		"html_url": format!("https://github.com/acme/actions/pull/{number}"),
		"body": "Old cut",
		"user": {"id": 123, "type": "Bot"},
		"head": {"ref": head, "repo": {"id": 999}},
		"base": {"ref": base, "repo": {"id": 999}}
	})
}

async fn publish_cut_pull(
	server: &MockServer,
	request: &monochange_core::SourceChangeRequest,
	options: PublishPullRequestOptions,
) -> Result<(u64, monochange_core::SourceChangeRequestOperation, String), GitHubAppError> {
	super::publish_release_pull_request_with_options(
		&reqwest::Client::new(),
		&server.base_url(),
		"installation-token",
		request,
		PR_BINDING_SECRET,
		999,
		options,
	)
	.await
}

/// Cut metadata as the monochange CLI writes it, without `cohort` for `default`.
fn cut_metadata(head: &str, base: &str, cohort: Option<&str>) -> String {
	let mut metadata = serde_json::json!({
		"cut_id": head.rsplit('/').next(),
		"base_branch": "main",
		"cut_base_branch": base,
		"head_branch": head,
		"cut_base_commit": BASE_COMMIT,
		"targets": ["main"],
	});

	if let Some(cohort) = cohort {
		metadata["cohort"] = cohort.into();
	}

	format!(
		"{} {metadata} {}",
		super::CUT_META_START,
		super::CUT_META_END
	)
}

fn signed_cut_pull(number: u64, head: &str, base: &str, body: &str) -> serde_json::Value {
	let mut pull = cut_pull_response(number, head, base);
	let parsed: super::PullRequestResponse = serde_json::from_value(pull.clone()).unwrap();
	pull["body"] = parsed.signed_body(PR_BINDING_SECRET, body).into();
	pull
}

fn cut_pull_request(head: &str, base: &str, body: &str) -> monochange_core::SourceChangeRequest {
	let mut request = release_pull_request();
	request.head_branch = head.to_string();
	request.base_branch = base.to_string();
	request.body = body.to_string();
	request.labels.clear();
	request.auto_merge = false;
	request
}

const SUPERSEDE_42: PublishPullRequestOptions = PublishPullRequestOptions {
	banner_only: false,
	supersede_pr_number: Some(42),
};

/// GitHub as a refresh sees it, with old cut PR 42 and replacement PR 43.
struct RefreshMocks<'a> {
	create: Mock<'a>,
	stamp: Mock<'a>,
	old_read: Mock<'a>,
	comment: Mock<'a>,
	close: Mock<'a>,
}

/// Mock a refresh to `request`. `open` lists the PRs already open for its head.
fn mock_refresh<'a>(
	server: &'a MockServer,
	request: &monochange_core::SourceChangeRequest,
	old: &serde_json::Value,
	open: &[&serde_json::Value],
) -> RefreshMocks<'a> {
	let (head, base) = (&request.head_branch, &request.base_branch);
	let signed = signed_cut_pull(43, head, base, &request.body);
	mock_repository(server, "main");
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!(open));
	});

	RefreshMocks {
		create: server.mock(|when, then| {
			when.method(Method::POST).path("/repos/acme/actions/pulls");
			then.status(201)
				.json_body(cut_pull_response(43, head, base));
		}),
		stamp: server.mock(|when, then| {
			when.method(Method::PATCH)
				.path("/repos/acme/actions/pulls/43");
			then.json_body(signed);
		}),
		old_read: server.mock(|when, then| {
			when.method(Method::GET)
				.path("/repos/acme/actions/pulls/42");
			then.json_body(old.clone());
		}),
		comment: server.mock(|when, then| {
			when.method(Method::POST)
				.path("/repos/acme/actions/issues/42/comments");
			then.status(201);
		}),
		close: server.mock(|when, then| {
			when.method(Method::PATCH)
				.path("/repos/acme/actions/pulls/42");
			then.json_body(old.clone());
		}),
	}
}

#[rstest]
#[case::open_pull(Some("open"), false, 1)]
#[case::unreported_state(None, false, 1)]
#[case::replacement_already_open(Some("open"), true, 1)]
#[case::closed_or_merged(Some("closed"), false, 0)]
#[tokio::test]
async fn refresh_supersedes_a_verified_cut_request_in_the_same_series(
	#[case] old_state: Option<&str>,
	#[case] replacement_is_open: bool,
	#[case] closes: usize,
) {
	let server = MockServer::start();
	let request = cut_pull_request("monochange/release/v0.23.0", "release/v0.23.0", "New cut");
	let mut old = signed_cut_pull(
		42,
		"monochange/release/v0.22.0",
		"release/v0.22.0",
		"Old cut",
	);
	if let Some(state) = old_state {
		old["state"] = state.into();
	}
	let replacement = signed_cut_pull(43, &request.head_branch, &request.base_branch, "New cut");
	let open = replacement_is_open.then_some(&replacement);
	let mocks = mock_refresh(&server, &request, &old, open.as_slice());

	let (number, operation, _) = publish_cut_pull(&server, &request, SUPERSEDE_42)
		.await
		.unwrap();

	let expected = if replacement_is_open {
		monochange_core::SourceChangeRequestOperation::Updated
	} else {
		monochange_core::SourceChangeRequestOperation::Created
	};
	assert_eq!((number, operation), (43, expected));
	mocks.create.assert_calls(usize::from(!replacement_is_open));
	mocks.stamp.assert();
	mocks.old_read.assert();
	mocks.comment.assert_calls(closes);
	mocks.close.assert_calls(closes);
}

#[tokio::test]
async fn refresh_never_supersedes_the_pull_request_it_updates() {
	let server = MockServer::start();
	let request = cut_pull_request("monochange/release/v0.22.0", "release/v0.22.0", "New cut");
	let old = signed_cut_pull(42, &request.head_branch, &request.base_branch, "Old cut");
	let mocks = mock_refresh(&server, &request, &old, &[&old]);

	let (number, ..) = publish_cut_pull(&server, &request, SUPERSEDE_42)
		.await
		.unwrap();

	assert_eq!(number, 42);
	mocks.old_read.assert_calls(0);
	mocks.create.assert_calls(0);
	mocks.comment.assert_calls(0);
	// The only `PATCH` is the body update.
	mocks.close.assert_calls(1);
}

/// Refreshes of the default cohort's cut that must not touch the old PR.
#[rstest]
#[case::other_head_prefix("other/release/v0.22.0", "release/v0.22.0", None)]
#[case::rolling_head("monochange/release", "main", None)]
#[case::other_base_series("monochange/release/v0.22.0", "legacy/v0.22.0", None)]
#[case::named_cohort(
	"monochange/release/backend/v0.22.0",
	"release/backend/v0.22.0",
	Some("backend")
)]
#[case::other_cohort_in_metadata("monochange/release/v0.22.0", "release/v0.22.0", Some("backend"))]
#[tokio::test]
async fn rejected_refresh_writes_nothing(
	#[case] old_head: &str,
	#[case] old_base: &str,
	#[case] old_cohort: Option<&str>,
	#[values(false, true)] replacement_is_open: bool,
) {
	let server = MockServer::start();
	let (head, base) = ("monochange/release/v0.23.0", "release/v0.23.0");
	let request = cut_pull_request(head, base, &cut_metadata(head, base, None));
	let old_body = cut_metadata(old_head, old_base, old_cohort);
	let old = signed_cut_pull(42, old_head, old_base, &old_body);
	let replacement = signed_cut_pull(43, head, base, &request.body);
	let open = replacement_is_open.then_some(&replacement);
	let mocks = mock_refresh(&server, &request, &old, open.as_slice());

	let error = publish_cut_pull(&server, &request, SUPERSEDE_42)
		.await
		.unwrap_err();

	assert!(
		matches!(error, GitHubAppError::UnboundPullRequest),
		"{error}"
	);
	mocks.old_read.assert();
	mocks.create.assert_calls(0);
	mocks.stamp.assert_calls(0);
	mocks.comment.assert_calls(0);
	mocks.close.assert_calls(0);
}

/// One side of a refresh: head branch, base branch, and PR body.
type Cut<'a> = (&'a str, &'a str, String);

fn cut<'a>(head: &'a str, base: &'a str, cohort: Option<&str>) -> Cut<'a> {
	(head, base, cut_metadata(head, base, cohort))
}

fn can_supersede(old: &Cut<'_>, new: &Cut<'_>) -> bool {
	let pull = signed_cut_pull(42, old.0, old.1, &old.2);
	let pull: super::PullRequestResponse = serde_json::from_value(pull).unwrap();

	pull.verify_supersedable(&cut_pull_request(new.0, new.1, &new.2), 999)
		.is_ok()
}

#[test]
fn a_refresh_can_move_a_cut_within_its_series() {
	let backend = Some("backend");
	let (old_head, new_head) = ("monochange/release/v1.9.0", "monochange/release/v2.0.0");
	let (old_named, new_named) = (
		"monochange/release/backend/v1.9.0",
		"monochange/release/backend/v2.0.0",
	);

	// (cut `branch_template`, cohort, old head and base, new head and base)
	for (template, cohort, old, new) in [
		(
			"release/{{ cut_id }}",
			None,
			(old_head, "release/v1.9.0"),
			(new_head, "release/v2.0.0"),
		),
		(
			"releases/{{ cut_id }}",
			None,
			(old_head, "releases/v1.9.0"),
			(new_head, "releases/v2.0.0"),
		),
		(
			"release/{{ major }}.x/{{ cut_id }}",
			None,
			(old_head, "release/1.x/v1.9.0"),
			(new_head, "release/2.x/v2.0.0"),
		),
		(
			"release/{{ major }}.{{ minor }}/{{ cut_id }}",
			None,
			(old_head, "release/1.9/v1.9.0"),
			(new_head, "release/2.0/v2.0.0"),
		),
		(
			"release/{{ cut_id }}/base",
			None,
			(old_head, "release/v1.9.0/base"),
			(new_head, "release/v2.0.0/base"),
		),
		(
			"release/{{ version }}/base",
			None,
			(old_head, "release/1.9.0/base"),
			(new_head, "release/2.0.0/base"),
		),
		(
			"release/{{ tag }}",
			None,
			(old_head, "release/api/v1.4.0"),
			(new_head, "release/web/v2.0.0"),
		),
		(
			"release/next",
			backend,
			(old_named, "release/next"),
			(new_named, "release/next"),
		),
		(
			"release/{{ cohort }}/{{ cut_id }}",
			backend,
			(old_named, "release/backend/v1.9.0"),
			(new_named, "release/backend/v2.0.0"),
		),
		(
			"release/{{ major }}/{{ cohort }}/{{ cut_id }}",
			backend,
			(old_named, "release/1/backend/v1.9.0"),
			(new_named, "release/2/backend/v2.0.0"),
		),
		(
			"ops/release/{{ cohort }}/{{ cut_id }}",
			backend,
			(
				"acme/release/team/backend/v1.9.0",
				"ops/release/backend/v1.9.0",
			),
			(
				"acme/release/team/backend/v2.0.0",
				"ops/release/backend/v2.0.0",
			),
		),
	] {
		let old = cut(old.0, old.1, cohort);
		let new = cut(new.0, new.1, cohort);
		assert!(can_supersede(&old, &new), "{template}");

		// Older PRs have no metadata, and an edit can remove it.
		let unmarked = "Prepared release".to_string();
		let old_unmarked = (old.0, old.1, unmarked.clone());
		let new_unmarked = (new.0, new.1, unmarked);
		assert!(can_supersede(&old_unmarked, &new), "{template}, old");
		assert!(can_supersede(&old, &new_unmarked), "{template}, new");
		assert!(
			can_supersede(&old_unmarked, &new_unmarked),
			"{template}, both"
		);
	}
}

#[rstest]
#[case::cohort_marker(
	r#"<!-- monochange:cohort-meta {"cohort":"backend","changesets":"v1:<sha256>"} -->"#
)]
#[case::cut_marker_start("Read `<!-- monochange:cut-meta:start` first.")]
#[case::cut_marker_end("Stop at `monochange:cut-meta:end -->`.")]
#[case::unreadable_block("<!-- monochange:cut-meta:start … monochange:cut-meta:end -->")]
fn markers_quoted_in_release_notes_do_not_block_a_refresh(#[case] notes: &str) {
	let mut old = cut("monochange/release/v1.9.0", "release/v1.9.0", None);
	let mut new = cut("monochange/release/v2.0.0", "release/v2.0.0", None);

	old.2 = format!("{notes}\n\n{}", old.2);
	assert!(can_supersede(&old, &new), "quoted by the old PR");

	new.2 = format!("{notes}\n\n{}", new.2);
	assert!(can_supersede(&old, &new), "quoted by both PRs");
}

#[test]
fn a_refresh_cannot_supersede_a_pull_request_outside_its_series() {
	let default = cut("monochange/release/v2.0.0", "release/v2.0.0", None);
	let named = |cohort: &'static str, head, base| cut(head, base, Some(cohort));
	let backend = named(
		"backend",
		"monochange/release/backend/v2.0.0",
		"release/backend/v2.0.0",
	);
	let sdk = named("sdk", "monochange/release/sdk/v2.0.0", "release/sdk/v2.0.0");
	let backend_api = named(
		"backend-api",
		"monochange/release/backend-api/v2.0.0",
		"release/backend-api/v2.0.0",
	);
	let api_backend = named(
		"api-backend",
		"monochange/release/api-backend/v2.0.0",
		"release/api-backend/v2.0.0",
	);
	// The default cohort of a configuration whose prefix is backend's namespace.
	let backend_prefix = cut("monochange/release/backend/v3.0.0", "release/v3.0.0", None);
	let rolling = cut("monochange/release/release-pr", "main", None);
	let other_rolling = cut("monochange/release/other", "main", None);
	let releases = cut("monochange/release/v1.9.0", "releases/v1.9.0", None);
	let sync = cut("monochange/sync-release", "main", None);
	let feature = cut("feature/v1.9.0", "release/v1.9.0", None);
	let unmarked = |cut: &Cut<'static>| (cut.0, cut.1, "Prepared release".to_string());

	for (reason, left, right) in [
		("named cohorts", &backend, &sdk),
		("default and named cohort", &default, &backend),
		("longer cohort id", &backend, &backend_api),
		("cohort id as a suffix", &backend, &api_backend),
		("rolling requests on one base", &rolling, &other_rolling),
		("rolling request and cut", &rolling, &default),
		("base roots", &releases, &default),
		("sync request and cut", &sync, &default),
		("feature branch and cut", &feature, &default),
	] {
		let (bare_left, bare_right) = (unmarked(left), unmarked(right));

		// The branches alone must be enough, whatever the bodies say.
		for (old, new) in [
			(left, right),
			(right, left),
			(&bare_left, right),
			(&bare_right, left),
			(&bare_left, &bare_right),
			(&bare_right, &bare_left),
		] {
			assert!(!can_supersede(old, new), "{reason}: {old:?} -> {new:?}");
		}
	}

	// Equal branch series, so only the metadata tells these two apart.
	assert!(!can_supersede(&backend_prefix, &backend));
	assert!(!can_supersede(&backend, &backend_prefix));
}

#[rstest]
#[case::head("head")]
#[case::base("base")]
fn a_cut_from_another_repository_cannot_be_superseded(#[case] side: &str) {
	let request = cut_pull_request("monochange/release/v2.0.0", "release/v2.0.0", "New cut");
	let mut pull = cut_pull_response(42, "monochange/release/v1.9.0", "release/v1.9.0");
	pull[side]["repo"]["id"] = 1000.into();
	let pull: super::PullRequestResponse = serde_json::from_value(pull).unwrap();

	assert!(matches!(
		pull.verify_supersedable(&request, 999),
		Err(GitHubAppError::UnboundPullRequest)
	));
}

#[rstest]
#[case::feature("feature/work", "main")]
#[case::same_as_base(RELEASE_BRANCH, RELEASE_BRANCH)]
#[case::default(RELEASE_BRANCH, "main")]
#[tokio::test]
async fn pull_requests_require_release_branch_policy(#[case] head: &str, #[case] base: &str) {
	let server = MockServer::start();
	mock_repository(&server, RELEASE_BRANCH);
	let mut request = release_pull_request();
	request.head_branch = head.to_owned();
	request.base_branch = base.to_owned();
	assert!(matches!(
		publish_pull(&server, &request).await,
		Err(GitHubAppError::InvalidReleaseBranch(_))
	));
}

#[tokio::test]
async fn a_failed_pull_request_creation_stops_before_all_followup_writes() {
	let server = MockServer::start();
	mock_repository(&server, "main");
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([]));
	});
	let failure = r#"{"message":"Validation Failed"}"#;
	let create = server.mock(|when, then| {
		when.method(Method::POST).path("/repos/acme/actions/pulls");
		then.status(422).body(failure);
	});
	let stamp = server.mock(|when, then| {
		when.method(Method::PATCH);
		then.json_body(pull_response());
	});
	let labels = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/issues/42/labels");
		then.status(200);
	});
	let auto_merge = server.mock(|when, then| {
		when.method(Method::POST).path("/graphql");
		then.status(200);
	});

	let outcome = publish_pull(&server, &release_pull_request()).await;
	assert!(
		matches!(&outcome, Err(GitHubAppError::Status("create pull request", status, body))
		if *status == reqwest::StatusCode::UNPROCESSABLE_ENTITY && body.as_str() == failure),
		"{outcome:?}"
	);
	create.assert_calls(1);
	stamp.assert_calls(0);
	labels.assert_calls(0);
	auto_merge.assert_calls(0);
}

#[tokio::test]
async fn a_failed_creation_stamp_has_explicit_recovery_and_cannot_be_adopted_on_retry() {
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut empty = server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([]));
	});
	let create = server.mock(|when, then| {
		when.method(Method::POST).path("/repos/acme/actions/pulls");
		then.status(201).json_body(pull_response());
	});
	let stamp = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/42");
		then.status(503).body("provider unavailable");
	});
	let labels = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/issues/42/labels");
		then.status(200);
	});
	let auto_merge = server.mock(|when, then| {
		when.method(Method::POST).path("/graphql");
		then.status(200);
	});
	let error = publish_pull(&server, &release_pull_request())
		.await
		.unwrap_err();
	assert!(
		matches!(error, GitHubAppError::ReleasePullRequestNeedsRecovery { ref url, ref source }
		if url == "https://github.com/acme/actions/pull/42"
		&& matches!(source.as_ref(), GitHubAppError::Status("update pull request", status, _) if *status == reqwest::StatusCode::SERVICE_UNAVAILABLE))
	);
	empty.delete();
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([pull_response()]));
	});
	assert!(matches!(
		publish_pull(&server, &release_pull_request()).await,
		Err(GitHubAppError::UnboundPullRequest)
	));
	create.assert_calls(1);
	stamp.assert_calls(1);
	labels.assert_calls(0);
	auto_merge.assert_calls(0);
}

#[tokio::test]
async fn retargeted_patch_responses_stop_before_labels_or_auto_merge() {
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut pull = pull_response();
	sign_pull(&mut pull, PR_BINDING_SECRET);
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([pull.clone()]));
	});
	pull["base"]["ref"] = "production".into();
	let update = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/42");
		then.json_body(pull);
	});
	let labels = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/issues/42/labels");
		then.status(200);
	});
	let auto_merge = server.mock(|when, then| {
		when.method(Method::POST).path("/graphql");
		then.status(200);
	});
	assert!(matches!(
		publish_pull(&server, &release_pull_request()).await,
		Err(GitHubAppError::UnboundPullRequest)
	));
	update.assert_calls(1);
	labels.assert_calls(0);
	auto_merge.assert_calls(0);
}

/// A release request touching `count` files, every tenth one deleted.
fn release_tree_request(count: usize) -> HostedCommitRequest {
	HostedCommitRequest {
		files: (0..count)
			.map(|index| {
				HostedCommitFile {
					path: format!("crates/crate_{index}/changelog.md"),
					content: (index % 10 != 0).then(|| format!("# crate_{index}")),
				}
			})
			.collect(),
		..release_commit_request(RELEASE_BRANCH, Some("main"))
	}
}

async fn build_release_tree(
	server: &MockServer,
	request: &HostedCommitRequest,
	inline_bytes: usize,
) -> Result<String, GitHubAppError> {
	create_release_tree(
		&reqwest::Client::new(),
		&server.base_url(),
		"installation-token",
		request,
		inline_bytes,
	)
	.await
}

#[tokio::test]
async fn release_tree_inlines_a_large_release_in_one_request() {
	let server = MockServer::start();
	let blobs = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/blobs");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "unexpected-blob" }));
	});
	let tree = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/trees")
			.json_body_includes(r#"{ "base_tree": "base-sha" }"#)
			.is_true(|request| {
				let body: serde_json::Value =
					serde_json::from_slice(request.body_ref()).unwrap_or_default();
				let entries = body["tree"].as_array().cloned().unwrap_or_default();
				entries.len() == 150
					&& entries[1]["content"] == "# crate_1"
					&& entries[10]["sha"].is_null()
					&& entries[10].get("content").is_none()
			});
		then.status(201)
			.json_body(serde_json::json!({ "sha": "tree-sha" }));
	});

	let result = build_release_tree(
		&server,
		&release_tree_request(150),
		RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
	)
	.await;

	assert_eq!(result.unwrap(), "tree-sha");
	blobs.assert_calls(0);
	tree.assert_calls(1);
}

#[tokio::test]
async fn release_tree_chains_requests_past_the_inline_budget() {
	let server = MockServer::start();
	let first = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/trees")
			.json_body(serde_json::json!({
				"base_tree": "base-sha",
				"tree": [
					{ "path": "crates/crate_0/changelog.md", "mode": "100644", "type": "blob", "sha": null },
				],
			}));
		then.status(201)
			.json_body(serde_json::json!({ "sha": "partial-tree" }));
	});
	let second = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/trees")
			.json_body(serde_json::json!({
				"base_tree": "partial-tree",
				"tree": [
					{ "path": "crates/crate_1/changelog.md", "mode": "100644", "type": "blob", "content": "# crate_1" },
				],
			}));
		then.status(201)
			.json_body(serde_json::json!({ "sha": "tree-sha" }));
	});

	let result = build_release_tree(&server, &release_tree_request(2), 30).await;

	assert_eq!(result.unwrap(), "tree-sha");
	first.assert();
	second.assert();
}

#[tokio::test]
async fn release_tree_without_files_still_creates_a_tree() {
	let server = MockServer::start();
	let tree = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/trees")
			.json_body(serde_json::json!({ "base_tree": "base-sha", "tree": [] }));
		then.status(201)
			.json_body(serde_json::json!({ "sha": "tree-sha" }));
	});

	let result = build_release_tree(
		&server,
		&release_tree_request(0),
		RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
	)
	.await;

	assert_eq!(result.unwrap(), "tree-sha");
	tree.assert();
}

#[tokio::test]
async fn release_tree_reports_tree_failures() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/trees");
		then.status(403).body(
			r#"{"message":"You have exceeded a secondary rate limit and have been temporarily blocked from content creation."}"#,
		);
	});

	let result = build_release_tree(
		&server,
		&release_tree_request(3),
		RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
	)
	.await;

	assert!(
		matches!(
			&result,
			Err(GitHubAppError::Status("create tree", status, body))

				if *status == reqwest::StatusCode::FORBIDDEN && body.contains("secondary rate limit")
		),
		"{result:?}"
	);
}

#[test]
fn cut_and_sync_branch_allowlists_accept_only_owned_patterns() {
	assert!(super::is_release_branch_name("monochange/release"));
	assert!(super::is_release_branch_name("monochange/release/release"));
	assert!(super::is_release_branch_name("monochange/release/v0.22.0"));
	assert!(super::is_release_branch_name("monochange/sync-release"));
	assert!(!super::is_release_branch_name("main"));
	assert!(!super::is_release_branch_name("release/v0.22.0"));
	assert!(!super::is_release_branch_name("feature/work"));

	assert!(super::is_cut_base_branch_name("release/v0.22.0"));
	assert!(super::is_cut_base_branch_name("releases/v0.22.0"));
	assert!(super::is_cut_base_branch_name("monochange/release/v0.22.0"));
	assert!(!super::is_cut_base_branch_name("main"));
	assert!(!super::is_cut_base_branch_name("release/"));
	assert!(!super::is_cut_base_branch_name("feature/work"));
}

#[tokio::test]
async fn cut_release_commit_allows_base_ancestor_and_creates_cut_base_ref() {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, None);
	mock_branch(&server, cut_base, None);
	mock_branch(&server, "main", Some("newer-main-sha"));
	let compare = server.mock(|when, then| {
		when.method(Method::GET).path(format!(
			"/repos/acme/actions/compare/{BASE_COMMIT}...newer-main-sha"
		));
		then.status(200)
			.json_body(serde_json::json!({ "status": "ahead" }));
	});
	mock_commit_writes(&server);
	let create_cut_base = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs")
			.json_body(serde_json::json!({
				"ref": format!("refs/heads/{cut_base}"),
				"sha": BASE_COMMIT,
			}));
		then.status(201).json_body(serde_json::json!({}));
	});
	let create_head = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs")
			.json_body(serde_json::json!({
				"ref": format!("refs/heads/{cut_head}"),
				"sha": RELEASE_COMMIT,
			}));
		then.status(201).json_body(serde_json::json!({}));
	});

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());
	request.allow_base_ancestor = true;

	let (sha, verified, _) = create_commit(&server, &request).await.unwrap();
	assert_eq!(sha, RELEASE_COMMIT);
	assert!(verified);
	compare.assert();
	create_cut_base.assert();
	create_head.assert();
}

#[tokio::test]
async fn frozen_cut_requires_a_named_base_branch_before_writing() {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, None);
	let writes = mock_commit_writes(&server);
	let refs = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(201);
	});

	let mut request = release_commit_request(cut_head, None);
	request.cut_base_branch = Some(cut_base.to_string());
	request.allow_base_ancestor = true;

	let error = create_commit(&server, &request).await.unwrap_err();
	assert!(
		matches!(&error, GitHubAppError::CutBaseRequiresBase(branch) if branch == cut_base),
		"{error}"
	);
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	refs.assert_calls(0);
}

#[tokio::test]
async fn frozen_cut_rejects_a_release_branch_as_its_source_base() {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, None);
	let writes = mock_commit_writes(&server);
	let refs = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(201);
	});

	let mut request = release_commit_request(cut_head, Some("monochange/release/other"));
	request.cut_base_branch = Some(cut_base.to_string());

	let error = create_commit(&server, &request).await.unwrap_err();
	assert!(
		matches!(
			&error,
			GitHubAppError::InvalidCutBase(cut, base)
				if cut == cut_base && base == "monochange/release/other"
		),
		"{error}"
	);
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	refs.assert_calls(0);
}

#[rstest]
#[case::no_active_head(None)]
#[case::unrelated_active_head(Some("active-release-sha"))]
#[tokio::test]
async fn unrelated_cut_base_tip_is_not_replaced(#[case] release_head: Option<&str>) {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, release_head);
	mock_branch(&server, cut_base, Some("unrelated-sha"));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	let to_base = mock_compare(&server, "unrelated-sha", BASE_COMMIT, "diverged");
	let from_base = mock_compare(&server, BASE_COMMIT, "unrelated-sha", "diverged");
	let to_head = release_head.map(|head| mock_compare(&server, "unrelated-sha", head, "diverged"));
	let writes = mock_commit_writes(&server);
	let refs = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(201);
	});
	let update_cut = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(format!("/repos/acme/actions/git/refs/heads/{cut_base}"));
		then.status(200);
	});

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());

	let error = create_commit(&server, &request).await.unwrap_err();
	assert!(
		matches!(
			&error,
			GitHubAppError::CutBaseConflict(branch, actual, requested)
				if branch == cut_base && actual == "unrelated-sha" && requested == BASE_COMMIT
		),
		"{error}"
	);
	to_base.assert();
	from_base.assert();
	if let Some(to_head) = to_head {
		to_head.assert();
	}
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	refs.assert_calls(0);
	update_cut.assert_calls(0);
}

#[tokio::test]
async fn verified_same_cut_refresh_replaces_the_cut_base_after_rebase() {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, Some("old-release-sha"));
	mock_branch(&server, cut_base, Some("old-cut-base"));
	mock_branch(&server, "main", Some("rebased-main-sha"));
	let base_compare = mock_compare(&server, BASE_COMMIT, "rebased-main-sha", "ahead");
	let cut_to_base = mock_compare(&server, "old-cut-base", BASE_COMMIT, "diverged");
	let base_to_cut = mock_compare(&server, BASE_COMMIT, "old-cut-base", "diverged");
	let cut_to_head = mock_compare(&server, "old-cut-base", "old-release-sha", "ahead");
	mock_release_records(&server, "old-cut-base", "earlier-records");
	mock_release_records(&server, "old-release-sha", "own-records");
	mock_commit_writes(&server);
	let update_cut = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(format!("/repos/acme/actions/git/refs/heads/{cut_base}"))
			.json_body(serde_json::json!({ "sha": BASE_COMMIT, "force": true }));
		then.status(200);
	});
	let release_compare = mock_compare(&server, "old-release-sha", RELEASE_COMMIT, "diverged");
	let update_head = mock_branch_update(&server, cut_head, true);

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());
	request.allow_base_ancestor = true;

	let (sha, verified, _) = create_commit(&server, &request).await.unwrap();
	assert_eq!(sha, RELEASE_COMMIT);
	assert!(verified);
	base_compare.assert();
	cut_to_base.assert();
	base_to_cut.assert();
	cut_to_head.assert();
	release_compare.assert();
	update_cut.assert();
	update_head.assert();
}

/// Serve `commit` with `records` as its `.monochange/releases` tree.
fn mock_release_records(server: &MockServer, commit: &str, records: &str) {
	let (root, monochange) = (format!("{commit}-root"), format!("{commit}-monochange"));

	for (path, body) in [
		(
			format!("commits/{commit}"),
			serde_json::json!({ "tree": { "sha": root } }),
		),
		(
			format!("trees/{root}"),
			serde_json::json!({ "tree": [{ "path": ".monochange", "sha": monochange, "type": "tree" }] }),
		),
		(
			format!("trees/{monochange}"),
			serde_json::json!({ "tree": [{ "path": "releases", "sha": records, "type": "tree" }] }),
		),
	] {
		server.mock(|when, then| {
			when.method(Method::GET)
				.path(format!("/repos/acme/actions/git/{path}"));
			then.json_body(body);
		});
	}
}

/// `main` moved after the cut was merged, so the release commit is neither ahead
/// of nor behind the new base commit.
#[rstest]
#[case::release_commit_is_the_head("merged-release", "merged-release")]
#[case::head_got_another_commit("merged-release", "later-head")]
#[tokio::test]
async fn a_merged_cut_base_is_not_replaced(#[case] merged: &str, #[case] release_head: &str) {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, Some(release_head));
	mock_branch(&server, cut_base, Some(merged));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	mock_compare(&server, merged, BASE_COMMIT, "diverged");
	mock_compare(&server, BASE_COMMIT, merged, "diverged");
	mock_compare(&server, merged, release_head, "ahead");
	mock_release_records(&server, merged, "own-records");
	mock_release_records(&server, "later-head", "own-records");
	let writes = mock_commit_writes(&server);
	let updates = server.mock(|when, then| {
		when.method(Method::PATCH);
		then.status(200);
	});

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());

	let error = create_commit(&server, &request).await.unwrap_err();
	assert!(
		matches!(
			&error,
			GitHubAppError::CutAlreadyMerged(branch, commit)
				if branch == cut_base && commit == merged
		),
		"{error}"
	);
	writes.commit.assert_calls(0);
	updates.assert_calls(0);
}

#[rstest]
#[case::merged(Some("old-release-sha"), "old-release-sha")]
#[case::deleted(None, "a deleted branch")]
#[tokio::test]
async fn a_cut_base_that_moves_during_the_commit_is_not_replaced(
	#[case] moved_to: Option<&'static str>,
	#[case] reported: &str,
) {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, Some("old-release-sha"));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	let reads = std::sync::atomic::AtomicUsize::new(0);
	server.mock(|when, then| {
		when.method(Method::GET)
			.path(format!("/repos/acme/actions/git/ref/heads/{cut_base}"));
		then.respond_with(move |_| {
			let is_first = reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
			let sha = if is_first {
				Some("old-cut-base")
			} else {
				moved_to
			};

			httpmock::HttpMockResponse::builder()
				.status(if sha.is_some() { 200 } else { 404 })
				.header("content-type", "application/json")
				.body(serde_json::json!({ "object": { "sha": sha } }).to_string())
				.build()
		});
	});
	mock_compare(&server, "old-cut-base", BASE_COMMIT, "diverged");
	mock_compare(&server, BASE_COMMIT, "old-cut-base", "diverged");
	mock_compare(&server, "old-cut-base", "old-release-sha", "ahead");
	mock_compare(&server, "old-release-sha", RELEASE_COMMIT, "diverged");
	mock_release_records(&server, "old-cut-base", "earlier-records");
	mock_release_records(&server, "old-release-sha", "own-records");
	mock_commit_writes(&server);
	let updates = server.mock(|when, then| {
		when.method(Method::PATCH);
		then.status(200);
	});

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());

	let error = create_commit(&server, &request).await.unwrap_err();
	assert!(
		matches!(
			&error,
			GitHubAppError::CutBaseConflict(branch, actual, requested)
				if branch == cut_base && actual == reported && requested == BASE_COMMIT
		),
		"{error}"
	);
	updates.assert_calls(0);
}

#[tokio::test]
async fn advancing_cut_base_keeps_the_hosted_fast_forward_check() {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, None);
	mock_branch(&server, cut_base, Some("old-cut-base"));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	let ancestry = mock_compare(&server, "old-cut-base", BASE_COMMIT, "ahead");
	mock_commit_writes(&server);
	let update_cut = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(format!("/repos/acme/actions/git/refs/heads/{cut_base}"))
			.json_body(serde_json::json!({ "sha": BASE_COMMIT, "force": false }));
		then.status(200);
	});
	let create_head = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs")
			.json_body(serde_json::json!({
				"ref": format!("refs/heads/{cut_head}"),
				"sha": RELEASE_COMMIT,
			}));
		then.status(201);
	});

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());
	request.allow_base_ancestor = true;

	create_commit(&server, &request).await.unwrap();
	ancestry.assert();
	update_cut.assert();
	create_head.assert();
}

#[tokio::test]
async fn stale_run_cannot_roll_the_cut_base_back() {
	let server = MockServer::start();
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, Some("newer-release-sha"));
	mock_branch(&server, cut_base, Some("newer-cut-base"));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	let to_base = mock_compare(&server, "newer-cut-base", BASE_COMMIT, "behind");
	let from_base = mock_compare(&server, BASE_COMMIT, "newer-cut-base", "ahead");
	let writes = mock_commit_writes(&server);
	let update_cut = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(format!("/repos/acme/actions/git/refs/heads/{cut_base}"));
		then.status(200);
	});

	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());

	let error = create_commit(&server, &request).await.unwrap_err();
	assert!(
		matches!(
			&error,
			GitHubAppError::CutBaseConflict(branch, actual, requested)
				if branch == cut_base && actual == "newer-cut-base" && requested == BASE_COMMIT
		),
		"{error}"
	);
	to_base.assert();
	from_base.assert();
	writes.blob.assert_calls(0);
	writes.tree.assert_calls(0);
	writes.commit.assert_calls(0);
	update_cut.assert_calls(0);
}

#[tokio::test]
async fn integrated_parent_keeps_the_hosted_fast_forward_check() {
	let server = MockServer::start();
	let previous = "previous-release-sha";
	mock_repository(&server, "main");
	mock_branch(&server, RELEASE_BRANCH, Some(previous));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/commits")
			.json_body(serde_json::json!({
				"message": "chore(release): prepare release",
				"tree": "tree-sha",
				"parents": [BASE_COMMIT, previous],
			}));
		then.status(201).json_body(serde_json::json!({
			"sha": RELEASE_COMMIT,
			"verification": { "verified": true, "reason": "valid" },
		}));
	});
	let integrated = mock_compare(&server, previous, RELEASE_COMMIT, "ahead");
	let update = mock_branch_update(&server, RELEASE_BRANCH, false);

	let mut request = release_commit_request(RELEASE_BRANCH, Some("main"));
	request.files.clear();
	request.tree = Some("tree-sha".to_string());
	request.additional_parents = vec![previous.to_string()];

	let (sha, verified, _) = create_commit(&server, &request).await.unwrap();
	assert_eq!(sha, RELEASE_COMMIT);
	assert!(verified);
	integrated.assert();
	update.assert();
}

#[tokio::test]
async fn sync_merge_pr_commit_passes_additional_parents_to_github() {
	let server = MockServer::start();
	let sync_head = "monochange/sync-release";
	let extra_parent = "1111111111111111111111111111111111111111";
	mock_repository(&server, "main");
	mock_branch(&server, sync_head, None);
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/trees");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "tree-sha" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path(format!("/repos/acme/actions/git/commits/{BASE_COMMIT}"));
		then.status(200)
			.json_body(serde_json::json!({ "tree": { "sha": "base-tree-sha" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/git/trees/base-tree-sha");
		then.status(200)
			.json_body(serde_json::json!({ "tree": [], "truncated": false }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/git/trees/tree-sha");
		then.status(200)
			.json_body(serde_json::json!({ "tree": [], "truncated": false }));
	});
	let commit = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/commits")
			.json_body(serde_json::json!({
				"message": "chore(release): prepare release",
				"tree": "tree-sha",
				"parents": [BASE_COMMIT, extra_parent],
			}));
		then.status(201).json_body(serde_json::json!({
			"sha": RELEASE_COMMIT,
			"verification": { "verified": true, "reason": "valid" },
		}));
	});
	let create_head = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs")
			.json_body(serde_json::json!({
				"ref": format!("refs/heads/{sync_head}"),
				"sha": RELEASE_COMMIT,
			}));
		then.status(201).json_body(serde_json::json!({}));
	});

	let mut request = release_commit_request(sync_head, Some("main"));
	request.additional_parents = vec![extra_parent.to_string()];
	request.allow_base_ancestor = true;

	let (sha, verified, _) = create_commit(&server, &request).await.unwrap();
	assert_eq!(sha, RELEASE_COMMIT);
	assert!(verified);
	commit.assert();
	create_head.assert();
}

#[tokio::test]
async fn banner_only_updates_existing_signed_pull_request_body_and_reports_missing_or_failed_patch()
{
	// 1. Existing signed PR gets only its body patched with the signed binding preserved.
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut request = release_pull_request();
	request.head_branch = "monochange/release/v0.22.0".to_string();
	request.base_branch = "release/v0.22.0".to_string();
	request.body = "<!-- banner -->\nUpdated status".to_string();
	let mut existing = cut_pull_response(42, &request.head_branch, &request.base_branch);
	sign_pull(&mut existing, PR_BINDING_SECRET);
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([existing.clone()]));
	});
	let mut updated = existing.clone();
	updated["body"] = serde_json::Value::String(request.body.clone());
	sign_pull(&mut updated, PR_BINDING_SECRET);
	let patch = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/42");
		then.status(200).json_body(updated);
	});

	let (number, op, url) = publish_cut_pull(
		&server,
		&request,
		PublishPullRequestOptions {
			banner_only: true,
			supersede_pr_number: None,
		},
	)
	.await
	.unwrap();
	assert_eq!(number, 42);
	assert_eq!(op, monochange_core::SourceChangeRequestOperation::Updated);
	assert_eq!(url, "https://github.com/acme/actions/pull/42");
	patch.assert();

	// 2. Missing open PR fails with 404.
	let missing_server = MockServer::start();
	mock_repository(&missing_server, "main");
	missing_server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([]));
	});
	let missing_err = publish_cut_pull(
		&missing_server,
		&request,
		PublishPullRequestOptions {
			banner_only: true,
			supersede_pr_number: None,
		},
	)
	.await
	.unwrap_err();
	assert!(
		matches!(
			&missing_err,
			GitHubAppError::Status("update pull request status banner", status, body)
				if *status == reqwest::StatusCode::NOT_FOUND && body.contains("no open pull request")
		),
		"{missing_err}"
	);

	// 3. GitHub PATCH failure is surfaced.
	let fail_server = MockServer::start();
	mock_repository(&fail_server, "main");
	fail_server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([existing]));
	});
	fail_server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/42");
		then.status(502).body("bad gateway");
	});
	let patch_err = publish_cut_pull(
		&fail_server,
		&request,
		PublishPullRequestOptions {
			banner_only: true,
			supersede_pr_number: None,
		},
	)
	.await
	.unwrap_err();
	assert!(
		matches!(
			&patch_err,
			GitHubAppError::Status("update pull request status banner", status, _)
				if *status == reqwest::StatusCode::BAD_GATEWAY
		),
		"{patch_err}"
	);
}

#[tokio::test]
async fn cut_base_commit_validation_covers_unchanged_missing_moved_and_ref_write_errors() {
	let cut_head = "monochange/release/v0.22.0";
	let cut_base = "release/v0.22.0";

	// 1. Cut base already pointing at base_commit is Unchanged (no cut-base PATCH/POST).
	let server = MockServer::start();
	mock_repository(&server, "main");
	mock_branch(&server, cut_head, None);
	mock_branch(&server, cut_base, Some(BASE_COMMIT));
	mock_branch(&server, "main", Some(BASE_COMMIT));
	mock_commit_writes(&server);
	let create_head = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs")
			.json_body(serde_json::json!({
				"ref": format!("refs/heads/{cut_head}"),
				"sha": RELEASE_COMMIT,
			}));
		then.status(201);
	});
	let mut request = release_commit_request(cut_head, Some("main"));
	request.cut_base_branch = Some(cut_base.to_string());
	let (sha, verified, _) = create_commit(&server, &request).await.unwrap();
	assert_eq!(sha, RELEASE_COMMIT);
	assert!(verified);
	create_head.assert();

	// 2. Cut base matching base_branch is rejected as InvalidReleaseBranch.
	let invalid_server = MockServer::start();
	mock_repository(&invalid_server, "main");
	let mut invalid_request = release_commit_request(cut_head, Some(cut_base));
	invalid_request.cut_base_branch = Some(cut_base.to_string());
	assert!(matches!(
		create_commit(&invalid_server, &invalid_request).await,
		Err(GitHubAppError::InvalidReleaseBranch(branch)) if branch == cut_base
	));

	// 3. Missing base branch returns 404.
	let missing_base_server = MockServer::start();
	mock_repository(&missing_base_server, "main");
	mock_branch(&missing_base_server, cut_head, None);
	mock_branch(&missing_base_server, "main", None);
	let missing_err = create_commit(&missing_base_server, &request)
		.await
		.unwrap_err();
	assert!(
		matches!(
			&missing_err,
			GitHubAppError::Status("read base branch ref", status, body)
				if *status == reqwest::StatusCode::NOT_FOUND && body.contains("does not exist")
		),
		"{missing_err}"
	);

	// 4. Moved base branch without allow_base_ancestor returns BaseMoved.
	let moved_server = MockServer::start();
	mock_repository(&moved_server, "main");
	mock_branch(&moved_server, cut_head, None);
	mock_branch(&moved_server, "main", Some("moved-main-sha"));
	let moved_err = create_commit(&moved_server, &request).await.unwrap_err();
	assert!(
		matches!(
			&moved_err,
			GitHubAppError::BaseMoved(branch, actual, expected)
				if branch == "main" && actual == "moved-main-sha" && expected == BASE_COMMIT
		),
		"{moved_err}"
	);

	// 5. Cut-base ref creation failure surfaces Status("create cut base branch ref", ...).
	let ref_fail_server = MockServer::start();
	mock_repository(&ref_fail_server, "main");
	mock_branch(&ref_fail_server, cut_head, None);
	mock_branch(&ref_fail_server, cut_base, None);
	mock_branch(&ref_fail_server, "main", Some(BASE_COMMIT));
	mock_commit_writes(&ref_fail_server);
	ref_fail_server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/git/refs");
		then.status(422).body("ref creation failed");
	});
	let ref_err = create_commit(&ref_fail_server, &request).await.unwrap_err();
	assert!(
		matches!(
			&ref_err,
			GitHubAppError::Status("create cut base branch ref", status, _)
				if *status == reqwest::StatusCode::UNPROCESSABLE_ENTITY
		),
		"{ref_err}"
	);

	// 6. Cut-base ref update failure surfaces Status("update cut base branch ref", ...).
	let patch_fail_server = MockServer::start();
	mock_repository(&patch_fail_server, "main");
	mock_branch(&patch_fail_server, cut_head, None);
	mock_branch(&patch_fail_server, cut_base, Some("old-cut-base"));
	mock_branch(&patch_fail_server, "main", Some(BASE_COMMIT));
	mock_compare(&patch_fail_server, "old-cut-base", BASE_COMMIT, "ahead");
	mock_commit_writes(&patch_fail_server);
	patch_fail_server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(format!("/repos/acme/actions/git/refs/heads/{cut_base}"));
		then.status(500).body("ref update failed");
	});
	let patch_err = create_commit(&patch_fail_server, &request)
		.await
		.unwrap_err();
	assert!(
		matches!(
			&patch_err,
			GitHubAppError::Status("update cut base branch ref", status, _)
				if *status == reqwest::StatusCode::INTERNAL_SERVER_ERROR
		),
		"{patch_err}"
	);
}

#[rstest]
#[case::read_failed(500, 201, 200, "read superseded pull request")]
#[case::comment_failed(200, 502, 200, "comment on superseded pull request")]
#[case::close_failed(200, 201, 503, "close superseded pull request")]
#[tokio::test]
async fn supersede_verified_pull_request_reports_github_api_errors(
	#[case] read_status: u16,
	#[case] comment_status: u16,
	#[case] close_status: u16,
	#[case] expected_op: &str,
) {
	let server = MockServer::start();
	mock_repository(&server, "main");
	let mut request = release_pull_request();
	request.head_branch = "monochange/release/v0.23.0".to_string();
	request.base_branch = "release/v0.23.0".to_string();
	request.labels.clear();
	request.auto_merge = false;
	let new = cut_pull_response(43, &request.head_branch, &request.base_branch);
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/actions/pulls");
		then.json_body(serde_json::json!([]));
	});
	server.mock(|when, then| {
		when.method(Method::POST).path("/repos/acme/actions/pulls");
		then.status(201).json_body(new.clone());
	});
	let mut signed_new = new;
	sign_pull(&mut signed_new, PR_BINDING_SECRET);
	server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/43");
		then.json_body(signed_new);
	});
	let mut old = cut_pull_response(42, "monochange/release/v0.22.0", "release/v0.22.0");
	sign_pull(&mut old, PR_BINDING_SECRET);
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/actions/pulls/42");
		if read_status == 200 {
			then.status(200).json_body(old);
		} else {
			then.status(read_status).body("read error");
		}
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/actions/issues/42/comments");
		then.status(comment_status).body("comment error");
	});
	server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/actions/pulls/42");
		then.status(close_status).body("close error");
	});

	let error = publish_cut_pull(
		&server,
		&request,
		PublishPullRequestOptions {
			banner_only: false,
			supersede_pr_number: Some(42),
		},
	)
	.await
	.unwrap_err();
	assert!(
		matches!(&error, GitHubAppError::Status(op, _, _) if *op == expected_op),
		"expected {expected_op}, got {error}"
	);
}

#[tokio::test]
async fn installation_token_and_requested_permissions_reuse_auth_cache() {
	let server = MockServer::start();
	let far_future = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
	let soon_expiring = (chrono::Utc::now() + chrono::Duration::seconds(60)).to_rfc3339();
	let app_mock = server.mock(|when, then| {
		when.method(Method::GET).path("/app");
		then.status(200).json_body(serde_json::json!({
			"slug": "monochange",
			"permissions": {"actions": "write", "contents": "write"}
		}));
	});
	let token_1001 = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/app/installations/1001/access_tokens");
		then.status(201).json_body(serde_json::json!({
			"token": "ghs_cached_1001",
			"expires_at": far_future,
		}));
	});
	let token_1002 = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/app/installations/1002/access_tokens");
		then.status(201).json_body(serde_json::json!({
			"token": "ghs_short_1002",
			"expires_at": soon_expiring,
		}));
	});

	let client_auth = auth(&server);
	let http = reqwest::Client::new();

	// installation_url populates both the URL and requested_permissions from one /app call.
	assert_eq!(
		client_auth.installation_url(&http).await.unwrap(),
		"https://github.com/apps/monochange/installations/new"
	);
	assert_eq!(
		client_auth.requested_permissions(&http).await.unwrap(),
		levels(&[("actions", "write"), ("contents", "write")])
	);
	assert_eq!(
		client_auth.requested_permissions(&http).await.unwrap(),
		levels(&[("actions", "write"), ("contents", "write")])
	);
	app_mock.assert_calls(1);

	// Repeated installation_token calls within expiry buffer reuse the cached token.
	assert_eq!(
		client_auth.installation_token(&http, 1001).await.unwrap(),
		"ghs_cached_1001"
	);
	assert_eq!(
		client_auth.installation_token(&http, 1001).await.unwrap(),
		"ghs_cached_1001"
	);
	token_1001.assert_calls(1);

	// Tokens already inside the 5-minute expiry safety buffer are not cached.
	assert_eq!(
		client_auth.installation_token(&http, 1002).await.unwrap(),
		"ghs_short_1002"
	);
	assert_eq!(
		client_auth.installation_token(&http, 1002).await.unwrap(),
		"ghs_short_1002"
	);
	token_1002.assert_calls(2);
}
