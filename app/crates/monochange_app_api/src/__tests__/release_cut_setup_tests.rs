#![allow(clippy::disallowed_methods)]

use std::sync::OnceLock;

use httpmock::Method;
use httpmock::MockServer;
use monochange_app_db::velocity::record_merged_pull_request;
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs1::LineEnding;
use rsa::rand_core::OsRng;

use super::*;
use crate::AppSecrets;
use crate::github_app::GitHubAppAuth;

async fn test_state(server: &MockServer) -> AppState {
	static TEST_KEY: OnceLock<String> = OnceLock::new();

	let db = monochange_app_db::create_pool("sqlite::memory:")
		.await
		.unwrap();
	monochange_app_db::run_migrations(&db).await.unwrap();
	let secrets: AppSecrets = serde_json::from_value(serde_json::json!({
		"database_url": "sqlite::memory:",
		"jwt_secret": "test-jwt-signing-key",
		"token_encryption_key": "test-token-encryption-key",
		"github_client_id": "",
		"github_client_secret": "",
	}))
	.unwrap();
	let mut state = AppState::new(db, secrets).unwrap();
	let pem = TEST_KEY.get_or_init(|| {
		RsaPrivateKey::new(&mut OsRng, 2048)
			.unwrap()
			.to_pkcs1_pem(LineEnding::LF)
			.unwrap()
			.to_string()
	});
	state.github_app = Some(GitHubAppAuth::new(
		"123",
		pem,
		"test-webhook-secret",
		&server.base_url(),
	));
	state.github_api_origin = server.base_url();
	state
}

fn mock_installation_token(server: &MockServer, installation_id: i64) {
	server.mock(|when, then| {
		when.method(Method::POST).path(format!(
			"/app/installations/{installation_id}/access_tokens"
		));
		then.status(201).json_body(serde_json::json!({
			"token": "ghs_test_token",
			"expires_at": "2099-01-01T00:00:00Z",
		}));
	});
}

#[test]
fn enable_release_cuts_in_monochange_toml_preserves_existing_sections_and_detects_adoption() {
	let original = r#"# Existing repository comment
[source]
provider = "github"
owner = "acme"
repo = "monorepo"

[source.releases]
branches = ["main"]

[package.core]
path = "crates/core"
type = "cargo"
"#;
	assert!(!already_uses_release_cuts(original));

	let updated =
		enable_release_cuts_in_monochange_toml(Some(original), "acme", "monorepo", "main").unwrap();
	assert!(already_uses_release_cuts(&updated));
	assert!(updated.contains("# Existing repository comment"));
	assert!(updated.contains("[package.core]"));
	assert!(updated.contains("strategy = \"cut\""));
	assert!(updated.contains("release/*"));
	assert!(updated.contains("trigger = \"sticky\""));
	assert!(updated.contains("mode = \"semantic_pr\""));

	let from_scratch =
		enable_release_cuts_in_monochange_toml(None, "acme", "fresh", "trunk").unwrap();
	assert!(already_uses_release_cuts(&from_scratch));
	assert!(from_scratch.contains("base = \"trunk\""));
	assert!(from_scratch.contains("source_commit = \"head\""));
	assert!(from_scratch.contains("auto_merge = false"));
}

#[rstest::rstest]
#[case::tables(
	"[source.pull_requests.cut]\nsource_commit = \"latest_green\"\n\n[source.pull_requests.sync]\nauto_merge = true\n"
)]
#[case::inline(
	"[source]\npull_requests = { cut = { source_commit = \"latest_green\" }, sync = { auto_merge = true } }\n"
)]
fn the_setup_keeps_settings_that_the_user_has_and_warns_about_them(#[case] config: &str) {
	let updated =
		enable_release_cuts_in_monochange_toml(Some(config), "acme", "web", "main").unwrap();
	let notes = render_setting_notes(&updated, "default");

	assert!(already_uses_release_cuts(&updated), "{updated}");
	assert!(
		updated.contains("source_commit = \"latest_green\""),
		"{updated}"
	);
	assert!(updated.contains("auto_merge = true"), "{updated}");
	assert_eq!(notes.matches("- [ ]").count(), 2, "{notes}");
	assert!(notes.contains("Change `source_commit"), "{notes}");
	assert!(notes.contains("Otherwise the publish job fails"), "{notes}");
}

#[test]
fn a_new_setup_only_explains_how_to_turn_on_auto_merge() {
	let updated = enable_release_cuts_in_monochange_toml(None, "acme", "web", "main").unwrap();
	let notes = render_setting_notes(&updated, "default");
	let body = render_setup_pr_body("main", true, "", &notes);

	assert_eq!(notes.lines().filter(|line| !line.is_empty()).count(), 1);
	assert!(notes.contains("set `auto_merge = true`"), "{notes}");
	assert!(body.contains(&notes));
	assert!(!body.contains("green"), "{body}");
}

