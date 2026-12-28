#![allow(clippy::large_futures)]
#![allow(clippy::disallowed_methods)]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use monochange_config::load_workspace_configuration;
use monochange_core::BumpSeverity;
use monochange_core::ChangelogSettings;
use monochange_core::ChangesetPolicyEvaluation;
use monochange_core::ChangesetPolicyStatus;
use monochange_core::CliCommandDefinition;
use monochange_core::CliStepDefinition;
use monochange_core::CliStepInputValue;
use monochange_core::ReleaseOwnerKind;
use monochange_core::ReleasePlan;
use monochange_core::ShellConfig;
use monochange_core::SourceProvider;
use monochange_core::VersionFormat;
use serde::Serialize;
use tempfile::TempDir;
use tempfile::tempdir;

use super::*;
use crate::tests::TEST_ENV_LOCK;

async fn execute_matches(
	root: &Path,
	configuration: &monochange_core::WorkspaceConfiguration,
	cli_command_name: &str,
	cli_command_matches: &ArgMatches,
	quiet: bool,
) -> MonochangeResult<String> {
	execute_matches_with_progress(
		root,
		configuration,
		cli_command_name,
		cli_command_matches,
		quiet,
		None,
	)
	.await
}

fn cli_context() -> CliContext {
	CliContext {
		root: PathBuf::from("."),
		dry_run: false,
		quiet: false,
		show_diff: false,
		output_format: OutputFormat::Text,
		inputs: BTreeMap::new(),
		last_step_inputs: BTreeMap::new(),
		prepared_release: None,
		active_cohort: None,
		prepared_cohort: None,
		handoff_changesets: Vec::new(),
		cohort_fingerprint: None,
		all_cohort_plans: None,
		originating_command: None,
		prepared_file_diffs: Vec::new(),
		release_manifest_path: None,
		release_requests: Vec::new(),
		latest_policy: None,
		published_cohort: None,
		empty_cohort: None,
		current_release_request: None,
		release_results: Vec::new(),
		release_request: None,
		release_request_result: None,
		release_commit_report: None,
		package_publish_report: None,
		rate_limit_report: None,
		issue_comment_plans: Vec::new(),
		issue_comment_results: Vec::new(),
		changeset_policy_evaluation: None,
		affected_cohorts: Vec::new(),
		uncovered_cohorts: Vec::new(),
		changeset_diagnostics: None,
		retarget_report: None,
		sync_report: None,
		cut_context: crate::release_cut::CutExecutionContext::default(),
		step_outputs: BTreeMap::new(),
		command_logs: Vec::new(),
		command_results: Vec::new(),
	}
}

#[test]
fn resolve_step_input_template_uses_fast_paths_for_literals_and_inputs() {
	let mut context = cli_context();
	context
		.inputs
		.insert("no_verify".to_string(), vec!["true".to_string()]);
	let mut template_context = None;

	let literal = resolve_step_input_template("HEAD", &context, None, &mut template_context)
		.unwrap_or_else(|error| panic!("resolve literal input: {error}"));
	assert_eq!(literal, vec!["HEAD".to_string()]);
	assert!(template_context.is_none());

	let inherited = resolve_step_input_template(
		"{{ inputs.no_verify }}",
		&context,
		None,
		&mut template_context,
	)
	.unwrap_or_else(|error| panic!("resolve direct input template: {error}"));
	assert_eq!(inherited, vec!["true".to_string()]);
	assert!(template_context.is_none());

	let nested_input_path = resolve_step_input_template(
		"{{ inputs.no_verify.enabled }}",
		&context,
		None,
		&mut template_context,
	)
	.unwrap_or_else(|error| panic!("resolve nested input path template: {error}"));
	assert!(nested_input_path.is_empty());
	assert!(template_context.is_some());
}

#[test]
fn evaluate_fast_cli_step_condition_handles_changeset_count_and_inputs() {
	let mut context = cli_context();
	let mut prepared_release = sample_prepared_release();
	prepared_release
		.changeset_paths
		.push(PathBuf::from(".changeset/release.md"));
	context.prepared_release = Some(prepared_release);
	context
		.inputs
		.insert("commit".to_string(), vec!["true".to_string()]);
	let step_inputs = BTreeMap::from([("push".to_string(), vec!["false".to_string()])]);
	context.inputs.insert("tag".to_string(), Vec::new());

	assert_eq!(
		evaluate_fast_cli_step_condition(
			"{{ number_of_changesets > 0 && inputs.commit }}",
			&context,
			&step_inputs,
		),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition("{{ changeset_count <= 1 }}", &context, &step_inputs),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition("{{ changeset_count == 1 }}", &context, &step_inputs),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition("{{ changeset_count != 0 }}", &context, &step_inputs),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition("{{ changeset_count < 2 }}", &context, &step_inputs),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition("{{ !inputs.push }}", &context, &step_inputs),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition("{{ not inputs.push }}", &context, &step_inputs),
		Some(true)
	);
	assert_eq!(
		evaluate_fast_cli_step_condition(
			"{{ number_of_changesets > 0 && inputs.commit && inputs.push }}",
			&context,
			&step_inputs,
		),
		Some(false)
	);

	assert_eq!(
		evaluate_fast_cli_step_condition(
			"{{ number_of_changesets > 0 && inputs.tag }}",
			&context,
			&step_inputs,
		),
		Some(false)
	);
	context
		.prepared_release
		.as_mut()
		.unwrap()
		.changeset_paths
		.clear();
	assert_eq!(
		evaluate_fast_cli_step_condition(
			"{{ number_of_changesets > 0 && inputs.missing }}",
			&context,
			&BTreeMap::new(),
		),
		Some(false)
	);
}

fn sample_source_configuration() -> SourceConfiguration {
	let provider = serde_json::from_str::<SourceProvider>("\"github\"")
		.unwrap_or_else(|error| panic!("source provider: {error}"));
	SourceConfiguration {
		provider,
		owner: "monochange".to_string(),
		repo: "monochange".to_string(),
		host: None,
		api_url: None,
		releases: monochange_core::ProviderReleaseSettings::default(),
		pull_requests: monochange_core::ProviderMergeRequestSettings::default(),
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn build_release_request_result_for_source_real_mode_delegates_to_publisher() {
	let source = sample_source_configuration();
	let request = monochange_core::SourceChangeRequest {
		provider: source.provider,
		repository: "monochange/monochange".to_string(),
		owner: "monochange".to_string(),
		repo: "monochange".to_string(),
		base_branch: "main".to_string(),
		head_branch: "release/monochange".to_string(),
		title: "Release monochange".to_string(),
		body: "Release notes".to_string(),
		labels: Vec::new(),
		auto_merge: false,
		commit_message: monochange_core::CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: None,
		},
		body_truncation: None,
	};
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));

	let error = build_release_request_result_for_source(
		false,
		&source,
		tempdir.path(),
		&request,
		&[],
		false,
		true,
	)
	.await
	.err()
	.unwrap_or_else(|| panic!("expected publish error"));

	assert!(
		error
			.to_string()
			.contains("failed to prepare release pull request branch"),
		"unexpected error: {error}"
	);
}

/// Every provider returns the number and URL of the request that it opened.
#[rstest::rstest]
#[case::gitlab(SourceProvider::GitLab, "/projects/acme%2Fwidgets/merge_requests")]
#[case::gitea(SourceProvider::Gitea, "/repos/acme/widgets/pulls")]
#[case::forgejo(SourceProvider::Forgejo, "/repos/acme/widgets/pulls")]
fn build_release_request_result_for_source_links_the_opened_request(
	#[case] provider: SourceProvider,
	#[case] path: &str,
) {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	let server = httpmock::MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::GET);
		then.status(200).json_body(serde_json::json!([]));
	});
	let opened = server.mock(|when, then| {
		when.method(httpmock::Method::POST).path(path);
		then.status(201).json_body(serde_json::json!({
			"iid": 7,
			"web_url": "https://git.example.com/acme/widgets/7",
			"number": 7,
			"html_url": "https://git.example.com/acme/widgets/7",
		}));
	});
	let (_origin_dir, repo_dir, ..) = init_cut_repo_with_origin("head");
	let source = SourceConfiguration {
		provider,
		owner: "acme".to_string(),
		repo: "widgets".to_string(),
		api_url: Some(server.base_url()),
		..sample_source_configuration()
	};
	let request = monochange_core::SourceChangeRequest {
		provider,
		repository: "acme/widgets".to_string(),
		owner: "acme".to_string(),
		repo: "widgets".to_string(),
		base_branch: "main".to_string(),
		head_branch: "release/widgets".to_string(),
		title: "Release widgets".to_string(),
		body: "Release notes".to_string(),
		labels: Vec::new(),
		auto_merge: false,
		commit_message: monochange_core::CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: None,
		},
		body_truncation: None,
	};
	fs::write(repo_dir.path().join("notes.md"), "notes")
		.unwrap_or_else(|error| panic!("write notes: {error}"));

	let result = crate::tests::block_on_in_context(temp_env::async_with_vars(
		["GITLAB_TOKEN", "GITEA_TOKEN", "FORGEJO_TOKEN"].map(|name| (name, Some("token"))),
		build_release_request_result_for_source(
			false,
			&source,
			repo_dir.path(),
			&request,
			&[PathBuf::from("notes.md")],
			false,
			false,
		),
	))
	.unwrap_or_else(|error| panic!("publish release request: {error}"));

	opened.assert();
	assert_eq!(
		result,
		ReleaseRequestResult {
			summary: format!("acme/widgets #7 (created) via {provider}"),
			number: Some(7),
			url: Some("https://git.example.com/acme/widgets/7".to_string()),
		}
	);
}

fn sample_configuration(root: &Path) -> monochange_core::WorkspaceConfiguration {
	monochange_core::WorkspaceConfiguration {
		root_path: root.to_path_buf(),
		defaults: monochange_core::WorkspaceDefaults::default(),
		changelog: ChangelogSettings::default(),
		prerelease: monochange_core::PrereleaseConfiguration::default(),
		packages: Vec::new(),
		groups: Vec::new(),
		cli: Vec::new(),
		changesets: monochange_core::ChangesetSettings::default(),
		source: None,
		lints: monochange_core::lint::WorkspaceLintSettings::default(),
		cargo: monochange_core::EcosystemSettings::default(),
		npm: monochange_core::EcosystemSettings::default(),
		deno: monochange_core::EcosystemSettings::default(),
		dart: monochange_core::EcosystemSettings::default(),
		python: monochange_core::EcosystemSettings::default(),
		go: monochange_core::EcosystemSettings::default(),
		swift: monochange_core::EcosystemSettings::default(),
		cocoapods: monochange_core::EcosystemSettings::default(),
		gradle: monochange_core::EcosystemSettings::default(),
		version_schemes: BTreeMap::new(),
	}
}

fn sample_prepared_release() -> PreparedRelease {
	PreparedRelease {
		plan: ReleasePlan {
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
	}
}

fn sample_prepared_release_with_versions() -> PreparedRelease {
	PreparedRelease {
		plan: ReleasePlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![
				monochange_core::ReleaseDecision {
					package_id: "core".to_string(),
					trigger_type: "changeset".to_string(),
					recommended_bump: BumpSeverity::Minor,
					planned_version: Some(semver::Version::new(1, 2, 0)),
					group_id: Some("sdk".to_string()),
					reasons: vec!["feature".to_string()],
					upstream_sources: Vec::new(),
					warnings: Vec::new(),
				},
				monochange_core::ReleaseDecision {
					package_id: "web".to_string(),
					trigger_type: "changeset".to_string(),
					recommended_bump: BumpSeverity::Patch,
					planned_version: Some(semver::Version::new(1, 2, 1)),
					group_id: Some("sdk".to_string()),
					reasons: vec!["fix".to_string()],
					upstream_sources: Vec::new(),
					warnings: Vec::new(),
				},
				monochange_core::ReleaseDecision {
					package_id: "docs".to_string(),
					trigger_type: "changeset".to_string(),
					recommended_bump: BumpSeverity::None,
					planned_version: Some(semver::Version::new(9, 9, 9)),
					group_id: None,
					reasons: Vec::new(),
					upstream_sources: Vec::new(),
					warnings: Vec::new(),
				},
			],
			groups: vec![monochange_core::PlannedVersionGroup {
				group_id: "sdk".to_string(),
				display_name: "SDK".to_string(),
				members: vec!["core".to_string(), "web".to_string()],
				mismatch_detected: false,
				planned_version: Some(semver::Version::new(2, 0, 0)),
				recommended_bump: BumpSeverity::Minor,
			}],
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		changeset_paths: Vec::new(),
		changesets: Vec::new(),
		released_packages: vec!["core".to_string(), "web".to_string()],
		package_publications: Vec::new(),
		version: Some("1.2.1".to_string()),
		group_version: Some("2.0.0".to_string()),
		release_targets: Vec::new(),
		changed_files: vec![PathBuf::from("Cargo.toml")],
		changelogs: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		dry_run: true,
		versioning: crate::versioning_state::ResolvedReleaseValues::default(),
	}
}

fn parse_validate_matches(root: &Path) -> (monochange_core::WorkspaceConfiguration, ArgMatches) {
	let configuration = load_workspace_configuration(root)
		.unwrap_or_else(|error| panic!("workspace configuration: {error}"));
	let matches = build_command_with_cli("monochange", &configuration.cli)
		.try_get_matches_from(["monochange", "step", "discover"])
		.unwrap_or_else(|error| panic!("discover matches: {error}"));
	(configuration, matches)
}

fn default_cli_command(name: &str) -> CliCommandDefinition {
	synthetic_step_command_definition(name)
		.unwrap_or_else(|error| panic!("expected default cli command `{name}`: {error}"))
}

fn release_cli_command() -> CliCommandDefinition {
	let mut command = default_cli_command("prepare-release");
	command.name = "release".to_string();
	command
}

fn format_input(format: &str) -> BTreeMap<String, Vec<String>> {
	BTreeMap::from([("format".to_string(), vec![format.to_string()])])
}

fn sample_package_publish_outcome(
	status: package_publish::PackagePublishStatus,
	trust_status: package_publish::TrustedPublishingStatus,
) -> package_publish::PackagePublishOutcome {
	package_publish::PackagePublishOutcome {
		package: "@scope/pkg".to_string(),
		ecosystem: Ecosystem::Npm,
		registry: "npm".to_string(),
		version: "1.2.3".to_string(),
		status,
		message: "published package to npm".to_string(),
		placeholder: false,
		trusted_publishing: package_publish::TrustedPublishingOutcome {
			status: trust_status,
			repository: Some("monochange/monochange".to_string()),
			workflow: Some("publish.yml".to_string()),
			environment: Some("release".to_string()),
			setup_url: Some("https://docs.npmjs.com/cli/v11/commands/npm-trust".to_string()),
			message: "trusted publishing already configured".to_string(),
		},
		command: None,
		stdout: None,
		stderr: None,
		rate_limit: None,
		deferred_to: None,
	}
}

fn sample_rate_limit_report() -> monochange_core::PublishRateLimitReport {
	monochange_core::PublishRateLimitReport {
		dry_run: true,
		windows: vec![monochange_core::RegistryRateLimitWindowPlan {
			registry: monochange_core::RegistryKind::PubDev,
			operation: monochange_core::RateLimitOperation::Publish,
			limit: Some(12),
			window_seconds: Some(86_400),
			pending: 13,
			batches_required: 2,
			fits_single_window: false,
			confidence: monochange_core::RateLimitConfidence::Medium,
			notes: "pub.dev limit".to_string(),
			evidence: Vec::new(),
		}],
		batches: vec![
			monochange_core::PublishRateLimitBatch {
				registry: monochange_core::RegistryKind::PubDev,
				operation: monochange_core::RateLimitOperation::Publish,
				batch_index: 1,
				total_batches: 2,
				packages: vec!["pkg-a".to_string()],
				recommended_wait_seconds: None,
			},
			monochange_core::PublishRateLimitBatch {
				registry: monochange_core::RegistryKind::PubDev,
				operation: monochange_core::RateLimitOperation::Publish,
				batch_index: 2,
				total_batches: 2,
				packages: vec!["pkg-b".to_string()],
				recommended_wait_seconds: Some(86_400),
			},
		],
		warnings: vec!["needs 2 batches".to_string()],
	}
}

fn git_in_dir(root: &Path, args: &[&str]) {
	let status = std::process::Command::new("git")
		.current_dir(root)
		.args(args)
		.status()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(status.success(), "git {args:?} failed");
}

fn prepared_release_git_workspace() -> TempDir {
	let workspace_dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = workspace_dir.path();
	fs::write(root.join("Cargo.toml"), "[workspace]\n")
		.unwrap_or_else(|error| panic!("write workspace manifest: {error}"));
	git_in_dir(root, &["init", "-b", "main"]);
	git_in_dir(root, &["config", "user.name", "monochange Tests"]);
	git_in_dir(root, &["config", "user.email", "monochange@example.com"]);
	git_in_dir(root, &["config", "commit.gpgsign", "false"]);
	git_in_dir(root, &["add", "Cargo.toml"]);

	git_in_dir(root, &["commit", "-m", "initial"]);
	workspace_dir
}

#[test]
fn render_cli_command_results_include_release_details_policy_and_logs() {
	let cli_command = default_cli_command("prepare-release");
	let mut context = cli_context();
	context.show_diff = true;
	context.release_manifest_path = Some(PathBuf::from(".monochange/local/release.json"));
	context.release_results = vec!["published v1.2.3".to_string()];
	context.release_request_result = Some("opened release request".to_string());
	context.issue_comment_results = vec!["commented on #42".to_string()];
	context.release_commit_report = Some(CommitReleaseReport {
		subject: "chore(release): publish".to_string(),
		body: "body".to_string(),
		commit: Some("abcdef1234567890".to_string()),
		tracked_paths: vec![PathBuf::from("Cargo.toml")],
		dry_run: false,
		verified: Some(true),
		status: "completed".to_string(),
	});

	context.prepared_release = Some(PreparedRelease {
		plan: ReleasePlan {
			workspace_root: PathBuf::from("."),
			decisions: Vec::new(),
			groups: Vec::new(),
			warnings: Vec::new(),
			unresolved_items: Vec::new(),
			compatibility_evidence: Vec::new(),
		},
		changeset_paths: vec![PathBuf::from(".changeset/feature.md")],
		changesets: Vec::new(),
		released_packages: vec!["core".to_string()],
		version: Some("1.2.3".to_string()),
		group_version: None,
		release_targets: vec![ReleaseTarget {
			id: "core".to_string(),
			kind: ReleaseOwnerKind::Package,
			version: "1.2.3".to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Primary,
			tag_name: "v1.2.3".to_string(),
			members: Vec::new(),
			rendered_title: "core v1.2.3".to_string(),
			rendered_changelog_title: "core v1.2.3".to_string(),
			floating_tags: Vec::new(),
		}],
		changed_files: vec![PathBuf::from("Cargo.toml")],
		changelogs: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: vec![PathBuf::from(".changeset/feature.md")],
		package_publications: Vec::new(),
		dry_run: true,
		versioning: crate::versioning_state::ResolvedReleaseValues::default(),
	});
	context.prepared_file_diffs = vec![PreparedFileDiff {
		path: PathBuf::from("Cargo.toml"),
		diff: "-old\n+new".to_string(),
		display_diff: "--- a/Cargo.toml\n+++ b/Cargo.toml\n-old\n+new".to_string(),
	}];
	context.command_logs = vec!["ran cargo check".to_string()];
	context.changeset_policy_evaluation = Some(ChangesetPolicyEvaluation {
		enforce: true,
		required: true,
		status: ChangesetPolicyStatus::Failed,
		summary: "coverage missing".to_string(),
		comment: None,
		labels: Vec::new(),
		matched_skip_labels: vec!["skip-changeset".to_string()],
		changed_paths: vec!["crates/core/src/lib.rs".to_string()],
		matched_paths: vec!["crates/core/src/lib.rs".to_string()],
		ignored_paths: Vec::new(),
		changeset_paths: vec![".changeset/feature.md".to_string()],
		affected_package_ids: vec!["core".to_string()],
		covered_package_ids: Vec::new(),
		uncovered_package_ids: vec!["core".to_string()],
		warnings: Vec::new(),
		errors: vec!["missing changeset".to_string()],
	});

	let text = render_cli_command_result(&cli_command, &context);
	insta::assert_snapshot!("release_details_policy_and_logs_text", text);

	let markdown = render_cli_command_markdown_result(&cli_command, &context);
	assert!(markdown.contains("## Release targets"));
	assert!(markdown.contains("## Release manifest"));
	assert!(markdown.contains("## Release commit"));
	assert!(markdown.contains("## Changed files"));
	assert!(markdown.contains("## File diffs"));
	assert!(markdown.contains("## Deleted changesets"));
	assert!(markdown.contains("## Commands"));
}

#[test]
fn release_version_summary_renderers_cover_empty_and_single_section_states() {
	let empty_release = sample_prepared_release();
	let empty = build_release_version_summary(&empty_release);
	let no_labels = BTreeMap::new();
	assert_eq!(
		render_release_version_summary_text(&empty, &no_labels),
		"• No versions planned · add a changeset with `monochange create` to plan a release"
	);
	assert_eq!(
		render_release_version_summary_markdown(&empty),
		"No package or group versions were planned."
	);

	let mut groups_release = sample_prepared_release_with_versions();
	groups_release.plan.decisions.clear();
	let groups_only = build_release_version_summary(&groups_release);
	assert_eq!(
		render_release_version_summary_text(&groups_only, &no_labels),
		"Groups\n  sdk  2.0.0  minor\n\n✔ Next versions · 1 group · 0 packages"
	);
	assert_eq!(
		render_release_version_summary_markdown(&groups_only),
		"## Group versions\n\n- `sdk`: `2.0.0`"
	);

	let mut packages_release = sample_prepared_release_with_versions();
	packages_release.plan.groups.clear();
	let packages_only = build_release_version_summary(&packages_release);
	let labels = BTreeMap::from([("core".to_string(), "core-lib".to_string())]);
	assert_eq!(
		render_release_version_summary_text(&packages_only, &labels),
		"Packages\n  core-lib  1.2.0  minor\n  web       1.2.1  patch\n\n✔ Next versions · 2 packages"
	);
	assert_eq!(
		render_release_version_summary_markdown(&packages_only),
		"## Package versions\n\n- `core`: `1.2.0`\n- `web`: `1.2.1`"
	);
}

#[test]
fn publish_rendering_ends_with_the_outcome_summary() {
	let mut context = cli_context();
	context.package_publish_report = Some(package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Placeholder,
		dry_run: false,
		packages: vec![
			sample_package_publish_outcome(
				package_publish::PackagePublishStatus::Published,
				package_publish::TrustedPublishingStatus::Configured,
			),
			sample_package_publish_outcome(
				package_publish::PackagePublishStatus::SkippedExisting,
				package_publish::TrustedPublishingStatus::Configured,
			),
		],
	});
	let command = CliCommandDefinition {
		name: "placeholder".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: Vec::new(),
		dry_run: false,
	};

	let text = render_cli_command_result(&command, &context);
	assert!(text.starts_with("Published (1)\n  @scope/pkg"));
	assert!(text.ends_with("\n\n✔ Published 1 placeholder package · 1 already published"));
	assert_eq!(text.matches("@scope/pkg").count(), 1);
	assert!(!text.contains("command `placeholder` completed"));

	let markdown = render_cli_command_markdown_result(&command, &context);
	let publishing = markdown
		.find("## Placeholder publishing")
		.expect("publish section");
	assert!(markdown[publishing..].contains("**Published 1 placeholder package**"));
}

fn render_publish_text(report: &package_publish::PackagePublishReport, show_all: bool) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());
	render_package_publish_report(&mut text, report, show_all);
	text.render()
}

#[test]
fn package_publish_outcome_lines_distinguish_every_outcome() {
	let report = |mode, dry_run, statuses: &[package_publish::PackagePublishStatus]| {
		package_publish::PackagePublishReport {
			mode,
			dry_run,
			packages: statuses
				.iter()
				.map(|status| {
					sample_package_publish_outcome(
						*status,
						package_publish::TrustedPublishingStatus::Disabled,
					)
				})
				.collect(),
		}
	};
	let headline = |report: &package_publish::PackagePublishReport| {
		package_publish_outcome_line(report, report.summary()).1
	};

	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Placeholder,
			false,
			&[],
		)),
		"No packages matched placeholder publishing criteria"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Placeholder,
			false,
			&[package_publish::PackagePublishStatus::SkippedExisting],
		)),
		"No placeholder packages need publishing"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[package_publish::PackagePublishStatus::SkippedExisting],
		)),
		"No packages need publishing"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Placeholder,
			true,
			&[package_publish::PackagePublishStatus::Planned],
		)),
		"Would publish 1 placeholder package"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[package_publish::PackagePublishStatus::Blocked],
		)),
		"Publishing blocked for 1 package"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[package_publish::PackagePublishStatus::Failed],
		)),
		"Publishing failed for 1 package"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[
				package_publish::PackagePublishStatus::Published,
				package_publish::PackagePublishStatus::Failed,
			],
		)),
		"Published 1 package; 1 failed"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[package_publish::PackagePublishStatus::Published],
		)),
		"Published 1 package"
	);

	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[package_publish::PackagePublishStatus::Staged],
		)),
		"Staged 1 package awaiting approval"
	);
	assert_eq!(
		headline(&report(
			package_publish::PackagePublishRunMode::Release,
			false,
			&[
				package_publish::PackagePublishStatus::Published,
				package_publish::PackagePublishStatus::Staged,
			],
		)),
		"Published 1 package; staged 1 package awaiting approval"
	);
}

#[test]
fn package_publish_counts_explain_existing_and_failed_packages() {
	let report = |mode, statuses: &[package_publish::PackagePublishStatus]| {
		package_publish::PackagePublishReport {
			mode,
			dry_run: false,
			packages: statuses
				.iter()
				.map(|status| {
					sample_package_publish_outcome(
						*status,
						package_publish::TrustedPublishingStatus::Disabled,
					)
				})
				.collect(),
		}
	};
	let counts = |report: &package_publish::PackagePublishReport| {
		package_publish_counts(report, report.summary())
	};

	assert_eq!(
		counts(&report(
			package_publish::PackagePublishRunMode::Placeholder,
			&[package_publish::PackagePublishStatus::SkippedExisting],
		)),
		"Checked 1 package. All placeholder versions already exist."
	);
	assert_eq!(
		counts(&report(
			package_publish::PackagePublishRunMode::Release,
			&[package_publish::PackagePublishStatus::SkippedExisting],
		)),
		"Checked 1 package. All selected versions already exist."
	);
	assert_eq!(
		counts(&report(
			package_publish::PackagePublishRunMode::Release,
			&[
				package_publish::PackagePublishStatus::SkippedExisting,
				package_publish::PackagePublishStatus::SkippedExisting,
				package_publish::PackagePublishStatus::Failed,
			],
		)),
		"Checked 3 packages. 2 package versions already exist. 1 failed."
	);
	assert_eq!(
		counts(&report(
			package_publish::PackagePublishRunMode::Release,
			&[package_publish::PackagePublishStatus::Staged],
		)),
		"Checked 1 package. 1 staged awaiting approval (`npm stage list`, then `npm stage approve <stage-id>`). 0 failed."
	);
}

#[test]
fn render_package_publish_reports_cover_empty_and_detailed_variants() {
	let empty_placeholder = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Placeholder,
		dry_run: true,
		packages: Vec::new(),
	};
	assert_eq!(
		render_publish_text(&empty_placeholder, false),
		"• No packages matched placeholder publishing criteria"
	);
	assert_eq!(
		render_package_publish_report_markdown(&empty_placeholder, false),
		vec!["**No packages matched placeholder publishing criteria**".to_string()]
	);

	let detailed_report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: false,
		packages: vec![sample_package_publish_outcome(
			package_publish::PackagePublishStatus::SkippedExternal,
			package_publish::TrustedPublishingStatus::ManualActionRequired,
		)],
	};
	let text = render_publish_text(&detailed_report, true);
	assert!(text.contains("repository: monochange/monochange"));
	assert!(text.contains("workflow: publish.yml"));
	assert!(text.contains("environment: release"));
	assert!(text.contains("setup: https://docs.npmjs.com/cli/v11/commands/npm-trust"));

	let markdown = render_package_publish_report_markdown(&detailed_report, true).join("\n");
	assert!(markdown.contains("**Repository:** `monochange/monochange`"));
	assert!(markdown.contains("**Workflow:** `publish.yml`"));
	assert!(markdown.contains("**Environment:** `release`"));
	assert!(markdown.contains("**Setup:** `https://docs.npmjs.com/cli/v11/commands/npm-trust`"));

	let problem_report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: false,
		packages: vec![
			sample_package_publish_outcome(
				package_publish::PackagePublishStatus::Failed,
				package_publish::TrustedPublishingStatus::Disabled,
			),
			sample_package_publish_outcome(
				package_publish::PackagePublishStatus::Blocked,
				package_publish::TrustedPublishingStatus::Disabled,
			),
		],
	};
	let markdown = render_package_publish_report_markdown(&problem_report, false).join("\n");
	assert!(markdown.contains("**Failed**\n- **`@scope/pkg`** `1.2.3` via `npm`"));
	assert!(markdown.contains("**Blocked**\n- **`@scope/pkg`** `1.2.3` via `npm`"));
}

/// A primary-tag run: one package planned, one pub.dev package deferred to
/// its release tag, and one package left to another tag's run.
fn tag_scoped_publish_report() -> package_publish::PackagePublishReport {
	let planned = sample_package_publish_outcome(
		package_publish::PackagePublishStatus::Planned,
		package_publish::TrustedPublishingStatus::Disabled,
	);
	let mut deferred = sample_package_publish_outcome(
		package_publish::PackagePublishStatus::DeferredToTag,
		package_publish::TrustedPublishingStatus::Disabled,
	);
	deferred.package = "dart_pkg".to_string();
	deferred.ecosystem = Ecosystem::Dart;
	deferred.registry = "pub_dev".to_string();
	deferred.version = "0.2.1".to_string();
	deferred.message = "pub.dev only accepts dart_pkg 0.2.1 from a run on `refs/tags/dart_pkg/v0.2.1`, and this run is on `refs/tags/v1.2.3`; publish it with `gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1`".to_string();
	deferred.trusted_publishing = monochange_publish::TrustedPublishingOutcome {
		status: package_publish::TrustedPublishingStatus::ManualActionRequired,
		repository: Some("owner/repo".to_string()),
		workflow: Some("publish.yml".to_string()),
		environment: None,
		setup_url: Some("https://pub.dev/packages/dart_pkg/admin".to_string()),
		message: "configure trusted publishing manually for `dart_pkg`".to_string(),
	};
	deferred.deferred_to = Some(monochange_publish::PublishDeferral {
		reason: monochange_publish::PublishDeferralReason::WrongRef,
		tag: "dart_pkg/v0.2.1".to_string(),
		git_ref: "refs/tags/dart_pkg/v0.2.1".to_string(),
		command: Some(
			"gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1".to_string(),
		),
	});
	let mut out_of_scope = sample_package_publish_outcome(
		package_publish::PackagePublishStatus::SkippedOutOfScope,
		package_publish::TrustedPublishingStatus::Disabled,
	);
	out_of_scope.package = "other_dart".to_string();
	out_of_scope.message = "not published in this run".to_string();

	package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![planned, deferred, out_of_scope],
	}
}

