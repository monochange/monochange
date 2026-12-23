#![allow(clippy::disallowed_methods)]

use httpmock::Method::GET;
use httpmock::MockServer;
use monochange_core::CommitMessage;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ReleaseOwnerKind;
use monochange_core::SourceChangeRequestBodyTruncation;

use super::*;

fn cohort(id: &str) -> CohortSelector {
	CohortSelector::parse(id).unwrap_or_else(|error| panic!("cohort {id}: {error}"))
}

fn source(provider: SourceProvider, max_body_chars: Option<usize>) -> SourceConfiguration {
	SourceConfiguration {
		provider,
		owner: "Acme".to_string(),
		repo: "Tools".to_string(),
		host: None,
		api_url: None,
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings {
			max_body_chars,
			..ProviderMergeRequestSettings::default()
		},
	}
}

fn change_request(body: &str) -> SourceChangeRequest {
	SourceChangeRequest {
		provider: SourceProvider::GitHub,
		repository: "Acme/Tools".to_string(),
		owner: "Acme".to_string(),
		repo: "Tools".to_string(),
		base_branch: "main".to_string(),
		head_branch: "monochange/release/release".to_string(),
		title: "chore(release): prepare release".to_string(),
		body: body.to_string(),
		labels: Vec::new(),
		auto_merge: false,
		commit_message: CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: None,
		},
		body_truncation: None,
	}
}

fn release_request(target_id: &str, draft: bool, prerelease: bool) -> SourceReleaseRequest {
	SourceReleaseRequest {
		provider: SourceProvider::GitHub,
		repository: "Acme/Tools".to_string(),
		owner: "Acme".to_string(),
		repo: "Tools".to_string(),
		target_id: target_id.to_string(),
		target_kind: ReleaseOwnerKind::Package,
		tag_name: format!("{target_id}/v1.0.0"),
		name: format!("{target_id} 1.0.0"),
		body: None,
		draft,
		prerelease,
		generate_release_notes: false,
	}
}

#[test]
fn named_cohort_branches_ignore_the_command_and_default_keeps_it() {
	let backend = cohort("backend");

	assert_eq!(
		cohort_release_branch("monochange/release", "release", &backend),
		"monochange/release/backend"
	);
	assert_eq!(
		cohort_release_branch("monochange/release/", "ship it", &backend),
		"monochange/release/backend"
	);
	assert_eq!(
		cohort_release_branch("monochange/release", "release", &CohortSelector::Default),
		release_pull_request_branch("monochange/release", "release")
	);
}

#[test]
fn cohort_metadata_round_trips_and_the_last_marker_wins() {
	let quoted = render_cohort_metadata(&cohort("backend"));
	let own = render_cohort_metadata(&CohortSelector::Default);

	assert_eq!(
		quoted,
		"<!-- monochange:cohort-meta {\"cohort\":\"backend\"} -->"
	);
	assert_eq!(
		parse_cohort_metadata(&format!("notes {quoted}\n\n{own}")),
		Some(CohortMetadata {
			cohort: "default".to_string()
		})
	);
}

#[test]
fn cohort_metadata_rejects_missing_and_malformed_markers() {
	for body in [
		"",
		"cohort: `backend`",
		"<!-- monochange:cohort-meta {\"cohort\":\"backend\"}",
		"<!-- monochange:cohort-meta backend -->",
		"<!-- monochange:cohort-meta {} -->",
	] {
		assert_eq!(parse_cohort_metadata(body), None, "body: {body}");
	}
}

#[test]
fn cohort_change_request_names_the_cohort_and_reserves_its_space() {
	let backend = cohort("backend");
	let header = "- cohort: `backend`\n";
	let marker = "\n\n<!-- monochange:cohort-meta {\"cohort\":\"backend\"} -->";
	// Custom bodies reserve the worst-case layout even when they reveal the
	// standard heading; the visible heading then adds one character fewer.
	let reserved = header.len() + 1 + marker.len();
	let request =
		build_cohort_change_request(&source(SourceProvider::GitHub, Some(500)), &backend, |s| {
			assert_eq!(s.pull_requests.max_body_chars, Some(500 - reserved));

			SourceChangeRequest {
				body_truncation: Some(SourceChangeRequestBodyTruncation {
					max_chars: 500 - reserved,
					original_chars: 900,
					dropped_entries: 2,
				}),
				..change_request("## Prepared release\n\n- command: `release`")
			}
		})
		.unwrap();

	assert_eq!(
		request.body,
		format!("## Prepared release\n\n{header}- command: `release`{marker}")
	);
	let truncation = request.body_truncation.expect("truncation is kept");
	assert_eq!(truncation.max_chars, 500);
	assert_eq!(truncation.original_chars, 900 + reserved - 1);
}

