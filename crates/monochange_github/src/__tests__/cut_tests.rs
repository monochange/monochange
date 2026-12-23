use httpmock::Method::DELETE;
use httpmock::Method::GET;
use httpmock::Method::PATCH;
use httpmock::Method::POST;
use httpmock::MockServer;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::SourceProvider;
use monochange_core::cohort::CohortId;
use monochange_hosting::cohort::render_cohort_metadata;
use monochange_hosting::cut::CutMetadata;
use monochange_hosting::cut::render_cohort_cut_metadata_comment;
use monochange_hosting::cut::render_cut_metadata_comment;
use monochange_hosting::cut::resolve_cohort_cut_branches;
use serde_json::Value;
use serde_json::json;

use super::*;
use crate::tests::cohort_selector;
use crate::tests::github_runtime;
use crate::tests::sample_manifest;
use crate::tests::sample_source;
use crate::tests::with_github_env;

const COHORT_TEMPLATE: &str = "release/{{ cohort }}/{{ cut_id }}";
const REPOSITORY: &str = "ifiokjr/monochange";
const BASE_COMMIT: &str = "ba5e000000000000000000000000000000000000";

/// Metadata of cut `cut_id`, with the branches from [`COHORT_TEMPLATE`] for a
/// named cohort and from the default template for the `default` cohort.
fn metadata(cohort: &str, cut_id: &str) -> CohortCutMetadata {
	let owner = cohort_selector(cohort);
	let scope = owner
		.as_named()
		.map_or_else(String::new, |id| format!("{id}/"));

	CohortCutMetadata {
		cut: CutMetadata {
			cut_id: cut_id.to_string(),
			base_branch: "main".to_string(),
			cut_base_branch: format!("release/{scope}{cut_id}"),
			head_branch: format!("monochange/release/{scope}{cut_id}"),
			cut_base_commit: BASE_COMMIT.to_string(),
			release_commit: None,
			targets: vec!["api@1.4.0".to_string()],
		},
		cohort: owner
			.as_named()
			.map(|id| CohortId::new(id).unwrap_or_else(|error| panic!("cohort {id}: {error}"))),
	}
}

fn pull(number: u64, head: &str, base: &str, body: &str) -> Value {
	json!({
		"number": number,
		"state": "open",
		"draft": false,
		"title": format!("release {number}"),
		"body": body,
		"html_url": format!("https://github.com/{REPOSITORY}/pull/{number}"),
		"head": { "ref": head, "sha": "4ead", "repo": { "full_name": REPOSITORY } },
		"base": { "ref": base, "sha": "ba5e", "repo": { "full_name": REPOSITORY } },
	})
}

/// The pull request that monochange opens for `metadata`.
fn cut_pull(number: u64, metadata: &CohortCutMetadata) -> Value {
	let body = format!(
		"## Release\n\n{}",
		render_cohort_cut_metadata_comment(metadata)
	);

	pull(
		number,
		&metadata.cut.head_branch,
		&metadata.cut.cut_base_branch,
		&body,
	)
}

fn source_with_template(template: &str) -> SourceConfiguration {
	let mut source = sample_source(None);
	source.pull_requests.cut.branch_template = template.to_string();
	source
}

/// Settings of `cohort` when each cohort has its default template.
fn default_source(cohort: &str) -> SourceConfiguration {
	if cohort == "default" {
		sample_source(None)
	} else {
		source_with_template(COHORT_TEMPLATE)
	}
}

/// Look up the cut of `cohort` in `pages`, and check that each page is read once
/// and nothing else is requested.
fn find_in_pages(
	source: &SourceConfiguration,
	cohort: &str,
	pages: &[Vec<Value>],
) -> MonochangeResult<Option<ActiveCohortCutPullRequest>> {
	let server = MockServer::start();
	let mocks = pages
		.iter()
		.zip(1..)
		.map(|(pulls, page)| {
			server.mock(|when, then| {
				when.method(GET)
					.path(format!("/repos/{REPOSITORY}/pulls"))
					.query_param("state", "open")
					.query_param("sort", "created")
					.query_param("direction", "asc")
					.query_param("per_page", "100")
					.query_param("page", page.to_string());
				then.status(200).json_body(json!(pulls));
			})
		})
		.collect::<Vec<_>>();
	let mut source = source.clone();
	source.api_url = Some(server.base_url());

	let found = with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_active_cohort_cut_pull_request(
				&source,
				&cohort_selector(cohort),
			))
	});

	for mock in &mocks {
		mock.assert_calls(1);
	}

	found
}

fn find_in(
	source: &SourceConfiguration,
	cohort: &str,
	pulls: &[Value],
) -> MonochangeResult<Option<ActiveCohortCutPullRequest>> {
	find_in_pages(source, cohort, &[pulls.to_vec()])
}

fn found_number(source: &SourceConfiguration, cohort: &str, pulls: &[Value]) -> Option<u64> {
	find_in(source, cohort, pulls)
		.unwrap_or_else(|error| panic!("find cut of {cohort}: {error}"))
		.map(|cut| cut.pull_request.number)
}

/// Check that `pull` makes the lookup fail with `reason`.
fn assert_rejects(source: &SourceConfiguration, cohort: &str, pull: Value, reason: &str) {
	let error = find_in(source, cohort, &[pull]).expect_err(reason);

	assert_eq!(
		error.to_string(),
		format!("cannot use pull request #7 as the release cut of cohort `{cohort}`: {reason}")
	);
	assert!(matches!(error, MonochangeError::Diagnostic(_)));
}