/// A run on a pub.dev package's own tag that a `release` event started.
fn wrong_event_publish_report() -> package_publish::PackagePublishReport {
	let mut deferred = sample_package_publish_outcome(
		package_publish::PackagePublishStatus::DeferredToTag,
		package_publish::TrustedPublishingStatus::Disabled,
	);
	deferred.package = "dart_pkg".to_string();
	deferred.ecosystem = Ecosystem::Dart;
	deferred.registry = "pub_dev".to_string();
	deferred.version = "0.2.1".to_string();
	deferred.message = "pub.dev only accepts dart_pkg 0.2.1 from a run that a `push` or `workflow_dispatch` event starts, and a `release` event started this run on `refs/tags/dart_pkg/v0.2.1`; start the publish workflow from tag pushes (`on: push`) instead of `on: release`, or publish it with `gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1`".to_string();
	deferred.deferred_to = Some(monochange_publish::PublishDeferral {
		reason: monochange_publish::PublishDeferralReason::WrongEvent,
		tag: "dart_pkg/v0.2.1".to_string(),
		git_ref: "refs/tags/dart_pkg/v0.2.1".to_string(),
		command: Some(
			"gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1".to_string(),
		),
	});

	package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![deferred],
	}
}

#[test]
fn render_package_publish_reports_say_what_to_change_for_a_wrong_event() {
	let report = wrong_event_publish_report();
	let text = render_publish_text(&report, false);
	assert!(
		text.contains("instead of `on: release`"),
		"text report:\n{text}"
	);
	assert!(text.contains("gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1"));

	let markdown = render_package_publish_report_markdown(&report, false).join("\n");
	assert!(
		markdown.contains("- **`dart_pkg`** `0.2.1` via `pub_dev` — pub.dev only accepts dart_pkg 0.2.1 from a run that a `push` or `workflow_dispatch` event starts"),
		"markdown report:\n{markdown}"
	);
	assert!(markdown.contains("instead of `on: release`"));

	let rendered =
		render_publish_command_json(OutputFormat::Json, Some(&report), None, None).expect("json");
	let value: serde_json::Value = serde_json::from_str(&rendered).expect("parse json");
	assert_eq!(
		value["package_publish"]["packages"][0]["deferred_to"]["reason"],
		"wrong_event"
	);
}

#[test]
fn deferrals_no_run_picks_up_warn_until_the_workflow_is_fixed() {
	let report = wrong_event_publish_report();
	let (outcome, line) = package_publish_outcome_line(&report, report.summary());
	assert_eq!(outcome, Outcome::Warning);
	assert!(
		line.ends_with(
			"; 1 package left unpublished, and no run publishes it until the workflow's trigger or `GITHUB_REF` is fixed"
		),
		"{line}"
	);

	let mut unknown_ref = wrong_event_publish_report();
	let mut second = unknown_ref.packages[0].clone();
	second.package = "tools_dart".to_string();
	unknown_ref.packages.push(second);
	for package in &mut unknown_ref.packages {
		if let Some(deferral) = package.deferred_to.as_mut() {
			deferral.reason = monochange_publish::PublishDeferralReason::UnknownRef;
		}
	}
	let (outcome, line) = package_publish_outcome_line(&unknown_ref, unknown_ref.summary());
	assert_eq!(outcome, Outcome::Warning);
	assert!(
		line.ends_with(
			"; 2 packages left unpublished, and no run publishes them until the workflow's trigger or `GITHUB_REF` is fixed"
		),
		"{line}"
	);

	// A deferral to another tag's run is picked up by that run.
	let tag_scoped = tag_scoped_publish_report();
	let (outcome, line) = package_publish_outcome_line(&tag_scoped, tag_scoped.summary());
	assert_ne!(outcome, Outcome::Warning, "{line}");
	assert!(!line.contains("left unpublished"), "{line}");

	// A failure stays a failure.
	let mut failed = wrong_event_publish_report();
	failed.packages.push(sample_package_publish_outcome(
		package_publish::PackagePublishStatus::Failed,
		package_publish::TrustedPublishingStatus::Disabled,
	));
	let (outcome, line) = package_publish_outcome_line(&failed, failed.summary());
	assert_eq!(outcome, Outcome::Failure);
	assert!(!line.contains("left unpublished"), "{line}");

	// Only rows with `status == DeferredToTag` count as stranded deferrals.
	let mut non_deferred_status = wrong_event_publish_report();
	non_deferred_status.packages[0].status = package_publish::PackagePublishStatus::Published;
	let (outcome, line) =
		package_publish_outcome_line(&non_deferred_status, non_deferred_status.summary());
	assert_eq!(outcome, Outcome::Success);
	assert!(!line.contains("left unpublished"), "{line}");

	// When the workflow cannot be determined, `deferred_to.command` is omitted
	// from text, markdown, and JSON, and the report explains why.
	let mut unknown_workflow = tag_scoped_publish_report();
	unknown_workflow.packages[1].message = "pub.dev only accepts dart_pkg 0.2.1 from a run on `refs/tags/dart_pkg/v0.2.1`, and this run is on `refs/tags/v1.2.3`; dispatch its publish workflow on `dart_pkg/v0.2.1` (set `publish.trusted_publishing.workflow` or keep `GITHUB_WORKFLOW_REF` so monochange can render the dispatch command)".to_string();
	if let Some(deferral) = unknown_workflow.packages[1].deferred_to.as_mut() {
		deferral.command = None;
	}
	let text = render_publish_text(&unknown_workflow, false);
	assert!(
		text.contains("publish.trusted_publishing.workflow"),
		"text:\n{text}"
	);
	assert!(
		!text.contains("Publish each one from its tag:"),
		"text:\n{text}"
	);
	let text_details = render_publish_text(&unknown_workflow, true);
	assert!(
		!text_details.contains("publish from tag:"),
		"details:\n{text_details}"
	);
	let markdown = render_package_publish_report_markdown(&unknown_workflow, false).join("\n");
	assert!(
		markdown.contains("publish.trusted_publishing.workflow"),
		"markdown:\n{markdown}"
	);
	let markdown_details =
		render_package_publish_report_markdown(&unknown_workflow, true).join("\n");
	assert!(
		!markdown_details.contains("Publish from tag:"),
		"markdown details:\n{markdown_details}"
	);
	let rendered =
		render_publish_command_json(OutputFormat::Json, Some(&unknown_workflow), None, None)
			.expect("json");

	let value: serde_json::Value = serde_json::from_str(&rendered).expect("parse json");
	assert!(
		value["package_publish"]["packages"][1]["deferred_to"]
			.get("command")
			.is_none(),
		"deferred_to should omit command when None: {value}"
	);
}

#[test]
fn render_package_publish_reports_list_deferred_packages_with_their_tag_runs() {
	let report = tag_scoped_publish_report();

	insta::assert_snapshot!(
		"publish_deferred_to_tag_text",
		render_publish_text(&report, false)
	);
	insta::assert_snapshot!(
		"publish_deferred_to_tag_markdown",
		render_package_publish_report_markdown(&report, false).join("\n")
	);

	let details = render_publish_text(&report, true);
	assert!(details.contains("dart_pkg 0.2.1 via pub_dev — deferred to its release tag"));
	assert!(details.contains("release tag: dart_pkg/v0.2.1 (refs/tags/dart_pkg/v0.2.1)"));
	assert!(details.contains(
		"publish from tag: gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1"
	));
	assert!(details.contains("other_dart 1.2.3 via npm — out of scope for this ref"));

	let markdown_details = render_package_publish_report_markdown(&report, true).join("\n");
	assert!(markdown_details.contains("- **Release tag:** `dart_pkg/v0.2.1`"));
	assert!(markdown_details.contains(
		"- **Publish from tag:** `gh workflow run publish.yml --repo owner/repo --ref dart_pkg/v0.2.1`"
	));
}

#[test]
fn render_publish_command_json_exposes_deferred_tag_runs() {
	let report = tag_scoped_publish_report();
	let rendered =
		render_publish_command_json(OutputFormat::Json, Some(&report), None, None).expect("json");
	let value: serde_json::Value = serde_json::from_str(&rendered).expect("parse json");
	let package_publish = &value["package_publish"];

	assert_eq!(package_publish["summary"]["planned"], 1);
	assert_eq!(package_publish["summary"]["deferred"], 1);
	assert_eq!(package_publish["summary"]["out_of_scope"], 1);
	insta::assert_json_snapshot!(
		"publish_deferred_to_tag_json_package",
		package_publish["packages"][1]
	);
	assert_eq!(
		package_publish["packages"][2]["status"],
		"skipped_out_of_scope"
	);
	assert!(package_publish["packages"][2].get("deferred_to").is_none());
}

#[test]
fn render_package_publish_reports_include_command_output_blocks() {
	let mut outcome = sample_package_publish_outcome(
		package_publish::PackagePublishStatus::Published,
		package_publish::TrustedPublishingStatus::Disabled,
	);
	outcome.command = Some("npm publish --access public".to_string());
	outcome.stdout = Some("published\nwith provenance".to_string());
	outcome.stderr = Some("npm notice package".to_string());
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Placeholder,
		dry_run: false,
		packages: vec![outcome],
	};

	let default = render_publish_text(&report, false);
	assert!(!default.contains("command: npm publish --access public"));
	assert!(!default.contains("stdout:"));
	assert!(!default.contains("stderr:"));

	let text = render_publish_text(&report, true);
	assert!(text.contains("command: npm publish --access public"));
	assert!(text.contains("stdout:\n      │ published\n      │ with provenance"));
	assert!(text.contains("stderr:\n      │ npm notice package"));

	let markdown = render_package_publish_report_markdown(&report, true).join("\n");
	assert!(markdown.contains("**Command:** `npm publish --access public`"));
	assert!(markdown.contains("**stdout:**\n  ```text\n  published\n  with provenance\n  ```"));
	assert!(markdown.contains("**stderr:**\n  ```text\n  npm notice package\n  ```"));
}

#[test]
fn resolve_command_output_supports_publish_rate_limit_reports_without_release_state() {
	let cli_command = CliCommandDefinition {
		name: "publish-plan".to_string(),
		help_text: Some("plan publish rate limits".to_string()),
		inputs: vec![monochange_core::CliInputDefinition {
			name: "format".to_string(),
			kind: CliInputKind::Choice,
			help_text: Some("Output format".to_string()),
			required: false,
			default: Some("text".to_string()),
			choices: vec!["text".to_string(), "json".to_string()],
			short: None,
		}],
		steps: vec![CliStepDefinition::PlanPublishRateLimits {
			name: Some("plan publish rate limits".to_string()),
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		}],
		dry_run: false,
	};

	let mut context = cli_context();
	context.last_step_inputs = BTreeMap::from([("format".to_string(), vec!["text".to_string()])]);
	context.rate_limit_report = Some(sample_rate_limit_report());

	let text = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("rate limit text output: {error}"));
	insta::assert_snapshot!("publish_rate_limits_text", text);

	context.last_step_inputs = BTreeMap::from([("format".to_string(), vec!["json".to_string()])]);
	context.output_format = OutputFormat::Json;
	let json = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("rate limit json output: {error}"));
	assert!(json.contains("batches_required"));
	assert!(json.contains("publish_rate_limits"));

	context.last_step_inputs =
		BTreeMap::from([("ci".to_string(), vec!["github-actions".to_string()])]);
	context.output_format = OutputFormat::Text;
	let github = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("rate limit github snippet: {error}"));
	assert!(github.contains("jobs:"));
	assert!(github.contains("wait_seconds: 86400"));
	assert!(github.contains("monochange publish packages"));

	context.last_step_inputs = BTreeMap::from([("ci".to_string(), vec!["gitlab-ci".to_string()])]);
	let gitlab = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("rate limit gitlab snippet: {error}"));
	assert!(gitlab.contains("publish_batches:"));
	assert!(gitlab.contains("WAIT_SECONDS: \"86400\""));

	context.last_step_inputs = BTreeMap::from([("format".to_string(), vec!["text".to_string()])]);
	context.rate_limit_report = Some(monochange_core::PublishRateLimitReport {
		dry_run: true,
		windows: Vec::new(),
		batches: Vec::new(),
		warnings: Vec::new(),
	});
	let empty = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("empty rate limit output: {error}"));
	assert_eq!(empty, "• No publish operations matched the current plan");

	let mut windows_without_batches = sample_rate_limit_report();
	windows_without_batches.batches.clear();
	context.rate_limit_report = Some(windows_without_batches);
	let no_batches = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("rate limit output without batches: {error}"));
	assert!(no_batches.contains("Publish rate limits"));
	assert!(!no_batches.contains("Planned batches"));
	assert!(
		no_batches.ends_with("\n\n▲ Planned 13 publish operations · 0 batches · 1 registry"),
		"{no_batches}"
	);

	let mut fits_one_window = sample_rate_limit_report();
	fits_one_window.warnings.clear();
	context.rate_limit_report = Some(fits_one_window);
	let fits = resolve_command_output(&cli_command, &context, true, None)
		.unwrap_or_else(|error| panic!("rate limit output without warnings: {error}"));
	assert!(
		fits.ends_with("\n\n✔ Planned 13 publish operations · 2 batches · 1 registry"),
		"{fits}"
	);
}

#[test]
fn normalize_when_expression_preserves_inequality_and_mid_token_bangs() {
	assert_eq!(
		normalize_when_expression("{{ flag != other }}"),
		"{{ flag != other }}"
	);
	assert_eq!(normalize_when_expression("{{ foo!bar }}"), "{{ foo!bar }}");
}

#[test]
fn publish_rate_limit_helpers_parse_package_filters_modes_and_ci_renderers() {
	assert_eq!(
		selected_package_ids(&BTreeMap::from([(
			"package".to_string(),
			vec!["core".to_string(), "web".to_string(), "core".to_string()],
		)])),
		BTreeSet::from(["core".to_string(), "web".to_string()])
	);
	assert_eq!(
		publish_rate_limit_mode_from_inputs(&BTreeMap::new())
			.unwrap_or_else(|error| panic!("default mode: {error}")),
		publish_rate_limits::PublishRateLimitMode::Publish
	);
	assert_eq!(
		publish_rate_limit_mode_from_inputs(&BTreeMap::from([(
			"mode".to_string(),
			vec!["placeholder".to_string()],
		)]))
		.unwrap_or_else(|error| panic!("placeholder mode: {error}")),
		publish_rate_limits::PublishRateLimitMode::Placeholder
	);
	assert_eq!(
		requested_ci_renderer(&BTreeMap::from([(
			"ci".to_string(),
			vec!["gitlab-ci".to_string()],
		)]))
		.unwrap_or_else(|error| panic!("ci renderer: {error}")),
		Some("gitlab-ci")
	);

	let mode_error = publish_rate_limit_mode_from_inputs(&BTreeMap::from([(
		"mode".to_string(),
		vec!["ship-it".to_string()],
	)]))
	.expect_err("expected invalid mode error");
	assert!(
		mode_error
			.to_string()
			.contains("unsupported publish plan mode `ship-it`")
	);

	let renderer_error = requested_ci_renderer(&BTreeMap::from([(
		"ci".to_string(),
		vec!["circleci".to_string()],
	)]))
	.expect_err("expected invalid renderer error");
	assert!(
		renderer_error
			.to_string()
			.contains("unsupported publish CI renderer `circleci`")
	);

	let snippet_error =
		render_publish_rate_limit_ci_snippet(&sample_rate_limit_report(), "circleci")
			.expect_err("expected unsupported snippet renderer error");
	assert!(
		snippet_error
			.to_string()
			.contains("unsupported publish CI renderer `circleci`")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_matches_uses_progress_format_from_environment_and_rejects_invalid_values() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));

	temp_env::async_with_vars([("MONOCHANGE_PROGRESS_FORMAT", Some("json"))], async {
		let (configuration, matches) = parse_validate_matches(tempdir.path());
		let step_matches = matches
			.subcommand_matches("step")
			.and_then(|matches| matches.subcommand_matches("discover"))
			.unwrap_or_else(|| panic!("step discover subcommand matches"));
		execute_matches(
			tempdir.path(),
			&configuration,
			"discover",
			step_matches,
			false,
		)
		.await
		.unwrap_or_else(|error| panic!("step discover with env progress format: {error}"));
	})
	.await;

	temp_env::async_with_vars([("MONOCHANGE_PROGRESS_FORMAT", Some("wat"))], async {
		let (configuration, matches) = parse_validate_matches(tempdir.path());
		let step_matches = matches
			.subcommand_matches("step")
			.and_then(|matches| matches.subcommand_matches("discover"))
			.unwrap_or_else(|| panic!("step discover subcommand matches"));
		let error = execute_matches(
			tempdir.path(),
			&configuration,
			"discover",
			step_matches,
			false,
		)
		.await
		.unwrap_err();
		assert_eq!(
			error.to_string(),
			"config error: unknown progress format `wat`; expected one of: auto, unicode, ascii, json"
		);
	})
	.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn configured_config_step_uses_generic_completion_without_config_json() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let configuration = sample_configuration(tempdir.path());
	let cli_command = CliCommandDefinition {
		name: "configured-config".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: vec![CliStepDefinition::Config {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		}],
		dry_run: false,
	};

	let output = execute_cli_command_with_options(
		tempdir.path(),
		&configuration,
		&cli_command,
		ExecuteCliCommandOptions {
			dry_run: true,
			quiet: true,
			show_diff: false,
			inputs: BTreeMap::new(),
			prepared_release_path: None,
			progress_format: ProgressFormat::Auto,
			progress: None,
		},
	)
	.await
	.unwrap_or_else(|error| panic!("config command: {error}"));

	assert_eq!(output, "✔ configured-config completed · dry-run");
	assert!(!output.contains("project_root"));
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_cli_command_suppresses_progress_for_interactive_command_steps() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let configuration = sample_configuration(tempdir.path());
	let cli_command = CliCommandDefinition {
		name: "interactive-command".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: vec![CliStepDefinition::Command {
			name: Some("run tui".to_string()),
			when: None,
			always_run: false,
			command: "printf 'tui output\\n'".to_string(),
			dry_run_command: None,
			show_progress: None,
			shell: ShellConfig::Default,
			id: None,
			variables: None,
			inputs: BTreeMap::from([("interactive".to_string(), CliStepInputValue::Boolean(true))]),
		}],
		dry_run: false,
	};

	let output = execute_cli_command_with_options(
		tempdir.path(),
		&configuration,
		&cli_command,
		ExecuteCliCommandOptions {
			dry_run: false,
			quiet: false,
			show_diff: false,
			inputs: BTreeMap::new(),
			prepared_release_path: None,
			progress_format: ProgressFormat::Auto,
			progress: None,
		},
	)
	.await
	.unwrap_or_else(|error| panic!("interactive command: {error}"));

	// The step ran without streaming or capturing its output, and no
	// `running command` status line was emitted.
	assert!(output.starts_with("Log\n"));
	assert!(output.contains("ran `printf 'tui output\\n'`"));
	assert!(!output.contains("running command"));
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_cli_command_with_options_reuses_prepared_release_artifact_for_versions() {
	let workspace_dir = prepared_release_git_workspace();
	let root = workspace_dir.path();
	let configuration = sample_configuration(root);
	let artifact_dir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let artifact_path = artifact_dir.path().join("prepared-release.json");
	save_prepared_release_execution_for_cohort(
		root,
		&configuration,
		&sample_prepared_release_with_versions(),
		&[],
		None,
		&[],
		Some(artifact_path.as_path()),
		&monochange_core::cohort::CohortSelector::Default,
		"release",
		None,
	)
	.await
	.unwrap_or_else(|error| panic!("save prepared release artifact: {error}"));

	let output = execute_cli_command_with_options(
		root,
		&configuration,
		&default_cli_command("display-versions"),
		ExecuteCliCommandOptions {
			dry_run: false,
			quiet: false,
			show_diff: false,
			inputs: BTreeMap::from([("format".to_string(), vec!["json".to_string()])]),
			prepared_release_path: Some(artifact_path),
			progress_format: ProgressFormat::Auto,
			progress: None,
		},
	)
	.await
	.unwrap_or_else(|error| panic!("execute versions command: {error}"));
	let parsed: serde_json::Value = serde_json::from_str(&output)
		.unwrap_or_else(|error| panic!("parse versions output: {error}"));

	assert_eq!(parsed["groups"]["sdk"], serde_json::json!("2.0.0"));
	assert_eq!(parsed["packages"]["core"], serde_json::json!("1.2.0"));
	assert_eq!(parsed["packages"]["web"], serde_json::json!("1.2.1"));
}

#[test]
fn record_skipped_and_failure_helpers_cover_silent_paths() {
	let cli_command = default_cli_command("validate");
	let step = CliStepDefinition::Validate {
		name: Some("validate".to_string()),
		when: None,
		always_run: false,
		inputs: BTreeMap::new(),
	};
	let mut context = cli_context();
	let mut progress = ProgressReporter::new(&cli_command, false, true, ProgressFormat::Auto);

	record_skipped_cli_step(&mut context, &step, 0, &mut progress, false);
	report_cli_step_failure(
		&mut progress,
		false,
		0,
		&step,
		Duration::from_millis(1),
		&MonochangeError::Config("boom".to_string()),
	);

	assert!(context.command_logs.is_empty());
}

#[rstest::rstest]
#[case::commit("CommitRelease")]
#[case::request("OpenReleaseRequest")]
#[tokio::test(flavor = "multi_thread")]
async fn legacy_preparation_requires_a_trusted_producer_before_follow_up(#[case] step_name: &str) {
	let workspace = prepared_release_git_workspace();
	let root = workspace.path();
	let configuration = sample_configuration(root);
	let artifact_path = root.join(".monochange/local/prepared-release.json");
	let prepared = sample_prepared_release();
	let mut producer = release_cli_command();
	producer.name = "nightly-publish".to_string();
	let manifest = build_release_manifest(&producer, &prepared, None);

	let default_cohort = monochange_core::cohort::CohortSelector::Default;
	let record_path =
		write_release_record_file_for_cohort(root, None, &manifest, &default_cohort, &[], None)
			.unwrap();
	let record_before = fs::read_to_string(&record_path).unwrap();
	save_prepared_release_execution_for_cohort(
		root,
		&configuration,
		&prepared,
		&[],
		None,
		&[],
		Some(&artifact_path),
		&default_cohort,
		&producer.name,
		None,
	)
	.await
	.unwrap();
	let mut artifact: serde_json::Value =
		serde_json::from_str(&fs::read_to_string(&artifact_path).unwrap()).unwrap();
	artifact
		.as_object_mut()
		.unwrap()
		.remove("originating_command");
	fs::write(
		&artifact_path,
		serde_json::to_string_pretty(&artifact).unwrap(),
	)
	.unwrap();
	let loaded = crate::prepared_release_cache::load_prepared_release_execution_for_cohort(
		root,
		&configuration,
		Some(&artifact_path),
		&default_cohort,
		true,
		false,
	)
	.await
	.unwrap()
	.unwrap();
	assert_eq!(loaded.originating_command, None);

	let mut context = cli_context();
	let error = ensure_prepared_release_for_consumer_step(
		root,
		&configuration,
		&mut context,
		Some(&artifact_path),
		&monochange_core::cohort::CohortSelector::Default,
		true,
		false,
		step_name,
	)
	.await
	.unwrap_err();
	assert!(error.to_string().contains("originating command"));
	assert!(error.to_string().contains("trusted workspace inputs"));
	assert!(context.prepared_release.is_none());
	assert_eq!(fs::read_to_string(&record_path).unwrap(), record_before);

	// A different producer can establish a new trusted identity, but preparation
	// must preserve the existing record until repair is explicitly requested.
	execute_cli_command_with_options(
		root,
		&configuration,
		&default_cli_command("prepare-release"),
		ExecuteCliCommandOptions {
			dry_run: true,
			quiet: true,
			show_diff: false,
			inputs: format_input("json"),
			prepared_release_path: Some(artifact_path.clone()),
			progress_format: ProgressFormat::Auto,
			progress: None,
		},
	)
	.await
	.unwrap();
	ensure_prepared_release_for_consumer_step(
		root,
		&configuration,
		&mut context,
		Some(&artifact_path),
		&monochange_core::cohort::CohortSelector::Default,
		true,
		false,
		step_name,
	)
	.await
	.unwrap();
	let expected = build_release_manifest(
		&default_cli_command("commit-release"),
		context.prepared_release.as_ref().unwrap(),
		context.originating_command.as_deref(),
	);
	assert_eq!(
		expected.command,
		default_cli_command("prepare-release").name
	);
	let error = crate::release_artifacts::validate_release_record_file_for_cohort(
		root,
		None,
		&expected,
		&default_cohort,
		&[],
		false,
	)
	.unwrap_err();
	assert!(
		error
			.to_string()
			.contains("does not match expected content")
	);
	assert_eq!(fs::read_to_string(&record_path).unwrap(), record_before);
	assert_eq!(
		crate::release_artifacts::validate_release_record_file_for_cohort(
			root,
			None,
			&expected,
			&default_cohort,
			&[],
			true,
		)
		.unwrap(),
		record_path
	);

	crate::release_artifacts::validate_release_record_file_for_cohort(
		root,
		None,
		&expected,
		&default_cohort,
		&[],
		false,
	)
	.unwrap();
}

#[test]
fn step_references_release_file_diffs_detects_all_supported_locations() {
	let from_when = CliStepDefinition::Validate {
		name: Some("validate".to_string()),
		when: Some("{{ file_diffs }}".to_string()),
		always_run: false,
		inputs: BTreeMap::new(),
	};
	assert!(step_references_release_file_diffs(&from_when));

	let mut inputs = BTreeMap::new();
	inputs.insert(
		"paths".to_string(),
		CliStepInputValue::List(vec!["{{ file_diffs }}".to_string()]),
	);
	let from_inputs = CliStepDefinition::PublishRelease {
		name: Some("publish".to_string()),
		when: None,
		always_run: false,
		inputs,
	};
	assert!(step_references_release_file_diffs(&from_inputs));

	let from_variables = CliStepDefinition::Command {
		name: Some("command".to_string()),
		when: None,
		always_run: false,
		command: "echo done".to_string(),
		dry_run_command: None,
		show_progress: None,
		shell: ShellConfig::Default,
		id: None,
		variables: Some(BTreeMap::from([(
			"file_diffs_payload".to_string(),
			CommandVariable::ChangedFiles,
		)])),
		inputs: BTreeMap::new(),
	};
	assert!(step_references_release_file_diffs(&from_variables));

	let without_file_diffs = CliStepDefinition::Command {
		name: Some("command".to_string()),
		when: None,
		always_run: false,
		command: "echo done".to_string(),
		dry_run_command: None,
		show_progress: None,
		shell: ShellConfig::Default,
		id: None,
		variables: None,
		inputs: BTreeMap::from([("confirmed".to_string(), CliStepInputValue::Boolean(true))]),
	};
	assert!(!step_references_release_file_diffs(&without_file_diffs));
}

#[tokio::test(flavor = "multi_thread")]
async fn publish_rate_limit_selected_package_ids_uses_readiness_artifact_for_publish_plans() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let loaded = monochange_config::LoadedWorkspaceConfiguration {
		configuration: sample_configuration(tempdir.path()),
		cohorts: Vec::new(),
		resolved_cohorts: Vec::new(),
	};
	let artifact_path = tempdir.path().join("readiness.json");
	let report = publish_readiness::PublishReadinessReport {
		schema_version: 3,
		kind: "monochange.publishReadiness".to_string(),
		status: publish_readiness::PublishReadinessGlobalStatus::Ready,
		from: "prepared-release".to_string(),
		resolved_commit: "prepared-release".to_string(),
		record_commit: "prepared-release".to_string(),
		package_set_fingerprint: String::new(),
		input_fingerprint: "fnv1a64:3a84781749cb9027".to_string(),
		packages: Vec::new(),
		publish_order: Vec::new(),
		order_findings: Vec::new(),
		cross_cohort_dependencies: None,
		require_published: false,
		require_trusted_publisher: false,
	};
	let inputs = BTreeMap::from([(
		"readiness".to_string(),
		vec![artifact_path.display().to_string()],
	)]);
	fs::write(
		&artifact_path,
		serde_json::to_string_pretty(&report)
			.unwrap_or_else(|error| panic!("serialize readiness artifact: {error}")),
	)
	.unwrap_or_else(|error| panic!("write readiness artifact: {error}"));

	let selected = publish_rate_limit_selected_package_ids(
		tempdir.path(),
		&loaded,
		Some(&sample_prepared_release()),
		&inputs,
		publish_rate_limits::PublishRateLimitMode::Publish,
	)
	.await
	.unwrap_or_else(|error| panic!("selected packages from readiness: {error}"));

	assert_eq!(selected, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn publish_rate_limit_selected_package_ids_without_readiness_keep_the_selection() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let loaded = monochange_config::LoadedWorkspaceConfiguration {
		configuration: sample_configuration(tempdir.path()),
		cohorts: Vec::new(),
		resolved_cohorts: Vec::new(),
	};

	for packages in [vec![], vec!["core".to_string()]] {
		let inputs = BTreeMap::from([("package".to_string(), packages.clone())]);
		let selected = publish_rate_limit_selected_package_ids(
			tempdir.path(),
			&loaded,
			None,
			&inputs,
			publish_rate_limits::PublishRateLimitMode::Publish,
		)
		.await
		.unwrap_or_else(|error| panic!("selected packages: {error}"));

		assert_eq!(selected, Some(packages.into_iter().collect()));
	}
}

