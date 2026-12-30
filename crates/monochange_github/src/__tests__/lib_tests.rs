#![allow(clippy::disallowed_methods)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use httpmock::Method::GET;
use httpmock::Method::PATCH;
use httpmock::Method::POST;
use httpmock::MockServer;
use insta::assert_json_snapshot;
use insta::assert_snapshot;
use monochange_core::ChangesetContext;
use monochange_core::ChangesetRevision;
use monochange_core::CommitMessage;
use monochange_core::HostedActorRef;
use monochange_core::HostedActorSourceKind;
use monochange_core::HostedCommitRef;
use monochange_core::HostedIssueRef;
use monochange_core::HostedIssueRelationshipKind;
use monochange_core::HostedSourceAdapter;
use monochange_core::HostingCapabilities;
use monochange_core::HostingProviderKind;
use monochange_core::MonochangeError;
use monochange_core::PreparedChangeset;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseNotesSource;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseManifestChangelog;
use monochange_core::ReleaseManifestPlan;
use monochange_core::ReleaseManifestTarget;
use monochange_core::ReleaseNotesDocument;
use monochange_core::ReleaseNotesSection;
use monochange_core::ReleaseOwnerKind;
use monochange_core::RetargetOperation;
use monochange_core::RetargetProviderOperation;
use monochange_core::RetargetTagResult;
use monochange_core::SourceCapabilities;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::VersionFormat;
use monochange_test_helpers::git;
use monochange_test_helpers::git_output;
use regex::Regex;
use tempfile::tempdir;

use super::*;

pub(super) fn github_runtime() -> MonochangeResult<tokio::runtime::Runtime> {
	tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.map_err(|error| MonochangeError::Io(format!("failed to build GitHub runtime: {error}")))
}

fn must_ok<T, E: std::fmt::Display>(result: Result<T, E>, context: &str) -> T {
	match result {
		Ok(value) => value,
		Err(error) => panic!("{context}: {error}"),
	}
}

#[test]
fn git_blob_mode_uses_regular_file_mode() {
	let directory = must_ok(tempdir(), "create temporary directory");
	let file_path = directory.path().join("regular.txt");
	must_ok(fs::write(&file_path, "content"), "write regular file");
	let metadata = must_ok(fs::metadata(&file_path), "read regular file metadata");

	assert_eq!(git_blob_mode(&metadata), "100644");
}

#[cfg(unix)]
#[test]
fn git_blob_mode_detects_executable_files() {
	use std::os::unix::fs::PermissionsExt;

	let directory = must_ok(tempdir(), "create temporary directory");
	let file_path = directory.path().join("script.sh");
	must_ok(
		fs::write(&file_path, "#!/usr/bin/env bash\n"),
		"write executable file",
	);
	let mut permissions =
		must_ok(fs::metadata(&file_path), "read executable file metadata").permissions();
	permissions.set_mode(0o755);
	must_ok(
		fs::set_permissions(&file_path, permissions),
		"mark file executable",
	);
	let metadata = must_ok(fs::metadata(&file_path), "read executable file metadata");

	assert_eq!(git_blob_mode(&metadata), "100755");
}

#[test]
fn must_ok_panics_on_errors() {
	assert!(std::panic::catch_unwind(|| must_ok::<(), _>(Err("boom"), "context")).is_err());
}

#[test]
fn comment_released_issues_with_client_closes_skipped_existing_issues_when_plan_close_is_true() {
	let server = MockServer::start();
	let list_issue_seven_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				r#"[{"html_url":"https://example.com/issues/7#comment-1","body":"Released in v1.2.0."}]"#,
			);
	});
	let close_issue_seven = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/7");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let plans = vec![GitHubIssueCommentPlan {
		repository: "ifiokjr/monochange".to_string(),
		issue_id: "#7".to_string(),
		issue_url: Some("https://example.com/issues/7".to_string()),
		body: "Released in v1.2.0.".to_string(),
		close: true,
	}];
	let outcomes = temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				comment_released_issues_with_client(&client, &github, &plans).await
			})
			.unwrap_or_else(|error| panic!("comment released issues: {error}"))
	});
	list_issue_seven_comments.assert();
	close_issue_seven.assert();

	assert!(outcomes.iter().any(|outcome| {
		outcome.issue_id == "#7"
			&& outcome.operation == GitHubIssueCommentOperation::SkippedExisting
	}));
}

#[test]
fn build_release_requests_uses_matching_monochange_changelog_bodies() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let manifest = sample_manifest();

	let requests = build_release_requests(&github, &manifest);

	assert_eq!(requests.len(), 1);
	let request = requests
		.first()
		.unwrap_or_else(|| panic!("expected request"));
	assert_json_snapshot!(
		"build_release_requests_uses_matching_monochange_changelog_bodies__request",
		serde_json::json!({
			"repository": request.repository,
			"tag_name": request.tag_name,
			"name": request.name,
			"body": "[multiline text]",
			"generate_release_notes": request.generate_release_notes,
		})
	);
	assert_snapshot!(
		"build_release_requests_uses_matching_monochange_changelog_bodies__request_body",
		request
			.body
			.as_deref()
			.unwrap_or_else(|| panic!("expected body"))
	);
}

#[test]
fn build_release_requests_can_defer_to_github_generated_notes() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings {
			source: ProviderReleaseNotesSource::GitHubGenerated,
			generate_notes: true,
			..ProviderReleaseSettings::default()
		},
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let manifest = sample_manifest();

	let requests = build_release_requests(&github, &manifest);

	assert_eq!(requests.len(), 1);
	let request = requests
		.first()
		.unwrap_or_else(|| panic!("expected request"));
	assert_eq!(request.body, None);
	assert!(request.generate_release_notes);
}

#[test]
fn github_source_capabilities_cover_github_automation_features() {
	assert_eq!(
		source_capabilities(),
		SourceCapabilities {
			draft_releases: true,
			prereleases: true,
			generated_release_notes: true,
			auto_merge_change_requests: true,
			released_issue_comments: true,
			requires_host: false,
		}
	);
}

#[test]
fn github_url_helpers_use_source_configuration_coordinates() {
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};

	temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		assert_eq!(
			github_pull_request_url(&source, 42),
			"https://example.com/ifiokjr/monochange/pull/42"
		);
		assert_eq!(
			github_issue_url(&source, 7),
			"https://example.com/ifiokjr/monochange/issues/7"
		);
	});
}

#[test]
fn validate_source_configuration_rejects_conflicting_release_note_modes() {
	let error = validate_source_configuration(&SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings {
			generate_notes: true,
			source: ProviderReleaseNotesSource::Monochange,
			..ProviderReleaseSettings::default()
		},
		pull_requests: ProviderMergeRequestSettings::default(),
	})
	.err()
	.unwrap_or_else(|| panic!("expected validation error"));
	assert!(
		error
			.to_string()
			.contains("[source.releases].generate_notes cannot be true")
	);
}

#[test]
fn comment_released_issues_with_client_closes_issues_when_plan_close_is_true() {
	let server = MockServer::start();
	let list_issue_seven_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_issue_seven_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"html_url":"https://example.com/issues/7#comment-1"}"#);
	});
	let close_issue_seven = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/7");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let _manifest = ReleaseManifest {
		command: "release".to_string(),
		dry_run: false,
		version: None,
		group_version: None,
		release_targets: vec![],
		released_packages: vec![],
		changed_files: vec![],
		changelogs: vec![],
		package_publications: vec![],
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![],
			groups: vec![],
			warnings: vec![],
			compatibility_evidence: vec![],
			unresolved_items: vec![],
		},
		deleted_changesets: vec![],
		changesets: vec![],
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	};
	let plans = vec![GitHubIssueCommentPlan {
		repository: "ifiokjr/monochange".to_string(),
		issue_id: "#7".to_string(),
		issue_url: Some("https://example.com/issues/7".to_string()),
		body: "Released in v1.2.0.".to_string(),
		close: true,
	}];
	let outcomes = temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				comment_released_issues_with_client(&client, &github, &plans).await
			})
			.unwrap_or_else(|error| panic!("comment released issues: {error}"))
	});

	list_issue_seven_comments.assert();
	create_issue_seven_comment.assert();
	close_issue_seven.assert();
	assert!(outcomes.iter().any(|outcome| {
		outcome.issue_id == "#7" && outcome.operation == GitHubIssueCommentOperation::Closed
	}));
}

#[test]
fn comment_released_issues_with_client_leaves_issue_open_when_plan_close_is_false() {
	let server = MockServer::start();
	let list_issue_seven_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_issue_seven_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"html_url":"https://example.com/issues/7#comment-1"}"#);
	});
	let close_issue_seven = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/7");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let plans = vec![GitHubIssueCommentPlan {
		repository: "ifiokjr/monochange".to_string(),
		issue_id: "#7".to_string(),
		issue_url: Some("https://example.com/issues/7".to_string()),
		body: "Released in v1.2.0.".to_string(),
		close: false,
	}];
	let outcomes = temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				comment_released_issues_with_client(&client, &github, &plans).await
			})
			.unwrap_or_else(|error| panic!("comment released issues: {error}"))
	});
	list_issue_seven_comments.assert();

	create_issue_seven_comment.assert();
	assert_eq!(
		close_issue_seven.calls(),
		0,
		"a close=false plan must never patch the issue state"
	);
	assert!(outcomes.iter().any(|outcome| {
		outcome.issue_id == "#7" && outcome.operation == GitHubIssueCommentOperation::Created
	}));
}

#[tokio::test(flavor = "multi_thread")]
async fn comment_released_issues_public_api_uses_source_configuration() {
	let server = MockServer::start();
	let list_issue_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_issue_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/issues/7#comment-1\"}");
	});
	let close_issue_seven = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/7");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut manifest = sample_manifest();
	manifest.changesets = vec![PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GitHub,
			host: Some("example.com".to_string()),
			capabilities: github_hosting_capabilities(),
			introduced: None,
			last_updated: None,
			related_issues: vec![HostedIssueRef {
				provider: HostingProviderKind::GitHub,
				host: Some("example.com".to_string()),
				id: "#7".to_string(),
				title: Some("Track release context".to_string()),
				url: Some("https://example.com/issues/7".to_string()),
				relationship: HostedIssueRelationshipKind::ClosedByReviewRequest,
			}],
		}),
	}];

	let outcomes = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_SERVER_URL", Some("https://example.com")),
		],
		comment_released_issues(&source, &manifest),
	)
	.await
	.unwrap_or_else(|error| panic!("comment released issues: {error}"));

	list_issue_comments.assert();
	create_issue_comment.assert();
	close_issue_seven.assert();
	assert_eq!(outcomes.len(), 1);
	assert_eq!(
		outcomes
			.first()
			.unwrap_or_else(|| panic!("expected one issue comment outcome"))
			.issue_id,
		"#7"
	);
	assert_eq!(
		outcomes
			.first()
			.unwrap_or_else(|| panic!("expected one issue comment outcome"))
			.operation,
		GitHubIssueCommentOperation::Closed
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn github_hosted_source_adapter_comments_released_issues() {
	let server = MockServer::start();
	let list_issue_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_issue_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/issues/7#comment-1\"}");
	});
	let close_issue_seven = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/7");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut manifest = sample_manifest();
	manifest.changesets = vec![PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GitHub,
			host: Some("example.com".to_string()),
			capabilities: github_hosting_capabilities(),
			introduced: None,
			last_updated: None,
			related_issues: vec![HostedIssueRef {
				provider: HostingProviderKind::GitHub,
				host: Some("example.com".to_string()),
				id: "#7".to_string(),
				title: Some("Track release context".to_string()),
				url: Some("https://example.com/issues/7".to_string()),
				relationship: HostedIssueRelationshipKind::ClosedByReviewRequest,
			}],
		}),
	}];

	let outcomes = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_SERVER_URL", Some("https://example.com")),
		],
		HOSTED_SOURCE_ADAPTER.comment_released_issues(&source, &manifest),
	)
	.await
	.unwrap_or_else(|error| panic!("adapter issue comments: {error}"));

	list_issue_comments.assert();
	create_issue_comment.assert();
	close_issue_seven.assert();
	assert_eq!(outcomes.len(), 1);
	assert_eq!(
		outcomes
			.first()
			.unwrap_or_else(|| panic!("expected one issue comment outcome"))
			.operation,
		GitHubIssueCommentOperation::Closed
	);
}

#[test]
fn build_release_requests_fall_back_to_minimal_release_bodies() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let manifest = ReleaseManifest {
		command: "release".to_string(),
		dry_run: true,
		version: None,
		group_version: None,
		release_targets: vec![ReleaseManifestTarget {
			id: "core".to_string(),
			kind: ReleaseOwnerKind::Package,
			version: "1.0.1".to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Namespaced,
			tag_name: "core/v1.0.1".to_string(),
			rendered_title: "test title".to_string(),
			rendered_changelog_title: "test changelog title".to_string(),
			floating_tags: Vec::new(),
			members: vec!["cargo:crates/core/Cargo.toml".to_string()],
		}],
		package_publications: vec![],
		released_packages: vec!["workflow-core".to_string()],
		changed_files: Vec::new(),
		changelogs: Vec::new(),
		changesets: Vec::new(),
		deleted_changesets: Vec::new(),
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![monochange_core::ReleaseManifestPlanDecision {
				package: "cargo:crates/core/Cargo.toml".to_string(),
				bump: monochange_core::BumpSeverity::Patch,
				trigger: "direct-change".to_string(),
				planned_version: Some("1.0.1".to_string()),
				reasons: vec!["fix race condition".to_string()],
				upstream_sources: vec!["cargo:crates/core/Cargo.toml".to_string()],
			}],
			groups: Vec::new(),
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	};

	let requests = build_release_requests(&github, &manifest);
	let request = requests
		.first()
		.unwrap_or_else(|| panic!("expected request"));

	assert_eq!(request.tag_name, "core/v1.0.1");
	assert_snapshot!(
		"build_release_requests_fall_back_to_minimal_release_bodies__body",
		request
			.body
			.as_deref()
			.unwrap_or_else(|| panic!("expected release body"))
	);
}

#[test]
fn build_release_requests_falls_back_to_tag_name_when_rendered_title_is_empty() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut manifest = sample_manifest();
	manifest.release_targets.first_mut().unwrap().rendered_title = String::new();

	let requests = build_release_requests(&github, &manifest);
	let request = requests
		.first()
		.unwrap_or_else(|| panic!("expected request"));

	assert_eq!(request.name, "v1.2.0");
}

#[test]
fn build_release_pull_request_request_renders_branch_and_body() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings {
			branch_prefix: "automation/release".to_string(),
			base: "develop".to_string(),
			title: "chore(release): prepare release".to_string(),
			labels: vec!["release".to_string(), "automated".to_string()],
			auto_merge: true,
			..ProviderMergeRequestSettings::default()
		},
	};
	let manifest = sample_manifest();

	let request = build_release_pull_request_request(&github, &manifest);

	assert_json_snapshot!(
		"build_release_pull_request_request_renders_branch_and_body__request",
		serde_json::json!({
			"repository": request.repository,
			"base_branch": request.base_branch,
			"head_branch": request.head_branch,
			"title": request.title,
			"commit_message": request.commit_message,
			"labels": request.labels,
			"auto_merge": request.auto_merge,
			"body": "[multiline text]",
		})
	);
	assert_snapshot!(
		"build_release_pull_request_request_renders_branch_and_body__body",
		request.body
	);
}

#[test]
fn build_release_pull_request_request_caps_the_body_at_the_github_limit() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut manifest = sample_manifest();
	// Give the target far more notes than the GitHub body limit allows.
	let entries = (0..1_500)
		.map(|index| {
			format!("entry {index} that is long enough to push the rendered body past the limit")
		})
		.collect::<Vec<_>>();
	manifest.changelogs = vec![github_release_changelog(
		"sdk",
		ReleaseOwnerKind::Group,
		vec![],
		vec![ReleaseNotesSection {
			title: "Features".to_string(),
			collapsed: false,
			entries,
		}],
		"",
	)];

	let request = build_release_pull_request_request(&github, &manifest);
	let truncation = request
		.body_truncation
		.unwrap_or_else(|| panic!("expected the body to be capped at the GitHub limit"));
	assert_eq!(truncation.max_chars, GITHUB_PULL_REQUEST_BODY_LIMIT);
	assert!(request.body.chars().count() <= truncation.max_chars);
	assert!(truncation.original_chars > truncation.max_chars);
	assert!(truncation.dropped_entries > 0);
	assert!(request.body.contains("## Prepared release"));
}

#[test]
fn build_release_pull_request_request_summary_style_omits_the_notes() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let manifest = sample_manifest();
	let mut summary_source = github.clone();
	summary_source.pull_requests.body_style =
		monochange_core::ProviderPullRequestBodyStyle::Summary;

	let full = build_release_pull_request_request(&github, &manifest);
	let summary = build_release_pull_request_request(&summary_source, &manifest);

	assert_eq!(summary.body_truncation, None);
	assert!(summary.body.chars().count() <= full.body.chars().count());
	assert!(summary.body.contains("## Prepared release"));
	assert!(summary.body.contains("## Full release notes"));
}

#[test]
fn build_release_pull_request_request_honours_a_configured_body_limit() {
	let mut github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut manifest = sample_manifest();
	let entries = (0..200)
		.map(|index| format!("entry {index} with a realistic length for a release note"))
		.collect::<Vec<_>>();
	manifest.changelogs = vec![github_release_changelog(
		"sdk",
		ReleaseOwnerKind::Group,
		vec![],
		vec![ReleaseNotesSection {
			title: "Features".to_string(),
			collapsed: false,
			entries,
		}],
		"",
	)];
	let unbounded = build_release_pull_request_request(&github, &manifest);
	assert!(unbounded.body.chars().count() > 5_000);
	github.pull_requests.max_body_chars = Some(5_000);

	let request = build_release_pull_request_request(&github, &manifest);
	let truncation = request
		.body_truncation
		.unwrap_or_else(|| panic!("expected the configured limit to apply"));
	assert_eq!(truncation.max_chars, 5_000);
	assert!(truncation.original_chars > 5_000);
	assert!(request.body.chars().count() <= 5_000);
}

#[test]
fn publish_release_requests_creates_release_via_octocrab() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.0");
		then.status(404)
			.header("content-type", "application/json")
			.body("{\"message\":\"Not Found\"}");
	});
	let create_release = server.mock(|when, then| {
		when.method(POST).path("/repos/ifiokjr/monochange/releases");
		then.status(201)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/releases/1\"}");
	});
	let request = sample_release_request();

	let outcomes = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_requests_with_client(&client, &[request]).await
		})
		.unwrap_or_else(|error| panic!("publish release: {error}"));

	release_lookup.assert();
	create_release.assert();
	assert_eq!(outcomes.len(), 1);
	let outcome = outcomes
		.first()
		.unwrap_or_else(|| panic!("expected release outcome"));
	assert_eq!(outcome.operation, GitHubReleaseOperation::Created);
	assert_eq!(
		outcome.url.as_deref(),
		Some("https://example.com/releases/1")
	);
}

#[test]
fn publish_release_requests_updates_existing_release_via_octocrab() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.0");
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"id\":42}");
	});
	let update_release = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/releases/42");
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/releases/42\"}");
	});
	let request = sample_release_request();

	let outcomes = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_requests_with_client(&client, &[request]).await
		})
		.unwrap_or_else(|error| panic!("publish release: {error}"));

	release_lookup.assert();
	update_release.assert();
	let outcome = outcomes
		.first()
		.unwrap_or_else(|| panic!("expected release outcome"));
	assert_eq!(outcome.operation, GitHubReleaseOperation::Updated);
	assert_eq!(
		outcome.url.as_deref(),
		Some("https://example.com/releases/42")
	);
}

/// GitHub generates notes only for a new release, so sending a body with only
/// the marker would replace the generated notes of an existing one.
#[test]
fn updating_a_release_with_generated_notes_keeps_its_body() {
	let marker = r#"<!-- monochange:release-meta {"cohort":"sdk","pull_requests":[12]} -->"#;
	let notes = format!("A fix\n\n{marker}");

	for (body, expected) in [(marker, None), (notes.as_str(), Some(notes.as_str()))] {
		let server = MockServer::start();
		server.mock(|when, then| {
			when.method(GET)
				.path("/repos/ifiokjr/monochange/releases/tags/v1.2.0");
			then.status(200)
				.header("content-type", "application/json")
				.body("{\"id\":42}");
		});
		let update_release = server.mock(|when, then| {
			when.method(PATCH)
				.path("/repos/ifiokjr/monochange/releases/42")
				.json_body_includes(serde_json::json!({ "body": expected }).to_string());
			then.status(200)
				.header("content-type", "application/json")
				.body("{\"html_url\":\"https://example.com/releases/42\"}");
		});
		let request = GitHubReleaseRequest {
			body: Some(body.to_string()),
			..sample_release_request()
		};

		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				publish_release_requests_with_client(&client, &[request]).await
			})
			.unwrap_or_else(|error| panic!("publish release: {error}"));

		update_release.assert();
	}
}

