use std::path::PathBuf;

use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseNotesSource;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ReleaseRecord;
use monochange_core::SourceProvider;
use monochange_core::cohort::CohortId;
use monochange_test_helpers::fs::fixture_path_from;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;

use super::*;
use crate::release_artifacts::build_release_manifest_from_record;

fn load(name: &str) -> LoadedWorkspaceConfiguration {
	let root: PathBuf = fixture_path_from(env!("CARGO_MANIFEST_DIR"), &format!("cohorts/{name}"));

	load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("load {name}: {error}"))
}

fn source(provider: SourceProvider, releases: ProviderReleaseSettings) -> SourceConfiguration {
	SourceConfiguration {
		provider,
		owner: "acme".to_string(),
		repo: "app".to_string(),
		host: None,
		api_url: None,
		releases,
		pull_requests: ProviderMergeRequestSettings::default(),
	}
}

fn github() -> SourceConfiguration {
	source(SourceProvider::GitHub, ProviderReleaseSettings::default())
}

fn backend() -> CohortSelector {
	CohortSelector::Named(CohortId::new("backend").unwrap_or_else(|error| panic!("id: {error}")))
}

/// One released owner, as `(id, provider release, members)`.
fn target((id, release, members): (&str, bool, &[&str])) -> Value {
	json!({
		"id": id,
		"kind": if members.is_empty() { "package" } else { "group" },
		"version": "1.1.0",
		"version_format": "namespaced",
		"tag": true,
		"release": release,
		"tag_name": format!("{id}/v1.1.0"),
		"members": members,
	})
}

/// One changeset for `targets`, opened by pull request `introduced`.
fn changeset(targets: &[&str], introduced: &Value) -> Value {
	let targets = targets
		.iter()
		.map(|id| json!({ "id": id, "kind": "package", "origin": "direct-change" }))
		.collect::<Vec<_>>();

	json!({
		"path": ".changeset/change.md",
		"targets": targets,
		"context": { "provider": "github", "introduced": { "review_request": introduced } },
	})
}

fn pull(number: u64) -> Value {
	json!({
		"provider": "github",
		"kind": "pull_request",
		"id": format!("#{number}"),
		"url": format!("https://github.com/Acme/app/pull/{number}"),
	})
}

fn manifest(targets: &[(&str, bool, &[&str])], changesets: &[Value]) -> ReleaseManifest {
	let targets = targets.iter().copied().map(target).collect::<Vec<_>>();
	let record = json!({
		"schema_version": "0.13",
		"kind": "monochange.releaseRecord",
		"created_at": "2026-09-10T10:00:00Z",
		"command": "release-pr",
		"release_targets": targets,
		"released_packages": [],
		"changed_files": [],
		"changesets": changesets,
	});
	let record = serde_json::from_value::<ReleaseRecord>(record)
		.unwrap_or_else(|error| panic!("record: {error}"));

	build_release_manifest_from_record(&record)
}

fn requests(source: &SourceConfiguration, manifest: &ReleaseManifest) -> Vec<SourceReleaseRequest> {
	build_cohort_release_requests(
		&load("valid-rolling-and-groups"),
		&backend(),
		source,
		manifest,
	)
}

/// The pull requests each release names, by target id.
fn listed(manifest: &ReleaseManifest) -> Vec<(String, Vec<u64>)> {
	requests(&github(), manifest)
		.into_iter()
		.map(|request| {
			let body = request.body.unwrap_or_default();
			let marker = ReleaseMarker::parse(&body)
				.unwrap_or_else(|error| panic!("{error}"))
				.unwrap_or_else(|| panic!("no marker: {body}"));
			assert_eq!(marker.cohort, "backend");

			(
				request.target_id,
				marker.pull_requests.into_iter().collect(),
			)
		})
		.collect()
}

fn expected(releases: &[(&str, &[u64])]) -> Vec<(String, Vec<u64>)> {
	releases
		.iter()
		.map(|(id, numbers)| ((*id).to_string(), numbers.to_vec()))
		.collect()
}

#[rstest]
#[case::github_without_cohorts("valid-no-cohorts", SourceProvider::GitHub)]
#[case::another_provider("valid-rolling-and-groups", SourceProvider::GitLab)]
fn other_releases_stay_unchanged(#[case] workspace: &str, #[case] provider: SourceProvider) {
	let source = source(provider, ProviderReleaseSettings::default());
	let manifest = manifest(&[("api", true, &[])], &[changeset(&["api"], &pull(12))]);

	assert_eq!(
		build_cohort_release_requests(
			&load(workspace),
			&CohortSelector::Default,
			&source,
			&manifest
		),
		build_source_release_requests(&source, &manifest)
	);
}

#[test]
fn the_marker_follows_the_release_notes() {
	let manifest = manifest(&[("api", true, &[])], &[changeset(&["api"], &pull(12))]);
	let notes = build_source_release_requests(&github(), &manifest)[0]
		.body
		.clone()
		.unwrap_or_default();

	assert!(!notes.is_empty());
	assert_eq!(
		requests(&github(), &manifest)[0].body,
		Some(format!(
			"{}\n\n<!-- monochange:release-meta {{\"cohort\":\"backend\",\"pull_requests\":[12]}} -->",
			notes.trim_end()
		))
	);
}

#[test]
fn each_release_names_only_the_pull_requests_of_its_own_changesets() {
	let manifest = manifest(
		&[("api", true, &[]), ("services", true, &["worker", "queue"])],
		&[
			changeset(&["api"], &pull(12)),
			changeset(&["worker"], &pull(13)),
			changeset(&["services"], &pull(14)),
			changeset(&["api", "queue"], &pull(15)),
		],
	);

	assert_eq!(
		listed(&manifest),
		expected(&[("api", &[12, 15]), ("services", &[13, 14, 15])])
	);
}