#[test]
fn prepared_cohort_change_request_keeps_an_exact_fit_body_untruncated() {
	let backend = cohort("backend");
	let header = "- cohort: `backend`\n";
	let marker = "\n\n<!-- monochange:cohort-meta {\"cohort\":\"backend\"} -->";
	let reserved = header.len() + marker.len();
	let body = format!("{PREPARED_RELEASE_HEADING}{}", "é🚀 notes\n".repeat(4));
	let rest = body.strip_prefix(PREPARED_RELEASE_HEADING).unwrap();
	let limit = body.chars().count() + reserved;
	let source = source(SourceProvider::Gitea, Some(limit));
	let request = build_prepared_cohort_change_request_with_fingerprint(
		&source,
		&backend,
		&PendingUpstreamCohorts::new(),
		None,
		|bounded| {
			assert_eq!(
				bounded.pull_requests.max_body_chars,
				Some(body.chars().count())
			);
			change_request(&body)
		},
	)
	.unwrap();

	assert_eq!(request.body_truncation, None);
	assert_eq!(request.body.chars().count(), limit);
	assert_eq!(
		request.body,
		format!("{PREPARED_RELEASE_HEADING}{header}{rest}{marker}")
	);
	assert_eq!(
		parse_cohort_metadata(&request.body),
		Some(CohortMetadata {
			cohort: "backend".to_string()
		})
	);
}

#[test]
fn cohort_change_request_reserves_the_extra_newline_for_nonstandard_bodies() {
	let backend = cohort("backend");
	let header = "- cohort: `backend`\n";
	let marker = "\n\n<!-- monochange:cohort-meta {\"cohort\":\"backend\"} -->";
	let standard_reserved = header.len() + marker.len();
	let nonstandard_reserved = standard_reserved + 1;
	let body = "é🚀 custom";
	let body_chars = body.chars().count();
	let limit = nonstandard_reserved + body_chars;
	let source = source(SourceProvider::Gitea, Some(limit));
	let request = build_cohort_change_request(&source, &backend, |bounded| {
		assert_eq!(bounded.pull_requests.max_body_chars, Some(body_chars));
		SourceChangeRequest {
			body_truncation: Some(SourceChangeRequestBodyTruncation {
				max_chars: body_chars,
				original_chars: 900,
				dropped_entries: 1,
			}),
			..change_request(body)
		}
	})
	.unwrap();

	assert_eq!(request.body, format!("{header}\n{body}{marker}"));
	assert_eq!(request.body.chars().count(), limit);
	let truncation = request.body_truncation.expect("truncation is kept");
	assert_eq!(truncation.max_chars, limit);
	assert_eq!(truncation.original_chars, 900 + nonstandard_reserved);
}

