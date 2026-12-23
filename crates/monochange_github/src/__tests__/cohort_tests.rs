use httpmock::Method::POST;
use httpmock::Mock;
use httpmock::MockServer;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::SourceChangeRequestBodyTruncation;
use monochange_hosting::cohort::CohortFingerprint;
use monochange_hosting::cohort::render_cohort_metadata;
use monochange_hosting::cohort::render_cohort_metadata_with_fingerprint;

use super::*;
use crate::tests::cohort_selector;
use crate::tests::github_runtime;
use crate::tests::sample_pull_request_request;
use crate::tests::sample_source;
use crate::tests::with_github_env;

const HEAD_BRANCH: &str = "monochange/release/backend";
const BASE_SHA: &str = "ba5e000000000000000000000000000000000000";
const HEAD_SHA: &str = "4ead000000000000000000000000000000000000";

fn body(cohort: &str, changesets: u8, writes: u8) -> String {
	let fingerprint = CohortFingerprint::new(&[changesets; 32], &[writes; 32]);
	let marker = render_cohort_metadata_with_fingerprint(&cohort_selector(cohort), &fingerprint);

	format!("## Prepared release\n\n- cohort: `{cohort}`\n\n{marker}")
}

fn cohort_request() -> SourceChangeRequest {
	let mut request = sample_pull_request_request();
	request.head_branch = HEAD_BRANCH.to_string();
	request.body = body("backend", 1, 2);
	request.commit_message.body = Some("Prepare release.\n\n- released packages: api".to_string());
	request
}

/// The response for an untouched pull request opened from [`cohort_request`].
fn untouched_response() -> Value {
	json!({ "data": { "repository": {
		"nameWithOwner": "ifiokjr/monochange",
		"pullRequests": { "nodes": [{
			"number": 42,
			"state": "OPEN",
			"isDraft": false,
			"isCrossRepository": false,
			"title": "chore(release): prepare release",
			"body": body("backend", 1, 2),
			"headRefName": HEAD_BRANCH,
			"headRefOid": HEAD_SHA,
			"headRepository": { "nameWithOwner": "ifiokjr/monochange" },
			"baseRefName": "main",
			"baseRef": {
				"target": { "oid": BASE_SHA },
				"branchProtectionRule": null,
				"refUpdateRule": null,
				"rules": { "pageInfo": { "hasNextPage": false }, "nodes": [] },
			},
			"mergeable": "MERGEABLE",
			"mergeStateStatus": "CLEAN",
			"autoMergeRequest": null,
			"labels": { "nodes": [{ "name": "release" }, { "name": "automated" }] },
			"commits": { "nodes": [{ "commit": {
				"oid": HEAD_SHA,
				"message": "chore(release): prepare release\n\nPrepare release.\n\n- released packages: api\n",
			} }] },
		}] },
	} } })
}

fn repository(response: &mut Value) -> &mut Value {
	response
		.pointer_mut("/data/repository")
		.unwrap_or_else(|| panic!("repository in the response"))
}

fn pull(response: &mut Value) -> &mut Value {
	response
		.pointer_mut("/data/repository/pullRequests/nodes/0")
		.unwrap_or_else(|| panic!("pull request in the response"))
}

fn mock_query<'a>(
	server: &'a MockServer,
	request: &SourceChangeRequest,
	status: u16,
	response: &str,
) -> Mock<'a> {
	server.mock(|when, then| {
		when.method(POST).path("/graphql").json_body(json!({
			"query": COHORT_PULL_REQUEST_QUERY,
			"variables": {
				"owner": request.owner,
				"repo": request.repo,
				"head": request.head_branch,
				"base": request.base_branch,
			},
		}));
		then.status(status).body(response);
	})
}

fn find(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	base_sha: Option<&str>,
) -> MonochangeResult<Option<u64>> {
	with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_current_cohort_pull_request(
				source,
				request,
				&cohort_selector("backend"),
				base_sha,
			))
	})
}

fn find_hosted(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	base_sha: Option<&str>,
) -> MonochangeResult<Option<u64>> {
	with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_current_hosted_cohort_pull_request(
				source,
				request,
				&cohort_selector("backend"),
				base_sha,
			))
	})
}

/// Look up `request` in `response`, and check that the read-only query was the
/// only call to GitHub.
fn find_in(response: &Value, request: &SourceChangeRequest, base_sha: Option<&str>) -> Option<u64> {
	find_in_with(find, response, request, base_sha)
}