#[test]
fn selected_ecosystem_ids_rejects_unknown_ecosystem() {
	let inputs = BTreeMap::from([(
		"ecosystem".to_string(),
		vec!["unknown-ecosystem".to_string()],
	)]);
	let error = selected_ecosystem_ids(&inputs).expect_err("expected unknown ecosystem");
	assert!(error.to_string().contains("unknown ecosystem"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn execute_cli_command_always_run_steps_continue_after_failure() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let marker = tempdir.path().join("always-run-marker");
	let skipped_marker = tempdir.path().join("skipped-marker");
	let cli_command = CliCommandDefinition {
		name: "test".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: vec![
			CliStepDefinition::Command {
				show_progress: None,
				name: Some("fail".to_string()),
				when: None,
				always_run: false,
				command: "exit 1".to_string(),
				dry_run_command: None,
				shell: ShellConfig::Default,
				id: None,
				variables: None,
				inputs: BTreeMap::new(),
			},
			CliStepDefinition::Command {
				show_progress: None,
				name: Some("always".to_string()),
				when: None,
				always_run: true,
				command: format!("touch {}", marker.display()),
				dry_run_command: None,
				shell: ShellConfig::Default,
				id: None,
				variables: None,
				inputs: BTreeMap::new(),
			},
			CliStepDefinition::Command {
				show_progress: None,
				name: Some("skip".to_string()),
				when: None,
				always_run: false,
				command: format!("touch {}", skipped_marker.display()),
				dry_run_command: None,
				shell: ShellConfig::Default,
				id: None,
				variables: None,
				inputs: BTreeMap::new(),
			},
		],
		dry_run: false,
	};

	let configuration = sample_configuration(tempdir.path());
	let result = execute_cli_command_with_options(
		tempdir.path(),
		&configuration,
		&cli_command,
		ExecuteCliCommandOptions {
			dry_run: false,
			quiet: true,
			show_diff: false,
			inputs: BTreeMap::new(),
			prepared_release_path: None,
			progress_format: ProgressFormat::Auto,
			progress: None,
		},
	);

	assert!(result.await.is_err());
	assert!(marker.exists(), "always_run step should have executed");
	assert!(
		!skipped_marker.exists(),
		"non-always_run step after failure should be skipped"
	);
}

#[test]
fn failed_command_details_repeat_only_the_tail_of_streamed_output() {
	let status = std::process::Command::new("sh")
		.args(["-c", "exit 101"])
		.status()
		.unwrap_or_else(|error| panic!("status: {error}"));
	let stderr = (1..=25)
		.map(|line| format!("line {line}"))
		.collect::<Vec<_>>()
		.join("\n");
	let output = PreparedProcessOutput {
		status,
		stdout: b"compiling\n".to_vec(),
		stderr: stderr.into_bytes(),
	};

	let streamed = ensure_command_succeeded(&output, "cargo test", true)
		.expect_err("a failing command should be reported")
		.to_string();
	assert!(streamed.contains("command `cargo test` failed: exit status: 101"));
	assert!(streamed.contains("stdout:\ncompiling"));
	assert!(streamed.contains("stderr (last 20 of 25 lines, full output above):\nline 6\n"));
	assert!(!streamed.contains("line 5\n"));

	let captured = render_process_failure_details(&output, None);
	assert!(captured.contains("stderr:\nline 1\n"));
	assert!(captured.ends_with("line 25"));
}

#[test]
fn release_automation_json_lists_command_step_results() {
	let command = release_cli_command();
	let mut context = cli_context();
	context.output_format = OutputFormat::Json;
	context.release_results = vec!["created release v1.2.3".to_string()];
	context.command_results = vec![CommandStepResult {
		step: "announce".to_string(),
		id: None,
		command: "printf done".to_string(),
		status: "succeeded",
		exit_code: Some(0),
		stdout: "done".to_string(),
		stderr: String::new(),
	}];

	let json = resolve_command_output(&command, &context, false, None)
		.unwrap_or_else(|error| panic!("release automation json: {error}"));
	let value: serde_json::Value =
		serde_json::from_str(&json).unwrap_or_else(|error| panic!("parse json: {error}\n{json}"));
	assert_eq!(value["commands"][0]["command"], "printf done");
	assert_eq!(value["releases"], serde_json::json!([]));

	context.command_results.clear();
	let json = resolve_command_output(&command, &context, false, None)
		.unwrap_or_else(|error| panic!("release automation json: {error}"));
	assert!(!json.contains("\"commands\""), "{json}");
}

#[test]
fn command_interpolation_decodes_back_to_single_arguments() {
	let mut context = cli_context();
	let mut prepared = sample_prepared_release();
	prepared.changeset_paths = vec![
		PathBuf::from(".changeset/benign-notes.md"),
		PathBuf::from(".changeset/name with spaces.md"),
	];
	prepared.changed_files = vec![PathBuf::from("Cargo.toml")];
	context.prepared_release = Some(prepared);

	let interpolated = interpolate_cli_command_command(
		&context,
		"git add {{ changesets }} {{ changed_files }}",
		None,
		&BTreeMap::new(),
	);

	let parts = shlex::split(&interpolated)
		.unwrap_or_else(|| panic!("split interpolated command: {interpolated}"));
	assert_eq!(
		parts,
		[
			"git",
			"add",
			".changeset/benign-notes.md",
			".changeset/name with spaces.md",
			"Cargo.toml",
		]
	);
}

fn run_test_git(root: &Path, args: &[&str]) -> String {
	let output = std::process::Command::new("git")
		.current_dir(root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed:\nstdout: {}\nstderr: {}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn init_cut_repo_with_origin(
	source_commit: &str,
) -> (tempfile::TempDir, tempfile::TempDir, String, String) {
	let origin_dir = tempdir().unwrap_or_else(|error| panic!("origin tempdir: {error}"));
	run_test_git(origin_dir.path(), &["init", "--bare"]);

	let repo_dir = tempdir().unwrap_or_else(|error| panic!("repo tempdir: {error}"));
	let root = repo_dir.path();
	run_test_git(root, &["init", "-b", "main"]);
	run_test_git(root, &["config", "user.name", "monochange tests"]);
	run_test_git(root, &["config", "user.email", "monochange@example.com"]);
	run_test_git(root, &["config", "commit.gpgsign", "false"]);
	run_test_git(
		root,
		&[
			"remote",
			"add",
			"origin",
			&origin_dir.path().to_string_lossy(),
		],
	);

	let config_toml = format!(
		r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
enabled = true
branches = ["release/*"]
enforce_for_tags = true
enforce_for_publish = true

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"
title = "chore(release): prepare release {{{{ cut_id }}}}"

[source.pull_requests.cut]
branch_template = "release/{{{{ cut_id }}}}"
trigger = "sticky"
source_commit = "{source_commit}"
refresh_command = "/refresh"
status_banner = true
retention = "delete"

[source.pull_requests.sync]
mode = "semantic_pr"
branch = "monochange/sync-release"
title = "chore(release): sync {{{{ cut_id }}}} to {{{{ base }}}}"
auto_merge = false

[package.core]
path = "."
type = "cargo"
version_format = "primary"
tag = true
release = true
changelog = "CHANGELOG.md"
"#
	);
	fs::write(root.join("monochange.toml"), config_toml).unwrap();
	fs::write(
		root.join("Cargo.toml"),
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
	)
	.unwrap();
	fs::create_dir_all(root.join("src")).unwrap();
	fs::write(
		root.join("src/lib.rs"),
		"pub fn version_tag() -> &'static str { \"v1\" }\n",
	)
	.unwrap();
	fs::write(
		root.join("CHANGELOG.md"),
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
	)
	.unwrap();
	fs::create_dir_all(root.join(".changeset")).unwrap();
	fs::write(
		root.join(".changeset/feat-a.md"),
		"---\ncore: patch\n---\n\nPatch included in M1.\n",
	)
	.unwrap();
	run_test_git(root, &["add", "."]);
	run_test_git(root, &["commit", "-m", "feat: green commit M1"]);
	let m1 = run_test_git(root, &["rev-parse", "HEAD"]);

	fs::write(
		root.join(".changeset/breaking-b.md"),
		"---\ncore: major\n---\n\nBreaking change landed on M2.\n",
	)
	.unwrap();
	fs::write(
		root.join("src/lib.rs"),
		"pub fn version_tag() -> &'static str { \"v2\" }\n",
	)
	.unwrap();
	run_test_git(root, &["add", "."]);
	run_test_git(root, &["commit", "-m", "feat!: failing commit M2"]);
	let m2 = run_test_git(root, &["rev-parse", "HEAD"]);
	run_test_git(root, &["push", "-u", "origin", "main"]);

	(origin_dir, repo_dir, m1, m2)
}

fn load_cut_test_config(root: &Path, api_url: &str) -> monochange_core::WorkspaceConfiguration {
	let mut configuration = load_workspace_configuration(root).unwrap();
	configuration.source.as_mut().unwrap().api_url = Some(api_url.to_string());
	configuration
}

#[test]
fn cut_prepare_and_standalone_open_release_request_use_latest_green_and_exclude_newer_commits() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (origin_dir, repo_dir, m1, m2) = init_cut_repo_with_origin("latest_green");
		let root = repo_dir.path();
		let configuration = load_cut_test_config(root, &server.base_url());

		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;
		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST).path("/graphql");
				then.status(200).json_body(serde_json::json!({
					"data": {
						"repository": {
							"ref": {
								"target": {
									"history": {
										"nodes": [
											{
												"oid": m2,
												"statusCheckRollup": { "state": "FAILURE" }
											},
											{
												"oid": m1,
												"statusCheckRollup": { "state": "SUCCESS" }
											}
										]
									}
								}
							}
						}
					}
				}));
			})
			.await;
		let create_pr = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/pulls");
				then.status(201).json_body(serde_json::json!({
					"number": 88,
					"node_id": "PR_kwDO_test_88",
					"html_url": "https://github.com/acme/widgets/pull/88"
				}));
			})
			.await;
		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/issues/88/labels");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;

		temp_env::async_with_vars(
			[
				("GITHUB_TOKEN", Some("test-token")),
				("GITHUB_REPOSITORY", Some("acme/widgets")),
			],
			async {
				// 1. Dry-run prepare computes plan from M1 (1.0.1) without mutating HEAD (stays M2),
				// and follow-up dry-run commit/open with matching `--from M1` reuse the dry-run plan.
				let prepare_cmd = synthetic_step_command_definition("prepare-release").unwrap();
				let dry_out = execute_cli_command_with_options(
					root,
					&configuration,
					&prepare_cmd,
					ExecuteCliCommandOptions {
						dry_run: true,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let dry_json: serde_json::Value = serde_json::from_str(&dry_out).unwrap();
				assert_eq!(dry_json["version"], serde_json::json!("1.0.1"));
				let dry_changeset_paths: Vec<&str> = dry_json["changesets"]
					.as_array()
					.unwrap()
					.iter()
					.filter_map(|entry| entry["path"].as_str())
					.collect();
				assert_eq!(dry_changeset_paths, vec![".changeset/feat-a.md"]);
				assert_eq!(run_test_git(root, &["rev-parse", "HEAD"]), m2);

				let commit_cmd = synthetic_step_command_definition("commit-release").unwrap();
				let mut dry_commit_inputs = format_input("json");
				dry_commit_inputs.insert("from".to_string(), vec![m1.clone()]);
				dry_commit_inputs.insert("refresh".to_string(), vec!["true".to_string()]);
				dry_commit_inputs.insert("commit_backend".to_string(), vec!["hosted".to_string()]);
				let dry_commit_out = execute_cli_command_with_options(
					root,
					&configuration,
					&commit_cmd,
					ExecuteCliCommandOptions {
						dry_run: true,
						quiet: true,
						show_diff: false,
						inputs: dry_commit_inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let dry_commit_json: serde_json::Value =
					serde_json::from_str(&dry_commit_out).unwrap();
				assert_eq!(
					dry_commit_json["release_commit"]["status"],
					serde_json::json!("dry_run")
				);

				let mut bad_commit_inputs = format_input("json");
				bad_commit_inputs.insert("from".to_string(), vec![m2.clone()]);
				bad_commit_inputs.insert("refresh".to_string(), vec!["true".to_string()]);
				let bad_commit_err = execute_cli_command_with_options(
					root,
					&configuration,
					&commit_cmd,
					ExecuteCliCommandOptions {
						dry_run: true,
						quiet: true,
						show_diff: false,
						inputs: bad_commit_inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap_err();
				assert!(bad_commit_err.to_string().contains("does not match"));

				// 2. Dirty working tree fails closed before switching to M1.
				fs::write(root.join("untracked.txt"), "dirty").unwrap();
				let dirty_err = execute_cli_command_with_options(
					root,
					&configuration,
					&prepare_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap_err();
				assert!(dirty_err.to_string().contains("uncommitted changes"));
				fs::remove_file(root.join("untracked.txt")).unwrap();

				// 3. Live prepare switches checkout to M1 and plans ONLY 1.0.1 from M1.
				let live_out = execute_cli_command_with_options(
					root,
					&configuration,
					&prepare_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let live_json: serde_json::Value = serde_json::from_str(&live_out).unwrap();
				assert_eq!(live_json["version"], serde_json::json!("1.0.1"));
				assert_eq!(run_test_git(root, &["rev-parse", "HEAD"]), m1);
				assert!(
					fs::read_to_string(root.join("src/lib.rs"))
						.unwrap()
						.contains("\"v1\"")
				);

				// 4. Mismatched `--from M2` on standalone `open-release-request` fails closed.
				let open_cmd = synthetic_step_command_definition("open-release-request").unwrap();
				let mut mismatch_inputs = format_input("json");
				mismatch_inputs.insert("from".to_string(), vec![m2.clone()]);
				let mismatch_err = execute_cli_command_with_options(
					root,
					&configuration,
					&open_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: mismatch_inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap_err();
				assert!(mismatch_err.to_string().contains("does not match"));

				// 5. Standalone `open-release-request` pushes `release/v1.0.1` at M1 and
				// `monochange/release/v1.0.1` rooted at M1 with ONLY M1's code & changeset.
				let open_out = execute_cli_command_with_options(
					root,
					&configuration,
					&open_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let open_json: serde_json::Value = serde_json::from_str(&open_out).unwrap();
				assert_eq!(
					open_json["release_request"]["base_branch"],
					serde_json::json!("release/v1.0.1")
				);
				assert_eq!(
					open_json["release_request"]["head_branch"],
					serde_json::json!("monochange/release/v1.0.1")
				);
			},
		)
		.await;

		create_pr.assert_async().await;
		let origin_cut_base = run_test_git(
			origin_dir.path(),
			&["rev-parse", "refs/heads/release/v1.0.1"],
		);
		assert_eq!(origin_cut_base, m1);
		let origin_head_parent = run_test_git(
			origin_dir.path(),
			&["rev-parse", "refs/heads/monochange/release/v1.0.1^1"],
		);
		assert_eq!(origin_head_parent, m1);
		let origin_lib = run_test_git(
			origin_dir.path(),
			&["show", "refs/heads/monochange/release/v1.0.1:src/lib.rs"],
		);
		assert!(
			origin_lib.contains("\"v1\""),
			"expected v1 code, got: {origin_lib}"
		);
		let origin_cargo = run_test_git(
			origin_dir.path(),
			&["show", "refs/heads/monochange/release/v1.0.1:Cargo.toml"],
		);
		assert!(origin_cargo.contains("version = \"1.0.1\""));
	});
}

struct RollingCohortHistoryFixture {
	repo_dir: tempfile::TempDir,
	no_config_commit: String,
	legacy_config_commit: String,
	historical_cohort_commit: String,
	head_commit: String,
}

fn init_rolling_cohort_history_repo() -> RollingCohortHistoryFixture {
	let repo_dir = tempdir().unwrap_or_else(|error| panic!("repo tempdir: {error}"));
	let root = repo_dir.path();
	run_test_git(root, &["init", "-b", "main"]);
	run_test_git(root, &["config", "user.name", "monochange tests"]);
	run_test_git(root, &["config", "user.email", "monochange@example.com"]);
	run_test_git(root, &["config", "commit.gpgsign", "false"]);

	fs::write(
		root.join("Cargo.toml"),
		"[workspace]\nmembers = [\"crates/api\", \"crates/sdk\", \"crates/tool\"]\nresolver = \"2\"\n",
	)
	.unwrap();
	for (dir, cargo_toml, lib_rs, changelog) in [
		(
			"crates/api",
			"[package]\nname = \"api\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
			"pub fn api_rev() -> &'static str { \"m1\" }\n",
			"# Changelog\n\n## 1.0.0\n\n- Initial api\n",
		),
		(
			"crates/sdk",
			"[package]\nname = \"sdk\"\nversion = \"1.0.0\"\nedition = \"2021\"\n\n[dependencies]\napi = { path = \"../api\", version = \"1.0.0\" }\n",
			"pub fn sdk_rev() -> &'static str { \"m1\" }\n",
			"# Changelog\n\n## 1.0.0\n\n- Initial sdk\n",
		),
		(
			"crates/tool",
			"[package]\nname = \"tool\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
			"pub fn tool_rev() -> &'static str { \"m1\" }\n",
			"# Changelog\n\n## 1.0.0\n\n- Initial tool\n",
		),
	] {
		fs::create_dir_all(root.join(dir).join("src")).unwrap();
		fs::write(root.join(dir).join("Cargo.toml"), cargo_toml).unwrap();
		fs::write(root.join(dir).join("src/lib.rs"), lib_rs).unwrap();
		fs::write(root.join(dir).join("CHANGELOG.md"), changelog).unwrap();
	}
	fs::create_dir_all(root.join(".changeset")).unwrap();
	fs::write(
		root.join(".changeset/api-init.md"),
		"---\napi: patch\n---\n\nInitial legacy patch.\n",
	)
	.unwrap();
	run_test_git(root, &["add", "."]);
	run_test_git(
		root,
		&["commit", "-m", "chore: initial repo without config"],
	);
	let no_config_commit = run_test_git(root, &["rev-parse", "HEAD"]);

	let base_config = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[package.api]
path = "crates/api"
type = "cargo"
changelog = "crates/api/CHANGELOG.md"

[package.sdk]
path = "crates/sdk"
type = "cargo"
changelog = "crates/sdk/CHANGELOG.md"

[package.tool]
path = "crates/tool"
type = "cargo"
changelog = "crates/tool/CHANGELOG.md"
"#;
	fs::write(root.join("monochange.toml"), base_config).unwrap();
	run_test_git(root, &["add", "monochange.toml"]);
	run_test_git(root, &["commit", "-m", "chore: add legacy config"]);
	let legacy_config_commit = run_test_git(root, &["rev-parse", "HEAD"]);

	let m1_config = format!(
		"{base_config}\n[cohort.backend]\nmembers = [\"api\"]\ncross_cohort_bumps = \"handoff\"\n\n[cohort.sdk]\nmembers = [\"sdk\"]\n"
	);
	fs::write(root.join("monochange.toml"), m1_config).unwrap();
	fs::remove_file(root.join(".changeset/api-init.md")).unwrap();
	fs::write(
		root.join(".changeset/api-fix.md"),
		"---\napi: patch\n---\n\nFix API at M1.\n",
	)
	.unwrap();
	fs::write(
		root.join(".changeset/sdk-feat.md"),
		"---\nsdk: minor\n---\n\nAdd SDK feature at M1.\n",
	)
	.unwrap();
	fs::write(
		root.join(".changeset/tool-patch.md"),
		"---\ntool: patch\n---\n\nPatch tool at M1.\n",
	)
	.unwrap();
	run_test_git(root, &["add", "-A"]);
	run_test_git(root, &["commit", "-m", "feat: rolling cohorts at M1"]);
	let historical_cohort_commit = run_test_git(root, &["rev-parse", "HEAD"]);

	// On HEAD (M2), swap `api` and `sdk` ownership, move `tool` out of implicit
	// `default` into a brand-new `ops` cohort, and land major changesets.
	let m2_config = format!(
		"{base_config}\n[cohort.backend]\nmembers = [\"sdk\"]\n\n[cohort.sdk]\nmembers = [\"api\"]\n\n[cohort.ops]\nmembers = [\"tool\"]\n"
	);
	fs::write(root.join("monochange.toml"), m2_config).unwrap();
	fs::write(
		root.join(".changeset/api-major-m2.md"),
		"---\napi: major\n---\n\nBreaking API change on M2.\n",
	)
	.unwrap();
	fs::write(
		root.join(".changeset/tool-major-m2.md"),
		"---\ntool: major\n---\n\nBreaking tool change on M2.\n",
	)
	.unwrap();
	run_test_git(root, &["add", "-A"]);
	run_test_git(
		root,
		&["commit", "-m", "feat!: change cohort ownership on M2"],
	);
	let head_commit = run_test_git(root, &["rev-parse", "HEAD"]);

	RollingCohortHistoryFixture {
		repo_dir,
		no_config_commit,
		legacy_config_commit,
		historical_cohort_commit,
		head_commit,
	}
}

fn assert_no_temp_cut_paths(execution: &PreparedReleaseExecution, repo_root: &Path) {
	assert_eq!(execution.prepared_release.plan.workspace_root, repo_root);
	for path in &execution.prepared_release.changeset_paths {
		assert!(
			!path.to_string_lossy().contains("cut-snapshot"),
			"changeset_path leaked temp worktree: {}",
			path.display()
		);
		if path.is_absolute() {
			assert!(
				path.starts_with(repo_root),
				"absolute changeset_path {} must be rooted at {}",
				path.display(),
				repo_root.display()
			);
		}
	}
	for changeset in &execution.prepared_release.changesets {
		assert!(
			!changeset.path.to_string_lossy().contains("cut-snapshot"),
			"changeset.path leaked temp worktree: {}",
			changeset.path.display()
		);
	}
	for path in execution
		.prepared_release
		.changed_files
		.iter()
		.chain(&execution.prepared_release.updated_changelogs)
		.chain(&execution.prepared_release.deleted_changesets)
		.chain(&execution.handoff_changesets)
	{
		assert!(
			!path.to_string_lossy().contains("cut-snapshot"),
			"execution path leaked temp worktree: {}",
			path.display()
		);
	}
	for changelog in &execution.prepared_release.changelogs {
		assert!(
			!changelog.path.to_string_lossy().contains("cut-snapshot"),
			"changelog.path leaked temp worktree: {}",
			changelog.path.display()
		);
	}
	for diff in &execution.file_diffs {
		assert!(
			!diff.path.to_string_lossy().contains("cut-snapshot"),
			"file_diff.path leaked temp worktree: {}",
			diff.path.display()
		);
	}
}

#[test]
fn prepare_release_from_cut_base_commit_uses_historical_cohort_ownership_and_implicit_default() {
	crate::tests::block_on_in_context(async {
		let fixture = init_rolling_cohort_history_repo();
		let root = fixture.repo_dir.path();
		let head_loaded =
			monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let default = monochange_core::cohort::CohortSelector::Default;

		// 1. Dry-run for `backend` at M1 must use M1 ownership (`api`, NOT `sdk`
		// from HEAD) and M1's patch changeset (1.0.1, NOT M2's 2.0.0).
		let backend_exec = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&backend,
			&fixture.historical_cohort_commit,
			true,
			true,
			false,
		)
		.await
		.unwrap();
		assert_eq!(
			backend_exec.prepared_release.released_packages,
			vec!["api".to_string()]
		);
		assert_eq!(
			backend_exec.prepared_release.version.as_deref(),
			Some("1.0.1")
		);
		assert_eq!(
			backend_exec.handoff_changesets.len(),
			1,
			"expected a handoff changeset for downstream `sdk`"
		);
		assert!(
			!backend_exec.handoff_changesets[0].is_absolute(),
			"handoff path should stay workspace-relative: {}",
			backend_exec.handoff_changesets[0].display()
		);
		assert!(
			!backend_exec
				.prepared_release
				.changed_files
				.iter()
				.any(|path| path.starts_with("crates/sdk") || path.starts_with("crates/tool")),
			"sibling cohorts must not appear in backend changed_files: {:?}",
			backend_exec.prepared_release.changed_files
		);
		assert_no_temp_cut_paths(&backend_exec, root);
		assert_eq!(
			run_test_git(root, &["rev-parse", "HEAD"]),
			fixture.head_commit
		);
		assert!(run_test_git(root, &["status", "--porcelain"]).is_empty());

		// 2. Dry-run for implicit `default` at M1 must plan ONLY `tool` (which was
		// unassigned at M1 even though HEAD moved it to `[cohort.ops]`).
		let default_exec = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&default,
			&fixture.historical_cohort_commit,
			true,
			true,
			false,
		)
		.await
		.unwrap();
		assert_eq!(
			default_exec.prepared_release.released_packages,
			vec!["tool".to_string()]
		);
		assert_eq!(
			default_exec.prepared_release.version.as_deref(),
			Some("1.0.1")
		);
		assert!(default_exec.handoff_changesets.is_empty());
		assert!(
			!default_exec
				.prepared_release
				.changed_files
				.iter()
				.any(|path| path.starts_with("crates/api") || path.starts_with("crates/sdk")),
			"named cohorts must not appear in default changed_files: {:?}",
			default_exec.prepared_release.changed_files
		);
		assert_no_temp_cut_paths(&default_exec, root);
		assert_eq!(
			run_test_git(root, &["rev-parse", "HEAD"]),
			fixture.head_commit
		);
	});
}

#[test]
fn prepare_release_from_cut_base_commit_fails_closed_for_missing_cohort_or_config_and_preserves_legacy_fallback()
 {
	crate::tests::block_on_in_context(async {
		let fixture = init_rolling_cohort_history_repo();
		let root = fixture.repo_dir.path();
		let mut head_loaded =
			monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();
		head_loaded.configuration.source.as_mut().unwrap().api_url =
			Some("http://fallback-api.invalid".to_string());
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let ops = monochange_core::cohort::CohortSelector::named("ops").unwrap();
		let default = monochange_core::cohort::CohortSelector::Default;

		// 1. Named cohort `ops` declared on HEAD but absent at M1 fails closed.
		let missing_named = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&ops,
			&fixture.historical_cohort_commit,
			true,
			false,
			false,
		)
		.await
		.unwrap_err()
		.to_string();
		assert!(
			missing_named.contains("cohort `ops` is not declared")
				&& missing_named.contains("default, backend, sdk"),
			"unexpected missing cohort error: {missing_named}"
		);

		// 2. Snapshot with legacy `monochange.toml` (no `[cohort.*]`) rejects a named cohort.
		let no_cohorts_err = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&backend,
			&fixture.legacy_config_commit,
			true,
			false,
			false,
		)
		.await
		.unwrap_err()
		.to_string();
		assert!(
			no_cohorts_err.contains("does not declare any release cohorts"),
			"unexpected no-cohorts error: {no_cohorts_err}"
		);

		// 3. Snapshot without `monochange.toml` fails closed for both a named cohort
		// and a cohort-enabled workspace requesting `default`.
		let no_config_named = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&backend,
			&fixture.no_config_commit,
			true,
			false,
			false,
		)
		.await
		.unwrap_err()
		.to_string();
		assert!(
			no_config_named.contains("snapshot has no `monochange.toml` configuration"),
			"unexpected no-config named error: {no_config_named}"
		);

		let no_config_cohort_default = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&default,
			&fixture.no_config_commit,
			true,
			false,
			false,
		)
		.await
		.unwrap_err()
		.to_string();
		assert!(
			no_config_cohort_default.contains("snapshot has no `monochange.toml` configuration"),
			"unexpected no-config default error: {no_config_cohort_default}"
		);

		// 4. Legacy no-cohort workspace still falls back when snapshot omits `monochange.toml`,
		// and API URL fallback still applies when snapshot `monochange.toml` omits `api_url`.
		let legacy_fallback = monochange_config::LoadedWorkspaceConfiguration {
			configuration: head_loaded.configuration.clone(),
			cohorts: Vec::new(),
			resolved_cohorts: Vec::new(),
		};
		let legacy_exec = prepare_release_from_cut_base_commit(
			root,
			&legacy_fallback,
			&default,
			&fixture.no_config_commit,
			true,
			false,
			false,
		)
		.await
		.unwrap();
		assert_eq!(
			legacy_exec.prepared_release.released_packages,
			vec!["api".to_string(), "sdk".to_string()]
		);
		assert_eq!(
			legacy_exec.prepared_release.version.as_deref(),
			Some("1.0.1")
		);
		assert_no_temp_cut_paths(&legacy_exec, root);

		let loaded_with_api_fallback =
			load_cut_workspace_configuration(root, &head_loaded, &ops, &fixture.head_commit)
				.unwrap();
		assert_eq!(
			loaded_with_api_fallback
				.configuration
				.source
				.as_ref()
				.and_then(|source| source.api_url.as_deref()),
			Some("http://fallback-api.invalid")
		);

		// 5. A snapshot may combine `[cohort.*]` with `strategy = "cut"`.
		let cut_config = fs::read_to_string(root.join("monochange.toml")).unwrap();
		let cut_with_cohorts = cut_config.replacen(
			"repo = \"widgets\"\n",
			"repo = \"widgets\"\n\n[source.pull_requests]\nstrategy = \"cut\"\n",
			1,
		);
		fs::write(root.join("monochange.toml"), cut_with_cohorts).unwrap();
		run_test_git(root, &["add", "monochange.toml"]);
		run_test_git(root, &["commit", "-m", "chore: cut strategy with cohorts"]);
		let cut_commit = run_test_git(root, &["rev-parse", "HEAD"]);
		run_test_git(root, &["reset", "--hard", &fixture.head_commit]);

		let cut_exec = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&ops,
			&cut_commit,
			true,
			false,
			false,
		)
		.await
		.unwrap();
		assert_no_temp_cut_paths(&cut_exec, root);
	});
}

#[test]
fn prepare_release_from_cut_base_commit_real_writes_detach_preserve_siblings_and_reject_dirty_tree()
{
	crate::tests::block_on_in_context(async {
		let fixture = init_rolling_cohort_history_repo();
		let root = fixture.repo_dir.path();
		let head_loaded =
			monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();

		// 1. Dirty worktree is rejected before detaching or writing anything.
		fs::write(root.join("untracked.txt"), "dirty\n").unwrap();
		let dirty_err = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&backend,
			&fixture.historical_cohort_commit,
			false,
			false,
			false,
		)
		.await
		.unwrap_err()
		.to_string();
		assert!(
			dirty_err.contains("uncommitted changes"),
			"unexpected dirty worktree error: {dirty_err}"
		);
		assert_eq!(
			run_test_git(root, &["rev-parse", "HEAD"]),
			fixture.head_commit
		);
		fs::remove_file(root.join("untracked.txt")).unwrap();

		let expected_sdk_cargo = run_test_git(
			root,
			&[
				"show",
				&format!("{}:crates/sdk/Cargo.toml", fixture.historical_cohort_commit),
			],
		);
		let expected_sdk_changelog = run_test_git(
			root,
			&[
				"show",
				&format!(
					"{}:crates/sdk/CHANGELOG.md",
					fixture.historical_cohort_commit
				),
			],
		);
		let expected_sdk_changeset = run_test_git(
			root,
			&[
				"show",
				&format!(
					"{}:.changeset/sdk-feat.md",
					fixture.historical_cohort_commit
				),
			],
		);
		let expected_tool_cargo = run_test_git(
			root,
			&[
				"show",
				&format!(
					"{}:crates/tool/Cargo.toml",
					fixture.historical_cohort_commit
				),
			],
		);
		let expected_tool_changelog = run_test_git(
			root,
			&[
				"show",
				&format!(
					"{}:crates/tool/CHANGELOG.md",
					fixture.historical_cohort_commit
				),
			],
		);
		let expected_tool_changeset = run_test_git(
			root,
			&[
				"show",
				&format!(
					"{}:.changeset/tool-patch.md",
					fixture.historical_cohort_commit
				),
			],
		);

		// 2. Real prepare detaches HEAD to M1, writes ONLY `backend`'s M1 member (`api`),
		// writes the handoff changeset for `sdk`, and leaves every sibling file untouched.
		let live_exec = prepare_release_from_cut_base_commit(
			root,
			&head_loaded,
			&backend,
			&fixture.historical_cohort_commit,
			false,
			false,
			false,
		)
		.await
		.unwrap();
		assert_eq!(
			run_test_git(root, &["rev-parse", "HEAD"]),
			fixture.historical_cohort_commit
		);
		assert_eq!(
			live_exec.prepared_release.released_packages,
			vec!["api".to_string()]
		);
		assert_eq!(live_exec.prepared_release.version.as_deref(), Some("1.0.1"));
		assert_eq!(live_exec.handoff_changesets.len(), 1);
		assert!(root.join(&live_exec.handoff_changesets[0]).is_file());
		assert!(
			fs::read_to_string(root.join("crates/api/Cargo.toml"))
				.unwrap()
				.contains("version = \"1.0.1\"")
		);
		assert!(
			fs::read_to_string(root.join("crates/api/CHANGELOG.md"))
				.unwrap()
				.contains("Fix API at M1.")
		);
		assert!(!root.join(".changeset/api-fix.md").exists());
		assert!(!root.join(".changeset/api-major-m2.md").exists());

		// Sibling manifests, changelogs, and changesets must stay unchanged.
		assert_eq!(
			fs::read_to_string(root.join("crates/sdk/Cargo.toml"))
				.unwrap()
				.trim(),
			expected_sdk_cargo
		);
		assert_eq!(
			fs::read_to_string(root.join("crates/sdk/CHANGELOG.md"))
				.unwrap()
				.trim(),
			expected_sdk_changelog
		);
		assert_eq!(
			fs::read_to_string(root.join(".changeset/sdk-feat.md"))
				.unwrap()
				.trim(),
			expected_sdk_changeset
		);
		assert_eq!(
			fs::read_to_string(root.join("crates/tool/Cargo.toml"))
				.unwrap()
				.trim(),
			expected_tool_cargo
		);
		assert_eq!(
			fs::read_to_string(root.join("crates/tool/CHANGELOG.md"))
				.unwrap()
				.trim(),
			expected_tool_changelog
		);
		assert_eq!(
			fs::read_to_string(root.join(".changeset/tool-patch.md"))
				.unwrap()
				.trim(),
			expected_tool_changeset
		);
	});
}