#[test]
fn prepared_cohort_change_request_preserves_original_chars_when_heading_is_lost() {
	let backend = cohort("backend");
	let header = "- cohort: `backend`\n";
	let marker = "\n\n<!-- monochange:cohort-meta {\"cohort\":\"backend\"} -->";
	let standard_reserved = header.len() + marker.len();
	let original_chars = 500;
	let first_source = source(SourceProvider::Gitea, Some(standard_reserved + 5));
	let request = build_prepared_cohort_change_request_with_fingerprint(
		&first_source,
		&backend,
		&PendingUpstreamCohorts::new(),
		None,
		|bounded| {
			let stripped = bounded.pull_requests.max_body_chars.unwrap();
			assert_eq!(stripped, 5);
			SourceChangeRequest {
				body_truncation: Some(SourceChangeRequestBodyTruncation {
					max_chars: stripped,
					original_chars,
					dropped_entries: 1,
				}),
				..change_request(
					&PREPARED_RELEASE_HEADING
						.chars()
						.take(stripped)
						.collect::<String>(),
				)
			}
		},
	)
	.unwrap();

	assert_eq!(request.body, format!("{header}{}{marker}", "## Pr"));
	assert_eq!(request.body.chars().count(), standard_reserved + 5);
	let truncation = request.body_truncation.expect("truncation is kept");
	assert_eq!(truncation.max_chars, standard_reserved + 5);
	assert_eq!(
		truncation.original_chars,
		original_chars + standard_reserved
	);
	assert_eq!(
		parse_cohort_metadata(&request.body),
		Some(CohortMetadata {
			cohort: "backend".to_string()
		})
	);

	let small_source = source(SourceProvider::Gitea, Some(standard_reserved));
	let request = build_prepared_cohort_change_request_with_fingerprint(
		&small_source,
		&backend,
		&PendingUpstreamCohorts::new(),
		None,
		|bounded| {
			let stripped = bounded.pull_requests.max_body_chars.unwrap();
			assert_eq!(stripped, 0);
			SourceChangeRequest {
				body_truncation: Some(SourceChangeRequestBodyTruncation {
					max_chars: stripped,
					original_chars,
					dropped_entries: 1,
				}),
				..change_request("")
			}
		},
	)
	.unwrap();

	assert_eq!(request.body, format!("{header}{marker}"));
	assert_eq!(request.body.chars().count(), standard_reserved);
	let truncation = request.body_truncation.expect("truncation is kept");
	assert_eq!(truncation.max_chars, standard_reserved);
	assert_eq!(
		truncation.original_chars,
		original_chars + standard_reserved
	);
}

#[test]
fn cohort_change_request_marks_bodies_without_the_standard_heading() {
	let request = build_cohort_change_request(
		&source(SourceProvider::GitHub, None),
		&CohortSelector::Default,
		|_| change_request("custom"),
	)
	.unwrap();

	assert_eq!(
		request.body,
		"- cohort: `default`\n\ncustom\n\n<!-- monochange:cohort-meta {\"cohort\":\"default\"} -->"
	);
	assert_eq!(request.body_truncation, None);
}

#[test]
fn cohort_change_request_keeps_the_marker_within_every_usable_limit() {
	let layouts = [
		format!("{PREPARED_RELEASE_HEADING}{}", "é🚀 notes\n".repeat(40)),
		"é🚀 custom ".repeat(40),
		String::new(),
	];

	for (selector, scope) in [
		(
			cohort("backend"),
			"raise `max_body_chars` under `[cohort.backend.pull_requests]` or `[source.pull_requests]`",
		),
		(
			CohortSelector::Default,
			"raise `max_body_chars` under `[source.pull_requests]`",
		),
	] {
		let smallest = format!(
			"- cohort: `{selector}`\n\n\n\n{}",
			render_cohort_metadata(&selector)
		)
		.chars()
		.count();

		for limit in [1, smallest - 1] {
			let source = source(SourceProvider::Gitea, Some(limit));
			let error = build_cohort_change_request(&source, &selector, |_| {
				panic!("an impossible limit must fail before rendering")
			})
			.unwrap_err()
			.to_string();
			assert!(
				error.contains(&format!("need {smallest} characters")),
				"{error}"
			);
			assert!(error.ends_with(scope), "{error}");
		}

		for layout in &layouts {
			for limit in smallest..smallest + 120 {
				let source = source(SourceProvider::Gitea, Some(limit));
				let request = build_cohort_change_request(&source, &selector, |bounded| {
					let inner = bounded.pull_requests.max_body_chars.unwrap_or(usize::MAX);
					change_request(&layout.chars().take(inner).collect::<String>())
				})
				.unwrap();
				let length = request.body.chars().count();

				assert!(length <= limit, "{length} > {limit}: {}", request.body);
				assert_eq!(
					parse_cohort_metadata(&request.body),
					Some(CohortMetadata {
						cohort: selector.id().to_string()
					})
				);
			}
		}

		// Truncated custom bodies fill the limit exactly.
		let source = source(SourceProvider::Gitea, Some(smallest + 7));
		let request = build_cohort_change_request(&source, &selector, |bounded| {
			assert_eq!(bounded.pull_requests.max_body_chars, Some(7));
			change_request("é🚀é🚀é🚀é")
		})
		.unwrap();
		assert_eq!(request.body.chars().count(), smallest + 7);
	}
}