#[test]
fn sync_retargeted_releases_plans_updates_in_dry_run_mode() {
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some("https://example.com".to_string()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let updates = vec![RetargetTagResult {
		tag_name: "v1.2.3".to_string(),
		from_commit: "abc1234".to_string(),
		to_commit: "def5678".to_string(),
		operation: RetargetOperation::Planned,
		message: None,
	}];

	let outcomes = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&MockServer::start());
			let outcomes =
				sync_retargeted_releases_with_client(&client, &source, &updates, true).await?;
			Ok::<_, MonochangeError>(outcomes)
		})
		.unwrap_or_else(|error| panic!("sync releases: {error}"));

	assert_eq!(outcomes.len(), 1);
	let outcome = outcomes
		.first()
		.unwrap_or_else(|| panic!("expected planned provider outcome"));
	assert_eq!(outcome.operation, RetargetProviderOperation::Planned);
	assert_eq!(outcome.tag_name, "v1.2.3");
}

#[test]
fn sync_retargeted_releases_updates_existing_release_target_commitish() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.3");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				"{\"id\":42,\"html_url\":\"https://example.com/releases/42\",\"target_commitish\":\"abc1234\"}",
			);
	});
	let update_release = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/releases/42")
			.json_body_obj(&serde_json::json!({ "target_commitish": "def5678" }));
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/releases/42\"}");
	});
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let updates = vec![RetargetTagResult {
		tag_name: "v1.2.3".to_string(),
		from_commit: "abc1234".to_string(),
		to_commit: "def5678".to_string(),
		operation: RetargetOperation::Moved,
		message: None,
	}];

	let outcomes = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			let outcomes =
				sync_retargeted_releases_with_client(&client, &source, &updates, false).await?;
			Ok::<_, MonochangeError>(outcomes)
		})
		.unwrap_or_else(|error| panic!("sync releases: {error}"));

	release_lookup.assert();
	update_release.assert();
	let outcome = outcomes
		.first()
		.unwrap_or_else(|| panic!("expected synced provider outcome"));
	assert_eq!(outcome.operation, RetargetProviderOperation::Synced);
	assert_eq!(
		outcome.url.as_deref(),
		Some("https://example.com/releases/42")
	);
}

#[test]
fn sync_retargeted_releases_reports_already_aligned_release() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.3");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				"{\"id\":42,\"html_url\":\"https://example.com/releases/42\",\"target_commitish\":\"def5678\"}",
			);
	});
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let updates = vec![RetargetTagResult {
		tag_name: "v1.2.3".to_string(),
		from_commit: "abc1234".to_string(),
		to_commit: "def5678".to_string(),
		operation: RetargetOperation::Moved,
		message: None,
	}];

	let outcomes = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			let outcomes =
				sync_retargeted_releases_with_client(&client, &source, &updates, false).await?;
			Ok::<_, MonochangeError>(outcomes)
		})
		.unwrap_or_else(|error| panic!("sync releases: {error}"));

	release_lookup.assert();
	let outcome = outcomes
		.first()
		.unwrap_or_else(|| panic!("expected already aligned provider outcome"));
	assert_eq!(outcome.operation, RetargetProviderOperation::AlreadyAligned);
}

#[test]
fn sync_retargeted_releases_errors_when_release_lookup_is_missing() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.3");
		then.status(404)
			.header("content-type", "application/json")
			.body("{\"message\":\"Not Found\"}");
	});
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let updates = vec![RetargetTagResult {
		tag_name: "v1.2.3".to_string(),
		from_commit: "abc1234".to_string(),
		to_commit: "def5678".to_string(),
		operation: RetargetOperation::Moved,
		message: None,
	}];

	let error = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			sync_retargeted_releases_with_client(&client, &source, &updates, false).await
		})
		.err()
		.unwrap_or_else(|| panic!("expected release lookup error"));

	release_lookup.assert();
	assert!(
		error
			.to_string()
			.contains("GitHub release for tag `v1.2.3` could not be found")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_retargeted_releases_public_api_uses_source_configuration_and_env() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.3");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				"{\"id\":42,\"html_url\":\"https://example.com/releases/42\",\"target_commitish\":\"abc1234\"}",
			);
	});
	let update_release = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/releases/42")
			.json_body_obj(&serde_json::json!({ "target_commitish": "def5678" }));
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/releases/42\"}");
	});
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let updates = vec![RetargetTagResult {
		tag_name: "v1.2.3".to_string(),
		from_commit: "abc1234".to_string(),
		to_commit: "def5678".to_string(),
		operation: RetargetOperation::Moved,
		message: None,
	}];

	let outcomes = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("token"))],
		sync_retargeted_releases(&source, &updates, false),
	)
	.await
	.unwrap_or_else(|error| panic!("public sync releases: {error}"));

	release_lookup.assert();
	update_release.assert();
	assert_eq!(outcomes.len(), 1);
}

#[test]
fn publish_release_pull_request_creates_pull_request_via_octocrab() {
	let server = MockServer::start();
	let list_pull_requests = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_pull_request = server.mock(|when, then| {
		when.method(POST).path("/repos/ifiokjr/monochange/pulls");
		then.status(201)
			.header("content-type", "application/json")
			.body(
				"{\"number\":7,\"html_url\":\"https://example.com/pr/7\",\"node_id\":\"PR_node\"}",
			);
	});
	let add_labels = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/labels");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let request = sample_pull_request_request();

	let outcome = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_client(&client, &request).await
		})
		.unwrap_or_else(|error| panic!("publish pull request: {error}"));

	list_pull_requests.assert();
	create_pull_request.assert();
	add_labels.assert();
	assert_eq!(outcome.operation, GitHubPullRequestOperation::Created);
	assert_eq!(outcome.number, 7);
	assert_eq!(outcome.url.as_deref(), Some("https://example.com/pr/7"));
}

#[test]
fn publish_release_pull_request_can_enable_auto_merge() {
	let server = MockServer::start();
	let list_pull_requests = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_pull_request = server.mock(|when, then| {
		when.method(POST).path("/repos/ifiokjr/monochange/pulls");
		then.status(201)
			.header("content-type", "application/json")
			.body(
				"{\"number\":8,\"html_url\":\"https://example.com/pr/8\",\"node_id\":\"PR_node\"}",
			);
	});
	let add_labels = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/8/labels");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let enable_auto_merge = server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"data\":{\"enablePullRequestAutoMerge\":{\"pullRequest\":{\"number\":8}}}}");
	});
	let mut request = sample_pull_request_request();
	request.auto_merge = true;

	let outcome = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_client(&client, &request).await
		})
		.unwrap_or_else(|error| panic!("publish pull request: {error}"));

	list_pull_requests.assert();
	create_pull_request.assert();
	add_labels.assert();
	enable_auto_merge.assert();
	assert_eq!(outcome.operation, GitHubPullRequestOperation::Created);
	assert_eq!(outcome.number, 8);
}

#[test]
fn publish_release_pull_request_updates_existing_pull_request_via_octocrab() {
	let server = MockServer::start();
	let list_pull_requests = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				"[{\"number\":9,\"html_url\":\"https://example.com/pr/9\",\"node_id\":\"PR_node\",\"title\":\"old title\",\"body\":\"old body\",\"base\":{\"ref\":\"main\"},\"head\":{\"sha\":\"old-sha\"},\"labels\":[]}]",
			);
	});
	let update_pull_request = server.mock(|when, then| {
		when.method(PATCH).path("/repos/ifiokjr/monochange/pulls/9");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				"{\"number\":9,\"html_url\":\"https://example.com/pr/9\",\"node_id\":\"PR_node\"}",
			);
	});
	let add_labels = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/9/labels");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let request = sample_pull_request_request();

	let outcome = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_client(&client, &request).await
		})
		.unwrap_or_else(|error| panic!("publish pull request: {error}"));

	list_pull_requests.assert();
	update_pull_request.assert();
	add_labels.assert();
	assert_eq!(outcome.operation, GitHubPullRequestOperation::Updated);
	assert_eq!(outcome.number, 9);
}

#[test]
fn release_pull_request_commit_verification_is_opt_in() {
	let disabled_source = sample_source(None);
	let enabled_source = sample_source_with_verified_commits(None);

	temp_env::with_vars(
		[
			("GITHUB_ACTIONS", None),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		|| {
			assert!(!github_actions_release_commit_verification_enabled(
				&enabled_source
			));
		},
	);

	temp_env::with_vars(
		[
			("GITHUB_ACTIONS", Some("true")),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		|| {
			assert!(!github_actions_release_commit_verification_enabled(
				&disabled_source
			));
			assert!(github_actions_release_commit_verification_enabled(
				&enabled_source
			));
		},
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_pull_request_commit_verification_uses_github_git_database_api() {
	let server = MockServer::start();
	let source = sample_source_with_verified_commits(Some(server.base_url()));
	let request = sample_pull_request_request();
	let fallback = "1111111111111111111111111111111111111111";
	let verified = "2222222222222222222222222222222222222222";
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let original_commit = server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/ifiokjr/monochange/git/commits/{fallback}"));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{fallback}","message":"chore(release): prepare release\n\nbody","tree":{{"sha":"tree123"}},"parents":[{{"sha":"parent123"}}],"verification":{{"verified":false,"reason":"unsigned"}}}}"#
			));
	});

	let parent_commit = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/commits/parent123");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"sha":"parent123","message":"parent","tree":{"sha":"tree123"},"parents":[],"verification":{"verified":false}}"#);
	});
	let create_commit = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/commits")
			.json_body(json!({
				"message": "chore(release): prepare release\n\nbody",
				"tree": "tree123",
				"parents": ["parent123"],
			}));
		then.status(201)
			.header("content-type", "application/json")
			.body(format!(
				 r#"{{"sha":"{verified}","message":"chore(release): prepare release\n\nbody","tree":{{"sha":"tree123"}},"parents":[{{"sha":"parent123"}}],"verification":{{"verified":true,"reason":"valid"}}}}"#
			));
	});
	let get_ref = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/ref/heads/monochange/release/release");
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{fallback}"}}}}"#));
	});
	let update_ref = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/git/refs/heads/monochange/release/release")
			.json_body(json!({ "sha": verified, "force": true }));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{verified}"}}}}"#));
	});

	let result = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_ACTIONS", Some("true")),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		maybe_replace_release_pull_request_commit_with_verified_github_commit(
			&source,
			&request,
			fallback,
			root,
			&[],
		),
	)
	.await;

	original_commit.assert();
	parent_commit.assert();
	create_commit.assert();
	get_ref.assert();
	update_ref.assert();
	assert_eq!(result, Ok(verified.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn release_pull_request_commit_verification_falls_back_when_github_does_not_verify_commit() {
	let server = MockServer::start();
	let source = sample_source_with_verified_commits(Some(server.base_url()));
	let request = sample_pull_request_request();
	let fallback = "1111111111111111111111111111111111111111";
	let unverified = "2222222222222222222222222222222222222222";
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let original_commit = server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/ifiokjr/monochange/git/commits/{fallback}"));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{fallback}","message":"chore(release): prepare release","tree":{{"sha":"tree123"}},"parents":[{{"sha":"parent123"}}],"verification":{{"verified":false,"reason":"unsigned"}}}}"#
			));
	});

	let parent_commit = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/commits/parent123");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"sha":"parent123","message":"parent","tree":{"sha":"tree123"},"parents":[],"verification":{"verified":false}}"#);
	});
	let create_commit = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/commits");
		then.status(201)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{unverified}","message":"chore(release): prepare release","tree":{{"sha":"tree123"}},"parents":[{{"sha":"parent123"}}],"verification":{{"verified":false,"reason":"unsigned"}}}}"#
			));
	});

	let result = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_ACTIONS", Some("true")),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		maybe_replace_release_pull_request_commit_with_verified_github_commit(
			&source,
			&request,
			fallback,
			root,
			&[],
		),
	)
	.await;

	original_commit.assert();
	parent_commit.assert();
	create_commit.assert();
	assert!(result.is_err_and(|message| message.contains("without verification (unsigned)")));
}
#[tokio::test(flavor = "multi_thread")]
async fn release_pull_request_commit_verification_inlines_varied_file_types_in_one_tree() {
	let server = MockServer::start();
	let source = sample_source_with_verified_commits(Some(server.base_url()));
	let request = sample_pull_request_request();
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	// Create a directory (should be skipped)
	fs::create_dir(root.join("skipped_dir")).unwrap();

	// Create a regular file
	fs::write(root.join("regular.txt"), "hello").unwrap();

	// Create an executable file
	let exec_path = root.join("exec.sh");
	fs::write(&exec_path, "#!/bin/bash").unwrap();
	use std::os::unix::fs::PermissionsExt;
	let mut perms = fs::metadata(&exec_path).unwrap().permissions();
	perms.set_mode(perms.mode() | 0o111);
	fs::set_permissions(&exec_path, perms).unwrap();

	// Create a symlink
	std::os::unix::fs::symlink("regular.txt", root.join("link")).unwrap();

	// deleted.txt intentionally does not exist
	let tracked_paths = vec![
		PathBuf::from("skipped_dir"),
		PathBuf::from("regular.txt"),
		PathBuf::from("exec.sh"),
		PathBuf::from("link"),
		PathBuf::from("deleted.txt"),
	];

	let fallback = "1111111111111111111111111111111111111111";
	let verified = "9999999999999999999999999999999999999999";

	let original_commit = server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/ifiokjr/monochange/git/commits/{fallback}"));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{fallback}","message":"chore(release): prepare release\n\nbody","tree":{{"sha":"original_tree"}},"parents":[{{"sha":"parent123"}}],"verification":{{"verified":false,"reason":"unsigned"}}}}"#
			));
	});
	let parent_commit = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/commits/parent123");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"sha":"parent123","message":"parent","tree":{"sha":"parent_tree"},"parents":[],"verification":{"verified":false}}"#);
	});
	let blobs = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/blobs");
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"sha":"unexpected_blob"}"#);
	});
	let create_tree = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/trees")
			.json_body(json!({
				"base_tree": "parent_tree",
				"tree": [
					{"path": "regular.txt", "mode": "100644", "type": "blob", "content": "hello"},
					{"path": "exec.sh", "mode": "100755", "type": "blob", "content": "#!/bin/bash"},
					{"path": "link", "mode": "120000", "type": "blob", "content": "regular.txt"},
					{"path": "deleted.txt", "mode": "100644", "type": "blob", "sha": null},
				],
			}));
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"sha":"new_tree"}"#);
	});
	let create_commit = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/commits")
			.json_body(json!({
				"message": "chore(release): prepare release\n\nbody",
				"tree": "new_tree",
				"parents": ["parent123"],
			}));
		then.status(201)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{verified}","message":"chore(release): prepare release\n\nbody","tree":{{"sha":"new_tree"}},"parents":[{{"sha":"parent123"}}],"verification":{{"verified":true,"reason":"valid"}}}}"#
			));
	});
	let get_ref = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/ref/heads/monochange/release/release");
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{fallback}"}}}}"#));
	});

	let update_ref = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/git/refs/heads/monochange/release/release")
			.json_body(json!({ "sha": verified, "force": true }));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{verified}"}}}}"#));
	});

	let result = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_ACTIONS", Some("true")),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		maybe_replace_release_pull_request_commit_with_verified_github_commit(
			&source,
			&request,
			fallback,
			root,
			&tracked_paths,
		),
	)
	.await;

	original_commit.assert();
	parent_commit.assert();
	blobs.assert_calls(0);
	create_tree.assert();
	create_commit.assert();
	get_ref.assert();

	update_ref.assert();
	assert_eq!(result, Ok(verified.to_string()));
}

#[test]
fn create_tree_entries_delete_paths_with_an_explicit_null_sha() {
	let deleted = serde_json::to_value(GitHubCreateTreeEntry {
		path: ".changeset/feature.md".to_string(),
		mode: "100644",
		entry_type: "blob",
		source: GitHubTreeEntrySource::Sha { sha: None },
	})
	.unwrap_or_else(|error| panic!("serialize deleted tree entry: {error}"));
	assert_eq!(
		deleted,
		json!({"path": ".changeset/feature.md", "mode": "100644", "type": "blob", "sha": null})
	);
	assert!(deleted.get("content").is_none());

	let updated = serde_json::to_value(GitHubCreateTreeEntry {
		path: "Cargo.toml".to_string(),
		mode: "100644",
		entry_type: "blob",
		source: GitHubTreeEntrySource::Sha {
			sha: Some("blob_sha".to_string()),
		},
	})
	.unwrap_or_else(|error| panic!("serialize updated tree entry: {error}"));
	assert_eq!(
		updated,
		json!({"path": "Cargo.toml", "mode": "100644", "type": "blob", "sha": "blob_sha"})
	);
	assert!(updated.get("content").is_none());

	let inline = serde_json::to_value(GitHubCreateTreeEntry {
		path: "changelog.md".to_string(),
		mode: "100644",
		entry_type: "blob",
		source: GitHubTreeEntrySource::Content {
			content: "# Changelog".to_string(),
		},
	})
	.unwrap_or_else(|error| panic!("serialize inline tree entry: {error}"));
	assert_eq!(
		inline,
		json!({"path": "changelog.md", "mode": "100644", "type": "blob", "content": "# Changelog"})
	);
	assert!(inline.get("sha").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn release_pull_request_commit_verification_uses_root_commit_without_parent() {
	let server = MockServer::start();
	let source = sample_source_with_verified_commits(Some(server.base_url()));
	let request = sample_pull_request_request();
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	fs::write(root.join("file.txt"), "content").unwrap();
	let tracked_paths = vec![PathBuf::from("file.txt")];

	let fallback = "1111111111111111111111111111111111111111";
	let verified = "9999999999999999999999999999999999999999";

	let original_commit = server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/ifiokjr/monochange/git/commits/{fallback}"));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{fallback}","message":"chore(release): prepare release","tree":{{"sha":"tree123"}},"parents":[],"verification":{{"verified":false,"reason":"unsigned"}}}}"#
			));
	});
	let create_tree = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/trees")
			.json_body_includes(r#"{"tree": [{"content": "content"}]}"#);
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"sha":"new_tree"}"#);
	});
	let create_commit = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/commits")
			.json_body(json!({
				"message": "chore(release): prepare release",
				"tree": "new_tree",
				"parents": [],
			}));
		then.status(201)
			.header("content-type", "application/json")
			.body(format!(
				r#"{{"sha":"{verified}","message":"chore(release): prepare release","tree":{{"sha":"new_tree"}},"parents":[],"verification":{{"verified":true,"reason":"valid"}}}}"#
			));
	});
	let get_ref = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/ref/heads/monochange/release/release");
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{fallback}"}}}}"#));
	});
	let update_ref = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/git/refs/heads/monochange/release/release")
			.json_body(json!({ "sha": verified, "force": true }));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{verified}"}}}}"#));
	});

	let result = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_ACTIONS", Some("true")),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		maybe_replace_release_pull_request_commit_with_verified_github_commit(
			&source,
			&request,
			fallback,
			root,
			&tracked_paths,
		),
	)
	.await;

	original_commit.assert();
	create_tree.assert();
	create_commit.assert();
	get_ref.assert();
	update_ref.assert();
	assert_eq!(result, Ok(verified.to_string()));
}

#[test]
fn build_release_pull_request_request_ignores_empty_sections() {
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings {
			branch_prefix: "automation/release".to_string(),
			base: "develop".to_string(),
			title: "chore(release): prepare release".to_string(),
			labels: vec!["release".to_string(), "automated".to_string()],
			auto_merge: true,
			..ProviderMergeRequestSettings::default()
		},
	};
	let mut manifest = sample_manifest();
	manifest
		.changelogs
		.first_mut()
		.unwrap()
		.notes
		.sections
		.push(ReleaseNotesSection {
			title: "Empty".to_string(),
			collapsed: false,
			entries: vec![],
		});

	let request = build_release_pull_request_request(&github, &manifest);

	assert!(!request.body.contains("### Empty"));
}