fn unrelated_page(first_number: u64) -> Vec<Value> {
	(first_number..first_number + 100)
		.map(|number| pull(number, "feature/unrelated", "main", "unrelated"))
		.collect()
}

#[test]
fn cut_lookup_returns_the_pull_request_and_metadata() {
	let mut expected = metadata("backend", "v1.4.0");
	expected.cut.release_commit = Some("4ead".to_string());
	let pull = cut_pull(7, &expected);

	let found = find_in(
		&default_source("backend"),
		"backend",
		std::slice::from_ref(&pull),
	)
	.unwrap_or_else(|error| panic!("find cut: {error}"));

	assert_eq!(
		found,
		Some(ActiveCohortCutPullRequest {
			pull_request: ActiveCutPullRequest {
				number: 7,
				head_branch: "monochange/release/backend/v1.4.0".to_string(),
				base_branch: "release/backend/v1.4.0".to_string(),
				title: "release 7".to_string(),
				body: pull["body"].as_str().unwrap_or_default().to_string(),
				url: "https://github.com/ifiokjr/monochange/pull/7".to_string(),
				head_sha: Some("4ead".to_string()),
			},
			metadata: expected,
		})
	);
}

#[test]
fn cut_lookup_reads_metadata_without_a_cohort_as_the_default_cohort() {
	let expected = metadata("default", "v1.4.0");
	let body = render_cut_metadata_comment(&expected.cut);
	let pull = pull(7, "monochange/release/v1.4.0", "release/v1.4.0", &body);

	let found = find_in(&default_source("default"), "default", &[pull])
		.unwrap_or_else(|error| panic!("find cut: {error}"));

	assert_eq!(found.map(|cut| cut.metadata), Some(expected));
}

#[test]
fn cut_lookup_separates_cohorts_with_the_same_version() {
	let pulls = [
		cut_pull(1, &metadata("backend-api", "v1.4.0")),
		cut_pull(2, &metadata("default", "v1.4.0")),
		cut_pull(3, &metadata("backend", "v1.4.0")),
		cut_pull(4, &metadata("sdk", "v1.4.0")),
	];

	for (cohort, number) in [
		("backend-api", Some(1)),
		("default", Some(2)),
		("backend", Some(3)),
		("sdk", Some(4)),
		("back", None),
	] {
		assert_eq!(
			found_number(&default_source(cohort), cohort, &pulls),
			number,
			"{cohort}"
		);
	}
}

#[test]
fn cut_lookup_ignores_forks_and_pull_requests_that_are_not_open() {
	for cohort in ["default", "backend"] {
		let source = default_source(cohort);
		let mut fork = cut_pull(1, &metadata(cohort, "v1.4.0"));
		fork["head"]["repo"]["full_name"] = json!("ifiokjr/fork");
		let mut deleted_fork = cut_pull(2, &metadata(cohort, "v1.4.0"));
		deleted_fork["head"]["repo"] = Value::Null;
		let mut closed = cut_pull(3, &metadata(cohort, "v1.4.0"));
		closed["state"] = json!("closed");
		let mut pulls = vec![fork, deleted_fork, closed];

		assert_eq!(found_number(&source, cohort, &pulls), None);

		let mut draft = cut_pull(4, &metadata(cohort, "v1.4.0"));
		draft["draft"] = json!(true);
		draft["head"]["repo"]["full_name"] = json!("Ifiokjr/monochange");
		pulls.push(draft);

		assert_eq!(found_number(&source, cohort, &pulls), Some(4));
	}
}

#[test]
fn cut_lookup_ignores_rolling_and_other_pull_requests() {
	let quoted = render_cohort_cut_metadata_comment(&metadata("default", "v1.4.0"));
	let sdk_marker = render_cohort_metadata(&cohort_selector("sdk"));
	let sdk_body = format!("{quoted}\n\n{sdk_marker}");
	let mut without_body = pull(6, "monochange/release/release", "main", "");
	without_body["body"] = Value::Null;
	let pulls = [
		pull(1, "monochange/release/release", "main", "## Release"),
		pull(2, "monochange/release/sdk", "main", &sdk_marker),
		pull(3, "monochange/release/sdk", "main", &sdk_body),
		pull(
			4,
			"monochange/release-other/v1.4.0",
			"release/v1.4.0",
			&quoted,
		),
		pull(5, "feature/quote", "main", &quoted),
		without_body,
		pull(7, "monochange/release", "release/v1.4.0", &quoted),
		pull(8, "monochange/release/backend/v1.4.0/fix", "main", &quoted),
		pull(9, "monochange/release/", "release/v1.4.0", &quoted),
		pull(10, "monochange/release/patch", "next", "manual"),
	];

	assert_eq!(
		found_number(&default_source("default"), "default", &pulls),
		None
	);
	assert_eq!(
		found_number(&default_source("backend"), "backend", &pulls),
		None
	);
}

#[test]
fn cut_lookup_only_ignores_rolling_pull_requests_of_the_named_cohort() {
	let source = default_source("default");
	let quoted = render_cohort_cut_metadata_comment(&metadata("default", "v1.4.0"));
	let body = |cohort: &str| {
		format!(
			"{quoted}\n\n{}",
			render_cohort_metadata(&cohort_selector(cohort))
		)
	};

	for pull in [
		pull(7, "monochange/release/default", "main", &body("default")),
		pull(7, "monochange/release/other", "main", &body("sdk")),
		pull(7, "monochange/release/sdk", "release/sdk", &body("sdk")),
	] {
		let found = find_in(&source, "default", std::slice::from_ref(&pull));

		assert!(found.is_err(), "{pull}");
	}
}

