use std::path::PathBuf;

use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::SourceProvider;
use monochange_core::cohort::CrossCohortBumps;
use monochange_test_helpers::fs::fixture_path_from;

use super::*;

fn cohort_fixture(name: &str) -> PathBuf {
	fixture_path_from(env!("CARGO_MANIFEST_DIR"), &format!("cohorts/{name}"))
}

fn cuts_root() -> PathBuf {
	fixture_path_from(env!("CARGO_MANIFEST_DIR"), "cohorts-cuts/workspace")
}

fn load_cuts() -> LoadedWorkspaceConfiguration {
	load_workspace_configuration_with_cohorts(&cuts_root())
		.unwrap_or_else(|error| panic!("load cohorts-cuts: {error}"))
}

#[allow(clippy::disallowed_methods)]
#[tokio::test(flavor = "multi_thread")]
async fn build_cohort_list_report_maps_members_pending_changesets_branches_and_latest() {
	let root = cohort_fixture("valid-rolling-and-groups");
	let loaded = load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let report = build_cohort_list_report(&root, &loaded)
		.await
		.unwrap_or_else(|error| panic!("build cohort list report: {error}"));

	assert_eq!(report.cohorts.len(), 3);

	assert_eq!(report.cohorts[0].id, "default");
	assert_eq!(report.cohorts[0].members, vec!["docs"]);
	assert_eq!(report.cohorts[0].pending_changesets.count, 1);
	assert_eq!(
		report.cohorts[0].pending_changesets.paths,
		vec![".changeset/docs-change.md"]
	);
	assert_eq!(
		report.cohorts[0].release_branch,
		"monochange/release/release"
	);
	assert_eq!(
		report.cohorts[0].strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(
		report.cohorts[0].cross_cohort_bumps,
		CrossCohortBumps::Handoff
	);
	assert!(!report.cohorts[0].latest);

	assert_eq!(report.cohorts[1].id, "backend");
	assert_eq!(report.cohorts[1].members, vec!["api", "worker"]);
	assert_eq!(report.cohorts[1].pending_changesets.count, 1);
	assert_eq!(
		report.cohorts[1].pending_changesets.paths,
		vec![".changeset/api-change.md"]
	);
	assert_eq!(
		report.cohorts[1].release_branch,
		"monochange/release/backend"
	);
	assert_eq!(
		report.cohorts[1].cross_cohort_bumps,
		CrossCohortBumps::Handoff
	);
	assert!(!report.cohorts[1].latest);

	assert_eq!(report.cohorts[2].id, "sdk");
	assert_eq!(report.cohorts[2].members, vec!["sdk"]);
	assert_eq!(report.cohorts[2].pending_changesets.count, 1);
	assert_eq!(
		report.cohorts[2].pending_changesets.paths,
		vec![".changeset/sdk-change.md"]
	);
	assert_eq!(report.cohorts[2].release_branch, "monochange/release/sdk");
	assert_eq!(
		report.cohorts[2].cross_cohort_bumps,
		CrossCohortBumps::Error
	);
	assert!(report.cohorts[2].latest);

	let rendered_json = render_cohort_list(&report, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("render json: {error}"));
	let parsed: serde_json::Value =
		serde_json::from_str(&rendered_json).unwrap_or_else(|error| panic!("parse json: {error}"));
	assert_eq!(parsed["cohorts"][2]["id"], "sdk");
	assert_eq!(parsed["cohorts"][2]["latest"], true);
	assert_eq!(parsed["cohorts"][2]["cross_cohort_bumps"], "error");
	assert_eq!(parsed["cohorts"][0]["cross_cohort_bumps"], "handoff");
	assert_eq!(parsed["cohorts"][2]["pending_changesets"]["count"], 1);

	let rendered_min = render_cohort_list(&report, OutputFormat::JsonMin)
		.unwrap_or_else(|error| panic!("render json-min: {error}"));
	assert!(!rendered_min.contains('\n'));

	let rendered_text = render_cohort_list(&report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render text: {error}"));
	assert!(rendered_text.contains("Release cohorts"));
	assert!(rendered_text.contains("backend"));
	assert!(rendered_text.contains(".changeset/sdk-change.md"));
}

#[allow(clippy::disallowed_methods)]
#[tokio::test(flavor = "multi_thread")]
async fn build_cohort_list_report_handles_empty_changesets_and_cut_cohorts() {
	let root = cohort_fixture("valid-all-assigned");
	let loaded = load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("load valid-all-assigned: {error}"));
	let report = build_cohort_list_report(&root, &loaded)
		.await
		.unwrap_or_else(|error| panic!("build cohort list report: {error}"));

	assert_eq!(report.cohorts.len(), 2);
	assert_eq!(report.cohorts[0].pending_changesets.count, 0);
	assert!(report.cohorts[0].pending_changesets.paths.is_empty());

	let rendered_text = render_cohort_list(&report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render text: {error}"));
	assert!(!rendered_text.contains("Pending changesets"));

	let cut_root = cohort_fixture("valid-cut-overrides");
	let cut_loaded = load_workspace_configuration_with_cohorts(&cut_root)
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));
	let cut_report = build_cohort_list_report(&cut_root, &cut_loaded)
		.await
		.unwrap_or_else(|error| panic!("build cut cohort list report: {error}"));

	assert_eq!(cut_report.cohorts.len(), 3);
	assert_eq!(
		cut_report.cohorts[1].release_branch,
		"release/runtime/{{ cut_id }}"
	);
	assert_eq!(
		cut_report.cohorts[1].strategy,
		ReleasePullRequestStrategy::Cut
	);
	assert_eq!(
		cut_report.cohorts[2].release_branch,
		"release/sdk/{{ cut_id }}"
	);
	assert!(cut_report.cohorts[2].latest);

	let cut_text = render_cohort_list(&cut_report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render cut text: {error}"));
	assert!(cut_text.contains("cut"));
	assert!(cut_text.contains("release/runtime/{{ cut_id }}"));

	let empty_members_report = CohortListReport {
		cohorts: vec![CohortListEntry {
			id: "default".to_string(),
			members: Vec::new(),
			pending_changesets: CohortPendingChangesets {
				count: 0,
				paths: Vec::new(),
			},
			release_branch: "monochange/release/release".to_string(),
			strategy: ReleasePullRequestStrategy::Rolling,
			cross_cohort_bumps: CrossCohortBumps::Handoff,
			latest: true,
		}],
	};
	let empty_members_text = render_cohort_list(&empty_members_report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("render empty members text: {error}"));
	assert!(empty_members_text.contains("(none)"));
}

#[test]
fn interim_guards_allow_rolling_cohorts_and_block_cut_cohorts() {
	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	assert!(collect_cohort_interim_guard_errors(&legacy_root, &legacy.configuration).is_empty());
	assert!(legacy.validate_interim_guards().is_ok());

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rolling = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	assert!(
		collect_cohort_interim_guard_errors(&rolling_root, &rolling.configuration).is_empty(),
		"L4 enables rolling cohort planning"
	);
	assert!(rolling.validate_interim_guards().is_ok());

	let cut_root = cohort_fixture("valid-cut-overrides");
	let cut = load_workspace_configuration_with_cohorts(&cut_root)
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));
	let cut_errors = collect_cohort_interim_guard_errors(&cut_root, &cut.configuration);
	assert_eq!(cut_errors.len(), 1);
	let cut_err = cut
		.validate_interim_guards()
		.expect_err("cut cohorts must remain blocked until L9");
	assert!(cut_err.render().contains("strategy = \"cut\""));
}