#[test]
fn release_pull_request_commit_verification_rejects_moved_branch() {
	let server = MockServer::start();
	let request = sample_pull_request_request();
	let get_ref = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/ref/heads/monochange/release/release");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"object":{"sha":"3333333333333333333333333333333333333333"}}"#);
	});

	let result = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			update_github_branch_ref_to_verified_commit(
				&client,
				&request,
				"1111111111111111111111111111111111111111",
				"2222222222222222222222222222222222222222",
			)
			.await
		});

	get_ref.assert();
	assert!(result.is_err_and(|message| {
		message.contains("release branch monochange/release/release moved")
	}));
}

#[test]
fn release_pull_request_commit_verification_rejects_unexpected_updated_ref() {
	let server = MockServer::start();
	let request = sample_pull_request_request();
	let fallback = "1111111111111111111111111111111111111111";
	let verified = "2222222222222222222222222222222222222222";
	let unexpected = "3333333333333333333333333333333333333333";
	let get_ref = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/ref/heads/monochange/release/release");
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{fallback}"}}}}"#));
	});
	let update_ref = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/git/refs/heads/monochange/release/release")
			.json_body(json!({ "sha": verified, "force": true }));
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(r#"{{"object":{{"sha":"{unexpected}"}}}}"#));
	});

	let result = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			update_github_branch_ref_to_verified_commit(&client, &request, fallback, verified).await
		});

	get_ref.assert();
	update_ref.assert();
	assert!(result.is_err_and(|message| {
		message.contains("expected 2222222222222222222222222222222222222222")
	}));
}

#[etest::etest(skip=env::var_os("PRE_COMMIT").is_some())]
fn publish_release_pull_request_falls_back_when_verified_commit_is_unavailable() {
	let server = MockServer::start();
	let (_tempdir, repo) = seed_git_repository();
	let source = sample_source_with_verified_commits(Some(server.base_url()));
	let request = sample_pull_request_request();
	let list_pull_requests = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let original_commit = server.mock(|when, then| {
		when.method(GET).path_matches(
			Regex::new(r"^/repos/ifiokjr/monochange/git/commits/[0-9a-f]{40}$")
				.unwrap_or_else(|error| panic!("regex: {error}")),
		);
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"sha":"1111111111111111111111111111111111111111","message":"chore(release): prepare release","tree":{"sha":"tree123"},"parents":[{"sha":"parent123"}],"verification":{"verified":false,"reason":"unsigned"}}"#);
	});
	let create_commit = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/commits");
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"sha":"2222222222222222222222222222222222222222","message":"chore(release): prepare release","tree":{"sha":"tree123"},"parents":[{"sha":"parent123"}],"verification":{"verified":false,"reason":"unsigned"}}"#);
	});
	let create_pull_request = server.mock(|when, then| {
		when.method(POST).path("/repos/ifiokjr/monochange/pulls");
		then.status(201)
			.header("content-type", "application/json")
			.body(
				"{\"number\":7,\"html_url\":\"https://example.com/pr/7\",\"node_id\":\"PR_node\"}",
			);
	});

	let add_labels = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/labels");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let parent_commit = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/git/commits/parent123");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"sha":"parent123","message":"parent","tree":{"sha":"parent_tree"},"parents":[],"verification":{"verified":false}}"#);
	});
	let create_blob = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/blobs");
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"sha":"blob123"}"#);
	});
	let create_tree = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/git/trees");
		then.status(201)
			.header("content-type", "application/json")
			.body(r#"{"sha":"new_tree123"}"#);
	});

	let outcome = temp_env::with_vars(
		[
			("GITHUB_TOKEN", Some("token")),
			("GITHUB_ACTIONS", Some("true")),
			("GITHUB_REPOSITORY", Some("ifiokjr/monochange")),
		],
		|| {
			tokio::runtime::Runtime::new()
				.unwrap()
				.block_on(publish_release_pull_request(
					&source,
					&repo,
					&request,
					&[PathBuf::from("release.txt")],
					false,
					false,
				))
				.unwrap_or_else(|error| panic!("publish pull request: {error}"))
		},
	);

	list_pull_requests.assert();
	original_commit.assert();
	parent_commit.assert();
	create_blob.assert_calls(0);
	create_tree.assert();
	create_commit.assert();
	create_pull_request.assert();
	add_labels.assert();

	assert_eq!(outcome.operation, GitHubPullRequestOperation::Created);
	assert_eq!(outcome.number, 7);
}

#[test]
fn publish_release_pull_request_skips_matching_existing_pull_request() {
	let server = MockServer::start();
	let request = sample_pull_request_request();
	let existing = GitHubExistingPullRequest {
		number: 9,
		html_url: Some("https://example.com/pr/9".to_string()),
		node_id: "PR_node".to_string(),
		title: request.title.clone(),
		body: Some(request.body.clone()),
		base: GitHubExistingPullRequestBase {
			ref_name: request.base_branch.clone(),
		},
		head: GitHubExistingPullRequestHead {
			ref_name: request.head_branch.clone(),
			sha: Some("head-sha".to_string()),
			repo: None,
		},
		labels: request
			.labels
			.iter()
			.cloned()
			.map(|name| GitHubExistingPullRequestLabel { name })
			.collect(),
	};

	let outcome = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_existing_pull_request(
				&client,
				&request,
				Some(&existing),
				"head-sha",
				"SQUASH",
			)
			.await
		})
		.unwrap_or_else(|error| panic!("publish pull request: {error}"));

	assert_eq!(outcome.operation, GitHubPullRequestOperation::Skipped);
	assert_eq!(outcome.number, 9);
	assert_eq!(outcome.url.as_deref(), Some("https://example.com/pr/9"));
}

#[test]
fn publish_release_pull_request_updates_stale_existing_pull_request_body() {
	let server = MockServer::start();
	let request = sample_pull_request_request();
	let existing = GitHubExistingPullRequest {
		number: 9,
		html_url: Some("https://example.com/pr/9".to_string()),
		node_id: "PR_node".to_string(),
		title: request.title.clone(),
		body: Some("stale release notes".to_string()),
		base: GitHubExistingPullRequestBase {
			ref_name: request.base_branch.clone(),
		},
		head: GitHubExistingPullRequestHead {
			ref_name: request.head_branch.clone(),
			sha: Some("head-sha".to_string()),
			repo: None,
		},
		labels: request
			.labels
			.iter()
			.cloned()
			.map(|name| GitHubExistingPullRequestLabel { name })
			.collect(),
	};
	let update_pull_request = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/pulls/9")
			.json_body(serde_json::json!({
				"title": request.title,
				"body": request.body,
				"base": request.base_branch,
			}));
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"number":9,"html_url":"https://example.com/pr/9","node_id":"PR_node"}"#);
	});

	let outcome = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_existing_pull_request(
				&client,
				&request,
				Some(&existing),
				"head-sha",
				"SQUASH",
			)
			.await
		})
		.unwrap_or_else(|error| panic!("publish pull request: {error}"));

	update_pull_request.assert();
	assert_eq!(outcome.operation, GitHubPullRequestOperation::Updated);
	assert_eq!(outcome.number, 9);
	assert_eq!(outcome.url.as_deref(), Some("https://example.com/pr/9"));
}

#[tokio::test(flavor = "multi_thread")]
async fn join_existing_pull_request_lookup_reports_panicked_thread() {
	let error = join_existing_pull_request_lookup(tokio::spawn(async {
		panic!("boom");
	}))
	.await
	.err()
	.unwrap_or_else(|| panic!("expected join error"));
	assert!(
		error
			.to_string()
			.contains("failed to join GitHub pull request lookup task")
	);
}

#[test]
fn publish_release_pull_request_marks_matching_auto_merge_request_as_updated() {
	let server = MockServer::start();
	let enable_auto_merge = server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"data\":{\"enablePullRequestAutoMerge\":{\"pullRequest\":{\"number\":9}}}}");
	});
	let mut request = sample_pull_request_request();
	request.auto_merge = true;
	let existing = GitHubExistingPullRequest {
		number: 9,
		html_url: Some("https://example.com/pr/9".to_string()),
		node_id: "PR_node".to_string(),
		title: request.title.clone(),
		body: Some(request.body.clone()),
		base: GitHubExistingPullRequestBase {
			ref_name: request.base_branch.clone(),
		},
		head: GitHubExistingPullRequestHead {
			ref_name: request.head_branch.clone(),
			sha: Some("head-sha".to_string()),
			repo: None,
		},
		labels: request
			.labels
			.iter()
			.cloned()
			.map(|name| GitHubExistingPullRequestLabel { name })
			.collect(),
	};

	let outcome = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_existing_pull_request(
				&client,
				&request,
				Some(&existing),
				"head-sha",
				"SQUASH",
			)
			.await
		})
		.unwrap_or_else(|error| panic!("publish pull request: {error}"));

	assert_eq!(outcome.operation, GitHubPullRequestOperation::Updated);
	assert_eq!(outcome.number, 9);
	assert_eq!(outcome.url.as_deref(), Some("https://example.com/pr/9"));
	enable_auto_merge.assert();
}

#[test]
fn build_github_client_rejects_invalid_base_urls() {
	let error = build_github_client("token", Some("not a url"))
		.err()
		.unwrap_or_else(|| panic!("expected client error"));
	assert!(
		error
			.to_string()
			.contains("failed to configure GitHub base URL")
	);
}

#[test]
fn publish_release_requests_reports_github_api_errors() {
	let server = MockServer::start();
	let release_lookup = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.0");
		then.status(500)
			.header("content-type", "application/json")
			.body("{\"message\":\"boom\"}");
	});
	let request = sample_release_request();

	let error = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_requests_with_client(&client, &[request]).await
		})
		.err()
		.unwrap_or_else(|| panic!("expected GitHub API error"));

	assert!(release_lookup.calls() >= 1);
	assert!(error.to_string().contains("GitHub API GET"));
}

#[test]
fn publish_release_pull_request_reports_auto_merge_payload_errors() {
	let server = MockServer::start();
	let list_pull_requests = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_pull_request = server.mock(|when, then| {
		when.method(POST).path("/repos/ifiokjr/monochange/pulls");
		then.status(201)
			.header("content-type", "application/json")
			.body(
				"{\"number\":13,\"html_url\":\"https://example.com/pr/13\",\"node_id\":\"PR_node\"}",
			);
	});
	let add_labels = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/13/labels");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let enable_auto_merge = server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200)
			.header("content-type", "application/json")
			.body("{\"data\":{\"enablePullRequestAutoMerge\":null}}");
	});
	let mut request = sample_pull_request_request();
	request.auto_merge = true;

	let error = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			publish_release_pull_request_with_client(&client, &request).await
		})
		.err()
		.unwrap_or_else(|| panic!("expected auto merge error"));

	list_pull_requests.assert();
	create_pull_request.assert();
	add_labels.assert();
	enable_auto_merge.assert();
	assert!(
		error
			.to_string()
			.contains("auto merge returned no pull request payload")
	);
}

#[etest::etest(skip=env::var_os("PRE_COMMIT").is_some())]
fn publish_release_pull_request_skips_push_when_existing_pull_request_matches_local_head() {
	let server = MockServer::start();
	let (tempdir, repo) = seed_git_repository();
	let source = sample_source(Some(server.base_url()));
	let request = sample_pull_request_request();

	git(&repo, &["checkout", "-B", &request.head_branch]);
	git(&repo, &["add", "-A", "--", "release.txt"]);
	git(&repo, &["commit", "-m", "prepare release branch"]);
	git(&repo, &["push", "-u", "origin", &request.head_branch]);
	let head_commit = git_output(&repo, &["rev-parse", "HEAD"]).trim().to_string();
	let list_pull_requests = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body(format!(
				"[{{\"number\":9,\"html_url\":\"https://example.com/pr/9\",\"node_id\":\"PR_node\",\"title\":{title:?},\"body\":{body:?},\"base\":{{\"ref\":{base:?}}},\"head\":{{\"sha\":{head:?}}},\"labels\":[{{\"name\":\"release\"}},{{\"name\":\"automated\"}}]}}]",
				title = request.title,
				body = request.body,
				base = request.base_branch,
				head = head_commit,
			));
	});
	git(
		&repo,
		&[
			"remote",
			"set-url",
			"origin",
			tempdir
				.path()
				.join("missing.git")
				.to_string_lossy()
				.as_ref(),
		],
	);

	let outcome = with_github_env(Some("token"), || {
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(publish_release_pull_request(
				&source,
				&repo,
				&request,
				&[PathBuf::from("release.txt")],
				false,
				true,
			))
			.unwrap_or_else(|error| panic!("publish pull request: {error}"))
	});

	list_pull_requests.assert();
	assert_eq!(outcome.operation, GitHubPullRequestOperation::Skipped);
	assert_eq!(outcome.number, 9);
}

#[etest::etest(skip=env::var_os("PRE_COMMIT").is_some())]
fn git_helpers_prepare_commit_and_push_release_branch() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let bare = tempdir.path().join("origin.git");
	let repo = tempdir.path().join("repo");
	git(
		tempdir.path(),
		&["init", "--bare", bare.to_string_lossy().as_ref()],
	);
	git(tempdir.path(), &["init", repo.to_string_lossy().as_ref()]);
	git(&repo, &["config", "user.name", "monochange Tests"]);
	git(&repo, &["config", "user.email", "monochange@example.com"]);
	git(&repo, &["config", "commit.gpgsign", "false"]);

	fs::write(repo.join("release.txt"), "before\n")
		.unwrap_or_else(|error| panic!("write release file: {error}"));
	fs::write(repo.join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n")
		.unwrap_or_else(|error| panic!("write lockfile: {error}"));
	git(&repo, &["add", "release.txt", "pnpm-lock.yaml"]);
	git(&repo, &["commit", "-m", "initial"]);
	git(&repo, &["branch", "-M", "main"]);
	git(
		&repo,
		&["remote", "add", "origin", bare.to_string_lossy().as_ref()],
	);
	git(&repo, &["push", "-u", "origin", "main"]);
	must_ok(
		fs::write(repo.join("release.txt"), "after\n"),
		"update release file",
	);
	must_ok(
		fs::write(
			repo.join("pnpm-lock.yaml"),
			"lockfileVersion: '9.0'\npackages: {}\n",
		),
		"update lockfile",
	);

	must_ok(
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(git_checkout_branch(&repo, "monochange/release/release")),
		"checkout branch",
	);
	must_ok(
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(git_checkout_branch(&repo, "monochange/release/release")),
		"repeat checkout branch",
	);
	must_ok(
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(git_stage_paths(
				&repo,
				&[PathBuf::from("release.txt")],
				true,
			)),
		"stage paths",
	);
	tokio::runtime::Runtime::new().unwrap().block_on(git_commit_paths(
		&repo,
		&CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: Some(
				"Prepare release.\n\n## monochange Release Record\n\n<!-- monochange:release-record:start -->\n```json\n{}\n```\n<!-- monochange:release-record:end -->".to_string(),
			),
		},
		false,
	))
		.unwrap_or_else(|error| panic!("commit paths: {error}"));
	tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_push_branch(&repo, "monochange/release/release", false))
		.unwrap_or_else(|error| panic!("push branch: {error}"));

	let branch = git_output(
		&repo,
		&["rev-parse", "--verify", "monochange/release/release"],
	);
	assert!(!branch.trim().is_empty());
	let committed_files = git_output(
		&repo,
		&["diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD"],
	);
	assert!(committed_files.contains("release.txt"));
	assert!(committed_files.contains("pnpm-lock.yaml"));
	let commit_body = git_output(&repo, &["log", "-1", "--pretty=%B"]);
	assert!(commit_body.contains("## monochange Release Record"));
	assert!(commit_body.contains("<!-- monochange:release-record:start -->"));
}

#[test]
fn git_stage_paths_skips_missing_untracked_paths_and_ignored_untracked_files() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repo = tempdir.path().join("repo");
	git(tempdir.path(), &["init", repo.to_string_lossy().as_ref()]);
	git(&repo, &["config", "user.name", "monochange Tests"]);
	git(&repo, &["config", "user.email", "monochange@example.com"]);
	git(&repo, &["config", "commit.gpgsign", "false"]);
	must_ok(
		fs::write(repo.join(".gitignore"), ".monochange/\n"),
		"write gitignore",
	);
	must_ok(
		fs::write(repo.join("release.txt"), "before\n"),
		"write release file",
	);

	must_ok(
		fs::create_dir_all(repo.join(".monochange/releases")),
		"create release state dir",
	);
	must_ok(
		fs::write(repo.join(".monochange/releases/release.json"), "{}\n"),
		"write release state",
	);
	git(&repo, &["add", "."]);
	git(&repo, &["add", "-f", ".monochange/releases/release.json"]);
	git(&repo, &["commit", "-m", "initial"]);
	must_ok(
		fs::create_dir_all(repo.join(".monochange/local")),
		"create monochange local dir",
	);
	must_ok(
		fs::write(repo.join(".monochange/local/release-manifest.json"), "{}\n"),
		"write manifest",
	);
	must_ok(
		fs::write(
			repo.join(".monochange/releases/release.json"),
			"{\"released\":true}\n",
		),
		"update release state",
	);
	must_ok(
		fs::write(repo.join("release.txt"), "after\n"),
		"update release file",
	);

	must_ok(
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(git_stage_paths(
				&repo,
				&[
					PathBuf::from(".monochange/local/release-manifest.json"),
					PathBuf::from(".monochange/releases/release.json"),
					repo.join("release.txt"),
					PathBuf::from(".changeset/missing.md"),
				],
				false,
			)),
		"stage paths",
	);

	assert_eq!(
		git_output(&repo, &["diff", "--cached", "--name-only"]).trim(),
		".monochange/releases/release.json\nrelease.txt"
	);
}

#[cfg(unix)]
#[test]
fn git_stage_paths_skips_gitignored_symlink_descendants() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repo = tempdir.path().join("repo");
	git(tempdir.path(), &["init", repo.to_string_lossy().as_ref()]);
	git(&repo, &["config", "user.name", "monochange Tests"]);
	git(&repo, &["config", "user.email", "monochange@example.com"]);
	git(&repo, &["config", "commit.gpgsign", "false"]);
	must_ok(
		fs::write(repo.join(".gitignore"), ".fvm/\n"),
		"write gitignore",
	);
	git(&repo, &["add", ".gitignore"]);

	git(&repo, &["commit", "-m", "initial"]);

	let sdk_metadata = tempdir
		.path()
		.join("flutter-sdk/bin/cache/dart-sdk/lib/_internal/sdk_library_metadata");
	must_ok(fs::create_dir_all(&sdk_metadata), "create sdk metadata dir");
	must_ok(
		fs::write(
			sdk_metadata.join("pubspec.yaml"),
			"name: sdk_library_metadata\n",
		),
		"write sdk pubspec",
	);
	must_ok(fs::create_dir_all(repo.join(".fvm")), "create fvm dir");
	must_ok(
		std::os::unix::fs::symlink(
			tempdir.path().join("flutter-sdk"),
			repo.join(".fvm/flutter_sdk"),
		),
		"create flutter sdk symlink",
	);

	must_ok(
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(git_stage_paths(
				&repo,
				&[PathBuf::from(
					".fvm/flutter_sdk/bin/cache/dart-sdk/lib/_internal/sdk_library_metadata/pubspec.yaml",
				)],
				false,
			)),
		"stage paths",
	);

	assert_eq!(
		git_output(&repo, &["diff", "--cached", "--name-only"]).trim(),
		""
	);
}

#[test]
fn git_tracked_paths_batch_reports_command_failures() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path().join("missing");

	let error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_tracked_paths_batch(&root, &["release.txt"]))
		.err()
		.unwrap_or_else(|| panic!("expected tracked command failure"));
	assert!(
		error
			.to_string()
			.contains("failed to inspect tracked git paths")
	);
}

#[test]
fn git_tracked_paths_batch_reports_inspection_failures() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repo = tempdir.path().join("repo");
	must_ok(fs::create_dir_all(&repo), "create repo dir");
	must_ok(
		fs::write(repo.join("release.txt"), "release\n"),
		"write release file",
	);

	let error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_tracked_paths_batch(&repo, &["release.txt"]))
		.err()
		.unwrap_or_else(|| panic!("expected tracked inspection failure"));
	assert!(
		error
			.to_string()
			.contains("failed to inspect tracked git paths")
	);
}

#[test]
fn git_ignored_paths_batch_reports_empty_for_unignored_paths() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repo = tempdir.path().join("repo");
	git(tempdir.path(), &["init", repo.to_string_lossy().as_ref()]);
	must_ok(
		fs::write(repo.join("release.txt"), "release\n"),
		"write release file",
	);

	assert!(
		tokio::runtime::Runtime::new()
			.unwrap()
			.block_on(git_ignored_paths_batch(&repo, &["release.txt"]))
			.unwrap_or_else(|error| panic!("git path ignored: {error}"))
			.is_empty()
	);
}