/// A marker only identifies a rolling pull request if it holds one valid cohort
/// id, and never in the lookup of a named cohort.
#[test]
fn cut_lookup_rejects_cuts_with_a_rolling_marker_for_their_head() {
	let raw_marker = |cohort: &str| {
		render_cohort_metadata(&cohort_selector("sdk"))
			.replace("\"sdk\"", &json!(cohort).to_string())
	};

	for (cohort, cut_id, marker) in [
		("backend", "v1", "backend/v1"),
		("backend", "v1", "v1"),
		("backend", "v1", "sdk"),
		("default", "v1.4.0", "v1.4.0"),
		("default", "release", "release"),
	] {
		let mut metadata = metadata(cohort, cut_id);
		metadata.cut.cut_base_branch = "main".to_string();
		let mut pull = cut_pull(7, &metadata);
		let body = pull["body"].as_str().unwrap_or_default();
		pull["body"] = json!(format!("{body}\n\n{}", raw_marker(marker)));

		let found = find_in(&default_source(cohort), cohort, &[pull]);

		assert!(found.is_err(), "{cohort} {marker}");
	}
}

#[test]
fn cut_lookup_rejects_rolling_pull_requests_with_two_markers() {
	let quoted = render_cohort_cut_metadata_comment(&metadata("default", "v1.4.0"));
	let marker = |cohort: &str| render_cohort_metadata(&cohort_selector(cohort));
	let body = |first: &str| format!("{quoted}\n\n{}\n\n{}", marker(first), marker("sdk"));

	for first in ["sdk", "backend"] {
		let pull = pull(7, "monochange/release/sdk", "main", &body(first));

		assert!(
			find_in(&default_source("default"), "default", &[pull]).is_err(),
			"{first}"
		);
	}
}

#[test]
fn cut_lookup_rejects_unsupported_templates_without_asking_github() {
	for template in [
		"release/{{ patch }}",
		"release/{{ cohort }}/{{ cut_id",
		"release/{{  cut_id  }}",
		"release/{{ cut_id}}",
		"release/{{}}",
		"release/{{{ cut_id }}}",
		"release/{next}",
		"release/next}}",
	] {
		for cohort in ["default", "backend"] {
			let error = find_in_pages(&source_with_template(template), cohort, &[])
				.expect_err("unsupported template");

			assert_eq!(
				error.to_string(),
				format!(
					"config error: cut `branch_template` `{template}` of cohort `{cohort}` has an unsupported placeholder"
				)
			);
			assert!(!fits_base_template(
				template,
				&cohort_selector(cohort),
				"v1.4.0",
				"release/v1.4.0"
			));
		}
	}
}

#[test]
fn cut_lookup_rejects_cut_branches_without_metadata() {
	let reason = "its body has no release cut metadata";
	let mut without_body = pull(7, "monochange/release/v1.4.0", "release/v1.4.0", "");
	without_body["body"] = Value::Null;

	assert_rejects(&default_source("default"), "default", without_body, reason);
	assert_rejects(
		&source_with_template("release/next"),
		"default",
		pull(7, "monochange/release/next", "release/next", "edited"),
		reason,
	);

	// Only cuts have heads below the cohort's branch, so any base is wrong.
	for base in ["release/backend/v1.4.0", "main"] {
		assert_rejects(
			&default_source("backend"),
			"backend",
			pull(7, "monochange/release/backend/v1.4.0", base, "edited"),
			reason,
		);
	}
}

#[test]
fn cut_lookup_rejects_malformed_and_conflicting_metadata() {
	let own = metadata("backend", "v1.4.0");
	let comment = render_cohort_cut_metadata_comment(&own);
	let sibling = render_cohort_cut_metadata_comment(&metadata("sdk", "v1.4.0"));
	let unscoped = render_cut_metadata_comment(&own.cut);
	let sdk_marker = render_cohort_metadata(&cohort_selector("sdk"));

	for (body, reason) in [
		(
			format!("{CUT_META_START} {{}} {CUT_META_END}"),
			"missing field `cut_id` at line 1 column 2",
		),
		(
			CUT_META_START.to_string(),
			"expected exactly one complete block",
		),
		(
			CUT_META_END.to_string(),
			"expected exactly one complete block",
		),
		(
			format!("{comment}\n{comment}"),
			"expected exactly one complete block",
		),
		(sibling, "cohort `sdk` is not an expected owner"),
		(unscoped, "cohort `default` is not an expected owner"),
		(
			format!("{comment}\n{sdk_marker}"),
			"it belongs to cohort `backend`, but the release cohort marker names `sdk`",
		),
	] {
		assert_rejects(
			&default_source("backend"),
			"backend",
			pull(7, &own.cut.head_branch, &own.cut.cut_base_branch, &body),
			&format!("invalid release cut metadata: {reason}"),
		);
	}
}

/// A rolling pull request of the `default` cohort has the same kind of head, so
/// half a block is enough to stop instead of guessing.
#[test]
fn cut_lookup_rejects_half_a_block_of_the_default_cohort() {
	for marker in [CUT_META_START, CUT_META_END] {
		assert_rejects(
			&default_source("default"),
			"default",
			pull(7, "monochange/release/v1.4.0", "main", marker),
			"invalid release cut metadata: expected exactly one complete block",
		);
	}
}