#[test]
fn resolve_requested_cohort_validates_selectors_defaults_and_all_mode() {
	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root).unwrap();
	assert_eq!(
		resolve_requested_cohort(&legacy, None, false, true).unwrap(),
		RequestedCohort::Single(CohortSelector::Default)
	);
	assert_eq!(
		resolve_requested_cohort(&legacy, Some("default"), false, false).unwrap(),
		RequestedCohort::Single(CohortSelector::Default)
	);
	assert_eq!(
		resolve_requested_cohort(&legacy, Some("   "), true, true).unwrap(),
		RequestedCohort::Single(CohortSelector::Default)
	);
	let legacy_err = resolve_requested_cohort(&legacy, Some("backend"), true, true)
		.expect_err("unknown cohort without config must fail");
	assert!(
		legacy_err
			.to_string()
			.contains("does not declare any release cohorts")
	);

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rolling = load_workspace_configuration_with_cohorts(&rolling_root).unwrap();
	let missing = resolve_requested_cohort(&rolling, None, true, true)
		.expect_err("missing --cohort when cohorts configured must fail");
	assert!(missing.to_string().contains("default, backend, sdk"));
	assert!(missing.to_string().contains("`all` with `--dry-run`"));

	let missing_consumer = resolve_requested_cohort(&rolling, None, true, false)
		.expect_err("missing --cohort on consumer step must fail without mentioning all");
	assert!(
		missing_consumer
			.to_string()
			.contains("default, backend, sdk")
	);
	assert!(!missing_consumer.to_string().contains("`all`"));

	assert_eq!(
		resolve_requested_cohort(&rolling, Some("default"), false, true).unwrap(),
		RequestedCohort::Single(CohortSelector::Default)
	);
	assert_eq!(
		resolve_requested_cohort(&rolling, Some("backend"), false, true).unwrap(),
		RequestedCohort::Single(CohortSelector::named("backend").unwrap())
	);
	assert_eq!(
		resolve_requested_cohort(&rolling, Some("all"), true, true).unwrap(),
		RequestedCohort::All
	);

	let all_non_dry = resolve_requested_cohort(&rolling, Some("all"), false, true)
		.expect_err("--cohort all without --dry-run must fail");
	assert!(all_non_dry.to_string().contains("requires `--dry-run`"));

	let all_disallowed = resolve_requested_cohort(&rolling, Some("all"), true, false)
		.expect_err("--cohort all on consumer step must fail");
	assert!(
		all_disallowed
			.to_string()
			.contains("only supported for read-only dry-run")
	);

	let unknown = resolve_requested_cohort(&rolling, Some("nope"), true, true)
		.expect_err("unknown cohort must fail with valid alternatives");
	assert!(
		unknown
			.to_string()
			.contains("unknown release cohort `nope`")
	);
	assert!(unknown.to_string().contains("default, backend, sdk"));

	// Explicit `default` remains selectable even when all owners are assigned to named cohorts.
	let all_assigned_root = cohort_fixture("valid-all-assigned");
	let all_assigned = load_workspace_configuration_with_cohorts(&all_assigned_root).unwrap();
	assert_eq!(
		resolve_requested_cohort(&all_assigned, Some("default"), true, true).unwrap(),
		RequestedCohort::Single(CohortSelector::Default)
	);
}