#[test]
fn agent_prompt_includes_the_repository_and_its_whole_workflow() {
	let prompt = build_release_cut_agent_prompt("acme/monorepo", "9 PRs merged in 1 hour", "trunk");

	assert!(prompt.contains("acme/monorepo"));
	assert!(prompt.contains("9 PRs merged in 1 hour"));
	assert!(prompt.contains("base = \"trunk\""));
	assert!(prompt.contains("strategy = \"cut\""));
	assert!(prompt.contains("source_commit = \"head\""));
	assert!(prompt.contains("auto_merge = false"));
	assert!(prompt.contains("onto `release/{{ cut_id }}`"), "{prompt}");
	assert!(prompt.contains(&render_release_cut_workflow_yaml("trunk")));
	assert!(prompt.contains(GUIDE_URL));
}

/// The inputs that each variant of `monochange/actions` reads and that its root
/// `action.yml` declares, at commit b4f8dc1. GitHub only warns about others.
const ACTION_INPUTS: &str = include_str!("fixtures/monochange-actions-inputs.json");

fn parse_workflow(yaml: &str) -> serde_json::Value {
	serde_yaml_ng::from_str(yaml).unwrap()
}

#[test]
fn the_workflow_only_passes_inputs_that_the_action_reads() {
	let known: serde_json::Value = serde_json::from_str(ACTION_INPUTS).unwrap();
	let workflow = parse_workflow(&render_release_cut_workflow_yaml("trunk"));
	let mut variants = Vec::new();

	for job in workflow["jobs"].as_object().unwrap().values() {
		for step in job["steps"].as_array().unwrap() {
			if step["uses"] != "monochange/actions@v0" {
				continue;
			}

			let inputs = step["with"].as_object().unwrap();
			let variant = inputs["name"].as_str().unwrap();
			let known = known[variant].as_array().unwrap();
			let unknown: Vec<_> = inputs
				.keys()
				.filter(|input| !known.iter().any(|name| name == input.as_str()))
				.collect();

			assert!(unknown.is_empty(), "{variant} has no inputs {unknown:?}");
			assert!(inputs.contains_key("github-token"), "{variant}");
			variants.push(variant.to_owned());
		}
	}

	variants.sort();
	assert_eq!(variants, ["post-merge-release", "release-pr"]);
}

#[test]
fn the_workflow_cuts_and_publishes_in_one_concurrency_group() {
	let workflow = parse_workflow(&render_release_cut_workflow_yaml("trunk"));
	let jobs = &workflow["jobs"];
	let concurrency = serde_json::json!({ "group": "release", "queue": "max" });

	assert_eq!(
		workflow["on"]["push"]["branches"],
		serde_json::json!(["trunk", "release/**"])
	);
	assert_eq!(jobs["cut"]["concurrency"], concurrency);
	assert_eq!(jobs["publish"]["concurrency"], concurrency);
	assert_eq!(jobs["cut"]["steps"][0]["with"]["ref"], "trunk");

	for job in ["cut", "publish"] {
		assert_eq!(jobs[job]["steps"][0]["with"]["fetch-depth"], 0, "{job}");
		assert_eq!(jobs[job]["permissions"]["contents"], "write", "{job}");
		assert_eq!(jobs[job]["permissions"]["pull-requests"], "write", "{job}");
	}

	// A `/refresh` moves the release branch without a release to publish.
	assert_eq!(
		jobs["publish"]["steps"][2]["if"],
		"steps.release.outputs.released"
	);
}

#[rstest::rstest]
#[case::number("1.0", "1.0", "refs/heads/1.0")]
#[case::list("a,b", "a,b", "refs/heads/a,b")]
#[case::expression("it's", "it's", "refs/heads/it''s")]
#[case::yaml("a\"b", "a\"b", "refs/heads/a\"b")]
#[case::filter("c++!", r"c\+\+\!", "refs/heads/c++!")]
fn the_workflow_accepts_any_default_branch(
	#[case] branch: &str,
	#[case] filter: &str,
	#[case] reference: &str,
) {
	let workflow = parse_workflow(&render_release_cut_workflow_yaml(branch));
	let cut = &workflow["jobs"]["cut"];

	assert_eq!(
		workflow["on"]["push"]["branches"],
		serde_json::json!([filter, "release/**"])
	);
	assert_eq!(cut["steps"][0]["with"]["ref"], branch);
	assert!(
		cut["if"]
			.as_str()
			.unwrap()
			.contains(&format!("github.ref == '{reference}')")),
		"{cut}"
	);
}