#[test]
fn cut_lookup_rejects_metadata_that_differs_from_the_pull_request() {
	let source = default_source("backend");
	let own = metadata("backend", "v1.4.0");

	let mut other_source_branch = own.clone();
	other_source_branch.cut.base_branch = "next".to_string();
	assert_rejects(
		&source,
		"backend",
		cut_pull(7, &other_source_branch),
		"its metadata names the source branch `next` instead of `main`",
	);

	let mut retargeted = cut_pull(7, &own);
	retargeted["base"]["ref"] = json!("main");
	assert_rejects(
		&source,
		"backend",
		retargeted,
		"its metadata names the frozen base branch `release/backend/v1.4.0` instead of `main`",
	);

	let mut other_head = cut_pull(7, &own);
	other_head["head"]["ref"] = json!("monochange/release/backend/v1.5.0");
	assert_rejects(
		&source,
		"backend",
		other_head,
		"its metadata names the head branch `monochange/release/backend/v1.4.0` instead of `monochange/release/backend/v1.5.0`",
	);
}

#[test]
fn cut_lookup_rejects_branches_that_do_not_belong_to_the_cut() {
	// The metadata and the pull request agree, but the frozen base is another
	// cohort's.
	let mut other_base = metadata("backend", "v1.4.0");
	other_base.cut.cut_base_branch = "release/sdk/v1.4.0".to_string();
	assert_rejects(
		&default_source("backend"),
		"backend",
		cut_pull(7, &other_base),
		"branches `monochange/release/backend/v1.4.0` and `release/sdk/v1.4.0` do not belong to cut `v1.4.0` with the cut `branch_template` `release/{{ cohort }}/{{ cut_id }}`",
	);

	let mut other_head = metadata("default", "v1.4.0");
	other_head.cut.head_branch = "monochange/release/v1.5.0".to_string();
	assert_rejects(
		&default_source("default"),
		"default",
		cut_pull(7, &other_head),
		"branches `monochange/release/v1.5.0` and `release/v1.4.0` do not belong to cut `v1.4.0` with the cut `branch_template` `release/{{ cut_id }}`",
	);

	// `{{ tag }}` fits any branch, but the source branch is never frozen.
	let mut source_branch = metadata("default", "v1.4.0");
	source_branch.cut.cut_base_branch = "main".to_string();
	assert_rejects(
		&source_with_template("{{ tag }}"),
		"default",
		cut_pull(7, &source_branch),
		"branches `monochange/release/v1.4.0` and `main` do not belong to cut `v1.4.0` with the cut `branch_template` `{{ tag }}`",
	);
}

#[test]
fn cut_lookup_rejects_commits_that_are_not_shas() {
	for commit in ["", "HEAD", "--output=ba5e", "ba5e..4ead"] {
		let reason = format!("its metadata has an invalid commit SHA `{commit}`");
		let mut base_commit = metadata("backend", "v1.4.0");
		base_commit.cut.cut_base_commit = commit.to_string();
		let mut release_commit = metadata("backend", "v1.4.0");
		release_commit.cut.release_commit = Some(commit.to_string());

		for metadata in [base_commit, release_commit] {
			assert_rejects(
				&default_source("backend"),
				"backend",
				cut_pull(7, &metadata),
				&reason,
			);
		}
	}
}

#[test]
fn cut_lookup_rejects_a_repository_with_another_name() {
	let mut renamed = cut_pull(7, &metadata("backend", "v1.4.0"));
	renamed["head"]["repo"]["full_name"] = json!("ifiokjr/renamed");
	renamed["base"]["repo"]["full_name"] = json!("ifiokjr/renamed");

	assert_rejects(
		&default_source("backend"),
		"backend",
		renamed,
		"it is not in the configured repository `ifiokjr/monochange`",
	);
}

#[test]
fn cut_lookup_reads_every_page() {
	let source = default_source("backend");
	let mut first_page = unrelated_page(101);
	first_page.pop();
	first_page.push(cut_pull(1, &metadata("backend", "v1.4.0")));
	let second_page = unrelated_page(201);
	let find = |third_page: &[Value]| {
		find_in_pages(
			&source,
			"backend",
			&[first_page.clone(), second_page.clone(), third_page.to_vec()],
		)
	};

	let found = find(&[]).unwrap_or_else(|error| panic!("find cut: {error}"));
	assert_eq!(found.map(|cut| cut.pull_request.number), Some(1));

	// The same pull request can move to a later page between two requests.
	let found = find(&[cut_pull(1, &metadata("backend", "v1.4.0"))])
		.unwrap_or_else(|error| panic!("find cut: {error}"));
	assert_eq!(found.map(|cut| cut.pull_request.number), Some(1));

	let error = find(&[cut_pull(2, &metadata("backend", "v1.5.0"))]).expect_err("duplicate cut");
	assert_eq!(
		error.to_string(),
		"cohort `backend` has more than one open release cut: pull requests #1 and #2; close all but one"
	);

	let mut malformed = cut_pull(2, &metadata("backend", "v1.5.0"));
	malformed["body"] = json!("edited");
	assert!(find(&[malformed]).is_err());
}

#[test]
fn cut_lookup_rejects_two_cuts_on_one_page() {
	for cohort in ["default", "backend"] {
		let pulls = [
			cut_pull(1, &metadata(cohort, "v1.4.0")),
			cut_pull(2, &metadata(cohort, "v1.5.0")),
		];

		let error = find_in(&default_source(cohort), cohort, &pulls).expect_err("duplicate cut");

		assert!(
			error.to_string().contains("pull requests #1 and #2"),
			"{error}"
		);
	}
}

#[test]
fn cut_lookup_reports_github_errors() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(GET).query_param("page", "1");
		then.status(200).json_body(json!(unrelated_page(1)));
	});
	server.mock(|when, then| {
		when.method(GET).query_param("page", "2");
		then.status(403)
			.json_body(json!({ "message": "forbidden" }));
	});
	let mut source = default_source("backend");
	source.api_url = Some(server.base_url());

	let error = with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_active_cohort_cut_pull_request(
				&source,
				&cohort_selector("backend"),
			))
	})
	.expect_err("page 2 fails");

	assert!(matches!(error, MonochangeError::Config(_)));
	assert!(error.to_string().contains("page=2"), "{error}");
}