#[test]
fn normalize_cut_prepared_execution_paths_rebases_handoff_changesets_and_temp_paths() {
	let temp = tempdir().unwrap();
	let from_root = temp.path().join("cut-snapshot");
	fs::create_dir_all(&from_root).unwrap();
	let to_root = PathBuf::from("/workspace/repo");

	let mut prepared = sample_prepared_release();
	prepared.plan.workspace_root = from_root.clone();
	prepared.changeset_paths = vec![from_root.join(".changeset/api-fix.md")];
	prepared.changesets = vec![monochange_core::PreparedChangeset {
		path: from_root.join(".changeset/api-fix.md"),
		summary: Some("Fix API".to_string()),
		details: None,
		targets: Vec::new(),
		context: None,
	}];
	prepared.changed_files = vec![from_root.join("crates/api/Cargo.toml")];
	prepared.changelogs = vec![PreparedChangelog {
		owner_id: "api".to_string(),
		owner_kind: ReleaseOwnerKind::Package,
		output: "default".to_string(),
		stream: "default".to_string(),
		path: from_root.join("crates/api/CHANGELOG.md"),
		format: monochange_core::ChangelogFormat::Monochange,
		notes: monochange_core::ReleaseNotesDocument {
			title: "1.0.1".to_string(),
			summary: Vec::new(),
			sections: Vec::new(),
		},
		rendered: String::new(),
	}];
	prepared.updated_changelogs = vec![from_root.join("crates/api/CHANGELOG.md")];
	prepared.deleted_changesets = vec![from_root.join(".changeset/api-fix.md")];

	let mut execution = PreparedReleaseExecution {
		prepared_release: prepared,
		handoff_changesets: vec![
			from_root.join(".changeset/handoff-abs.md"),
			PathBuf::from(".changeset/handoff-rel.md"),
		],
		cohort_fingerprint: None,
		file_diffs: vec![PreparedFileDiff {
			path: from_root.join("crates/api/Cargo.toml"),
			diff: String::new(),
			display_diff: String::new(),
		}],
		phase_timings: Vec::new(),
		warnings: Vec::new(),
	};

	normalize_cut_prepared_execution_paths(&mut execution, &from_root, &to_root);

	assert_eq!(execution.prepared_release.plan.workspace_root, to_root);
	assert_eq!(
		execution.prepared_release.changeset_paths,
		vec![to_root.join(".changeset/api-fix.md")]
	);
	assert_eq!(
		execution.prepared_release.changesets[0].path,
		to_root.join(".changeset/api-fix.md")
	);
	assert_eq!(
		execution.prepared_release.changed_files,
		vec![to_root.join("crates/api/Cargo.toml")]
	);
	assert_eq!(
		execution.prepared_release.changelogs[0].path,
		to_root.join("crates/api/CHANGELOG.md")
	);
	assert_eq!(
		execution.prepared_release.updated_changelogs,
		vec![to_root.join("crates/api/CHANGELOG.md")]
	);
	assert_eq!(
		execution.prepared_release.deleted_changesets,
		vec![to_root.join(".changeset/api-fix.md")]
	);
	assert_eq!(
		execution.handoff_changesets,
		vec![
			to_root.join(".changeset/handoff-abs.md"),
			PathBuf::from(".changeset/handoff-rel.md"),
		]
	);
	assert_eq!(
		execution.file_diffs[0].path,
		to_root.join("crates/api/Cargo.toml")
	);
}

#[test]
fn cut_live_lookup_errors_fail_closed() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, _m1, _m2) = init_cut_repo_with_origin("latest_green");
		let root = repo_dir.path();
		let configuration = load_cut_test_config(root, &server.base_url());

		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open");
				then.status(500)
					.json_body(serde_json::json!({ "message": "upstream failure" }));
			})
			.await;

		temp_env::async_with_vars(
			[
				("GITHUB_TOKEN", Some("test-token")),
				("GITHUB_REPOSITORY", Some("acme/widgets")),
			],
			async {
				let open_cmd = synthetic_step_command_definition("open-release-request").unwrap();
				let open_err = execute_cli_command_with_options(
					root,
					&configuration,
					&open_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap_err();
				assert!(
					open_err.to_string().contains("500")
						|| open_err.to_string().contains("upstream failure"),
					"unexpected error: {open_err}"
				);

				let prepare_cmd = synthetic_step_command_definition("prepare-release").unwrap();
				let prepare_err = execute_cli_command_with_options(
					root,
					&configuration,
					&prepare_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap_err();
				assert!(
					prepare_err.to_string().contains("500")
						|| prepare_err.to_string().contains("upstream failure"),
					"unexpected prepare error: {prepare_err}"
				);
			},
		)
		.await;
	});
}

#[test]
fn standalone_open_release_request_updates_sticky_banner_without_prepared_artifact() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) = init_cut_repo_with_origin("latest_green");
		let root = repo_dir.path();
		let configuration = load_cut_test_config(root, &server.base_url());

		let existing_meta = monochange_hosting::cut::render_cut_metadata_comment(
			&monochange_hosting::cut::CutMetadata {
				cut_id: "v1.0.1".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: "release/v1.0.1".to_string(),
				head_branch: "monochange/release/v1.0.1".to_string(),
				cut_base_commit: m1.clone(),
				release_commit: None,
				targets: vec!["core@1.0.1".to_string()],
			},
		);
		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open");
				then.status(200).json_body(serde_json::json!([{
					"number": 77,
					"node_id": "PR_kwDO_test_77",
					"title": "chore(release): prepare release v1.0.1",
					"body": format!("## Prepared release\n\n{existing_meta}"),
					"html_url": "https://github.com/acme/widgets/pull/77",
					"head": { "ref": "monochange/release/v1.0.1", "sha": "deadbeef" },
					"base": { "ref": "release/v1.0.1" }
				}]));
			})
			.await;
		let patch_pr = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::PATCH)
					.path("/repos/acme/widgets/pulls/77")
					.body_includes("1 newer commit")
					.body_includes(".changeset/breaking-b.md");
				then.status(200).json_body(serde_json::json!({
					"number": 77,
					"node_id": "PR_kwDO_test_77",
					"html_url": "https://github.com/acme/widgets/pull/77"
				}));
			})
			.await;

		temp_env::async_with_vars(
			[
				("GITHUB_TOKEN", Some("test-token")),
				("GITHUB_REPOSITORY", Some("acme/widgets")),
			],
			async {
				// Standalone `commit-release --commit-backend hosted` also skips when sticky PR is open.
				let commit_cmd = synthetic_step_command_definition("commit-release").unwrap();
				let mut hosted_commit_inputs = format_input("json");
				hosted_commit_inputs
					.insert("commit_backend".to_string(), vec!["hosted".to_string()]);
				let commit_output = execute_cli_command_with_options(
					root,
					&configuration,
					&commit_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: hosted_commit_inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let commit_json: serde_json::Value = serde_json::from_str(&commit_output).unwrap();
				assert_eq!(
					commit_json["active_cut_pr"]["number"],
					serde_json::json!(77)
				);

				let open_cmd = synthetic_step_command_definition("open-release-request").unwrap();
				let output = execute_cli_command_with_options(
					root,
					&configuration,
					&open_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let json: serde_json::Value = serde_json::from_str(&output).unwrap();
				assert!(
					json["release_request_result"]
						.as_str()
						.is_some_and(|result| result.contains("#77") && result.contains("banner")),
					"unexpected output: {output}"
				);
			},
		)
		.await;

		patch_pr.assert_async().await;
	});
}

#[test]
fn sticky_banner_body_counts_for_the_selected_cohort_unless_disabled() {
	crate::tests::block_on_in_context(async {
		let (_origin_dir, repo_dir, m1, _m2) = init_cut_repo_with_origin("head");
		let root = repo_dir.path();
		let configuration = load_workspace_configuration(root).unwrap();
		let mut source = configuration.source.clone().unwrap();
		// Frozen cuts are still rejected together with cohorts, so declare the
		// cohort here instead of in `monochange.toml`.
		let loaded = monochange_config::LoadedWorkspaceConfiguration {
			configuration,
			cohorts: vec![
				serde_json::from_value(serde_json::json!({ "id": "backend", "members": ["core"] }))
					.unwrap(),
			],
			resolved_cohorts: Vec::new(),
		};
		let metadata = monochange_hosting::cut::render_cut_metadata_comment(
			&monochange_hosting::cut::CutMetadata {
				cut_id: "v1.0.1".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: "release/v1.0.1".to_string(),
				head_branch: "monochange/release/v1.0.1".to_string(),
				cut_base_commit: m1,
				release_commit: None,
				targets: Vec::new(),
			},
		);
		let active_pr = monochange_core::ActiveCutPullRequest {
			number: 7,
			head_branch: "monochange/release/v1.0.1".to_string(),
			base_branch: "release/v1.0.1".to_string(),
			title: "chore(release): prepare release v1.0.1".to_string(),
			body: metadata.clone(),
			url: "https://github.com/acme/widgets/pull/7".to_string(),
			head_sha: None,
		};
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let default = monochange_core::cohort::CohortSelector::Default;

		let body = build_sticky_banner_body(root, &loaded, &backend, &source, &active_pr)
			.await
			.unwrap();
		assert!(body.contains("**1 newer commit** (1 changeset)"), "{body}");
		assert!(body.contains(".changeset/breaking-b.md"), "{body}");

		let body = build_sticky_banner_body(root, &loaded, &default, &source, &active_pr)
			.await
			.unwrap();
		assert!(body.contains("up to date with `main`"), "{body}");

		source.pull_requests.cut.status_banner = false;
		let body = build_sticky_banner_body(root, &loaded, &backend, &source, &active_pr)
			.await
			.unwrap();
		assert_eq!(body, metadata);
	});
}

#[test]
fn open_sync_request_works_both_single_invocation_and_after_separate_sync_release() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (origin_dir, repo_dir, _m1, _m2) = init_cut_repo_with_origin("head");
		let root = repo_dir.path();
		let configuration = load_cut_test_config(root, &server.base_url());

		// Cut, commit, and tag v2.0.0 on release/v2.0.0.
		run_test_git(root, &["checkout", "-b", "monochange/release/v2.0.0"]);
		let prepare_cmd = synthetic_step_command_definition("prepare-release").unwrap();
		let _ = execute_cli_command_with_options(
			root,
			&configuration,
			&prepare_cmd,
			ExecuteCliCommandOptions {
				dry_run: false,
				quiet: true,
				show_diff: false,
				inputs: format_input("json"),
				prepared_release_path: None,
				progress_format: ProgressFormat::Auto,
				progress: None,
			},
		)
		.await
		.unwrap();
		let commit_cmd = synthetic_step_command_definition("commit-release").unwrap();
		let _ = execute_cli_command_with_options(
			root,
			&configuration,
			&commit_cmd,
			ExecuteCliCommandOptions {
				dry_run: false,
				quiet: true,
				show_diff: false,
				inputs: format_input("json"),
				prepared_release_path: None,
				progress_format: ProgressFormat::Auto,
				progress: None,
			},
		)
		.await
		.unwrap();
		let rel_commit = run_test_git(root, &["rev-parse", "HEAD"]);
		run_test_git(root, &["checkout", "-B", "release/v2.0.0"]);
		run_test_git(root, &["tag", "v2.0.0"]);
		run_test_git(root, &["checkout", "main"]);
		fs::write(root.join("extra.txt"), "main kept moving\n").unwrap();
		run_test_git(root, &["add", "extra.txt"]);
		run_test_git(root, &["commit", "-m", "chore: extra commit on main"]);
		let main_head = run_test_git(root, &["rev-parse", "HEAD"]);
		run_test_git(root, &["push", "origin", "main"]);

		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;
		let create_sync_pr = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/pulls");
				then.status(201).json_body(serde_json::json!({
					"number": 99,
					"node_id": "PR_kwDO_test_99",
					"html_url": "https://github.com/acme/widgets/pull/99"
				}));
			})
			.await;
		server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/issues/99/labels");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;

		temp_env::async_with_vars(
			[
				("GITHUB_TOKEN", Some("test-token")),
				("GITHUB_REPOSITORY", Some("acme/widgets")),
			],
			async {
				// 1. Two-step sequence: `step sync-release` writes marker on disk, then standalone
				// `step open-sync-request` STILL opens the sync PR instead of skipping as up_to_date!
				let sync_cmd = synthetic_step_command_definition("sync-release").unwrap();
				let mut sync_inputs = format_input("json");
				sync_inputs.insert("from".to_string(), vec!["v2.0.0".to_string()]);
				sync_inputs.insert("mode".to_string(), vec!["semantic_pr".to_string()]);
				let _ = execute_cli_command_with_options(
					root,
					&configuration,
					&sync_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: sync_inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();

				let open_sync_cmd = synthetic_step_command_definition("open-sync-request").unwrap();
				let two_step_out = execute_cli_command_with_options(
					root,
					&configuration,
					&open_sync_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let two_step_json: serde_json::Value = serde_json::from_str(&two_step_out).unwrap();
				assert_eq!(
					two_step_json["sync"]["status"],
					serde_json::json!("completed")
				);
				assert!(
					two_step_json["release_request_result"]
						.as_str()
						.is_some_and(|result| result.contains("#99")),
					"expected sync PR #99 to be opened, got: {two_step_out}"
				);

				// 2. Reset back to main and test single-invocation `step open-sync-request --from v2.0.0 --mode merge_pr`.
				run_test_git(root, &["checkout", "main"]);
				let mut single_inputs = format_input("json");
				single_inputs.insert("from".to_string(), vec!["v2.0.0".to_string()]);
				single_inputs.insert("mode".to_string(), vec!["merge_pr".to_string()]);
				let single_out = execute_cli_command_with_options(
					root,
					&configuration,
					&open_sync_cmd,
					ExecuteCliCommandOptions {
						dry_run: false,
						quiet: true,
						show_diff: false,
						inputs: single_inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let single_json: serde_json::Value = serde_json::from_str(&single_out).unwrap();
				assert_eq!(single_json["sync"]["mode"], serde_json::json!("merge_pr"));
				assert_eq!(
					single_json["sync"]["synced_tags"],
					serde_json::json!(["v2.0.0"])
				);
				assert!(
					single_json["release_request_result"]
						.as_str()
						.is_some_and(|result| result.contains("#99")),
					"expected sync PR #99, got: {single_out}"
				);

				// 3. After syncing on this branch, a follow-up `open-sync-request --format json`
				// reports `sync.status = "up_to_date"` and `sync.synced_tags = []` in the same JSON envelope.
				let up_to_date_out = execute_cli_command_with_options(
					root,
					&configuration,
					&open_sync_cmd,
					ExecuteCliCommandOptions {
						dry_run: true,
						quiet: true,
						show_diff: false,
						inputs: format_input("json"),
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				)
				.await
				.unwrap();
				let up_to_date_json: serde_json::Value =
					serde_json::from_str(&up_to_date_out).unwrap();
				assert_eq!(
					up_to_date_json["sync"]["status"],
					serde_json::json!("up_to_date")
				);
				assert_eq!(
					up_to_date_json["sync"]["synced_tags"],
					serde_json::json!([])
				);
				assert!(up_to_date_json["release_request"].is_null());
			},
		)
		.await;

		create_sync_pr.assert_calls_async(2).await;
		let sync_parents = run_test_git(
			origin_dir.path(),
			&[
				"show",
				"-s",
				"--format=%P",
				"refs/heads/monochange/sync-release",
			],
		);
		assert_eq!(
			sync_parents,
			format!("{main_head} {rel_commit}"),
			"merge_pr sync commit must bridge (main_head, rel_commit)"
		);
	});
}

#[test]
fn release_manifest_and_sync_cache_paths_key_named_cohorts() {
	let root = Path::new("/workspace");
	let default = monochange_core::cohort::CohortSelector::Default;
	let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();

	assert_eq!(
		default_release_manifest_relative_path(&default),
		PathBuf::from(".monochange/local/release-manifest.json")
	);
	assert_eq!(
		default_release_manifest_relative_path(&backend),
		PathBuf::from(".monochange/local/release-manifest.backend.json")
	);
	assert_eq!(
		sync_release_cache_path(root, &default),
		root.join(".monochange/local/sync-release-report.json")
	);
	assert_eq!(
		sync_release_cache_path(root, &backend),
		root.join(".monochange/local/sync-release-report.backend.json")
	);

	let tempdir = TempDir::new().expect("tempdir");
	let cache_file = sync_release_cache_path(tempdir.path(), &default);
	fs::create_dir_all(cache_file.parent().expect("parent")).expect("mkdir");
	fs::write(&cache_file, "{}\n").expect("write sync cache");
	assert!(cache_file.is_file());
	clear_sync_release_report(tempdir.path());
	assert!(!cache_file.exists());
}

#[test]
fn publish_packages_from_ref_defaults_to_head_and_uses_explicit_input() {
	assert_eq!(publish_packages_from_ref(&BTreeMap::new()), "HEAD");

	let inputs = BTreeMap::from([(
		"from".to_string(),
		vec!["v1.2.3".to_string(), "ignored-later-value".to_string()],
	)]);
	assert_eq!(publish_packages_from_ref(&inputs), "v1.2.3");
}

/// Every publish step must report the cohort prepared in the same workflow.
/// Preparing nothing publishable keeps the steps away from every registry.
#[rstest::rstest]
#[case::latest_cohort("sdk", Some("sdk"), true)]
#[case::other_cohort("backend", Some("backend"), false)]
#[case::default_cohort("default", None, false)]
#[tokio::test(flavor = "multi_thread")]
async fn publish_steps_report_the_prepared_cohort(
	#[case] cohort: &str,
	#[case] published_cohort: Option<&str>,
	#[case] cohort_is_latest: bool,
) {
	let root = monochange_test_helpers::fixture_path!("cohorts-release-requests/workspace");
	let loaded_cohorts = monochange_config::load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("workspace configuration: {error}"));
	let step_inputs = BTreeMap::new();

	for step_name in [
		"publish-release",
		"publish-packages",
		"plan-publish-rate-limits",
	] {
		let cli_command = default_cli_command(step_name);
		let state = StepExecutionState {
			root: &root,
			configuration: &loaded_cohorts.configuration,
			loaded_cohorts: &loaded_cohorts,
			cli_command: &cli_command,
			dry_run: true,
			prepared_release_path: None,
			show_progress: false,
			step_index: 0,
			step: &cli_command.steps[0],
			step_inputs: &step_inputs,
		};
		let mut progress = ProgressReporter::new(&cli_command, true, true, ProgressFormat::Auto);
		let mut context = cli_context();
		context.dry_run = true;
		context.prepared_release = Some(sample_prepared_release());
		context.prepared_cohort = Some(
			monochange_core::cohort::CohortSelector::parse(cohort)
				.unwrap_or_else(|error| panic!("cohort: {error}")),
		);

		match step_name {
			"publish-release" => execute_publish_release_step(&state, &mut context).await,
			"publish-packages" => {
				execute_publish_packages_step(&state, &mut context, &mut progress).await
			}
			_ => execute_plan_publish_rate_limits_step(&state, &mut context).await,
		}
		.unwrap_or_else(|error| panic!("{step_name}: {error}"));

		assert_eq!(
			context.published_cohort.as_deref(),
			published_cohort,
			"{step_name}"
		);

		if step_name == "publish-release" {
			assert_eq!(
				context.latest_policy,
				Some(monochange_hosting::cohort::LatestReleasePolicy {
					cohort_is_latest,
					primary_owner: (cohort == "sdk").then(|| "js".to_string()),
				})
			);
		}
	}
}

fn step_inputs(entries: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
	entries
		.iter()
		.map(|(key, value)| ((*key).to_string(), vec![(*value).to_string()]))
		.collect()
}

fn step_state<'a>(
	root: &'a Path,
	loaded: &'a monochange_config::LoadedWorkspaceConfiguration,
	cli_command: &'a CliCommandDefinition,
	inputs: &'a BTreeMap<String, Vec<String>>,
	dry_run: bool,
) -> StepExecutionState<'a> {
	StepExecutionState {
		root,
		configuration: &loaded.configuration,
		loaded_cohorts: loaded,
		cli_command,
		dry_run,
		prepared_release_path: None,
		show_progress: false,
		step_index: 0,
		step: &cli_command.steps[0],
		step_inputs: inputs,
	}
}

fn commit_defaults(commit_backend: ReleaseBackend) -> CommitReleaseStepDefaults<'static> {
	CommitReleaseStepDefaults {
		no_verify: false,
		update_release_json: false,
		stage_all: false,
		commit_backend,
		hosted_auth: monochange_core::HostedCommitAuth::default(),
		hosted_url: None,
		oidc_audience: None,
	}
}

async fn run_prepare_cut_preflight(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	cohort: &monochange_core::cohort::CohortSelector,
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<bool> {
	let cmd = synthetic_step_command_definition("prepare-release").unwrap();
	let empty = BTreeMap::new();
	let state = step_state(root, loaded, &cmd, &empty, dry_run);
	prepare_release_cut_preflight(&state, context, cohort, true, false, None, None).await
}

async fn run_commit_step(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	inputs: &[(&str, &str)],
	commit_backend: ReleaseBackend,
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<()> {
	let cmd = synthetic_step_command_definition("commit-release").unwrap();
	let step_in = step_inputs(inputs);
	let state = step_state(root, loaded, &cmd, &step_in, dry_run);
	context.dry_run = dry_run;
	let defaults = commit_defaults(commit_backend);
	Box::pin(execute_commit_release_step(&state, context, &defaults)).await?;
	Ok(())
}

async fn run_open_step(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	inputs: &[(&str, &str)],
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<()> {
	let cmd = synthetic_step_command_definition("open-release-request").unwrap();
	let step_in = step_inputs(inputs);
	let state = step_state(root, loaded, &cmd, &step_in, dry_run);
	context.dry_run = dry_run;
	Box::pin(execute_open_release_request_step(
		&state,
		context,
		false,
		false,
		ReleaseBackend::Local,
		monochange_core::HostedCommitAuth::default(),
		None,
	))
	.await?;
	Ok(())
}

async fn with_github_test_env<T>(future: impl std::future::Future<Output = T>) -> T {
	temp_env::async_with_vars(
		[
			("GITHUB_TOKEN", Some("test-token")),
			("GITHUB_REPOSITORY", Some("acme/widgets")),
		],
		future,
	)
	.await
}

async fn mock_cohort_pulls(
	server: &httpmock::MockServer,
	pulls: serde_json::Value,
) -> httpmock::Mock<'_> {
	server
		.mock_async(|when, then| {
			when.method(httpmock::Method::GET)
				.path("/repos/acme/widgets/pulls")
				.query_param("state", "open")
				.query_param("sort", "created")
				.query_param("direction", "asc");
			then.status(200).json_body(pulls);
		})
		.await
}

async fn mock_patch_pr<'a>(
	server: &'a httpmock::MockServer,
	number: u64,
	required_body_snippets: &[&str],
) -> httpmock::Mock<'a> {
	let path = format!("/repos/acme/widgets/pulls/{number}");
	let snippets: Vec<String> = required_body_snippets
		.iter()
		.map(|snippet| (*snippet).to_string())
		.collect();
	server
		.mock_async(move |when, then| {
			let mut when = when.method(httpmock::Method::PATCH).path(&path);
			for snippet in &snippets {
				when = when.body_includes(snippet);
			}
			then.status(200).json_body(serde_json::json!({
				"number": number,
				"node_id": format!("PR_test_{number}"),
				"html_url": format!("https://github.com/acme/widgets/pull/{number}")
			}));
		})
		.await
}

fn init_cohort_cut_repo(config_toml: &str) -> (TempDir, TempDir, String, String) {
	let origin_dir = tempdir().unwrap_or_else(|error| panic!("origin tempdir: {error}"));
	run_test_git(origin_dir.path(), &["init", "--bare"]);

	let repo_dir = tempdir().unwrap_or_else(|error| panic!("repo tempdir: {error}"));
	let root = repo_dir.path();
	run_test_git(root, &["init", "-b", "main"]);
	run_test_git(root, &["config", "user.name", "monochange tests"]);
	run_test_git(root, &["config", "user.email", "monochange@example.com"]);
	run_test_git(root, &["config", "commit.gpgsign", "false"]);
	run_test_git(
		root,
		&[
			"remote",
			"add",
			"origin",
			&origin_dir.path().to_string_lossy(),
		],
	);

	fs::write(root.join("monochange.toml"), config_toml).unwrap();
	for (dir, name) in [
		("crates/cli", "cli"),
		("crates/api", "api"),
		("crates/web", "web"),
		("crates/sdk", "sdk"),
	] {
		let pkg_dir = root.join(dir);
		fs::create_dir_all(pkg_dir.join("src")).unwrap();
		fs::write(
			pkg_dir.join("Cargo.toml"),
			format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
		)
		.unwrap();
		fs::write(
			pkg_dir.join("src/lib.rs"),
			format!("pub fn {name}() -> &'static str {{ \"v1\" }}\n"),
		)
		.unwrap();
	}
	fs::create_dir_all(root.join(".changeset")).unwrap();
	fs::write(
		root.join(".changeset/base-api.md"),
		"---\napi: patch\n---\n\nInitial backend change.\n",
	)
	.unwrap();
	run_test_git(root, &["add", "."]);
	run_test_git(root, &["commit", "-m", "feat: base cut commit M1"]);
	let m1 = run_test_git(root, &["rev-parse", "HEAD"]);

	for (pkg, file, bump, msg) in [
		(
			"api",
			"next-api.md",
			"minor",
			"feat(api): backend follow-up",
		),
		(
			"cli",
			"next-cli.md",
			"patch",
			"feat(cli): default follow-up",
		),
		("sdk", "next-sdk.md", "patch", "feat(sdk): sdk follow-up"),
	] {
		fs::write(
			root.join(".changeset").join(file),
			format!("---\n{pkg}: {bump}\n---\n\nFollow-up {pkg} change.\n"),
		)
		.unwrap();
		fs::write(
			root.join(format!("crates/{pkg}/src/lib.rs")),
			format!("pub fn {pkg}() -> &'static str {{ \"v2\" }}\n"),
		)
		.unwrap();
		run_test_git(root, &["add", "."]);
		run_test_git(root, &["commit", "-m", msg]);
	}

	let m2 = run_test_git(root, &["rev-parse", "HEAD"]);
	run_test_git(root, &["push", "-u", "origin", "main"]);
	(origin_dir, repo_dir, m1, m2)
}

fn load_cohort_cut_test_config(
	root: &Path,
	api_url: &str,
) -> monochange_config::LoadedWorkspaceConfiguration {
	let mut loaded = monochange_config::load_workspace_configuration_with_cohorts(root).unwrap();
	loaded.configuration.source.as_mut().unwrap().api_url = Some(api_url.to_string());
	loaded
}

fn cohort_cut_pr_json(
	number: u64,
	cohort: Option<&str>,
	cut_id: &str,
	cut_base_branch: &str,
	head_branch: &str,
	cut_base_commit: &str,
	target: &str,
) -> serde_json::Value {
	let metadata = monochange_hosting::cut::render_cohort_cut_metadata_comment(
		&monochange_hosting::cut::CohortCutMetadata {
			cut: monochange_hosting::cut::CutMetadata {
				cut_id: cut_id.to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: cut_base_branch.to_string(),
				head_branch: head_branch.to_string(),
				cut_base_commit: cut_base_commit.to_string(),
				release_commit: None,
				targets: vec![target.to_string()],
			},
			cohort: cohort.map(|id| monochange_core::cohort::CohortId::new(id).unwrap()),
		},
	);
	let title = match cohort {
		Some(id) => format!("chore(release): prepare release {cut_id} ({id})"),
		None => format!("chore(release): prepare release {cut_id}"),
	};
	serde_json::json!({
		"number": number,
		"state": "open",
		"title": title,
		"body": format!("## Prepared release\n\n{metadata}"),
		"html_url": format!("https://github.com/acme/widgets/pull/{number}"),
		"head": {
			"ref": head_branch,
			"sha": format!("{number:040x}"),
			"repo": { "full_name": "acme/widgets" }
		},
		"base": {
			"ref": cut_base_branch,
			"sha": cut_base_commit,
			"repo": { "full_name": "acme/widgets" }
		}
	})
}

fn rolling_cohort_pr_json(number: u64, cohort: &str, head_branch: &str) -> serde_json::Value {
	serde_json::json!({
		"number": number,
		"state": "open",
		"title": format!("chore(release): prepare release ({cohort})"),
		"body": format!("## Release\n\n<!-- monochange:cohort-meta {{\"cohort\":\"{cohort}\"}} -->"),
		"html_url": format!("https://github.com/acme/widgets/pull/{number}"),
		"head": {
			"ref": head_branch,
			"sha": format!("{number:040x}"),
			"repo": { "full_name": "acme/widgets" }
		},
		"base": {
			"ref": "main",
			"sha": "0123456789abcdef0123456789abcdef01234567",
			"repo": { "full_name": "acme/widgets" }
		}
	})
}

fn cohort_prepared_release_for(package_id: &str, version: &str) -> PreparedRelease {
	let mut prepared = sample_prepared_release();
	prepared.version = Some(version.to_string());
	prepared.released_packages = vec![package_id.to_string()];
	prepared.release_targets = vec![ReleaseTarget {
		id: package_id.to_string(),
		kind: ReleaseOwnerKind::Package,
		version: version.to_string(),
		tag: true,
		release: true,
		version_format: VersionFormat::Namespaced,
		tag_name: format!("{package_id}/v{version}"),
		members: vec![package_id.to_string()],
		rendered_title: format!("{package_id} v{version}"),
		rendered_changelog_title: format!("{package_id} {version}"),
		floating_tags: Vec::new(),
	}];
	prepared
}

fn cohort_cut_mixed_workspace_toml() -> &'static str {
	r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"
title = "chore(release): prepare release {{ cut_id }}"

[source.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"
trigger = "sticky"
source_commit = "head"
refresh_command = "/refresh"
status_banner = true

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"

[package.api]
path = "crates/api"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests]
strategy = "cut"

[cohort.backend.pull_requests.cut]
refresh_command = "/refresh-backend"

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests]
strategy = "cut"

[cohort.frontend]
members = ["web"]

[cohort.frontend.pull_requests]
strategy = "rolling"
"#
}