#[test]
fn the_example_uses_the_same_workflow() {
	let example = concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/../../../examples/frozen-release-cuts/.github/workflows/release-cut.yml"
	);

	assert_eq!(
		std::fs::read_to_string(example).unwrap(),
		render_release_cut_workflow_yaml("main"),
		"copy the output of `render_release_cut_workflow_yaml(\"main\")` to the example"
	);
}

#[tokio::test]
async fn detect_suggestion_backfills_from_github_and_skips_repos_already_on_cut_strategy() {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 77);

	let now = 1_760_000_000_i64;
	let pulls: Vec<serde_json::Value> = (0..8)
		.map(|index| {
			let ts = chrono::DateTime::from_timestamp(now - (7 - index) * 400, 0).unwrap();
			serde_json::json!({
				"number": index + 10,
				"html_url": format!("https://github.com/acme/fast/pull/{}", index + 10),
				"merged_at": ts.to_rfc3339(),
				"head": { "ref": format!("feat/change-{index}") }
			})
		})
		.collect();

	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/fast");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/pulls")
			.query_param("state", "closed")
			.query_param("base", "main");
		then.status(200).json_body(serde_json::Value::Array(pulls));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/contents/monochange.toml");
		then.status(200).body(
			"[source]\nprovider = \"github\"\nowner = \"acme\"\nrepo = \"fast\"\n\n[source.pull_requests]\nstrategy = \"rolling\"\n",
		);
	});

	let suggestion = detect_repository_release_cut_suggestion(&state, 501, 77, "acme/fast", now)
		.await
		.unwrap_or_else(|| panic!("expected high-velocity suggestion"));
	assert_eq!(suggestion.repository, "acme/fast");
	assert_eq!(suggestion.peak_prs_in_hour, 8);
	assert_eq!(suggestion.merged_prs_24h, 8);
	assert_eq!(suggestion.guide_url, GUIDE_URL);
	assert!(suggestion.agent_prompt.contains("acme/fast"));

	// A repo already configured with strategy = "cut" is skipped even if DB has a burst.
	for index in 0..8 {
		record_merged_pull_request(&state.db, 502, index + 1, "main", now - index * 300)
			.await
			.unwrap();
	}
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/adopted");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/adopted/contents/monochange.toml");
		then.status(200)
			.body("[source.pull_requests]\nstrategy = \"cut\"\n");
	});

	let skipped =
		detect_repository_release_cut_suggestion(&state, 502, 77, "acme/adopted", now).await;
	assert!(skipped.is_none());
}

#[tokio::test]
async fn open_release_cut_setup_pull_request_commits_config_and_workflow_and_opens_pr() {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 88);

	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/fast");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/git/ref/heads/main");
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": "base123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/contents/monochange.toml");
		then.status(200)
			.body("[package.core]\npath = \".\"\ntype = \"cargo\"\n");
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/git/commits/base123");
		then.status(200)
			.json_body(serde_json::json!({ "tree": { "sha": "basetree123" } }));
	});
	let create_tree = server.mock(|when, then| {
		when.method(Method::POST).path("/repos/acme/fast/git/trees");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "newtree456" }));
	});
	let create_commit = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/fast/git/commits");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "newcommit789" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path(format!("/repos/acme/fast/git/ref/heads/{SETUP_BRANCH}"));
		then.status(404);
	});
	let create_ref = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/fast/git/refs")
			.json_body(serde_json::json!({
				"ref": format!("refs/heads/{SETUP_BRANCH}"),
				"sha": "newcommit789",
			}));
		then.status(201).json_body(serde_json::json!({}));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/pulls")
			.query_param("state", "open")
			.query_param("head", format!("acme:{SETUP_BRANCH}"));
		then.status(200).json_body(serde_json::json!([]));
	});
	let create_pr = server.mock(|when, then| {
		when.method(Method::POST).path("/repos/acme/fast/pulls");
		then.status(201).json_body(serde_json::json!({
			"number": 42,
			"html_url": "https://github.com/acme/fast/pull/42",
		}));
	});

	let result = open_release_cut_setup_pull_request(&state, 88, "acme/fast", None)
		.await
		.unwrap();
	assert_eq!(result.pull_request_number, 42);
	assert_eq!(
		result.pull_request_url,
		"https://github.com/acme/fast/pull/42"
	);
	assert_eq!(result.branch, SETUP_BRANCH);
	assert!(result.created);
	assert!(result.workflow_committed);

	create_tree.assert();
	create_commit.assert();
	create_ref.assert();
	create_pr.assert();
}