/// Every cut that monochange can open must be found again.
#[test]
fn cut_lookup_accepts_the_branches_that_monochange_creates() {
	for template in [
		"release/{{ cohort }}/{{ cut_id }}",
		"release/{{ cohort }}-{{version}}",
		"-release-/v{{ version }}-",
		" my release //--/@-{{cut_id}}-{{ tag }}-",
		"release/{{ major }}.{{ minor }}",
		"cuts/{{cohort}}/{{ tag }}/{{ cut_id }}",
		"release/next",
	] {
		for (version, tag) in [
			(Some("1.2.0"), "v1.2.0"),
			(Some("1.2.0-rc.1+build.5"), "@scope/api@1.2.0-rc.1+build.5"),
			(None, "api/v1.2.0"),
			(None, "nightly"),
		] {
			for cohort in ["default", "backend"] {
				let source = source_with_template(template);
				let mut manifest = sample_manifest();
				manifest.version = version.map(str::to_string);
				manifest.release_targets.truncate(1);
				for target in &mut manifest.release_targets {
					target.tag_name = tag.to_string();
				}
				let branches =
					resolve_cohort_cut_branches(&source, &manifest, &cohort_selector(cohort))
						.unwrap_or_else(|error| panic!("{template} {tag}: {error}"));
				let mut metadata = metadata(cohort, &branches.cut_id);
				metadata.cut.cut_base_branch = branches.cut_base_branch;
				metadata.cut.head_branch = branches.head_branch;

				assert_eq!(
					found_number(&source, cohort, &[cut_pull(7, &metadata)]),
					Some(7),
					"{metadata:?}"
				);
			}
		}
	}
}

#[test]
fn base_template_checks_what_the_metadata_can_prove() {
	let fits = |template: &str, base: &str| {
		fits_base_template(template, &cohort_selector("backend"), "v1.4.0", base)
	};

	// Exact for the cohort and the cut id.
	assert!(fits(COHORT_TEMPLATE, "release/backend/v1.4.0"));
	assert!(!fits(COHORT_TEMPLATE, "release/backend/v1.4.0-rc"));
	assert!(!fits(COHORT_TEMPLATE, "old/release/backend/v1.4.0"));
	assert!(!fits(COHORT_TEMPLATE, "release/backend/v1x4.0"));
	assert!(!fits(COHORT_TEMPLATE, "release/backend-api/v1.4.0"));

	// Only the form is known for the other values.
	let version = "release/{{ cohort }}-{{ version }}";
	assert!(fits(version, "release/backend-1.4.0"));
	assert!(fits(version, "release/backend-9.9.9"));
	assert!(!fits(version, "release/backend-api-1.4.0"));
	assert!(!fits(version, "release/backend-1.4.0/fix"));
	assert!(!fits(version, "release/backend-"));

	let minor = "release/{{ cohort }}/{{ major }}.{{ minor }}";
	assert!(fits(minor, "release/backend/1.4"));
	assert!(!fits(minor, "release/backend/1.x"));
	assert!(!fits(minor, "release/sdk/1.4"));

	let tag = "release/{{ cohort }}/{{ tag }}";
	assert!(fits(tag, "release/backend/api/v1.4.0"));
	assert!(!fits(tag, "release/sdk/v1.4.0"));
	assert!(!fits(tag, "release/backend/"));
}

/// Text is never a wildcard, whatever it looks like.
#[test]
fn base_template_matches_text_exactly() {
	let texts = [
		"monochangeAnyTag",
		"90071992547",
		"40991776622",
		"90071992547.40991776622.0",
		"tag",
		"1.4.0",
	];

	for text in texts {
		let fits = |template: &str, base: &str| {
			let template = template.replace("TEXT", text);
			let base = base.replace("TEXT", text);

			fits_base_template(&template, &cohort_selector("backend"), text, &base)
		};

		// Alone, as template text and as the cut id.
		for template in ["cuts/TEXT", "cuts/{{ cut_id }}"] {
			assert!(fits(template, "cuts/TEXT"), "{template} {text}");

			for base in [
				"cuts/7",
				"cuts/v7",
				"cuts/7.8.9",
				"cuts/sdk/v1",
				"cuts/TEXT0",
			] {
				assert!(!fits(template, base), "{template} {text} {base}");
			}
		}

		// Next to values that are unknown.
		for (template, value) in [
			("cuts/TEXT/{{ cut_id }}-{{ tag }}", "api/v7"),
			("cuts/TEXT/{{ cut_id }}-{{ version }}", "7.8.9"),
			("cuts/TEXT/{{ cut_id }}-{{ major }}", "7"),
			("cuts/TEXT/{{ cut_id }}-{{ minor }}", "8"),
		] {
			assert!(
				fits(template, &format!("cuts/TEXT/TEXT-{value}")),
				"{template} {text}"
			);

			for base in [
				"cuts/7/TEXT-",
				"cuts/TEXT/7-",
				"cuts/sdk/TEXT-",
				"cuts/sdk/v1/TEXT-",
			] {
				assert!(
					!fits(template, &format!("{base}{value}")),
					"{template} {text} {base}"
				);
			}
		}
	}
}

fn cut_source(cohort: &str) -> SourceConfiguration {
	let mut source = default_source(cohort);
	source.pull_requests.strategy = ReleasePullRequestStrategy::Cut;
	source
}