/// Like [`find_in`], for a request that the hosted app publishes.
fn find_hosted_in(
	response: &Value,
	request: &SourceChangeRequest,
	base_sha: Option<&str>,
) -> Option<u64> {
	find_in_with(find_hosted, response, request, base_sha)
}

fn find_in_with(
	find: fn(
		&SourceConfiguration,
		&SourceChangeRequest,
		Option<&str>,
	) -> MonochangeResult<Option<u64>>,
	response: &Value,
	request: &SourceChangeRequest,
	base_sha: Option<&str>,
) -> Option<u64> {
	let server = MockServer::start();
	let query = mock_query(&server, request, 200, &response.to_string());
	let other = server.mock(|when, then| {
		when.path_not("/graphql");
		then.status(500);
	});

	let found = find(&sample_source(Some(server.base_url())), request, base_sha)
		.unwrap_or_else(|error| panic!("find pull request: {error}"));

	query.assert_calls(1);
	other.assert_calls(0);
	found
}

/// Check that the untouched pull request no longer qualifies with `value` at
/// `path`.
fn assert_declines(path: &str, value: Value) {
	let mut response = untouched_response();
	let context = format!("{path} = {value}");
	*pull(&mut response)
		.pointer_mut(path)
		.unwrap_or_else(|| panic!("{path} in the pull request")) = value;

	let found = find_in(&response, &cohort_request(), Some(BASE_SHA));

	assert_eq!(found, None, "{context}");
}

#[test]
fn cohort_query_only_reads() {
	assert!(COHORT_PULL_REQUEST_QUERY.starts_with("query("));
	assert!(!COHORT_PULL_REQUEST_QUERY.contains("mutation"));
}

#[test]
fn cohort_pull_request_is_current_when_untouched() {
	let request = cohort_request();
	let mut response = untouched_response();

	assert_eq!(find_in(&response, &request, Some(BASE_SHA)), Some(42));
	assert_eq!(find_in(&response, &request, None), Some(42));

	// Publishing keeps labels that it did not add, and GitHub ignores the case of
	// repository names.
	*pull(&mut response) = {
		let mut pull = pull(&mut response).clone();
		pull["mergeStateStatus"] = json!("UNSTABLE");
		pull["labels"]["nodes"] =
			json!([{ "name": "automated" }, { "name": "release" }, { "name": "backend" }]);
		pull["headRepository"]["nameWithOwner"] = json!("Ifiokjr/monochange");
		pull
	};

	assert_eq!(find_in(&response, &request, Some(BASE_SHA)), Some(42));
}

#[test]
fn cohort_pull_request_must_have_the_requested_auto_merge() {
	let mut request = cohort_request();
	request.auto_merge = true;
	let mut response = untouched_response();

	assert_eq!(find_in(&response, &request, None), None);

	pull(&mut response)["autoMergeRequest"] = json!({ "mergeMethod": "MERGE" });
	assert_eq!(find_in(&response, &request, None), None);

	pull(&mut response)["autoMergeRequest"] = json!({ "mergeMethod": "SQUASH" });
	assert_eq!(find_in(&response, &request, None), Some(42));

	request.auto_merge = false;
	assert_eq!(find_in(&response, &request, None), None);
}

#[test]
fn cohort_pull_request_must_be_mergeable_as_it_is() {
	for state in [
		"BEHIND",
		"DIRTY",
		"DRAFT",
		"HAS_HOOKS",
		"UNKNOWN",
		"SOMETHING_NEW",
	] {
		assert_declines("/mergeStateStatus", json!(state));
	}

	for mergeable in ["CONFLICTING", "UNKNOWN"] {
		assert_declines("/mergeable", json!(mergeable));
	}
}

/// The untouched pull request in merge state `state`, with `rules` replacing the
/// matching fields of its base branch.
fn response_with_rules(state: &str, rules: &Value) -> Value {
	let mut response = untouched_response();
	let pull = pull(&mut response);
	pull["mergeStateStatus"] = json!(state);

	for (field, value) in rules.as_object().into_iter().flatten() {
		pull["baseRef"][field] = value.clone();
	}

	response
}

fn ruleset(rules: &Value) -> Value {
	json!({ "rules": { "pageInfo": { "hasNextPage": false }, "nodes": rules } })
}