#[test]
fn git_ignored_paths_batch_reports_inspection_failures() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repo = tempdir.path().join("repo");
	must_ok(fs::create_dir_all(&repo), "create repo dir");
	must_ok(
		fs::write(repo.join("release.txt"), "release\n"),
		"write release file",
	);

	let error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_ignored_paths_batch(&repo, &["release.txt"]))
		.err()
		.unwrap_or_else(|| panic!("expected ignored inspection failure"));
	assert!(
		error
			.to_string()
			.contains("failed to inspect ignored git paths")
	);
}

#[test]
fn git_ignored_paths_batch_reports_command_failures() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path().join("missing");

	let error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_ignored_paths_batch(&root, &["release.txt"]))
		.err()
		.unwrap_or_else(|| panic!("expected ignored command failure"));
	assert!(
		error
			.to_string()
			.contains("failed to inspect ignored git paths")
	);
}

#[etest::etest(skip=env::var_os("PRE_COMMIT").is_some())]
fn git_commit_paths_reports_io_and_non_noop_failures() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let missing = tempdir.path().join("missing");
	let io_error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_commit_paths(
			&missing,
			&CommitMessage {
				subject: "chore(release): prepare release".to_string(),
				body: None,
			},
			false,
		))
		.err()
		.unwrap_or_else(|| panic!("expected missing worktree error"));
	assert!(
		io_error
			.to_string()
			.contains("failed to commit release pull request changes")
	);

	let repo = tempdir.path().join("repo-error");
	git(tempdir.path(), &["init", repo.to_string_lossy().as_ref()]);
	git(&repo, &["config", "user.name", "monochange Tests"]);
	git(&repo, &["config", "user.email", "monochange@example.com"]);
	git(&repo, &["config", "commit.gpgsign", "false"]);
	let hooks_dir = repo.join(".git/hooks");
	fs::write(hooks_dir.join("pre-commit"), "#!/bin/sh\nexit 1\n")
		.unwrap_or_else(|error| panic!("write hook: {error}"));
	fs::set_permissions(
		hooks_dir.join("pre-commit"),
		std::os::unix::fs::PermissionsExt::from_mode(0o755),
	)
	.unwrap_or_else(|error| panic!("chmod hook: {error}"));

	fs::write(repo.join("release.txt"), "initial\n")
		.unwrap_or_else(|error| panic!("write release file: {error}"));
	git(&repo, &["add", "release.txt"]);
	let error = tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_commit_paths(
			&repo,
			&CommitMessage {
				subject: "chore(release): prepare release".to_string(),
				body: None,
			},
			false,
		))
		.err()
		.unwrap_or_else(|| panic!("expected pre-commit hook failure"));
	assert!(
		error
			.to_string()
			.contains("failed to commit release pull request changes")
	);
}

#[etest::etest(skip=env::var_os("PRE_COMMIT").is_some())]
fn git_commit_paths_treats_clean_worktrees_as_already_committed() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let repo = tempdir.path().join("repo");
	git(tempdir.path(), &["init", repo.to_string_lossy().as_ref()]);
	git(&repo, &["config", "user.name", "monochange Tests"]);
	git(&repo, &["config", "user.email", "monochange@example.com"]);
	git(&repo, &["config", "commit.gpgsign", "false"]);
	fs::write(repo.join("release.txt"), "initial\n")
		.unwrap_or_else(|error| panic!("write release file: {error}"));
	git(&repo, &["add", "release.txt"]);

	git(&repo, &["commit", "-m", "initial"]);

	tokio::runtime::Runtime::new()
		.unwrap()
		.block_on(git_commit_paths(
			&repo,
			&CommitMessage {
				subject: "chore(release): prepare release".to_string(),
				body: None,
			},
			false,
		))
		.unwrap_or_else(|error| panic!("commit paths: {error}"));

	assert_eq!(
		git_output(&repo, &["rev-list", "--count", "HEAD"]).trim(),
		"1"
	);
}

#[test]
fn enrich_changeset_context_resolves_pull_requests_and_related_issues() {
	let server = MockServer::start();
	let lookup_review_requests = server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("associatedPullRequests");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				r#"{"data":{"repository":{"commit_0":{"associatedPullRequests":{"nodes":[{"number":42,"title":"Add release context","url":"https://example.com/pulls/42","body":"Closes #7\nRefs #8","author":{"login":"ifiokjr","url":"https://example.com/users/1"}}]}}}}}"#,
			);
	});
	let resolve_issues = server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("issue_7: issueOrPullRequest(number: 7)")
			.body_includes("issue_8: issueOrPullRequest(number: 8)");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				r#"{"data":{"repository":{"issue_7":{"__typename":"Issue","title":"Release context is missing","url":"https://example.com/ifiokjr/monochange/issues/7"},"issue_8":{"__typename":"Issue","title":"Track release context"}}}}"#,
			);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut changesets = vec![PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GenericGit,
			host: None,
			capabilities: HostingCapabilities::default(),
			introduced: Some(ChangesetRevision {
				actor: Some(HostedActorRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					id: None,
					login: None,
					display_name: Some("Ifiok Jr.".to_string()),
					url: None,
					source: HostedActorSourceKind::CommitAuthor,
				}),
				commit: Some(HostedCommitRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					sha: "abc1234567890".to_string(),
					short_sha: "abc1234".to_string(),
					url: None,
					authored_at: Some("2024-01-01T00:00:00Z".to_string()),
					committed_at: Some("2024-01-01T00:00:00Z".to_string()),
					author_name: Some("Ifiok Jr.".to_string()),
					author_email: Some("ifiok@example.com".to_string()),
				}),
				review_request: None,
			}),
			last_updated: None,
			related_issues: Vec::new(),
		}),
	}];

	temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				enrich_changeset_context_with_client(&client, &github, &mut changesets).await;
			});
	});

	lookup_review_requests.assert();
	resolve_issues.assert();
	let context = changesets
		.first()
		.and_then(|changeset| changeset.context.as_ref())
		.unwrap_or_else(|| panic!("expected context"));
	assert_eq!(context.provider, HostingProviderKind::GitHub);
	assert_eq!(context.host.as_deref(), Some("example.com"));
	assert_eq!(context.related_issues.len(), 2);
	assert!(context.related_issues.iter().any(|issue| {
		issue.id == "#7"
			&& issue.relationship == HostedIssueRelationshipKind::ClosedByReviewRequest
			&& issue.title.as_deref() == Some("Release context is missing")
	}));
	assert!(context.related_issues.iter().any(|issue| {
		issue.id == "#8"
			&& issue.relationship == HostedIssueRelationshipKind::ReferencedByReviewRequest
			&& issue.title.as_deref() == Some("Track release context")
			&& issue.url.as_deref() == Some("https://example.com/ifiokjr/monochange/issues/8")
	}));
	let introduced = context
		.introduced
		.as_ref()
		.unwrap_or_else(|| panic!("expected introduced revision"));

	assert_eq!(
		introduced
			.review_request
			.as_ref()
			.and_then(|review_request| review_request.title.as_deref()),
		Some("Add release context")
	);
	assert_eq!(
		introduced
			.actor
			.as_ref()
			.and_then(|actor| actor.login.as_deref()),
		Some("ifiokjr")
	);
	assert_eq!(
		introduced
			.commit
			.as_ref()
			.and_then(|commit| commit.url.as_deref()),
		Some("https://example.com/ifiokjr/monochange/commit/abc1234567890")
	);
}

fn changeset_from_commits(introduced: &str, last_updated: Option<&str>) -> PreparedChangeset {
	let revision = |sha: &str| {
		ChangesetRevision {
			actor: None,
			commit: Some(HostedCommitRef {
				provider: HostingProviderKind::GenericGit,
				host: None,
				sha: sha.to_string(),
				short_sha: sha.chars().take(7).collect(),
				url: None,
				authored_at: None,
				committed_at: None,
				author_name: None,
				author_email: None,
			}),
			review_request: None,
		}
	};
	PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GenericGit,
			host: None,
			capabilities: HostingCapabilities::default(),
			introduced: Some(revision(introduced)),
			last_updated: last_updated.map(revision),
			related_issues: Vec::new(),
		}),
	}
}

fn monochange_source() -> SourceConfiguration {
	SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	}
}

fn enrich_with_server(server: &MockServer, changesets: &mut [PreparedChangeset]) {
	let source = monochange_source();
	temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(server);
				enrich_changeset_context_with_client(&client, &source, changesets).await;
			});
	});
}

fn related_issue_ids(changeset: &PreparedChangeset) -> Vec<String> {
	changeset
		.context
		.as_ref()
		.map(|context| {
			context
				.related_issues
				.iter()
				.map(|issue| issue.id.clone())
				.collect()
		})
		.unwrap_or_default()
}

#[test]
fn enrich_changeset_context_keeps_only_mentions_github_resolves_to_issues() {
	let server = MockServer::start();
	let body = "Closes #7\nRefs #8\nDrops the record (#569, #571).\nTracked as surfpool#802 and [pinapod#39](https://github.com/pina-rs/pinapod/pull/39).\nSee `#13` and #99.\n```text\nerror at step #14\n```";
	let lookup = server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("associatedPullRequests");
		then.status(200).json_body(serde_json::json!({
			"data": { "repository": { "commit_0": { "associatedPullRequests": { "nodes": [{
				"number": 568,
				"title": "Drop pina_root",
				"url": "https://example.com/pulls/568",
				"body": body,
				"author": { "login": "ifiokjr", "url": "https://example.com/users/1" }
			}] } } } }
		}));
	});
	let resolve = server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("issueOrPullRequest")
			// Code, sibling-repository shorthand and link text are never looked up.
			.body_excludes("number: 13)")
			.body_excludes("number: 14)")
			.body_excludes("number: 39)")
			.body_excludes("number: 802)");
		then.status(200).json_body(serde_json::json!({
			"data": { "repository": {
				"issue_7": { "__typename": "PullRequest" },
				"issue_8": { "__typename": "Issue", "title": "Track context", "url": "https://example.com/ifiokjr/monochange/issues/8" },
				"issue_99": null,
				"issue_569": { "__typename": "PullRequest" },
				"issue_571": { "__typename": "PullRequest" }
			} },
			"errors": [{ "type": "NOT_FOUND", "message": "Could not resolve to an issue or pull request with the number of 99." }]
		}));
	});
	let mut changesets = vec![changeset_from_commits("abc1234567890", None)];

	enrich_with_server(&server, &mut changesets);

	lookup.assert();
	resolve.assert();
	assert_eq!(related_issue_ids(&changesets[0]), vec!["#8".to_string()]);
}

#[test]
fn enrich_changeset_context_ignores_references_from_later_review_requests() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("associatedPullRequests");
		then.status(200).json_body(serde_json::json!({
			"data": { "repository": {
				"commit_0": { "associatedPullRequests": { "nodes": [{
					"number": 555, "title": "Add skill", "url": "https://example.com/pulls/555",
					"body": "Refs #8", "author": null
				}] } },
				"commit_1": { "associatedPullRequests": { "nodes": [{
					"number": 568, "title": "Reformat changesets", "url": "https://example.com/pulls/568",
					"body": "Fixes #9", "author": null
				}] } }
			} }
		}));
	});
	server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("issueOrPullRequest");
		then.status(200).json_body(serde_json::json!({
			"data": { "repository": {
				"issue_8": { "__typename": "Issue", "title": "Track context", "url": null },
				"issue_9": { "__typename": "Issue", "title": "Reformat", "url": null }
			} }
		}));
	});
	let mut changesets = vec![changeset_from_commits("aaa1111", Some("bbb2222"))];

	enrich_with_server(&server, &mut changesets);

	assert_eq!(related_issue_ids(&changesets[0]), vec!["#8".to_string()]);
	let context = changesets[0]
		.context
		.as_ref()
		.unwrap_or_else(|| panic!("expected context"));
	assert_eq!(
		context.related_issues[0].url.as_deref(),
		Some("https://example.com/ifiokjr/monochange/issues/8")
	);
	assert_eq!(
		context
			.last_updated
			.as_ref()
			.and_then(|revision| revision.review_request.as_ref())
			.map(|review_request| review_request.id.as_str()),
		Some("#568")
	);
}

#[test]
fn enrich_changeset_context_keeps_closing_references_when_resolution_fails() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("associatedPullRequests");
		then.status(200).json_body(serde_json::json!({
			"data": { "repository": { "commit_0": { "associatedPullRequests": { "nodes": [{
				"number": 42, "title": "Add release context", "url": "https://example.com/pulls/42",
				"body": "Closes #7\nRefs #8", "author": null
			}] } } } }
		}));
	});
	let resolve = server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.body_includes("issueOrPullRequest");
		then.status(500);
	});
	let mut changesets = vec![changeset_from_commits("abc1234567890", None)];

	enrich_with_server(&server, &mut changesets);

	assert!(resolve.calls() >= 1);
	assert_eq!(related_issue_ids(&changesets[0]), vec!["#7".to_string()]);
}

#[test]
fn issue_resolution_response_requires_a_repository_payload() {
	let error = parse_issue_resolution_response(&serde_json::json!({ "data": null }), &[7])
		.expect_err("a response without a repository must fail");

	assert!(error.to_string().contains("no repository payload"));
	assert_eq!(
		parse_issue_resolution_response(
			&serde_json::json!({ "repository": { "issue_7": { "__typename": "Issue" } } }),
			&[7],
		)
		.unwrap_or_else(|error| panic!("bare repository payload: {error}")),
		BTreeMap::from([(
			7,
			ResolvedIssue {
				title: None,
				url: None,
			}
		)])
	);
}

#[test]
fn issue_resolution_query_aliases_each_number() {
	let query = build_issue_resolution_query("ifiokjr", "monochange", &[7, 569]);

	assert!(query.starts_with("query { repository(owner: \"ifiokjr\", name: \"monochange\") {"));
	assert!(query.contains(
		"issue_7: issueOrPullRequest(number: 7) { __typename ... on Issue { title url } }"
	));
	assert!(query.contains("issue_569: issueOrPullRequest(number: 569)"));
}

#[test]
fn issue_reference_without_a_number_is_dropped() {
	let issue = HostedIssueRef {
		provider: HostingProviderKind::GitHub,
		host: None,
		id: "GH-7".to_string(),
		title: None,
		url: None,
		relationship: HostedIssueRelationshipKind::ReferencedByReviewRequest,
	};

	assert_eq!(resolve_issue_reference(issue, Some(&BTreeMap::new())), None);
}

#[test]
fn strip_markdown_code_removes_fences_and_inline_spans() {
	let text = "Refs #1 and `#2`\n```rust\nlet x = \"#3\";\n~~~\n#4\n```\n~~~\n#5\n~~~\nafter #6";

	assert_eq!(strip_markdown_code(text), "Refs #1 and  \nafter #6\n");
}

#[test]
fn extract_issue_numbers_ignores_sibling_repository_shorthand_and_code() {
	let body = "Tracked as surfpool#802, see [pinapod#39](https://github.com/pina-rs/pinapod/pull/39).\nColour `#000000`, issue #12, not #12abc, `code`#13.";

	assert_eq!(
		extract_issue_numbers(body, Some("pina-rs/pina"))
			.into_iter()
			.collect::<Vec<_>>(),
		vec![12, 13]
	);
}

#[test]
fn review_request_query_uses_lean_pull_request_payload() {
	let query =
		build_review_request_batch_query("ifiokjr", "monochange", &["abc1234567890".to_string()]);

	assert!(query.contains("associatedPullRequests(first: 1)"));
	assert!(query.contains("body"));
	assert!(!query.contains("closingIssuesReferences"));
}

#[tokio::test(flavor = "multi_thread")]
async fn enrich_changeset_context_public_api_uses_source_configuration() {
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut changesets = vec![PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GenericGit,
			host: None,
			capabilities: HostingCapabilities::default(),
			introduced: Some(ChangesetRevision {
				actor: None,
				commit: Some(HostedCommitRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					sha: "abc1234567890".to_string(),
					short_sha: "abc1234".to_string(),
					url: None,
					authored_at: None,
					committed_at: None,
					author_name: None,
					author_email: None,
				}),
				review_request: None,
			}),
			last_updated: None,
			related_issues: Vec::new(),
		}),
	}];

	temp_env::async_with_vars(
		[
			("GITHUB_SERVER_URL", Some("https://example.com")),
			("GITHUB_TOKEN", None::<&str>),
		],
		enrich_changeset_context(&source, &mut changesets),
	)
	.await;

	let commit_url = changesets
		.first()
		.unwrap_or_else(|| panic!("expected one changeset"))
		.context
		.as_ref()
		.and_then(|context| context.introduced.as_ref())
		.and_then(|revision| revision.commit.as_ref())
		.and_then(|commit| commit.url.as_deref())
		.unwrap_or_else(|| panic!("expected commit url"));
	assert_eq!(
		commit_url,
		"https://example.com/ifiokjr/monochange/commit/abc1234567890"
	);
}

#[test]
fn enrich_changeset_context_falls_back_to_commit_annotations_when_batch_lookup_fails() {
	let server = MockServer::start();
	let failing_lookup = server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(500);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut changesets = vec![PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GenericGit,
			host: None,
			capabilities: HostingCapabilities::default(),
			introduced: Some(ChangesetRevision {
				actor: Some(HostedActorRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					id: None,
					login: Some("ifiokjr".to_string()),
					display_name: Some("Ifiok Jr.".to_string()),
					url: None,
					source: HostedActorSourceKind::CommitAuthor,
				}),
				commit: Some(HostedCommitRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					sha: "abc1234567890".to_string(),
					short_sha: "abc1234".to_string(),
					url: None,
					authored_at: None,
					committed_at: None,
					author_name: None,
					author_email: None,
				}),
				review_request: None,
			}),
			last_updated: None,
			related_issues: Vec::new(),
		}),
	}];

	temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				enrich_changeset_context_with_client(&client, &github, &mut changesets).await;
			});
	});

	assert!(
		failing_lookup.calls() >= 1,
		"expected at least one failed batch lookup"
	);
	let context = changesets
		.first()
		.and_then(|changeset| changeset.context.as_ref())
		.unwrap_or_else(|| panic!("expected context"));
	assert_eq!(context.provider, HostingProviderKind::GitHub);
	assert!(context.related_issues.is_empty());
	assert_eq!(
		context
			.introduced
			.as_ref()
			.and_then(|revision| revision.commit.as_ref())
			.and_then(|commit| commit.url.as_deref()),
		Some("https://example.com/ifiokjr/monochange/commit/abc1234567890")
	);
}

#[test]
fn batch_review_request_lookup_reports_github_failures_without_a_config_prefix() {
	let server = MockServer::start();
	let unauthorized = server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(401)
			.header("content-type", "application/json")
			.body(
				r#"{"message":"Bad credentials","documentation_url":"https://docs.github.com/rest"}"#,
			);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let error = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			load_review_request_batch_with_client(&client, &github, &["abc1234567890".to_string()])
				.await
				.err()
				.unwrap_or_else(|| panic!("expected unauthorized error"))
		});
	unauthorized.assert();
	insta::assert_snapshot!(error.to_string());
}

#[test]
fn batch_review_request_lookup_reports_missing_repository_payload_and_parses_body_issue_refs() {
	let server = MockServer::start();
	let missing_repository = server.mock(|when, then| {
		when.method(POST)
			.path("/graphql")
			.header_exists("content-type");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"data":{}}"#);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			let error = load_review_request_batch_with_client(
				&client,
				&github,
				&["abc1234567890".to_string()],
			)
			.await
			.err()
			.unwrap_or_else(|| panic!("expected missing repository error"));
			assert!(
				error
					.to_string()
					.contains("GitHub review-request lookup returned no repository payload")
			);
		});
	missing_repository.assert();

	let parsing_server = MockServer::start();
	let parsing_issues = parsing_server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				r#"{"data":{"repository":{"commit_0":{"associatedPullRequests":{"nodes":[{"number":42,"title":"Add release context","url":"https://example.com/pulls/42","body":"Closes #7, #9 and owner/repo#11\nRefs #8","author":{"login":"ifiokjr","url":"https://example.com/users/1"}}]}}}}}"#,
			);
	});
	github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&parsing_server);
			let review_requests = load_review_request_batch_with_client(
				&client,
				&github,
				&["abc1234567890".to_string()],
			)
			.await
			.unwrap_or_else(|error| panic!("batch lookup: {error}"));
			let issues = review_requests
				.get("abc1234567890")
				.and_then(|value| value.as_ref())
				.map(|related| related.issues.clone())
				.unwrap_or_default();
			assert_eq!(issues.len(), 3);
			assert!(issues.iter().any(|issue| {
				issue.id == "#7"
					&& issue.relationship == HostedIssueRelationshipKind::ClosedByReviewRequest
			}));
			assert!(issues.iter().any(|issue| {
				issue.id == "#9"
					&& issue.relationship == HostedIssueRelationshipKind::ClosedByReviewRequest
			}));
			assert!(issues.iter().any(|issue| {
				issue.id == "#8"
					&& issue.relationship == HostedIssueRelationshipKind::ReferencedByReviewRequest
			}));
		});
	parsing_issues.assert();
}