fn numbered_candidates(cohorts: &[&str]) -> Vec<(CohortSelector, SourceConfiguration)> {
	cohorts
		.iter()
		.map(|cohort| (cohort_selector(cohort), cut_source(cohort)))
		.collect()
}

fn numbered_request_source(server: &MockServer) -> SourceConfiguration {
	let mut source = sample_source(None);
	source.api_url = Some(server.base_url());
	source
}

fn mock_numbered_request(server: &MockServer, number: u64, response: Value) -> httpmock::Mock<'_> {
	server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/{REPOSITORY}/pulls/{number}"));
		then.status(200).json_body(response);
	})
}

fn mock_no_writes(server: &MockServer, number: u64) -> Vec<httpmock::Mock<'_>> {
	let mut mocks = vec![server.mock(|when, then| {
		when.method(GET).path(format!("/repos/{REPOSITORY}/pulls"));
		then.status(200).json_body(json!([]));
	})];

	for method in [PATCH, POST, DELETE] {
		mocks.push(server.mock(|when, then| {
			when.method(method)
				.path(format!("/repos/{REPOSITORY}/pulls/{number}"));
			then.status(200).json_body(json!({}));
		}));
	}

	mocks
}

/// Look up the numbered cut response `pull` and check that only its one GET is
/// sent, no list request is made, and nothing is written.
fn find_numbered_pull(
	number: u64,
	candidates: &[(CohortSelector, SourceConfiguration)],
	pull: &Value,
) -> MonochangeResult<ActiveCohortCutPullRequest> {
	let server = MockServer::start();
	let request = mock_numbered_request(&server, number, pull.clone());
	let no_writes = mock_no_writes(&server, number);
	let source = numbered_request_source(&server);

	let result = with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_active_cohort_cut_pull_request_by_number(
				&source, number, candidates,
			))
	});

	request.assert_calls(1);
	for mock in &no_writes {
		mock.assert_calls(0);
	}

	result
}

fn expect_numbered_diagnostic(
	number: u64,
	candidates: &[(CohortSelector, SourceConfiguration)],
	pull: &Value,
	reason: &str,
) -> MonochangeError {
	let error = find_numbered_pull(number, candidates, pull).expect_err(reason);
	assert!(matches!(error, MonochangeError::Diagnostic(_)), "{error}");
	error
}

#[test]
fn numbered_cut_lookup_reads_a_named_cohort_cut_once_without_writing() {
	let mut expected = metadata("backend", "v1.4.0");
	expected.cut.release_commit = Some("4ead".to_string());
	let pull = cut_pull(7, &expected);
	let candidates = numbered_candidates(&["default", "backend"]);

	let found = find_numbered_pull(7, &candidates, &pull)
		.unwrap_or_else(|error| panic!("find numbered cut: {error}"));

	assert_eq!(found.pull_request.number, 7);
	assert_eq!(found.pull_request.head_branch, expected.cut.head_branch);
	assert_eq!(found.pull_request.base_branch, expected.cut.cut_base_branch);
	assert_eq!(found.pull_request.title, "release 7");
	assert_eq!(
		found.pull_request.url,
		format!("https://github.com/{REPOSITORY}/pull/7")
	);
	assert_eq!(found.pull_request.head_sha.as_deref(), Some("4ead"));
	assert_eq!(found.metadata, expected);
}

#[test]
fn numbered_cut_lookup_reads_the_implicit_default_cohort_cut() {
	let expected = metadata("default", "v1.4.0");
	let pull = cut_pull(7, &expected);
	let candidates = numbered_candidates(&["default", "backend"]);

	let found = find_numbered_pull(7, &candidates, &pull)
		.unwrap_or_else(|error| panic!("find numbered cut: {error}"));

	assert_eq!(found.metadata, expected);
	assert_eq!(found.metadata.cohort, None);
	assert_eq!(found.pull_request.head_branch, "monochange/release/v1.4.0");
	assert_eq!(found.pull_request.base_branch, "release/v1.4.0");
}

#[test]
fn numbered_cut_lookup_uses_each_candidates_effective_prefix_and_template() {
	let mut default = cut_source("default");
	default.pull_requests.branch_prefix = "team/default".to_string();
	default.pull_requests.cut.branch_template = "frozen-default/{{ cut_id }}".to_string();
	let mut backend = cut_source("backend");
	backend.pull_requests.branch_prefix = "team/release".to_string();
	backend.pull_requests.cut.branch_template = "frozen/{{ cohort }}/{{ cut_id }}".to_string();
	let candidates = vec![
		(cohort_selector("default"), default),
		(cohort_selector("backend"), backend),
	];

	let mut named = metadata("backend", "v1.4.0");
	named.cut.head_branch = "team/release/backend/v1.4.0".to_string();
	named.cut.cut_base_branch = "frozen/backend/v1.4.0".to_string();
	let pull = cut_pull(7, &named);
	let found = find_numbered_pull(7, &candidates, &pull)
		.unwrap_or_else(|error| panic!("find named override: {error}"));
	assert_eq!(found.metadata, named);
	assert_eq!(
		found.pull_request.head_branch,
		"team/release/backend/v1.4.0"
	);
	assert_eq!(found.pull_request.base_branch, "frozen/backend/v1.4.0");

	let mut default_metadata = metadata("default", "v1.5.0");
	default_metadata.cut.head_branch = "team/default/v1.5.0".to_string();
	default_metadata.cut.cut_base_branch = "frozen-default/v1.5.0".to_string();
	let pull = cut_pull(8, &default_metadata);
	let found = find_numbered_pull(8, &candidates, &pull)
		.unwrap_or_else(|error| panic!("find default override: {error}"));
	assert_eq!(found.metadata, default_metadata);
	assert_eq!(found.pull_request.head_branch, "team/default/v1.5.0");
	assert_eq!(found.pull_request.base_branch, "frozen-default/v1.5.0");
}

