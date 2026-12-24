use std::collections::BTreeMap;

use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseManifestPlan;
use monochange_core::ReleaseManifestTarget;
use monochange_core::ReleaseOwnerKind;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::VersionFormat;

use super::*;
use crate::cohort::parse_cohort_metadata;
use crate::cohort::render_cohort_metadata;
use crate::cohort::render_cohort_metadata_with_fingerprint;

fn sample_manifest(targets: Vec<ReleaseManifestTarget>, version: Option<&str>) -> ReleaseManifest {
	ReleaseManifest {
		command: "release".to_string(),
		dry_run: false,
		version: version.map(String::from),
		group_version: version.map(String::from),
		release_targets: targets,
		released_packages: vec!["core".to_string()],
		changed_files: Vec::new(),
		changelogs: Vec::new(),
		changesets: Vec::new(),
		deleted_changesets: Vec::new(),
		package_publications: Vec::new(),
		plan: ReleaseManifestPlan {
			workspace_root: std::path::PathBuf::from("."),
			decisions: Vec::new(),
			groups: Vec::new(),
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
	}
}

fn target(id: &str, version: &str, format: VersionFormat, tag_name: &str) -> ReleaseManifestTarget {
	ReleaseManifestTarget {
		id: id.to_string(),
		kind: ReleaseOwnerKind::Group,
		version: version.to_string(),
		version_format: format,
		tag: true,
		release: true,
		tag_name: tag_name.to_string(),
		rendered_title: format!("{id} {version}"),
		rendered_changelog_title: version.to_string(),
		members: vec![id.to_string()],
		floating_tags: Vec::new(),
	}
}

fn cut_source(branch_template: &str) -> SourceConfiguration {
	let mut pull_requests = ProviderMergeRequestSettings {
		strategy: ReleasePullRequestStrategy::Cut,
		..Default::default()
	};
	pull_requests.cut.branch_template = branch_template.to_string();
	SourceConfiguration {
		provider: SourceProvider::GitHub,
		owner: "monochange".to_string(),
		repo: "monochange".to_string(),
		host: None,
		api_url: None,
		releases: ProviderReleaseSettings::default(),
		pull_requests,
	}
}

#[test]
fn resolve_cut_id_prefers_primary_tag_then_single_target_then_batch_hash() {
	let primary = sample_manifest(
		vec![target("main", "0.22.0", VersionFormat::Primary, "v0.22.0")],
		Some("0.22.0"),
	);
	assert_eq!(resolve_cut_id(&primary), "v0.22.0");

	let single_namespaced = sample_manifest(
		vec![target(
			"cli",
			"1.4.0",
			VersionFormat::Namespaced,
			"cli/v1.4.0",
		)],
		None,
	);
	assert_eq!(resolve_cut_id(&single_namespaced), "cli-v1.4.0");

	let multi = sample_manifest(
		vec![
			target("b", "2.0.0", VersionFormat::Namespaced, "b/v2.0.0"),
			target("a", "1.0.0", VersionFormat::Namespaced, "a/v1.0.0"),
		],
		None,
	);
	let multi_reordered = sample_manifest(
		vec![
			target("a", "1.0.0", VersionFormat::Namespaced, "a/v1.0.0"),
			target("b", "2.0.0", VersionFormat::Namespaced, "b/v2.0.0"),
		],
		None,
	);
	assert!(resolve_cut_id(&multi).starts_with("batch-"));
	assert_eq!(resolve_cut_id(&multi), resolve_cut_id(&multi_reordered));

	let manifest_version_fallback = sample_manifest(Vec::new(), Some("2.5.0"));
	assert_eq!(resolve_cut_id(&manifest_version_fallback), "v2.5.0");
}

#[test]
fn resolve_cut_branches_supports_versioned_and_static_templates() {
	let manifest = sample_manifest(
		vec![target("main", "0.22.0", VersionFormat::Primary, "v0.22.0")],
		Some("0.22.0"),
	);

	let versioned = resolve_cut_branches(&cut_source("release/{{ cut_id }}"), &manifest);
	assert_eq!(versioned.cut_id, "v0.22.0");
	assert_eq!(versioned.source_base_branch, "main");
	assert_eq!(versioned.cut_base_branch, "release/v0.22.0");
	assert_eq!(versioned.head_branch, "monochange/release/v0.22.0");

	let minor_line =
		resolve_cut_branches(&cut_source("release/v{{ major }}.{{ minor }}"), &manifest);
	assert_eq!(minor_line.cut_base_branch, "release/v0.22");
	assert_eq!(minor_line.head_branch, "monochange/release/v0.22.0");

	let static_cut = resolve_cut_branches(&cut_source("release/next"), &manifest);
	assert_eq!(static_cut.cut_base_branch, "release/next");
	assert_eq!(static_cut.head_branch, "monochange/release/next");
}

#[test]
fn cut_metadata_and_status_banner_round_trip_and_replace_idempotently() {
	let metadata = CutMetadata {
		cut_id: "v0.22.0".to_string(),
		base_branch: "main".to_string(),
		cut_base_branch: "release/v0.22.0".to_string(),
		head_branch: "monochange/release/v0.22.0".to_string(),
		cut_base_commit: "1111111222222233333334444444555555556666".to_string(),
		release_commit: Some("aaaaaaa1111111".to_string()),
		targets: vec!["main".to_string()],
	};
	let initial_body = upsert_cut_metadata_comment("# Release notes", &metadata);
	assert_eq!(
		parse_cut_metadata_comment(&initial_body),
		Some(metadata.clone())
	);

	let fresh_banner = render_cut_status_banner(&CutStatusBanner {
		cut_id: "v0.22.0".to_string(),
		cut_base_commit: metadata.cut_base_commit.clone(),
		base_branch: "main".to_string(),
		commits_behind: 0,
		pending_changesets: Vec::new(),
		refresh_command: "/refresh".to_string(),
	});
	let with_fresh = upsert_cut_status_banner(&initial_body, &fresh_banner);
	assert!(with_fresh.contains("up to date with `main`"));

	let stale_banner = render_cut_status_banner(&CutStatusBanner {
		cut_id: "v0.22.0".to_string(),
		cut_base_commit: metadata.cut_base_commit.clone(),
		base_branch: "main".to_string(),
		commits_behind: 12,
		pending_changesets: (0..12)
			.map(|index| format!(".changeset/change-{index}.md"))
			.collect(),
		refresh_command: "/refresh".to_string(),
	});
	let updated = upsert_cut_status_banner(&with_fresh, &stale_banner);
	assert!(updated.contains("**12 newer commits** (12 changesets)"));
	// `cut.source_commit` decides which commit that is, so the banner names none.
	assert!(updated.contains("comment `/refresh` to re-cut from `main`."));
	assert!(updated.contains("and 2 more"));
	assert_eq!(updated.matches(CUT_STATUS_START).count(), 1);
	assert_eq!(parse_cut_metadata_comment(&updated), Some(metadata));

	// Replacing cut metadata in place preserves surrounding text without duplicating markers.
	let mut refreshed_metadata = parse_cut_metadata_comment(&updated).unwrap();
	refreshed_metadata.cut_base_commit = "9999999888888877777776666666555555554444".to_string();
	let replaced_meta =
		upsert_cut_metadata_comment(&format!("{updated}\n\nTrailing note"), &refreshed_metadata);
	assert_eq!(replaced_meta.matches(CUT_META_START).count(), 1);
	assert!(replaced_meta.ends_with("Trailing note"));
	assert_eq!(
		parse_cut_metadata_comment(&replaced_meta),
		Some(refreshed_metadata.clone())
	);

	// Empty bodies get the marker/banner directly without extra blank lines.
	let metadata_only = upsert_cut_metadata_comment("   ", &refreshed_metadata);
	assert!(metadata_only.starts_with(CUT_META_START));
	assert_eq!(
		parse_cut_metadata_comment(&metadata_only),
		Some(refreshed_metadata)
	);
	let banner_only = upsert_cut_status_banner("   ", &fresh_banner);
	assert_eq!(banner_only, fresh_banner);
}

#[test]
fn render_cut_or_sync_title_expands_placeholders() {
	assert_eq!(
		render_cut_or_sync_title(
			"chore(release): sync {{ cut_id }} to {{ base }}",
			"v0.22.0",
			"main",
			Some("0.22.0")
		),
		"chore(release): sync v0.22.0 to main"
	);
}

const PREFIX: &str = "monochange/release";
const COHORT_TEMPLATE: &str = "release/{{ cohort }}/{{ cut_id }}";

fn cohort(id: &str) -> CohortSelector {
	CohortSelector::parse(id).unwrap_or_else(|error| panic!("cohort {id}: {error}"))
}

fn tagged_manifest(tag: &str) -> ReleaseManifest {
	sample_manifest(
		vec![target("main", "1.4.0", VersionFormat::Primary, tag)],
		Some("1.4.0"),
	)
}

/// Metadata of the cut that `cohort` opens from the cohort template.
fn cohort_cut_metadata(id: &str) -> CohortCutMetadata {
	let cohort = cohort(id);
	let branches = resolve_cohort_cut_branches(
		&cut_source(COHORT_TEMPLATE),
		&tagged_manifest("v1.4.0"),
		&cohort,
	)
	.unwrap();

	CohortCutMetadata {
		cut: CutMetadata {
			cut_id: branches.cut_id,
			base_branch: branches.source_base_branch,
			cut_base_branch: branches.cut_base_branch,
			head_branch: branches.head_branch,
			cut_base_commit: "1111111".to_string(),
			release_commit: None,
			targets: vec!["main".to_string()],
		},
		cohort: cohort.as_named().map(|id| CohortId::new(id).unwrap()),
	}
}

fn cut_comment(json: &str) -> String {
	format!("{CUT_META_START} {json} {CUT_META_END}")
}

/// Parse `body` for an owner in `cohorts` and return the rejection message.
fn metadata_error(body: &str, cohorts: &[CohortSelector]) -> String {
	parse_cohort_cut_metadata_comment(body, PREFIX, cohorts)
		.expect_err(body)
		.to_string()
}

#[test]
fn cohort_cut_branches_isolate_cohorts_with_the_same_cut_id() {
	let manifest = tagged_manifest("v1.4.0");
	let source = cut_source(COHORT_TEMPLATE);
	let resolve = |id| resolve_cohort_cut_branches(&source, &manifest, &cohort(id)).unwrap();

	for (id, base, head) in [
		(
			"backend",
			"release/backend/v1.4.0",
			"monochange/release/backend/v1.4.0",
		),
		(
			"backend-api",
			"release/backend-api/v1.4.0",
			"monochange/release/backend-api/v1.4.0",
		),
		(
			"default",
			"release/default/v1.4.0",
			"monochange/release/v1.4.0",
		),
	] {
		assert_eq!(
			resolve(id),
			ResolvedCutBranches {
				cut_id: "v1.4.0".to_string(),
				source_base_branch: "main".to_string(),
				cut_base_branch: base.to_string(),
				head_branch: head.to_string(),
			}
		);
	}
}

#[test]
fn named_cohort_cut_branches_respect_custom_templates_without_double_suffixes() {
	let manifest = tagged_manifest("v1.4.0");

	for (template, base) in [
		("release/{{cohort}}/{{cut_id}}", "release/backend/v1.4.0"),
		("cuts/{{ cohort }}-{{ version }}", "cuts/backend-1.4.0"),
		(
			"lines/{{  cohort  }}/{{ major }}.{{ minor }}",
			"lines/backend/1.4",
		),
		("release/{{ cohort }}", "release/backend"),
		("release/backend", "release/backend"),
		("release/{{ cut_id }}", "release/v1.4.0"),
	] {
		let mut source = cut_source(template);
		source.pull_requests.branch_prefix = format!("{PREFIX}/");
		let branches = resolve_cohort_cut_branches(&source, &manifest, &cohort("backend")).unwrap();

		assert_eq!(branches.cut_base_branch, base, "template: {template}");
		assert_eq!(
			branches.head_branch, "monochange/release/backend/v1.4.0",
			"template: {template}"
		);
	}
}

#[test]
fn default_cohort_cut_branches_match_the_unscoped_ones() {
	let manifest = tagged_manifest("v1.4.0");

	for template in [
		"release/{{ cut_id }}",
		"release/{{tag}}",
		"release/v{{ major }}.{{ minor }}",
		"release//next/",
		"next",
	] {
		let source = cut_source(template);

		assert_eq!(
			resolve_cohort_cut_branches(&source, &manifest, &CohortSelector::Default).unwrap(),
			resolve_cut_branches(&source, &manifest),
			"template: {template}"
		);
	}
}

#[test]
fn cohort_cut_branches_render_the_primary_tag_apart_from_the_cut_id() {
	let api = || target("api", "1.4.0", VersionFormat::Namespaced, "api/v1.4.0");
	let web = || target("web", "2.0.0", VersionFormat::Namespaced, "web/v2.0.0");
	let untagged = || target("core", "3.0.0", VersionFormat::Namespaced, "");
	let platform = || {
		target(
			"platform",
			"3.0.0",
			VersionFormat::Primary,
			"platform/v3.0.0",
		)
	};

	for (case, targets, cut_id, default_base, backend_base) in [
		(
			"the first of several namespaced tags without a primary",
			vec![api(), web()],
			"v3.0.0",
			"release/api/v1.4.0",
			"release/backend/api/v1.4.0",
		),
		(
			"the cut id when the first tag is empty",
			vec![untagged(), web()],
			"v3.0.0",
			"release/v3.0.0",
			"release/backend/v3.0.0",
		),
		(
			"a later primary tag before the first tag",
			vec![api(), platform()],
			"platform-v3.0.0",
			"release/platform/v3.0.0",
			"release/backend/platform/v3.0.0",
		),
	] {
		let manifest = sample_manifest(targets, Some("3.0.0"));

		for (id, template, base, head) in [
			(
				"default",
				"release/{{ tag }}",
				default_base,
				format!("monochange/release/{cut_id}"),
			),
			(
				"backend",
				"release/{{ cohort }}/{{ tag }}",
				backend_base,
				format!("monochange/release/backend/{cut_id}"),
			),
		] {
			assert_eq!(
				resolve_cohort_cut_branches(&cut_source(template), &manifest, &cohort(id)).unwrap(),
				ResolvedCutBranches {
					cut_id: cut_id.to_string(),
					source_base_branch: "main".to_string(),
					cut_base_branch: base.to_string(),
					head_branch: head,
				},
				"cohort {id} uses {case}"
			);
		}
	}
}

#[test]
fn cohort_cut_branches_reject_unusable_templates_prefixes_and_tags() {
	let resolve = |id: &str, template: &str, prefix: &str, tag: &str| {
		let mut source = cut_source(template);
		source.pull_requests.branch_prefix = prefix.to_string();

		resolve_cohort_cut_branches(&source, &tagged_manifest(tag), &cohort(id))
			.expect_err(template)
			.to_string()
	};

	for id in ["backend", "default"] {
		for template in [
			"release/{{ unknown }}",
			"release/{{ cohort }}/{{ unknown }}",
			"release/{{  cut_id  }}",
			"release/{{ cut_id",
			"release/{ cohort }/{{ cut_id }}",
		] {
			let error = resolve(id, template, PREFIX, "v1.4.0");
			assert!(error.contains("unsupported placeholder"), "{error}");
			assert!(error.contains(template), "{error}");
		}

		for (template, prefix, tag) in [
			("", PREFIX, "v1.4.0"),
			("release/a..b", PREFIX, "v1.4.0"),
			("release/next.lock", PREFIX, "v1.4.0"),
			("release/.next", PREFIX, "v1.4.0"),
			(COHORT_TEMPLATE, "", "v1.4.0"),
			("release/next", "release prs", "v1.4.0"),
			("release/next", "a/../b", "v1.4.0"),
			("release/next", "bot.lock/release", "v1.4.0"),
			// The cut id is checked even when no branch contains it.
			("release/next", PREFIX, "///"),
			("release/next", PREFIX, "v1..4"),
			("release/next", PREFIX, "v1.lock"),
			(COHORT_TEMPLATE, PREFIX, "///"),
			(COHORT_TEMPLATE, PREFIX, ".v1"),
		] {
			let error = resolve(id, template, prefix, tag);
			assert!(error.contains("not a valid Git branch name"), "{error}");
		}

		for template in ["main", "main/next", "monochange", "monochange/release"] {
			let error = resolve(id, template, PREFIX, "v1.4.0");
			assert!(error.contains("cannot both exist"), "{error}");
		}
	}

	for (id, template) in [
		("backend", COHORT_TEMPLATE),
		("backend", "release/{{ cohort }}"),
		("default", "release/{{ cut_id }}"),
		("default", "release/next"),
	] {
		let error = resolve(id, template, "release", "v1.4.0");
		assert!(error.contains("cannot both exist"), "{error}");
	}
}

#[test]
fn cohort_cut_metadata_names_only_named_owners() {
	let backend = cohort_cut_metadata("backend");
	let sdk = cohort_cut_metadata("sdk");
	let default = cohort_cut_metadata("default");
	let marker = render_cohort_cut_metadata_comment(&backend);

	assert_eq!(
		marker,
		r#"<!-- monochange:cut-meta:start {"cut_id":"v1.4.0","base_branch":"main","cut_base_branch":"release/backend/v1.4.0","head_branch":"monochange/release/backend/v1.4.0","cut_base_commit":"1111111","targets":["main"],"cohort":"backend"} monochange:cut-meta:end -->"#
	);
	assert_eq!(
		render_cohort_cut_metadata_comment(&default),
		render_cut_metadata_comment(&default.cut)
	);
	// Readers from before cohorts still get every field they know.
	assert_eq!(
		parse_cut_metadata_comment(&marker),
		Some(backend.cut.clone())
	);

	let cohorts = [cohort("default"), cohort("backend"), cohort("sdk")];

	for metadata in [backend, sdk, default] {
		let marker = render_cohort_cut_metadata_comment(&metadata);
		let owner = metadata.cohort.as_ref().map_or("default", CohortId::as_str);
		let release_marker = render_cohort_metadata(&cohort(owner));
		let with_fingerprint = render_cohort_metadata_with_fingerprint(
			&cohort(owner),
			&CohortFingerprint::new(&[1; 32], &[2; 32]),
		);

		for body in [
			marker.clone(),
			format!("# Notes\n\n{marker}\n\n{release_marker}"),
			format!("{with_fingerprint}\n\n{marker}"),
		] {
			assert_eq!(
				parse_cohort_cut_metadata_comment(&body, PREFIX, &cohorts).unwrap(),
				Some(metadata.clone())
			);
		}
	}
}

#[test]
fn cohort_cut_metadata_reads_legacy_blocks_as_the_default_cohort() {
	let default = [CohortSelector::Default];

	for head in ["monochange/release/v0.22.0", "monochange/release/next"] {
		let body = cut_comment(&format!(
			r#"{{"cut_id":"v0.22.0","base_branch":"main","cut_base_branch":"release/v0.22.0","head_branch":"{head}","cut_base_commit":"1111111"}}"#
		));
		let metadata = parse_cohort_cut_metadata_comment(&body, "monochange/release/", &default)
			.unwrap()
			.expect("legacy block");

		assert_eq!(metadata.cohort, None);
		assert_eq!(Some(metadata.cut), parse_cut_metadata_comment(&body));

		// Every owner can belong to a named cohort, which leaves no default one.
		let error = metadata_error(&body, &[cohort("backend")]);
		assert!(error.contains("cohort `default` is not an expected owner"));
	}

	for body in ["", "# Notes", "<!-- monochange:cohort-meta {} -->"] {
		assert_eq!(
			parse_cohort_cut_metadata_comment(body, PREFIX, &default).unwrap(),
			None
		);
	}
}

#[test]
fn cohort_cut_metadata_rejects_duplicate_and_incomplete_blocks() {
	let backend = render_cohort_cut_metadata_comment(&cohort_cut_metadata("backend"));
	let sdk = render_cohort_cut_metadata_comment(&cohort_cut_metadata("sdk"));
	let cohorts = [cohort("backend"), cohort("sdk")];

	for body in [
		format!("{backend}\n\n{backend}"),
		format!("{backend}\n\n{sdk}"),
		format!("{backend}\n\n{CUT_META_START}"),
		format!("{CUT_META_START}\n\n{backend}"),
		format!("{CUT_META_END}\n\n{backend}"),
		format!("{backend}\n\n{CUT_META_END}"),
		CUT_META_START.to_string(),
		CUT_META_END.to_string(),
	] {
		let error = metadata_error(&body, &cohorts);
		assert!(error.contains("exactly one complete block"), "{error}");
	}
}

#[test]
fn cohort_cut_metadata_rejects_invalid_owners_instead_of_using_the_default() {
	let json = |cohort: &str| {
		format!(
			r#"{{"cut_id":"v1.4.0","base_branch":"main","cut_base_branch":"release/v1.4.0","head_branch":"monochange/release/v1.4.0","cut_base_commit":"1111111",{cohort}}}"#
		)
	};
	let cohorts = [CohortSelector::Default, cohort("backend")];

	for (owner, reason) in [
		(r#""cohort":null"#, "null"),
		(r#""cohort":7"#, "integer"),
		(r#""cohort":"""#, "must not be empty"),
		(r#""cohort":"default""#, "reserved"),
		(r#""cohort":"release""#, "reserved"),
		(r#""cohort":"Backend""#, "must match"),
		(r#""cohort":"../backend""#, "must match"),
		(
			r#""cohort":"backend","cohort":"backend""#,
			"duplicate field `cohort`",
		),
		(r#""cut_id":"v1.4.0""#, "duplicate field `cut_id`"),
		(r#""cohort":"sdk""#, "cohort `sdk` is not an expected owner"),
	] {
		let error = metadata_error(&cut_comment(&json(owner)), &cohorts);
		assert!(error.contains(reason), "{owner}: {error}");
	}

	for body in ["{}", "not json", r#"{"cohort":"backend"}"#] {
		let error = metadata_error(&cut_comment(body), &cohorts);
		assert!(
			error.contains("invalid release cut metadata"),
			"{body}: {error}"
		);
	}
}

#[test]
fn cohort_cut_metadata_rejects_heads_and_markers_of_other_cohorts() {
	let cohorts = [CohortSelector::Default, cohort("backend"), cohort("sdk")];

	for (owner, head, cut_id) in [
		("backend", "monochange/release/sdk/v1.4.0", "v1.4.0"),
		("backend", "monochange/release/backend-api/v1.4.0", "v1.4.0"),
		("backend", "monochange/release/backend/v1.5.0", "v1.4.0"),
		("backend", "monochange/release/v1.4.0", "v1.4.0"),
		("backend", "monochange/release/backend", "v1.4.0"),
		("backend", "other/release/backend/v1.4.0", "v1.4.0"),
		("default", "monochange/release/backend/v1.4.0", "v1.4.0"),
		("default", "monochange/release-next/v1.4.0", "v1.4.0"),
		("default", "monochange/release/", "v1.4.0"),
		("default", "monochange/release/..", "v1.4.0"),
		("default", "monochange/release/a..b", "v1.4.0"),
		("default", "monochange/release/next.lock", "v1.4.0"),
		("default", "monochange/release/.next", "v1.4.0"),
		("default", "monochange/release/next line", "v1.4.0"),
		("default", "monochange/release", "v1.4.0"),
		("default", "v1.4.0", "v1.4.0"),
	] {
		let mut metadata = cohort_cut_metadata(owner);
		metadata.cut.head_branch = head.to_string();
		metadata.cut.cut_id = cut_id.to_string();

		let error = metadata_error(&render_cohort_cut_metadata_comment(&metadata), &cohorts);
		assert!(
			error.contains(&format!("head branch `{head}` does not belong")),
			"{error}"
		);
	}

	for (owner, other) in [
		("backend", "sdk"),
		("backend", "default"),
		("default", "sdk"),
	] {
		let body = format!(
			"{}\n\n{}",
			render_cohort_cut_metadata_comment(&cohort_cut_metadata(owner)),
			render_cohort_metadata(&cohort(other))
		);
		let error = metadata_error(&body, &cohorts);
		assert!(
			error.contains(&format!(
				"belongs to cohort `{owner}`, but the release cohort marker names `{other}`"
			)),
			"{error}"
		);
	}
}

#[test]
fn cohort_cut_metadata_rejects_unsafe_cut_ids_even_with_a_static_head() {
	let cohorts = [CohortSelector::Default, cohort("backend")];

	for cut_id in [
		"", "..", "v1..4", "v1.lock", ".v1", "v1.", "a/b", "v1 4", "-v1",
	] {
		for (owner, head) in [
			("default", "monochange/release/next".to_string()),
			("backend", format!("monochange/release/backend/{cut_id}")),
		] {
			let mut metadata = cohort_cut_metadata(owner);
			metadata.cut.head_branch = head;
			metadata.cut.cut_id = cut_id.to_string();

			let error = metadata_error(&render_cohort_cut_metadata_comment(&metadata), &cohorts);
			assert!(
				error.contains(&format!("cut id `{cut_id}` is not a valid")),
				"{error}"
			);
		}
	}
}

#[test]
fn cohort_cut_metadata_rejects_repeated_and_malformed_release_markers() {
	let cohorts = [CohortSelector::Default, cohort("backend"), cohort("sdk")];
	let digest = format!("v1:{}", "a".repeat(64));
	let malformed = [
		"<!-- monochange:cohort-meta".to_string(),
		r#"<!-- monochange:cohort-meta {"cohort":"backend"}"#.to_string(),
		"<!-- monochange:cohort-meta backend -->".to_string(),
		"<!-- monochange:cohort-meta {} -->".to_string(),
		r#"<!-- monochange:cohort-meta ["backend"] -->"#.to_string(),
		r#"<!-- monochange:cohort-meta {"cohort":null} -->"#.to_string(),
		r#"<!-- monochange:cohort-meta {"cohort":"sdk","cohort":"backend"} -->"#.to_string(),
		format!(
			r#"<!-- monochange:cohort-meta {{"cohort":"backend","changesets":"{digest}"}} -->"#
		),
		format!(
			r#"<!-- monochange:cohort-meta {{"cohort":"backend","changesets":"{digest}","writes":"bad"}} -->"#
		),
	];

	for owner in ["backend", "default"] {
		let cut = render_cohort_cut_metadata_comment(&cohort_cut_metadata(owner));
		let own = render_cohort_metadata(&cohort(owner));
		let other = render_cohort_metadata(&cohort("sdk"));
		let reject = |body: &str| {
			let error = metadata_error(body, &cohorts);
			assert!(
				error.contains("at most one valid release cohort marker"),
				"{body}: {error}"
			);
		};

		for markers in [
			format!("{other}\n\n{own}"),
			format!("{own}\n\n{other}"),
			format!("{own}\n\n{own}"),
		] {
			reject(&format!("{cut}\n\n{markers}"));
			reject(&format!("{markers}\n\n{cut}"));
		}

		for marker in &malformed {
			for body in [
				format!("{cut}\n\n{marker}"),
				format!("{marker}\n\n{cut}"),
				format!("{cut}\n\n{other}\n\n{marker}"),
				format!("{cut}\n\n{marker}\n\n{own}"),
			] {
				reject(&body);
			}
		}

		// Rolling pull requests still read the last marker.
		assert_eq!(
			parse_cohort_metadata(&format!("{other}\n\n{own}")).map(|marker| marker.cohort),
			Some(owner.to_string())
		);
	}
}