#[test]
fn body_limit_caps_github_only() {
	let github_limit = SourceProvider::GitHub.default_max_body_chars();

	assert_eq!(
		body_limit(&source(SourceProvider::GitHub, Some(usize::MAX))),
		github_limit
	);
	assert_eq!(
		body_limit(&source(SourceProvider::GitHub, None)),
		github_limit
	);
	assert_eq!(
		body_limit(&source(SourceProvider::Gitea, Some(usize::MAX))),
		Some(usize::MAX)
	);
}

#[test]
fn close_request_only_accepts_its_own_repository_branches_and_cohort() {
	let backend = cohort("backend");
	let request = CohortCloseRequest::new(
		&source(SourceProvider::GitHub, None),
		"monochange/release/backend",
		&backend,
	);

	assert!(request.is_repository("acme/tools"));
	assert!(!request.is_repository("fork/tools"));
	assert!(!request.is_repository("acme/other"));
	assert!(request.matches_branches("monochange/release/backend", "main"));
	assert!(!request.matches_branches("monochange/release/sdk", "main"));
	assert!(!request.matches_branches("monochange/release/backend", "next"));
	assert!(request.manages(&render_cohort_metadata(&backend)));
	assert!(!request.manages(&render_cohort_metadata(&cohort("sdk"))));

	assert!(!request.manages("- cohort: `backend`"));
}

#[test]
fn close_outcomes_serialize_their_operation() {
	let url = Some("https://example.com/pr/7".to_string());

	assert_eq!(
		serde_json::json!([
			CohortCloseOutcome::not_found(),
			CohortCloseOutcome::unmanaged(7, url.clone()),
			CohortCloseOutcome::closed(7, url),
		]),
		serde_json::json!([
			{ "operation": "not_found", "number": null, "url": null },
			{ "operation": "unmanaged", "number": 7, "url": "https://example.com/pr/7" },
			{ "operation": "closed", "number": 7, "url": "https://example.com/pr/7" },
		])
	);
}

#[test]
fn latest_policy_marks_only_the_latest_cohorts_primary_stable_release() {
	let policy = |cohort_is_latest, primary: Option<&str>| {
		LatestReleasePolicy {
			cohort_is_latest,
			primary_owner: primary.map(ToString::to_string),
		}
	};
	let stable = release_request("api", false, false);

	assert!(policy(true, None).marks_latest(&stable));
	assert!(policy(true, Some("api")).marks_latest(&stable));
	assert!(!policy(true, Some("worker")).marks_latest(&stable));
	assert!(!policy(false, Some("api")).marks_latest(&stable));
	assert!(!policy(true, None).marks_latest(&release_request("api", true, false)));
	assert!(!policy(true, None).marks_latest(&release_request("api", false, true)));
}

#[tokio::test]
async fn json_pages_are_walked_until_a_match() {
	let server = MockServer::start();
	let first = mock_page(&server, 1, "[1,2]");
	let second = mock_page(&server, 2, "[3,4]");
	let third = mock_page(&server, 3, "[5]");

	assert_eq!(
		find_number(&server, 4)
			.await
			.unwrap_or_else(|error| panic!("pages: {error}")),
		Some(4)
	);
	first.assert();
	second.assert();
	third.assert_calls(0);
}

#[tokio::test]
async fn json_pages_stop_on_an_empty_page() {
	let server = MockServer::start();
	mock_page(&server, 1, "[1]");
	let empty = mock_page(&server, 2, "[]");

	assert_eq!(
		find_number(&server, 9)
			.await
			.unwrap_or_else(|error| panic!("pages: {error}")),
		None
	);
	empty.assert();
}

#[tokio::test]
async fn json_pages_stop_when_the_server_ignores_the_page_number() {
	let server = MockServer::start();
	let list = server.mock(|when, then| {
		when.method(GET).path("/items");
		then.status(200).body("[1,2]");
	});

	assert_eq!(
		find_number(&server, 9)
			.await
			.unwrap_or_else(|error| panic!("pages: {error}")),
		None
	);
	list.assert_calls(2);
}