fn load(name: &str) -> LoadedWorkspaceConfiguration {
	load_workspace_configuration_with_cohorts(&cohort_fixture(name)).unwrap()
}

fn named(id: &str) -> CohortSelector {
	CohortSelector::parse(id).unwrap()
}

#[test]
fn effective_source_applies_cohort_settings_only_when_cohorts_exist() {
	let mut legacy = load("valid-no-cohorts");
	legacy.configuration.source = Some(github_source());
	assert_eq!(
		effective_source(&legacy, &CohortSelector::Default),
		legacy.configuration.source
	);

	let mut rolling = load("valid-rolling-and-groups");
	rolling.configuration.source = None;
	assert_eq!(effective_source(&rolling, &CohortSelector::Default), None);

	rolling.configuration.source = Some(github_source());
	let default = effective_source(&rolling, &CohortSelector::Default).unwrap();
	assert_eq!(Some(default), rolling.configuration.source);

	let id = String::from(rolling.cohorts[0].id.as_str());
	rolling.cohorts[0].pull_requests.title = Some("ship {{ cohort }}".to_string());
	rolling.cohorts[0].pull_requests.commit_subject = Some("release".to_string());
	rolling.cohorts[0].pull_requests.labels = Some(vec!["custom".to_string()]);
	let source = effective_source(&rolling, &named(&id)).unwrap();
	assert_eq!(source.pull_requests.title, format!("ship {id}"));
	assert_eq!(
		source.pull_requests.commit_subject,
		Some(format!("release ({id})"))
	);
	assert_eq!(
		source.pull_requests.labels,
		vec!["custom".to_string(), format!("release:{id}")]
	);
}

#[test]
fn effective_source_cuts_on_the_branches_that_cohorts_list_reports() {
	let templates = |fixture: &str| {
		let loaded = load(fixture);

		loaded
			.resolved_cohorts
			.iter()
			.filter(|resolved| resolved.pull_requests.strategy.is_cut())
			.map(|resolved| {
				let source = effective_source(&loaded, &named(&resolved.id)).unwrap();
				let template = source.pull_requests.cut.branch_template;

				assert_eq!(
					monochange_core::cohort::render_cohort_template(&template, &resolved.id),
					resolved.release_branch
				);
				(resolved.id.clone(), template)
			})
			.collect::<Vec<_>>()
	};
	let entry = |id: &str, template: &str| (id.to_string(), template.to_string());
	let scoped = "release/{{ cohort }}/{{ cut_id }}";

	assert_eq!(
		templates("valid-cut-default-templates"),
		["default", "backend", "frontend"].map(|id| entry(id, scoped))
	);
	assert_eq!(
		templates("valid-cut-overrides"),
		["runtime", "sdk"].map(|id| entry(id, scoped))
	);
	assert_eq!(
		templates("valid-single-cut-and-rolling"),
		[entry("default", "release/{{ cut_id }}")]
	);
}