#[test]
fn extract_closing_issue_numbers_only_marks_closing_keywords() {
	let body = "Closes #7, #9 and ifiokjr/monochange#11\nRefs #8\nFixed #10 and refs #12";

	assert_eq!(
		extract_issue_numbers(body, Some("ifiokjr/monochange"))
			.into_iter()
			.collect::<Vec<_>>(),
		vec![7, 8, 9, 10, 11, 12]
	);
	assert_eq!(
		extract_closing_issue_numbers(body, Some("ifiokjr/monochange"))
			.into_iter()
			.collect::<Vec<_>>(),
		vec![7, 9, 10, 11]
	);
}

#[test]
fn extract_issue_numbers_skip_cross_repository_references() {
	let body = "Closes #7, #9 and actions/toolkit#2048\nRefs #8";

	// cross-repository references do not belong to the release repository
	assert_eq!(
		extract_issue_numbers(body, Some("ifiokjr/monochange"))
			.into_iter()
			.collect::<Vec<_>>(),
		vec![7, 8, 9]
	);
	// references are resolved against the prefix when it matches the repository
	assert_eq!(
		extract_issue_numbers(body, Some("actions/toolkit"))
			.into_iter()
			.collect::<Vec<_>>(),
		vec![7, 8, 9, 2048]
	);
	// without a configured repository only bare references resolve
	assert_eq!(
		extract_issue_numbers(body, None)
			.into_iter()
			.collect::<Vec<_>>(),
		vec![7, 8, 9]
	);
	assert_eq!(
		extract_closing_issue_numbers(body, Some("ifiokjr/monochange"))
			.into_iter()
			.collect::<Vec<_>>(),
		vec![7, 9]
	);
}

#[test]
fn comment_released_issues_skips_existing_markers_and_posts_missing_comments() {
	let server = MockServer::start();
	let list_issue_seven_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_issue_seven_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/issues/7#comment-1\"}");
	});
	let list_issue_eight_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/8/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body(
				r#"[{"html_url":"https://example.com/issues/8#comment-1","body":"Released in v1.2.0.\n\n<!-- monochange:released-in:v1.2.0 -->"}]"#,
			);
	});
	let close_issue_seven = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/7");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let close_issue_eight = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/8");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let list_issue_nine_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/9/comments");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let create_issue_nine_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/9/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/issues/9#comment-1\"}");
	});

	let close_issue_nine = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/issues/9");
		then.status(200)
			.header("content-type", "application/json")
			.body(r#"{"state":"closed"}"#);
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: None,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let mut manifest = sample_manifest();
	manifest.changesets = vec![PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("add release context".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GitHub,
			host: Some("example.com".to_string()),
			capabilities: github_hosting_capabilities(),
			introduced: None,
			last_updated: None,
			related_issues: vec![
				HostedIssueRef {
					provider: HostingProviderKind::GitHub,
					host: Some("example.com".to_string()),
					id: "#7".to_string(),
					title: Some("Track release context".to_string()),
					url: Some("https://example.com/issues/7".to_string()),
					relationship: HostedIssueRelationshipKind::ClosedByReviewRequest,
				},
				HostedIssueRef {
					provider: HostingProviderKind::GitHub,
					host: Some("example.com".to_string()),
					id: "#8".to_string(),
					title: Some("Existing comment".to_string()),
					url: Some("https://example.com/issues/8".to_string()),
					relationship: HostedIssueRelationshipKind::ClosedByReviewRequest,
				},
				HostedIssueRef {
					provider: HostingProviderKind::GitHub,
					host: Some("example.com".to_string()),
					id: "#9".to_string(),
					title: Some("Mentioned without a closing keyword".to_string()),
					url: Some("https://example.com/issues/9".to_string()),
					relationship: HostedIssueRelationshipKind::ReferencedByReviewRequest,
				},
			],
		}),
	}];

	let plans = plan_released_issue_comments(&github, &manifest);
	assert_eq!(plans.len(), 3);
	assert!(
		plans
			.iter()
			.all(|plan| plan.body.contains("Released in v1.2.0."))
	);
	// Only closing-keyword issues are marked for closure; plain mentions
	// stay open even when the release comment is posted.
	for plan in &plans {
		let expected_close = plan.issue_id != "#9";
		assert_eq!(
			plan.close, expected_close,
			"unexpected close flag for {}",
			plan.issue_id
		);
	}

	let outcomes = temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				comment_released_issues_with_client(&client, &github, &plans).await
			})
			.unwrap_or_else(|error| panic!("comment released issues: {error}"))
	});

	list_issue_seven_comments.assert();
	create_issue_seven_comment.assert();
	list_issue_eight_comments.assert();
	list_issue_nine_comments.assert();
	create_issue_nine_comment.assert();
	close_issue_seven.assert();
	close_issue_eight.assert();
	assert_eq!(
		close_issue_nine.calls(),
		0,
		"a plain issue mention must never be closed by the release"
	);

	assert!(outcomes.iter().any(|outcome| {
		outcome.issue_id == "#7" && outcome.operation == GitHubIssueCommentOperation::Closed
	}));
	assert!(outcomes.iter().any(|outcome| {
		outcome.issue_id == "#8"
			&& outcome.operation == GitHubIssueCommentOperation::SkippedExisting
	}));
	assert!(outcomes.iter().any(|outcome| {
		outcome.issue_id == "#9" && outcome.operation == GitHubIssueCommentOperation::Created
	}));
}

#[test]
fn comment_released_issues_skips_missing_issues_instead_of_failing() {
	let server = MockServer::start();
	// The issue does not exist (deleted or private): the comment listing 404s.
	let list_issue_seven_comments = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(404)
			.header("content-type", "application/json")
			.body(r#"{"message":"Not Found"}"#);
	});
	let create_issue_seven_comment = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/7/comments");
		then.status(201)
			.header("content-type", "application/json")
			.body("{\"html_url\":\"https://example.com/issues/7#comment-1\"}");
	});
	let github = SourceConfiguration {
		provider: SourceProvider::GitHub,
		host: None,
		api_url: Some(server.base_url()),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let plans = vec![GitHubIssueCommentPlan {
		repository: "ifiokjr/monochange".to_string(),
		issue_id: "#7".to_string(),
		issue_url: Some("https://example.com/issues/7".to_string()),
		body: "Released in v1.2.0.".to_string(),
		close: true,
	}];
	let outcomes = temp_env::with_var("GITHUB_SERVER_URL", Some("https://example.com"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(async {
				let client = build_test_client(&server);
				comment_released_issues_with_client(&client, &github, &plans).await
			})
			.unwrap_or_else(|error| panic!("comment released issues: {error}"))
	});

	list_issue_seven_comments.assert();
	// No comment must be posted and no close attempted for a missing issue.
	assert!(!create_issue_seven_comment.calls() > 0);
	assert_eq!(outcomes.len(), 1);
	assert_eq!(
		outcomes[0].issue_id, "#7",
		"expected the missing issue to be reported"
	);
	assert_eq!(
		outcomes[0].operation,
		GitHubIssueCommentOperation::SkippedMissing
	);
}

fn sample_release_request() -> GitHubReleaseRequest {
	GitHubReleaseRequest {
		provider: SourceProvider::GitHub,
		repository: "ifiokjr/monochange".to_string(),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		target_id: "sdk".to_string(),
		target_kind: ReleaseOwnerKind::Group,
		tag_name: "v1.2.0".to_string(),
		name: "sdk 1.2.0".to_string(),
		body: Some(
			"Grouped release for `sdk`.\n\n## Features\n\n- add github publishing".to_string(),
		),
		draft: false,
		prerelease: false,
		generate_release_notes: false,
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn publish_release_pull_request_surfaces_the_body_limit_hint() {
	let server = MockServer::start();
	let lookup = server.mock(|when, then| {
		when.method(GET).path("/repos/ifiokjr/monochange/pulls");
		then.status(200)
			.header("content-type", "application/json")
			.body("[]");
	});
	let rejected = server.mock(|when, then| {
		when.method(POST).path("/repos/ifiokjr/monochange/pulls");
		then.status(422)
			.header("content-type", "application/json")
			.body(
				r#"{"message":"Validation Failed","errors":[{"resource":"Issue","code":"custom","field":"body","message":"body is too long (maximum is 65536 characters)"}]}"#,
			);
	});
	let client = build_test_client(&server);
	let request = sample_pull_request_request();

	let error = publish_release_pull_request_with_client(&client, &request)
		.await
		.err()
		.unwrap_or_else(|| panic!("expected the create call to be rejected"));

	let rendered = error.to_string();
	assert!(rendered.contains("status 422"), "{rendered}");
	assert!(rendered.contains("body is too long"), "{rendered}");
	assert!(
		rendered.contains("max_body_chars") && rendered.contains("body_style"),
		"the error names the settings that bound the body: {rendered}"
	);
	lookup.assert();
	rejected.assert();
}

pub(super) fn sample_pull_request_request() -> GitHubPullRequestRequest {
	GitHubPullRequestRequest {
		provider: SourceProvider::GitHub,
		repository: "ifiokjr/monochange".to_string(),
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		base_branch: "main".to_string(),
		head_branch: "monochange/release/release".to_string(),
		title: "chore(release): prepare release".to_string(),
		body: "## Prepared release\n\n### sdk 1.2.0\n\n#### Features\n\n- add github publishing"
			.to_string(),
		labels: vec!["release".to_string(), "automated".to_string()],
		auto_merge: false,
		commit_message: CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: None,
		},
		body_truncation: None,
	}
}

fn build_test_client(server: &MockServer) -> GitHubClient {
	build_github_client("test-token", Some(&server.base_url()))
		.unwrap_or_else(|error| panic!("github client: {error}"))
}

fn github_release_section(title: &str, entries: Vec<&str>) -> ReleaseNotesSection {
	ReleaseNotesSection {
		title: title.to_string(),
		collapsed: false,
		entries: entries.into_iter().map(str::to_string).collect(),
	}
}

fn github_release_changelog(
	owner_id: &str,
	owner_kind: ReleaseOwnerKind,
	summary: Vec<String>,
	sections: Vec<ReleaseNotesSection>,
	rendered: &str,
) -> ReleaseManifestChangelog {
	ReleaseManifestChangelog {
		owner_id: owner_id.to_string(),
		owner_kind,
		output: "default".to_string(),
		stream: "default".to_string(),
		path: PathBuf::from(format!("{owner_id}.md")),
		format: monochange_core::ChangelogFormat::Monochange,
		notes: ReleaseNotesDocument {
			title: "1.2.0".to_string(),
			summary,
			sections,
		},
		rendered: rendered.to_string(),
	}
}

fn github_group_release_target(
	rendered_title: &str,
	rendered_changelog_title: &str,
) -> ReleaseManifestTarget {
	ReleaseManifestTarget {
		id: "sdk".to_string(),
		kind: ReleaseOwnerKind::Group,
		version: "1.2.0".to_string(),
		tag: true,
		release: true,
		version_format: VersionFormat::Primary,
		tag_name: "sdk-v1.2.0".to_string(),
		rendered_title: rendered_title.to_string(),
		rendered_changelog_title: rendered_changelog_title.to_string(),
		floating_tags: Vec::new(),
		members: vec!["core".to_string(), "cli".to_string()],
	}
}

fn github_package_release_target(id: &str) -> ReleaseManifestTarget {
	ReleaseManifestTarget {
		id: id.to_string(),
		kind: ReleaseOwnerKind::Package,
		version: "1.2.0".to_string(),
		tag: true,
		release: true,
		version_format: VersionFormat::Primary,
		tag_name: format!("{id}-v1.2.0"),
		rendered_title: format!("{id} 1.2.0"),
		rendered_changelog_title: format!("{id} 1.2.0"),
		floating_tags: Vec::new(),
		members: Vec::new(),
	}
}

fn github_release_source() -> SourceConfiguration {
	SourceConfiguration {
		releases: ProviderReleaseSettings {
			source: ProviderReleaseNotesSource::Monochange,
			..ProviderReleaseSettings::default()
		},
		..sample_source(None)
	}
}

#[test]
fn release_body_uses_github_group_changelog_without_member_rollup_when_group_has_notes() {
	let source = github_release_source();
	let target = github_group_release_target("sdk 1.2.0", "sdk changelog 1.2.0");
	let mut manifest = sample_manifest();
	manifest.changelogs = vec![
		github_release_changelog(
			"sdk",
			ReleaseOwnerKind::Group,
			vec!["Group summary".to_string()],
			vec![github_release_section("Features", vec!["- group feature"])],
			"## sdk changelog 1.2.0\n\nGroup summary\n\n### Features\n\n- group feature\n",
		),
		github_release_changelog(
			"core",
			ReleaseOwnerKind::Package,
			vec!["Core summary".to_string()],
			vec![
				github_release_section("Features", vec!["- core feature\n_Packages: core_"]),
				github_release_section("Empty", vec![]),
			],
			"## core 1.2.0",
		),
	];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert!(!body.contains("sdk changelog 1.2.0"), "body:\n{body}");
	assert!(body.contains("Group summary"), "body:\n{body}");
	assert!(body.contains("## Features"), "body:\n{body}");
	assert!(!body.contains("### Features"), "body:\n{body}");
	assert!(body.contains("- group feature"), "body:\n{body}");
	assert!(!body.contains("Member package changelogs"), "body:\n{body}");
	assert!(!body.contains("Core summary"), "body:\n{body}");
	assert!(!body.contains("- core feature"), "body:\n{body}");
}

#[test]
fn release_body_selects_the_configured_github_changelog_output() {
	let mut source = github_release_source();
	source.releases.changelog_output = "user".to_string();
	let target = github_package_release_target("core");
	let mut manifest = sample_manifest();
	let mut developer = github_release_changelog(
		"core",
		ReleaseOwnerKind::Package,
		Vec::new(),
		vec![github_release_section("Changed", vec!["developer details"])],
		"developer details",
	);
	developer.output = "default".to_string();
	let mut user = github_release_changelog(
		"core",
		ReleaseOwnerKind::Package,
		Vec::new(),
		vec![github_release_section(
			"Improvements",
			vec!["faster previews"],
		)],
		"faster previews",
	);
	user.output = "user".to_string();

	user.stream = "user".to_string();
	manifest.changelogs = vec![developer, user];

	assert_eq!(
		release_body(&source, &manifest, &target).as_deref(),
		Some("faster previews")
	);
}

#[test]
fn release_body_uses_minimal_body_when_github_group_and_member_notes_are_empty_fallbacks() {
	let source = github_release_source();
	let target = github_group_release_target("sdk release title", "");
	let mut manifest = sample_manifest();
	manifest.changelogs = vec![
		github_release_changelog(
			"sdk",
			ReleaseOwnerKind::Group,
			vec![],
			vec![github_release_section(
				"Other",
				vec!["No group-facing notes were recorded for this release."],
			)],
			"## sdk\n\nNo group-facing notes were recorded for this release.",
		),
		github_release_changelog(
			"core",
			ReleaseOwnerKind::Package,
			vec![],
			vec![github_release_section(
				"Other",
				vec![
					"No package-specific changes were recorded; `core` was updated to 1.2.0 as part of group `sdk`.",
				],
			)],
			"## core 1.2.0",
		),
	];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert!(body.contains("prepare release"), "body:\n{body}");
	assert!(!body.contains("Member package changelogs"), "body:\n{body}");
	assert!(!body.contains("## `core`"), "body:\n{body}");
	assert!(!body.contains("No group-facing notes"), "body:\n{body}");
	assert!(
		!body.contains("No package-specific changes"),
		"body:\n{body}"
	);
}

#[test]
fn release_body_renders_the_merged_group_changelog_without_member_sections() {
	let source = github_release_source();
	let target = github_group_release_target("sdk release title", "");
	let mut manifest = sample_manifest();
	// A group release body is the group changelog, which already merges every
	// member change into one deduplicated entry per change. Member changelogs
	// must never be rolled up as per-package sections.
	manifest.changelogs = vec![
		github_release_changelog(
			"sdk",
			ReleaseOwnerKind::Group,
			vec![],
			vec![
				github_release_section(
					"Features",
					vec!["- add core feature\n_Packages:_ 🟠 _core_"],
				),
				github_release_section(
					"Fixes",
					vec!["- fix shared bug\n_Packages:_ 🟢 _core_, 🟢 _cli_"],
				),
			],
			"## sdk 1.2.0\n\n### Features\n\n- add core feature\n_Packages:_ 🟠 _core_\n\n### Fixes\n\n- fix shared bug\n_Packages:_ 🟢 _core_, 🟢 _cli_",
		),
		github_release_changelog(
			"core",
			ReleaseOwnerKind::Package,
			vec![],
			vec![github_release_section("Fixes", vec!["- fix core bug"])],
			"## core 1.2.0",
		),
	];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert_eq!(
		body,
		"## Features\n\n- add core feature\n_Packages:_ 🟠 _core_\n\n## Fixes\n\n- fix shared bug\n_Packages:_ 🟢 _core_, 🟢 _cli_"
	);
	assert!(!body.contains("## `core`"), "body:\n{body}");
	assert!(!body.contains("fix core bug"), "body:\n{body}");
}

#[test]
fn release_body_falls_back_to_minimal_body_when_github_group_notes_are_empty() {
	let source = github_release_source();
	let target = github_group_release_target("sdk release title", "");
	let mut manifest = sample_manifest();
	manifest.changelogs = vec![
		github_release_changelog(
			"sdk",
			ReleaseOwnerKind::Group,
			vec![],
			vec![github_release_section(
				"Other",
				vec!["No group-facing notes were recorded for this release."],
			)],
			"## sdk\n\nNo group-facing notes were recorded for this release.",
		),
		github_release_changelog(
			"core",
			ReleaseOwnerKind::Package,
			vec![],
			vec![
				github_release_section("Fixes", vec!["- fix core bug"]),
				github_release_section(
					"Other",
					vec![
						"No package-specific changes were recorded; `core` was updated to 1.2.0 as part of group `sdk`.",
					],
				),
			],
			"## core 1.2.0",
		),
	];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert!(body.contains("prepare release"), "body:\n{body}");
	assert!(!body.contains("## `core`"), "body:\n{body}");
	assert!(!body.contains("No group-facing notes"), "body:\n{body}");
	assert!(
		!body.contains("No package-specific changes"),
		"body:\n{body}"
	);
}

#[test]
fn release_body_does_not_duplicate_github_member_notes_already_in_group() {
	let source = github_release_source();
	let target = github_group_release_target("sdk 1.2.0", "sdk changelog 1.2.0");
	let mut manifest = sample_manifest();
	manifest.changelogs = vec![
		github_release_changelog(
			"sdk",
			ReleaseOwnerKind::Group,
			vec![],
			vec![github_release_section("Features", vec!["- shared feature"])],
			"## sdk changelog 1.2.0\n\n### Features\n\n- shared feature",
		),
		github_release_changelog(
			"core",
			ReleaseOwnerKind::Package,
			vec![],
			vec![github_release_section(
				"Features",
				vec!["- shared feature\n_Packages: core_"],
			)],
			"## core 1.2.0",
		),
	];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert_eq!(body, "## Features\n\n- shared feature");
}

#[test]
fn release_body_publishes_a_shared_changeset_exactly_once() {
	let source = github_release_source();
	let target = github_group_release_target("sdk release title", "");
	let mut manifest = sample_manifest();
	// One changeset routed to three sections for three packages. The group
	// changelog merges it into the breaking section and lists every package, so
	// the published body must carry one entry rather than one per section.
	manifest.changelogs = vec![github_release_changelog(
		"sdk",
		ReleaseOwnerKind::Group,
		vec![],
		vec![github_release_section(
			"Breaking changes",
			vec!["- **split floats and fixed.**\n  _Packages:_ 🔴 _core_, 🟠 _app_, ⚪ _cli_"],
		)],
		"## sdk 1.2.0\n\n### Breaking changes\n\n- **split floats and fixed.**\n  _Packages:_ 🔴 _core_, 🟠 _app_, ⚪ _cli_",
	)];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert_eq!(
		body.matches("split floats and fixed").count(),
		1,
		"the shared change must appear once in the release body:\n{body}"
	);
	assert_eq!(
		body.matches("_Packages:_").count(),
		1,
		"the package line must appear once in the release body:\n{body}"
	);
	assert!(
		body.contains("_Packages:_ 🔴 _core_, 🟠 _app_, ⚪ _cli_"),
		"every affected package must survive with its own bump symbol:\n{body}"
	);
	assert!(
		!body.contains("## Features") && !body.contains("## Documentation"),
		"the lower-priority sections must not repeat the change:\n{body}"
	);
}

#[test]
fn release_body_ignores_github_member_changelogs_for_package_targets() {
	let source = github_release_source();
	let target = ReleaseManifestTarget {
		id: "core".to_string(),
		kind: ReleaseOwnerKind::Package,
		version: "1.2.0".to_string(),
		tag: true,
		release: true,
		version_format: VersionFormat::Namespaced,
		tag_name: "core-v1.2.0".to_string(),
		rendered_title: String::new(),
		rendered_changelog_title: String::new(),
		floating_tags: Vec::new(),
		members: vec![],
	};
	let mut manifest = sample_manifest();
	manifest.changelogs = vec![github_release_changelog(
		"core",
		ReleaseOwnerKind::Package,
		vec![],
		vec![github_release_section("Fixes", vec!["- fix package bug"])],
		"## core 1.2.0\n\n### Fixes\n\n- fix package bug",
	)];

	let body = release_body(&source, &manifest, &target).expect("release body");

	assert_eq!(body, "## Fixes\n\n- fix package bug");
}

#[test]
fn provider_body_from_changelog_rendered_strips_title_and_promotes_github_sections() {
	assert_eq!(
		provider_body_from_changelog_rendered(
			"## sdk 1.2.0 (2026-04-06)\n\nGroup summary\n\n### Features\n\n- group feature\n"
		),
		"Group summary\n\n## Features\n\n- group feature"
	);
	assert_eq!(
		provider_body_from_changelog_rendered("## 1.2.0\n\n### Features\n\n#### Big change\n"),
		"## Features\n\n### Big change"
	);
	assert_eq!(
		provider_body_from_changelog_rendered("faster previews"),
		"faster previews"
	);
	assert_eq!(provider_body_from_changelog_rendered("## 1.0.0"), "");
}

pub(super) fn sample_source(api_url: Option<String>) -> SourceConfiguration {
	SourceConfiguration {
		provider: SourceProvider::GitHub,
		owner: "ifiokjr".to_string(),
		repo: "monochange".to_string(),
		host: None,
		api_url,
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	}
}

fn sample_source_with_verified_commits(api_url: Option<String>) -> SourceConfiguration {
	SourceConfiguration {
		pull_requests: ProviderMergeRequestSettings {
			verified_commits: true,
			..ProviderMergeRequestSettings::default()
		},
		..sample_source(api_url)
	}
}

pub(super) fn sample_manifest() -> ReleaseManifest {
	ReleaseManifest {
		command: "release".to_string(),
		dry_run: true,
		version: Some("1.2.0".to_string()),
		group_version: Some("1.2.0".to_string()),
		release_targets: vec![ReleaseManifestTarget {
			id: "sdk".to_string(),
			kind: ReleaseOwnerKind::Group,
			version: "1.2.0".to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Primary,
			tag_name: "v1.2.0".to_string(),
			rendered_title: "test title".to_string(),
			rendered_changelog_title: "test changelog title".to_string(),
			floating_tags: Vec::new(),
			members: vec![
				"cargo:crates/core/Cargo.toml".to_string(),
				"cargo:crates/app/Cargo.toml".to_string(),
			],
		}],
		package_publications: vec![],
		released_packages: vec!["workflow-core".to_string(), "workflow-app".to_string()],
		changed_files: vec![PathBuf::from("Cargo.toml")],
		changelogs: vec![ReleaseManifestChangelog {
			owner_id: "sdk".to_string(),
			owner_kind: ReleaseOwnerKind::Group,
			output: "default".to_string(),
			stream: "default".to_string(),
			path: PathBuf::from("changelog.md"),
			format: monochange_core::ChangelogFormat::Monochange,
			notes: ReleaseNotesDocument {
				title: "1.2.0".to_string(),
				summary: vec!["Grouped release for `sdk`.".to_string()],
				sections: vec![ReleaseNotesSection {
					title: "Features".to_string(),
					collapsed: false,
					entries: vec!["- add github publishing".to_string()],
				}],
			},
			rendered:
				"## 1.2.0\n\nGrouped release for `sdk`.\n\n### Features\n\n- add github publishing"
					.to_string(),
		}],
		changesets: Vec::new(),
		deleted_changesets: Vec::new(),
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: Vec::new(),
			groups: Vec::new(),
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	}
}

pub(super) fn with_github_env<R>(token: Option<&str>, action: impl FnOnce() -> R) -> R {
	temp_env::with_var("GITHUB_TOKEN", token, action)
}

fn seed_git_repository() -> (tempfile::TempDir, PathBuf) {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let bare = tempdir.path().join("origin.git");
	let repo = tempdir.path().join("repo");
	git(
		tempdir.path(),
		&[
			"init",
			"--bare",
			"--initial-branch=main",
			bare.to_string_lossy().as_ref(),
		],
	);
	git(
		tempdir.path(),
		&[
			"init",
			"--initial-branch=main",
			repo.to_string_lossy().as_ref(),
		],
	);
	git(&repo, &["config", "user.name", "monochange Tests"]);
	git(&repo, &["config", "user.email", "monochange@example.com"]);
	git(&repo, &["config", "commit.gpgsign", "false"]);

	git(&repo, &["config", "commit.gpgsign", "false"]);
	fs::write(repo.join("release.txt"), "before\n")
		.unwrap_or_else(|error| panic!("write release file: {error}"));
	git(&repo, &["add", "release.txt"]);
	git(&repo, &["commit", "-m", "initial"]);
	git(
		&repo,
		&["remote", "add", "origin", bare.to_string_lossy().as_ref()],
	);
	git(&repo, &["push", "-u", "origin", "main"]);
	fs::write(repo.join("release.txt"), "after\n")
		.unwrap_or_else(|error| panic!("update release file: {error}"));
	(tempdir, repo)
}

#[test]
fn github_commit_client_from_env_requires_commit_token_or_github_token() {
	let source = sample_source(None);

	let result = temp_env::with_vars(
		[
			("GITHUB_COMMIT_TOKEN", None::<&str>),
			("GITHUB_TOKEN", None::<&str>),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_commit_client_from_env(&source) })
		},
	);

	assert_eq!(
		result
			.err()
			.map(|error| error.to_string()),
		Some("config error: set `GITHUB_COMMIT_TOKEN` (or `GITHUB_TOKEN`) for GitHub commit verification".to_string())
	);
}