#[tokio::test]
async fn open_release_cut_setup_pull_request_falls_back_when_workflows_permission_missing() {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 89);

	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/noworkflow");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/noworkflow/git/ref/heads/main");
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": "base123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/noworkflow/contents/monochange.toml");
		then.status(404);
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/noworkflow/git/commits/base123");
		then.status(200)
			.json_body(serde_json::json!({ "tree": { "sha": "basetree123" } }));
	});
	// Tree containing workflow fails with 403; retry with only monochange.toml succeeds.
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/noworkflow/git/trees")
			.body_includes(SETUP_WORKFLOW_PATH);
		then.status(403)
			.json_body(serde_json::json!({ "message": "refusing to allow workflow file" }));
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/noworkflow/git/trees");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "configonlytree" }));
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/noworkflow/git/commits");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "configonlycommit" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET).path(format!(
			"/repos/acme/noworkflow/git/ref/heads/{SETUP_BRANCH}"
		));
		then.status(404);
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/noworkflow/git/refs");
		then.status(201).json_body(serde_json::json!({}));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/noworkflow/pulls");
		then.status(200).json_body(serde_json::json!([]));
	});
	let create_pr = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/noworkflow/pulls")
			.body_includes("workflows: write")
			.body_includes("name: post-merge-release")
			.body_includes("Allow auto-merge");
		then.status(201).json_body(serde_json::json!({
			"number": 7,
			"html_url": "https://github.com/acme/noworkflow/pull/7",
		}));
	});

	let result = open_release_cut_setup_pull_request(&state, 89, "acme/noworkflow", None)
		.await
		.unwrap();
	assert_eq!(result.pull_request_number, 7);
	assert!(!result.workflow_committed);
	create_pr.assert();
}

#[tokio::test]
async fn open_release_cut_setup_pull_request_updates_existing_branch_and_pr() {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 90);

	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/existing");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/existing/git/ref/heads/main");
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": "base123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/existing/contents/monochange.toml");
		then.status(200)
			.body("[package.core]\npath = \".\"\ntype = \"cargo\"");
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/existing/git/commits/base123");
		then.status(200)
			.json_body(serde_json::json!({ "tree": { "sha": "basetree123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/existing/git/trees");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "newtree456" }));
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/existing/git/commits");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "newcommit789" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path(format!("/repos/acme/existing/git/ref/heads/{SETUP_BRANCH}"));
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": "oldsetup000" } }));
	});
	let update_ref = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path(format!(
				"/repos/acme/existing/git/refs/heads/{SETUP_BRANCH}"
			))
			.json_body(serde_json::json!({
				"sha": "newcommit789",
				"force": true,
			}));
		then.status(200).json_body(serde_json::json!({}));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/existing/pulls")
			.query_param("state", "open")
			.query_param("head", format!("acme:{SETUP_BRANCH}"));
		then.status(200).json_body(serde_json::json!([{
			"number": 55,
			"html_url": "https://github.com/acme/existing/pull/55",
		}]));
	});
	let update_pr = server.mock(|when, then| {
		when.method(Method::PATCH)
			.path("/repos/acme/existing/pulls/55");
		then.status(200).json_body(serde_json::json!({
			"number": 55,
			"html_url": "https://github.com/acme/existing/pull/55",
		}));
	});

	let result = open_release_cut_setup_pull_request(&state, 90, "acme/existing", None)
		.await
		.unwrap();
	assert_eq!(result.pull_request_number, 55);
	assert!(!result.created);
	assert!(result.workflow_committed);
	update_ref.assert();
	update_pr.assert();
}