#[test]
fn effective_source_leaves_rolling_and_legacy_cut_templates_alone() {
	let rolling = load("valid-single-cut-and-rolling");
	let source = effective_source(&rolling, &named("app")).unwrap();
	assert_eq!(
		source.pull_requests.strategy,
		ReleasePullRequestStrategy::Rolling
	);
	assert_eq!(
		source.pull_requests.cut,
		rolling.configuration.source.unwrap().pull_requests.cut
	);

	let mut legacy = load("valid-no-cohorts");
	let mut source = github_source();
	source.pull_requests.strategy = ReleasePullRequestStrategy::Cut;
	source.pull_requests.cut.branch_template = "legacy/{{ cut_id }}".to_string();
	legacy.configuration.source = Some(source.clone());
	assert_eq!(
		effective_source(&legacy, &CohortSelector::Default),
		Some(source)
	);
}

#[test]
fn verify_release_branch_rejects_disabled_and_colliding_requests() {
	let legacy = load("valid-no-cohorts");
	let rolling = load("valid-rolling-and-groups");
	let id = String::from(rolling.cohorts[0].id.as_str());
	let source = github_source();
	let mut disabled = github_source();
	disabled.pull_requests.enabled = false;
	let default = CohortSelector::Default;

	assert!(verify_release_branch(&legacy, &disabled, &default, &id).is_ok());
	assert!(verify_release_branch(&rolling, &source, &default, "release").is_ok());
	assert!(verify_release_branch(&rolling, &source, &named(&id), &id).is_ok());
	let mut cut = github_source();
	cut.pull_requests.strategy = ReleasePullRequestStrategy::Cut;
	assert!(
		verify_release_branch(&rolling, &cut, &default, &id).is_ok(),
		"a cut of the default cohort does not use the command's branch"
	);

	let error = verify_release_branch(&rolling, &disabled, &default, "release").unwrap_err();
	assert!(error.to_string().contains("disabled"), "{error}");
	let error = verify_release_branch(&rolling, &source, &default, &id).unwrap_err();
	assert!(
		error
			.to_string()
			.contains(&format!("belongs to cohort `{id}`")),
		"{error}"
	);
}

#[test]
fn verify_release_checkout_rejects_only_other_cohorts_branches() {
	let legacy = load("valid-no-cohorts");
	let rolling = load("valid-rolling-and-groups");
	let id = String::from(rolling.cohorts[0].id.as_str());
	let mut source = github_source();
	source.pull_requests.branch_prefix = "releases/".to_string();
	let branch = format!("releases/{id}");
	let default = CohortSelector::Default;

	let verify = |loaded: &LoadedWorkspaceConfiguration, cohort: &CohortSelector, branch: &str| {
		verify_release_checkout(loaded, &source, cohort, "ship it", branch)
	};

	assert!(verify(&legacy, &default, &branch).is_ok());
	assert!(verify(&rolling, &named(&id), &branch).is_ok());

	for safe in [
		"main",
		"",
		"releases",
		&format!("releases{id}"),
		&format!("{branch}/x"),
	] {
		assert!(verify(&rolling, &default, safe).is_ok());
		assert!(verify(&rolling, &named("sdk"), safe).is_ok());
	}

	let error = verify(&rolling, &default, &branch).unwrap_err();
	assert!(
		error
			.to_string()
			.contains("cannot release cohort `default`"),
		"{error}"
	);
}