#[test]
fn github_commit_client_from_env_prefers_github_commit_token_over_github_token() {
	let source = sample_source(None);

	let result = temp_env::with_vars(
		[
			("GITHUB_COMMIT_TOKEN", Some("commit-token")),
			("GITHUB_TOKEN", Some("github-token")),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_commit_client_from_env(&source) })
		},
	);

	assert!(result.is_ok());
}

/// Serialize tests that mutate process-wide GitHub auth env vars (`GITHUB_TOKEN`,
/// `GH_TOKEN`, `PATH`) so they cannot race each other or parallel git-seeding
/// tests under the shared-process `cargo test`/`cargo llvm-cov` runners.
/// nextest isolates each test in its own process, but this lock keeps the
/// standard runners deterministic too.
static GH_ENV_LOCK: Mutex<()> = Mutex::new(());

#[cfg(unix)]
fn write_fake_gh(dir: &Path, script: &str) -> PathBuf {
	use std::os::unix::fs::PermissionsExt;

	let gh = dir.join("gh");
	fs::write(&gh, script).unwrap_or_else(|error| panic!("write fake gh: {error}"));
	let mut perms = fs::metadata(&gh).unwrap().permissions();
	perms.set_mode(0o755);
	fs::set_permissions(&gh, perms).unwrap();
	gh
}

/// Prepend `dir` to the current `PATH` so a fake `gh` is resolved first while
/// every other executable (notably `git` used by parallel tests) stays findable.
#[cfg(unix)]
fn path_with_gh_dir(dir: &Path) -> String {
	let current = env::var("PATH").unwrap_or_default();
	format!("{}:{}", dir.to_string_lossy(), current)
}

/// Resolve the absolute path of an executable on the current `PATH`.
#[cfg(unix)]
fn resolve_executable(name: &str) -> Option<PathBuf> {
	let path = env::var("PATH").ok()?;

	for dir in path.split(':') {
		let candidate = Path::new(dir).join(name);

		if candidate.is_file() {
			return Some(candidate);
		}
	}

	None
}

/// Build a `PATH` containing only a symlink to the real `git` so `gh` is
/// genuinely unresolvable (ENOENT) while parallel git-seeding tests keep working.
#[cfg(unix)]
fn path_without_gh_but_with_git(dir: &Path) -> String {
	let git = resolve_executable("git").expect("git must be on PATH for tests");
	std::os::unix::fs::symlink(&git, dir.join("git"))
		.unwrap_or_else(|error| panic!("symlink git: {error}"));
	dir.to_string_lossy().to_string()
}

#[test]
fn github_client_from_env_uses_github_token_when_set() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let source = sample_source(None);

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", Some("env-token")),
			("GH_TOKEN", None::<&str>),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	assert!(
		result.is_ok(),
		"GITHUB_TOKEN should produce a client: {result:?}"
	);
}

#[test]
fn github_client_from_env_falls_back_to_gh_token_when_github_token_absent() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let source = sample_source(None);

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", None::<&str>),
			("GH_TOKEN", Some("gh-env-token")),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	assert!(
		result.is_ok(),
		"GH_TOKEN should produce a client: {result:?}"
	);
}

#[cfg(unix)]
#[test]
fn github_client_from_env_prefers_github_token_over_gh_cli() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	// A failing `gh` proves the env token is used instead of the CLI fallback.
	write_fake_gh(dir.path(), "#!/bin/sh\nexit 1\n");
	let source = sample_source(None);
	let path = path_with_gh_dir(dir.path());

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", Some("env-token")),
			("GH_TOKEN", None::<&str>),
			("PATH", Some(path.as_str())),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	assert!(
		result.is_ok(),
		"GITHUB_TOKEN should win over the gh CLI fallback: {result:?}"
	);
}

#[cfg(unix)]
#[test]
fn github_client_from_env_falls_back_to_gh_cli_when_no_env_token() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	write_fake_gh(dir.path(), "#!/bin/sh\nprintf '%s' 'cli-token'\n");
	let source = sample_source(None);
	let path = path_with_gh_dir(dir.path());

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", None::<&str>),
			("GH_TOKEN", None::<&str>),
			("PATH", Some(path.as_str())),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	assert!(
		result.is_ok(),
		"gh CLI fallback should produce a client: {result:?}"
	);
}

#[cfg(unix)]
#[test]
fn github_client_from_env_errors_when_gh_cli_fails() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	write_fake_gh(dir.path(), "#!/bin/sh\necho 'not logged in' 1>&2\nexit 1\n");
	let source = sample_source(None);
	let path = path_with_gh_dir(dir.path());

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", None::<&str>),
			("GH_TOKEN", None::<&str>),
			("PATH", Some(path.as_str())),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("gh auth token"),
		"error should mention `gh auth token`: {error}"
	);
}

#[cfg(unix)]
#[test]
fn github_client_from_env_errors_when_gh_cli_fails_with_empty_stderr() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	// `gh` exits non-zero without writing to stderr, exercising the empty-stderr
	// suffix branch of the non-zero-exit error message.
	write_fake_gh(dir.path(), "#!/bin/sh\nexit 1\n");
	let source = sample_source(None);
	let path = path_with_gh_dir(dir.path());

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", None::<&str>),
			("GH_TOKEN", None::<&str>),
			("PATH", Some(path.as_str())),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("exited with status 1"),
		"error should report the non-zero exit status: {error}"
	);
	assert!(
		error.contains("gh auth token"),
		"error should mention `gh auth token`: {error}"
	);
}

#[cfg(unix)]
#[test]
fn github_client_from_env_errors_when_gh_cli_returns_empty_token() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	write_fake_gh(dir.path(), "#!/bin/sh\nprintf ''\n");
	let source = sample_source(None);
	let path = path_with_gh_dir(dir.path());

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", None::<&str>),
			("GH_TOKEN", None::<&str>),
			("PATH", Some(path.as_str())),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("empty token"),
		"error should mention the empty token: {error}"
	);
}

#[cfg(unix)]
#[test]
fn github_client_from_env_errors_when_gh_cli_spawn_fails() {
	let _guard = GH_ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
	let dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	// Replace `PATH` with a directory that only exposes `git`, so `gh` is
	// genuinely unresolvable and `tokio::process::Command::new("gh")` fails with
	// ENOENT. The `git` symlink keeps parallel git-seeding tests working.
	let path = path_without_gh_but_with_git(dir.path());
	let source = sample_source(None);

	let result = temp_env::with_vars(
		[
			("GITHUB_TOKEN", None::<&str>),
			("GH_TOKEN", None::<&str>),
			("PATH", Some(path.as_str())),
		],
		|| {
			let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
			runtime.block_on(async { github_client_from_env(&source).await })
		},
	);

	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("gh auth token"),
		"error should mention `gh auth token`: {error}"
	);
}

#[test]
fn read_release_tree_files_keeps_bytes_modes_and_deletions() {
	use std::os::unix::fs::PermissionsExt;

	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	fs::create_dir(root.join("skipped_dir")).unwrap();
	fs::write(root.join("logo.bin"), [0xff, 0x00]).unwrap();
	fs::write(root.join("run.sh"), "#!/bin/sh").unwrap();
	let mut permissions = fs::metadata(root.join("run.sh")).unwrap().permissions();
	permissions.set_mode(0o755);
	fs::set_permissions(root.join("run.sh"), permissions).unwrap();
	std::os::unix::fs::symlink("logo.bin", root.join("link")).unwrap();

	let files = read_release_tree_files(
		root,
		&[
			PathBuf::from("skipped_dir"),
			root.join("logo.bin"),
			PathBuf::from("run.sh"),
			PathBuf::from("link"),
			PathBuf::from(".changeset/old.md"),
		],
	)
	.unwrap_or_else(|error| panic!("read release tree files: {error}"));

	assert_eq!(
		files,
		vec![
			ReleaseTreeFile {
				path: "logo.bin".to_string(),
				content: Some(vec![0xff, 0x00]),
				mode: "100644",
			},
			ReleaseTreeFile {
				path: "run.sh".to_string(),
				content: Some(b"#!/bin/sh".to_vec()),
				mode: "100755",
			},
			ReleaseTreeFile {
				path: "link".to_string(),
				content: Some(b"logo.bin".to_vec()),
				mode: "120000",
			},
			ReleaseTreeFile {
				path: ".changeset/old.md".to_string(),
				content: None,
				mode: "100644",
			},
		]
	);
}

#[test]
fn read_release_tree_files_reports_unreadable_files() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	// A socket exists but cannot be read as a file, even by root.
	let _listener = std::os::unix::net::UnixListener::bind(root.join("release.sock")).unwrap();

	let error = read_release_tree_files(root, &[PathBuf::from("release.sock")])
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();

	assert!(
		error.contains("read release file `release.sock`"),
		"error names the file: {error}"
	);
}

fn release_tree_files() -> Vec<ReleaseTreeFile> {
	vec![
		ReleaseTreeFile {
			path: "changelog.md".to_string(),
			content: Some(b"hello".to_vec()),
			mode: "100644",
		},
		ReleaseTreeFile {
			path: "logo.bin".to_string(),
			content: Some(vec![0xff, 0x00]),
			mode: "100644",
		},
		ReleaseTreeFile {
			path: ".changeset/old.md".to_string(),
			content: None,
			mode: "100644",
		},
	]
}

fn mock_release_tree_base_commit(server: &MockServer) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(GET)
			.path("/repos/acme/widgets/git/commits/base123")
			.header("authorization", "Bearer workflow-token");
		then.status(200).json_body(json!({
			"sha": "base123",
			"message": "base",
			"tree": { "sha": "base_tree" },
			"parents": [],
			"verification": { "verified": true, "reason": "valid" },
		}));
	})
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_inlines_text_and_uploads_only_binary_blobs() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let binary_blob = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/blobs")
			.json_body(json!({ "content": "/wA=", "encoding": "base64" }));
		then.status(201).json_body(json!({ "sha": "blob_binary" }));
	});
	let tree = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.json_body(json!({
				"base_tree": "base_tree",
				"tree": [
					{ "path": "changelog.md", "mode": "100644", "type": "blob", "content": "hello" },
					{ "path": "logo.bin", "mode": "100644", "type": "blob", "sha": "blob_binary" },
					{ "path": ".changeset/old.md", "mode": "100644", "type": "blob", "sha": null },
				],
			}));
		then.status(201).json_body(json!({ "sha": "release_tree" }));
	});
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", None),
			("GH_TOKEN", Some("workflow-token")),
			("GITHUB_API_URL", Some(base_url.as_str())),
		],
		create_release_tree(None, "acme", "widgets", "base123", &release_tree_files()),
	)
	.await;

	base_commit.assert();
	binary_blob.assert();
	tree.assert();
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

/// A release the size of a 100-crate workspace: changelogs, manifests, a
/// lockfile, and consumed changesets.
fn large_release_tree_files() -> Vec<ReleaseTreeFile> {
	(0..150)
		.map(|index| {
			ReleaseTreeFile {
				path: format!("crates/crate_{index}/changelog.md"),
				content: (index % 10 != 0).then(|| format!("# crate_{index}\n").into_bytes()),
				mode: "100644",
			}
		})
		.collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_sends_a_large_text_release_in_one_tree_request() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let blobs = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/blobs");
		then.status(201)
			.json_body(json!({ "sha": "unexpected_blob" }));
	});
	let tree = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.json_body_includes(r#"{ "base_tree": "base_tree" }"#)
			.is_true(|request| {
				let body: serde_json::Value =
					serde_json::from_slice(request.body_ref()).unwrap_or_default();
				let entries = body["tree"].as_array().cloned().unwrap_or_default();
				entries.len() == 150
					&& entries[1]["content"] == "# crate_1\n"
					&& entries[10]["sha"].is_null()
					&& entries[10].get("content").is_none()
			});
		then.status(201).json_body(json!({ "sha": "release_tree" }));
	});
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&large_release_tree_files(),
		),
	)
	.await;

	base_commit.assert();
	blobs.assert_calls(0);
	tree.assert_calls(1);
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_chains_tree_requests_past_the_inline_budget() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let first = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.json_body(json!({
				"base_tree": "base_tree",
				"tree": [
					{ "path": "a.md", "mode": "100644", "type": "blob", "content": "first" },
					{ "path": "b.md", "mode": "100644", "type": "blob", "sha": null },
				],
			}));
		then.status(201).json_body(json!({ "sha": "partial_tree" }));
	});
	let second = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.json_body(json!({
				"base_tree": "partial_tree",
				"tree": [
					{ "path": "c.md", "mode": "100755", "type": "blob", "content": "second" },
				],
			}));
		then.status(201).json_body(json!({ "sha": "release_tree" }));
	});
	let files = [
		ReleaseTreeFile {
			path: "a.md".to_string(),
			content: Some(b"first".to_vec()),
			mode: "100644",
		},
		ReleaseTreeFile {
			path: "b.md".to_string(),
			content: None,
			mode: "100644",
		},
		ReleaseTreeFile {
			path: "c.md".to_string(),
			content: Some(b"second".to_vec()),
			mode: "100755",
		},
	];
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree_with_limits(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&files,
			&ReleaseTreeLimits {
				inline_bytes_per_request: 13,
				rate_limit_retry_delays: &[],
				rate_limit_max_wait: RELEASE_TREE_RATE_LIMIT_MAX_WAIT,
				failure_retry_delays: &[],
			},
		),
	)
	.await;

	base_commit.assert();
	first.assert();
	second.assert();
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

const SECONDARY_RATE_LIMIT_MESSAGE: &str = "You have exceeded a secondary rate limit and have been temporarily blocked from content creation. Please retry your request again later.";

/// Answer the first `rate_limited` tree requests with GitHub's secondary
/// rate limit and later ones with `release_tree`.
fn mock_rate_limited_tree(
	server: &MockServer,
	rate_limited: usize,
) -> (httpmock::Mock<'_>, httpmock::Mock<'_>) {
	let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let limited = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.is_true(move |_| {
				seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < rate_limited
			});
		then.status(403).json_body(json!({
			"message": SECONDARY_RATE_LIMIT_MESSAGE,
			"documentation_url": "https://docs.github.com/rest/overview/rate-limits-for-the-rest-api#about-secondary-rate-limits",
		}));
	});
	let created = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/trees");
		then.status(201).json_body(json!({ "sha": "release_tree" }));
	});
	(limited, created)
}

