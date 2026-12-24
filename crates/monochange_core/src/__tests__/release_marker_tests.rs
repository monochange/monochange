use rstest::rstest;

use super::*;

fn marker(cohort: &str, pull_requests: impl IntoIterator<Item = u64>) -> ReleaseMarker {
	ReleaseMarker {
		cohort: cohort.to_string(),
		pull_requests: pull_requests.into_iter().collect(),
	}
}

#[test]
fn a_rendered_marker_is_one_hidden_line() {
	assert_eq!(
		marker("backend", [43, 12, 43]).render(),
		r#"<!-- monochange:release-meta {"cohort":"backend","pull_requests":[12,43]} -->"#
	);
}

#[rstest]
#[case::named(marker("backend", [12, 43]))]
#[case::default(marker("default", [7]))]
#[case::no_known_pull_requests(marker("sdk", []))]
#[case::at_the_limit(marker("sdk", 1..=5_000))]
fn a_marker_survives_the_release_body(#[case] expected: ReleaseMarker) {
	let body = format!("## Fixed\r\n\r\n- A bug\r\n\r\n{}\r\n", expected.render());

	assert_eq!(ReleaseMarker::parse(&body), Ok(Some(expected)));
}

#[rstest]
#[case::empty("")]
#[case::notes("## Fixed\n\n- A bug in #12")]
#[case::another_marker(r#"<!-- monochange:cohort-meta {"cohort":"backend"} -->"#)]
fn a_body_without_a_marker_has_none(#[case] body: &str) {
	assert_eq!(ReleaseMarker::parse(body), Ok(None));
}

/// Leaving the list out makes readers reject the marker. A shortened list would
/// look complete.
#[rstest]
#[case::too_many(marker("sdk", 1..=5_001))]
#[case::too_long(marker("sdk", (0..4_000).map(|offset| u64::MAX - offset)))]
fn a_list_that_does_not_fit_is_left_out(#[case] marker: ReleaseMarker) {
	let rendered = marker.render();

	assert_eq!(
		rendered,
		r#"<!-- monochange:release-meta {"cohort":"sdk"} -->"#
	);
	assert!(ReleaseMarker::parse(&rendered).is_err());
}

#[rstest]
#[case::two(
	r#"<!-- monochange:release-meta {"cohort":"sdk","pull_requests":[1]} --><!-- monochange:release-meta {"cohort":"sdk","pull_requests":[2]} -->"#,
	"the body has more than one"
)]
#[case::cut_off(
	r#"<!-- monochange:release-meta {"cohort":"sdk","pull_requests":[1"#,
	"it has no end"
)]
#[case::not_json(
	"<!-- monochange:release-meta sdk -->",
	"it needs a cohort and a list of pull request numbers"
)]
#[case::no_list(
	r#"<!-- monochange:release-meta {"cohort":"sdk"} -->"#,
	"it needs a cohort and a list of pull request numbers"
)]
#[case::no_cohort(
	r#"<!-- monochange:release-meta {"pull_requests":[1]} -->"#,
	"it needs a cohort and a list of pull request numbers"
)]
#[case::negative_number(
	r#"<!-- monochange:release-meta {"cohort":"sdk","pull_requests":[-1]} -->"#,
	"it needs a cohort and a list of pull request numbers"
)]
#[case::zero(
	r#"<!-- monochange:release-meta {"cohort":"sdk","pull_requests":[0,1]} -->"#,
	"0 is not a pull request number"
)]
#[case::reserved_cohort(
	r#"<!-- monochange:release-meta {"cohort":"all","pull_requests":[1]} -->"#,
	"its cohort id is not valid"
)]
#[case::cohort_that_is_not_an_id(
	r#"<!-- monochange:release-meta {"cohort":"../main","pull_requests":[1]} -->"#,
	"its cohort id is not valid"
)]
fn an_invalid_marker_is_an_error(#[case] body: &str, #[case] reason: &str) {
	assert_eq!(
		ReleaseMarker::parse(body).map_err(|error| error.to_string()),
		Err(format!("invalid release marker: {reason}"))
	);
}

#[test]
fn an_oversized_marker_is_an_error() {
	let numbers = (1..=5_001).collect::<Vec<u64>>();
	let too_many = format!(
		r#"{RELEASE_META_START} {{"cohort":"sdk","pull_requests":{numbers:?}}} {RELEASE_META_END}"#
	);
	let too_long = format!(
		r#"{RELEASE_META_START} {{"cohort":"sdk","pull_requests":[1]{}}} {RELEASE_META_END}"#,
		" ".repeat(MAX_JSON_BYTES)
	);

	assert_eq!(
		ReleaseMarker::parse(&too_many),
		Err(InvalidReleaseMarker("it lists too many pull requests"))
	);
	assert_eq!(
		ReleaseMarker::parse(&too_long),
		Err(InvalidReleaseMarker("it is too long"))
	);
}

#[test]
fn only_a_lone_marker_is_a_marker_body() {
	let marker = marker("sdk", [1]).render();

	assert!(is_only_release_marker(&marker));
	assert!(!is_only_release_marker(""));
	assert!(!is_only_release_marker("notes"));
	assert!(!is_only_release_marker(&format!("notes\n\n{marker}")));
	assert!(!is_only_release_marker(&format!(
		"{marker}\n\nnotes\n\n{marker}"
	)));
}