#[tokio::test]
async fn open_release_cut_setup_pull_request_enforces_guards_and_surfaces_api_errors() {
	assert!(!already_uses_release_cuts("[[broken toml"));

	let server = MockServer::start();
	let mut state = test_state(&server).await;

	// App unavailable.
	let saved_app = state.github_app.take();
	assert!(matches!(
		open_release_cut_setup_pull_request(&state, 91, "acme/repo", None).await,
		Err(ReleaseCutSetupError::AppUnavailable)
	));
	state.github_app = saved_app;

	// Invalid repository identifiers.
	for bad in ["noslash", "/repo", "owner/", "a/b/c"] {
		assert!(
			matches!(
				open_release_cut_setup_pull_request(&state, 91, bad, None).await,
				Err(ReleaseCutSetupError::InvalidRepository(value)) if value == bad
			),
			"expected InvalidRepository for {bad}"
		);
	}

	mock_installation_token(&server, 91);

	// Already enabled repository is rejected before touching git refs.
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/already");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/already/git/ref/heads/main");
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": "base123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/already/contents/monochange.toml");
		then.status(200)
			.body("[source.pull_requests]\nstrategy = \"cut\"\n");
	});
	assert!(matches!(
		open_release_cut_setup_pull_request(&state, 91, "acme/already", None).await,
		Err(ReleaseCutSetupError::AlreadyEnabled(repo)) if repo == "acme/already"
	));

	// Missing default branch returns 404.
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/nobase");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/nobase/git/ref/heads/main");
		then.status(404);
	});
	assert!(matches!(
		open_release_cut_setup_pull_request(&state, 91, "acme/nobase", None).await,
		Err(ReleaseCutSetupError::GitHub(GitHubAppError::Status(
			"read default branch",
			reqwest::StatusCode::NOT_FOUND,
			_
		)))
	));

	// Non-403 error while committing setup branch is propagated directly without fallback.
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/err500");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/err500/git/ref/heads/main");
		then.status(200)
			.json_body(serde_json::json!({ "object": { "sha": "base123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/err500/contents/monochange.toml");
		then.status(404);
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/err500/git/commits/base123");
		then.status(500).body("commit lookup failed");
	});
	assert!(matches!(
		open_release_cut_setup_pull_request(&state, 91, "acme/err500", None).await,
		Err(ReleaseCutSetupError::GitHub(GitHubAppError::Status(
			"read base commit",
			reqwest::StatusCode::INTERNAL_SERVER_ERROR,
			_
		)))
	));

	// Recent PR backfill ignores monochange/* branches, unmerged PRs, and bad timestamps.
	let now = 1_760_000_000_i64;
	let valid_ts = chrono::DateTime::from_timestamp(now - 100, 0)
		.unwrap()
		.to_rfc3339();
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/filter");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/filter/pulls")
			.query_param("state", "closed")
			.query_param("base", "main");
		then.status(200).json_body(serde_json::json!([
			{ "number": 1, "html_url": "https://example.com/1", "merged_at": valid_ts, "head": { "ref": "monochange/release/v1.0.0" } },
			{ "number": 2, "html_url": "https://example.com/2", "merged_at": null, "head": { "ref": "feat/unmerged" } },
			{ "number": 3, "html_url": "https://example.com/3", "merged_at": "not-a-timestamp", "head": { "ref": "feat/bad-ts" } },
			{ "number": 4, "html_url": "https://example.com/4", "merged_at": valid_ts, "head": { "ref": "feat/real" } }
		]));
	});
	assert!(
		detect_repository_release_cut_suggestion(&state, 599, 91, "acme/filter", now)
			.await
			.is_none()
	);
}

#[tokio::test]
async fn batch_detection_caches_results_avoids_duplicate_default_branch_fetch_and_invalidates() {
	let server = MockServer::start();
	let state = test_state(&server).await;
	let token_mock = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/app/installations/77/access_tokens");
		then.status(201).json_body(serde_json::json!({
			"token": "ghs_batch_token",
			"expires_at": "2099-01-01T00:00:00Z",
		}));
	});

	let now = 1_760_100_000_i64;
	let pulls: Vec<serde_json::Value> = (0..8)
		.map(|index| {
			let ts = chrono::DateTime::from_timestamp(now - (7 - index) * 400, 0).unwrap();
			serde_json::json!({
				"number": index + 100,
				"html_url": format!("https://github.com/acme/fast/pull/{}", index + 100),
				"merged_at": ts.to_rfc3339(),
				"head": { "ref": format!("feat/change-{index}") }
			})
		})
		.collect();

	let repo_fast_mock = server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/fast");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	let pulls_fast_mock = server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/fast/pulls");
		then.status(200).json_body(serde_json::Value::Array(pulls));
	});
	let config_fast_mock = server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/fast/contents/monochange.toml");
		then.status(404);
	});
	let repo_quiet_mock = server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/quiet");
		then.status(200)
			.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	let pulls_quiet_mock = server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/quiet/pulls");
		then.status(200).json_body(serde_json::json!([]));
	});

	assert!(
		detect_repositories_release_cut_suggestions(&state, &[], now)
			.await
			.is_empty()
	);

	let candidates = vec![
		ReleaseCutCandidate {
			github_repo_id: 701,
			github_installation_id: 77,
			full_name: "acme/fast".to_owned(),
		},
		ReleaseCutCandidate {
			github_repo_id: 702,
			github_installation_id: 77,
			full_name: "acme/quiet".to_owned(),
		},
	];

	// First call populates both positive and negative caches and fetches default branch once per repo.
	let first = detect_repositories_release_cut_suggestions(&state, &candidates, now).await;
	assert_eq!(first.len(), 1);
	assert_eq!(first[0].repository, "acme/fast");
	repo_fast_mock.assert_calls(1);
	pulls_fast_mock.assert_calls(1);
	config_fast_mock.assert_calls(1);
	repo_quiet_mock.assert_calls(1);
	pulls_quiet_mock.assert_calls(1);
	assert!(token_mock.calls() >= 1);

	// Second call hits the cooldown cache for both repos with 0 additional HTTP requests!
	let second = detect_repositories_release_cut_suggestions(&state, &candidates, now).await;
	assert_eq!(second.len(), 1);
	assert_eq!(second[0].repository, "acme/fast");
	repo_fast_mock.assert_calls(1);
	pulls_fast_mock.assert_calls(1);
	config_fast_mock.assert_calls(1);
	repo_quiet_mock.assert_calls(1);
	pulls_quiet_mock.assert_calls(1);

	// Invalidating repo 701 forces a fresh check on the next call (using persisted DB timestamps).
	invalidate_release_cut_suggestion_cache(&state, 701);
	let third = detect_repositories_release_cut_suggestions(&state, &candidates, now).await;
	assert_eq!(third.len(), 1);
	config_fast_mock.assert_calls(2);
	repo_quiet_mock.assert_calls(1);
}