#[test]
fn verify_release_checkout_rejects_the_default_cohorts_release_branches() {
	let legacy = load("valid-no-cohorts");
	let mut rolling = load("valid-rolling-and-groups");
	let source = github_source();
	let prefix = source.pull_requests.branch_prefix.clone();
	let command = |step: CliStepDefinition, name: &str| {
		monochange_core::CliCommandDefinition {
			name: name.to_string(),
			help_text: None,
			inputs: Vec::new(),
			steps: vec![step],
			dry_run: false,
		}
	};
	let step = |name: &str| {
		monochange_core::all_step_variants()
			.into_iter()
			.find(|step| step.kind_name() == name)
			.unwrap()
	};
	rolling.configuration.cli = vec![
		command(step("OpenReleaseRequest"), "Open PR"),
		command(step("CommitRelease"), "commit"),
		command(step("Validate"), "checks"),
	];
	let verify = |loaded: &LoadedWorkspaceConfiguration, cohort: &CohortSelector, name: &str| {
		verify_release_checkout(
			loaded,
			&source,
			cohort,
			"ship it",
			&format!("{prefix}/{name}"),
		)
	};

	for name in ["release", "ship-it", "open-pr", "commit"] {
		let error = verify(&rolling, &named("backend"), name)
			.unwrap_err()
			.to_string();
		assert!(
			error.contains(&format!(
				"cannot release cohort `backend` from `{prefix}/{name}`, the release branch of cohort `default`"
			)),
			"{error}"
		);
		assert!(verify(&rolling, &CohortSelector::Default, name).is_ok());
		assert!(verify(&legacy, &named("backend"), name).is_ok());
	}

	// Commands without a release step never open a release request.
	assert!(verify(&rolling, &named("backend"), "checks").is_ok());

	// A cohort named like a command keeps its own branch.
	assert!(
		verify_release_checkout(
			&rolling,
			&source,
			&named("backend"),
			"backend",
			&format!("{prefix}/backend"),
		)
		.is_ok()
	);
}

#[test]
fn verify_release_checkout_rejects_other_cohorts_cut_branches() {
	let cuts = load_cuts();
	let verify = |loaded: &LoadedWorkspaceConfiguration, cohort: &CohortSelector, branch: &str| {
		let source = effective_source(loaded, cohort).unwrap();
		verify_release_checkout(loaded, &source, cohort, "release", branch)
			.map_err(|error| error.to_string())
	};
	let head = "monochange/release/backend/v1.1.0";
	let base = "release/backend/v1.1.0";

	for branch in [head, base] {
		for cohort in [named("client"), named("frontend"), CohortSelector::Default] {
			assert_eq!(
				verify(&cuts, &cohort, branch).unwrap_err(),
				format!(
					"config error: cannot release cohort `{cohort}` from `{branch}`, the release branch of cohort `backend`; check out `main` first"
				)
			);
		}

		assert_eq!(verify(&cuts, &named("backend"), branch), Ok(()));
	}

	for branch in ["main", "release/backend", "monochange/release/frontend/x"] {
		assert_eq!(verify(&cuts, &named("client"), branch), Ok(()));
	}
}

#[test]
fn verify_release_checkout_recognizes_the_default_cohorts_cut_branches() {
	let mut cuts = load_cuts();
	cuts.cohorts.retain(|cohort| cohort.id != "backend");
	let settings = &mut cuts.configuration.source.as_mut().unwrap().pull_requests;
	settings.strategy = ReleasePullRequestStrategy::Cut;
	settings.cut.branch_template = "{{ cohort }}-{{ cut_id }}".to_string();
	let verify = |cohort: &CohortSelector, branch: &str| {
		let source = effective_source(&cuts, cohort).unwrap();
		verify_release_checkout(&cuts, &source, cohort, "release", branch)
	};

	for branch in ["monochange/release/v1.1.0", "default-v1.1.0"] {
		let error = verify(&named("client"), branch).unwrap_err().to_string();
		assert!(
			error.contains("the release branch of cohort `default`"),
			"{error}"
		);
		assert!(verify(&CohortSelector::Default, branch).is_ok());
	}

	let error = verify(&CohortSelector::Default, "monochange/release/client/v1.1.0")
		.unwrap_err()
		.to_string();
	assert!(
		error.contains("the release branch of cohort `client`"),
		"{error}"
	);
}

#[test]
fn verify_release_checkout_allows_ambiguous_cut_templates_and_the_source_branch() {
	let mut cuts = load_cuts();
	let template = "{{ cut_id }}";
	for cohort in &mut cuts.resolved_cohorts {
		cohort.pull_requests.cut.branch_template = template.to_string();
	}
	let verify = |cohort: &str, branch: &str| {
		let source = effective_source(&cuts, &named(cohort)).unwrap();
		verify_release_checkout(&cuts, &source, &named(cohort), "release", branch)
	};

	assert!(verify("client", "v1.1.0").is_ok());
	assert!(verify("frontend", "main").is_ok());
	assert!(verify("frontend", "v1.1.0").is_err());
}

#[test]
fn latest_release_policy_follows_the_cohort_and_its_primary_owner() {
	let legacy = load("valid-no-cohorts");
	assert_eq!(
		latest_release_policy(&legacy, &CohortSelector::Default),
		None
	);

	let rolling = load("valid-rolling-and-groups");
	let policy = |id: &str| latest_release_policy(&rolling, &named(id));
	assert_eq!(
		policy("sdk"),
		Some(LatestReleasePolicy {
			cohort_is_latest: true,
			primary_owner: Some("sdk".to_string()),
		})
	);
	let not_latest = Some(LatestReleasePolicy {
		cohort_is_latest: false,
		primary_owner: None,
	});
	assert_eq!(policy("backend"), not_latest);
	assert_eq!(policy("retired"), not_latest);
	assert_eq!(
		latest_release_policy(&rolling, &CohortSelector::Default),
		not_latest
	);
}