#[test]
fn numbered_cut_lookup_rejects_invalid_arguments_before_http() {
	let server = MockServer::start();
	let request = mock_numbered_request(&server, 7, cut_pull(7, &metadata("backend", "v1.4.0")));
	let source = numbered_request_source(&server);
	let candidates = numbered_candidates(&["backend"]);
	let runtime = github_runtime().unwrap_or_else(|error| panic!("runtime: {error}"));
	let run = |source: &SourceConfiguration,
	           number: u64,
	           candidates: &[(CohortSelector, SourceConfiguration)]| {
		with_github_env(None, || {
			runtime.block_on(find_active_cohort_cut_pull_request_by_number(
				source, number, candidates,
			))
		})
	};

	let error = run(&source, 0, &candidates).expect_err("zero number");
	assert!(matches!(error, MonochangeError::Config(_)));
	assert!(error.to_string().contains("greater than 0"), "{error}");

	let error = run(&source, 7, &[]).expect_err("no candidates");
	assert!(matches!(error, MonochangeError::Config(_)));
	assert!(
		error.to_string().contains("no release cohort candidates"),
		"{error}"
	);

	let mut gitlab = source.clone();
	gitlab.provider = SourceProvider::GitLab;
	let error = run(&gitlab, 7, &candidates).expect_err("non-GitHub provider");
	assert!(matches!(error, MonochangeError::Config(_)));
	assert!(
		error.to_string().contains("requires the GitHub provider"),
		"{error}"
	);

	let mut wrong_provider = candidates.clone();
	wrong_provider[0].1.provider = SourceProvider::GitLab;
	let error = run(&source, 7, &wrong_provider).expect_err("candidate provider");
	assert!(matches!(error, MonochangeError::Config(_)));
	assert!(
		error.to_string().contains("candidate uses provider"),
		"{error}"
	);

	let mut wrong_repository = candidates;
	wrong_repository[0].1.repo = "other".to_string();
	let error = run(&source, 7, &wrong_repository).expect_err("candidate repository");
	assert!(matches!(error, MonochangeError::Config(_)));
	assert!(error.to_string().contains("candidate targets"), "{error}");

	request.assert_calls(0);
}

#[test]
fn numbered_cut_lookup_rejects_missing_pull_request() {
	let server = MockServer::start();
	let request = server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/{REPOSITORY}/pulls/7"));
		then.status(404)
			.json_body(json!({ "message": "Not Found" }));
	});
	let no_writes = mock_no_writes(&server, 7);
	let source = numbered_request_source(&server);

	let error = with_github_env(Some("token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_active_cohort_cut_pull_request_by_number(
				&source,
				7,
				&numbered_candidates(&["backend"]),
			))
	})
	.expect_err("missing pull request");

	assert!(matches!(error, MonochangeError::Diagnostic(_)));
	assert!(error.to_string().contains("was not found"), "{error}");
	request.assert_calls(1);
	for mock in &no_writes {
		mock.assert_calls(0);
	}
}

#[test]
fn numbered_cut_lookup_rejects_closed_and_forked_pull_requests() {
	let candidates = numbered_candidates(&["backend"]);

	let mut closed = cut_pull(7, &metadata("backend", "v1.4.0"));
	closed["state"] = json!("closed");
	let error = expect_numbered_diagnostic(7, &candidates, &closed, "closed");
	assert!(error.to_string().contains("not open"), "{error}");
	assert!(error.to_string().contains("closed"), "{error}");

	let mut fork = cut_pull(7, &metadata("backend", "v1.4.0"));
	fork["head"]["repo"]["full_name"] = json!("ifiokjr/fork");
	let error = expect_numbered_diagnostic(7, &candidates, &fork, "fork");
	assert!(error.to_string().contains("fork"), "{error}");

	let mut deleted_fork = cut_pull(7, &metadata("backend", "v1.4.0"));
	deleted_fork["head"]["repo"] = Value::Null;
	let error = expect_numbered_diagnostic(7, &candidates, &deleted_fork, "deleted fork");
	assert!(error.to_string().contains("fork"), "{error}");
}

#[test]
fn numbered_cut_lookup_rejects_a_wrong_number_response() {
	let mut wrong = cut_pull(7, &metadata("backend", "v1.4.0"));
	wrong["number"] = json!(8);
	let error = expect_numbered_diagnostic(
		7,
		&numbered_candidates(&["backend"]),
		&wrong,
		"wrong number",
	);

	assert!(error.to_string().contains("pull request #8"), "{error}");
	assert!(
		error.to_string().contains("requested pull request #7"),
		"{error}"
	);
}

#[test]
fn numbered_cut_lookup_rejects_malformed_and_inconsistent_metadata_without_body() {
	let candidates = numbered_candidates(&["backend"]);
	let mut malformed = cut_pull(7, &metadata("backend", "v1.4.0"));
	malformed["body"] = json!(format!(
		"SECRET-BODY\n{CUT_META_START} {{not-json}} {CUT_META_END}"
	));
	let error = expect_numbered_diagnostic(7, &candidates, &malformed, "malformed");
	assert!(
		error.to_string().contains("invalid release cut metadata"),
		"{error}"
	);
	assert!(!error.to_string().contains("SECRET-BODY"), "{error}");

	let mut inconsistent_metadata = metadata("backend", "v1.4.0");
	inconsistent_metadata.cut.base_branch = "next".to_string();
	let pull = cut_pull(7, &inconsistent_metadata);
	let error = expect_numbered_diagnostic(7, &candidates, &pull, "inconsistent");
	assert!(error.to_string().contains("source branch"), "{error}");
	assert!(error.to_string().contains("next"), "{error}");
}