// ---------------------------------------------------------------------------
// Repositories with release cohorts
// ---------------------------------------------------------------------------

const COHORTS: &str = r#"# Release tracks
[source]
owner = "acme"
repo = "tracks"

[source.pull_requests]
title = "chore: release"

[cohort.backend]
members = ["server"]

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests]
labels = ["sdk"] # keep
"#;

/// `COHORTS` with the settings that a first cohort with cuts adds to `[source]`.
fn with_source_settings(settings: &str) -> String {
	COHORTS.replace(
		"title = \"chore: release\"\n",
		&format!(
			"title = \"chore: release\"\n{settings}\n[source.pull_requests.sync]\nauto_merge = false\n"
		),
	)
}

#[test]
fn a_named_cohort_switches_only_its_own_strategy() {
	let backend = enable_release_cuts_for_cohort(COHORTS, Some("backend")).unwrap();
	assert_eq!(
		backend,
		with_source_settings("").replace(
			"members = [\"server\"]\n",
			"members = [\"server\"]\n\n[cohort.backend.pull_requests]\nstrategy = \"cut\"\n\n[cohort.backend.pull_requests.cut]\nsource_commit = \"head\"\n",
		)
	);

	let sdk = enable_release_cuts_for_cohort(COHORTS, Some("sdk")).unwrap();
	assert_eq!(
		sdk,
		with_source_settings("").replace(
			"# keep\n",
			"# keep\nstrategy = \"cut\"\n\n[cohort.sdk.pull_requests.cut]\nsource_commit = \"head\"\n",
		)
	);
}

#[test]
fn a_cohort_keeps_the_settings_that_it_inherits() {
	let config =
		with_source_settings("\n[source.pull_requests.cut]\nsource_commit = \"latest_green\"\n")
			.replace("auto_merge = false", "auto_merge = true");
	let updated = enable_release_cuts_for_cohort(&config, Some("backend")).unwrap();
	let notes = render_setting_notes(&updated, "backend");

	assert!(!updated.contains("\"head\""), "{updated}");
	assert!(!updated.contains("auto_merge = false"), "{updated}");
	assert_eq!(notes.matches("- [ ]").count(), 2, "{notes}");
}

#[test]
fn the_default_cohort_switches_without_the_cohorts_that_inherit_from_it() {
	let updated = enable_release_cuts_for_cohort(COHORTS, Some("default")).unwrap();

	assert_eq!(
		updated,
		with_source_settings(
			"strategy = \"cut\"\n\n[source.pull_requests.cut]\nsource_commit = \"head\"\n"
		)
		.replace(
			"members = [\"server\"]\n",
			"members = [\"server\"]\n\n[cohort.backend.pull_requests]\nstrategy = \"rolling\"\n",
		)
		.replace("# keep\n", "# keep\nstrategy = \"rolling\"\n")
	);

	let explicit = COHORTS.replace("# keep\n", "# keep\nstrategy = \"cut\"\n");
	let updated = enable_release_cuts_for_cohort(&explicit, Some("default")).unwrap();
	assert_eq!(
		release_cohorts(&updated),
		[
			("default".to_owned(), true),
			("backend".to_owned(), false),
			("sdk".to_owned(), true),
		],
		"a cohort that chose its strategy keeps it"
	);
	assert!(
		updated.contains("[cohort.sdk.pull_requests.cut]\nsource_commit = \"latest_green\"\n"),
		"{updated}"
	);
	assert!(!updated.contains("auto_merge"), "{updated}");
}

