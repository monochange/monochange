use std::path::Path;
use std::path::PathBuf;

use super::*;
use crate::CutBranchRetention;
use crate::CutSourceCommit;
use crate::CutTrigger;
use crate::ProviderMergeRequestSettings;
use crate::ReleaseRecord;
use crate::SyncMode;
use crate::SyncPullRequestSettings;

fn sample_base_record() -> ReleaseRecord {
	ReleaseRecord {
		schema_version: crate::RELEASE_RECORD_SCHEMA_VERSION.to_string(),
		kind: crate::RELEASE_RECORD_KIND.to_string(),
		created_at: "2026-12-21T00:00:00Z".to_string(),
		command: "release".to_string(),
		version: None,
		versions: std::collections::BTreeMap::new(),
		release_targets: Vec::new(),
		released_packages: Vec::new(),
		changed_files: Vec::new(),
		package_publications: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		changesets: Vec::new(),
		changelogs: Vec::new(),
		values: std::collections::BTreeMap::new(),
		labels: std::collections::BTreeMap::new(),
		label_inputs: crate::versioning::LabelInputs::default(),
		cut_base_commit: None,
		synced_from_commit: None,
		provider: None,
	}
}

fn sample_record(cohort: Option<&str>) -> CohortReleaseRecord {
	let mut record = CohortReleaseRecord::from(sample_base_record());
	record.cohort = cohort.map(ToString::to_string);
	record
}

fn non_default_cut_settings() -> CutPullRequestSettings {
	CutPullRequestSettings {
		branch_template: "cuts/{{ cut_id }}".to_string(),
		trigger: CutTrigger::Manual,
		source_commit: CutSourceCommit::Head,
		refresh_command: "/recut".to_string(),
		status_banner: false,
		retention: CutBranchRetention::Keep,
	}
}

fn non_default_pr_settings() -> ProviderMergeRequestSettings {
	ProviderMergeRequestSettings {
		enabled: false,
		strategy: ReleasePullRequestStrategy::Cut,
		branch_prefix: "custom/release".to_string(),
		base: "develop".to_string(),
		title: "chore(release): custom".to_string(),
		commit_subject: Some("chore(release): custom subject".to_string()),
		labels: vec!["release".to_string(), "custom".to_string()],
		auto_merge: true,
		verified_commits: true,
		body_style: ProviderPullRequestBodyStyle::Summary,
		max_body_chars: Some(8192),
		cut: non_default_cut_settings(),
		sync: SyncPullRequestSettings {
			mode: SyncMode::BookkeepingOnly,
			branch: "custom/sync".to_string(),
			title: "chore(sync): custom".to_string(),
			labels: vec!["sync".to_string()],
			auto_merge: false,
		},
	}
}

#[test]
fn validate_cohort_id_accepts_valid_identifiers() {
	for id in [
		"a",
		"0",
		"backend",
		"frontend",
		"sdk-v2",
		"mobile_app",
		"api-1_beta-2",
		"default-extra",
		"release-2",
		"all_packages",
	] {
		assert_eq!(validate_cohort_id(id), Ok(()), "expected `{id}` to pass");
	}
}

#[test]
fn validate_cohort_id_rejects_empty_reserved_and_malformed_ids() {
	let empty_err = validate_cohort_id("").unwrap_err();
	assert_eq!(empty_err, CohortIdError::Empty { id: String::new() });
	assert!(empty_err.to_string().contains("must not be empty"));

	assert!(is_reserved_cohort_id("default"));
	let default_err = validate_cohort_id("default").unwrap_err();
	assert_eq!(default_err, CohortIdError::ReservedDefault);
	let default_msg = default_err.to_string();
	assert!(default_msg.contains("default"), "{default_msg}");
	assert!(default_msg.contains("reserved"), "{default_msg}");
	assert!(
		default_msg.contains("leave packages unassigned instead of declaring `[cohort.default]`"),
		"{default_msg}"
	);

	for reserved in ["release", "all"] {
		assert!(is_reserved_cohort_id(reserved));
		let err = validate_cohort_id(reserved).unwrap_err();
		assert_eq!(
			err,
			CohortIdError::Reserved {
				id: reserved.to_string()
			}
		);
		let message = err.to_string();
		assert!(message.contains(reserved), "{message}");
		assert!(message.contains("reserved"), "{message}");
	}
	assert!(!is_reserved_cohort_id("backend"));

	for invalid in [
		"-backend",
		"_backend",
		"backend-",
		"backend_",
		"-",
		"_",
		"back--end",
		"back__end",
		"back-_end",
		"back_-end",
		"Backend",
		"BACKEND",
		"Default",
		"back end",
		"back/end",
		"back.end",
		"café",
	] {
		let err = validate_cohort_id(invalid).unwrap_err();
		assert_eq!(
			err,
			CohortIdError::InvalidFormat {
				id: invalid.to_string()
			},
			"expected `{invalid}` to fail format validation"
		);
		let message = err.to_string();
		assert!(message.contains(invalid), "{message}");
		assert!(
			message.contains("^[a-z0-9]+(?:[-_][a-z0-9]+)*$"),
			"{message}"
		);
	}
}