#[test]
fn release_requests_json_adds_make_latest_for_github_only() {
	let request = |provider| {
		SourceReleaseRequest {
			provider,
			repository: "acme/app".to_string(),
			owner: "acme".to_string(),
			repo: "app".to_string(),
			target_id: "sdk".to_string(),
			target_kind: monochange_core::ReleaseOwnerKind::Group,
			tag_name: "v1.0.0".to_string(),
			name: "1.0.0".to_string(),
			body: None,
			draft: false,
			prerelease: false,
			generate_release_notes: false,
		}
	};
	let policy = LatestReleasePolicy {
		cohort_is_latest: true,
		primary_owner: None,
	};
	let requests = [
		request(SourceProvider::GitHub),
		request(SourceProvider::GitLab),
	];

	assert_eq!(
		release_requests_json(&requests, None),
		serde_json::json!(requests)
	);
	let marked = release_requests_json(&requests, Some(&policy));
	assert_eq!(marked[0]["make_latest"], true);
	assert_eq!(marked[1].get("make_latest"), None);
}

#[test]
fn empty_cohort_report_summarizes_every_outcome() {
	let report = |outcome| {
		EmptyCohortReport {
			cohort: "mobile".to_string(),
			repository: "acme/app".to_string(),
			head_branch: "monochange/release/mobile".to_string(),
			base_branch: "main".to_string(),
			dry_run: false,
			outcome,
		}
		.summary()
	};

	insta::assert_snapshot!(
		[
			report(None),
			report(Some(CohortCloseOutcome::not_found())),
			report(Some(CohortCloseOutcome::unmanaged(4, None))),
			report(Some(CohortCloseOutcome::closed(5, None))),
		]
		.join("\n"),
		@r"
	dry-run acme/app would close any open release request monochange/release/mobile -> main: cohort `mobile` has nothing to release
	acme/app (no pull request): cohort `mobile` has nothing to release
	acme/app #4 (left open): `monochange/release/mobile` is not marked as managed by cohort `mobile`
	acme/app #5 (closed): cohort `mobile` has nothing to release
	"
	);
}

fn github_source() -> SourceConfiguration {
	SourceConfiguration {
		provider: SourceProvider::GitHub,
		owner: "acme".to_string(),
		repo: "app".to_string(),
		host: None,
		api_url: None,
		releases: monochange_core::ProviderReleaseSettings::default(),
		pull_requests: monochange_core::ProviderMergeRequestSettings::default(),
	}
}