#[test]
fn inline_cohort_tables_keep_their_settings() {
	let inline = r#"source = { owner = "acme", pull_requests = { strategy = "rolling" } }
cohort = { backend = { members = ["server"] }, sdk = { members = ["sdk"] } }
"#;
	let updated = enable_release_cuts_for_cohort(inline, Some("backend")).unwrap();

	assert!(updated.contains("members = [\"server\"]"), "{updated}");
	assert_eq!(
		release_cohorts(&updated),
		[
			("default".to_owned(), false),
			("backend".to_owned(), true),
			("sdk".to_owned(), false),
		]
	);
}

#[rstest::rstest]
#[case::no_choice(COHORTS, None, "choose the one to switch: `default`, `backend`, `sdk`")]
#[case::unknown(
	COHORTS,
	Some("web"),
	"no release cohort `web`; choose one of: `default`, `backend`, `sdk`"
)]
#[case::adopted(
	"[source.pull_requests]\nstrategy = \"cut\"\n[cohort.backend]\nmembers = [\"server\"]\n",
	Some("backend"),
	"the release cohort `backend` already uses `strategy = \"cut\"`"
)]
#[case::no_source(
	"[cohort.backend]\nmembers = [\"server\"]\n",
	Some("backend"),
	"needs a `[source]` table"
)]
#[case::malformed("[[broken toml", Some("backend"), "parse error")]
#[case::not_a_table(
	"cohort = { backend = 1 }\n[source]\nowner = \"acme\"\n",
	Some("backend"),
	"`backend` isn't a table"
)]
#[case::not_a_pull_request_table(
	"[source]\nowner = \"acme\"\n[cohort.backend]\npull_requests = 1\n",
	Some("backend"),
	"`pull_requests` isn't a table"
)]
fn a_cohort_that_cannot_switch_says_why(
	#[case] config: &str,
	#[case] cohort: Option<&str>,
	#[case] reason: &str,
) {
	let error = enable_release_cuts_for_cohort(config, cohort).unwrap_err();

	assert!(error.contains(reason), "{error}");
}

#[test]
fn a_repository_without_cohorts_has_none() {
	assert!(release_cohorts("[cohort]\n[source.pull_requests]\nstrategy = \"cut\"\n").is_empty());
	assert!(release_cohorts("[[broken toml").is_empty());
}