#[test]
fn cross_cohort_bumps_serde_and_display_cover_all_variants() {
	assert!(CrossCohortBumps::default().is_default());
	assert!(!CrossCohortBumps::Ignore.is_default());
	assert!(!CrossCohortBumps::Error.is_default());

	for (variant, expected) in [
		(CrossCohortBumps::Handoff, "handoff"),
		(CrossCohortBumps::Ignore, "ignore"),
		(CrossCohortBumps::Error, "error"),
	] {
		assert_eq!(variant.as_str(), expected);
		assert_eq!(variant.to_string(), expected);
		let serialized = serde_json::to_string(&variant).unwrap();
		assert_eq!(serialized, format!("\"{expected}\""));
		let deserialized: CrossCohortBumps = serde_json::from_str(&serialized).unwrap();
		assert_eq!(deserialized, variant);
	}

	let unknown_err = serde_json::from_str::<CrossCohortBumps>("\"warn\"").unwrap_err();
	assert!(unknown_err.to_string().contains("unknown variant"));
}

#[test]
fn cohort_definition_omits_default_fields_and_roundtrips_populated_fields() {
	let minimal = CohortDefinition {
		id: "backend".to_string(),
		members: vec!["api".to_string(), "worker".to_string()],
		latest: None,
		cross_cohort_bumps: CrossCohortBumps::default(),
		pull_requests: CohortPullRequestOverrides::default(),
	};
	assert!(minimal.pull_requests.is_empty());

	let minimal_json = serde_json::to_value(&minimal).unwrap();
	assert_eq!(
		minimal_json,
		serde_json::json!({
			"id": "backend",
			"members": ["api", "worker"],
		})
	);
	let minimal_roundtrip: CohortDefinition = serde_json::from_value(minimal_json).unwrap();
	assert_eq!(minimal_roundtrip, minimal);

	let populated = CohortDefinition {
		id: "backend".to_string(),
		members: vec!["api".to_string()],
		latest: Some(false),
		cross_cohort_bumps: CrossCohortBumps::Ignore,
		pull_requests: CohortPullRequestOverrides {
			strategy: Some(ReleasePullRequestStrategy::Cut),
			title: Some("chore(release): backend {{ cut_id }}".to_string()),
			commit_subject: Some("chore(release): backend".to_string()),
			labels: Some(vec!["release".to_string(), "backend".to_string()]),
			auto_merge: Some(true),
			verified_commits: Some(true),
			body_style: Some(ProviderPullRequestBodyStyle::Summary),
			max_body_chars: Some(4096),
			cut: Some(CohortCutPullRequestOverrides {
				branch_template: Some("release/{{ cohort }}/{{ cut_id }}".to_string()),
				trigger: Some(CutTrigger::Manual),
				source_commit: Some(CutSourceCommit::Head),
				refresh_command: Some("/recut".to_string()),
				status_banner: Some(false),
				retention: Some(CutBranchRetention::Keep),
			}),
		},
	};
	assert!(!populated.pull_requests.is_empty());

	let populated_json = serde_json::to_value(&populated).unwrap();
	assert_eq!(populated_json["latest"], false);
	assert_eq!(populated_json["cross_cohort_bumps"], "ignore");
	assert_eq!(populated_json["pull_requests"]["strategy"], "cut");
	assert_eq!(populated_json["pull_requests"]["body_style"], "summary");
	assert_eq!(populated_json["pull_requests"]["max_body_chars"], 4096);
	assert_eq!(populated_json["pull_requests"]["cut"]["trigger"], "manual");
	let populated_roundtrip: CohortDefinition = serde_json::from_value(populated_json).unwrap();
	assert_eq!(populated_roundtrip, populated);
}