#[test]
fn render_all_cohort_plans_formats_targeted_empty_and_untargeted_cohorts() {
	let empty_release = crate::PreparedRelease {
		plan: monochange_core::ReleasePlan {
			workspace_root: PathBuf::from("."),
			decisions: Vec::new(),
			groups: Vec::new(),
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		changeset_paths: Vec::new(),
		changesets: Vec::new(),
		released_packages: Vec::new(),
		package_publications: Vec::new(),
		version: None,
		group_version: None,
		release_targets: Vec::new(),
		changed_files: Vec::new(),
		changelogs: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		dry_run: true,
		versioning: crate::versioning_state::ResolvedReleaseValues::default(),
	};
	let mut untargeted_release = empty_release.clone();
	untargeted_release.released_packages = vec!["cli".to_string(), "worker".to_string()];
	let mut populated_release = empty_release.clone();
	populated_release.released_packages = vec!["api".to_string()];
	populated_release.release_targets = vec![crate::ReleaseTarget {
		id: "api".to_string(),
		kind: monochange_core::ReleaseOwnerKind::Package,
		version: "1.1.0".to_string(),
		tag: true,
		release: true,
		version_format: monochange_core::VersionFormat::Primary,
		tag_name: "api/v1.1.0".to_string(),
		members: vec!["api".to_string()],
		rendered_title: "api 1.1.0".to_string(),
		rendered_changelog_title: "1.1.0".to_string(),
		floating_tags: Vec::new(),
	}];

	let plans = vec![
		CohortDryRunPlan {
			cohort: CohortSelector::named("backend").unwrap(),
			prepared_release: populated_release.clone(),
			handoff_changesets: Vec::new(),
			file_diffs: vec![crate::PreparedFileDiff {
				path: PathBuf::from("crates/api/Cargo.toml"),
				diff: "--- a\n+++ b\n".to_string(),
				display_diff: "--- a\n+++ b\n".to_string(),
			}],
		},
		CohortDryRunPlan {
			cohort: CohortSelector::named("sdk").unwrap(),
			prepared_release: populated_release,
			handoff_changesets: Vec::new(),
			file_diffs: Vec::new(),
		},
		CohortDryRunPlan {
			cohort: CohortSelector::named("mobile").unwrap(),
			prepared_release: empty_release,
			handoff_changesets: Vec::new(),
			file_diffs: Vec::new(),
		},
		CohortDryRunPlan {
			cohort: CohortSelector::named("tools").unwrap(),
			prepared_release: untargeted_release,
			handoff_changesets: Vec::new(),
			file_diffs: Vec::new(),
		},
	];

	let text = render_all_cohort_plans_text(&plans);
	let expected_text = [
		"Cohort `backend` (1)",
		"  api  api/v1.1.0  package",
		"",
		"Cohort `sdk` (1)",
		"  api  api/v1.1.0  package",
		"",
		"Cohort `mobile` (0)",
		"  No release planned",
		"",
		"Cohort `tools` (0)",
		"  Packages without a release target: cli, worker",
		"",
		"• All-cohort release preview · 4 cohorts · 3 releasing · 2 release targets · dry-run, no files were changed",
	]
	.join("\n");
	assert_eq!(text.trim_end(), expected_text);

	let markdown = render_all_cohort_plans_markdown("preview", &plans);
	let expected_markdown = [
		"# `preview` (all cohorts, dry-run)",
		"",
		"## Cohort `backend`",
		"",
		"- **package `api`** → `api/v1.1.0`",
		"",
		"## Cohort `sdk`",
		"",
		"- **package `api`** → `api/v1.1.0`",
		"",
		"## Cohort `mobile`",
		"",
		"- No release planned",
		"",
		"## Cohort `tools`",
		"",
		"- Packages without a release target: `cli`, `worker`",
	]
	.join("\n");
	assert_eq!(markdown, expected_markdown);
}

#[test]
fn render_config_step_includes_cohorts_only_when_declared() {
	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	let legacy_json: serde_json::Value = serde_json::from_str(
		&crate::render_config_step(&legacy_root, &legacy.configuration, OutputFormat::Json)
			.unwrap_or_else(|error| panic!("render legacy config json: {error}")),
	)
	.unwrap_or_else(|error| panic!("parse legacy config json: {error}"));
	assert!(legacy_json["config"].get("cohorts").is_none());

	let legacy_text =
		crate::render_config_step(&legacy_root, &legacy.configuration, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render legacy config text: {error}"));
	assert!(!legacy_text.contains("Release cohorts:"));

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rolling = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let rolling_json: serde_json::Value = serde_json::from_str(
		&crate::render_config_step(&rolling_root, &rolling.configuration, OutputFormat::Json)
			.unwrap_or_else(|error| panic!("render rolling config json: {error}")),
	)
	.unwrap_or_else(|error| panic!("parse rolling config json: {error}"));
	let cohorts = rolling_json["config"]["cohorts"]
		.as_array()
		.expect("cohorts array should be present when declared");
	assert_eq!(cohorts.len(), 2);
	assert_eq!(cohorts[0]["id"], "backend");
	assert_eq!(cohorts[1]["id"], "sdk");
	assert_eq!(cohorts[1]["cross_cohort_bumps"], "error");

	let rolling_text =
		crate::render_config_step(&rolling_root, &rolling.configuration, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render rolling config text: {error}"));
	assert!(rolling_text.contains("Release cohorts: 2"));
	assert!(rolling_text.contains("monochange cohorts list --format json"));
}

#[allow(clippy::disallowed_methods)]
#[tokio::test]
async fn cohorts_cli_subcommand_config_help_and_validation_issues_cover_all_entry_points() {
	let subcommand = crate::cli::build_cohorts_subcommand();
	assert_eq!(subcommand.get_name(), "cohorts");
	let matches = subcommand
		.clone()
		.try_get_matches_from(["cohorts", "list", "--format", "json"])
		.unwrap_or_else(|error| panic!("parse cohorts list args: {error}"));

	let rolling_root = cohort_fixture("valid-rolling-and-groups");
	let rendered = run_cohorts_subcommand(&rolling_root, &matches)
		.await
		.unwrap_or_else(|error| panic!("run_cohorts_subcommand: {error}"));
	assert!(rendered.contains("\"backend\""));
	assert!(rendered.contains("\"cross_cohort_bumps\": \"error\""));

	let root_cmd =
		crate::cli::build_command_with_cli("monochange", &monochange_core::default_cli_commands());
	assert!(
		root_cmd
			.get_subcommands()
			.any(|cmd| cmd.get_name() == "cohorts")
	);

	let config_cmd = monochange_core::CliCommandDefinition {
		name: "config".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: Vec::new(),
		dry_run: false,
	};
	let after_help = crate::cli::cli_command_after_help(&config_cmd)
		.expect("config command should include cohort after_help");
	assert!(after_help.contains("monochange cohorts list --format json"));

	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	let (legacy_warnings, legacy_errors) =
		crate::lint::collect_workspace_validation_issues(&legacy_root, &legacy.configuration);
	assert!(legacy_warnings.is_empty());
	assert!(legacy_errors.is_empty());

	let rolling = load_workspace_configuration_with_cohorts(&rolling_root)
		.unwrap_or_else(|error| panic!("load valid-rolling-and-groups: {error}"));
	let (rolling_warnings, rolling_errors) =
		crate::lint::collect_workspace_validation_issues(&rolling_root, &rolling.configuration);
	assert!(rolling_warnings.is_empty());
	assert!(
		rolling_errors.is_empty(),
		"L4 enables rolling cohort planning: {rolling_errors:?}"
	);

	let cut_root = cohort_fixture("valid-cut-overrides");
	let cut = load_workspace_configuration_with_cohorts(&cut_root)
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));
	let (cut_warnings, cut_errors) =
		crate::lint::collect_workspace_validation_issues(&cut_root, &cut.configuration);
	assert!(cut_warnings.is_empty());
	assert_eq!(cut_errors.len(), 1);
	assert!(cut_errors[0].contains("strategy = \"cut\""));
}

#[test]
fn cohorts_workflow_owns_the_command_only_without_declared_cohorts() {
	let owns_cohorts = |fixture: &str| {
		let root = cohort_fixture(fixture);
		let cli = crate::cli::cli_commands_for_root(&root);

		crate::cli::workflow_owns_cohorts(&root, &cli)
	};

	assert!(owns_cohorts("valid-no-cohorts-cli-workflow"));
	assert!(!owns_cohorts("valid-cohorts-cli-workflow"));
	assert!(!owns_cohorts("valid-no-cohorts"));
	assert!(!owns_cohorts("valid-rolling-and-groups"));
}

#[test]
fn cohorts_snapshot_describes_the_command_that_runs() {
	let cohorts_subcommands = |fixture: &str| {
		let root = cohort_fixture(fixture);
		let cli = crate::cli::cli_commands_for_root(&root);
		let command =
			crate::cli::build_snapshot_command("monochange", &root, &cli, &["cohorts".to_string()]);

		command
			.find_subcommand("cohorts")
			.expect("cohorts command should exist")
			.get_subcommands()
			.map(|subcommand| subcommand.get_name().to_string())
			.collect::<Vec<_>>()
	};

	assert!(cohorts_subcommands("valid-no-cohorts-cli-workflow").is_empty());
	assert_eq!(
		cohorts_subcommands("valid-cohorts-cli-workflow"),
		vec!["list", "affected"]
	);
}

#[test]
fn effective_sources_resolves_all_concrete_cohorts_and_handles_missing_source() {
	let cut_root = cohort_fixture("valid-cut-overrides");
	let cut = load_workspace_configuration_with_cohorts(&cut_root)
		.unwrap_or_else(|error| panic!("load valid-cut-overrides: {error}"));
	let sources = effective_sources(&cut);
	let ids: Vec<&str> = sources.iter().map(|(selector, _)| selector.id()).collect();
	assert_eq!(ids, vec!["default", "runtime", "sdk"]);
	for (selector, source) in &sources {
		assert_eq!(Some(source), effective_source(&cut, selector).as_ref());
	}

	let legacy_root = cohort_fixture("valid-no-cohorts");
	let legacy = load_workspace_configuration_with_cohorts(&legacy_root)
		.unwrap_or_else(|error| panic!("load valid-no-cohorts: {error}"));
	let legacy_sources = effective_sources(&legacy);
	assert_eq!(legacy_sources.len(), 1);
	assert_eq!(legacy_sources[0].0, CohortSelector::Default);

	let mut no_source = legacy;
	no_source.configuration.source = None;
	assert!(effective_sources(&no_source).is_empty());
}