/// Answers the reads that a setup of `acme/tracks` starts with.
fn mock_repository(server: &MockServer, config: &str) {
	server.mock(|when, then| {
		when.method(Method::GET).path("/repos/acme/tracks");
		then.json_body(serde_json::json!({ "default_branch": "main" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/tracks/git/ref/heads/main");
		then.json_body(serde_json::json!({ "object": { "sha": "base123" } }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/tracks/contents/monochange.toml");
		then.body(config);
	});
}

#[rstest::rstest]
#[case(COHORTS, None, "choose the one to switch: `default`, `backend`, `sdk`")]
#[case(
	"[package.core]\npath = \".\"\n",
	Some("backend"),
	"no release cohort `backend`"
)]
#[tokio::test]
async fn a_setup_without_a_valid_cohort_writes_nothing(
	#[case] config: &str,
	#[case] cohort: Option<&str>,
	#[case] reason: &str,
) {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 92);
	mock_repository(&server, config);
	let write = server.mock(|when, then| {
		when.method(Method::POST).path_includes("/repos/");
		then.status(500);
	});

	let error = open_release_cut_setup_pull_request(&state, 92, "acme/tracks", cohort)
		.await
		.unwrap_err()
		.to_string();

	assert!(error.contains(reason), "{error}");
	write.assert_calls(0);
}

/// A cohort id is a TOML key, so a repository can quote anything into it, such
/// as a path that turns the setup branch into another ref.
#[rstest::rstest]
#[case::another_ref("/../../main")]
#[case::another_repository("x/../../../../../other/web/git/refs/heads/main")]
#[case::query("backend?force=true")]
#[case::uppercase("Backend")]
#[case::reserved("release")]
#[case::empty("")]
#[tokio::test]
async fn a_cohort_that_is_not_an_id_is_refused_before_any_request(#[case] cohort: &str) {
	let server = MockServer::start();
	let state = test_state(&server).await;
	let any_request = server.mock(|when, then| {
		when.path_includes("/");
		then.status(500);
	});

	let error = open_release_cut_setup_pull_request(&state, 95, "acme/tracks", Some(cohort))
		.await
		.unwrap_err()
		.to_string();

	assert!(error.contains("invalid cohort id"), "{error}");
	any_request.assert_calls(0);
}

#[tokio::test]
async fn a_cohort_setup_has_its_own_branch_and_leaves_the_workflows_alone() {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 93);
	mock_repository(&server, COHORTS);
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/tracks/git/commits/base123");
		then.json_body(serde_json::json!({ "tree": { "sha": "basetree" } }));
	});
	let tree = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/tracks/git/trees")
			.json_body(serde_json::json!({
				"base_tree": "basetree",
				"tree": [{
					"path": "monochange.toml",
					"mode": "100644",
					"type": "blob",
					"content": enable_release_cuts_for_cohort(COHORTS, Some("backend")).unwrap(),
				}],
			}));
		then.status(201)
			.json_body(serde_json::json!({ "sha": "tree" }));
	});
	server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/tracks/git/commits");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "commit" }));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/tracks/git/ref/heads/monochange/enable-release-cuts-backend");
		then.status(404);
	});
	let branch = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/tracks/git/refs")
			.json_body(serde_json::json!({
				"ref": "refs/heads/monochange/enable-release-cuts-backend",
				"sha": "commit",
			}));
		then.status(201).json_body(serde_json::json!({}));
	});
	server.mock(|when, then| {
		when.method(Method::GET)
			.path("/repos/acme/tracks/pulls")
			.query_param("head", "acme:monochange/enable-release-cuts-backend");
		then.json_body(serde_json::json!([]));
	});
	let pull_request = server.mock(|when, then| {
		when.method(Method::POST)
			.path("/repos/acme/tracks/pulls")
			.body_includes("frozen release cuts for the backend cohort")
			.body_includes("`[cohort.backend.pull_requests]`")
			.body_includes("--cohort backend")
			.body_includes("release/backend/*")
			.body_includes("on pushes to `release/backend/**`")
			.body_includes("`cohort: backend`")
			.body_includes("concurrency group `release-backend`")
			.body_includes("delete its branch (`monochange/release/backend`");
		then.status(201).json_body(serde_json::json!({
			"number": 9,
			"html_url": "https://github.com/acme/tracks/pull/9",
		}));
	});

	let result = open_release_cut_setup_pull_request(&state, 93, "acme/tracks", Some("backend"))
		.await
		.unwrap();

	assert_eq!(result.branch, "monochange/enable-release-cuts-backend");
	assert_eq!(result.cohort.as_deref(), Some("backend"));
	assert!(!result.workflow_committed);
	tree.assert();
	branch.assert();
	pull_request.assert();
}

#[test]
fn the_default_cohort_setup_explains_the_strategies_it_pins() {
	let body = render_cohort_setup_pr_body("trunk", "default", "");

	assert!(body.contains("`[source.pull_requests]`"), "{body}");
	assert!(body.contains("`strategy = \"rolling\"`"), "{body}");
	assert!(body.contains("on pushes to `release/*`"), "{body}");
	assert!(!body.contains("delete its branch"), "{body}");
}

#[rstest::rstest]
#[case::rolling(COHORTS.to_owned(), true)]
#[case::one_adopted(COHORTS.replace("# keep\n", "# keep\nstrategy = \"cut\"\n"), false)]
#[tokio::test]
async fn a_busy_repository_with_cohorts_suggests_choosing_one(
	#[case] config: String,
	#[case] suggested: bool,
) {
	let server = MockServer::start();
	let state = test_state(&server).await;
	mock_installation_token(&server, 94);
	mock_repository(&server, &config);
	let now = 1_760_000_000_i64;
	for index in 0..8 {
		record_merged_pull_request(&state.db, 801, index + 1, "main", now - index * 300)
			.await
			.unwrap();
	}

	let suggestion =
		detect_repository_release_cut_suggestion(&state, 801, 94, "acme/tracks", now).await;

	assert_eq!(suggestion.is_some(), suggested);
	let Some(suggestion) = suggestion else {
		return;
	};
	let prompt = suggestion.agent_prompt;
	assert_eq!(suggestion.cohorts, ["default", "backend", "sdk"]);
	assert!(prompt.contains("[cohort.<id>.pull_requests]"), "{prompt}");
	assert!(prompt.contains("`default`, `backend`, `sdk`"), "{prompt}");
	assert!(!prompt.contains("[source.pull_requests.cut]"), "{prompt}");
	assert!(prompt.contains("`release/<id>/**`"), "{prompt}");
	assert!(prompt.contains("`release-<id>`"), "{prompt}");
	assert!(
		prompt.contains("Set `source_commit = \"head\"`"),
		"{prompt}"
	);
}