fn status_checks(strict: bool) -> Value {
	json!({
		"type": "REQUIRED_STATUS_CHECKS",
		"parameters": { "strictRequiredStatusChecksPolicy": strict },
	})
}

#[test]
fn cohort_pull_request_stays_current_while_required_checks_run() {
	let request = cohort_request();
	let pull_request_rule = json!({ "type": "PULL_REQUEST", "parameters": {} });
	let deletion_rule = json!({ "type": "DELETION", "parameters": null });

	for rules in [
		json!({}),
		json!({
			"branchProtectionRule": { "requiresStrictStatusChecks": false },
			"refUpdateRule": { "pattern": "main" },
		}),
		ruleset(&json!([
			deletion_rule,
			status_checks(false),
			pull_request_rule
		])),
	] {
		let response = response_with_rules("BLOCKED", &rules);

		assert_eq!(
			find_in(&response, &request, Some(BASE_SHA)),
			Some(42),
			"{rules}"
		);
		assert_eq!(find_in(&response, &request, Some(HEAD_SHA)), None);
	}
}

#[test]
fn cohort_pull_request_is_not_current_if_it_may_have_to_be_up_to_date() {
	let request = cohort_request();
	let strict = |strict: Value| json!({ "requiresStrictStatusChecks": strict });
	let truncated = json!({ "rules": { "pageInfo": { "hasNextPage": true }, "nodes": [] } });

	for rules in [
		json!({ "branchProtectionRule": strict(json!(true)) }),
		json!({ "branchProtectionRule": strict(Value::Null) }),
		json!({ "branchProtectionRule": {} }),
		// A rule exists, but this token cannot read its details.
		json!({ "refUpdateRule": { "pattern": "main" } }),
		ruleset(&json!([status_checks(true)])),
		ruleset(&json!([status_checks(false), status_checks(true)])),
		ruleset(&json!([{ "type": "REQUIRED_STATUS_CHECKS", "parameters": null }])),
		ruleset(&json!([{ "type": "REQUIRED_STATUS_CHECKS", "parameters": {} }])),
		ruleset(&json!([{ "type": "UNKNOWN", "parameters": null }])),
		ruleset(&json!([{}])),
		ruleset(&json!([null])),
		ruleset(&Value::Null),
		truncated,
		json!({ "rules": { "nodes": [] } }),
		json!({ "rules": null }),
	] {
		for state in ["BLOCKED", "CLEAN", "UNSTABLE"] {
			let response = response_with_rules(state, &rules);

			assert_eq!(
				find_in(&response, &request, Some(BASE_SHA)),
				None,
				"{state} {rules}"
			);
		}
	}

	for field in ["branchProtectionRule", "refUpdateRule", "rules"] {
		let mut response = response_with_rules("BLOCKED", &json!({}));
		pull(&mut response)["baseRef"]
			.as_object_mut()
			.and_then(|base| base.remove(field));

		assert_eq!(find_in(&response, &request, None), None, "{field}");
	}
}

#[test]
fn cohort_pull_request_must_be_open_on_the_expected_branches() {
	assert_declines("/state", json!("CLOSED"));
	assert_declines("/isDraft", json!(true));
	assert_declines("/isCrossRepository", json!(true));
	assert_declines("/headRepository", Value::Null);
	assert_declines("/headRepository/nameWithOwner", json!("someone/monochange"));
	assert_declines("/headRefName", json!("monochange/release/sdk"));
	assert_declines("/baseRefName", json!("next"));
	assert_declines("/baseRef", Value::Null);
	assert_declines("/baseRef/target/oid", json!(HEAD_SHA));
}

#[test]
fn cohort_pull_request_must_have_the_requested_details() {
	let legacy = render_cohort_metadata(&cohort_selector("backend"));

	assert_declines("/title", json!("chore(release): edited"));
	assert_declines("/body", json!(format!("{}\nedited", body("backend", 1, 2))));
	assert_declines("/body", json!(legacy));
	assert_declines("/body", json!(body("sdk", 1, 2)));
	assert_declines("/body", json!(body("backend", 9, 2)));
	assert_declines("/body", json!(body("backend", 1, 9)));
	assert_declines("/labels/nodes", json!([{ "name": "release" }]));
	assert_declines(
		"/labels/nodes",
		json!([{ "name": "release" }, { "name": "triage" }]),
	);
}