fn text_release_tree_files() -> Vec<ReleaseTreeFile> {
	vec![ReleaseTreeFile {
		path: "changelog.md".to_string(),
		content: Some(b"hello".to_vec()),
		mode: "100644",
	}]
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_retries_a_secondary_rate_limit() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let (limited, created) = mock_rate_limited_tree(&server, 2);
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree_with_limits(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&text_release_tree_files(),
			&ReleaseTreeLimits {
				inline_bytes_per_request: RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
				rate_limit_retry_delays: &[Duration::ZERO; 3],
				rate_limit_max_wait: RELEASE_TREE_RATE_LIMIT_MAX_WAIT,
				failure_retry_delays: &[],
			},
		),
	)
	.await;

	base_commit.assert();
	limited.assert_calls(2);
	created.assert_calls(1);
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

/// Build the text release tree against `server`, resending failed writes once
/// per entry of `failure_retry_delays`.
async fn create_text_release_tree_with_failure_retries(
	base_url: &str,
	failure_retry_delays: &[Duration],
) -> MonochangeResult<ReleaseTree> {
	temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree_with_limits(
			Some(base_url),
			"acme",
			"widgets",
			"base123",
			&text_release_tree_files(),
			&ReleaseTreeLimits {
				inline_bytes_per_request: RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
				rate_limit_retry_delays: &[],
				rate_limit_max_wait: RELEASE_TREE_RATE_LIMIT_MAX_WAIT,
				failure_retry_delays,
			},
		),
	)
	.await
}

/// Answer the first `failures` tree requests with a `502`, and later ones with
/// `release_tree`.
fn mock_failing_tree(
	server: &MockServer,
	failures: usize,
) -> (httpmock::Mock<'_>, httpmock::Mock<'_>) {
	let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let failed = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.is_true(move |_| seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < failures);
		then.status(502).body("Bad Gateway");
	});
	let created = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/trees");
		then.status(201).json_body(json!({ "sha": "release_tree" }));
	});
	(failed, created)
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_resends_writes_that_github_failed() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let (failed, created) = mock_failing_tree(&server, 2);

	let result =
		create_text_release_tree_with_failure_retries(&server.base_url(), &[Duration::ZERO; 3])
			.await;

	base_commit.assert();
	failed.assert_calls(2);
	created.assert_calls(1);
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_reports_a_failure_that_outlasts_its_retries() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let (failed, created) = mock_failing_tree(&server, usize::MAX);

	let result =
		create_text_release_tree_with_failure_retries(&server.base_url(), &[Duration::ZERO; 2])
			.await;

	base_commit.assert();
	failed.assert_calls(3);
	created.assert_calls(0);
	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("/repos/acme/widgets/git/trees") && error.contains("status 502"),
		"error names the request and GitHub's status: {error}"
	);
}

/// Serve the base commit, drop the connection of the first `dropped` tree
/// requests without an answer, and create `release_tree` for later ones.
///
/// `httpmock` always answers, so a dropped connection needs its own listener.
fn serve_tree_after_dropped_connections(dropped: usize) -> String {
	use std::io::Read;
	use std::io::Write;

	let listener =
		std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("bind: {error}"));
	let address = listener
		.local_addr()
		.unwrap_or_else(|error| panic!("address: {error}"));

	std::thread::spawn(move || {
		let mut remaining = dropped;

		for mut stream in listener.incoming().flatten() {
			let mut request = vec![0; 64 * 1024];
			let length = stream.read(&mut request).unwrap_or_default();
			let is_tree = request[..length].starts_with(b"POST");

			if is_tree && remaining > 0 {
				remaining -= 1;
				continue;
			}

			let body = if is_tree {
				json!({ "sha": "release_tree" })
			} else {
				json!({
					"sha": "base123",
					"message": "base",
					"tree": { "sha": "base_tree" },
					"parents": [],
					"verification": { "verified": true, "reason": "valid" },
				})
			}
			.to_string();
			let response = format!(
				"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
				body.len()
			);
			stream
				.write_all(response.as_bytes())
				.unwrap_or_else(|error| panic!("respond: {error}"));
		}
	});

	format!("http://{address}")
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_resends_writes_that_lost_their_connection() {
	let base_url = serve_tree_after_dropped_connections(1);

	let result =
		create_text_release_tree_with_failure_retries(&base_url, &[Duration::ZERO; 1]).await;

	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_reports_a_connection_that_keeps_dropping() {
	let base_url = serve_tree_after_dropped_connections(usize::MAX);

	let result =
		create_text_release_tree_with_failure_retries(&base_url, &[Duration::ZERO; 1]).await;

	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("GitHub API POST `/repos/acme/widgets/git/trees` failed"),
		"error names the request: {error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_reports_a_persistent_rate_limit_as_a_rate_limit() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let (limited, created) = mock_rate_limited_tree(&server, usize::MAX);
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree_with_limits(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&text_release_tree_files(),
			&ReleaseTreeLimits {
				inline_bytes_per_request: RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
				rate_limit_retry_delays: &[Duration::ZERO; 2],
				rate_limit_max_wait: RELEASE_TREE_RATE_LIMIT_MAX_WAIT,
				failure_retry_delays: &[],
			},
		),
	)
	.await;

	base_commit.assert();
	limited.assert_calls(3);
	created.assert_calls(0);
	let ReleaseTree::Unavailable(reason) =
		result.unwrap_or_else(|error| panic!("create release tree: {error}"))
	else {
		panic!("a persistent rate limit leaves the tree unavailable");
	};
	assert_eq!(
		reason,
		format!(
			"GitHub kept rate limiting git object writes in acme/widgets after 2 retries (status 403: {SECONDARY_RATE_LIMIT_MESSAGE})"
		)
	);

	assert!(!reason.contains("contents: write"), "{reason}");
}

/// Answer the first tree request with a secondary rate limit carrying
/// `retry_after`, and later ones with `release_tree`.
fn mock_tree_rate_limited_with_retry_after<'server>(
	server: &'server MockServer,
	retry_after: &str,
) -> (httpmock::Mock<'server>, httpmock::Mock<'server>) {
	let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let limited = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/acme/widgets/git/trees")
			.is_true(move |_| seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0);
		then.status(403)
			.header("retry-after", retry_after)
			.json_body(json!({ "message": SECONDARY_RATE_LIMIT_MESSAGE }));
	});
	let created = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/trees");
		then.status(201).json_body(json!({ "sha": "release_tree" }));
	});
	(limited, created)
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_waits_as_long_as_retry_after_asks() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let (limited, created) = mock_tree_rate_limited_with_retry_after(&server, "0");
	let base_url = server.base_url();

	// The fallback delay is far beyond the allowed wait, so the retry only
	// happens if the `retry-after: 0` header is honored instead.
	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree_with_limits(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&text_release_tree_files(),
			&ReleaseTreeLimits {
				inline_bytes_per_request: RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
				rate_limit_retry_delays: &[Duration::from_secs(3600)],
				rate_limit_max_wait: Duration::from_secs(1),
				failure_retry_delays: &[],
			},
		),
	)
	.await;

	base_commit.assert();
	limited.assert_calls(1);
	created.assert_calls(1);
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Created("release_tree".to_string())
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_stops_when_github_asks_for_too_long_a_wait() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let (limited, created) = mock_tree_rate_limited_with_retry_after(&server, "600");
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree_with_limits(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&text_release_tree_files(),
			&ReleaseTreeLimits {
				inline_bytes_per_request: RELEASE_TREE_INLINE_BYTES_PER_REQUEST,
				rate_limit_retry_delays: &[Duration::ZERO],
				rate_limit_max_wait: Duration::from_secs(300),
				failure_retry_delays: &[],
			},
		),
	)
	.await;

	base_commit.assert();
	limited.assert_calls(1);
	created.assert_calls(0);
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Unavailable(format!(
			"GitHub rate limited git object writes in acme/widgets and asked for a 600s wait, longer than the 300s monochange allows (status 403: {SECONDARY_RATE_LIMIT_MESSAGE})"
		))
	);
}

#[test]
fn github_rate_limit_wait_follows_the_response_headers() {
	let now = 1_000;

	assert_eq!(
		github_rate_limit_wait(Some(" 42 "), Some("0"), Some("2000"), now),
		Some(Duration::from_secs(42)),
		"retry-after wins over the reset time"
	);
	assert_eq!(
		github_rate_limit_wait(None, Some("0"), Some("1090"), now),
		Some(Duration::from_secs(90)),
		"an exhausted limit waits until the reset time"
	);
	assert_eq!(
		github_rate_limit_wait(None, Some("0"), Some("900"), now),
		Some(Duration::from_secs(1)),
		"a reset time in the past still waits a second"
	);
	assert_eq!(github_rate_limit_wait(None, Some("0"), None, now), None);
	assert_eq!(
		github_rate_limit_wait(None, Some("12"), Some("1090"), now),
		None,
		"remaining requests mean the reset time is not the cause"
	);
	assert_eq!(github_rate_limit_wait(Some("soon"), None, None, now), None);
	assert_eq!(github_rate_limit_wait(None, None, None, now), None);
}

#[test]
fn unix_now_seconds_is_after_the_epoch() {
	assert!(unix_now_seconds() > 1_700_000_000);
}

#[test]
fn github_error_status_is_empty_without_a_github_response() {
	let error = GitHubClientError::Other("network failure".to_string());

	assert_eq!(github_error_status(&error), (0, ""));
}

#[test]
fn github_rate_limits_are_told_apart_from_permission_errors() {
	assert!(is_github_rate_limit(403, SECONDARY_RATE_LIMIT_MESSAGE));
	assert!(is_github_rate_limit(
		403,
		"API rate limit exceeded for installation ID 1."
	));
	assert!(is_github_rate_limit(429, "Too Many Requests"));
	assert!(!is_github_rate_limit(
		403,
		"Resource not accessible by integration"
	));
	assert!(!is_github_rate_limit(422, "rate limit"));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_reports_unreadable_tree_responses() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let tree = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/trees");
		then.status(201).body("not json");
	});
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&text_release_tree_files(),
		),
	)
	.await;

	base_commit.assert();
	tree.assert();
	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("GitHub API POST `/repos/acme/widgets/git/trees` failed"),
		"error names the request: {error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_is_unavailable_without_a_workflow_token() {
	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", None::<&str>), ("GH_TOKEN", None)],
		create_release_tree(None, "acme", "widgets", "base123", &release_tree_files()),
	)
	.await;

	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Unavailable("neither GITHUB_TOKEN nor GH_TOKEN is set".to_string())
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_is_unavailable_when_the_token_cannot_write_contents() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let blob = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/blobs");
		then.status(403).json_body(json!({
			"message": "Resource not accessible by integration",
			"documentation_url": "https://docs.github.com/rest/git/blobs#create-a-blob",
		}));
	});
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&release_tree_files(),
		),
	)
	.await;

	base_commit.assert();
	blob.assert();
	assert_eq!(
		result.unwrap_or_else(|error| panic!("create release tree: {error}")),
		ReleaseTree::Unavailable(
			"the token cannot create git objects in acme/widgets (Resource not accessible by integration); grant the job `contents: write`".to_string()
		)
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_release_tree_reports_other_blob_failures() {
	let server = MockServer::start();
	let base_commit = mock_release_tree_base_commit(&server);
	let blob = server.mock(|when, then| {
		when.method(POST).path("/repos/acme/widgets/git/blobs");
		then.status(422).json_body(json!({
			"message": "Invalid request",
			"documentation_url": "https://docs.github.com/rest/git/blobs#create-a-blob",
		}));
	});
	let base_url = server.base_url();

	let result = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		create_release_tree(
			Some(base_url.as_str()),
			"acme",
			"widgets",
			"base123",
			&release_tree_files(),
		),
	)
	.await;

	base_commit.assert();
	blob.assert();
	let error = result
		.err()
		.map(|error| error.to_string())
		.unwrap_or_default();
	assert!(
		error.contains("/repos/acme/widgets/git/blobs") && error.contains("Invalid request"),
		"error names the request and GitHub's message: {error}"
	);
}

#[tokio::test]
async fn github_clients_wait_out_rate_limits_and_retry() {
	let server = MockServer::start_async().await;
	let limited = server
		.mock_async(|when, then| {
			when.method(GET).path("/repos/acme/widgets");
			then.status(429)
				.header("retry-after", "0")
				.json_body(json!({ "message": "You have exceeded a secondary rate limit" }));
		})
		.await;
	let client = build_github_client("test-token", Some(&server.base_url()))
		.unwrap_or_else(|error| panic!("client: {error}"));

	let result = client
		.get::<serde_json::Value, _, ()>("/repos/acme/widgets", None)
		.await;

	assert!(result.is_err(), "a request that stays rate limited fails");
	limited.assert_calls_async(GITHUB_MAX_RETRIES + 1).await;
}

#[tokio::test]
async fn immediate_github_clients_do_not_wait_for_rate_limits() {
	let server = MockServer::start_async().await;
	let limited = server
		.mock_async(|when, then| {
			when.method(GET).path("/repos/acme/widgets");
			then.status(403)
				.header("retry-after", "3600")
				.json_body(json!({ "message": "You have exceeded a secondary rate limit" }));
		})
		.await;
	let client = build_github_client_with_retries(
		"test-token",
		Some(&server.base_url()),
		GitHubRetries::Immediate,
	)
	.unwrap_or_else(|error| panic!("client: {error}"));

	let result = client
		.get::<serde_json::Value, _, ()>("/repos/acme/widgets", None)
		.await;

	assert!(result.is_err(), "a rate-limited request fails at once");
	limited.assert_calls_async(1).await;
}

#[test]
fn github_retry_notices_announce_rate_limits_and_server_errors_only() {
	let path = "/repos/acme/widgets/git/trees";

	GitHubRetryNotices::rate_limited("POST", path, http::StatusCode::FORBIDDEN, 2, 60);
	GitHubRetryNotices::retry_after_error("POST", path, http::StatusCode::BAD_GATEWAY, 1);
	// A `403` that will not be retried is not announced as a retry.
	GitHubRetryNotices::retry_after_error("POST", path, http::StatusCode::FORBIDDEN, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn lookup_latest_green_commit_picks_newest_green_and_handles_no_checks_or_all_failing() {
	let server = MockServer::start();
	let mut source = monochange_source();
	source.api_url = Some(server.base_url());

	server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200).json_body(json!({
			"data": {
				"repository": {
					"ref": {
						"target": {
							"history": {
								"nodes": [
									{
										"oid": "tip-pending",
										"statusCheckRollup": { "state": "PENDING" }
									},
									{
										"oid": "older-green",
										"statusCheckRollup": { "state": "SUCCESS" }
									}
								]
							}
						}
					}
				}
			}
		}));
	});

	let found = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		lookup_latest_green_commit(&source, "main"),
	)
	.await
	.unwrap_or_else(|error| panic!("lookup latest green: {error}"));
	assert_eq!(found.as_deref(), Some("older-green"));

	// Empty commit list falls back to None.
	let empty_server = MockServer::start();
	let mut empty_source = monochange_source();
	empty_source.api_url = Some(empty_server.base_url());
	empty_server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200).json_body(json!({
			"data": {
				"repository": {
					"ref": {
						"target": {
							"history": { "nodes": [] }
						}
					}
				}
			}
		}));
	});
	let empty_found = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		lookup_latest_green_commit(&empty_source, "main"),
	)
	.await
	.unwrap_or_else(|error| panic!("lookup empty commits: {error}"));
	assert_eq!(empty_found, None);

	// Commits with zero statuses and zero check runs fall back to None.
	let unchecked_server = MockServer::start();
	let mut unchecked_source = monochange_source();
	unchecked_source.api_url = Some(unchecked_server.base_url());
	unchecked_server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200).json_body(json!({
			"data": {
				"repository": {
					"ref": {
						"target": {
							"history": {
								"nodes": [{ "oid": "no-ci", "statusCheckRollup": null }]
							}
						}
					}
				}
			}
		}));
	});
	let unchecked_found = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		lookup_latest_green_commit(&unchecked_source, "main"),
	)
	.await
	.unwrap_or_else(|error| panic!("lookup unchecked commits: {error}"));
	assert_eq!(unchecked_found, None);

	// When checks exist on commits and none are green, return an actionable error.
	let failing_server = MockServer::start();
	let mut failing_source = monochange_source();
	failing_source.api_url = Some(failing_server.base_url());
	failing_server.mock(|when, then| {
		when.method(POST).path("/graphql");
		then.status(200).json_body(json!({
			"data": {
				"repository": {
					"ref": {
						"target": {
							"history": {
								"nodes": [{
									"oid": "red-commit",
									"statusCheckRollup": { "state": "FAILURE" }
								}]
							}
						}
					}
				}
			}
		}));
	});
	let failing_error = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		lookup_latest_green_commit(&failing_source, "main"),
	)
	.await
	.expect_err("all failing commits should return an error");
	assert!(
		failing_error
			.to_string()
			.contains("no green commit found among the last 1 commits on `main`"),
		"unexpected error: {failing_error}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn cut_pull_request_helpers_discover_patch_supersede_and_delete_branch() {
	let server = MockServer::start();
	let mut source = monochange_source();
	source.api_url = Some(server.base_url());

	let body_with_meta = "<!-- monochange:cut-meta:start {\"cut_id\":\"v1.0.0\",\"base_branch\":\"main\",\"cut_base_branch\":\"release/v1.0.0\",\"head_branch\":\"monochange/release/v1.0.0\",\"cut_base_commit\":\"abc123\",\"targets\":[]} monochange:cut-meta:end -->\nbody";
	server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("state", "open");
		then.status(200).json_body(json!([
			{
				"number": 11,
				"html_url": "https://github.com/ifiokjr/monochange/pull/11",
				"node_id": "PR_11",
				"title": "chore(release): prepare release v1.0.0",
				"body": body_with_meta,
				"base": { "ref": "release/v1.0.0" },
				"head": { "ref": "monochange/release/v1.0.0", "sha": "head11" },
				"labels": []
			}
		]));
	});
	let patch_body = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/pulls/11")
			.json_body(json!({ "body": "updated banner body" }));
		then.status(200).json_body(json!({
			"number": 11,
			"html_url": "https://github.com/ifiokjr/monochange/pull/11",
			"node_id": "PR_11"
		}));
	});
	let comment_old = server.mock(|when, then| {
		when.method(POST)
			.path("/repos/ifiokjr/monochange/issues/11/comments");
		then.status(201).json_body(json!({ "id": 1 }));
	});
	let close_old = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/pulls/11")
			.json_body(json!({ "state": "closed" }));
		then.status(200).json_body(json!({ "number": 11 }));
	});
	let delete_ref = server.mock(|when, then| {
		when.method(httpmock::Method::DELETE)
			.path("/repos/ifiokjr/monochange/git/refs/heads/release/v1.0.0");
		then.status(204);
	});
	let delete_missing = server.mock(|when, then| {
		when.method(httpmock::Method::DELETE)
			.path("/repos/ifiokjr/monochange/git/refs/heads/release/missing");
		then.status(404)
			.json_body(json!({ "message": "Not Found" }));
	});
	let delete_forbidden = server.mock(|when, then| {
		when.method(httpmock::Method::DELETE)
			.path("/repos/ifiokjr/monochange/git/refs/heads/release/protected");
		then.status(403)
			.json_body(json!({ "message": "Protected branch" }));
	});

	temp_env::async_with_vars([("GITHUB_TOKEN", Some("test-token"))], async {
		let active = find_active_cut_with_timeout(&source, "monochange/release")
			.await
			.unwrap_or_else(|error| panic!("find active: {error}"))
			.unwrap_or_else(|| panic!("expected active cut PR"));
		assert_eq!(active.number, 11);
		assert_eq!(active.head_branch, "monochange/release/v1.0.0");
		assert_eq!(active.base_branch, "release/v1.0.0");

		let none_active = find_active_cut_with_timeout(&source, "other/prefix")
			.await
			.unwrap_or_else(|error| panic!("find non-matching active: {error}"));
		assert!(none_active.is_none());

		let updated = update_pull_request_body(
			&source,
			11,
			"monochange/release/v1.0.0",
			"updated banner body",
		)
		.await
		.unwrap_or_else(|error| panic!("update body: {error}"));
		assert_eq!(updated.operation, GitHubPullRequestOperation::Updated);

		supersede_pull_request(
			&source,
			11,
			12,
			"https://github.com/ifiokjr/monochange/pull/12",
		)
		.await
		.unwrap_or_else(|error| panic!("supersede: {error}"));

		assert!(
			delete_branch_ref(&source, "release/v1.0.0")
				.await
				.unwrap_or_else(|error| panic!("delete branch: {error}"))
		);
		assert!(
			!delete_branch_ref(&source, "release/missing")
				.await
				.unwrap_or_else(|error| panic!("delete missing: {error}"))
		);
		let delete_err = delete_branch_ref(&source, "release/protected")
			.await
			.expect_err("403 delete should fail");
		assert!(
			delete_err.to_string().contains("403"),
			"unexpected delete error: {delete_err}"
		);
	})
	.await;

	patch_body.assert();
	comment_old.assert();
	close_old.assert();
	delete_ref.assert();
	delete_missing.assert();
	delete_forbidden.assert();
}

