use monochange_classification::ClassifyOptions;
use monochange_classification::DependencyPropagation;
use monochange_classification::parse_dependency_propagation;
use monochange_classification::parse_detection_level;
use monochange_core::DetectionLevel;

use super::markdown_to_clap_help;
use super::step_command_summary;
use super::strip_inline_markdown;

#[test]
fn markdown_to_clap_help_normalizes_headings_links_and_code_blocks() {
	let help = markdown_to_clap_help(
		"# Root `monochange`\n\n## Workflow [guide](https://example.com)\n\n### Details\n\nRun `monochange --help`.\n\n```\nmonochange run release --help\n```\n",
	);

	assert_eq!(
		help,
		"Root monochange\n\nWorkflow guide\n\nDetails\n\nRun monochange --help.\n\n  monochange run release --help",
	);
}

#[test]
fn classify_options_cover_all_supported_formats_and_detection_levels() {
	for (format, expected_format) in [
		(
			"markdown",
			monochange_classification::ClassificationFormat::Markdown,
		),
		(
			"md",
			monochange_classification::ClassificationFormat::Markdown,
		),
		(
			"json",
			monochange_classification::ClassificationFormat::Json,
		),
		(
			"json-min",
			monochange_classification::ClassificationFormat::JsonMin,
		),
		(
			"text",
			monochange_classification::ClassificationFormat::Text,
		),
	] {
		let matches = crate::cli::build_command_with_cli("monochange", &[])
			.try_get_matches_from(["monochange", "change", "classify", "--format", format])
			.unwrap_or_else(|error| panic!("parse {format}: {error}"));
		let (_, change_matches) = matches.subcommand().unwrap();
		let (_, classify_matches) = change_matches.subcommand().unwrap();
		let options = crate::cli::classify_options_from_matches(classify_matches)
			.unwrap_or_else(|error| panic!("extract {format}: {error}"));
		assert_eq!(options.format, expected_format);
	}

	assert_eq!(
		parse_detection_level("basic").unwrap(),
		DetectionLevel::Basic
	);
	assert_eq!(
		parse_detection_level("semantic").unwrap(),
		DetectionLevel::Semantic
	);
	assert!(parse_detection_level("impossible").is_err());
	assert_eq!(
		parse_dependency_propagation("none").unwrap(),
		DependencyPropagation::None
	);
	assert_eq!(
		parse_dependency_propagation("public").unwrap(),
		DependencyPropagation::Public
	);
	assert!(parse_dependency_propagation("transitive").is_err());
}