/// The line that the hosted app adds after a body, as in its `signed_body`.
fn app_footer(signature: &str) -> String {
	format!("\n\n<!-- monochange-release-pr:v1:{signature} -->")
}

#[test]
fn hosted_cohort_pull_request_may_end_with_the_app_footer() {
	let request = cohort_request();
	let mut response = untouched_response();

	assert_eq!(
		find_hosted_in(&response, &request, Some(BASE_SHA)),
		Some(42)
	);

	for signature in ["0123456789abcdef".repeat(4), "f".repeat(64)] {
		let signed = format!("{}{}", request.body, app_footer(&signature));
		pull(&mut response)["body"] = json!(signed);

		assert_eq!(
			find_hosted_in(&response, &request, Some(BASE_SHA)),
			Some(42)
		);
		// Only the hosted app adds the footer.
		assert_eq!(find_in(&response, &request, Some(BASE_SHA)), None);
	}
}

#[test]
fn hosted_cohort_pull_request_must_have_only_the_canonical_footer() {
	let request = cohort_request();
	let body = &request.body;
	let signature = "0123456789abcdef".repeat(4);
	let footer = app_footer(&signature);
	let line = footer.trim_start();

	for changed in [
		// Malformed.
		format!("{body}{}", app_footer("")),
		format!("{body}{}", app_footer(&signature[1..])),
		format!("{body}{}", app_footer(&format!("{signature}0"))),
		format!("{body}{}", app_footer(&signature.to_uppercase())),
		format!("{body}{}", app_footer(&signature.replace('f', "g"))),
		format!("{body}{}", footer.replace(":v1:", ":v2:")),
		format!("{body}{}", footer.replace(" -->", "-->")),
		format!("{body}{}", footer.trim_end_matches(" -->")),
		format!("{body}{line}"),
		format!("{body}\n{line}"),
		format!("{body}\n{footer}"),
		format!("{body}\r\n\r\n{line}"),
		// Duplicate.
		format!("{body}{footer}{footer}"),
		format!("{body}{footer}\n{line}"),
		// Not at the end.
		format!("{body}{footer}\n"),
		format!("{body}{footer} "),
		format!("{body}{footer}\n\nedited"),
		format!("{line}\n\n{body}"),
		// Edited, truncated, or for other changes.
		format!("{body}\nedited"),
		format!("{body}\nedited{footer}"),
		format!("edited\n{body}{footer}"),
		format!("{}{footer}", body.replace("Prepared", "Edited")),
		format!("{}{footer}", self::body("backend", 9, 2)),
		format!("{}{footer}", self::body("sdk", 1, 2)),
		footer.clone(),
		line.to_string(),
		String::new(),
	] {
		let mut response = untouched_response();
		pull(&mut response)["body"] = json!(changed);

		assert_eq!(
			find_hosted_in(&response, &request, Some(BASE_SHA)),
			None,
			"{changed:?}"
		);
	}
}

#[test]
fn hosted_cohort_pull_request_must_meet_every_other_condition() {
	let request = cohort_request();
	let signed = format!("{}{}", request.body, app_footer(&"a".repeat(64)));

	for (path, value) in [
		("/title", json!("chore(release): edited")),
		("/isDraft", json!(true)),
		("/isCrossRepository", json!(true)),
		("/labels/nodes", json!([])),
		("/headRefOid", json!(BASE_SHA)),
		("/mergeStateStatus", json!("BEHIND")),
		("/baseRef/target/oid", json!(HEAD_SHA)),
		("/baseRef/refUpdateRule", json!({ "pattern": "main" })),
		("/autoMergeRequest", json!({ "mergeMethod": "SQUASH" })),
	] {
		let mut response = untouched_response();
		let pull = pull(&mut response);
		pull["body"] = json!(signed);
		*pull
			.pointer_mut(path)
			.unwrap_or_else(|| panic!("{path} in the pull request")) = value;

		assert_eq!(
			find_hosted_in(&response, &request, Some(BASE_SHA)),
			None,
			"{path}"
		);
	}
}

#[test]
fn cohort_pull_request_must_have_only_the_release_commit() {
	let commit = |oid: &str, message: &str| json!({ "commit": { "oid": oid, "message": message } });
	let request = cohort_request();
	let message = git_commit_message_text(&request.commit_message);

	assert_declines("/headRefOid", json!(BASE_SHA));
	assert_declines("/commits/nodes", json!([]));
	assert_declines("/commits/nodes", json!([commit(HEAD_SHA, "fix: by hand")]));
	assert_declines("/commits/nodes", json!([commit(BASE_SHA, &message)]));
	assert_declines(
		"/commits/nodes",
		json!([commit(BASE_SHA, &message), commit(HEAD_SHA, &message)]),
	);
}