#[test]
fn cohort_sticky_cut_routing_isolates_named_default_same_version_and_rolling_across_steps() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		let pulls_mock = mock_cohort_pulls(
			&server,
			serde_json::json!([
				cohort_cut_pr_json(
					10,
					None,
					"v1.0.1",
					"release/default/v1.0.1",
					"monochange/release/v1.0.1",
					&m1,
					"cli@1.0.1",
				),
				cohort_cut_pr_json(
					20,
					Some("backend"),
					"v1.0.1",
					"release/backend/v1.0.1",
					"monochange/release/backend/v1.0.1",
					&m1,
					"api@1.0.1",
				),
				rolling_cohort_pr_json(30, "frontend", "monochange/release/frontend"),
			]),
		)
		.await;
		let patch_default = mock_patch_pr(
			&server,
			10,
			&[
				"**1 newer commit** (1 changeset)",
				".changeset/next-cli.md",
				"`/refresh`",
			],
		)
		.await;
		let patch_backend = mock_patch_pr(
			&server,
			20,
			&[
				"**1 newer commit** (1 changeset)",
				".changeset/next-api.md",
				"`/refresh-backend`",
			],
		)
		.await;

		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let sdk = monochange_core::cohort::CohortSelector::named("sdk").unwrap();
		let frontend = monochange_core::cohort::CohortSelector::named("frontend").unwrap();
		let default = monochange_core::cohort::CohortSelector::Default;

		with_github_test_env(async {
			// Every step accepts a cut cohort when dispatched as a command.
			for cmd_name in ["prepare-release", "commit-release", "open-release-request"] {
				let cmd = synthetic_step_command_definition(cmd_name).unwrap();
				let mut inputs = format_input("json");
				inputs.insert("cohort".to_string(), vec!["backend".to_string()]);
				let output = Box::pin(execute_cli_command_with_options(
					root,
					&loaded.configuration,
					&cmd,
					ExecuteCliCommandOptions {
						dry_run: true,
						quiet: true,
						show_diff: false,
						inputs,
						prepared_release_path: None,
						progress_format: ProgressFormat::Auto,
						progress: None,
					},
				))
				.await
				.unwrap_or_else(|error| panic!("{cmd_name}: {error}"));
				let output: serde_json::Value = serde_json::from_str(&output)
					.unwrap_or_else(|error| panic!("{cmd_name}: {error}"));

				if cmd_name == "open-release-request" {
					assert_eq!(
						output["release_request_result"],
						"dry-run banner update acme/widgets #20 (monochange/release/backend/v1.0.1 -> release/backend/v1.0.1)"
					);
				} else {
					let manifest = output.get("manifest").unwrap_or(&output);
					assert_eq!(manifest["cohort"], "backend", "{cmd_name}");
					assert_eq!(manifest["released_packages"], json!(["api"]), "{cmd_name}");
				}
			}

			// 1. PrepareRelease preflight routes per cohort.
			for (selector, expected_pr, include_cs, exclude_cs, expected_cmd) in [
				(
					&backend,
					20_u64,
					".changeset/next-api.md",
					".changeset/next-cli.md",
					"`/refresh-backend`",
				),
				(
					&default,
					10_u64,
					".changeset/next-cli.md",
					".changeset/next-api.md",
					"`/refresh`",
				),
			] {
				let mut ctx = cli_context();
				assert!(
					run_prepare_cut_preflight(root, &loaded, selector, false, &mut ctx)
						.await
						.unwrap()
				);
				assert_eq!(ctx.cut_context.cohort.as_ref(), Some(selector));
				assert_eq!(
					ctx.cut_context.active_cut_pr.as_ref().map(|pr| pr.number),
					Some(expected_pr)
				);
				let body = ctx.cut_context.sticky_banner_body.as_deref().unwrap();
				assert!(body.contains(include_cs), "{body}");
				assert!(!body.contains(exclude_cs), "{body}");
				assert!(body.contains(expected_cmd), "{body}");
			}

			let mut sdk_ctx = cli_context();
			assert!(
				!run_prepare_cut_preflight(root, &loaded, &sdk, false, &mut sdk_ctx)
					.await
					.unwrap()
			);
			assert!(sdk_ctx.cut_context.active_cut_pr_checked);
			assert_eq!(sdk_ctx.cut_context.active_cut_pr, None);
			assert_eq!(
				sdk_ctx.cut_context.cut_base_commit.as_deref(),
				Some(m2.as_str())
			);

			let calls_before_rolling = pulls_mock.calls_async().await;
			let mut frontend_ctx = cli_context();
			assert!(
				!run_prepare_cut_preflight(root, &loaded, &frontend, false, &mut frontend_ctx)
					.await
					.unwrap()
			);
			assert!(!frontend_ctx.cut_context.active_cut_pr_checked);
			assert_eq!(pulls_mock.calls_async().await, calls_before_rolling);

			// 2. CommitRelease routes per cohort without suppressing rolling or cut-without-PR.
			for (cohort_id, expected_pr, expected_cmd) in [
				("backend", 20_u64, "`/refresh-backend`"),
				("default", 10_u64, "`/refresh`"),
			] {
				let mut ctx = cli_context();
				run_commit_step(
					root,
					&loaded,
					&[("cohort", cohort_id)],
					ReleaseBackend::Hosted,
					false,
					&mut ctx,
				)
				.await
				.unwrap();
				assert_eq!(
					ctx.cut_context.active_cut_pr.as_ref().map(|pr| pr.number),
					Some(expected_pr)
				);
				assert!(
					ctx.cut_context
						.sticky_banner_body
						.as_deref()
						.is_some_and(|body| body.contains(expected_cmd))
				);
				assert!(ctx.release_commit_report.is_none());
			}

			for (cohort_id, selector, pkg, mut ctx) in [
				("sdk", &sdk, "sdk", sdk_ctx),
				("frontend", &frontend, "web", frontend_ctx),
			] {
				ctx.prepared_cohort = Some(selector.clone());
				ctx.prepared_release = Some(cohort_prepared_release_for(pkg, "1.0.1"));
				run_commit_step(
					root,
					&loaded,
					&[("cohort", cohort_id), ("commit_backend", "local")],
					ReleaseBackend::Hosted,
					true,
					&mut ctx,
				)
				.await
				.unwrap();
				assert!(ctx.release_commit_report.is_some(), "{cohort_id}");
				assert!(ctx.cut_context.sticky_banner_body.is_none());
			}

			// 3. OpenReleaseRequest (live sticky, banner_only, and rolling).
			for (cohort_id, expected_pr) in [("backend", 20_u64), ("default", 10_u64)] {
				let mut ctx = cli_context();
				run_open_step(root, &loaded, &[("cohort", cohort_id)], false, &mut ctx)
					.await
					.unwrap();
				assert!(
					ctx.release_request_result.as_deref().is_some_and(|result| {
						result.contains(&format!("#{expected_pr}")) && result.contains("banner")
					}),
					"{cohort_id}: {:?}",
					ctx.release_request_result
				);
			}

			// `banner_only = true` for `sdk` (no active cut) skips without patching siblings.
			let mut sdk_banner_ctx = cli_context();
			run_open_step(
				root,
				&loaded,
				&[("cohort", "sdk"), ("banner_only", "true")],
				false,
				&mut sdk_banner_ctx,
			)
			.await
			.unwrap();
			assert!(sdk_banner_ctx.release_request_result.is_none());
			assert!(
				sdk_banner_ctx
					.command_logs
					.iter()
					.any(|log| log.contains("no open cut pull request was found"))
			);

			// `banner_only = true` for `frontend` (rolling) skips with zero API calls.
			let calls_before_frontend_banner = pulls_mock.calls_async().await;
			let mut frontend_banner_ctx = cli_context();
			run_open_step(
				root,
				&loaded,
				&[("cohort", "frontend"), ("banner_only", "true")],
				false,
				&mut frontend_banner_ctx,
			)
			.await
			.unwrap();
			assert!(frontend_banner_ctx.release_request_result.is_none());
			assert!(
				frontend_banner_ctx
					.command_logs
					.iter()
					.any(|log| log.contains("does not use `strategy = \"cut\"`"))
			);
			assert_eq!(pulls_mock.calls_async().await, calls_before_frontend_banner);

			// Rolling `frontend` opens its own rolling request (dry-run) without suppression.
			let mut frontend_open_ctx = cli_context();
			frontend_open_ctx.prepared_cohort = Some(frontend.clone());
			frontend_open_ctx.prepared_release = Some(cohort_prepared_release_for("web", "1.0.1"));
			run_open_step(
				root,
				&loaded,
				&[("cohort", "frontend")],
				true,
				&mut frontend_open_ctx,
			)
			.await
			.unwrap();
			assert_eq!(
				frontend_open_ctx
					.release_request
					.as_ref()
					.map(|linked| linked.request.head_branch.as_str()),
				Some("monochange/release/frontend")
			);
		})
		.await;

		patch_default.assert_calls_async(1).await;
		patch_backend.assert_calls_async(1).await;
	});
}

#[test]
fn cohort_sticky_overrides_respect_effective_source_strategy_trigger_banner_and_refresh_command() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let config_toml = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.pull_requests]
enabled = true
strategy = "rolling"
base = "main"
branch_prefix = "monochange/release"
title = "chore(release): prepare release {{ cut_id }}"

[source.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"
trigger = "sticky"
source_commit = "head"
refresh_command = "/refresh"
status_banner = true

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"

[package.api]
path = "crates/api"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests]
strategy = "cut"

[cohort.backend.pull_requests.cut]
status_banner = false
refresh_command = "/refresh-backend"

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests]
strategy = "cut"

[cohort.sdk.pull_requests.cut]
trigger = "manual"
refresh_command = "/refresh-sdk"
"#;
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) = init_cohort_cut_repo(config_toml);
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		let backend_pr = cohort_cut_pr_json(
			20,
			Some("backend"),
			"v1.0.1",
			"release/backend/v1.0.1",
			"monochange/release/backend/v1.0.1",
			&m1,
			"api@1.0.1",
		);
		let original_backend_body = backend_pr["body"].as_str().unwrap().to_string();
		let sdk_pr = cohort_cut_pr_json(
			40,
			Some("sdk"),
			"v1.0.1",
			"release/sdk/v1.0.1",
			"monochange/release/sdk/v1.0.1",
			&m1,
			"sdk@1.0.1",
		);

		let pulls_mock = mock_cohort_pulls(&server, serde_json::json!([backend_pr, sdk_pr])).await;
		let patch_sdk = mock_patch_pr(&server, 40, &["`/refresh-sdk`"]).await;

		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let sdk = monochange_core::cohort::CohortSelector::named("sdk").unwrap();
		let default = monochange_core::cohort::CohortSelector::Default;

		with_github_test_env(async {
			// Rolling `default` makes no cut lookup even when named cohorts override to `cut`.
			let mut default_ctx = cli_context();
			assert!(
				!run_prepare_cut_preflight(root, &loaded, &default, false, &mut default_ctx)
					.await
					.unwrap()
			);
			assert_eq!(pulls_mock.calls_async().await, 0);

			// `backend` overrides `strategy = "cut"` and `status_banner = false`.
			let mut backend_ctx = cli_context();
			assert!(
				run_prepare_cut_preflight(root, &loaded, &backend, false, &mut backend_ctx)
					.await
					.unwrap()
			);
			assert_eq!(
				backend_ctx.cut_context.sticky_banner_body.as_deref(),
				Some(original_backend_body.as_str())
			);
			assert!(
				!backend_ctx
					.cut_context
					.sticky_banner_body
					.as_deref()
					.unwrap()
					.contains(monochange_hosting::cut::CUT_STATUS_START)
			);

			// `sdk` overrides `trigger = "manual"`: finds PR #40 but does not sticky-skip.
			let mut sdk_ctx = cli_context();
			assert!(
				!run_prepare_cut_preflight(root, &loaded, &sdk, false, &mut sdk_ctx)
					.await
					.unwrap()
			);
			assert_eq!(
				sdk_ctx
					.cut_context
					.active_cut_pr
					.as_ref()
					.map(|pr| pr.number),
				Some(40)
			);
			assert!(sdk_ctx.cut_context.sticky_banner_body.is_none());

			// Without `banner_only`, `sdk` builds its cohort cut request instead of sticky-skipping.
			sdk_ctx.prepared_cohort = Some(sdk.clone());
			sdk_ctx.prepared_release = Some(cohort_prepared_release_for("sdk", "1.0.1"));
			run_open_step(root, &loaded, &[("cohort", "sdk")], true, &mut sdk_ctx)
				.await
				.unwrap();
			assert_eq!(
				sdk_ctx
					.release_request
					.as_ref()
					.map(|linked| linked.request.head_branch.as_str()),
				Some("monochange/release/sdk/sdk-v1.0.1")
			);

			// Explicit `banner_only = true` updates PR #40 with `/refresh-sdk`.
			let mut sdk_banner_ctx = cli_context();
			run_open_step(
				root,
				&loaded,
				&[("cohort", "sdk"), ("banner_only", "true")],
				false,
				&mut sdk_banner_ctx,
			)
			.await
			.unwrap();
			assert!(
				sdk_banner_ctx
					.release_request_result
					.as_deref()
					.is_some_and(|result| result.contains("#40") && result.contains("banner"))
			);
		})
		.await;

		patch_sdk.assert_calls_async(1).await;
	});
}

#[test]
fn cohort_sticky_lookup_rejects_malformed_mismatched_and_duplicate_metadata_without_fallback() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();

		let cases: Vec<(&str, serde_json::Value)> = vec![
			(
				"malformed JSON",
				serde_json::json!([{
					"number": 20,
					"state": "open",
					"title": "chore(release): prepare release v1.0.1 (backend)",
					"body": "<!-- monochange:cut-meta:start {not-json monochange:cut-meta:end -->",
					"html_url": "https://github.com/acme/widgets/pull/20",
					"head": {
						"ref": "monochange/release/backend/v1.0.1",
						"sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
						"repo": { "full_name": "acme/widgets" }
					},
					"base": {
						"ref": "release/backend/v1.0.1",
						"sha": m1,
						"repo": { "full_name": "acme/widgets" }
					}
				}]),
			),
			(
				"mismatched cohort owner",
				serde_json::json!([cohort_cut_pr_json(
					20,
					Some("sdk"),
					"v1.0.1",
					"release/backend/v1.0.1",
					"monochange/release/backend/v1.0.1",
					&m1,
					"api@1.0.1",
				)]),
			),
			(
				"duplicate open cuts",
				serde_json::json!([
					cohort_cut_pr_json(
						20,
						Some("backend"),
						"v1.0.1",
						"release/backend/v1.0.1",
						"monochange/release/backend/v1.0.1",
						&m1,
						"api@1.0.1",
					),
					cohort_cut_pr_json(
						21,
						Some("backend"),
						"v1.0.2",
						"release/backend/v1.0.2",
						"monochange/release/backend/v1.0.2",
						&m1,
						"api@1.0.2",
					),
				]),
			),
		];

		with_github_test_env(async {
			for (label, pulls_payload) in cases {
				let server = httpmock::MockServer::start_async().await;
				let loaded = load_cohort_cut_test_config(root, &server.base_url());
				mock_cohort_pulls(&server, pulls_payload).await;

				for dry_run in [false, true] {
					let mut prepare_ctx = cli_context();
					prepare_ctx.dry_run = dry_run;
					let prepare_err = run_prepare_cut_preflight(
						root,
						&loaded,
						&backend,
						dry_run,
						&mut prepare_ctx,
					)
					.await
					.expect_err("PrepareRelease must reject invalid/duplicate cohort cut");
					assert!(
						matches!(prepare_err, MonochangeError::Diagnostic(_)),
						"{label} (dry_run={dry_run}) prepare: {prepare_err}"
					);

					let mut commit_ctx = cli_context();
					let commit_err = run_commit_step(
						root,
						&loaded,
						&[("cohort", "backend")],
						ReleaseBackend::Hosted,
						dry_run,
						&mut commit_ctx,
					)
					.await
					.expect_err("CommitRelease must reject invalid/duplicate cohort cut");
					assert!(
						matches!(commit_err, MonochangeError::Diagnostic(_)),
						"{label} (dry_run={dry_run}) commit: {commit_err}"
					);

					let mut open_ctx = cli_context();
					let open_err = run_open_step(
						root,
						&loaded,
						&[("cohort", "backend"), ("banner_only", "true")],
						dry_run,
						&mut open_ctx,
					)
					.await
					.expect_err("OpenReleaseRequest must reject invalid/duplicate cohort cut");
					assert!(
						matches!(open_err, MonochangeError::Diagnostic(_)),
						"{label} (dry_run={dry_run}) open: {open_err}"
					);
				}
			}
		})
		.await;
	});
}

#[test]
fn cohort_sticky_state_does_not_bleed_across_cohort_selections() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		mock_cohort_pulls(
			&server,
			serde_json::json!([cohort_cut_pr_json(
				20,
				Some("backend"),
				"v1.0.1",
				"release/backend/v1.0.1",
				"monochange/release/backend/v1.0.1",
				&m1,
				"api@1.0.1",
			)]),
		)
		.await;
		let patch_backend = mock_patch_pr(&server, 20, &["`/refresh-backend`"]).await;

		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let frontend = monochange_core::cohort::CohortSelector::named("frontend").unwrap();
		let sdk = monochange_core::cohort::CohortSelector::named("sdk").unwrap();

		with_github_test_env(async {
			let mut sticky_backend_ctx = cli_context();
			sticky_backend_ctx.active_cohort = Some(backend.clone());
			assert!(
				run_prepare_cut_preflight(root, &loaded, &backend, false, &mut sticky_backend_ctx)
					.await
					.unwrap()
			);
			assert_eq!(sticky_backend_ctx.cut_context.cohort, Some(backend.clone()));
			assert!(sticky_backend_ctx.cut_context.sticky_banner_body.is_some());

			// `Command` step blocking applies only to the cohort that owns sticky state.
			assert!(command_step_blocked_by_cut(
				&loaded,
				&sticky_backend_ctx,
				&BTreeMap::new(),
			));
			assert!(command_step_blocked_by_cut(
				&loaded,
				&sticky_backend_ctx,
				&step_inputs(&[("cohort", "backend")]),
			));
			assert!(!command_step_blocked_by_cut(
				&loaded,
				&sticky_backend_ctx,
				&step_inputs(&[("cohort", "frontend")]),
			));

			// Implicit consumer step inherits sticky cohort when no different cohort was prepared.
			let commit_cmd = synthetic_step_command_definition("commit-release").unwrap();
			let empty = BTreeMap::new();
			let inherited_state = step_state(root, &loaded, &commit_cmd, &empty, true);
			assert_eq!(
				resolve_consumer_step_cohort(&inherited_state, &sticky_backend_ctx).unwrap(),
				backend
			);

			// Prepare A (`frontend`), then CommitRelease with sticky B (`backend`) returns early
			// while `prepared_cohort` is still `frontend`: the next implicit OpenReleaseRequest
			// must reject the ambiguity rather than resolving to A or mutating an unrelated cut.
			let mut prepared_a_then_sticky_b = cli_context();
			prepared_a_then_sticky_b.prepared_cohort = Some(frontend.clone());
			prepared_a_then_sticky_b.prepared_release =
				Some(cohort_prepared_release_for("web", "1.0.1"));
			run_commit_step(
				root,
				&loaded,
				&[("cohort", "backend")],
				ReleaseBackend::Hosted,
				false,
				&mut prepared_a_then_sticky_b,
			)
			.await
			.unwrap();
			assert_eq!(
				prepared_a_then_sticky_b.prepared_cohort.as_ref(),
				Some(&frontend)
			);
			assert_eq!(
				prepared_a_then_sticky_b.cut_context.cohort.as_ref(),
				Some(&backend)
			);
			assert!(
				prepared_a_then_sticky_b
					.cut_context
					.sticky_banner_body
					.is_some()
			);

			let mut implicit_open_ctx = prepared_a_then_sticky_b.clone();
			let ambiguous_err = run_open_step(root, &loaded, &[], false, &mut implicit_open_ctx)
				.await
				.expect_err("implicit OpenReleaseRequest must reject prepared/sticky mismatch");
			assert!(
				ambiguous_err
					.to_string()
					.contains("ambiguous implicit cohort selection"),
				"{ambiguous_err}"
			);
			assert!(implicit_open_ctx.release_request_result.is_none());

			// Explicit `cohort = "frontend"` resolves cleanly to A without touching B's PR #20.
			let mut explicit_a_ctx = prepared_a_then_sticky_b.clone();
			run_open_step(
				root,
				&loaded,
				&[("cohort", "frontend")],
				true,
				&mut explicit_a_ctx,
			)
			.await
			.unwrap();
			assert_eq!(explicit_a_ctx.cut_context.cohort, Some(frontend.clone()));
			assert!(explicit_a_ctx.cut_context.active_cut_pr.is_none());
			assert_eq!(
				explicit_a_ctx
					.release_request
					.as_ref()
					.map(|linked| linked.request.head_branch.as_str()),
				Some("monochange/release/frontend")
			);

			// Explicit `cohort = "backend"` resolves cleanly to B and patches PR #20.
			let mut explicit_b_ctx = prepared_a_then_sticky_b;
			run_open_step(
				root,
				&loaded,
				&[("cohort", "backend")],
				false,
				&mut explicit_b_ctx,
			)
			.await
			.unwrap();
			assert!(
				explicit_b_ctx
					.release_request_result
					.as_deref()
					.is_some_and(|result| result.contains("#20") && result.contains("banner"))
			);

			// Switching CommitRelease, OpenReleaseRequest (`banner_only`), or PrepareRelease
			// from sticky `backend` to another cohort clears backend's sticky state.
			let mut commit_frontend_ctx = sticky_backend_ctx.clone();
			commit_frontend_ctx.prepared_cohort = Some(frontend.clone());
			commit_frontend_ctx.prepared_release =
				Some(cohort_prepared_release_for("web", "1.0.1"));
			run_commit_step(
				root,
				&loaded,
				&[("cohort", "frontend"), ("commit_backend", "local")],
				ReleaseBackend::Local,
				true,
				&mut commit_frontend_ctx,
			)
			.await
			.unwrap();
			assert_eq!(
				commit_frontend_ctx.cut_context.cohort,
				Some(frontend.clone())
			);
			assert!(commit_frontend_ctx.cut_context.sticky_banner_body.is_none());
			assert!(commit_frontend_ctx.release_commit_report.is_some());

			let mut open_sdk_ctx = sticky_backend_ctx.clone();
			run_open_step(
				root,
				&loaded,
				&[("cohort", "sdk"), ("banner_only", "true")],
				false,
				&mut open_sdk_ctx,
			)
			.await
			.unwrap();
			assert_eq!(open_sdk_ctx.cut_context.cohort, Some(sdk));
			assert!(open_sdk_ctx.cut_context.active_cut_pr.is_none());
			assert!(open_sdk_ctx.release_request_result.is_none());

			let mut prepare_frontend_ctx = sticky_backend_ctx;
			assert!(
				!run_prepare_cut_preflight(
					root,
					&loaded,
					&frontend,
					false,
					&mut prepare_frontend_ctx,
				)
				.await
				.unwrap()
			);
			assert_eq!(prepare_frontend_ctx.cut_context.cohort, Some(frontend));
			assert!(
				prepare_frontend_ctx
					.cut_context
					.sticky_banner_body
					.is_none()
			);
			assert!(prepare_frontend_ctx.cut_context.active_cut_pr.is_none());
		})
		.await;

		patch_backend.assert_calls_async(1).await;
	});
}

#[test]
fn legacy_no_cohorts_cut_lookup_preserves_unscoped_and_dry_run_behavior() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) = init_cut_repo_with_origin("latest_green");
		let root = repo_dir.path();
		let configuration = load_cut_test_config(root, &server.base_url());

		// 1. Legacy dry-run ignores lookup HTTP errors.
		let err_mock = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open");
				then.status(403)
					.json_body(serde_json::json!({ "message": "forbidden" }));
			})
			.await;

		with_github_test_env(async {
			let prepare_cmd = synthetic_step_command_definition("prepare-release").unwrap();
			let dry_out = execute_cli_command_with_options(
				root,
				&configuration,
				&prepare_cmd,
				ExecuteCliCommandOptions {
					dry_run: true,
					quiet: true,
					show_diff: false,
					inputs: format_input("json"),
					prepared_release_path: None,
					progress_format: ProgressFormat::Auto,
					progress: None,
				},
			)
			.await
			.unwrap();
			let dry_json: serde_json::Value = serde_json::from_str(&dry_out).unwrap();
			assert_eq!(dry_json["version"], serde_json::json!("2.0.0"));
		})
		.await;
		err_mock.assert_async().await;

		// 2. Live legacy `banner_only` uses unscoped lookup (no `repo` object on head/base).
		let live_server = httpmock::MockServer::start_async().await;
		let live_config = load_cut_test_config(root, &live_server.base_url());
		let legacy_meta = monochange_hosting::cut::render_cut_metadata_comment(
			&monochange_hosting::cut::CutMetadata {
				cut_id: "v1.0.1".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: "release/v1.0.1".to_string(),
				head_branch: "monochange/release/v1.0.1".to_string(),
				cut_base_commit: m1,
				release_commit: None,
				targets: vec!["core@1.0.1".to_string()],
			},
		);
		live_server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open");
				then.status(200).json_body(serde_json::json!([{
					"number": 77,
					"node_id": "PR_legacy_77",
					"title": "chore(release): prepare release v1.0.1",
					"body": format!("## Legacy cut\n\n{legacy_meta}"),
					"html_url": "https://github.com/acme/widgets/pull/77",
					"head": { "ref": "monochange/release/v1.0.1", "sha": "deadbeef" },
					"base": { "ref": "release/v1.0.1" }
				}]));
			})
			.await;
		let patch_legacy = mock_patch_pr(&live_server, 77, &["1 newer commit"]).await;

		with_github_test_env(async {
			let open_cmd = synthetic_step_command_definition("open-release-request").unwrap();
			let mut inputs = format_input("json");
			inputs.insert("banner_only".to_string(), vec!["true".to_string()]);
			let output = execute_cli_command_with_options(
				root,
				&live_config,
				&open_cmd,
				ExecuteCliCommandOptions {
					dry_run: false,
					quiet: true,
					show_diff: false,
					inputs,
					prepared_release_path: None,
					progress_format: ProgressFormat::Auto,
					progress: None,
				},
			)
			.await
			.unwrap();
			let json: serde_json::Value = serde_json::from_str(&output).unwrap();
			assert!(
				json["release_request_result"]
					.as_str()
					.is_some_and(|result| result.contains("#77") && result.contains("banner")),
				"unexpected output: {output}"
			);
		})
		.await;
		patch_legacy.assert_calls_async(1).await;
	});
}

#[test]
fn execute_commit_release_step_routes_cohort_cut_branches_and_preflights_before_side_effects() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let github_server = httpmock::MockServer::start_async().await;
		let hosted_server = httpmock::MockServer::start_async().await;
		let config_toml = r#"
[defaults]
package_type = "cargo"

[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.pull_requests]
strategy = "cut"
branch_prefix = "monochange/release"
base = "main"

[source.pull_requests.cut]
trigger = "manual"
source_commit = "head"
branch_template = "release/{{ cohort }}/{{ cut_id }}"

[package.cli]
path = "crates/cli"
type = "cargo"

[package.api]
path = "crates/api"
type = "cargo"

[package.web]
path = "crates/web"
type = "cargo"

[package.sdk]
path = "crates/sdk"
type = "cargo"

[cohort.backend]
members = ["api"]

[cohort.frontend]
members = ["web"]

[cohort.frontend.pull_requests]
commit_subject = "ship {{ cohort }} {{ cut_id }}"