#[test]
fn release_steps_and_multi_step_commands_parse_refresh_and_pull_request_consistently() {
	use std::collections::BTreeMap;

	use monochange_core::CliCommandDefinition;
	use monochange_core::CliInputDefinition;
	use monochange_core::CliInputKind;
	use monochange_core::CliStepDefinition;

	let standard_release = CliCommandDefinition {
		name: "release".to_string(),
		help_text: Some("Prepare, commit, and open a release pull request".to_string()),
		inputs: vec![CliInputDefinition {
			name: "format".to_string(),
			kind: CliInputKind::Choice,
			help_text: None,
			required: false,
			default: Some("text".to_string()),
			choices: vec!["text".to_string(), "json".to_string()],
			short: None,
		}],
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
				no_verify: false,
				update_release_json: false,
				stage_all: false,
				commit_backend: monochange_core::ReleaseBackend::default(),
				hosted_auth: monochange_core::HostedCommitAuth::default(),
				hosted_url: None,
				oidc_audience: None,
				inputs: BTreeMap::new(),
			},
			CliStepDefinition::OpenReleaseRequest {
				name: None,
				when: None,
				always_run: false,
				no_verify: false,
				stage_all: false,
				backend: monochange_core::ReleaseBackend::default(),
				hosted_auth: monochange_core::HostedCommitAuth::default(),
				hosted_url: None,
				inputs: BTreeMap::new(),
			},
		],
		dry_run: false,
	};

	let explicit_release = CliCommandDefinition {
		name: "release-explicit".to_string(),
		help_text: None,
		inputs: vec![
			CliInputDefinition {
				name: "refresh".to_string(),
				kind: CliInputKind::Boolean,
				help_text: None,
				required: false,
				default: Some("false".to_string()),
				choices: Vec::new(),
				short: None,
			},
			CliInputDefinition {
				name: "pull_request".to_string(),
				kind: CliInputKind::String,
				help_text: None,
				required: false,
				default: None,
				choices: Vec::new(),
				short: None,
			},
		],
		steps: standard_release.steps.clone(),
		dry_run: false,
	};

	let discover_only = CliCommandDefinition {
		name: "discover-only".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: vec![CliStepDefinition::Discover {
			name: None,
			when: None,
			always_run: false,
			inputs: BTreeMap::new(),
		}],
		dry_run: false,
	};

	assert!(super::command_supports_prepared_release_artifact(
		&standard_release
	));
	assert!(!super::command_supports_prepared_release_artifact(
		&discover_only
	));

	let usage = super::cli_command_usage(&standard_release);
	assert!(usage.contains("[--refresh]"), "{usage}");
	assert!(usage.contains("[--pull-request <PULL_REQUEST>]"), "{usage}");

	let explicit_usage = super::cli_command_usage(&explicit_release);
	assert_eq!(explicit_usage.matches("--refresh").count(), 1);
	assert_eq!(explicit_usage.matches("--pull-request").count(), 1);

	let cli = vec![
		standard_release.clone(),
		explicit_release.clone(),
		discover_only,
	];
	let root = crate::cli::build_command_with_cli("monochange", &cli);

	// Standard multi-step command via both `monochange run release` and `monochange release`.
	for argv in [
		vec![
			"monochange",
			"run",
			"release",
			"--refresh",
			"--pull-request",
			"42",
		],
		vec!["monochange", "release", "--refresh", "--pull-request", "42"],
	] {
		let matches = root
			.clone()
			.try_get_matches_from(argv.clone())
			.unwrap_or_else(|error| panic!("parse {argv:?}: {error}"));
		let sub_matches = match matches.subcommand() {
			Some(("run", run_matches)) => run_matches.subcommand().unwrap().1,
			Some(("release", rel_matches)) => rel_matches,
			other => panic!("unexpected subcommand for {argv:?}: {other:?}"),
		};
		let inputs = crate::cli_runtime::collect_cli_command_inputs(&standard_release, sub_matches);
		assert_eq!(inputs.get("refresh"), Some(&vec!["true".to_string()]));
		assert_eq!(inputs.get("pull_request"), Some(&vec!["42".to_string()]));
	}

	// Command that explicitly declares `refresh` and `pull_request` parses without duplicates.
	let explicit_matches = root
		.clone()
		.try_get_matches_from([
			"monochange",
			"run",
			"release-explicit",
			"--refresh",
			"--pull-request",
			"77",
		])
		.unwrap();
	let (_, run_matches) = explicit_matches.subcommand().unwrap();
	let (_, cmd_matches) = run_matches.subcommand().unwrap();
	let explicit_inputs =
		crate::cli_runtime::collect_cli_command_inputs(&explicit_release, cmd_matches);
	assert_eq!(
		explicit_inputs.get("refresh"),
		Some(&vec!["true".to_string()])
	);
	assert_eq!(
		explicit_inputs.get("pull_request"),
		Some(&vec!["77".to_string()])
	);

	// Built-in step commands and top-level release aliases accept `--refresh --pull-request`.
	for step_name in ["prepare-release", "commit-release", "open-release-request"] {
		let matches = root
			.clone()
			.try_get_matches_from([
				"monochange",
				"step",
				step_name,
				"--refresh",
				"--pull-request",
				"19",
			])
			.unwrap_or_else(|error| panic!("parse step {step_name}: {error}"));
		let (_, step_group) = matches.subcommand().unwrap();
		let (_, step_matches) = step_group.subcommand().unwrap();
		let synthetic = crate::synthetic_step_command_definition(step_name).unwrap();
		let inputs = crate::cli_runtime::collect_cli_command_inputs(&synthetic, step_matches);
		assert_eq!(inputs.get("refresh"), Some(&vec!["true".to_string()]));
		assert_eq!(inputs.get("pull_request"), Some(&vec!["19".to_string()]));
	}

	for alias_name in ["prepare", "preview"] {
		let matches = root
			.clone()
			.try_get_matches_from([
				"monochange",
				alias_name,
				"--refresh",
				"--pull-request",
				"23",
			])
			.unwrap_or_else(|error| panic!("parse alias {alias_name}: {error}"));
		let (_, alias_matches) = matches.subcommand().unwrap();
		let alias = super::top_level_step_alias(alias_name).unwrap();
		let synthetic = super::top_level_step_alias_command_definition(alias).unwrap();
		let inputs = crate::cli_runtime::collect_cli_command_inputs(&synthetic, alias_matches);
		assert_eq!(inputs.get("refresh"), Some(&vec!["true".to_string()]));
		assert_eq!(inputs.get("pull_request"), Some(&vec!["23".to_string()]));
	}

	// Non-release commands do not gain `--pull-request`.
	assert!(
		root.try_get_matches_from(["monochange", "run", "discover-only", "--pull-request", "1"])
			.is_err()
	);
}