#[test]
fn cohort_pull_request_must_be_the_only_candidate() {
	let request = cohort_request();
	let mut none = untouched_response();
	let mut several = untouched_response();
	let mut renamed = untouched_response();
	let duplicate = pull(&mut several).clone();

	repository(&mut none)["pullRequests"]["nodes"] = json!([]);
	repository(&mut several)["pullRequests"]["nodes"] = json!([duplicate.clone(), duplicate]);
	repository(&mut renamed)["nameWithOwner"] = json!("ifiokjr/renamed");

	for response in [none, several, renamed] {
		assert_eq!(find_in(&response, &request, None), None, "{response}");
	}
}

#[test]
fn cohort_pull_request_is_not_current_without_every_field() {
	let request = cohort_request();
	let fields = pull(&mut untouched_response())
		.as_object()
		.map(|pull| pull.keys().cloned().collect::<Vec<_>>())
		.unwrap_or_default();
	assert_eq!(fields.len(), 16);

	for field in fields {
		let mut response = untouched_response();
		pull(&mut response)
			.as_object_mut()
			.and_then(|pull| pull.remove(&field));

		assert_eq!(
			find_in(&response, &request, Some(BASE_SHA)),
			None,
			"{field}"
		);
	}

	for response in [
		json!({}),
		json!({ "data": null }),
		json!({ "data": { "repository": null } }),
		json!({ "data": { "repository": { "pullRequests": { "nodes": [null] } } } }),
	] {
		assert_eq!(find_in(&response, &request, None), None, "{response}");
	}
}

#[test]
fn cohort_request_that_cannot_be_compared_is_not_looked_up() {
	let server = MockServer::start();
	let any = server.mock(|when, then| {
		when.any_request();
		then.status(500);
	});
	let source = sample_source(Some(server.base_url()));
	let request = cohort_request();
	let with = |change: fn(&mut SourceChangeRequest)| {
		let mut request = request.clone();
		change(&mut request);
		request
	};

	let requests = [
		with(|request| request.provider = SourceProvider::GitLab),
		with(|request| request.repository = "ifiokjr/other".to_string()),
		with(|request| request.owner = "other".to_string()),
		with(|request| request.body = "written by hand".to_string()),
		with(|request| request.body = render_cohort_metadata(&cohort_selector("backend"))),
		with(|request| request.body = body("sdk", 1, 2)),
		with(|request| request.body = request.body.replace("v1:", "v2:")),
		with(|request| {
			request.body_truncation = Some(SourceChangeRequestBodyTruncation {
				max_chars: 10,
				original_chars: 20,
				dropped_entries: 1,
			});
		}),
	];

	for request in requests {
		let found = find(&source, &request, None)
			.unwrap_or_else(|error| panic!("find pull request: {error}"));
		assert_eq!(found, None, "{request:?}");
	}

	let mut cut = source.clone();
	cut.pull_requests.strategy = ReleasePullRequestStrategy::Cut;
	let mut gitlab = source;
	gitlab.provider = SourceProvider::GitLab;

	for source in [cut, gitlab] {
		let found = find(&source, &request, None)
			.unwrap_or_else(|error| panic!("find pull request: {error}"));
		assert_eq!(found, None, "{source:?}");
	}

	any.assert_calls(0);
}

#[test]
fn cohort_lookup_reports_failed_queries() {
	let request = cohort_request();
	// The data alone would qualify.
	let mut partial = response_with_rules("BLOCKED", &json!({}));
	partial["errors"] = json!([{ "message": "Resource not accessible by integration" }]);

	for (status, response, expected) in [
		(403, r#"{"message":"forbidden"}"#.to_string(), "403"),
		(200, "not json".to_string(), "/graphql"),
		(200, partial.to_string(), "Resource not accessible"),
	] {
		let server = MockServer::start();
		let query = mock_query(&server, &request, status, &response);

		let error = find(&sample_source(Some(server.base_url())), &request, None)
			.expect_err("the lookup must fail");

		query.assert_calls(1);
		assert!(error.to_string().contains(expected), "{error}");
	}
}