[cohort.frontend.pull_requests.cut]
branch_template = "trains/{{ cohort }}/{{ cut_id }}"

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests]
strategy = "rolling"
"#;
		let (_origin_dir, repo_dir, m1, m2) = init_cohort_cut_repo(config_toml);
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &github_server.base_url());
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let frontend = monochange_core::cohort::CohortSelector::named("frontend").unwrap();
		let default_cohort = monochange_core::cohort::CohortSelector::Default;

		let same_version_prepared = |pkg: &str| {
			let mut prepared = cohort_prepared_release_for(pkg, "2.0.0");
			prepared.release_targets[0].version_format = VersionFormat::Primary;
			prepared.release_targets[0].tag_name = "v2.0.0".to_string();
			prepared.changed_files = vec![PathBuf::from("crates/api/Cargo.toml")];
			prepared.changelogs.clear();
			prepared.deleted_changesets.clear();
			prepared
		};

		// 1. Dry-run with legitimate historical base M1 while HEAD is M2 keeps HEAD at M2.
		let github_unexpected = github_server
			.mock_async(|when, then| {
				when.any_request();
				then.status(500);
			})
			.await;
		let hosted_unexpected = hosted_server
			.mock_async(|when, then| {
				when.any_request();
				then.status(500);
			})
			.await;
		temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("GITHUB_TOKEN", None::<&str>),
				("GH_TOKEN", None::<&str>),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				let mut dry_ctx = cli_context();
				dry_ctx.prepared_cohort = Some(backend.clone());
				dry_ctx.prepared_release = Some(same_version_prepared("api"));
				dry_ctx.cut_context.cohort = Some(backend.clone());
				dry_ctx.cut_context.cut_base_commit = Some(m1.clone());
				run_commit_step(
					root,
					&loaded,
					&[("cohort", "backend")],
					ReleaseBackend::Local,
					true,
					&mut dry_ctx,
				)
				.await
				.unwrap();
				assert!(dry_ctx.release_commit_report.as_ref().unwrap().dry_run);
				assert_eq!(run_test_git(root, &["rev-parse", "HEAD"]), m2);

				// 2. Misaligned real checkout with workflow `[PrepareRelease, CommitRelease, OpenReleaseRequest]`
				// and a cohort fingerprint fails in preflight BEFORE `keep_current_cohort_request`
				// can query GitHub or write a release record.
				let workflow_cmd = CliCommandDefinition {
					name: "release".to_string(),
					help_text: None,
					inputs: Vec::new(),
					steps: vec![
						CliStepDefinition::PrepareRelease {
							name: None,
							when: None,
							always_run: false,
							inputs: BTreeMap::new(),
							allow_empty_changesets: false,
						},
						CliStepDefinition::CommitRelease {
							name: None,
							when: None,
							always_run: false,
							inputs: BTreeMap::new(),
							no_verify: true,
							update_release_json: true,
							stage_all: false,
							commit_backend: ReleaseBackend::Hosted,
							hosted_auth: monochange_core::HostedCommitAuth::Token,
							hosted_url: Some(hosted_server.base_url()),
							oidc_audience: None,
						},
						CliStepDefinition::OpenReleaseRequest {
							name: None,
							when: None,
							always_run: false,
							inputs: BTreeMap::new(),
							no_verify: true,
							stage_all: false,
							backend: ReleaseBackend::Hosted,
							hosted_auth: monochange_core::HostedCommitAuth::Token,
							hosted_url: Some(hosted_server.base_url()),
						},
					],
					dry_run: false,
				};
				let mut misaligned_ctx = cli_context();
				misaligned_ctx.originating_command = Some("release".to_string());
				misaligned_ctx.prepared_cohort = Some(backend.clone());
				misaligned_ctx.prepared_release = Some(same_version_prepared("api"));
				misaligned_ctx.cohort_fingerprint = Some(
					monochange_hosting::cohort::CohortFingerprint::new(&[1; 32], &[2; 32]),
				);
				misaligned_ctx.cut_context.cohort = Some(backend.clone());
				misaligned_ctx.cut_context.cut_base_commit = Some(m1.clone());
				let step_in =
					step_inputs(&[("cohort", "backend"), ("update_release_json", "true")]);
				let state = StepExecutionState {
					root,
					configuration: &loaded.configuration,
					loaded_cohorts: &loaded,
					cli_command: &workflow_cmd,
					dry_run: false,
					prepared_release_path: None,
					show_progress: false,
					step_index: 1,
					step: &workflow_cmd.steps[1],
					step_inputs: &step_in,
				};
				let defaults = CommitReleaseStepDefaults {
					no_verify: true,
					update_release_json: true,
					stage_all: false,
					commit_backend: ReleaseBackend::Hosted,
					hosted_auth: monochange_core::HostedCommitAuth::Token,
					hosted_url: Some(&hosted_server.base_url()),
					oidc_audience: None,
				};
				let misaligned_err =
					execute_commit_release_step(&state, &mut misaligned_ctx, &defaults)
						.await
						.expect_err(
							"misaligned checkout must fail before network or record writes",
						);
				assert!(
					misaligned_err
						.to_string()
						.contains("cannot open cut release request"),
					"{misaligned_err}"
				);
				assert!(!root.join(".monochange/releases").exists());

				// 2b. Missing prepared cut_base_commit with a valid `--from` matching HEAD
				// must still be rejected for configured cohorts (both hosted and local),
				// with no release record writes, staging, branch updates, uploads, or network.
				for (backend_kind, label) in [
					(ReleaseBackend::Hosted, "hosted"),
					(ReleaseBackend::Local, "local"),
				] {
					let mut missing_base_ctx = cli_context();
					missing_base_ctx.originating_command = Some("release".to_string());
					missing_base_ctx.prepared_cohort = Some(backend.clone());
					missing_base_ctx.prepared_release = Some(same_version_prepared("api"));
					missing_base_ctx.cohort_fingerprint = Some(
						monochange_hosting::cohort::CohortFingerprint::new(&[1; 32], &[2; 32]),
					);
					missing_base_ctx.cut_context.cohort = Some(backend.clone());
					missing_base_ctx.cut_context.cut_base_commit = None;
					let from_inputs = step_inputs(&[
						("cohort", "backend"),
						("from", &m2),
						("update_release_json", "true"),
						("no_verify", "true"),
					]);
					let from_state = StepExecutionState {
						root,
						configuration: &loaded.configuration,
						loaded_cohorts: &loaded,
						cli_command: &workflow_cmd,
						dry_run: false,
						prepared_release_path: None,
						show_progress: false,
						step_index: 1,
						step: &workflow_cmd.steps[1],
						step_inputs: &from_inputs,
					};
					let from_defaults = CommitReleaseStepDefaults {
						no_verify: true,
						update_release_json: true,
						stage_all: false,
						commit_backend: backend_kind,
						hosted_auth: monochange_core::HostedCommitAuth::Token,
						hosted_url: Some(&hosted_server.base_url()),
						oidc_audience: None,
					};
					let missing_base_err = execute_commit_release_step(
						&from_state,
						&mut missing_base_ctx,
						&from_defaults,
					)
					.await
					.expect_err(&format!(
						"{label}: missing prepared base with valid --from must fail"
					));
					assert!(
						missing_base_err.to_string().contains("has no base commit"),
						"{label}: {missing_base_err}"
					);
					assert_eq!(missing_base_ctx.cut_context.cut_base_commit, None);
				}
				assert!(!root.join(".monochange/releases").exists());
				assert_eq!(run_test_git(root, &["diff", "--cached", "--name-only"]), "");
				assert_eq!(run_test_git(root, &["branch", "--list", "release/*"]), "");
				assert_eq!(run_test_git(root, &["rev-parse", "HEAD"]), m2);
				hosted_unexpected.assert_calls_async(0).await;
				hosted_unexpected.delete_async().await;

				// 3. Aligned real checkout at M1: local backend separates backend and default
				// (and confirms matching `--from`), while hosted backend honors frontend's
				// overridden cut template and branch prefix.
				let hosted_frontend_mock = hosted_server
					.mock_async(|when, then| {
						when.method(httpmock::Method::POST)
							.path("/api/release-commits")
							.json_body_includes(
								serde_json::json!({
									"branch": "monochange/release/frontend/v2.0.0",
									"base_branch": "main",
									"cut_base_branch": "trains/frontend/v2.0.0",
									"base_commit": m1,
									"allow_base_ancestor": true,
									"subject": "ship frontend v2.0.0",
								})
								.to_string(),
							);
						then.status(200).json_body(serde_json::json!({
							"commit": "frontend-hosted-sha",
							"verified": true,
							"status": "completed",
						}));
					})
					.await;

				run_test_git(root, &["checkout", "--detach", &m1]);
				let mut hosted_ctx = cli_context();
				hosted_ctx.prepared_cohort = Some(frontend.clone());
				hosted_ctx.prepared_release = Some(same_version_prepared("web"));
				hosted_ctx.cut_context.cohort = Some(frontend.clone());
				hosted_ctx.cut_context.cut_base_commit = Some(m1.clone());
				let cmd = synthetic_step_command_definition("commit-release").unwrap();
				let hosted_in = step_inputs(&[
					("cohort", "frontend"),
					("update_release_json", "true"),
					("hosted_auth", "token"),
					("hosted_url", &hosted_server.base_url()),
				]);
				let hosted_state = step_state(root, &loaded, &cmd, &hosted_in, false);
				let hosted_defaults = CommitReleaseStepDefaults {
					no_verify: true,
					update_release_json: true,
					stage_all: false,
					commit_backend: ReleaseBackend::Hosted,
					hosted_auth: monochange_core::HostedCommitAuth::Token,
					hosted_url: Some(&hosted_server.base_url()),
					oidc_audience: None,
				};
				execute_commit_release_step(&hosted_state, &mut hosted_ctx, &hosted_defaults)
					.await
					.unwrap();
				hosted_frontend_mock.assert_calls_async(1).await;
				assert_eq!(
					hosted_ctx
						.release_commit_report
						.as_ref()
						.and_then(|report| report.commit.as_deref()),
					Some("frontend-hosted-sha")
				);

				for (id, selector, pkg, expected_branch) in [
					("backend", &backend, "api", "release/backend/v2.0.0"),
					("default", &default_cohort, "cli", "release/default/v2.0.0"),
				] {
					run_test_git(root, &["checkout", "--detach", &m1]);
					let mut local_ctx = cli_context();
					local_ctx.prepared_cohort = Some(selector.clone());
					local_ctx.prepared_release = Some(same_version_prepared(pkg));
					local_ctx.cut_context.cohort = Some(selector.clone());
					local_ctx.cut_context.cut_base_commit = Some(m1.clone());
					run_commit_step(
						root,
						&loaded,
						&[
							("cohort", id),
							("from", &m1),
							("no_verify", "true"),
							("update_release_json", "true"),
						],
						ReleaseBackend::Local,
						false,
						&mut local_ctx,
					)
					.await
					.unwrap();
					assert_eq!(
						run_test_git(
							root,
							&["rev-parse", &format!("refs/heads/{expected_branch}")]
						),
						m1
					);
				}

				// Confirming with a mismatched `--from` still fails for configured cohorts.
				run_test_git(root, &["checkout", "--detach", &m1]);
				let mut mismatch_ctx = cli_context();
				mismatch_ctx.prepared_cohort = Some(backend.clone());
				mismatch_ctx.prepared_release = Some(same_version_prepared("api"));
				mismatch_ctx.cut_context.cohort = Some(backend.clone());
				mismatch_ctx.cut_context.cut_base_commit = Some(m1.clone());
				let mismatch_err = run_commit_step(
					root,
					&loaded,
					&[("cohort", "backend"), ("from", &m2)],
					ReleaseBackend::Local,
					false,
					&mut mismatch_ctx,
				)
				.await
				.expect_err("mismatched --from must fail");
				assert!(
					mismatch_err.to_string().contains("does not match `--from"),
					"{mismatch_err}"
				);
			},
		)
		.await;
		github_unexpected.assert_calls_async(0).await;

		// 4. Legacy no-cohort `CommitRelease` with `strategy = "cut"` and absent
		// prepared `cut_base_commit` still allows `--from` to populate it.
		let (_legacy_origin, legacy_repo, legacy_m1, _legacy_m2) =
			init_cut_repo_with_origin("head");
		let legacy_root = legacy_repo.path();
		run_test_git(legacy_root, &["checkout", "--detach", &legacy_m1]);
		let legacy_loaded =
			monochange_config::load_workspace_configuration_with_cohorts(legacy_root).unwrap();
		assert!(!legacy_loaded.has_cohorts());
		let mut legacy_ctx = cli_context();
		let mut legacy_prepared = cohort_prepared_release_for("core", "1.1.0");
		legacy_prepared.release_targets[0].version_format = VersionFormat::Primary;
		legacy_prepared.release_targets[0].tag_name = "v1.1.0".to_string();
		legacy_prepared.changed_files = vec![PathBuf::from("Cargo.toml")];
		legacy_prepared.changelogs.clear();
		legacy_prepared.deleted_changesets.clear();
		legacy_ctx.prepared_release = Some(legacy_prepared);
		legacy_ctx.cut_context.cut_base_commit = None;
		run_commit_step(
			legacy_root,
			&legacy_loaded,
			&[
				("from", &legacy_m1),
				("no_verify", "true"),
				("update_release_json", "true"),
			],
			ReleaseBackend::Local,
			false,
			&mut legacy_ctx,
		)
		.await
		.unwrap();
		assert_eq!(
			legacy_ctx.cut_context.cut_base_commit.as_deref(),
			Some(legacy_m1.as_str())
		);
		assert_eq!(
			run_test_git(legacy_root, &["rev-parse", "refs/heads/release/v1.1.0"]),
			legacy_m1
		);
	});
}

fn cohort_publish_record_json(
	cohort: Option<&str>,
	cut_base_commit: Option<&str>,
	synced_from_commit: Option<&str>,
	target_id: &str,
	version_format: &str,
	tag_name: &str,
	version: &str,
) -> serde_json::Value {
	let mut record = serde_json::json!({
		"schema_version": monochange_core::RELEASE_RECORD_SCHEMA_VERSION,
		"kind": monochange_core::RELEASE_RECORD_KIND,
		"created_at": "2026-06-15T00:00:00Z",
		"command": "monochange release",
		"version": version,
		"release_targets": [{
			"id": target_id,
			"kind": "package",
			"version": version,
			"version_format": version_format,
			"tag": true,
			"release": true,
			"tag_name": tag_name,
			"members": [target_id],
		}],
		"released_packages": [target_id],
		"changed_files": [],
	});

	if let Some(cohort) = cohort {
		record["cohort"] = serde_json::json!(cohort);
	}
	if let Some(cut_base_commit) = cut_base_commit {
		record["cut_base_commit"] = serde_json::json!(cut_base_commit);
	}
	if let Some(synced_from_commit) = synced_from_commit {
		record["synced_from_commit"] = serde_json::json!(synced_from_commit);
	}

	record
}

fn commit_cohort_release_record(
	root: &Path,
	branch: &str,
	record: &serde_json::Value,
	record_dir: &str,
	tag_name: Option<&str>,
	delete_branch: bool,
) -> String {
	run_test_git(root, &["checkout", "main"]);
	run_test_git(root, &["checkout", "-B", branch]);
	let rel_path = format!(".monochange/releases/{record_dir}/release.json");
	let full_path = root.join(&rel_path);
	fs::create_dir_all(full_path.parent().unwrap()).unwrap();
	fs::write(&full_path, serde_json::to_string_pretty(record).unwrap()).unwrap();
	run_test_git(root, &["add", &rel_path]);
	run_test_git(root, &["commit", "-m", "chore(release): record"]);
	let sha = run_test_git(root, &["rev-parse", "HEAD"]);
	if let Some(tag_name) = tag_name {
		run_test_git(root, &["tag", "-f", tag_name]);
	}
	if delete_branch {
		run_test_git(root, &["checkout", "main"]);
		run_test_git(root, &["branch", "-D", branch]);
	}
	sha
}

async fn mock_github_publish_release_endpoints<'a>(
	server: &'a httpmock::MockServer,
	tag_name: &str,
	expected_draft: bool,
	expected_make_latest: Option<&str>,
) -> httpmock::Mock<'a> {
	let encoded_tag = tag_name.replace('/', "%2F");
	let lookup_path = format!("/repos/acme/widgets/releases/tags/{encoded_tag}");
	server
		.mock_async(move |when, then| {
			when.method(httpmock::Method::GET).path(&lookup_path);
			then.status(404)
				.json_body(serde_json::json!({ "message": "Not Found" }));
		})
		.await;

	let tag_owned = tag_name.to_string();
	let latest_owned = expected_make_latest.map(ToString::to_string);
	server
		.mock_async(move |when, then| {
			let when = when
				.method(httpmock::Method::POST)
				.path("/repos/acme/widgets/releases")
				.body_includes(format!("\"tag_name\":\"{tag_owned}\""))
				.body_includes(format!("\"draft\":{expected_draft}"));
			if let Some(ref latest) = latest_owned {
				let _ = when.body_includes(format!("\"make_latest\":\"{latest}\""));
			} else {
				let _ = when.body_excludes("\"make_latest\"");
			}
			then.status(201).json_body(serde_json::json!({
				"id": 42,
				"html_url": format!("https://github.com/acme/widgets/releases/tag/{tag_owned}")
			}));
		})
		.await
}

async fn mock_github_delete_ref<'a>(
	server: &'a httpmock::MockServer,
	branch: &str,
) -> httpmock::Mock<'a> {
	let path = format!("/repos/acme/widgets/git/refs/heads/{branch}");
	server
		.mock_async(move |when, then| {
			when.method(httpmock::Method::DELETE).path(&path);
			then.status(204);
		})
		.await
}

async fn run_publish_release_step(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	inputs: &[(&str, &str)],
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<()> {
	let cmd = synthetic_step_command_definition("publish-release").unwrap();
	let step_in = step_inputs(inputs);
	let state = step_state(root, loaded, &cmd, &step_in, dry_run);
	context.dry_run = dry_run;
	execute_publish_release_step(&state, context).await?;
	Ok(())
}

async fn run_publish_packages_step(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	inputs: &[(&str, &str)],
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<()> {
	let cmd = synthetic_step_command_definition("publish-packages").unwrap();
	let step_in = step_inputs(inputs);
	let state = step_state(root, loaded, &cmd, &step_in, dry_run);
	let mut progress = ProgressReporter::new(&cmd, dry_run, true, ProgressFormat::Auto);
	context.dry_run = dry_run;
	execute_publish_packages_step(&state, context, &mut progress).await?;
	Ok(())
}

fn cohort_publish_mixed_global_cut_toml() -> &'static str {
	r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["release/*", "cuts/*"]
enforce_for_publish = true

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
retention = "delete"

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"
publish = { enabled = false }

[package.api]
path = "crates/api"
type = "cargo"
publish = { enabled = false }

[package.web]
path = "crates/web"
type = "cargo"
publish = { enabled = false }

[package.sdk]
path = "crates/sdk"
type = "cargo"
publish = { enabled = false }

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests.cut]
branch_template = "cuts/{{ cohort }}-{{ cut_id }}"

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests.cut]
retention = "keep"

[cohort.frontend]
members = ["web"]

[cohort.frontend.pull_requests]
strategy = "rolling"
"#
}

#[test]
fn publish_release_scopes_cut_cleanup_to_actual_cohort_overrides_implicit_default_and_legacy() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_publish_mixed_global_cut_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		// Commit live cut branches for implicit `default`, `backend`, `sdk` (`keep`),
		// and a rolling branch for `frontend`.
		let default_commit = commit_cohort_release_record(
			root,
			"release/default/v1.1.0",
			&cohort_publish_record_json(None, Some(&m1), None, "cli", "primary", "v1.1.0", "1.1.0"),
			"default-v1.1.0",
			Some("v1.1.0"),
			false,
		);
		let backend_commit = commit_cohort_release_record(
			root,
			"cuts/backend-api-v1.1.0",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1),
				None,
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"backend-api-v1.1.0",
			Some("api/v1.1.0"),
			false,
		);
		let sdk_commit = commit_cohort_release_record(
			root,
			"release/sdk/sdk-v1.1.0",
			&cohort_publish_record_json(
				Some("sdk"),
				Some(&m1),
				None,
				"sdk",
				"namespaced",
				"sdk/v1.1.0",
				"1.1.0",
			),
			"sdk-v1.1.0",
			Some("sdk/v1.1.0"),
			false,
		);
		let frontend_commit = commit_cohort_release_record(
			root,
			"release/frontend-rolling",
			&cohort_publish_record_json(
				Some("frontend"),
				Some(&m1),
				None,
				"web",
				"namespaced",
				"web/v1.1.0",
				"1.1.0",
			),
			"frontend-web-v1.1.0",
			Some("web/v1.1.0"),
			false,
		);
		// Synced bookkeeping commit for `backend` must not trigger cut branch cleanup.
		let synced_backend_commit = commit_cohort_release_record(
			root,
			"release/synced-bookkeeping",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1),
				Some(&backend_commit),
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"synced-backend-api-v1.1.0",
			None,
			false,
		);

		let post_default =
			mock_github_publish_release_endpoints(&server, "v1.1.0", false, Some("true")).await;
		let post_backend_draft =
			mock_github_publish_release_endpoints(&server, "api/v1.1.0", true, Some("false")).await;
		let post_backend_live =
			mock_github_publish_release_endpoints(&server, "api/v1.1.0", false, Some("false"))
				.await;
		let post_sdk =
			mock_github_publish_release_endpoints(&server, "sdk/v1.1.0", false, Some("false"))
				.await;
		let post_frontend =
			mock_github_publish_release_endpoints(&server, "web/v1.1.0", false, Some("false"))
				.await;

		let delete_default = mock_github_delete_ref(&server, "release/default/v1.1.0").await;
		let delete_legacy_default = mock_github_delete_ref(&server, "release/v1.1.0").await;
		let delete_backend = mock_github_delete_ref(&server, "cuts/backend-api-v1.1.0").await;
		let delete_sdk = mock_github_delete_ref(&server, "release/sdk/sdk-v1.1.0").await;
		let delete_frontend = mock_github_delete_ref(&server, "release/frontend/web-v1.1.0").await;

		with_github_test_env(async {
			// 1. Implicit `default` (multi-cut without explicit global template) deletes
			// `release/default/v1.1.0` (never `release/v1.1.0`) and preserves `make_latest = true`.
			let mut default_ctx = cli_context();
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &default_commit)],
				false,
				&mut default_ctx,
			)
			.await
			.unwrap();
			assert_eq!(default_ctx.published_cohort, None);
			assert!(default_ctx.command_logs.iter().any(|log| {
				log.contains("deleted published cut branch `release/default/v1.1.0`")
			}));

			// 2. Named `backend` with custom template and `draft = true` deletes `cuts/backend-api-v1.1.0`
			// and preserves `draft = true` and `make_latest = false`.
			let mut backend_ctx = cli_context();
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &backend_commit), ("draft", "true")],
				false,
				&mut backend_ctx,
			)
			.await
			.unwrap();
			assert_eq!(backend_ctx.published_cohort.as_deref(), Some("backend"));
			assert!(backend_ctx.release_requests[0].draft);
			assert!(backend_ctx.command_logs.iter().any(|log| {
				log.contains("deleted published cut branch `cuts/backend-api-v1.1.0`")
			}));

			// 3. `sdk` (`retention = "keep"` override) and `frontend` (`strategy = "rolling"` override)
			// publish releases but NEVER delete any cut branch.
			let mut sdk_ctx = cli_context();
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &sdk_commit)],
				false,
				&mut sdk_ctx,
			)
			.await
			.unwrap();
			assert_eq!(sdk_ctx.published_cohort.as_deref(), Some("sdk"));
			assert!(sdk_ctx.command_logs.is_empty());

			let mut frontend_ctx = cli_context();
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &frontend_commit)],
				false,
				&mut frontend_ctx,
			)
			.await
			.unwrap();
			assert_eq!(frontend_ctx.published_cohort.as_deref(), Some("frontend"));
			assert!(frontend_ctx.command_logs.is_empty());

			// 4. Synced bookkeeping commit never deletes a cut branch.
			let mut synced_ctx = cli_context();
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &synced_backend_commit)],
				false,
				&mut synced_ctx,
			)
			.await
			.unwrap();
			assert!(synced_ctx.command_logs.is_empty());

			// 5. Prepared release in the same workflow deletes only the prepared cohort's cut branch
			// (dry-run makes zero provider calls).
			let backend_selector =
				monochange_core::cohort::CohortSelector::named("backend").unwrap();
			let mut prepared_dry_ctx = cli_context();
			prepared_dry_ctx.prepared_cohort = Some(backend_selector.clone());
			prepared_dry_ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &backend_commit)],
				true,
				&mut prepared_dry_ctx,
			)
			.await
			.unwrap();
			assert!(prepared_dry_ctx.command_logs.is_empty());

			let mut prepared_live_ctx = cli_context();
			prepared_live_ctx.prepared_cohort = Some(backend_selector);
			prepared_live_ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
			run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &backend_commit)],
				false,
				&mut prepared_live_ctx,
			)
			.await
			.unwrap();
			assert!(prepared_live_ctx.command_logs.iter().any(|log| {
				log.contains("deleted published cut branch `cuts/backend-api-v1.1.0`")
			}));
		})
		.await;

		post_default.assert_calls_async(1).await;
		post_backend_draft.assert_calls_async(1).await;
		post_backend_live.assert_calls_async(2).await;
		post_sdk.assert_calls_async(1).await;
		post_frontend.assert_calls_async(1).await;
		delete_default.assert_calls_async(1).await;
		delete_legacy_default.assert_calls_async(0).await;
		delete_backend.assert_calls_async(2).await;
		delete_sdk.assert_calls_async(0).await;
		delete_frontend.assert_calls_async(0).await;

		// 6. Global `rolling` with named cohort `backend` overriding `strategy = "cut"` + `retention = "delete"`,
		// plus same-version sibling `sdk` (`1.1.0`) also overriding `cut` + `delete`:
		// each deletes only its own cut branch, while rolling `default` deletes nothing.
		let rolling_base_toml = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["release/*", "main"]
enforce_for_publish = true

[source.pull_requests]
enabled = true
strategy = "rolling"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
retention = "keep"

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"
publish = { enabled = false }

[package.api]
path = "crates/api"
type = "cargo"
publish = { enabled = false }

[package.web]
path = "crates/web"
type = "cargo"
publish = { enabled = false }

[package.sdk]
path = "crates/sdk"
type = "cargo"
publish = { enabled = false }

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests]
strategy = "cut"

[cohort.backend.pull_requests.cut]
retention = "delete"

[cohort.sdk]
members = ["sdk"]

[cohort.sdk.pull_requests]
strategy = "cut"

[cohort.sdk.pull_requests.cut]
retention = "delete"
"#;
		let rolling_server = httpmock::MockServer::start_async().await;
		let (_origin2, repo2, m1_2, _m2_2) = init_cohort_cut_repo(rolling_base_toml);
		let root2 = repo2.path();
		let loaded2 = load_cohort_cut_test_config(root2, &rolling_server.base_url());

		let b_commit = commit_cohort_release_record(
			root2,
			"release/backend/api-v1.1.0",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1_2),
				None,
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"backend-api-v1.1.0",
			Some("api/v1.1.0"),
			false,
		);
		let s_commit = commit_cohort_release_record(
			root2,
			"release/sdk/sdk-v1.1.0",
			&cohort_publish_record_json(
				Some("sdk"),
				Some(&m1_2),
				None,
				"sdk",
				"namespaced",
				"sdk/v1.1.0",
				"1.1.0",
			),
			"sdk-v1.1.0",
			Some("sdk/v1.1.0"),
			false,
		);
		let d_commit = commit_cohort_release_record(
			root2,
			"main",
			&cohort_publish_record_json(None, None, None, "cli", "primary", "v1.1.0", "1.1.0"),
			"default-v1.1.0",
			Some("v1.1.0"),
			false,
		);

		let post_b = mock_github_publish_release_endpoints(
			&rolling_server,
			"api/v1.1.0",
			false,
			Some("false"),
		)
		.await;
		let post_s = mock_github_publish_release_endpoints(
			&rolling_server,
			"sdk/v1.1.0",
			false,
			Some("false"),
		)
		.await;
		let post_d =
			mock_github_publish_release_endpoints(&rolling_server, "v1.1.0", false, Some("true"))
				.await;
		let del_b = mock_github_delete_ref(&rolling_server, "release/backend/api-v1.1.0").await;
		let del_s = mock_github_delete_ref(&rolling_server, "release/sdk/sdk-v1.1.0").await;
		let del_d = mock_github_delete_ref(&rolling_server, "release/v1.1.0").await;

		with_github_test_env(async {
			let mut ctx = cli_context();
			run_publish_release_step(root2, &loaded2, &[("from-ref", &b_commit)], false, &mut ctx)
				.await
				.unwrap();
			del_b.assert_calls_async(1).await;
			del_s.assert_calls_async(0).await;

			let mut ctx = cli_context();
			run_publish_release_step(root2, &loaded2, &[("from-ref", &s_commit)], false, &mut ctx)
				.await
				.unwrap();
			del_b.assert_calls_async(1).await;
			del_s.assert_calls_async(1).await;

			let mut ctx = cli_context();
			run_publish_release_step(root2, &loaded2, &[("from-ref", &d_commit)], false, &mut ctx)
				.await
				.unwrap();
		})
		.await;
		post_b.assert_calls_async(1).await;
		post_s.assert_calls_async(1).await;
		post_d.assert_calls_async(1).await;
		del_d.assert_calls_async(0).await;

		// 7. Legacy no-cohort workspace preserves unscoped `release/v1.1.0` cleanup and omits `make_latest`.
		let legacy_toml = r#"[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["release/*"]
enforce_for_publish = true

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"

[source.pull_requests.cut]
retention = "delete"

[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"
publish = { enabled = false }
"#;
		let legacy_server = httpmock::MockServer::start_async().await;
		let (_origin3, repo3, m1_3, _m2_3) = init_cohort_cut_repo(legacy_toml);
		let root3 = repo3.path();
		let legacy_loaded = load_cohort_cut_test_config(root3, &legacy_server.base_url());
		let legacy_commit = commit_cohort_release_record(
			root3,
			"release/v1.1.0",
			&cohort_publish_record_json(
				None,
				Some(&m1_3),
				None,
				"cli",
				"primary",
				"v1.1.0",
				"1.1.0",
			),
			"legacy-v1.1.0",
			Some("v1.1.0"),
			false,
		);
		let post_legacy =
			mock_github_publish_release_endpoints(&legacy_server, "v1.1.0", false, None).await;
		let del_legacy = mock_github_delete_ref(&legacy_server, "release/v1.1.0").await;

		with_github_test_env(async {
			let mut ctx = cli_context();
			run_publish_release_step(
				root3,
				&legacy_loaded,
				&[("from-ref", &legacy_commit)],
				false,
				&mut ctx,
			)
			.await
			.unwrap();
			assert!(
				ctx.command_logs
					.iter()
					.any(|log| { log.contains("deleted published cut branch `release/v1.1.0`") })
			);
		})
		.await;
		post_legacy.assert_calls_async(1).await;
		del_legacy.assert_calls_async(1).await;
	});
}

#[test]
fn publish_release_fails_before_provider_writes_on_invalid_identity_template_or_mismatched_ref() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_publish_mixed_global_cut_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		// Any HTTP write attempt MUST fail the assertions at the end.
		let any_post = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST);
				then.status(201).json_body(serde_json::json!({
					"id": 999,
					"html_url": "https://github.com/acme/widgets/releases/tag/unexpected"
				}));
			})
			.await;
		let any_delete = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::DELETE);
				then.status(204);
			})
			.await;

		let unknown_record_commit = commit_cohort_release_record(
			root,
			"release/ghost/v1.1.0",
			&cohort_publish_record_json(
				Some("ghost"),
				Some(&m1),
				None,
				"api",
				"namespaced",
				"ghost/v1.1.0",
				"1.1.0",
			),
			"ghost-v1.1.0",
			Some("ghost/v1.1.0"),
			false,
		);
		let reserved_default_commit = commit_cohort_release_record(
			root,
			"release/bad-default/v1.1.0",
			&cohort_publish_record_json(
				Some("default"),
				Some(&m1),
				None,
				"cli",
				"primary",
				"v1.1.0",
				"1.1.0",
			),
			"bad-default-v1.1.0",
			None,
			false,
		);
		let invalid_id_commit = commit_cohort_release_record(
			root,
			"release/bad-id/v1.1.0",
			&cohort_publish_record_json(
				Some("Bad_Id"),
				Some(&m1),
				None,
				"api",
				"namespaced",
				"bad/v1.1.0",
				"1.1.0",
			),
			"bad-id-v1.1.0",
			None,
			false,
		);
		let backend_commit = commit_cohort_release_record(
			root,
			"cuts/backend-api-v1.1.0",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1),
				None,
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"backend-api-v1.1.0",
			Some("api/v1.1.0"),
			false,
		);
		let sdk_commit = commit_cohort_release_record(
			root,
			"release/sdk/sdk-v1.1.0",
			&cohort_publish_record_json(
				Some("sdk"),
				Some(&m1),
				None,
				"sdk",
				"namespaced",
				"sdk/v1.1.0",
				"1.1.0",
			),
			"sdk-v1.1.0",
			Some("sdk/v1.1.0"),
			false,
		);
		let frontend_deleted_commit = commit_cohort_release_record(
			root,
			"release/frontend/web-v1.1.0",
			&cohort_publish_record_json(
				Some("frontend"),
				Some(&m1),
				None,
				"web",
				"namespaced",
				"web/v1.1.0",
				"1.1.0",
			),
			"frontend-web-v1.1.0",
			Some("web/v1.1.0"),
			true,
		);

		with_github_test_env(async {
			// 1. Unknown record cohort fails before provider writes.
			let mut ctx = cli_context();
			let err = run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &unknown_record_commit)],
				false,
				&mut ctx,
			)
			.await
			.expect_err("unknown record cohort must fail")
			.to_string();
			assert!(err.contains("unknown release cohort `ghost`"), "{err}");

			// 2. Reserved `"default"` and malformed record cohort ids fail before provider writes.
			for (label, commit) in [
				("reserved default", &reserved_default_commit),
				("invalid format", &invalid_id_commit),
			] {
				let mut ctx = cli_context();
				let err = run_publish_release_step(
					root,
					&loaded,
					&[("from-ref", commit)],
					false,
					&mut ctx,
				)
				.await
				.expect_err(label)
				.to_string();
				assert!(
					err.contains("invalid release record cohort"),
					"{label}: {err}"
				);
			}

			// 3. Prepared release with missing or unknown `prepared_cohort` fails before writes.
			let mut missing_cohort_ctx = cli_context();
			missing_cohort_ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
			let missing_err = run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &backend_commit)],
				false,
				&mut missing_cohort_ctx,
			)
			.await
			.expect_err("missing prepared cohort must fail")
			.to_string();
			assert!(
				missing_err.contains("missing cohort identity"),
				"{missing_err}"
			);

			let mut unknown_prepared_ctx = cli_context();
			unknown_prepared_ctx.prepared_cohort =
				Some(monochange_core::cohort::CohortSelector::named("ghost").unwrap());
			unknown_prepared_ctx.prepared_release =
				Some(cohort_prepared_release_for("api", "1.1.0"));
			let unknown_prepared_err = run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &backend_commit)],
				false,
				&mut unknown_prepared_ctx,
			)
			.await
			.expect_err("unknown prepared cohort must fail")
			.to_string();
			assert!(
				unknown_prepared_err.contains("unknown release cohort `ghost`"),
				"{unknown_prepared_err}"
			);

			// 4. Invalid branch template fails in preflight `resolve_cohort_cut_branches` before writes.
			let mut bad_template_loaded = loaded.clone();
			bad_template_loaded
				.resolved_cohorts
				.iter_mut()
				.find(|cohort| cohort.id == "backend")
				.unwrap()
				.pull_requests
				.cut
				.branch_template = "release/{{ unsupported }}/{{ cut_id }}".to_string();
			let mut bad_tpl_ctx = cli_context();
			let bad_tpl_err = run_publish_release_step(
				root,
				&bad_template_loaded,
				&[("from-ref", &backend_commit)],
				false,
				&mut bad_tpl_ctx,
			)
			.await
			.expect_err("invalid cut branch template must fail before writes")
			.to_string();
			assert!(
				bad_tpl_err.contains("unsupported placeholder"),
				"{bad_tpl_err}"
			);

			// 5. Mismatched explicit `from-ref` on a prepared release fails before writes
			// (same-version sibling `sdk` commit supplied for prepared `backend` release).
			let mut mismatched_ref_ctx = cli_context();
			mismatched_ref_ctx.prepared_cohort =
				Some(monochange_core::cohort::CohortSelector::named("backend").unwrap());
			mismatched_ref_ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
			let mismatched_err = run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &sdk_commit)],
				false,
				&mut mismatched_ref_ctx,
			)
			.await
			.expect_err("mismatched sibling ref must fail before writes")
			.to_string();
			assert!(
				mismatched_err.contains(
					"belongs to cohort `sdk`, which does not match prepared cohort `backend`"
				),
				"{mismatched_err}"
			);

			// 6. Rolling override (`frontend`) under global cut fails branch verification on deleted branch before writes.
			let mut rolling_deleted_ctx = cli_context();
			let rolling_err = run_publish_release_step(
				root,
				&loaded,
				&[("from-ref", &frontend_deleted_commit)],
				false,
				&mut rolling_deleted_ctx,
			)
			.await
			.expect_err("rolling override on deleted branch must fail before writes")
			.to_string();
			assert!(
				rolling_err.contains("is not reachable from any configured release branch pattern"),
				"{rolling_err}"
			);

			// 7. Named cohort record in legacy no-cohort workspace fails before writes.
			let legacy_loaded = monochange_config::LoadedWorkspaceConfiguration {
				configuration: loaded.configuration.clone(),
				cohorts: Vec::new(),
				resolved_cohorts: Vec::new(),
			};
			let mut legacy_named_ctx = cli_context();
			let legacy_named_err = run_publish_release_step(
				root,
				&legacy_loaded,
				&[("from-ref", &backend_commit)],
				false,
				&mut legacy_named_ctx,
			)
			.await
			.expect_err("named cohort record in legacy workspace must fail before writes")
			.to_string();
			assert!(
				legacy_named_err.contains("does not declare any release cohorts"),
				"{legacy_named_err}"
			);
		})
		.await;

		any_post.assert_calls_async(0).await;
		any_delete.assert_calls_async(0).await;
	});
}