#[test]
fn changesets_of_owners_without_a_provider_release_are_on_every_release() {
	let manifest = manifest(
		&[
			("api", true, &[]),
			("worker", true, &[]),
			("internal", false, &[]),
		],
		&[
			changeset(&["internal"], &pull(12)),
			changeset(&["internal", "worker"], &pull(13)),
		],
	);

	assert_eq!(
		listed(&manifest),
		expected(&[("api", &[12]), ("worker", &[12, 13])])
	);
}

/// A pending prerelease keeps its changesets in the plan of every release.
#[test]
fn changesets_of_owners_that_were_not_released_are_on_no_release() {
	let manifest = manifest(
		&[("api", true, &[])],
		&[changeset(&["worker"], &pull(12)), changeset(&[], &pull(13))],
	);

	assert_eq!(listed(&manifest), expected(&[("api", &[])]));
}

#[test]
fn the_pull_request_that_last_edited_a_changeset_counts_too() {
	let mut edited = changeset(&["api"], &pull(12));
	edited["context"]["last_updated"] = json!({ "review_request": pull(14) });
	let manifest = manifest(&[("api", true, &[])], &[edited]);

	assert_eq!(listed(&manifest), expected(&[("api", &[12, 14])]));
}

#[rstest]
#[case::no_context(json!({ "path": "a.md", "targets": [{ "id": "api", "kind": "package", "origin": "direct-change" }] }))]
#[case::commit_without_a_pull_request(changeset(&["api"], &Value::Null))]
#[case::merge_request(changeset(&["api"], &json!({ "provider": "github", "kind": "merge_request", "id": "#12" })))]
#[case::no_number(changeset(&["api"], &json!({ "provider": "github", "kind": "pull_request", "id": "!12" })))]
#[case::zero(changeset(&["api"], &json!({ "provider": "github", "kind": "pull_request", "id": "#0" })))]
#[case::another_repository(changeset(&["api"], &json!({
	"provider": "github",
	"kind": "pull_request",
	"id": "#12",
	"url": "https://github.com/upstream/app/pull/12",
})))]
fn a_release_without_known_pull_requests_has_an_empty_list(#[case] changeset: Value) {
	let manifest = manifest(&[("api", true, &[])], &[changeset]);

	assert_eq!(listed(&manifest), expected(&[("api", &[])]));
}

#[test]
fn a_pull_request_without_a_url_belongs_to_the_repository() {
	let review_request = json!({ "provider": "github", "kind": "pull_request", "id": "#12" });
	let manifest = manifest(
		&[("api", true, &[])],
		&[changeset(&["api"], &review_request)],
	);

	assert_eq!(listed(&manifest), expected(&[("api", &[12])]));
}

/// GitHub puts a given body in front of the notes it generates.
#[test]
fn notes_written_by_github_get_a_body_with_only_the_marker() {
	let source = source(
		SourceProvider::GitHub,
		ProviderReleaseSettings {
			source: ProviderReleaseNotesSource::GitHubGenerated,
			generate_notes: true,
			..ProviderReleaseSettings::default()
		},
	);
	let manifest = manifest(&[("api", true, &[])], &[changeset(&["api"], &pull(12))]);

	assert_eq!(
		requests(&source, &manifest)[0].body.as_deref(),
		Some(r#"<!-- monochange:release-meta {"cohort":"backend","pull_requests":[12]} -->"#)
	);
}

/// `max_body_chars` covers the notes and the marker. Only the notes shrink.
#[rstest]
#[case::github_limit(None, 125_000)]
#[case::configured_limit(Some(400), 400)]
#[case::above_the_github_limit(Some(1_000_000), 125_000)]
fn long_notes_leave_room_for_the_marker(#[case] configured: Option<usize>, #[case] limit: usize) {
	let source = source(
		SourceProvider::GitHub,
		ProviderReleaseSettings {
			max_body_chars: configured,
			..ProviderReleaseSettings::default()
		},
	);
	let mut manifest = manifest(&[("api", true, &[])], &[changeset(&["api"], &pull(12))]);
	let entries = "- a fixed bug with a long description\n".repeat(4_000);
	manifest.changelogs = vec![
		serde_json::from_value(json!({
			"owner_id": "api",
			"owner_kind": "package",
			"path": "changelog.md",
			"format": "monochange",
			"notes": {
				"title": "1.1.0",
				"summary": [],
				"sections": [{ "title": "Fixed", "entries": ["a fixed bug"] }],
			},
			"rendered": format!("## 1.1.0\n\n### Fixed\n\n{entries}"),
		}))
		.unwrap_or_else(|error| panic!("changelog: {error}")),
	];
	let body = requests(&source, &manifest)
		.remove(0)
		.body
		.unwrap_or_default();

	assert!(body.chars().count() <= limit, "{}", body.chars().count());
	assert!(body.contains("view the changelog"), "{body}");
	assert_eq!(
		ReleaseMarker::parse(&body).map(|marker| marker.map(|marker| marker.pull_requests)),
		Ok(Some([12].into()))
	);
}

#[test]
fn a_limit_smaller_than_the_marker_leaves_only_the_marker() {
	let source = source(
		SourceProvider::GitHub,
		ProviderReleaseSettings {
			max_body_chars: Some(10),
			..ProviderReleaseSettings::default()
		},
	);
	let manifest = manifest(&[("api", true, &[])], &[changeset(&["api"], &pull(12))]);

	assert_eq!(
		requests(&source, &manifest)[0].body.as_deref(),
		Some(r#"<!-- monochange:release-meta {"cohort":"backend","pull_requests":[12]} -->"#)
	);
}