#[tokio::test]
async fn json_pages_report_items_that_do_not_decode() {
	let server = MockServer::start();
	mock_page(&server, 1, "[\"one\"]");

	let error = find_number(&server, 1).await.expect_err("invalid item");
	assert!(error.to_string().contains("Test API GET"), "{error}");
}

fn mock_page<'a>(server: &'a MockServer, page: u32, body: &str) -> httpmock::Mock<'a> {
	server.mock(|when, then| {
		when.method(GET)
			.path("/items")
			.query_param("state", "open")
			.query_param("page", page.to_string());
		then.status(200).body(body);
	})
}

async fn find_number(server: &MockServer, expected: u64) -> MonochangeResult<Option<u64>> {
	let client = crate::build_http_client("Test")?;
	let url = server.url("/items?state=open");

	find_in_json_pages(&client, &HeaderMap::new(), &url, "Test", |item: &u64| {
		*item == expected
	})
	.await
}

fn fingerprint() -> CohortFingerprint {
	CohortFingerprint::new(&[0xab; 32], &[0x01; 32])
}

#[test]
fn fingerprint_markers_stay_readable_as_cohort_metadata() {
	let backend = cohort("backend");
	let marker = render_cohort_metadata_with_fingerprint(&backend, &fingerprint());

	assert_eq!(
		marker,
		format!(
			"<!-- monochange:cohort-meta {{\"cohort\":\"backend\",\"changesets\":\"v1:{}\",\"writes\":\"v1:{}\"}} -->",
			"ab".repeat(32),
			"01".repeat(32)
		)
	);
	assert_eq!(
		parse_cohort_metadata(&marker),
		Some(CohortMetadata {
			cohort: "backend".to_string()
		})
	);
	assert_eq!(
		parse_cohort_fingerprint(&marker, &backend),
		Some(fingerprint())
	);

	let changesets = format!("v1:{}", "ab".repeat(32));
	assert_eq!(fingerprint().changesets(), changesets);

	let changed = fingerprint().with_writes(&[0x02; 32]);
	assert_eq!(changed.changesets(), changesets);
	assert_eq!(changed.writes(), format!("v1:{}", "02".repeat(32)));
}

#[test]
fn only_the_last_marker_of_the_same_cohort_has_a_trusted_fingerprint() {
	let backend = cohort("backend");
	let own = render_cohort_metadata_with_fingerprint(&backend, &fingerprint());
	let quoted = render_cohort_metadata_with_fingerprint(
		&backend,
		&CohortFingerprint::new(&[0; 32], &[0; 32]),
	);
	let legacy = render_cohort_metadata(&backend);
	let parse = |body: &str| parse_cohort_fingerprint(body, &backend);

	assert_eq!(parse(&format!("{quoted}\n\n{own}")), Some(fingerprint()));
	assert_eq!(parse(&format!("{own}\n\n{legacy}")), None);
	assert_eq!(parse_cohort_fingerprint(&own, &cohort("sdk")), None);
	assert_eq!(parse(""), None);
	assert_eq!(parse("<!-- monochange:cohort-meta backend -->"), None);

	// Digests of another version or shape are never compared.
	for unsupported in [
		own.replacen("v1:", "v2:", 1),
		own.replace("v1:01", "v1:"),
		own.replace("v1:ab", "v1:AB"),
		own.replace("v1:01", "v1:0g"),
		own.replace("\"writes\"", "\"written\""),
	] {
		assert_ne!(unsupported, own);
		assert_eq!(parse(&unsupported), None, "{unsupported}");
		assert!(parse_cohort_metadata(&unsupported).is_some());
	}
}