#[test]
fn numbered_cut_lookup_rejects_unknown_and_rolling_cohorts() {
	let unknown = metadata("sdk", "v1.4.0");
	let body = format!(
		"SECRET-BODY\n{}",
		render_cohort_cut_metadata_comment(&unknown)
	);
	let unknown_pull = pull(
		7,
		&unknown.cut.head_branch,
		&unknown.cut.cut_base_branch,
		&body,
	);
	let error = expect_numbered_diagnostic(
		7,
		&numbered_candidates(&["default", "backend"]),
		&unknown_pull,
		"unknown cohort",
	);
	assert!(
		error.to_string().contains("not an open frozen release cut"),
		"{error}"
	);
	assert!(!error.to_string().contains("SECRET-BODY"), "{error}");

	let rolling_candidates = vec![
		(cohort_selector("backend"), cut_source("backend")),
		(cohort_selector("sdk"), default_source("sdk")),
	];
	let rolling_cut_pull = cut_pull(7, &metadata("sdk", "v1.4.0"));
	let error =
		expect_numbered_diagnostic(7, &rolling_candidates, &rolling_cut_pull, "rolling cohort");
	assert!(
		error.to_string().contains("not an open frozen release cut"),
		"{error}"
	);

	let rolling_body = render_cohort_metadata(&cohort_selector("sdk"));
	let rolling_branch_pull = pull(7, "monochange/release/sdk", "main", &rolling_body);
	let error = expect_numbered_diagnostic(
		7,
		&rolling_candidates,
		&rolling_branch_pull,
		"rolling branch",
	);
	assert!(
		error.to_string().contains("not an open frozen release cut"),
		"{error}"
	);
}

#[test]
fn numbered_cut_lookup_rejects_contradictory_branches_and_repository() {
	let mut wrong_head = cut_pull(7, &metadata("backend", "v1.4.0"));
	wrong_head["head"]["ref"] = json!("monochange/release/backend/v1.5.0");
	let error = expect_numbered_diagnostic(
		7,
		&numbered_candidates(&["backend"]),
		&wrong_head,
		"head branch mismatch",
	);
	assert!(error.to_string().contains("head branch"), "{error}");

	let mut backend = cut_source("backend");
	backend.pull_requests.cut.branch_template = "cuts/{{ cohort }}/{{ cut_id }}".to_string();
	let candidates = vec![(cohort_selector("backend"), backend)];
	let old_metadata = cut_pull(7, &metadata("backend", "v1.4.0"));
	let error = expect_numbered_diagnostic(7, &candidates, &old_metadata, "template mismatch");
	assert!(error.to_string().contains("branch_template"), "{error}");

	let mut wrong_namespace = cut_pull(7, &metadata("backend", "v1.4.0"));
	wrong_namespace["head"]["ref"] = json!("feature/unrelated");
	let error = expect_numbered_diagnostic(
		7,
		&numbered_candidates(&["backend"]),
		&wrong_namespace,
		"branch outside cut namespace",
	);
	assert!(
		error.to_string().contains("not an open frozen release cut"),
		"{error}"
	);

	let mut wrong_repository = cut_pull(7, &metadata("backend", "v1.4.0"));
	wrong_repository["base"]["repo"]["full_name"] = json!("ifiokjr/renamed");
	wrong_repository["head"]["repo"]["full_name"] = json!("ifiokjr/renamed");
	let error = expect_numbered_diagnostic(
		7,
		&numbered_candidates(&["backend"]),
		&wrong_repository,
		"wrong repository",
	);
	assert!(
		error.to_string().contains("configured repository"),
		"{error}"
	);
}

#[test]
fn numbered_cut_lookup_rejects_ambiguous_matches() {
	let backend = cut_source("backend");
	let candidates = vec![
		(cohort_selector("backend"), backend.clone()),
		(cohort_selector("backend"), backend),
	];
	let pull = cut_pull(7, &metadata("backend", "v1.4.0"));

	let error = expect_numbered_diagnostic(7, &candidates, &pull, "ambiguous");
	assert!(
		error
			.to_string()
			.contains("more than one configured frozen release cut"),
		"{error}"
	);
}

#[test]
fn numbered_cut_lookup_reports_api_failures_without_exposing_the_token() {
	let server = MockServer::start();
	let request = server.mock(|when, then| {
		when.method(GET)
			.path(format!("/repos/{REPOSITORY}/pulls/7"));
		then.status(403)
			.json_body(json!({ "message": "forbidden" }));
	});
	let no_writes = mock_no_writes(&server, 7);
	let source = numbered_request_source(&server);

	let error = with_github_env(Some("secret-token"), || {
		github_runtime()
			.unwrap_or_else(|error| panic!("runtime: {error}"))
			.block_on(find_active_cohort_cut_pull_request_by_number(
				&source,
				7,
				&numbered_candidates(&["backend"]),
			))
	})
	.expect_err("api failure");

	assert!(matches!(error, MonochangeError::Config(_)));
	let text = error.to_string();
	assert!(text.contains("status 403"), "{text}");
	assert!(text.contains("forbidden"), "{text}");
	assert!(!text.contains("secret-token"), "{text}");
	request.assert_calls(1);
	for mock in &no_writes {
		mock.assert_calls(0);
	}
}