#[test]
fn publish_packages_and_publish_release_verify_deleted_cut_retries_consistently() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_publish_mixed_global_cut_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		// Create and delete cut branches for implicit `default`, `backend`, `sdk` (`keep`), and `frontend` (`rolling`).
		let default_commit = commit_cohort_release_record(
			root,
			"release/default/v1.1.0",
			&cohort_publish_record_json(None, Some(&m1), None, "cli", "primary", "v1.1.0", "1.1.0"),
			"default-v1.1.0",
			Some("v1.1.0"),
			true,
		);
		let backend_commit = commit_cohort_release_record(
			root,
			"cuts/backend-api-v1.1.0",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1),
				None,
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"backend-api-v1.1.0",
			Some("api/v1.1.0"),
			true,
		);
		let sdk_commit = commit_cohort_release_record(
			root,
			"release/sdk/sdk-v1.1.0",
			&cohort_publish_record_json(
				Some("sdk"),
				Some(&m1),
				None,
				"sdk",
				"namespaced",
				"sdk/v1.1.0",
				"1.1.0",
			),
			"sdk-v1.1.0",
			Some("sdk/v1.1.0"),
			true,
		);
		let frontend_commit = commit_cohort_release_record(
			root,
			"release/frontend/web-v1.1.0",
			&cohort_publish_record_json(
				Some("frontend"),
				Some(&m1),
				None,
				"web",
				"namespaced",
				"web/v1.1.0",
				"1.1.0",
			),
			"frontend-web-v1.1.0",
			Some("web/v1.1.0"),
			true,
		);

		let post_default =
			mock_github_publish_release_endpoints(&server, "v1.1.0", false, Some("true")).await;
		let post_backend =
			mock_github_publish_release_endpoints(&server, "api/v1.1.0", false, Some("false"))
				.await;
		// Deleted cut branches return 404 on retry cleanup (`Ok(false)`).
		for branch in ["release/default/v1.1.0", "cuts/backend-api-v1.1.0"] {
			let path = format!("/repos/acme/widgets/git/refs/heads/{branch}");
			server
				.mock_async(move |when, then| {
					when.method(httpmock::Method::DELETE).path(&path);
					then.status(404);
				})
				.await;
		}

		with_github_test_env(async {
			// Positive retries: implicit `default` and named `backend` pass BOTH steps.
			for (tag, commit, expected_cohort) in [
				("v1.1.0", &default_commit, None),
				("api/v1.1.0", &backend_commit, Some("backend")),
			] {
				run_test_git(root, &["checkout", "--detach", commit]);

				let mut rel_ctx = cli_context();
				run_publish_release_step(root, &loaded, &[("from-ref", tag)], false, &mut rel_ctx)
					.await
					.unwrap_or_else(|err| panic!("PublishRelease retry failed for {tag}: {err}"));
				assert_eq!(rel_ctx.published_cohort.as_deref(), expected_cohort);

				let mut pkg_ctx = cli_context();
				run_publish_packages_step(root, &loaded, &[("from", tag)], false, &mut pkg_ctx)
					.await
					.unwrap_or_else(|err| panic!("PublishPackages retry failed for {tag}: {err}"));
				assert_eq!(pkg_ctx.published_cohort.as_deref(), expected_cohort);
			}

			// Negative retries: `sdk` (`keep`) and `frontend` (`rolling`) fail BOTH steps.
			for (label, tag, commit) in [
				("sdk keep", "sdk/v1.1.0", &sdk_commit),
				("frontend rolling", "web/v1.1.0", &frontend_commit),
			] {
				run_test_git(root, &["checkout", "--detach", commit]);

				let mut rel_ctx = cli_context();
				assert!(
					run_publish_release_step(
						root,
						&loaded,
						&[("from-ref", tag)],
						false,
						&mut rel_ctx,
					)
					.await
					.is_err(),
					"PublishRelease must reject {label}"
				);

				let mut pkg_ctx = cli_context();
				assert!(
					run_publish_packages_step(root, &loaded, &[("from", tag)], false, &mut pkg_ctx)
						.await
						.is_err(),
					"PublishPackages must reject {label}"
				);
			}

			// Same-version sibling mismatch on prepared `PublishPackages` (checked out at `backend`
			// deleted cut, but prepared release belongs to `sdk`) fails closed.
			run_test_git(root, &["checkout", "--detach", &backend_commit]);
			let mut sibling_pkg_ctx = cli_context();
			sibling_pkg_ctx.prepared_cohort =
				Some(monochange_core::cohort::CohortSelector::named("sdk").unwrap());
			sibling_pkg_ctx.prepared_release = Some(cohort_prepared_release_for("sdk", "1.1.0"));
			let sibling_err = run_publish_packages_step(
				root,
				&loaded,
				&[("from", "api/v1.1.0")],
				false,
				&mut sibling_pkg_ctx,
			)
			.await
			.expect_err("prepared PublishPackages must reject sibling deleted cut")
			.to_string();
			assert!(
				sibling_err.contains("is not reachable from any configured release branch pattern"),
				"{sibling_err}"
			);

			// Existing explicit `from` checkout safety check stays intact for `PublishPackages`.
			run_test_git(root, &["checkout", "main"]);
			let mut checkout_mismatch_ctx = cli_context();
			let checkout_err = run_publish_packages_step(
				root,
				&loaded,
				&[("from", "api/v1.1.0")],
				false,
				&mut checkout_mismatch_ctx,
			)
			.await
			.expect_err("explicit `from` must still require matching checkout")
			.to_string();
			assert!(
				checkout_err.contains("selects the release record and does not check out source"),
				"{checkout_err}"
			);
		})
		.await;

		post_default.assert_calls_async(1).await;
		post_backend.assert_calls_async(1).await;
	});
}

#[test]
fn publish_release_never_deletes_cut_from_ancestor_ambiguous_synced_or_mismatching_records() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_publish_mixed_global_cut_toml());
		let root = repo_dir.path();
		let loaded_enforced = load_cohort_cut_test_config(root, &server.base_url());
		let mut loaded_disabled = loaded_enforced.clone();
		loaded_disabled
			.configuration
			.source
			.as_mut()
			.unwrap()
			.releases
			.enforce_for_publish = false;

		// 1. Ancestor record: old `backend` cut behind a newer unrelated commit on an allowed branch.
		let backend_cut_commit = commit_cohort_release_record(
			root,
			"cuts/backend-api-v1.1.0",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1),
				None,
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"backend-api-v1.1.0",
			Some("api/v1.1.0"),
			false,
		);
		fs::write(root.join("unrelated.txt"), "after cut\n").unwrap();
		run_test_git(root, &["add", "unrelated.txt"]);
		run_test_git(root, &["commit", "-m", "chore: unrelated commit after cut"]);
		let ancestor_ref_commit = run_test_git(root, &["rev-parse", "HEAD"]);

		// 2. Ambiguous commit: both `default` and `backend` records on the same commit on an allowed branch.
		run_test_git(root, &["checkout", "main"]);
		run_test_git(root, &["checkout", "-B", "release/ambiguous-cut"]);
		let default_rec =
			cohort_publish_record_json(None, Some(&m1), None, "cli", "primary", "v1.1.0", "1.1.0");
		let backend_rec = cohort_publish_record_json(
			Some("backend"),
			Some(&m1),
			None,
			"api",
			"namespaced",
			"api/v1.1.0",
			"1.1.0",
		);
		fs::create_dir_all(root.join(".monochange/releases/default-ambig")).unwrap();
		fs::write(
			root.join(".monochange/releases/default-ambig/release.json"),
			serde_json::to_string_pretty(&default_rec).unwrap(),
		)
		.unwrap();
		fs::create_dir_all(root.join(".monochange/releases/backend-ambig")).unwrap();
		fs::write(
			root.join(".monochange/releases/backend-ambig/release.json"),
			serde_json::to_string_pretty(&backend_rec).unwrap(),
		)
		.unwrap();
		run_test_git(root, &["add", ".monochange/releases"]);
		run_test_git(root, &["commit", "-m", "chore(release): ambiguous"]);
		let ambiguous_commit = run_test_git(root, &["rev-parse", "HEAD"]);

		// 3. Synced bookkeeping commit on an allowed branch.
		let synced_commit = commit_cohort_release_record(
			root,
			"release/synced-backend",
			&cohort_publish_record_json(
				Some("backend"),
				Some(&m1),
				Some(&backend_cut_commit),
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"synced-backend",
			None,
			false,
		);

		// 4. Cut record without `cut_base_commit` on an allowed branch.
		let no_cut_base_commit = commit_cohort_release_record(
			root,
			"cuts/backend-no-base",
			&cohort_publish_record_json(
				Some("backend"),
				None,
				None,
				"api",
				"namespaced",
				"api/v1.1.0",
				"1.1.0",
			),
			"backend-no-base",
			None,
			false,
		);

		// 5. Exact `sdk` cut commit (for prepared-release cohort mismatch with `enforce_for_publish = { enabled = false }`).
		let sdk_commit = commit_cohort_release_record(
			root,
			"release/sdk/sdk-v1.1.0",
			&cohort_publish_record_json(
				Some("sdk"),
				Some(&m1),
				None,
				"sdk",
				"namespaced",
				"sdk/v1.1.0",
				"1.1.0",
			),
			"sdk-v1.1.0",
			Some("sdk/v1.1.0"),
			false,
		);

		let post_api_110 =
			mock_github_publish_release_endpoints(&server, "api/v1.1.0", false, Some("false"))
				.await;
		let post_api_120 =
			mock_github_publish_release_endpoints(&server, "api/v1.2.0", false, Some("false"))
				.await;
		let post_default =
			mock_github_publish_release_endpoints(&server, "v1.1.0", false, Some("true")).await;
		let any_delete = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::DELETE);
				then.status(204);
			})
			.await;

		let backend_selector = monochange_core::cohort::CohortSelector::named("backend").unwrap();

		with_github_test_env(async {
			// Both with normal branch verification passing AND with `enforce_for_publish = { enabled = false }`,
			// ancestor, ambiguous, synced, and missing-cut-base records MUST NOT delete any cut branch.
			for loaded in [&loaded_enforced, &loaded_disabled] {
				for commit in [
					&ancestor_ref_commit,
					&ambiguous_commit,
					&synced_commit,
					&no_cut_base_commit,
				] {
					let mut ctx = cli_context();
					run_publish_release_step(
						root,
						loaded,
						&[("from-ref", commit)],
						false,
						&mut ctx,
					)
					.await
					.unwrap();
					assert!(
						ctx.command_logs.is_empty(),
						"must not delete cut branch for {commit}: {:?}",
						ctx.command_logs
					);
				}
			}

			// Mismatching prepared release (`backend` 1.2.0) checked out at `backend` 1.1.0 cut commit:
			// `from-ref` matches cohort `backend`, but record's cut branch is `cuts/backend-api-v1.1.0`
			// != `cuts/backend-api-v1.2.0`, so NO branch deletion may happen.
			run_test_git(root, &["checkout", &backend_cut_commit]);
			let mut version_mismatch_ctx = cli_context();
			version_mismatch_ctx.prepared_cohort = Some(backend_selector.clone());
			version_mismatch_ctx.prepared_release =
				Some(cohort_prepared_release_for("api", "1.2.0"));
			run_publish_release_step(
				root,
				&loaded_enforced,
				&[("from-ref", &backend_cut_commit)],
				false,
				&mut version_mismatch_ctx,
			)
			.await
			.unwrap();
			assert!(version_mismatch_ctx.command_logs.is_empty());

			// Mismatching prepared release (`backend` 1.1.0) on `sdk` commit without explicit `from-ref`
			// when `enforce_for_publish = { enabled = false }`: publishes prepared release, NEVER deletes any branch.
			run_test_git(root, &["checkout", &sdk_commit]);
			let mut cohort_mismatch_ctx = cli_context();
			cohort_mismatch_ctx.prepared_cohort = Some(backend_selector.clone());
			cohort_mismatch_ctx.prepared_release =
				Some(cohort_prepared_release_for("api", "1.1.0"));
			run_publish_release_step(root, &loaded_disabled, &[], false, &mut cohort_mismatch_ctx)
				.await
				.unwrap();
			assert!(cohort_mismatch_ctx.command_logs.is_empty());

			// Intentional dry-run preview from `main` (no cut record at HEAD) continues to work.
			run_test_git(root, &["checkout", "main"]);
			let mut preview_ctx = cli_context();
			preview_ctx.prepared_cohort = Some(backend_selector);
			preview_ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.2.0"));
			run_publish_release_step(root, &loaded_enforced, &[], true, &mut preview_ctx)
				.await
				.unwrap();
			assert_eq!(preview_ctx.release_requests.len(), 1);
			assert!(preview_ctx.command_logs.is_empty());
		})
		.await;

		post_api_110.assert_calls_async(7).await;
		post_api_120.assert_calls_async(1).await;
		post_default.assert_calls_async(2).await;
		any_delete.assert_calls_async(0).await;
	});
}

async fn mock_get_pr(
	server: &httpmock::MockServer,
	number: u64,
	status: u16,
	body: serde_json::Value,
) -> httpmock::Mock<'_> {
	let path = format!("/repos/acme/widgets/pulls/{number}");
	server
		.mock_async(move |when, then| {
			when.method(httpmock::Method::GET).path(&path);
			then.status(status).json_body(body);
		})
		.await
}

async fn run_prepare_step_with_inputs(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	inputs: &[(&str, &str)],
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<()> {
	let cmd = synthetic_step_command_definition("prepare-release").unwrap();
	let step_in = step_inputs(inputs);
	let state = step_state(root, loaded, &cmd, &step_in, dry_run);
	context.dry_run = dry_run;
	let mut progress = ProgressReporter::new(&cmd, dry_run, true, ProgressFormat::Auto);
	let mut timings = Vec::new();
	let mut reused = None;
	Box::pin(execute_prepare_release_step(
		&state,
		context,
		&mut progress,
		&mut timings,
		&mut reused,
		false,
	))
	.await?;
	Ok(())
}

async fn run_prepare_numbered_preflight(
	root: &Path,
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	inputs: &[(&str, &str)],
	dry_run: bool,
	context: &mut CliContext,
) -> MonochangeResult<monochange_core::cohort::CohortSelector> {
	let cmd = synthetic_step_command_definition("prepare-release").unwrap();
	let step_in = step_inputs(inputs);
	let state = step_state(root, loaded, &cmd, &step_in, dry_run);
	context.dry_run = dry_run;
	let refresh = resolve_boolean_step_input(state.step_inputs, &context.inputs, "refresh")?;
	let pull_request = resolve_step_pull_request_number(state.step_inputs, &context.inputs)?
		.expect("pull_request input required for numbered preflight helper");
	let (cohort, _) = resolve_numbered_cut_refresh(
		&state,
		context,
		pull_request,
		refresh,
		false,
		NumberedCutResolutionMode::Prepare,
	)
	.await?;
	context.active_cohort = Some(cohort.clone());
	let skipped = prepare_release_cut_preflight(
		&state,
		context,
		&cohort,
		true,
		refresh,
		None,
		Some(pull_request),
	)
	.await?;
	assert!(
		!skipped,
		"numbered cut refresh must never sticky-skip preparation"
	);
	Ok(cohort)
}

#[test]
fn numbered_cut_refresh_rejects_invalid_inputs_and_selectors() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(Box::pin(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, _m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());
		let any_http = server
			.mock_async(|when, then| {
				when.any_request();
				then.status(500).body("unexpected HTTP call");
			})
			.await;

		with_github_test_env(Box::pin(async {
			// Invalid pull request numbers fail across all three steps with zero HTTP calls.
			for bad in [
				"0",
				"-1",
				"+20",
				"abc",
				"",
				"   ",
				"9999999999999999999999999",
			] {
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", bad)],
					true,
					&mut ctx,
				))
				.await
				.expect_err("bad PR number must fail in PrepareRelease");
				assert!(err.to_string().contains("positive integer"), "{bad}: {err}");

				let mut ctx = cli_context();
				let err = Box::pin(run_commit_step(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", bad)],
					ReleaseBackend::Local,
					true,
					&mut ctx,
				))
				.await
				.expect_err("bad PR number must fail in CommitRelease");
				assert!(err.to_string().contains("positive integer"), "{bad}: {err}");

				let mut ctx = cli_context();
				let err = Box::pin(run_open_step(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", bad)],
					true,
					&mut ctx,
				))
				.await
				.expect_err("bad PR number must fail in OpenReleaseRequest");
				assert!(err.to_string().contains("positive integer"), "{bad}: {err}");
			}

			// Missing `--refresh` (or explicit `refresh = false`) fails across all three steps.
			for inputs in [
				&[("pull_request", "20")][..],
				&[("refresh", "false"), ("pull_request", "20")][..],
			] {
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root, &loaded, inputs, true, &mut ctx,
				))
				.await
				.expect_err("missing refresh must fail in PrepareRelease");
				assert!(err.to_string().contains("requires `--refresh`"), "{err}");

				let mut ctx = cli_context();
				let err = Box::pin(run_commit_step(
					root,
					&loaded,
					inputs,
					ReleaseBackend::Local,
					true,
					&mut ctx,
				))
				.await
				.expect_err("missing refresh must fail in CommitRelease");
				assert!(err.to_string().contains("requires `--refresh`"), "{err}");

				let mut ctx = cli_context();
				let err = Box::pin(run_open_step(root, &loaded, inputs, true, &mut ctx))
					.await
					.expect_err("missing refresh must fail in OpenReleaseRequest");
				assert!(err.to_string().contains("requires `--refresh`"), "{err}");
			}

			// `--banner-only` cannot be combined with `--pull-request`.
			{
				let mut ctx = cli_context();
				let err = Box::pin(run_open_step(
					root,
					&loaded,
					&[
						("refresh", "true"),
						("pull_request", "20"),
						("banner_only", "true"),
					],
					true,
					&mut ctx,
				))
				.await
				.expect_err("banner_only must be rejected");
				assert!(err.to_string().contains("--banner-only"), "{err}");
			}

			// `--cohort all`, unknown cohort, and explicit rolling cohort fail before HTTP.
			for (cohort_val, expected) in [
				("all", "--cohort all"),
				("ghost", "unknown release cohort"),
				("frontend", "strategy = \"rolling\""),
			] {
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&loaded,
					&[
						("refresh", "true"),
						("pull_request", "20"),
						("cohort", cohort_val),
					],
					true,
					&mut ctx,
				))
				.await
				.expect_err("invalid selector must fail");
				assert!(err.to_string().contains(expected), "{cohort_val}: {err}");
			}
		}))
		.await;

		any_http.assert_calls_async(0).await;
	}));
}

#[test]
fn numbered_cut_refresh_rejects_unsupported_providers_and_rolling_configs() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(Box::pin(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, _m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());
		let any_http = server
			.mock_async(|when, then| {
				when.any_request();
				then.status(500).body("unexpected HTTP call");
			})
			.await;

		with_github_test_env(Box::pin(async {
			{
				let mut disabled = loaded.clone();
				disabled
					.configuration
					.source
					.as_mut()
					.unwrap()
					.pull_requests
					.enabled = false;
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&disabled,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				))
				.await
				.expect_err("disabled PRs must fail");
				assert!(err.to_string().contains("disabled"), "{err}");
			}

			{
				let mut no_source = loaded.clone();
				no_source.configuration.source = None;
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&no_source,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				))
				.await
				.expect_err("missing source must fail");
				assert!(err.to_string().contains("[source]"), "{err}");
			}

			for provider in [
				monochange_core::SourceProvider::GitLab,
				monochange_core::SourceProvider::Gitea,
				monochange_core::SourceProvider::Forgejo,
			] {
				let mut non_github = loaded.clone();
				non_github.configuration.source.as_mut().unwrap().provider = provider;
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&non_github,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				))
				.await
				.expect_err("non-GitHub provider must fail");
				assert!(
					err.to_string().contains("requires the GitHub provider"),
					"{provider}: {err}"
				);
			}

			{
				let mut rolling_cohorts = loaded.clone();
				rolling_cohorts
					.configuration
					.source
					.as_mut()
					.unwrap()
					.pull_requests
					.strategy = monochange_core::ReleasePullRequestStrategy::Rolling;
				for c in &mut rolling_cohorts.cohorts {
					c.pull_requests.strategy =
						Some(monochange_core::ReleasePullRequestStrategy::Rolling);
				}
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&rolling_cohorts,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				))
				.await
				.expect_err("rolling-only cohort workspace must fail");
				assert!(err.to_string().contains("strategy = \"cut\""), "{err}");
			}

			{
				let mut rolling_unconfigured = loaded.clone();
				rolling_unconfigured.cohorts.clear();
				rolling_unconfigured.resolved_cohorts.clear();
				rolling_unconfigured
					.configuration
					.source
					.as_mut()
					.unwrap()
					.pull_requests
					.strategy = monochange_core::ReleasePullRequestStrategy::Rolling;
				let mut ctx = cli_context();
				let err = Box::pin(run_prepare_step_with_inputs(
					root,
					&rolling_unconfigured,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				))
				.await
				.expect_err("rolling-only unconfigured workspace must fail");
				assert!(err.to_string().contains("strategy = \"rolling\""), "{err}");
			}
		}))
		.await;

		any_http.assert_calls_async(0).await;
	}));
}

#[test]
fn numbered_cut_refresh_infers_named_implicit_default_and_mixed_strategy_owners() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		let default_pr = cohort_cut_pr_json(
			10,
			None,
			"v1.0.1",
			"release/default/v1.0.1",
			"monochange/release/v1.0.1",
			&m1,
			"cli@1.0.1",
		);
		let backend_pr = cohort_cut_pr_json(
			20,
			Some("backend"),
			"v1.0.1",
			"release/backend/v1.0.1",
			"monochange/release/backend/v1.0.1",
			&m1,
			"api@1.0.1",
		);
		let frontend_rolling =
			rolling_cohort_pr_json(30, "frontend", "monochange/release/frontend");

		let get_10 = mock_get_pr(&server, 10, 200, default_pr.clone()).await;
		let get_20 = mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
		let get_30 = mock_get_pr(&server, 30, 200, frontend_rolling.clone()).await;
		let pulls_mock = mock_cohort_pulls(
			&server,
			serde_json::json!([default_pr, backend_pr, frontend_rolling]),
		)
		.await;

		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let default = monochange_core::cohort::CohortSelector::Default;

		with_github_test_env(async {
			// 1. Named cohort inferred WITHOUT passing `--cohort` (before required cohort check).
			let mut backend_ctx = cli_context();
			let owner = run_prepare_numbered_preflight(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "20")],
				true,
				&mut backend_ctx,
			)
			.await
			.unwrap();
			assert_eq!(owner, backend);
			assert_eq!(backend_ctx.cut_context.cohort, Some(backend.clone()));
			assert_eq!(
				backend_ctx
					.cut_context
					.numbered_refresh_target
					.as_ref()
					.map(|target| target.number),
				Some(20)
			);
			assert_eq!(
				backend_ctx
					.cut_context
					.active_cut_pr
					.as_ref()
					.map(|pr| pr.number),
				Some(20)
			);
			get_20.assert_calls_async(1).await;
			pulls_mock.assert_calls_async(1).await;

			// 2. Implicit `default` cohort inferred WITHOUT passing `--cohort`.
			let mut default_ctx = cli_context();
			let owner = run_prepare_numbered_preflight(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "10")],
				true,
				&mut default_ctx,
			)
			.await
			.unwrap();
			assert_eq!(owner, default);
			assert_eq!(default_ctx.cut_context.cohort, Some(default.clone()));
			assert_eq!(
				default_ctx
					.cut_context
					.numbered_refresh_target
					.as_ref()
					.map(|target| target.number),
				Some(10)
			);
			get_10.assert_calls_async(1).await;
			pulls_mock.assert_calls_async(2).await;

			// 3. Matching explicit `--cohort backend` succeeds.
			let mut matching_ctx = cli_context();
			let owner = run_prepare_numbered_preflight(
				root,
				&loaded,
				&[
					("refresh", "true"),
					("pull_request", "20"),
					("cohort", "backend"),
				],
				true,
				&mut matching_ctx,
			)
			.await
			.unwrap();
			assert_eq!(owner, backend);
			get_20.assert_calls_async(2).await;
			pulls_mock.assert_calls_async(3).await;

			// 4. Contradictory explicit `--cohort sdk` fails closed without calling paginated list.
			let mut mismatch_ctx = cli_context();
			let err = run_prepare_step_with_inputs(
				root,
				&loaded,
				&[
					("refresh", "true"),
					("pull_request", "20"),
					("cohort", "sdk"),
				],
				true,
				&mut mismatch_ctx,
			)
			.await
			.expect_err("contradictory explicit cohort must fail");
			assert!(
				err.to_string()
					.contains("belongs to release cohort `backend`")
					&& err.to_string().contains("contradicts `--cohort sdk`"),
				"{err}"
			);
			get_20.assert_calls_async(3).await;
			pulls_mock.assert_calls_async(3).await;

			// 5. Targeting rolling PR #30 fails closed without touching paginated list.
			let mut rolling_ctx = cli_context();
			let err = run_prepare_step_with_inputs(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "30")],
				true,
				&mut rolling_ctx,
			)
			.await
			.expect_err("rolling PR must be rejected");
			assert!(
				err.to_string().contains("not an open frozen release cut"),
				"{err}"
			);
			get_30.assert_calls_async(1).await;
			pulls_mock.assert_calls_async(3).await;

			// 6. Mixed strategy where default is rolling and only named `backend` is cut.
			let mut rolling_default = loaded.clone();
			rolling_default
				.configuration
				.source
				.as_mut()
				.unwrap()
				.pull_requests
				.strategy = monochange_core::ReleasePullRequestStrategy::Rolling;
			let mut mixed_ctx = cli_context();
			let owner = run_prepare_numbered_preflight(
				root,
				&rolling_default,
				&[("refresh", "true"), ("pull_request", "20")],
				true,
				&mut mixed_ctx,
			)
			.await
			.unwrap();
			assert_eq!(owner, backend);
			// PR #10 (default cut) is rejected when default is rolling.
			let mut rejected_default_ctx = cli_context();
			let err = run_prepare_step_with_inputs(
				root,
				&rolling_default,
				&[("refresh", "true"), ("pull_request", "10")],
				true,
				&mut rejected_default_ctx,
			)
			.await
			.expect_err("default cut PR must be rejected when default is rolling");
			assert!(
				err.to_string().contains("not an open frozen release cut"),
				"{err}"
			);
		})
		.await;
	});
}