#[test]
fn fingerprints_give_way_to_the_cohort_text_in_small_bodies() {
	let web = cohort("web");
	let smallest = reserved_body_chars(&web);
	let fingerprint = fingerprint();
	let extra = render_cohort_metadata_with_fingerprint(&web, &fingerprint).len()
		- render_cohort_metadata(&web).len();

	for upstreams in [PendingUpstreamCohorts::new(), upstreams()] {
		let listed = render_pending_upstreams(&upstreams, usize::MAX).len();

		for limit in smallest..smallest + 600 {
			let source = source(SourceProvider::Gitea, Some(limit));
			let build = |bounded: &SourceConfiguration| {
				let inner = bounded.pull_requests.max_body_chars.unwrap_or(usize::MAX);
				change_request(&"é".repeat(inner))
			};
			let request = build_cohort_change_request_with_fingerprint(
				&source,
				&web,
				&upstreams,
				Some(&fingerprint),
				build,
			)
			.unwrap();
			let plain =
				build_cohort_change_request_with_upstreams(&source, &web, &upstreams, build)
					.unwrap();
			let header = |body: &str| body.split("\n\n").next().map(ToString::to_string);

			assert_eq!(request.body.chars().count(), limit);
			assert_eq!(header(&request.body), header(&plain.body));

			let recorded = parse_cohort_fingerprint(&request.body, &web);

			if limit >= smallest + listed + extra {
				assert_eq!(recorded.as_ref(), Some(&fingerprint), "limit {limit}");
			} else if limit < smallest + extra {
				assert_eq!(request.body, plain.body, "limit {limit}");
			}
		}
	}

	let error = build_cohort_change_request_with_fingerprint(
		&source(SourceProvider::Gitea, Some(smallest - 1)),
		&web,
		&PendingUpstreamCohorts::new(),
		Some(&fingerprint),
		|_| panic!("an impossible limit must fail before rendering"),
	)
	.unwrap_err()
	.to_string();
	assert!(
		error.contains(&format!("need {smallest} characters")),
		"{error}"
	);
}

fn upstreams() -> PendingUpstreamCohorts {
	PendingUpstreamCohorts::from([
		("sdk".to_string(), BTreeSet::from(["js".to_string()])),
		(
			"backend".to_string(),
			BTreeSet::from(["worker".to_string(), "core".to_string()]),
		),
	])
}

#[test]
fn cohort_change_request_lists_pending_upstream_cohorts() {
	let request = build_cohort_change_request_with_upstreams(
		&source(SourceProvider::GitHub, None),
		&cohort("web"),
		&upstreams(),
		|_| change_request("## Prepared release\n\n- command: `release`"),
	)
	.unwrap();

	assert_eq!(
		request.body,
		"## Prepared release\n\n\
		 - cohort: `web`\n\
		 - unreleased changes in upstream cohorts (release them first if this release needs their changes):\n  \
		 - `backend`: `core`, `worker`\n  \
		 - `sdk`: `js`\n\
		 - command: `release`\n\n\
		 <!-- monochange:cohort-meta {\"cohort\":\"web\"} -->"
	);
}

#[test]
fn pending_upstream_cohorts_shrink_to_fit_every_usable_limit() {
	let web = cohort("web");
	let smallest = reserved_body_chars(&web);
	let mut renderings = Vec::new();

	for limit in smallest..smallest + 400 {
		let request = build_cohort_change_request_with_upstreams(
			&source(SourceProvider::Gitea, Some(limit)),
			&web,
			&upstreams(),
			|bounded| {
				let inner = bounded.pull_requests.max_body_chars.unwrap_or(usize::MAX);
				change_request(&"é".repeat(inner))
			},
		)
		.unwrap();

		// The inner body fills whatever the cohort text leaves over.
		assert_eq!(request.body.chars().count(), limit);
		assert_eq!(
			parse_cohort_metadata(&request.body),
			Some(CohortMetadata {
				cohort: "web".to_string()
			})
		);

		let header = request.body.split("\n\n").next().unwrap_or_default();

		if renderings.last().is_none_or(|last| last != header) {
			renderings.push(header.to_string());
		}
	}

	assert_eq!(
		renderings,
		[
			"- cohort: `web`",
			"- cohort: `web`\n- unreleased changes in upstream cohorts: 2",
			"- cohort: `web`\n- unreleased changes in upstream cohorts: `backend`, `sdk`",
			"- cohort: `web`\n- unreleased changes in upstream cohorts (release them first if this release needs their changes):\n  - `backend`: `core`, `worker`\n  - `sdk`: `js`",
		]
	);
}