const CUT_PR_PAGE_SIZE: usize = 100;

fn open_pull_request_page(
	offset: u64,
	count: usize,
	matching_index: Option<usize>,
) -> serde_json::Value {
	let body = "<!-- monochange:cut-meta:start {\"cut_id\":\"v1.0.0\"} monochange:cut-meta:end -->";
	let pulls = (0..count)
		.map(|index| {
			let number = offset + index as u64;
			let matching = matching_index == Some(index);
			let head = if matching {
				format!("monochange/release/v{number}.0.0")
			} else {
				"feature/unrelated".to_string()
			};
			let body = if matching {
				body
			} else {
				"unrelated pull request"
			};

			json!({
				"number": number,
				"html_url": format!("https://github.com/ifiokjr/monochange/pull/{number}"),
				"node_id": format!("PR_{number}"),
				"title": format!("pull request {number}"),
				"body": body,
				"base": { "ref": "release/v1.0.0" },
				"head": { "ref": head, "sha": format!("head{number}") },
				"labels": []
			})
		})
		.collect::<Vec<_>>();

	serde_json::Value::Array(pulls)
}

fn github_source_with_server(server: &MockServer) -> SourceConfiguration {
	let mut source = monochange_source();
	source.api_url = Some(server.base_url());
	source
}

async fn find_active_cut_with_timeout(
	source: &SourceConfiguration,
	head_prefix: &str,
) -> MonochangeResult<Option<ActiveCutPullRequest>> {
	tokio::time::timeout(
		Duration::from_secs(10),
		find_active_cut_pull_request(source, head_prefix),
	)
	.await
	.unwrap_or_else(|_| panic!("find_active_cut_pull_request timed out"))
}

#[tokio::test(flavor = "multi_thread")]
async fn find_active_cut_pull_request_matches_on_a_later_page() {
	let server = MockServer::start();
	let source = github_source_with_server(&server);
	let first_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("state", "open")
			.query_param("per_page", "100")
			.query_param("page", "1");
		then.status(200)
			.json_body(open_pull_request_page(1, CUT_PR_PAGE_SIZE, None));
	});
	let second_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("state", "open")
			.query_param("per_page", "100")
			.query_param("page", "2");
		then.status(200)
			.json_body(open_pull_request_page(101, 1, Some(0)));
	});
	let third_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("page", "3");
		then.status(200).json_body(json!([]));
	});

	let active = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		find_active_cut_with_timeout(&source, "monochange/release"),
	)
	.await
	.unwrap_or_else(|error| panic!("find active cut PR: {error}"))
	.unwrap_or_else(|| panic!("expected the match on page 2"));

	assert_eq!(active.number, 101);
	assert_eq!(active.head_branch, "monochange/release/v101.0.0");
	assert_eq!(first_page.calls(), 1);
	assert_eq!(second_page.calls(), 1);
	assert_eq!(third_page.calls(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn find_active_cut_pull_request_returns_none_after_all_pages() {
	let server = MockServer::start();
	let source = github_source_with_server(&server);
	let pages = (1_u64..=3)
		.map(|page| {
			server.mock(|when, then| {
				when.method(GET)
					.path("/repos/ifiokjr/monochange/pulls")
					.query_param("page", page.to_string());
				let count = if page == 3 { 2 } else { CUT_PR_PAGE_SIZE };
				then.status(200)
					.json_body(open_pull_request_page(page * 100, count, None));
			})
		})
		.collect::<Vec<_>>();
	let fourth_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("page", "4");
		then.status(200).json_body(json!([]));
	});

	let active = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		find_active_cut_with_timeout(&source, "monochange/release"),
	)
	.await
	.unwrap_or_else(|error| panic!("find active cut PR: {error}"));

	assert!(active.is_none());
	for page in &pages {
		assert_eq!(page.calls(), 1);
	}
	assert_eq!(fourth_page.calls(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn find_active_cut_pull_request_stops_after_matching_on_first_page() {
	let server = MockServer::start();
	let source = github_source_with_server(&server);
	let first_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("per_page", "100")
			.query_param("page", "1");
		then.status(200).json_body(open_pull_request_page(
			1,
			CUT_PR_PAGE_SIZE,
			Some(CUT_PR_PAGE_SIZE - 1),
		));
	});
	let second_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("page", "2");
		then.status(200).json_body(json!([]));
	});

	let active = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		find_active_cut_with_timeout(&source, "monochange/release"),
	)
	.await
	.unwrap_or_else(|error| panic!("find active cut PR: {error}"))
	.unwrap_or_else(|| panic!("expected a match on page 1"));

	assert_eq!(active.number, CUT_PR_PAGE_SIZE as u64);
	assert_eq!(first_page.calls(), 1);
	assert_eq!(second_page.calls(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn find_active_cut_pull_request_matches_exact_head_prefix() {
	let server = MockServer::start();
	let source = github_source_with_server(&server);
	let page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("per_page", "100")
			.query_param("page", "1");
		then.status(200).json_body(json!([
			{
				"number": 10,
				"html_url": "https://github.com/ifiokjr/monochange/pull/10",
				"node_id": "PR_10",
				"title": "prefix without slash boundary",
				"body": "<!-- monochange:cut-meta:start {\"cut_id\":\"v1.0.0\"} monochange:cut-meta:end -->",
				"base": { "ref": "release/v1.0.0" },
				"head": { "ref": "monochange/release-other", "sha": "head10" },
				"labels": []
			},
			{
				"number": 11,
				"html_url": "https://github.com/ifiokjr/monochange/pull/11",
				"node_id": "PR_11",
				"title": "exact head prefix",
				"body": "<!-- monochange:cut-meta:start {\"cut_id\":\"v1.0.0\"} monochange:cut-meta:end -->",
				"base": { "ref": "release/v1.0.0" },
				"head": { "ref": "monochange/release", "sha": "head11" },
				"labels": []
			}
		]));
	});

	let active = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		find_active_cut_with_timeout(&source, "monochange/release/"),
	)
	.await
	.unwrap_or_else(|error| panic!("find active cut PR: {error}"))
	.unwrap_or_else(|| panic!("expected the exact head-prefix match"));

	assert_eq!(page.calls(), 1);
	assert_eq!(active.number, 11);
}

#[tokio::test(flavor = "multi_thread")]
async fn find_active_cut_pull_request_surfaces_later_page_http_errors() {
	let server = MockServer::start();
	let source = github_source_with_server(&server);
	let first_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("page", "1");
		then.status(200)
			.json_body(open_pull_request_page(1, CUT_PR_PAGE_SIZE, None));
	});
	let second_page = server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("page", "2");
		then.status(500)
			.json_body(json!({ "message": "secondary page failed" }));
	});

	let error = temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("test-token"))],
		find_active_cut_with_timeout(&source, "monochange/release"),
	)
	.await
	.expect_err("later page failure should surface");
	let message = error.to_string();

	assert_eq!(first_page.calls(), 1);
	assert!(second_page.calls() >= 1);
	assert!(
		message.contains(
			"GitHub API GET `/repos/ifiokjr/monochange/pulls?state=open&per_page=100&page=2` failed: status 500; secondary page failed"
		),
		"unexpected error: {message}"
	);
}

#[test]
fn build_release_requests_marks_only_prerelease_targets_in_mixed_manifest() {
	let source = SourceConfiguration {
		provider: SourceProvider::GitHub,
		owner: "acme".to_string(),
		repo: "workspace".to_string(),
		host: None,
		api_url: None,
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	};
	let manifest = ReleaseManifest {
		command: "release".to_string(),
		dry_run: false,
		version: None,
		group_version: None,
		release_targets: vec![
			ReleaseManifestTarget {
				id: "core".to_string(),
				kind: ReleaseOwnerKind::Package,
				version: "2.0.0-rc.1".to_string(),
				tag: true,
				release: true,
				version_format: VersionFormat::Namespaced,
				tag_name: "core/v2.0.0-rc.1".to_string(),
				members: vec!["core".to_string()],
				rendered_title: "core v2.0.0-rc.1".to_string(),
				rendered_changelog_title: "core 2.0.0-rc.1".to_string(),
				floating_tags: Vec::new(),
			},
			ReleaseManifestTarget {
				id: "utils".to_string(),
				kind: ReleaseOwnerKind::Package,
				version: "1.0.1".to_string(),
				tag: true,
				release: true,
				version_format: VersionFormat::Namespaced,
				tag_name: "utils/v1.0.1".to_string(),
				members: vec!["utils".to_string()],
				rendered_title: "utils v1.0.1".to_string(),
				rendered_changelog_title: "utils 1.0.1".to_string(),
				floating_tags: Vec::new(),
			},
		],
		released_packages: vec!["core".to_string(), "utils".to_string()],
		changed_files: Vec::new(),
		changelogs: Vec::new(),
		changesets: Vec::new(),
		deleted_changesets: Vec::new(),
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: Vec::new(),
			groups: Vec::new(),
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		package_publications: Vec::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	};

	let requests = build_release_requests(&source, &manifest);
	assert_eq!(requests.len(), 2);
	assert!(
		requests[0].prerelease,
		"2.0.0-rc.1 must be marked prerelease"
	);
	assert!(
		!requests[1].prerelease,
		"1.0.1 must remain a stable release"
	);
}

const COHORT_BRANCH: &str = "monochange/release/backend";

fn cohort_pull_request(
	number: u64,
	head: &str,
	base: &str,
	repo: Option<&str>,
	body: &str,
) -> serde_json::Value {
	serde_json::json!({
		"number": number,
		"html_url": format!("https://example.com/pr/{number}"),
		"node_id": "PR_node",
		"title": "chore(release): prepare release (backend)",
		"body": body,
		"base": { "ref": base },
		"head": {
			"ref": head,
			"sha": "abc",
			"repo": repo.map(|full_name| serde_json::json!({ "full_name": full_name })),
		},
		"labels": [],
	})
}

pub(super) fn cohort_selector(id: &str) -> monochange_core::cohort::CohortSelector {
	monochange_core::cohort::CohortSelector::parse(id)
		.unwrap_or_else(|error| panic!("cohort {id}: {error}"))
}

fn cohort_marker(id: &str) -> String {
	monochange_hosting::cohort::render_cohort_metadata(&cohort_selector(id))
}

fn mock_backend_pull_requests<'a>(
	server: &'a MockServer,
	pulls: &[serde_json::Value],
) -> httpmock::Mock<'a> {
	server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/pulls")
			.query_param("state", "open")
			.query_param("head", format!("ifiokjr:{COHORT_BRANCH}"))
			.query_param("base", "main");
		then.status(200).json_body(serde_json::json!(pulls));
	})
}

/// Open pull requests that must never be touched for the `backend` cohort.
fn unrelated_pull_requests() -> Vec<serde_json::Value> {
	let marker = cohort_marker("backend");
	let repo = Some("ifiokjr/monochange");

	vec![
		cohort_pull_request(1, "monochange/release/sdk", "main", repo, &marker),
		cohort_pull_request(2, COHORT_BRANCH, "next", repo, &marker),
		cohort_pull_request(3, COHORT_BRANCH, "main", Some("ifiokjr/fork"), &marker),
		cohort_pull_request(4, COHORT_BRANCH, "main", None, &marker),
	]
}

fn close_backend_pull_request(server: &MockServer) -> MonochangeResult<CohortCloseOutcome> {
	let source = sample_source(Some(server.base_url()));
	let request = CohortCloseRequest::new(&source, COHORT_BRANCH, &cohort_selector("backend"));

	with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(close_cohort_pull_request(&source, &request))
	})
}

#[test]
fn close_cohort_pull_request_closes_only_the_managed_pull_request() {
	let server = MockServer::start();
	let mut pulls = unrelated_pull_requests();
	pulls.push(cohort_pull_request(
		5,
		COHORT_BRANCH,
		"main",
		Some("ifiokjr/monochange"),
		&cohort_marker("backend"),
	));
	mock_backend_pull_requests(&server, &pulls);
	let close = server.mock(|when, then| {
		when.method(PATCH)
			.path("/repos/ifiokjr/monochange/pulls/5")
			.json_body(serde_json::json!({ "state": "closed" }));
		then.status(200).body("{}");
	});

	let outcome = close_backend_pull_request(&server)
		.unwrap_or_else(|error| panic!("close pull request: {error}"));

	close.assert();
	assert_eq!(
		outcome,
		CohortCloseOutcome::closed(5, Some("https://example.com/pr/5".to_string()))
	);
}

#[test]
fn close_cohort_pull_request_leaves_unrelated_pull_requests_open() {
	let server = MockServer::start();
	mock_backend_pull_requests(&server, &unrelated_pull_requests());
	let patch = server.mock(|when, then| {
		when.method(PATCH);
		then.status(200).body("{}");
	});

	let outcome = close_backend_pull_request(&server)
		.unwrap_or_else(|error| panic!("look up pull request: {error}"));

	assert_eq!(outcome, CohortCloseOutcome::not_found());
	patch.assert_calls(0);
}

#[test]
fn close_cohort_pull_request_reports_unmanaged_pull_requests() {
	for body in ["written by hand".to_string(), cohort_marker("sdk")] {
		let server = MockServer::start();
		mock_backend_pull_requests(
			&server,
			&[cohort_pull_request(
				6,
				COHORT_BRANCH,
				"main",
				Some("ifiokjr/monochange"),
				&body,
			)],
		);
		let patch = server.mock(|when, then| {
			when.method(PATCH);
			then.status(200).body("{}");
		});

		let outcome = close_backend_pull_request(&server)
			.unwrap_or_else(|error| panic!("look up pull request: {error}"));

		assert_eq!(
			outcome,
			CohortCloseOutcome::unmanaged(6, Some("https://example.com/pr/6".to_string()))
		);
		patch.assert_calls(0);
	}
}

#[test]
fn close_cohort_pull_request_reports_a_rejected_close() {
	let server = MockServer::start();
	mock_backend_pull_requests(
		&server,
		&[cohort_pull_request(
			7,
			COHORT_BRANCH,
			"main",
			Some("ifiokjr/monochange"),
			&cohort_marker("backend"),
		)],
	);
	server.mock(|when, then| {
		when.method(PATCH);
		then.status(403)
			.json_body(serde_json::json!({ "message": "forbidden" }));
	});

	let error = close_backend_pull_request(&server).expect_err("close must fail");
	assert!(error.to_string().contains("403"), "{error}");
}

#[test]
fn existing_pull_request_lookup_skips_forks_with_the_same_owner() {
	let server = MockServer::start();
	mock_backend_pull_requests(
		&server,
		&[
			cohort_pull_request(3, COHORT_BRANCH, "main", Some("ifiokjr/fork"), ""),
			cohort_pull_request(5, COHORT_BRANCH, "main", Some("Ifiokjr/monochange"), ""),
		],
	);
	let mut request = sample_pull_request_request();
	request.head_branch = COHORT_BRANCH.to_string();

	let found = github_runtime()
		.unwrap_or_else(|error| panic!("runtime: {error}"))
		.block_on(async {
			let client = build_test_client(&server);
			lookup_existing_pull_request_with_client(&client, &request).await
		})
		.unwrap_or_else(|error| panic!("lookup: {error}"));

	assert_eq!(found.map(|pull| pull.number), Some(5));
}

#[test]
fn latest_policy_sends_make_latest_on_every_release_write() {
	let server = MockServer::start();
	let write = |method: httpmock::Method, path: &str, tag: &str, make_latest: &str| {
		server.mock(|when, then| {
			when.method(method).path(path).json_body_includes(
				serde_json::json!({ "tag_name": tag, "make_latest": make_latest }).to_string(),
			);
			then.status(200)
				.json_body(serde_json::json!({ "html_url": "https://example.com/releases/1" }));
		})
	};
	server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/v1.2.0");
		then.status(404)
			.json_body(serde_json::json!({ "message": "Not Found" }));
	});
	server.mock(|when, then| {
		when.method(GET)
			.path("/repos/ifiokjr/monochange/releases/tags/worker-v2.0.0");
		then.status(200).json_body(
			serde_json::json!({ "id": 9, "html_url": "https://example.com/releases/9" }),
		);
	});
	let create = write(POST, "/repos/ifiokjr/monochange/releases", "v1.2.0", "true");
	let update = write(
		PATCH,
		"/repos/ifiokjr/monochange/releases/9",
		"worker-v2.0.0",
		"false",
	);
	let mut worker = sample_release_request();
	worker.target_id = "worker".to_string();

	worker.tag_name = "worker-v2.0.0".to_string();
	let policy = LatestReleasePolicy {
		cohort_is_latest: true,
		primary_owner: Some("sdk".to_string()),
	};
	let source = sample_source(Some(server.base_url()));

	let outcomes = with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(publish_release_requests_with_latest_policy(
				&source,
				&[sample_release_request(), worker],
				&policy,
			))
	})
	.unwrap_or_else(|error| panic!("publish releases: {error}"));

	create.assert();
	update.assert();
	assert_eq!(outcomes.len(), 2);
}

#[test]
fn configured_trust_context_uses_source_without_runner_fallback() {
	let source = sample_source(None);
	let trust = TrustedPublishingSettings {
		workflow: Some("publish.yml".to_string()),
		environment: Some("release".to_string()),
		..TrustedPublishingSettings::default()
	};

	let context = resolve_configured_github_trust_context(Some(&source), &trust)
		.unwrap_or_else(|error| panic!("configured trust context: {error}"));

	assert_eq!(context.repository, "ifiokjr/monochange");
	assert_eq!(context.workflow, "publish.yml");
	assert_eq!(context.environment.as_deref(), Some("release"));
}

#[test]
fn configured_trust_context_requires_repository_workflow_and_valid_owner_repo() {
	let error = resolve_configured_github_trust_context(
		None,
		&TrustedPublishingSettings {
			workflow: Some("publish.yml".to_string()),
			..TrustedPublishingSettings::default()
		},
	)
	.expect_err("missing repository should fail")
	.to_string();
	assert!(error.contains("repository"), "{error}");

	let error = resolve_configured_github_trust_context(
		None,
		&TrustedPublishingSettings {
			repository: Some("acme/widgets".to_string()),
			workflow: None,
			..TrustedPublishingSettings::default()
		},
	)
	.expect_err("missing workflow should fail")
	.to_string();
	assert!(
		error.contains("publish.trusted_publishing.workflow"),
		"{error}"
	);
	assert!(error.contains("GITHUB_WORKFLOW_REF"), "{error}");

	for repository in ["acme", "/widgets", "acme/", "acme/team/widgets"] {
		let error = resolve_configured_github_trust_context(
			None,
			&TrustedPublishingSettings {
				repository: Some(repository.to_string()),
				workflow: Some("publish.yml".to_string()),
				..TrustedPublishingSettings::default()
			},
		)
		.expect_err("invalid repository should fail")
		.to_string();
		assert!(error.contains("owner/repo"), "{repository}: {error}");
	}

	let context = resolve_configured_github_trust_context(
		None,
		&TrustedPublishingSettings {
			repository: Some(" acme/widgets ".to_string()),
			workflow: Some(" publish.yml ".to_string()),
			environment: Some("   ".to_string()),
			..TrustedPublishingSettings::default()
		},
	)
	.unwrap_or_else(|error| panic!("trimmed configured trust context: {error}"));
	assert_eq!(context.repository, "acme/widgets");
	assert_eq!(context.workflow, "publish.yml");
	assert_eq!(context.environment, None);
}

#[test]
fn release_payload_omits_make_latest_without_a_policy() {
	let payload = |make_latest| {
		serde_json::json!(GitHubReleasePayload {
			tag_name: "v1.2.0",
			name: "sdk 1.2.0",
			body: None,
			draft: false,
			prerelease: false,
			generate_release_notes: false,
			make_latest,
		})
	};

	assert_eq!(payload(None).get("make_latest"), None);
	assert_eq!(payload(Some("false"))["make_latest"], "false");
}