#[test]
fn cohort_pull_request_overrides_preserve_single_field_inheritance_and_explicit_overrides() {
	let base = non_default_pr_settings();

	// Empty overrides (including an empty nested `cut` table) inherit every base setting.
	let empty = CohortPullRequestOverrides::default();
	assert!(empty.is_empty());
	assert_eq!(empty.apply_to(&base), base);

	let empty_cut = CohortPullRequestOverrides {
		cut: Some(CohortCutPullRequestOverrides::default()),
		..CohortPullRequestOverrides::default()
	};
	assert!(empty_cut.is_empty());
	assert!(empty_cut.cut.as_ref().unwrap().is_empty());
	assert_eq!(empty_cut.apply_to(&base), base);

	// Deserializing only `cut.branch_template` must keep all other cut keys as `None`
	// and preserve inherited `trigger = manual`, `source_commit = head`,
	// `refresh_command = /recut`, `status_banner = false`, `retention = keep`.
	let single_cut_field: CohortPullRequestOverrides = serde_json::from_value(serde_json::json!({
		"cut": {
			"branch_template": "release/{{ cohort }}/{{ cut_id }}"
		}
	}))
	.unwrap();
	assert!(!single_cut_field.is_empty());
	let cut_overrides = single_cut_field.cut.as_ref().unwrap();
	assert!(!cut_overrides.is_empty());
	assert_eq!(
		cut_overrides.branch_template.as_deref(),
		Some("release/{{ cohort }}/{{ cut_id }}")
	);
	assert_eq!(cut_overrides.trigger, None);
	assert_eq!(cut_overrides.source_commit, None);
	assert_eq!(cut_overrides.refresh_command, None);
	assert_eq!(cut_overrides.status_banner, None);
	assert_eq!(cut_overrides.retention, None);

	// Serializing back omits every unset key.
	assert_eq!(
		serde_json::to_value(&single_cut_field).unwrap(),
		serde_json::json!({
			"cut": {
				"branch_template": "release/{{ cohort }}/{{ cut_id }}"
			}
		})
	);

	let merged_single = single_cut_field.apply_to(&base);
	assert_eq!(
		merged_single.cut,
		CutPullRequestSettings {
			branch_template: "release/{{ cohort }}/{{ cut_id }}".to_string(),
			trigger: CutTrigger::Manual,
			source_commit: CutSourceCommit::Head,
			refresh_command: "/recut".to_string(),
			status_banner: false,
			retention: CutBranchRetention::Keep,
		}
	);
	assert_eq!(merged_single.strategy, ReleasePullRequestStrategy::Cut);
	assert!(merged_single.auto_merge);
	assert!(merged_single.verified_commits);
	assert_eq!(merged_single.enabled, base.enabled);
	assert_eq!(merged_single.base, base.base);
	assert_eq!(merged_single.branch_prefix, base.branch_prefix);
	assert_eq!(merged_single.sync, base.sync);

	// Explicit `false` and explicit default enum/bool values win over non-default base settings.
	let explicit_defaults: CohortPullRequestOverrides = serde_json::from_value(serde_json::json!({
		"strategy": "rolling",
		"title": "chore(release): override",
		"commit_subject": "chore(release): override subject",
		"labels": ["override"],
		"auto_merge": false,
		"verified_commits": false,
		"body_style": "full",
		"max_body_chars": 2048,
		"cut": {
			"trigger": "sticky",
			"source_commit": "latest_green",
			"refresh_command": "/refresh",
			"status_banner": true,
			"retention": "delete"
		}
	}))
	.unwrap();
	let merged_explicit = explicit_defaults.apply_to(&base);
	assert!(!merged_explicit.enabled);
	assert_eq!(merged_explicit.base, "develop");
	assert_eq!(merged_explicit.branch_prefix, "custom/release");
	assert_eq!(merged_explicit.sync, base.sync);
	assert_eq!(
		merged_explicit.strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(merged_explicit.title, "chore(release): override");
	assert_eq!(
		merged_explicit.commit_subject.as_deref(),
		Some("chore(release): override subject")
	);
	assert_eq!(merged_explicit.labels, vec!["override".to_string()]);
	assert!(!merged_explicit.auto_merge);
	assert!(!merged_explicit.verified_commits);
	assert_eq!(
		merged_explicit.body_style,
		ProviderPullRequestBodyStyle::Full
	);
	assert_eq!(merged_explicit.max_body_chars, Some(2048));
	assert_eq!(
		merged_explicit.cut,
		CutPullRequestSettings {
			branch_template: "cuts/{{ cut_id }}".to_string(),
			trigger: CutTrigger::Sticky,
			source_commit: CutSourceCommit::LatestGreen,
			refresh_command: "/refresh".to_string(),
			status_banner: true,
			retention: CutBranchRetention::Delete,
		}
	);

	// Explicit `status_banner = false` wins over `base.cut.status_banner = true`.
	let default_cut_base = CutPullRequestSettings::default();
	assert!(default_cut_base.status_banner);
	let disable_banner: CohortCutPullRequestOverrides =
		serde_json::from_value(serde_json::json!({ "status_banner": false })).unwrap();
	assert!(!disable_banner.apply_to(&default_cut_base).status_banner);
}

#[test]
fn cohort_pull_request_overrides_is_empty_detects_each_field_individually() {
	let single_field_cases = [
		CohortPullRequestOverrides {
			strategy: Some(ReleasePullRequestStrategy::Rolling),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			title: Some("t".to_string()),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			commit_subject: Some("s".to_string()),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			labels: Some(Vec::new()),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			auto_merge: Some(false),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			verified_commits: Some(false),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			body_style: Some(ProviderPullRequestBodyStyle::Full),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			max_body_chars: Some(100),
			..CohortPullRequestOverrides::default()
		},
		CohortPullRequestOverrides {
			cut: Some(CohortCutPullRequestOverrides {
				retention: Some(CutBranchRetention::Delete),
				..CohortCutPullRequestOverrides::default()
			}),
			..CohortPullRequestOverrides::default()
		},
	];

	for case in single_field_cases {
		assert!(!case.is_empty(), "expected {case:?} not to be empty");
	}
}

#[test]
fn cohort_types_reject_unknown_and_disallowed_fields() {
	let unknown_cohort_field = serde_json::from_value::<CohortDefinition>(serde_json::json!({
		"id": "backend",
		"members": ["api"],
		"unknown": true,
	}))
	.unwrap_err();
	assert!(unknown_cohort_field.to_string().contains("unknown field"));

	let invalid_policy = serde_json::from_value::<CohortDefinition>(serde_json::json!({
		"id": "backend",
		"members": ["api"],
		"cross_cohort_bumps": "propagate",
	}))
	.unwrap_err();
	assert!(invalid_policy.to_string().contains("unknown variant"));

	for forbidden_pr_key in ["enabled", "base", "branch_prefix", "sync", "auto_merg"] {
		let mut map = serde_json::Map::new();
		map.insert(forbidden_pr_key.to_string(), serde_json::json!("value"));
		let err =
			serde_json::from_value::<CohortPullRequestOverrides>(serde_json::Value::Object(map))
				.unwrap_err();
		assert!(
			err.to_string().contains("unknown field"),
			"expected `{forbidden_pr_key}` to be rejected, got: {err}"
		);
	}

	for bad_cut_key in ["branch_templat", "triggr", "unknown_cut_key"] {
		let mut cut_map = serde_json::Map::new();
		cut_map.insert(bad_cut_key.to_string(), serde_json::json!("value"));
		let err = serde_json::from_value::<CohortPullRequestOverrides>(serde_json::json!({
			"cut": serde_json::Value::Object(cut_map),
		}))
		.unwrap_err();
		assert!(
			err.to_string().contains("unknown field"),
			"expected misspelled cut key `{bad_cut_key}` to be rejected, got: {err}"
		);
	}
}

#[test]
fn cohort_selector_matches_records_and_validates_names() {
	let default_selector = CohortSelector::default();
	assert!(default_selector.is_default());
	assert_eq!(default_selector.as_named(), None);
	assert_eq!(default_selector.id(), DEFAULT_COHORT_ID);
	assert_eq!(default_selector.to_string(), "default");

	let parsed_default = CohortSelector::parse("default").unwrap();
	assert_eq!(parsed_default, CohortSelector::Default);

	let backend = CohortSelector::named("backend").unwrap();
	assert!(!backend.is_default());
	assert_eq!(backend.as_named(), Some("backend"));
	assert_eq!(backend.id(), "backend");
	assert_eq!(backend.to_string(), "backend");
	assert_eq!(CohortSelector::parse("backend").unwrap(), backend);

	assert_eq!(
		CohortSelector::named("default").unwrap_err(),
		CohortIdError::ReservedDefault
	);
	assert!(CohortSelector::parse("release").is_err());
	assert!(CohortSelector::parse("all").is_err());
	assert!(CohortSelector::parse("Bad").is_err());

	let default_record = sample_record(None);
	let backend_record = sample_record(Some("backend"));
	let frontend_record = sample_record(Some("frontend"));
	let literal_default_record = sample_record(Some("default"));

	assert!(default_selector.matches_record(&default_record));
	assert!(!default_selector.matches_record(&backend_record));
	assert!(!default_selector.matches_record(&literal_default_record));

	assert!(!backend.matches_record(&default_record));
	assert!(backend.matches_record(&backend_record));
	assert!(!backend.matches_record(&frontend_record));
}

#[test]
fn local_cache_path_helper_keys_named_cohorts_and_preserves_default_paths() {
	let root = Path::new("/workspace");
	let default = CohortSelector::Default;
	let backend = CohortSelector::named("backend").unwrap();

	for (file_name, expected_backend) in [
		(
			"release-manifest.json",
			".monochange/local/release-manifest.backend.json",
		),
		(
			"prepared-release-cache.json",
			".monochange/local/prepared-release-cache.backend.json",
		),
		(
			"release-index.jsonl",
			".monochange/local/release-index.backend.jsonl",
		),
		(
			"sync-release-report.json",
			".monochange/local/sync-release-report.backend.json",
		),
	] {
		assert_eq!(
			local_cache_relative_path(file_name, &default),
			PathBuf::from(format!(".monochange/local/{file_name}"))
		);
		assert_eq!(
			local_cache_path(root, file_name, &default),
			root.join(format!(".monochange/local/{file_name}"))
		);
		assert_eq!(
			local_cache_relative_path(file_name, &backend),
			PathBuf::from(expected_backend)
		);
		assert_eq!(
			local_cache_path(root, file_name, &backend),
			root.join(expected_backend)
		);
	}

	assert_eq!(
		local_cache_relative_path("cache", &backend),
		PathBuf::from(".monochange/local/cache.backend")
	);
	assert_eq!(
		local_cache_relative_path(".hidden", &backend),
		PathBuf::from(".monochange/local/.hidden.backend")
	);
	assert_eq!(
		local_cache_relative_path("trailing.", &backend),
		PathBuf::from(".monochange/local/trailing..backend")
	);
}

#[test]
fn cohort_id_enforces_validation_across_constructors_and_serde() {
	let from_new = CohortId::new("backend").unwrap();
	let from_string = CohortId::try_from("backend".to_string()).unwrap();
	let from_str = CohortId::try_from("backend").unwrap();
	let from_parse: CohortId = "backend".parse().unwrap();

	assert_eq!(from_new, from_string);
	assert_eq!(from_new, from_str);
	assert_eq!(from_new, from_parse);
	assert_eq!(from_new.as_str(), "backend");
	assert_eq!(from_new.as_ref(), "backend");
	assert_eq!(<CohortId as Borrow<str>>::borrow(&from_new), "backend");
	assert_eq!(from_new.to_string(), "backend");
	assert_eq!(
		CohortSelector::Named(from_new.clone()),
		CohortSelector::named("backend").unwrap()
	);

	let serialized = serde_json::to_string(&from_new).unwrap();
	assert_eq!(serialized, "\"backend\"");
	let roundtrip: CohortId = serde_json::from_str(&serialized).unwrap();
	assert_eq!(roundtrip, from_new);

	for rejected in [
		"",
		"default",
		"release",
		"all",
		"../escape",
		"foo/bar",
		"Backend",
		"-bad",
		"bad-",
	] {
		assert!(
			CohortId::new(rejected).is_err(),
			"expected CohortId::new({rejected:?}) to fail"
		);
		assert!(
			CohortId::try_from(rejected).is_err(),
			"expected CohortId::try_from({rejected:?}) to fail"
		);
		assert!(
			CohortId::try_from(rejected.to_string()).is_err(),
			"expected CohortId::try_from(String::{rejected:?}) to fail"
		);
		assert!(
			rejected.parse::<CohortId>().is_err(),
			"expected str::parse::<CohortId>({rejected:?}) to fail"
		);
		let json_input = serde_json::to_string(rejected).unwrap();
		assert!(
			serde_json::from_str::<CohortId>(&json_input).is_err(),
			"expected serde deserialization of CohortId({rejected:?}) to fail"
		);
	}
}

#[test]
fn cohort_release_record_roundtrips_json_blocks_and_v0_12_migration() {
	let base = sample_base_record();
	let default_wrapped = CohortReleaseRecord::new(base.clone());
	assert_eq!(default_wrapped.cohort, None);
	assert!(default_wrapped.handoff_changesets.is_empty());
	assert_eq!(default_wrapped.clone().into_record(), base);

	let base_json = serde_json::to_value(&base).unwrap();
	let default_json = serde_json::to_value(&default_wrapped).unwrap();
	assert_eq!(default_json, base_json);
	assert!(default_json.get("cohort").is_none());
	assert!(default_json.get("handoff_changesets").is_none());

	let parsed_default =
		parse_cohort_release_record_json(&serde_json::to_string(&default_wrapped).unwrap())
			.unwrap();
	assert_eq!(parsed_default, default_wrapped);

	let mut named = CohortReleaseRecord::from(base.clone());
	named.cohort = Some("backend".to_string());
	named.handoff_changesets = vec![".changeset/handoff-1234.md".to_string()];

	let named_json = serde_json::to_value(&named).unwrap();
	assert_eq!(named_json["cohort"], "backend");
	assert_eq!(
		named_json["handoff_changesets"],
		serde_json::json!([".changeset/handoff-1234.md"])
	);
	assert_eq!(named_json["command"], "release");

	let parsed_named =
		parse_cohort_release_record_json(&serde_json::to_string(&named).unwrap()).unwrap();
	assert_eq!(parsed_named, named);

	// Commit-block rendering and parsing preserve cohort and handoff_changesets.
	let rendered_block = render_cohort_release_record_block(&named).unwrap();
	let parsed_block = parse_cohort_release_record_block(&rendered_block).unwrap();
	assert_eq!(parsed_block, named);

	// Legacy v0.12 records migrate cleanly to the current schema version.
	let mut v0_12_value = serde_json::to_value(&base).unwrap();
	v0_12_value["schema_version"] = serde_json::json!("0.12");
	let migrated =
		parse_cohort_release_record_json(&serde_json::to_string(&v0_12_value).unwrap()).unwrap();
	assert_eq!(
		migrated.record.schema_version,
		crate::RELEASE_RECORD_SCHEMA_VERSION
	);
	assert_eq!(migrated.cohort, None);
	assert!(migrated.handoff_changesets.is_empty());

	// Legacy discovery conversion drops cohort metadata while preserving all fields.
	let cohort_discovery = CohortReleaseRecordDiscovery {
		input_ref: "HEAD".to_string(),
		resolved_commit: "abc".to_string(),
		record_commit: "abc".to_string(),
		distance: 0,
		record: named,
	};
	let legacy_from_method = cohort_discovery.clone().into_legacy();
	let legacy_from_trait = ReleaseRecordDiscovery::from(cohort_discovery);
	assert_eq!(legacy_from_method, legacy_from_trait);
	assert_eq!(legacy_from_method.record, base);
	assert_eq!(legacy_from_method.input_ref, "HEAD");
	assert_eq!(legacy_from_method.resolved_commit, "abc");
	assert_eq!(legacy_from_method.record_commit, "abc");
	assert_eq!(legacy_from_method.distance, 0);
}

#[cfg(feature = "schema")]
#[test]
fn release_record_schema_includes_flattened_base_and_cohort_properties() {
	let schema_value = crate::schema::release_record().to_value();
	let properties = schema_value
		.pointer("/properties")
		.and_then(serde_json::Value::as_object)
		.expect("release record schema must expose top-level properties");
	assert!(properties.contains_key("schema_version"));
	assert!(properties.contains_key("kind"));
	assert!(properties.contains_key("release_targets"));
	assert!(properties.contains_key("cohort"));
	assert!(properties.contains_key("handoff_changesets"));
}

#[test]
fn render_cohort_template_handles_whitespace_and_preserves_other_placeholders() {
	for (template, cohort, expected) in [
		(
			"release/{{ cohort }}/{{ cut_id }}",
			"backend",
			"release/backend/{{ cut_id }}",
		),
		(
			"release/{{cohort}}/{{ cut_id }}",
			"sdk",
			"release/sdk/{{ cut_id }}",
		),
		("{{  cohort  }}-{{ cohort }}/v1", "app", "app-app/v1"),
		("release/{{ cut_id }}", "default", "release/{{ cut_id }}"),
		("{{ cohort }}/{{ unclosed", "app", "app/{{ unclosed"),
		("release", "app", "release"),
	] {
		assert_eq!(render_cohort_template(template, cohort), expected);
	}
}

#[test]
fn release_subjects_render_the_placeholder_or_append_the_named_cohort() {
	let backend = CohortSelector::named("backend").unwrap();

	assert_eq!(
		backend.render_release_subject("chore(release): prepare release"),
		"chore(release): prepare release (backend)"
	);
	assert_eq!(
		backend.render_release_subject("chore(release): {{cohort}} release"),
		"chore(release): backend release"
	);
	assert_eq!(
		CohortSelector::Default.render_release_subject("chore(release): prepare release"),
		"chore(release): prepare release"
	);
	assert_eq!(
		CohortSelector::Default.render_release_subject("chore(release): {{ cohort }}"),
		"chore(release): default"
	);
}

#[test]
fn cohort_pull_request_settings_add_one_label_and_keep_repository_wide_values() {
	let backend = CohortSelector::named("backend").unwrap();
	let mut base = non_default_pr_settings();
	base.title = "chore(release): prepare release".to_string();
	base.commit_subject = Some("chore: {{ cohort }}".to_string());
	base.labels = vec!["release".to_string()];

	let resolved = backend.resolve_pull_request_settings(&base);
	let mut expected = base.clone();
	expected.title = "chore(release): prepare release (backend)".to_string();
	expected.commit_subject = Some("chore: backend".to_string());
	expected.labels = vec!["release".to_string(), "release:backend".to_string()];
	assert_eq!(resolved, expected);

	// An explicitly configured cohort label is not duplicated.
	base.labels = vec!["release:backend".to_string()];
	assert_eq!(
		backend.resolve_pull_request_settings(&base).labels,
		["release:backend"]
	);

	// Without a commit subject the rendered title stays the fallback.
	base.commit_subject = None;
	assert_eq!(
		backend
			.resolve_pull_request_settings(&base)
			.effective_commit_subject(),
		"chore(release): prepare release (backend)"
	);

	assert_eq!(CohortSelector::Default.release_label(), None);
	assert_eq!(
		CohortSelector::Default.resolve_pull_request_settings(&base),
		base
	);
}

#[test]
fn prerelease_state_paths_keep_the_default_file_and_separate_named_cohorts() {
	let root = Path::new("/workspace");
	let backend = CohortSelector::named("backend").unwrap();
	let sdk = CohortSelector::parse("sdk_v2").unwrap();

	assert_eq!(
		prerelease_state_relative_path(&CohortSelector::Default),
		Path::new(".monochange/prerelease-state.json")
	);
	assert_eq!(
		prerelease_state_path(root, &backend),
		root.join(".monochange/prerelease-state/backend.json")
	);
	assert_eq!(
		prerelease_state_path(root, &sdk),
		root.join(".monochange/prerelease-state/sdk_v2.json")
	);

	// Only validated ids can select a file, so no id escapes the directory.
	for invalid in ["../prerelease-state", "a/b", "Backend", "release", ""] {
		assert!(CohortSelector::parse(invalid).is_err(), "{invalid}");
	}
}