#[test]
fn numbered_cut_refresh_fails_closed_on_missing_fork_closed_wrong_number_ambiguous_and_stale_pr_in_dry_run()
 {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();

		let backend_pr = cohort_cut_pr_json(
			20,
			Some("backend"),
			"v1.0.1",
			"release/backend/v1.0.1",
			"monochange/release/backend/v1.0.1",
			&m1,
			"api@1.0.1",
		);

		// 1. Missing (404), closed, fork, wrong number, HTTP 500, and missing token — all fail closed in dry-run.
		{
			let server = httpmock::MockServer::start_async().await;
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			mock_get_pr(
				&server,
				404,
				404,
				serde_json::json!({ "message": "Not Found" }),
			)
			.await;

			let mut closed_pr = backend_pr.clone();
			closed_pr["number"] = serde_json::json!(405);
			closed_pr["state"] = serde_json::json!("closed");
			mock_get_pr(&server, 405, 200, closed_pr).await;

			let mut fork_pr = backend_pr.clone();
			fork_pr["number"] = serde_json::json!(406);
			fork_pr["head"]["repo"]["full_name"] = serde_json::json!("contributor/widgets");
			mock_get_pr(&server, 406, 200, fork_pr).await;

			let mut wrong_num = backend_pr.clone();
			wrong_num["number"] = serde_json::json!(999);
			mock_get_pr(&server, 407, 200, wrong_num).await;

			mock_get_pr(
				&server,
				500,
				500,
				serde_json::json!({ "message": "Internal Server Error" }),
			)
			.await;

			with_github_test_env(async {
				for (num, expected) in [
					("404", "was not found"),
					("405", "is not open"),
					("406", "forks are not release cuts"),
					("407", "returned pull request #999"),
					("500", "500"),
				] {
					let mut ctx = cli_context();
					let err = run_prepare_step_with_inputs(
						root,
						&loaded,
						&[("refresh", "true"), ("pull_request", num)],
						true,
						&mut ctx,
					)
					.await
					.expect_err("dry-run numbered lookup must fail closed");
					assert!(
						err.to_string().contains(expected),
						"PR #{num} expected `{expected}`, got: {err}"
					);
				}
			})
			.await;

			// Unauthorized (401) when token is missing also fails closed in dry-run!
			mock_get_pr(
				&server,
				401,
				401,
				serde_json::json!({ "message": "Requires authentication" }),
			)
			.await;
			temp_env::async_with_vars(
				[("GITHUB_TOKEN", None::<&str>), ("GH_TOKEN", None::<&str>)],
				async {
					let mut ctx = cli_context();
					let err = run_prepare_step_with_inputs(
						root,
						&loaded,
						&[("refresh", "true"), ("pull_request", "401")],
						true,
						&mut ctx,
					)
					.await
					.expect_err("auth error must fail closed in dry-run");
					assert!(
						err.to_string().contains("401")
							|| err.to_string().contains("GITHUB_TOKEN")
							|| err.to_string().contains("token"),
						"{err}"
					);
				},
			)
			.await;
		}

		// 2. Duplicate / ambiguous open cuts for the same owner detected by paginated lookup.
		{
			let server = httpmock::MockServer::start_async().await;
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			let dup_pr = cohort_cut_pr_json(
				21,
				Some("backend"),
				"v1.0.2",
				"release/backend/v1.0.2",
				"monochange/release/backend/v1.0.2",
				&m1,
				"api@1.0.2",
			);
			mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
			mock_cohort_pulls(&server, serde_json::json!([backend_pr.clone(), dup_pr])).await;

			with_github_test_env(async {
				let mut ctx = cli_context();
				let err = run_prepare_step_with_inputs(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				)
				.await
				.expect_err("duplicate open cuts must fail closed");
				assert!(
					err.to_string().contains("more than one open release cut"),
					"{err}"
				);
			})
			.await;
		}

		// 3. Stale / vanished PR between numbered GET and paginated list.
		{
			let server = httpmock::MockServer::start_async().await;
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
			mock_cohort_pulls(&server, serde_json::json!([])).await;

			with_github_test_env(async {
				let mut ctx = cli_context();
				let err = run_prepare_step_with_inputs(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				)
				.await
				.expect_err("vanished PR must fail closed");
				assert!(
					err.to_string().contains("no longer listed as the active"),
					"{err}"
				);
			})
			.await;
		}

		// 4. Stale / different PR number listed for the same owner.
		{
			let server = httpmock::MockServer::start_async().await;
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			let other_pr = cohort_cut_pr_json(
				25,
				Some("backend"),
				"v1.0.1",
				"release/backend/v1.0.1",
				"monochange/release/backend/v1.0.1",
				&m1,
				"api@1.0.1",
			);
			mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
			mock_cohort_pulls(&server, serde_json::json!([other_pr])).await;

			with_github_test_env(async {
				let mut ctx = cli_context();
				let err = run_prepare_step_with_inputs(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				)
				.await
				.expect_err("different active PR number must fail closed");
				assert!(
					err.to_string().contains(
						"returned pull request #25 instead of requested pull request #20"
					),
					"{err}"
				);
			})
			.await;
		}

		// 5. Stale / changed PR identity (head SHA changed between numbered GET and paginated list).
		{
			let server = httpmock::MockServer::start_async().await;
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			let mut changed_pr = backend_pr.clone();
			changed_pr["head"]["sha"] =
				serde_json::json!("ffffffffffffffffffffffffffffffffffffffff");
			mock_get_pr(&server, 20, 200, backend_pr).await;
			mock_cohort_pulls(&server, serde_json::json!([changed_pr])).await;

			with_github_test_env(async {
				let mut ctx = cli_context();
				let err = run_prepare_step_with_inputs(
					root,
					&loaded,
					&[("refresh", "true"), ("pull_request", "20")],
					true,
					&mut ctx,
				)
				.await
				.expect_err("mutated PR identity must fail closed");
				assert!(err.to_string().contains("changed while verifying"), "{err}");
			})
			.await;
		}
	});
}

#[test]
fn numbered_cut_refresh_preserves_scope_avoids_redundant_http_and_supersedes_only_targeted_pr() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) =
			init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
		let root = repo_dir.path();
		let loaded = load_cohort_cut_test_config(root, &server.base_url());

		let default_pr = cohort_cut_pr_json(
			10,
			None,
			"v1.0.1",
			"release/default/v1.0.1",
			"monochange/release/v1.0.1",
			&m1,
			"cli@1.0.1",
		);
		let backend_pr = cohort_cut_pr_json(
			20,
			Some("backend"),
			"v1.0.1",
			"release/backend/v1.0.1",
			"monochange/release/backend/v1.0.1",
			&m1,
			"api@1.0.1",
		);
		let sdk_pr = cohort_cut_pr_json(
			40,
			Some("sdk"),
			"v1.0.1",
			"release/sdk/v1.0.1",
			"monochange/release/sdk/v1.0.1",
			&m1,
			"sdk@1.0.1",
		);

		let get_20 = mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
		let list_open_pulls =
			mock_cohort_pulls(&server, serde_json::json!([default_pr, backend_pr, sdk_pr])).await;

		// Publish lookup for new backend cut branch `monochange/release/backend/api-v1.1.0` returns empty -> creates PR #25.
		let list_new_head = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open")
					.query_param("head", "acme:monochange/release/backend/api-v1.1.0");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;
		let create_pr_25 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/pulls")
					.body_includes("monochange/release/backend/api-v1.1.0")
					.body_includes("release/backend/api-v1.1.0");
				then.status(201).json_body(serde_json::json!({
					"number": 25,
					"node_id": "PR_test_25",
					"html_url": "https://github.com/acme/widgets/pull/25"
				}));
			})
			.await;
		let labels_25 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/issues/25/labels");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;
		let supersede_comment_20 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/issues/20/comments")
					.body_includes("#25");
				then.status(201).json_body(serde_json::json!({ "id": 1 }));
			})
			.await;
		let supersede_close_20 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::PATCH)
					.path("/repos/acme/widgets/pulls/20")
					.body_includes("\"state\":\"closed\"");
				then.status(200).json_body(serde_json::json!({
					"number": 20,
					"node_id": "PR_test_20",
					"html_url": "https://github.com/acme/widgets/pull/20"
				}));
			})
			.await;
		let sibling_touch = server
			.mock_async(|when, then| {
				when.path_matches(
					regex::Regex::new(r"^/repos/acme/widgets/(pulls|issues)/(10|40)").unwrap(),
				)
				.method(httpmock::Method::PATCH);
				then.status(500).body("sibling PR must not be touched");
			})
			.await;
		let sticky_banner_patch_20 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::PATCH)
					.path("/repos/acme/widgets/pulls/20")
					.body_includes("`/refresh-backend`");
				then.status(200).json_body(serde_json::json!({
					"number": 20,
					"node_id": "PR_test_20",
					"html_url": "https://github.com/acme/widgets/pull/20"
				}));
			})
			.await;

		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
		let sdk = monochange_core::cohort::CohortSelector::named("sdk").unwrap();

		with_github_test_env(async {
			// A. Sticky mode without `--refresh` updates PR #20 banner only.
			let mut sticky_ctx = cli_context();
			run_open_step(
				root,
				&loaded,
				&[("cohort", "backend")],
				false,
				&mut sticky_ctx,
			)
			.await
			.unwrap();
			assert!(
				sticky_ctx
					.release_request_result
					.as_deref()
					.is_some_and(|result| result.contains("#20") && result.contains("banner"))
			);
			sticky_banner_patch_20.assert_calls_async(1).await;
			let list_calls_after_sticky = list_open_pulls.calls_async().await;

			// B. Numbered refresh across Prepare -> Commit -> Open (command-level inputs, NO `--cohort`):
			// only ONE GET /pulls/20 and ONE paginated GET /pulls across the entire workflow!
			let mut ctx = cli_context();
			ctx.inputs
				.insert("refresh".to_string(), vec!["true".to_string()]);
			ctx.inputs
				.insert("pull_request".to_string(), vec!["20".to_string()]);

			let inferred = run_prepare_numbered_preflight(root, &loaded, &[], false, &mut ctx)
				.await
				.unwrap();
			assert_eq!(inferred, backend);
			assert_eq!(ctx.active_cohort, Some(backend.clone()));
			assert_eq!(
				ctx.cut_context
					.numbered_refresh_target
					.as_ref()
					.map(|target| target.number),
				Some(20)
			);
			get_20.assert_calls_async(1).await;
			list_open_pulls
				.assert_calls_async(list_calls_after_sticky + 1)
				.await;

			// Populate prepared release for `backend` with bumped version `1.1.0` (changes cut branch).
			ctx.prepared_cohort = Some(backend.clone());
			ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
			ctx.originating_command = Some("release".to_string());

			// Dry-run CommitRelease reuses cached verified #20 with ZERO additional HTTP calls.
			run_commit_step(root, &loaded, &[], ReleaseBackend::Local, true, &mut ctx)
				.await
				.unwrap();
			assert!(ctx.release_commit_report.is_some());
			get_20.assert_calls_async(1).await;
			list_open_pulls
				.assert_calls_async(list_calls_after_sticky + 1)
				.await;

			// Live OpenReleaseRequest rechecks the owner's unique open PR once (no redundant GET /pulls/20),
			// opens #25 on `monochange/release/backend/api-v1.1.0`, and supersedes ONLY #20.
			run_open_step(root, &loaded, &[], false, &mut ctx)
				.await
				.unwrap();
			assert!(
				ctx.release_request_result
					.as_deref()
					.is_some_and(|result| result.contains("#25") && result.contains("created")),
				"{:?}",
				ctx.release_request_result
			);
			get_20.assert_calls_async(1).await;
			list_open_pulls
				.assert_calls_async(list_calls_after_sticky + 2)
				.await;
			list_new_head.assert_calls_async(1).await;
			create_pr_25.assert_calls_async(1).await;
			labels_25.assert_calls_async(1).await;
			supersede_comment_20.assert_calls_async(1).await;
			supersede_close_20.assert_calls_async(1).await;
			sibling_touch.assert_calls_async(0).await;

			// C. Mismatched cached or prepared owner fail-closed checks:
			// 1) Cache hit with mismatched `prepared_cohort`.
			let mut bad_prepared = ctx.clone();
			bad_prepared.prepared_cohort = Some(sdk.clone());
			let err = run_commit_step(
				root,
				&loaded,
				&[],
				ReleaseBackend::Local,
				true,
				&mut bad_prepared,
			)
			.await
			.expect_err("mismatched prepared owner must fail closed on cache hit");
			assert!(
				err.to_string()
					.contains("does not match prepared release cohort `sdk`"),
				"{err}"
			);

			// 2) Cache hit with contradictory explicit `--cohort sdk`.
			let mut bad_explicit = ctx.clone();
			let err = run_open_step(root, &loaded, &[("cohort", "sdk")], true, &mut bad_explicit)
				.await
				.expect_err("contradictory explicit cohort must fail closed on cache hit");
			assert!(
				err.to_string().contains("contradicts `--cohort sdk`"),
				"{err}"
			);

			// 3) Inconsistent cached numbered state (missing active PR or sticky banner set).
			let mut missing_pr_cache = ctx.clone();
			missing_pr_cache.cut_context.active_cut_pr = None;
			let err = run_open_step(root, &loaded, &[], true, &mut missing_pr_cache)
				.await
				.expect_err("incomplete cache must fail closed");
			assert!(
				err.to_string().contains("missing the active pull request"),
				"{err}"
			);

			let mut stale_sticky_cache = ctx.clone();
			stale_sticky_cache.cut_context.sticky_banner_body = Some("stale".to_string());
			let err = run_open_step(root, &loaded, &[], true, &mut stale_sticky_cache)
				.await
				.expect_err("sticky banner in numbered cache must fail closed");
			assert!(err.to_string().contains("stale or inconsistent"), "{err}");

			// 4) Fresh consumer lookup against mismatched `prepared_cohort` (`sdk`).
			let mut fresh_prepared_mismatch = cli_context();
			fresh_prepared_mismatch.prepared_cohort = Some(sdk.clone());
			fresh_prepared_mismatch.prepared_release =
				Some(cohort_prepared_release_for("sdk", "1.0.1"));
			let err = run_open_step(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "20")],
				true,
				&mut fresh_prepared_mismatch,
			)
			.await
			.expect_err("fresh lookup must reject mismatched prepared owner");
			assert!(
				err.to_string()
					.contains("does not match prepared release cohort `sdk`"),
				"{err}"
			);

			// 5) Fresh consumer lookup against mismatched cached `cut_context.cohort` (`sdk`).
			let mut fresh_cached_mismatch = cli_context();
			fresh_cached_mismatch.cut_context.cohort = Some(sdk);
			let err = run_open_step(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "20")],
				true,
				&mut fresh_cached_mismatch,
			)
			.await
			.expect_err("fresh lookup must reject mismatched cached owner");
			assert!(
				err.to_string()
					.contains("does not match cached release cut cohort `sdk`"),
				"{err}"
			);

			// 6) Fresh consumer lookup against mismatched cached `active_cut_pr` number (#99 vs #20).
			let mut fresh_pr_mismatch = cli_context();
			fresh_pr_mismatch.cut_context.cohort = Some(backend.clone());
			fresh_pr_mismatch.cut_context.active_cut_pr =
				Some(monochange_core::ActiveCutPullRequest {
					number: 99,
					head_branch: "monochange/release/backend/v1.0.0".to_string(),
					base_branch: "release/backend/v1.0.0".to_string(),
					title: "old".to_string(),
					body: String::new(),
					url: "https://github.com/acme/widgets/pull/99".to_string(),
					head_sha: None,
				});
			let err = run_open_step(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "20")],
				true,
				&mut fresh_pr_mismatch,
			)
			.await
			.expect_err("fresh lookup must reject mismatched cached PR number");
			assert!(
				err.to_string().contains(
					"targets pull request #99, which does not match requested pull request #20"
				),
				"{err}"
			);

			// 7) Preflight guard fails closed if called with mismatched numbered_refresh_pr.
			let preflight_cmd = synthetic_step_command_definition("prepare-release").unwrap();
			let empty_inputs = BTreeMap::new();
			let preflight_state = step_state(root, &loaded, &preflight_cmd, &empty_inputs, true);
			let mut bad_preflight_ctx = cli_context();
			let err = prepare_release_cut_preflight(
				&preflight_state,
				&mut bad_preflight_ctx,
				&backend,
				true,
				true,
				None,
				Some(20),
			)
			.await
			.expect_err("preflight with unverified numbered_refresh_pr must fail closed");
			assert!(err.to_string().contains("missing or mismatched"), "{err}");

			// 8) Standalone consumer CommitRelease & OpenReleaseRequest with `--refresh --pull-request 20`
			//    infers `backend` from PR #20 and preserves cohort scope.
			let mut standalone_ctx = cli_context();
			standalone_ctx.cut_context.cohort = Some(backend.clone());
			standalone_ctx.cut_context.cut_base_commit =
				Some(run_test_git(root, &["rev-parse", "HEAD"]));
			standalone_ctx.prepared_cohort = Some(backend.clone());
			standalone_ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.0.1"));
			standalone_ctx.originating_command = Some("release".to_string());
			run_commit_step(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "20")],
				ReleaseBackend::Local,
				true,
				&mut standalone_ctx,
			)
			.await
			.unwrap();
			assert_eq!(
				standalone_ctx
					.cut_context
					.numbered_refresh_target
					.as_ref()
					.map(|target| target.number),
				Some(20)
			);
			assert!(standalone_ctx.release_commit_report.is_some());

			run_open_step(
				root,
				&loaded,
				&[("refresh", "true"), ("pull_request", "20")],
				true,
				&mut standalone_ctx,
			)
			.await
			.unwrap();
			assert_eq!(
				standalone_ctx
					.release_request
					.as_ref()
					.map(|linked| linked.request.head_branch.as_str()),
				Some("monochange/release/backend/api-v1.0.1")
			);
			supersede_comment_20.assert_calls_async(1).await;
			supersede_close_20.assert_calls_async(1).await;
		})
		.await;
	});
}

#[test]
fn numbered_cut_refresh_works_end_to_end_for_unconfigured_github_cut_command() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(async {
		let server = httpmock::MockServer::start_async().await;
		let (_origin_dir, repo_dir, m1, _m2) = init_cut_repo_with_origin("head");
		let root = repo_dir.path();
		let configuration = load_cut_test_config(root, &server.base_url());

		let old_pr = cohort_cut_pr_json(
			15,
			None,
			"v1.0.1",
			"release/v1.0.1",
			"monochange/release/v1.0.1",
			&m1,
			"core@1.0.1",
		);
		let get_15 = mock_get_pr(&server, 15, 200, old_pr.clone()).await;
		let list_open = mock_cohort_pulls(&server, serde_json::json!([old_pr])).await;
		let list_v2 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::GET)
					.path("/repos/acme/widgets/pulls")
					.query_param("state", "open")
					.query_param("head", "acme:monochange/release/v2.0.0");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;
		let create_16 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/pulls")
					.body_includes("monochange/release/v2.0.0")
					.body_includes("release/v2.0.0");
				then.status(201).json_body(serde_json::json!({
					"number": 16,
					"node_id": "PR_test_16",
					"html_url": "https://github.com/acme/widgets/pull/16"
				}));
			})
			.await;
		let labels_16 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/issues/16/labels");
				then.status(200).json_body(serde_json::json!([]));
			})
			.await;
		let supersede_comment_15 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::POST)
					.path("/repos/acme/widgets/issues/15/comments")
					.body_includes("#16");
				then.status(201).json_body(serde_json::json!({ "id": 1 }));
			})
			.await;
		let supersede_close_15 = server
			.mock_async(|when, then| {
				when.method(httpmock::Method::PATCH)
					.path("/repos/acme/widgets/pulls/15")
					.body_includes("\"state\":\"closed\"");
				then.status(200).json_body(serde_json::json!({
					"number": 15,
					"node_id": "PR_test_15",
					"html_url": "https://github.com/acme/widgets/pull/15"
				}));
			})
			.await;

		// Standard multi-step command WITHOUT declaring `refresh` or `pull_request` in `inputs`.
		let release_cmd = CliCommandDefinition {
			name: "release".to_string(),
			help_text: Some("Cut release".to_string()),
			inputs: Vec::new(),
			steps: vec![
				CliStepDefinition::PrepareRelease {
					name: None,
					when: None,
					always_run: false,
					allow_empty_changesets: false,
					inputs: BTreeMap::new(),
				},
				CliStepDefinition::CommitRelease {
					name: None,
					when: None,
					always_run: false,
					no_verify: true,
					update_release_json: false,
					stage_all: false,
					commit_backend: ReleaseBackend::Local,
					hosted_auth: monochange_core::HostedCommitAuth::default(),
					hosted_url: None,
					oidc_audience: None,
					inputs: BTreeMap::new(),
				},
				CliStepDefinition::OpenReleaseRequest {
					name: None,
					when: None,
					always_run: false,
					no_verify: true,
					stage_all: false,
					backend: ReleaseBackend::Local,
					hosted_auth: monochange_core::HostedCommitAuth::default(),
					hosted_url: None,
					inputs: BTreeMap::new(),
				},
			],
			dry_run: false,
		};

		with_github_test_env(async {
			let mut inputs = format_input("json");
			inputs.insert("refresh".to_string(), vec!["true".to_string()]);
			inputs.insert("pull_request".to_string(), vec!["15".to_string()]);
			let output = execute_cli_command_with_options(
				root,
				&configuration,
				&release_cmd,
				ExecuteCliCommandOptions {
					dry_run: false,
					quiet: true,
					show_diff: false,
					inputs,
					prepared_release_path: None,
					progress_format: ProgressFormat::Auto,
					progress: None,
				},
			)
			.await
			.unwrap();
			let json: serde_json::Value = serde_json::from_str(&output).unwrap();
			assert_eq!(json["manifest"]["version"], serde_json::json!("2.0.0"));
			assert_eq!(
				json["release_commit"]["status"],
				serde_json::json!("completed")
			);
			assert_eq!(
				json["release_request"]["head_branch"],
				serde_json::json!("monochange/release/v2.0.0")
			);
			assert_eq!(
				json["release_request"]["base_branch"],
				serde_json::json!("release/v2.0.0")
			);
		})
		.await;

		// Exactly ONE GET /pulls/15 across all 3 steps, plus 1 live recheck before each writing step (Commit + Open)!
		get_15.assert_calls_async(1).await;
		list_open.assert_calls_async(3).await;
		list_v2.assert_calls_async(1).await;
		create_16.assert_calls_async(1).await;
		labels_16.assert_calls_async(1).await;
		supersede_comment_15.assert_calls_async(1).await;
		supersede_close_15.assert_calls_async(1).await;
	});
}

#[test]
fn numbered_cut_refresh_rechecks_live_pr_before_writes_and_handles_own_commit_sha() {
	let _guard = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(Box::pin(async {
		let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();

		// 1. PR closed between PrepareRelease and live CommitRelease -> fails closed with zero git/hosted writes.
		{
			let server = httpmock::MockServer::start_async().await;
			let hosted_server = httpmock::MockServer::start_async().await;
			let (_origin_dir, repo_dir, m1, m2) =
				init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
			let root = repo_dir.path();
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			let backend_pr = cohort_cut_pr_json(
				20,
				Some("backend"),
				"api-v1.0.1",
				"release/backend/api-v1.0.1",
				"monochange/release/backend/api-v1.0.1",
				&m1,
				"api@1.0.1",
			);
			let get_20 = mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
			let open_mock = mock_cohort_pulls(&server, serde_json::json!([backend_pr])).await;
			let hosted_commit_mock = hosted_server
				.mock_async(|when, then| {
					when.any_request();
					then.status(500).body("hosted commit must not be called");
				})
				.await;

			with_github_test_env(Box::pin(async {
				let mut ctx = cli_context();
				ctx.inputs
					.insert("refresh".to_string(), vec!["true".to_string()]);
				ctx.inputs
					.insert("pull_request".to_string(), vec!["20".to_string()]);
				let inferred = run_prepare_numbered_preflight(root, &loaded, &[], false, &mut ctx)
					.await
					.unwrap();
				assert_eq!(inferred, backend);
				ctx.prepared_cohort = Some(backend.clone());
				ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
				ctx.originating_command = Some("release".to_string());

				// PR #20 is closed before CommitRelease runs!
				open_mock.delete_async().await;
				let closed_list = mock_cohort_pulls(&server, serde_json::json!([])).await;

				let mut hosted_ctx = ctx.clone();
				let hosted_url = hosted_server.base_url();
				let err = Box::pin(run_commit_step(
					root,
					&loaded,
					&[
						("commit_backend", "hosted"),
						("hosted_auth", "token"),
						("hosted_url", &hosted_url),
					],
					ReleaseBackend::Hosted,
					false,
					&mut hosted_ctx,
				))
				.await
				.expect_err("closed PR must fail live hosted CommitRelease");
				assert!(
					err.to_string().contains("no longer listed as the active"),
					"{err}"
				);
				assert!(hosted_ctx.release_commit_report.is_none());
				hosted_commit_mock.assert_calls_async(0).await;

				let err = Box::pin(run_commit_step(
					root,
					&loaded,
					&[],
					ReleaseBackend::Local,
					false,
					&mut ctx,
				))
				.await
				.expect_err("closed PR must fail live local CommitRelease");
				assert!(
					err.to_string().contains("no longer listed as the active"),
					"{err}"
				);
				assert!(ctx.release_commit_report.is_none());
				assert_eq!(run_test_git(root, &["rev-parse", "HEAD"]), m2);
				assert!(
					run_test_git(root, &["branch", "--list", "release/backend/*"]).is_empty(),
					"no cut branch should be created after failed recheck"
				);
				closed_list.assert_calls_async(2).await;
				get_20.assert_calls_async(1).await;
			}))
			.await;
		}

		// 2. Replaced PR, retargeted/mutated PR, or unexpected external head SHA push before live OpenReleaseRequest
		//    must fail closed with ZERO branch pushes, PR writes, or supersedes.
		for (case_name, expected_msg) in [
			(
				"replaced",
				"returned pull request #21 instead of requested pull request #20",
			),
			("retargeted", "changed while verifying"),
			("external_push", "changed while verifying"),
		] {
			let server = httpmock::MockServer::start_async().await;
			let (origin_dir, repo_dir, m1, _m2) =
				init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
			let root = repo_dir.path();
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			let backend_pr = cohort_cut_pr_json(
				20,
				Some("backend"),
				"api-v1.0.1",
				"release/backend/api-v1.0.1",
				"monochange/release/backend/api-v1.0.1",
				&m1,
				"api@1.0.1",
			);
			let get_20 = mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
			let open_mock =
				mock_cohort_pulls(&server, serde_json::json!([backend_pr.clone()])).await;
			let any_write = server
				.mock_async(|when, then| {
					when.method(httpmock::Method::POST);
					then.status(500).body("must not write on stale PR");
				})
				.await;
			let any_patch = server
				.mock_async(|when, then| {
					when.method(httpmock::Method::PATCH);
					then.status(500).body("must not patch/close on stale PR");
				})
				.await;

			with_github_test_env(Box::pin(async {
				let mut ctx = cli_context();
				ctx.inputs
					.insert("refresh".to_string(), vec!["true".to_string()]);
				ctx.inputs
					.insert("pull_request".to_string(), vec!["20".to_string()]);
				let _ = run_prepare_numbered_preflight(root, &loaded, &[], false, &mut ctx)
					.await
					.unwrap();
				ctx.prepared_cohort = Some(backend.clone());
				ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.1.0"));
				ctx.originating_command = Some("release".to_string());
				ctx.release_commit_report = Some(CommitReleaseReport {
					subject: "chore(release): prepare release".to_string(),
					body: String::new(),
					commit: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()),
					verified: Some(true),
					tracked_paths: Vec::new(),
					dry_run: false,
					status: "completed".to_string(),
				});

				open_mock.delete_async().await;
				let drifted_pr = match case_name {
					"replaced" => {
						cohort_cut_pr_json(
							21,
							Some("backend"),
							"api-v1.0.1",
							"release/backend/api-v1.0.1",
							"monochange/release/backend/api-v1.0.1",
							&m1,
							"api@1.0.1",
						)
					}
					"retargeted" => {
						cohort_cut_pr_json(
							20,
							Some("backend"),
							"api-v1.0.2",
							"release/backend/api-v1.0.2",
							"monochange/release/backend/api-v1.0.2",
							&m1,
							"api@1.0.2",
						)
					}
					_ => {
						let mut pushed = backend_pr.clone();
						pushed["head"]["sha"] =
							serde_json::json!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
						pushed
					}
				};
				let drift_mock = mock_cohort_pulls(&server, serde_json::json!([drifted_pr])).await;

				let err = Box::pin(run_open_step(root, &loaded, &[], false, &mut ctx))
					.await
					.expect_err(
						"drifted PR must fail closed before live OpenReleaseRequest writes",
					);
				assert!(
					err.to_string().contains(expected_msg),
					"{case_name}: expected `{expected_msg}`, got: {err}"
				);
				assert!(ctx.release_request_result.is_none());
				drift_mock.assert_calls_async(1).await;
				get_20.assert_calls_async(1).await;
				any_write.assert_calls_async(0).await;
				any_patch.assert_calls_async(0).await;
				assert_eq!(
					run_test_git(origin_dir.path(), &["branch", "--list", "release/*"]),
					"",
					"{case_name}: no frozen cut branch should be pushed to origin"
				);
				assert_eq!(
					run_test_git(origin_dir.path(), &["branch", "--list", "monochange/*"]),
					"",
					"{case_name}: no release head branch should be pushed to origin"
				);
			}))
			.await;
		}

		// 3. Legitimate head SHA update written by our own CommitRelease step is accepted by live OpenReleaseRequest.
		{
			let server = httpmock::MockServer::start_async().await;
			let (_origin_dir, repo_dir, m1, _m2) =
				init_cohort_cut_repo(cohort_cut_mixed_workspace_toml());
			let root = repo_dir.path();
			let loaded = load_cohort_cut_test_config(root, &server.base_url());
			let own_commit_sha = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
			let backend_pr = cohort_cut_pr_json(
				20,
				Some("backend"),
				"api-v1.0.1",
				"release/backend/api-v1.0.1",
				"monochange/release/backend/api-v1.0.1",
				&m1,
				"api@1.0.1",
			);
			let get_20 = mock_get_pr(&server, 20, 200, backend_pr.clone()).await;
			let open_mock =
				mock_cohort_pulls(&server, serde_json::json!([backend_pr.clone()])).await;

			let mut updated_by_commit = backend_pr;
			updated_by_commit["head"]["sha"] = serde_json::json!(own_commit_sha);

			let list_same_head = server
				.mock_async(|when, then| {
					when.method(httpmock::Method::GET)
						.path("/repos/acme/widgets/pulls")
						.query_param("state", "open")
						.query_param("head", "acme:monochange/release/backend/api-v1.0.1");
					then.status(200).json_body(serde_json::json!([{
						"number": 20,
						"node_id": "PR_test_20",
						"title": "chore(release): prepare release api-v1.0.1 (backend)",
						"html_url": "https://github.com/acme/widgets/pull/20",
						"head": { "ref": "monochange/release/backend/api-v1.0.1", "sha": own_commit_sha },
						"base": { "ref": "release/backend/api-v1.0.1" }
					}]));
				})
				.await;
			let update_pr_20 = server
				.mock_async(|when, then| {
					when.method(httpmock::Method::PATCH)
						.path("/repos/acme/widgets/pulls/20")
						.body_includes("api-v1.0.1");
					then.status(200).json_body(serde_json::json!({
						"number": 20,
						"node_id": "PR_test_20",
						"html_url": "https://github.com/acme/widgets/pull/20"
					}));
				})
				.await;
			let labels_20 = server
				.mock_async(|when, then| {
					when.method(httpmock::Method::POST)
						.path("/repos/acme/widgets/issues/20/labels");
					then.status(200).json_body(serde_json::json!([]));
				})
				.await;
			let supersede_20 = server
				.mock_async(|when, then| {
					when.method(httpmock::Method::POST)
						.path("/repos/acme/widgets/issues/20/comments");
					then.status(500)
						.body("same-branch refresh must not supersede");
				})
				.await;

			with_github_test_env(Box::pin(async {
				let mut ctx = cli_context();
				ctx.inputs
					.insert("refresh".to_string(), vec!["true".to_string()]);
				ctx.inputs
					.insert("pull_request".to_string(), vec!["20".to_string()]);
				let _ = run_prepare_numbered_preflight(root, &loaded, &[], false, &mut ctx)
					.await
					.unwrap();
				ctx.prepared_cohort = Some(backend.clone());
				ctx.prepared_release = Some(cohort_prepared_release_for("api", "1.0.1"));
				ctx.originating_command = Some("release".to_string());
				ctx.release_commit_report = Some(CommitReleaseReport {
					subject: "chore(release): prepare release".to_string(),
					body: String::new(),
					commit: Some(own_commit_sha.to_string()),
					verified: Some(true),
					tracked_paths: Vec::new(),
					dry_run: false,
					status: "completed".to_string(),
				});

				// GitHub now reflects our own CommitRelease SHA on PR #20.
				open_mock.delete_async().await;
				let recheck_mock =
					mock_cohort_pulls(&server, serde_json::json!([updated_by_commit])).await;

				Box::pin(run_open_step(root, &loaded, &[], false, &mut ctx))
					.await
					.unwrap();
				assert!(
					ctx.release_request_result
						.as_deref()
						.is_some_and(|result| result.contains("#20") && result.contains("updated")),
					"{:?}",
					ctx.release_request_result
				);
				assert_eq!(
					ctx.cut_context
						.numbered_refresh_target
						.as_ref()
						.and_then(|target| target.head_sha.as_deref()),
					Some(own_commit_sha)
				);
				get_20.assert_calls_async(1).await;
				recheck_mock.assert_calls_async(1).await;
				list_same_head.assert_calls_async(1).await;
				update_pr_20.assert_calls_async(1).await;
				labels_20.assert_calls_async(1).await;
				supersede_20.assert_calls_async(0).await;
			}))
			.await;
		}
	}));
}
