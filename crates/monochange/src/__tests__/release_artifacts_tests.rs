#![allow(clippy::disallowed_methods)]
use std::fs;

use monochange_core::ChangelogSettings;
use monochange_core::GroupChangelogInclude;
use monochange_core::PackageDefinition;
use monochange_core::PackageType;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseNotesSource;
use monochange_core::ProviderReleaseSettings;
use monochange_core::PublishMode;
use monochange_core::PublishRegistry;
use monochange_core::PublishSettings;
use monochange_core::PublishState;
use monochange_core::PublishTimeoutSettings;
use monochange_core::RegistryKind;
use monochange_core::ReleaseDecision;
use monochange_core::ReleaseManifest;
use monochange_core::ReleaseManifestChangelog;
use monochange_core::ReleaseManifestCompatibilityEvidence;
use monochange_core::ReleaseManifestPlan;
use monochange_core::ReleaseManifestPlanDecision;
use monochange_core::ReleaseManifestPlanGroup;
use monochange_core::ReleaseManifestTarget;
use monochange_core::ReleaseNotesSection;
use monochange_core::SourceChangeRequest;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::VersionSource;
use monochange_core::WorkspaceConfiguration;
use monochange_core::WorkspaceDefaults;
use semver::Version;
use tempfile::tempdir;

fn render_release_cli_command_json(
	format: OutputFormat,
	manifest: &ReleaseManifest,
	sections: &ReleaseCliJsonSections,
) -> MonochangeResult<String> {
	let value = render_release_cli_command_json_value_for_cohort(
		manifest,
		&monochange_core::cohort::CohortSelector::Default,
		sections,
	);

	format.render_json_value(&value, "release command output")
}

fn serialize_durable_release_record(record: &ReleaseRecord) -> MonochangeResult<String> {
	serialize_durable_cohort_release_record(&monochange_core::cohort::CohortReleaseRecord::from(
		record.clone(),
	))
}

fn write_release_record_file(
	root: &Path,
	source: Option<&SourceConfiguration>,
	manifest: &ReleaseManifest,
) -> MonochangeResult<PathBuf> {
	write_release_record_file_for_cohort(
		root,
		source,
		manifest,
		&monochange_core::cohort::CohortSelector::Default,
		&[],
		None,
	)
}

fn write_release_record_file_with_cut_base(
	root: &Path,
	source: Option<&SourceConfiguration>,
	manifest: &ReleaseManifest,
	cut_base_commit: Option<&str>,
) -> MonochangeResult<PathBuf> {
	write_release_record_file_for_cohort(
		root,
		source,
		manifest,
		&monochange_core::cohort::CohortSelector::Default,
		&[],
		cut_base_commit,
	)
}

fn validate_release_record_file(
	root: &Path,
	source: Option<&SourceConfiguration>,
	manifest: &ReleaseManifest,
	update_release_json: bool,
) -> MonochangeResult<PathBuf> {
	validate_release_record_file_for_cohort(
		root,
		source,
		manifest,
		&monochange_core::cohort::CohortSelector::Default,
		&[],
		update_release_json,
	)
}

fn release_paths_from_manifest(root: &Path, manifest: &ReleaseManifest) -> ReleasePaths {
	ReleasePaths::from_manifest_for_cohort(
		root,
		manifest,
		&monochange_core::cohort::CohortSelector::Default,
	)
}

fn minimal_manifest_with_target(id: &str, version: &str) -> ReleaseManifest {
	ReleaseManifest {
		command: "prepare-release".to_string(),
		dry_run: false,
		version: Some(version.to_string()),
		group_version: None,
		release_targets: vec![ReleaseManifestTarget {
			id: id.to_string(),
			kind: ReleaseOwnerKind::Package,
			version: version.to_string(),
			tag: true,
			release: true,
			tag_name: format!("v{version}"),
			version_format: VersionFormat::Primary,
			members: vec![],
			rendered_title: format!("Release {id} {version}"),
			rendered_changelog_title: format!("{id} {version}"),
			floating_tags: Vec::new(),
		}],
		released_packages: vec![],
		changed_files: vec![],
		changelogs: vec![],
		package_publications: vec![],
		changesets: vec![],
		deleted_changesets: vec![],
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![],
			groups: vec![],
			warnings: vec![],
			unresolved_items: vec![],
			compatibility_evidence: vec![],
		},
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	}
}

use super::*;

fn empty_configuration(root: &Path) -> WorkspaceConfiguration {
	WorkspaceConfiguration {
		root_path: root.to_path_buf(),
		defaults: WorkspaceDefaults::default(),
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

fn source_configuration(provider: SourceProvider) -> SourceConfiguration {
	SourceConfiguration {
		provider,
		owner: "acme".to_string(),
		repo: "monochange".to_string(),
		host: Some("https://example.com".to_string()),
		api_url: None,
		releases: ProviderReleaseSettings {
			generate_notes: matches!(provider, SourceProvider::GitHub),
			source: ProviderReleaseNotesSource::Monochange,
			..ProviderReleaseSettings::default()
		},
		pull_requests: ProviderMergeRequestSettings::default(),
	}
}

fn sample_manifest() -> ReleaseManifest {
	ReleaseManifest {
		command: "release".to_string(),
		dry_run: false,
		version: Some("1.2.3".to_string()),
		group_version: Some("2.0.0".to_string()),
		release_targets: vec![ReleaseManifestTarget {
			id: "sdk".to_string(),
			kind: ReleaseOwnerKind::Group,
			version: "2.0.0".to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Namespaced,
			tag_name: "sdk/v2.0.0".to_string(),
			members: vec!["pkg-a".to_string(), "pkg-b".to_string()],
			rendered_title: "Release sdk v2.0.0".to_string(),
			rendered_changelog_title: "sdk v2.0.0".to_string(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec!["pkg-a".to_string(), "pkg-b".to_string()],
		changed_files: vec![
			PathBuf::from("Cargo.toml"),
			PathBuf::from("packages/pkg-a/package.json"),
		],
		changelogs: vec![ReleaseManifestChangelog {
			owner_id: "sdk".to_string(),
			owner_kind: ReleaseOwnerKind::Group,
			output: "default".to_string(),
			stream: "default".to_string(),
			path: PathBuf::from("CHANGELOG.md"),
			format: ChangelogFormat::Monochange,
			notes: ReleaseNotesDocument {
				title: "2.0.0".to_string(),
				summary: vec!["Grouped release".to_string()],
				sections: vec![ReleaseNotesSection {
					title: "Features".to_string(),
					collapsed: false,
					entries: vec!["- Added batching".to_string()],
				}],
			},
			rendered: "## 2.0.0\n- Added batching".to_string(),
		}],
		changesets: Vec::new(),
		deleted_changesets: vec![PathBuf::from(".changeset/feature.md")],
		package_publications: Vec::new(),
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![ReleaseManifestPlanDecision {
				package: "pkg-a".to_string(),
				bump: BumpSeverity::Minor,
				trigger: "changeset".to_string(),
				planned_version: Some("1.2.3".to_string()),
				reasons: vec!["feature".to_string()],
				upstream_sources: vec!["github".to_string()],
			}],
			groups: vec![ReleaseManifestPlanGroup {
				id: "sdk".to_string(),
				planned_version: Some("2.0.0".to_string()),
				members: vec!["pkg-a".to_string(), "pkg-b".to_string()],
				bump: BumpSeverity::Minor,
			}],
			warnings: vec!["warn".to_string()],
			unresolved_items: vec!["todo".to_string()],
			compatibility_evidence: vec![ReleaseManifestCompatibilityEvidence {
				package: "pkg-a".to_string(),
				provider: "rust-semver".to_string(),
				severity: BumpSeverity::Minor,
				summary: "minor api expansion".to_string(),
				confidence: "high".to_string(),
				evidence_location: Some("src/lib.rs".to_string()),
			}],
		},
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	}
}

fn sample_package(root: &Path, config_id: &str, package_type: PackageType) -> PackageRecord {
	let manifest_path = root.join(format!("{config_id}/manifest"));
	fs::create_dir_all(
		manifest_path
			.parent()
			.unwrap_or_else(|| panic!("manifest path should have a parent")),
	)
	.unwrap_or_else(|error| panic!("create package dir: {error}"));
	fs::write(&manifest_path, "manifest\n")
		.unwrap_or_else(|error| panic!("write manifest: {error}"));

	let ecosystem = match package_type {
		PackageType::Cargo => Ecosystem::Cargo,
		PackageType::Npm => Ecosystem::Npm,
		PackageType::Deno => Ecosystem::Deno,
		PackageType::Dart => Ecosystem::Dart,
		_ => unreachable!("unsupported package type in sample_package"),
	};

	let mut package = PackageRecord::new(
		ecosystem,
		config_id,
		manifest_path,
		root.to_path_buf(),
		Some(Version::new(1, 0, 0)),
		PublishState::Public,
	);
	package
		.metadata
		.insert("config_id".to_string(), config_id.to_string());
	package
}

#[tokio::test(flavor = "multi_thread")]
async fn release_target_and_title_helpers_cover_provider_and_skip_paths() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let mut configuration = empty_configuration(root);
	let source = source_configuration(SourceProvider::Gitea);
	configuration.source = Some(source.clone());
	configuration.packages = vec![PackageDefinition {
		id: "pkg-a".to_string(),
		path: PathBuf::from("pkg-a"),
		package_type: PackageType::Cargo,
		changelog: None,
		excluded_changelog_types: Vec::new(),
		bump_propagation: None,
		empty_update_message: None,
		release_title: Some("Package {{ id }} {{ previous_version }} -> {{ version }}".to_string()),
		changelog_version_title: Some("{{ version }}".to_string()),
		versioned_files: Vec::new(),
		ignore_ecosystem_versioned_files: false,
		ignored_paths: Vec::new(),
		additional_paths: Vec::new(),
		tag: true,
		release: true,
		publish: PublishSettings::default(),
		version_format: VersionFormat::Namespaced,
		version_source: VersionSource::default(),
		initial_version: None,
		bump_ceiling: None,
		classification_enforced: None,

		floating_tags: Vec::new(),
		cli: None,
		display_version: None,
		values: BTreeMap::new(),
		prerelease: None,
	}];
	configuration.groups = vec![monochange_core::GroupDefinition {
		id: "sdk".to_string(),
		packages: vec!["pkg-a".to_string()],
		package_max_bumps: BTreeMap::new(),
		changelog: None,
		changelog_include: GroupChangelogInclude::All,
		excluded_changelog_types: Vec::new(),
		bump_propagation: None,
		empty_update_message: None,
		release_title: Some("Group {{ id }} {{ compare_url }}".to_string()),
		changelog_version_title: None,
		versioned_files: Vec::new(),
		tag: true,
		release: true,
		version_format: VersionFormat::Namespaced,
		version_source: VersionSource::default(),
		initial_version: None,
		bump_ceiling: None,
		classification_enforced: None,

		floating_tags: Vec::new(),
		prerelease: None,
	}];
	let package = sample_package(root, "pkg-a", PackageType::Cargo);
	let sorted_tags = vec![
		"sdk/v2.0.0".to_string(),
		"sdk/v1.5.0".to_string(),
		"pkg-a/v1.0.0".to_string(),
		"pkg-a/v0.9.0".to_string(),
	];
	assert_eq!(
		find_previous_tag_in(
			"pkg-a/v1.0.0",
			&sorted_tags,
			"pkg-a",
			"cargo",
			&VersionFormat::Namespaced
		),
		Some(("pkg-a/v0.9.0", Version::new(0, 9, 0)))
	);
	assert_eq!(
		matching_release_tag_version("pkg-a/v1.2.3", "pkg-a", "cargo", &VersionFormat::Namespaced),
		Some(Version::new(1, 2, 3))
	);
	assert_eq!(
		compare_url_for_provider(&source, "pkg-a/v0.9.0", "pkg-a/v1.0.0"),
		"https://example.com/acme/monochange/compare/pkg-a/v0.9.0...pkg-a/v1.0.0"
	);

	let plan = ReleasePlan {
		workspace_root: root.to_path_buf(),
		decisions: vec![
			ReleaseDecision {
				package_id: "missing".to_string(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Patch,
				planned_version: Some(Version::new(1, 0, 1)),
				group_id: None,
				reasons: Vec::new(),
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
			ReleaseDecision {
				package_id: package.id.clone(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Patch,
				planned_version: None,
				group_id: None,
				reasons: Vec::new(),
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
			ReleaseDecision {
				package_id: package.id.clone(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Minor,
				planned_version: Some(Version::new(1, 0, 0)),
				group_id: None,
				reasons: vec!["feature".to_string()],
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
		],
		groups: vec![monochange_core::PlannedVersionGroup {
			group_id: "sdk".to_string(),
			display_name: "SDK".to_string(),
			members: vec![package.id.clone()],
			mismatch_detected: false,
			planned_version: Some(Version::new(2, 0, 0)),
			recommended_bump: BumpSeverity::Minor,
		}],
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	};

	let packages = vec![package];
	let changeset_paths = vec![PathBuf::from(".changeset/feature.md")];
	let targets = build_release_targets(&configuration, &packages, &plan, &changeset_paths).await;
	assert_eq!(targets.len(), 2);
	assert!(
		targets
			.iter()
			.any(|target| target.id == "sdk" && !target.rendered_title.is_empty())
	);
	assert!(
		targets
			.iter()
			.all(|target| !target.rendered_changelog_title.is_empty())
	);

	let mut ungrouped_configuration = configuration.clone();
	ungrouped_configuration.groups.clear();
	let ungrouped_targets =
		build_release_targets(&ungrouped_configuration, &packages, &plan, &changeset_paths).await;
	assert!(ungrouped_targets.iter().any(|target| {
		target.id == "pkg-a"
			&& target.kind == ReleaseOwnerKind::Package
			&& target.members == ["pkg-a".to_string()]
	}));

	let mut missing_config_package = sample_package(root, "pkg-ghost", PackageType::Cargo);
	missing_config_package
		.metadata
		.insert("config_id".to_string(), "ghost".to_string());
	let mut missing_config_plan = plan.clone();
	missing_config_plan.groups.clear();
	missing_config_plan.decisions = vec![ReleaseDecision {
		package_id: missing_config_package.id.clone(),
		trigger_type: "changeset".to_string(),
		recommended_bump: BumpSeverity::Patch,
		planned_version: Some(Version::new(1, 0, 0)),
		group_id: None,
		reasons: Vec::new(),
		upstream_sources: Vec::new(),
		warnings: Vec::new(),
	}];
	let missing_config_packages = vec![missing_config_package];
	let missing_config_targets = build_release_targets(
		&configuration,
		&missing_config_packages,
		&missing_config_plan,
		&changeset_paths,
	)
	.await;
	assert!(missing_config_targets.is_empty());

	assert_eq!(
		effective_title_template(Some("specific"), Some("default"), "builtin"),
		"specific"
	);
	assert_eq!(
		effective_title_template(None, Some("default"), "builtin"),
		"default"
	);
	assert_eq!(
		default_release_title_for_format(&VersionFormat::Primary),
		DEFAULT_RELEASE_TITLE_PRIMARY
	);
	assert_eq!(
		default_changelog_version_title_for_format(&VersionFormat::Namespaced),
		DEFAULT_CHANGELOG_VERSION_TITLE_NAMESPACED
	);
	assert!(
		build_cargo_manifest_updates(
			&[],
			&ReleasePlan {
				workspace_root: root.to_path_buf(),
				decisions: Vec::new(),
				groups: Vec::new(),
				warnings: Vec::new(),
				unresolved_items: Vec::new(),
				compatibility_evidence: Vec::new(),
			}
		)
		.unwrap_or_else(|error| panic!("build empty cargo manifest updates: {error}"))
		.is_empty()
	);

	assert!(
		!resolve_release_datetime()
			.format("%Y-%m-%d")
			.to_string()
			.is_empty()
	);
}

#[test]
fn resolve_release_datetime_falls_back_for_invalid_environment_values() {
	temp_env::with_var("MONOCHANGE_RELEASE_DATE", Some("not-a-date"), || {
		assert!(
			!resolve_release_datetime()
				.format("%Y-%m-%d")
				.to_string()
				.is_empty()
		);
	});
}

#[test]
fn build_package_publication_targets_filters_disabled_and_preserves_publish_metadata() {
	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let mut configuration = empty_configuration(root);
	configuration.packages = vec![
		PackageDefinition {
			id: "core".to_string(),
			path: PathBuf::from("core"),
			package_type: PackageType::Cargo,
			changelog: None,
			excluded_changelog_types: Vec::new(),
			bump_propagation: None,
			empty_update_message: None,
			release_title: None,
			changelog_version_title: None,
			versioned_files: Vec::new(),
			ignore_ecosystem_versioned_files: false,
			ignored_paths: Vec::new(),
			additional_paths: Vec::new(),
			tag: true,
			release: true,
			publish: PublishSettings {
				registry: Some(PublishRegistry::Builtin(RegistryKind::CratesIo)),
				timeout: PublishTimeoutSettings {
					timeout_seconds: 90,
					retries: 3,
				},
				..PublishSettings::default()
			},
			version_format: VersionFormat::Primary,
			version_source: VersionSource::default(),
			initial_version: None,
			bump_ceiling: None,
			classification_enforced: None,

			floating_tags: Vec::new(),
			cli: None,
			display_version: None,
			values: BTreeMap::new(),
			prerelease: None,
		},
		PackageDefinition {
			id: "web".to_string(),
			path: PathBuf::from("web"),
			package_type: PackageType::Npm,
			changelog: None,
			excluded_changelog_types: Vec::new(),
			bump_propagation: None,
			empty_update_message: None,
			release_title: None,
			changelog_version_title: None,
			versioned_files: Vec::new(),
			ignore_ecosystem_versioned_files: false,
			ignored_paths: Vec::new(),
			additional_paths: Vec::new(),
			tag: true,
			release: true,
			publish: PublishSettings {
				mode: PublishMode::External,
				registry: Some(PublishRegistry::Builtin(RegistryKind::Npm)),
				..PublishSettings::default()
			},
			version_format: VersionFormat::Primary,
			version_source: VersionSource::default(),
			initial_version: None,
			bump_ceiling: None,
			classification_enforced: None,

			floating_tags: Vec::new(),
			cli: None,
			display_version: None,
			values: BTreeMap::new(),
			prerelease: None,
		},
		PackageDefinition {
			id: "disabled".to_string(),
			path: PathBuf::from("disabled"),
			package_type: PackageType::Cargo,
			changelog: None,
			excluded_changelog_types: Vec::new(),
			bump_propagation: None,
			empty_update_message: None,
			release_title: None,
			changelog_version_title: None,
			versioned_files: Vec::new(),
			ignore_ecosystem_versioned_files: false,
			ignored_paths: Vec::new(),
			additional_paths: Vec::new(),
			tag: true,
			release: true,
			publish: PublishSettings {
				enabled: false,
				registry: Some(PublishRegistry::Builtin(RegistryKind::CratesIo)),
				..PublishSettings::default()
			},
			version_format: VersionFormat::Primary,
			version_source: VersionSource::default(),
			initial_version: None,
			bump_ceiling: None,
			classification_enforced: None,

			floating_tags: Vec::new(),
			cli: None,
			display_version: None,
			values: BTreeMap::new(),
			prerelease: None,
		},
		PackageDefinition {
			id: "private".to_string(),
			path: PathBuf::from("private"),
			package_type: PackageType::Cargo,
			changelog: None,
			excluded_changelog_types: Vec::new(),
			bump_propagation: None,
			empty_update_message: None,
			release_title: None,
			changelog_version_title: None,
			versioned_files: Vec::new(),
			ignore_ecosystem_versioned_files: false,
			ignored_paths: Vec::new(),
			additional_paths: Vec::new(),
			tag: true,
			release: true,
			publish: PublishSettings {
				registry: Some(PublishRegistry::Builtin(RegistryKind::CratesIo)),
				..PublishSettings::default()
			},
			version_format: VersionFormat::Primary,
			version_source: VersionSource::default(),
			initial_version: None,
			bump_ceiling: None,
			classification_enforced: None,

			floating_tags: Vec::new(),
			cli: None,
			display_version: None,
			values: BTreeMap::new(),
			prerelease: None,
		},
	];

	let mut private_package = sample_package(root, "private", PackageType::Cargo);
	private_package.publish_state = PublishState::Private;
	let packages = vec![
		sample_package(root, "core", PackageType::Cargo),
		sample_package(root, "web", PackageType::Npm),
		sample_package(root, "disabled", PackageType::Cargo),
		private_package,
	];
	let plan = ReleasePlan {
		workspace_root: root.to_path_buf(),
		decisions: vec![
			ReleaseDecision {
				package_id: "cargo:core/manifest".to_string(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Minor,
				planned_version: Some(Version::new(1, 2, 0)),
				group_id: None,
				reasons: vec!["feature".to_string()],
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
			ReleaseDecision {
				package_id: "npm:web/manifest".to_string(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Patch,
				planned_version: Some(Version::new(2, 0, 1)),
				group_id: None,
				reasons: vec!["fix".to_string()],
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
			ReleaseDecision {
				package_id: "cargo:disabled/manifest".to_string(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Patch,
				planned_version: Some(Version::new(1, 0, 1)),
				group_id: None,
				reasons: vec!["fix".to_string()],
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
			ReleaseDecision {
				package_id: "cargo:private/manifest".to_string(),
				trigger_type: "changeset".to_string(),
				recommended_bump: BumpSeverity::Patch,
				planned_version: Some(Version::new(1, 0, 1)),
				group_id: None,
				reasons: vec!["fix".to_string()],
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
			ReleaseDecision {
				package_id: "cargo:core/manifest".to_string(),
				trigger_type: "metadata".to_string(),
				recommended_bump: BumpSeverity::None,
				planned_version: Some(Version::new(9, 9, 9)),
				group_id: None,
				reasons: Vec::new(),
				upstream_sources: Vec::new(),
				warnings: Vec::new(),
			},
		],
		groups: Vec::new(),
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	};

	let targets = build_package_publication_targets(&configuration, &packages, &plan);
	assert_eq!(
		targets,
		vec![
			PackagePublicationTarget {
				package: "core".to_string(),
				ecosystem: Ecosystem::Cargo,
				registry: Some(PublishRegistry::Builtin(RegistryKind::CratesIo)),
				version: "1.2.0".to_string(),
				mode: PublishMode::Builtin,
				flow: monochange_core::PublishFlow::Direct,
				trusted_publishing: monochange_core::TrustedPublishingSettings::default(),
				attestations: monochange_core::PublishAttestationSettings::default(),
				timeout: PublishTimeoutSettings {
					timeout_seconds: 90,
					retries: 3,
				},
				fail_on_duplicate: false,
			},
			PackagePublicationTarget {
				package: "web".to_string(),
				ecosystem: Ecosystem::Npm,
				registry: Some(PublishRegistry::Builtin(RegistryKind::Npm)),
				version: "2.0.1".to_string(),
				mode: PublishMode::External,
				flow: monochange_core::PublishFlow::Direct,
				trusted_publishing: monochange_core::TrustedPublishingSettings::default(),
				attestations: monochange_core::PublishAttestationSettings::default(),
				timeout: PublishTimeoutSettings::default(),
				fail_on_duplicate: false,
			},
		]
	);
}

#[test]
fn build_release_manifest_copies_package_publications_from_prepared_release() {
	let cli_command = CliCommandDefinition {
		name: "release".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: Vec::new(),
		dry_run: false,
	};
	let prepared_release = PreparedRelease {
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
		released_packages: vec!["core".to_string()],
		version: Some("1.2.3".to_string()),
		group_version: None,
		release_targets: Vec::new(),
		changed_files: Vec::new(),
		changelogs: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		package_publications: vec![PackagePublicationTarget {
			package: "core".to_string(),
			ecosystem: Ecosystem::Cargo,
			registry: Some(PublishRegistry::Builtin(RegistryKind::CratesIo)),
			version: "1.2.3".to_string(),
			mode: PublishMode::Builtin,
			flow: monochange_core::PublishFlow::Direct,
			trusted_publishing: monochange_core::TrustedPublishingSettings::default(),
			attestations: monochange_core::PublishAttestationSettings::default(),
			timeout: PublishTimeoutSettings::default(),
			fail_on_duplicate: false,
		}],
		dry_run: false,
		versioning: crate::versioning_state::ResolvedReleaseValues::default(),
	};

	let manifest = build_release_manifest(&cli_command, &prepared_release, None);
	assert_eq!(
		manifest.package_publications,
		prepared_release.package_publications
	);
}

#[test]
fn render_release_cli_command_json_includes_publish_rate_limits_when_present() {
	let manifest = sample_manifest();
	let file_diffs = vec![PreparedFileDiff {
		path: PathBuf::from("Cargo.toml"),
		diff: "-old\n+new".to_string(),
		display_diff: "--- a/Cargo.toml\n+++ b/Cargo.toml\n-old\n+new".to_string(),
	}];
	let json = render_release_cli_command_json(
		OutputFormat::Json,
		&manifest,
		&ReleaseCliJsonSections {
			releases: &[],
			release_request: None,
			issue_comments: &[],
			release_commit: None,
			package_publish: None,
			publish_rate_limits: Some(&monochange_core::PublishRateLimitReport {
				dry_run: true,
				windows: vec![monochange_core::RegistryRateLimitWindowPlan {
					registry: RegistryKind::Npm,
					operation: monochange_core::RateLimitOperation::Publish,
					limit: None,
					window_seconds: None,
					pending: 1,
					batches_required: 1,
					fits_single_window: true,
					confidence: monochange_core::RateLimitConfidence::Low,
					notes: "npm soft limit".to_string(),
					evidence: Vec::new(),
				}],
				batches: vec![monochange_core::PublishRateLimitBatch {
					registry: RegistryKind::Npm,
					operation: monochange_core::RateLimitOperation::Publish,
					batch_index: 1,
					total_batches: 1,
					packages: vec!["pkg".to_string()],
					recommended_wait_seconds: None,
				}],
				warnings: Vec::new(),
			}),
			file_diffs: &file_diffs,
			commands: &[],
		},
	)
	.unwrap_or_else(|error| panic!("release cli json: {error}"));
	assert!(json.contains("publish_rate_limits"));
	assert!(!json.contains("\"commands\""));
}

#[test]
fn render_release_cli_command_json_includes_command_step_results() {
	let manifest = sample_manifest();
	let commands = [crate::CommandStepResult {
		step: "format release files".to_string(),
		id: Some("format".to_string()),
		command: "dprint fmt".to_string(),
		status: "succeeded",
		exit_code: Some(0),
		stdout: "Formatted 3 files.".to_string(),
		stderr: String::new(),
	}];
	let json = render_release_cli_command_json(
		OutputFormat::Json,
		&manifest,
		&ReleaseCliJsonSections {
			releases: &[],
			release_request: None,
			issue_comments: &[],
			release_commit: None,
			package_publish: None,
			publish_rate_limits: None,
			file_diffs: &[],
			commands: &commands,
		},
	)
	.unwrap_or_else(|error| panic!("release cli json: {error}"));
	let value: serde_json::Value =
		serde_json::from_str(&json).unwrap_or_else(|error| panic!("parse json: {error}"));
	assert_eq!(value["commands"][0]["command"], "dprint fmt");
	assert_eq!(value["commands"][0]["exit_code"], 0);
	// Without other sections, the manifest keeps its top-level shape.
	assert!(value.get("manifest").is_none());

	assert_eq!(value["command"], json!(manifest.command));

	let file_diffs = vec![PreparedFileDiff {
		path: PathBuf::from("Cargo.toml"),
		diff: "-old\n+new".to_string(),
		display_diff: "-old\n+new".to_string(),
	}];
	let wrapped = render_release_cli_command_json(
		OutputFormat::Json,
		&manifest,
		&ReleaseCliJsonSections {
			releases: &[],
			release_request: None,
			issue_comments: &[],
			release_commit: None,
			package_publish: None,
			publish_rate_limits: None,
			file_diffs: &file_diffs,
			commands: &commands,
		},
	)
	.unwrap_or_else(|error| panic!("wrapped release cli json: {error}"));
	let wrapped: serde_json::Value =
		serde_json::from_str(&wrapped).unwrap_or_else(|error| panic!("parse json: {error}"));
	assert!(wrapped.get("manifest").is_some());
	assert_eq!(wrapped["commands"][0]["step"], "format release files");
}

#[tokio::test(flavor = "multi_thread")]
async fn release_manifest_and_source_helpers_cover_provider_specific_paths() {
	let manifest = sample_manifest();
	let source = source_configuration(SourceProvider::GitLab);
	let record = build_release_record(Some(&source), &manifest);
	assert_eq!(record.kind, monochange_core::RELEASE_RECORD_KIND);
	assert!(record.created_at.ends_with('Z'));
	assert_eq!(
		record
			.provider
			.as_ref()
			.map(|provider| provider.repo.as_str()),
		Some("monochange")
	);
	assert_eq!(
		record.updated_changelogs,
		vec![PathBuf::from("CHANGELOG.md")]
	);
	assert_eq!(record.release_targets[0].tag_name, "sdk/v2.0.0");

	let release_request = build_source_release_requests(&source, &manifest);
	assert_eq!(release_request.len(), 1);
	assert_eq!(release_request[0].provider, SourceProvider::GitLab);

	let change_request = build_source_change_request(&source, &manifest);
	assert_eq!(change_request.provider, SourceProvider::GitLab);
	assert!(
		change_request
			.commit_message
			.body
			.as_deref()
			.is_some_and(|body| body.contains("Prepare release."))
	);

	let gitea = source_configuration(SourceProvider::Gitea);
	let gitea_change_request = build_source_change_request(&gitea, &manifest);
	assert_eq!(gitea_change_request.provider, SourceProvider::Gitea);
	assert!(tag_url_for_provider(&gitea, "sdk/v2.0.0").contains("/releases/tag/"));

	let github = source_configuration(SourceProvider::GitHub);

	match publish_source_release_requests(&github, &[], None).await {
		Ok(outcomes) => assert!(outcomes.is_empty()),
		Err(error) => assert!(!error.to_string().is_empty()),
	}

	match publish_source_release_requests(&source, &[], None).await {
		Ok(outcomes) => assert!(outcomes.is_empty()),
		Err(error) => assert!(!error.to_string().is_empty()),
	}

	match publish_source_release_requests(&gitea, &[], None).await {
		Ok(outcomes) => assert!(outcomes.is_empty()),
		Err(error) => assert!(!error.to_string().is_empty()),
	}

	let tempdir = tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	match publish_source_change_request(
		&source,
		tempdir.path(),
		&build_source_change_request(&source, &manifest),
		&manifest.changed_files,
		false,
		false,
	)
	.await
	{
		Ok(outcome) => assert_eq!(outcome.provider, SourceProvider::GitLab),
		Err(error) => assert!(!error.to_string().is_empty()),
	}

	match publish_source_change_request(
		&github,
		tempdir.path(),
		&build_source_change_request(&github, &manifest),
		&manifest.changed_files,
		false,
		false,
	)
	.await
	{
		Ok(outcome) => assert_eq!(outcome.provider, SourceProvider::GitHub),
		Err(error) => assert!(!error.to_string().is_empty()),
	}

	let publish_error = publish_source_change_request(
		&gitea,
		tempdir.path(),
		&SourceChangeRequest {
			provider: SourceProvider::Gitea,
			repository: "acme/monochange".to_string(),
			owner: "acme".to_string(),
			repo: "monochange".to_string(),
			base_branch: "main".to_string(),
			head_branch: "release/v2.0.0".to_string(),
			title: "chore: prepare release".to_string(),
			body: "release body".to_string(),
			labels: vec!["release".to_string()],
			auto_merge: false,
			commit_message: build_release_commit_message(Some(&gitea), &manifest),
			body_truncation: None,
		},
		&manifest.changed_files,
		false,
		false,
	)
	.await
	.err()
	.unwrap_or_else(|| {
		panic!("expected publishing a gitea change request outside a git repo to fail")
	});
	assert!(
		publish_error.to_string().contains("git") || publish_error.to_string().contains("failed")
	);
}

#[test]
fn release_paths_from_manifest_computes_hash_relative_and_absolute() {
	let root = PathBuf::from("/tmp/fake-root");
	let manifest = ReleaseManifest {
		command: "release".to_string(),
		dry_run: false,
		version: None,
		group_version: None,
		release_targets: vec![ReleaseManifestTarget {
			id: "sdk".to_string(),
			kind: ReleaseOwnerKind::Group,
			version: "1.0.0".to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Primary,
			tag_name: "v1.0.0".to_string(),
			members: vec![],
			rendered_title: "1.0.0".to_string(),
			rendered_changelog_title: "[1.0.0]".to_string(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec![],
		changed_files: vec![],
		changelogs: vec![],
		package_publications: vec![],
		changesets: vec![],
		deleted_changesets: vec![],
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![],
			groups: vec![],
			warnings: vec![],
			unresolved_items: vec![],
			compatibility_evidence: vec![],
		},
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	};
	let paths = release_paths_from_manifest(&root, &manifest);
	assert!(!paths.hash.is_empty());
	assert_eq!(
		paths.relative,
		PathBuf::from(".monochange/releases")
			.join(&paths.hash)
			.join("release.json")
	);
	assert_eq!(paths.absolute, root.join(&paths.relative));
}

#[test]
fn release_paths_from_record_produces_same_hash_as_from_manifest() {
	let root = PathBuf::from("/tmp/fake-root");
	let manifest = ReleaseManifest {
		command: "release".to_string(),
		dry_run: false,
		version: None,
		group_version: None,
		release_targets: vec![ReleaseManifestTarget {
			id: "sdk".to_string(),
			kind: ReleaseOwnerKind::Group,
			version: "1.0.0".to_string(),
			tag: true,
			release: true,
			version_format: VersionFormat::Primary,
			tag_name: "v1.0.0".to_string(),
			members: vec![],
			rendered_title: "1.0.0".to_string(),
			rendered_changelog_title: "[1.0.0]".to_string(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec![],
		changed_files: vec![],
		changelogs: vec![],
		package_publications: vec![],
		changesets: vec![],
		deleted_changesets: vec![],
		plan: ReleaseManifestPlan {
			workspace_root: PathBuf::from("."),
			decisions: vec![],
			groups: vec![],
			warnings: vec![],
			unresolved_items: vec![],
			compatibility_evidence: vec![],
		},
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		labels: BTreeMap::new(),
		values: BTreeMap::new(),
	};
	let from_manifest = release_paths_from_manifest(&root, &manifest);
	let record = build_release_record(None, &manifest);
	let from_record = ReleasePaths::from_record(&root, &record);
	assert_eq!(from_manifest.hash, from_record.hash);
	assert_eq!(from_manifest.relative, from_record.relative);
	assert_eq!(from_manifest.absolute, from_record.absolute);
}

#[test]
fn dedup_index_roundtrip() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let default_cohort = monochange_core::cohort::CohortSelector::Default;
	let index = load_dedup_index_for_cohort(root, &default_cohort);
	assert!(index.is_empty());

	let mut set = std::collections::HashSet::new();
	set.insert("abc123".to_string());
	set.insert("def456".to_string());
	save_dedup_index_for_cohort(root, &default_cohort, &set).unwrap();
	let content = fs::read_to_string(dedup_index_path(root, &default_cohort)).unwrap();
	assert_eq!(content, "{\"hash\":\"abc123\"}\n{\"hash\":\"def456\"}");

	let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
	assert_eq!(
		dedup_index_path(root, &backend),
		root.join(".monochange/local/release-index.backend.jsonl")
	);

	let loaded = load_dedup_index_for_cohort(root, &default_cohort);
	assert_eq!(loaded.len(), 2);
	assert!(loaded.contains("abc123"));
	assert!(loaded.contains("def456"));
}

#[test]
fn add_and_remove_from_dedup_index() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let default_cohort = monochange_core::cohort::CohortSelector::Default;
	add_to_dedup_index_for_cohort(root, &default_cohort, "hash_a").unwrap();
	add_to_dedup_index_for_cohort(root, &default_cohort, "hash_b").unwrap();
	let index = load_dedup_index_for_cohort(root, &default_cohort);
	assert_eq!(index.len(), 2);

	remove_from_dedup_index_for_cohort(root, &default_cohort, "hash_a").unwrap();
	let index = load_dedup_index_for_cohort(root, &default_cohort);
	assert_eq!(index.len(), 1);
	assert!(index.contains("hash_b"));
}

#[test]
fn deduplicate_uses_persistent_index_to_skip_scan() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let stale_dir = root.join(".monochange/releases/stale");
	fs::create_dir_all(&stale_dir).unwrap();
	let stale_record = r#"{
		"schema_version": 1,
		"kind": "monochange.releaseRecord",
		"created_at": "2026-01-01T00:00:00Z",
		"command": "prepare-release",
		"version": "1.0.0",
		"release_targets": [
			{"id":"pkg-a","kind":"Package","version":"1.0.0","tag":true,"release":true,"tag_name":"v1.0.0","version_format":"primary","members":[],"rendered_title":"Release pkg-a 1.0.0","rendered_changelog_title":"pkg-a 1.0.0"}
		]
	}"#;
	fs::write(stale_dir.join("release.json"), stale_record).unwrap();

	let default_cohort = monochange_core::cohort::CohortSelector::Default;
	let manifest = minimal_manifest_with_target("pkg-b", "2.0.0");
	let paths = release_paths_from_manifest(root, &manifest);
	add_to_dedup_index_for_cohort(root, &default_cohort, &paths.hash).unwrap();
	let target = ReleaseRecordTarget {
		id: "pkg-b".to_string(),
		kind: ReleaseOwnerKind::Package,
		version: "2.0.0".to_string(),
		version_format: VersionFormat::Primary,
		tag: true,
		release: true,
		tag_name: "v2.0.0".to_string(),
		rendered_title: String::new(),
		rendered_changelog_title: String::new(),
		members: vec![],
		floating_tags: Vec::new(),
	};
	let result = deduplicate_overlapping_release_records_for_cohort(
		root,
		&[target],
		root.join(".monochange/releases").as_path(),
		&default_cohort,
	);
	assert!(result.is_ok());
	assert!(stale_dir.is_dir());
}

#[test]
fn deduplicate_skips_current_record_dir_during_overlap_scan() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();
	let current_record_dir = root.join(".monochange/releases/current");
	fs::create_dir_all(&current_record_dir).unwrap();

	let target = ReleaseRecordTarget {
		id: "pkg-current".to_string(),
		kind: ReleaseOwnerKind::Package,
		version: "1.2.3".to_string(),
		version_format: VersionFormat::Primary,
		tag: true,
		release: true,
		tag_name: "v1.2.3".to_string(),
		rendered_title: String::new(),
		rendered_changelog_title: String::new(),
		members: vec![],
		floating_tags: Vec::new(),
	};

	let result = deduplicate_overlapping_release_records_for_cohort(
		root,
		&[target],
		&current_record_dir,
		&monochange_core::cohort::CohortSelector::Default,
	);

	assert!(result.is_ok());
	assert!(current_record_dir.is_dir());
}

#[test]
fn validate_release_record_file_preserves_unchanged_content() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();
	assert!(path.is_file());

	let first_content = fs::read_to_string(&path).unwrap();
	let validated = validate_release_record_file(root, None, &manifest, false).unwrap();
	assert_eq!(validated, path);

	let second_content = fs::read_to_string(&path).unwrap();
	assert_eq!(first_content, second_content);
}

#[rstest::rstest]
#[case("/release_targets/0/tag_name")]
#[case("/release_targets/0/tag")]
#[case("/release_targets/0/release")]
#[case("/release_targets/0/floating_tags")]
#[case("/release_targets/0/members")]
#[case("/release_targets/0/rendered_title")]
#[case("/release_targets/0/rendered_changelog_title")]
#[case("/package_publications")]
#[case("/provider")]
#[case("/updated_changelogs")]
#[case("/changelogs")]
#[case("/changed_files")]
#[case("/released_packages")]
#[case("/values")]
#[case("/labels")]
#[case("/created_at")]
fn release_record_security_rejects_tampering_beyond_target_identity(#[case] pointer: &str) {
	let fixture = monochange_test_helpers::fixture_path!("release-record-integrity");
	let mutations: serde_json::Value =
		serde_json::from_str(&fs::read_to_string(fixture.join("mutations.json")).unwrap()).unwrap();
	let mut record: serde_json::Value =
		serde_json::from_str(&fs::read_to_string(fixture.join("release.json")).unwrap()).unwrap();
	let replacement = mutations[pointer].clone();

	if let Some(field) = record.pointer_mut(pointer) {
		*field = replacement;
	} else {
		let (parent, field) = pointer.rsplit_once('/').unwrap();
		record.pointer_mut(parent).unwrap()[field] = replacement;
	}

	let tmp = tempdir().unwrap();
	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = release_paths_from_manifest(tmp.path(), &manifest).absolute;
	fs::create_dir_all(path.parent().unwrap()).unwrap();
	let tampered = serde_json::to_string(&record).unwrap();
	fs::write(&path, &tampered).unwrap();

	// Preparation preserves pre-existing records; commit must check every field.
	write_release_record_file(tmp.path(), None, &manifest).unwrap();
	assert!(validate_release_record_file(tmp.path(), None, &manifest, false).is_err());
	assert_eq!(fs::read_to_string(&path).unwrap(), tampered);

	validate_release_record_file(tmp.path(), None, &manifest, true).unwrap();
	validate_release_record_file(tmp.path(), None, &manifest, false).unwrap();
}

#[test]
fn validate_release_record_file_accepts_reordered_keys_and_preserves_preparation_time() {
	let tmp = tempdir().unwrap();
	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = release_paths_from_manifest(tmp.path(), &manifest).absolute;
	fs::create_dir_all(path.parent().unwrap()).unwrap();
	fs::copy(
		monochange_test_helpers::fixture_path!("release-record-integrity/release.json"),
		&path,
	)
	.unwrap();
	let original = fs::read_to_string(&path).unwrap();

	assert_eq!(
		validate_release_record_file(tmp.path(), None, &manifest, false).unwrap(),
		path
	);
	assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[rstest::rstest]
#[case::unchanged(false, false)]
#[case::protect(true, false)]
#[case::repair(true, true)]
fn commit_preparation_validates_the_cached_producer_without_changing_runtime_identity(
	#[case] tamper: bool,
	#[case] repair: bool,
) {
	let tmp = tempdir().unwrap();
	let root = tmp.path();
	let mut original = minimal_manifest_with_target("pkg-a", "1.0.0");
	original.command = "nightly-publish".to_string();
	let path = write_release_record_file(root, None, &original).unwrap();
	let mut consumer = original.clone();
	consumer.command = "release-pr".to_string();
	let mut context = crate::tests::cli_context_for_tests();
	context.root = root.to_path_buf();
	context.originating_command = Some(original.command.clone());
	if tamper {
		let mut record: serde_json::Value =
			serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
		record["command"] = serde_json::Value::String(consumer.command.clone());
		fs::write(&path, serde_json::to_string_pretty(&record).unwrap()).unwrap();
	}
	let before = fs::read_to_string(&path).unwrap();

	let result = prepare_release_commit_for_cohort(
		root,
		&context,
		None,
		&consumer,
		&monochange_core::cohort::CohortSelector::Default,
		repair,
	);
	if tamper && !repair {
		let error = result
			.err()
			.expect("changed command must fail strict validation");
		assert!(
			error
				.to_string()
				.contains("does not match expected content")
		);
		assert_eq!(fs::read_to_string(&path).unwrap(), before);
	} else {
		assert!(result.unwrap().tracked_paths.contains(&path));
		validate_release_record_file(root, None, &original, false).unwrap();
		if !tamper {
			assert_eq!(fs::read_to_string(&path).unwrap(), before);
		}
	}
	assert_eq!(consumer.command, "release-pr");
}

#[rstest::rstest]
#[case::protect(false)]
#[case::repair(true)]
#[cfg(unix)]
fn release_record_security_rejects_unserializable_expected_content(#[case] update: bool) {
	use std::os::unix::ffi::OsStringExt;

	let fixture = monochange_test_helpers::fixture_path!("release-record-integrity");
	let tmp = tempdir().unwrap();
	let mut manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let bytes: Vec<u8> =
		serde_json::from_str(&fs::read_to_string(fixture.join("non-utf8-path.json")).unwrap())
			.unwrap();
	manifest
		.changed_files
		.push(std::ffi::OsString::from_vec(bytes).into());
	let path = release_paths_from_manifest(tmp.path(), &manifest).absolute;
	fs::create_dir_all(path.parent().unwrap()).unwrap();
	fs::copy(fixture.join("release.json"), &path).unwrap();
	let original = fs::read_to_string(&path).unwrap();

	let error = validate_release_record_file(tmp.path(), None, &manifest, update).unwrap_err();

	assert!(matches!(
		error,
		MonochangeError::Io(message) if message.starts_with("serialize release record:")
	));
	assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[rstest::rstest]
#[case::tampered(true)]
#[case::missing(false)]
fn release_record_security_rejection_preserves_overlapping_records(#[case] current_exists: bool) {
	let fixture = monochange_test_helpers::fixture_path!("release-record-integrity");
	let tmp = tempdir().unwrap();
	let root = tmp.path();
	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = release_paths_from_manifest(root, &manifest).absolute;
	let mut overlapping_manifest = manifest.clone();
	overlapping_manifest
		.release_targets
		.extend(minimal_manifest_with_target("pkg-b", "2.0.0").release_targets);
	let overlapping_path = release_paths_from_manifest(root, &overlapping_manifest).absolute;

	// A reused preparation can arrive without the local deduplication index.
	fs::create_dir_all(overlapping_path.parent().unwrap()).unwrap();
	fs::copy(fixture.join("overlapping-release.json"), &overlapping_path).unwrap();
	let overlapping_before = fs::read_to_string(&overlapping_path).unwrap();
	let current_before = if current_exists {
		let mut record: serde_json::Value =
			serde_json::from_str(&fs::read_to_string(fixture.join("release.json")).unwrap())
				.unwrap();
		let mutations: serde_json::Value =
			serde_json::from_str(&fs::read_to_string(fixture.join("mutations.json")).unwrap())
				.unwrap();
		record["release_targets"][0]["tag_name"] = mutations["/release_targets/0/tag_name"].clone();
		let content = serde_json::to_string(&record).unwrap();
		fs::create_dir_all(path.parent().unwrap()).unwrap();
		fs::write(&path, &content).unwrap();
		Some(content)
	} else {
		None
	};

	assert!(validate_release_record_file(root, None, &manifest, false).is_err());
	assert_eq!(
		fs::read_to_string(&overlapping_path).unwrap(),
		overlapping_before
	);
	if let Some(content) = current_before {
		assert_eq!(fs::read_to_string(&path).unwrap(), content);
	} else {
		assert!(!path.exists());
	}
}

#[test]
fn validate_release_record_file_rewrites_when_targets_differ() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();
	let first_content = fs::read_to_string(&path).unwrap();

	// Manually mutate the file so its targets no longer match.
	let mutated = first_content.replace("pkg-a", "pkg-b");
	fs::write(&path, &mutated).unwrap();

	// Validation should detect the mismatch and rewrite.
	let validated = validate_release_record_file(root, None, &manifest, true).unwrap();
	assert_eq!(validated, path);

	let second_content = fs::read_to_string(&path).unwrap();
	// The mutated content should have been overwritten back to the original target.
	assert!(!second_content.contains("pkg-b"));
	assert!(second_content.contains("pkg-a"));
}

#[test]
fn write_release_record_file_updates_persistent_index() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();
	assert!(path.is_file());

	let paths = release_paths_from_manifest(root, &manifest);
	let index =
		load_dedup_index_for_cohort(root, &monochange_core::cohort::CohortSelector::Default);
	assert!(index.contains(&paths.hash));
}

#[test]
fn load_dedup_index_skips_empty_and_invalid_lines() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();
	let index_path = root.join(".monochange/local/release-index.jsonl");
	fs::create_dir_all(index_path.parent().unwrap()).unwrap();
	fs::write(
		&index_path,
		"\n\n  \nnot-json\n{\"hash\":\"valid\"}\n\n{\"broken\n",
	)
	.unwrap();

	let index =
		load_dedup_index_for_cohort(root, &monochange_core::cohort::CohortSelector::Default);
	assert_eq!(index.len(), 1);
	assert!(index.contains("valid"));
}

#[test]
fn load_dedup_index_from_reader_returns_none_on_read_error() {
	struct BrokenBufRead {
		line: &'static [u8],
		read_error: bool,
	}

	impl std::io::Read for BrokenBufRead {
		fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
			let available = self.fill_buf()?;

			if available.is_empty() {
				return Ok(0);
			}

			let length = available.len().min(buffer.len());
			buffer[..length].copy_from_slice(&available[..length]);
			self.consume(length);
			Ok(length)
		}
	}

	impl std::io::BufRead for BrokenBufRead {
		fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
			if self.read_error {
				return Err(std::io::Error::other("broken reader"));
			}

			Ok(self.line)
		}

		fn consume(&mut self, amount: usize) {
			if amount >= self.line.len() {
				self.line = b"";
				self.read_error = true;

				return;
			}

			self.line = &self.line[amount..];
		}
	}

	let index = load_dedup_index_from_reader(BrokenBufRead {
		line: b"{\"hash\":\"valid\"}\n",
		read_error: false,
	});
	assert!(index.is_none());
}

#[test]
fn atomic_write_writes_content_through_temp_file() {
	let tmp = tempdir().unwrap();
	let path = tmp.path().join("artifact.txt");

	atomic_write(&path, b"hello").unwrap();

	assert_eq!(fs::read(&path).unwrap(), b"hello");
}

#[test]
fn atomic_write_reports_temp_creation_errors() {
	let tmp = tempdir().unwrap();
	let path = tmp.path().join("missing/artifact.txt");

	let result = atomic_write(&path, b"hello");
	let error = result.unwrap_err().to_string();

	assert!(error.contains("failed to create temp file in"));
}

#[test]
fn write_temp_file_reports_write_errors() {
	struct BrokenWriter;

	impl std::io::Write for BrokenWriter {
		fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
			Err(std::io::Error::other("broken writer"))
		}

		fn flush(&mut self) -> std::io::Result<()> {
			Ok(())
		}
	}

	let mut writer = BrokenWriter;
	let result = write_temp_file(&mut writer, std::path::Path::new("artifact.txt"), b"hello");
	let error = result.unwrap_err().to_string();

	assert!(error.contains("failed to write temp file for artifact.txt: broken writer"));
}

#[test]
fn persist_temp_file_reports_rename_errors() {
	let tmp = tempdir().unwrap();
	let named_temp = tempfile::NamedTempFile::new_in(tmp.path()).unwrap();
	let path = tmp.path().join("missing/artifact.txt");

	let result = persist_temp_file(named_temp, &path);
	let error = result.unwrap_err().to_string();

	assert!(error.contains("failed to rename temp file to"));
}

#[test]
#[cfg(unix)]
fn save_dedup_index_reports_io_errors() {
	use std::os::unix::fs::PermissionsExt;

	let tmp = tempdir().unwrap();
	let root = tmp.path();

	// Create a file at the exact path where the directory should be,
	// so create_dir_all fails.
	let local_path = root.join(".monochange/local");
	fs::create_dir_all(local_path.parent().unwrap()).unwrap();
	fs::write(&local_path, "block").unwrap();
	let default_cohort = monochange_core::cohort::CohortSelector::Default;
	let result =
		save_dedup_index_for_cohort(root, &default_cohort, &std::collections::HashSet::new());
	assert!(result.is_err());

	// Restore directory and make it unwritable.
	fs::remove_file(&local_path).unwrap();
	fs::create_dir_all(&local_path).unwrap();
	let mut permissions = fs::metadata(&local_path).unwrap().permissions();
	permissions.set_mode(0o000);
	fs::set_permissions(&local_path, permissions.clone()).unwrap();

	let result =
		save_dedup_index_for_cohort(root, &default_cohort, &std::collections::HashSet::new());
	assert!(result.is_err());

	// Cleanup: restore permissions so tempdir can be deleted.
	permissions.set_mode(0o755);
	let _ = fs::set_permissions(&local_path, permissions);
}

#[test]
fn validate_release_record_file_repairs_missing_id() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();

	// Overwrite with a record whose target is missing the `id` field.
	let mutated = r#"{"schema_version":1,"kind":"monochange.releaseRecord","created_at":"2026-01-01T00:00:00Z","command":"prepare-release","version":"1.0.0","release_targets":[{"kind":"npm","version":"1.0.0"}]}"#;
	fs::write(&path, mutated).unwrap();

	let validated = validate_release_record_file(root, None, &manifest, true).unwrap();
	assert_eq!(validated, path);

	// Should have been rewritten with the correct content.
	let content = fs::read_to_string(&path).unwrap();
	assert!(content.contains("pkg-a"));
}

#[test]
fn validate_release_record_file_repairs_missing_kind() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();

	// Overwrite with a record whose target is missing the `kind` field.
	let mutated = r#"{"schema_version":1,"kind":"monochange.releaseRecord","created_at":"2026-01-01T00:00:00Z","command":"prepare-release","version":"1.0.0","release_targets":[{"id":"pkg-a","version":"1.0.0"}]}"#;
	fs::write(&path, mutated).unwrap();

	let validated = validate_release_record_file(root, None, &manifest, true).unwrap();
	assert_eq!(validated, path);

	let content = fs::read_to_string(&path).unwrap();
	assert!(content.contains("package"));
}

#[test]
fn validate_release_record_file_repairs_missing_version() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();

	// Overwrite with a record whose target is missing the `version` field.
	let mutated = r#"{"schema_version":1,"kind":"monochange.releaseRecord","created_at":"2026-01-01T00:00:00Z","command":"prepare-release","version":"1.0.0","release_targets":[{"id":"pkg-a","kind":"Package"}]}"#;
	fs::write(&path, mutated).unwrap();

	let validated = validate_release_record_file(root, None, &manifest, true).unwrap();
	assert_eq!(validated, path);

	let content = fs::read_to_string(&path).unwrap();
	assert!(content.contains("1.0.0"));
}

#[test]
fn validate_release_record_file_repairs_mismatched_target_count() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();

	// Overwrite with a record that has MORE targets than the manifest.
	let mutated = r#"{"schema_version":1,"kind":"monochange.releaseRecord","created_at":"2026-01-01T00:00:00Z","command":"prepare-release","version":"1.0.0","release_targets":[{"id":"pkg-a","kind":"Package","version":"1.0.0"},{"id":"pkg-b","kind":"Package","version":"2.0.0"}]}"#;
	fs::write(&path, mutated).unwrap();

	let validated = validate_release_record_file(root, None, &manifest, true).unwrap();
	assert_eq!(validated, path);

	// Should have been rewritten because target counts don't match.
	let content = fs::read_to_string(&path).unwrap();
	assert!(!content.contains("pkg-b"));
}

#[test]
#[cfg(unix)]
fn validate_release_record_file_reports_error_for_unreadable_file() {
	use std::os::unix::fs::PermissionsExt;

	let tmp = tempdir().unwrap();
	let root = tmp.path();

	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let path = write_release_record_file(root, None, &manifest).unwrap();

	// Make the file unreadable.
	let mut permissions = fs::metadata(&path).unwrap().permissions();
	permissions.set_mode(0o000);
	fs::set_permissions(&path, permissions.clone()).unwrap();

	let result = validate_release_record_file(root, None, &manifest, false);
	assert!(result.is_err());

	// Cleanup.
	permissions.set_mode(0o644);
	let _ = fs::set_permissions(&path, permissions);
}

#[test]
fn release_tag_matcher_matches_rendered_tag_names() {
	assert_eq!(
		matching_release_tag_version("api/v1.2.3", "api", "npm", &VersionFormat::Namespaced),
		Some(Version::new(1, 2, 3))
	);
	assert_eq!(
		matching_release_tag_version("v1.2.3", "api", "npm", &VersionFormat::Primary),
		Some(Version::new(1, 2, 3))
	);
}

#[test]
fn latest_release_tag_returns_highest_matching_semver_in_any_order() {
	let sorted_tags = vec![
		"v1.2.3".to_string(),
		"api/v2.0.0".to_string(),
		"v1.0.0".to_string(),
	];

	assert_eq!(
		latest_release_tag_in(&sorted_tags, "api", "npm", &VersionFormat::Primary),
		Some(("v1.2.3", Version::new(1, 2, 3)))
	);
	assert_eq!(
		latest_release_tag_in(&sorted_tags, "api", "npm", &VersionFormat::Namespaced),
		Some(("api/v2.0.0", Version::new(2, 0, 0)))
	);
	assert_eq!(
		latest_release_tag_in(&sorted_tags, "other", "npm", &VersionFormat::Namespaced),
		None
	);
	assert_eq!(
		latest_release_tag_in(&[], "api", "npm", &VersionFormat::Primary),
		None
	);
}

#[test]
fn latest_release_tag_ignores_non_semver_tags() {
	let sorted_tags = vec!["not-a-version".to_string(), "v0.2.0".to_string()];

	assert_eq!(
		latest_release_tag_in(&sorted_tags, "api", "npm", &VersionFormat::Primary),
		Some(("v0.2.0", Version::new(0, 2, 0)))
	);
}

#[rstest::rstest]
#[case::prefix("core/v{{ version }}", "core/v1.2.3", "1.2.3")]
#[case::ecosystem(
	"{{ ecosystem }}/{{ name }}/release-{{version}}",
	"go/sdk/release-1.2.3",
	"1.2.3"
)]
#[case::suffix("{{name}}/{{version}}-release", "sdk/1.2.3-release", "1.2.3")]
#[case::no_v("release-{{version}}", "release-1.2.3", "1.2.3")]
#[case::repeated("{{version}}/{{name}}/{{ version }}", "1.2.3/sdk/1.2.3", "1.2.3")]
#[case::adjacent("{{version}}{{version}}", "1.2.31.2.3", "1.2.3")]
#[case::dev("{{name}}/v{{version}}", "sdk/v1.2.3-dev.7", "1.2.3-dev.7")]
#[case::literal_version("baseline-0.0.0/{{version}}", "baseline-0.0.0/1.2.3", "1.2.3")]
fn custom_release_tag_matcher_round_trips_the_complete_format(
	#[case] template: &str,
	#[case] tag: &str,
	#[case] version: &str,
) {
	let format = VersionFormat::Custom(template.to_string());
	assert_eq!(
		matching_release_tag_version(tag, "sdk", "go", &format),
		Some(Version::parse(version).expect("case SemVer"))
	);
	assert_eq!(
		matching_release_tag_version("v99.0.0", "sdk", "go", &format),
		None
	);
}

#[test]
fn custom_release_tags_select_semver_maximum_and_previous_context() {
	let format = VersionFormat::Custom("go/{{ name }}/release-{{ version }}-ready".to_string());
	let tags = [
		"go/sdk/release-1.9.0-ready",
		"v99.0.0",
		"go/other/release-99.0.0-ready",
		"go/sdk/release-1.10.0-dev.7-ready",
	]
	.map(str::to_string);
	let previous = find_previous_tag_in("go/sdk/release-1.10.0-ready", &tags, "sdk", "go", &format)
		.expect("matching previous tag");
	assert_eq!(previous.1, Version::parse("1.10.0-dev.7").expect("SemVer"));
	assert_eq!(
		latest_release_tag_in(&tags, "sdk", "go", &format),
		Some(previous.clone())
	);
	let context = TitleRenderContext::with_datetime(
		"sdk",
		"1.10.0",
		1,
		None,
		"go/sdk/release-1.10.0-ready",
		Some((previous.0, &previous.1)),
		resolve_release_datetime(),
	);
	assert_eq!(
		context.render("{{ previous_version }} -> {{ version }}"),
		"1.10.0-dev.7 -> 1.10.0"
	);
}

#[test]
fn custom_release_tag_matcher_rejects_invalid_or_missing_version_templates() {
	for template in ["literal", "{{ unknown }}/{{ version }}"] {
		assert_eq!(
			matching_release_tag_version(
				"{{ unknown }}/1.2.3",
				"sdk",
				"go",
				&VersionFormat::Custom(template.to_string())
			),
			None
		);
	}

	assert_eq!(
		find_previous_tag_in("not-a-tag", &[], "sdk", "go", &VersionFormat::Namespaced),
		None
	);
}

#[test]
fn build_release_manifest_freezes_rendered_values_and_label_inputs() {
	let cli_command = CliCommandDefinition {
		name: "release".to_string(),
		help_text: None,
		inputs: Vec::new(),
		steps: Vec::new(),
		dry_run: false,
	};
	let mut versioning = crate::versioning_state::ResolvedReleaseValues::default();
	versioning.packages.insert(
		"core".to_string(),
		crate::versioning_state::PackageValues {
			values: BTreeMap::from([("build".to_string(), "5".to_string())]),
			label: Some("2026.9.1".to_string()),
			write_backs: Vec::new(),
			monotonic: true,
		},
	);
	versioning.label_inputs = monochange_core::versioning::LabelInputs {
		date: "2026-09-19".to_string(),
		time: "120000".to_string(),
		of_month: 1,
		of_quarter: 1,
		of_year: 1,
	};
	let prepared_release = PreparedRelease {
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
		released_packages: vec!["core".to_string()],
		version: Some("1.2.3".to_string()),
		group_version: None,
		release_targets: Vec::new(),
		changed_files: Vec::new(),
		changelogs: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		package_publications: Vec::new(),
		dry_run: false,
		versioning,
	};

	let manifest = build_release_manifest(&cli_command, &prepared_release, None);

	// Rendered values are frozen so a later re-render cannot pick up a
	// different counter, and the calendar context travels with them.
	assert_eq!(manifest.values.get("core.build"), Some(&"5".to_string()));
	assert_eq!(manifest.labels.get("core"), Some(&"2026.9.1".to_string()));
	assert_eq!(manifest.label_inputs.date, "2026-09-19");
	assert!(!manifest.label_inputs.is_empty());
}

fn legacy_record(
	created_at: &str,
	targets: Vec<ReleaseRecordTarget>,
) -> monochange_core::ReleaseRecord {
	monochange_core::ReleaseRecord {
		schema_version: monochange_core::RELEASE_RECORD_SCHEMA_VERSION.to_string(),
		kind: monochange_core::RELEASE_RECORD_KIND.to_string(),
		created_at: created_at.to_string(),
		command: "release".to_string(),
		version: Some("1.1.0".to_string()),
		versions: BTreeMap::new(),
		release_targets: targets,
		released_packages: Vec::new(),
		changed_files: Vec::new(),
		package_publications: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		changesets: Vec::new(),
		changelogs: Vec::new(),
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		cut_base_commit: None,
		synced_from_commit: None,
		provider: None,
	}
}

#[test]
fn build_release_record_persists_rendered_titles() {
	let manifest = minimal_manifest_with_target("sdk", "1.1.0");
	let record = build_release_record(None, &manifest);

	let target = record
		.release_targets
		.first()
		.unwrap_or_else(|| panic!("expected a record target"));
	assert_eq!(target.rendered_title, "Release sdk 1.1.0");
	assert_eq!(target.rendered_changelog_title, "sdk 1.1.0");
}

#[test]
fn manifest_from_record_replays_persisted_release_title() {
	let manifest = minimal_manifest_with_target("sdk", "1.1.0");
	let record = build_release_record(None, &manifest);

	let replayed = build_release_manifest_from_record(&record);
	let target = replayed
		.release_targets
		.first()
		.unwrap_or_else(|| panic!("expected a replayed target"));
	assert_eq!(target.rendered_title, "Release sdk 1.1.0");
	assert_eq!(target.rendered_changelog_title, "sdk 1.1.0");
}

#[test]
fn manifest_from_record_synthesizes_format_default_title_for_legacy_records() {
	let record = legacy_record(
		"2026-04-06T12:30:45Z",
		vec![
			ReleaseRecordTarget {
				id: "sdk".to_string(),
				kind: ReleaseOwnerKind::Group,
				version: "1.1.0".to_string(),
				version_format: VersionFormat::Primary,
				tag: true,
				release: true,
				tag_name: "v1.1.0".to_string(),
				rendered_title: String::new(),
				rendered_changelog_title: String::new(),
				members: Vec::new(),
				floating_tags: Vec::new(),
			},
			ReleaseRecordTarget {
				id: "core".to_string(),
				kind: ReleaseOwnerKind::Package,
				version: "0.4.2".to_string(),
				version_format: VersionFormat::Namespaced,
				tag: true,
				release: true,
				tag_name: "core/v0.4.2".to_string(),
				rendered_title: String::new(),
				rendered_changelog_title: String::new(),
				members: Vec::new(),
				floating_tags: Vec::new(),
			},
		],
	);

	let manifest = build_release_manifest_from_record(&record);
	let titles = manifest
		.release_targets
		.iter()
		.map(|target| (target.id.as_str(), target.rendered_title.as_str()))
		.collect::<Vec<_>>();

	// Legacy records still render each format's default title with the
	// record's release date — the tag-style version for primary, the
	// owner-named form for namespaced — instead of the bare tag name.
	assert_eq!(
		titles,
		vec![
			("sdk", "v1.1.0 (2026-04-06)"),
			("core", "core v0.4.2 (2026-04-06)"),
		]
	);
}

#[test]
fn manifest_from_record_synthesis_survives_invalid_created_at() {
	let record = legacy_record(
		"not-a-timestamp",
		vec![ReleaseRecordTarget {
			id: "sdk".to_string(),
			kind: ReleaseOwnerKind::Group,
			version: "1.1.0".to_string(),
			version_format: VersionFormat::Primary,
			tag: true,
			release: true,
			tag_name: "v1.1.0".to_string(),
			rendered_title: String::new(),
			rendered_changelog_title: String::new(),
			members: Vec::new(),
			floating_tags: Vec::new(),
		}],
	);

	let manifest = build_release_manifest_from_record(&record);
	let title = manifest.release_targets[0].rendered_title.clone();
	assert!(
		title.starts_with("v1.1.0 (") && title.ends_with(')'),
		"synthesized title should keep the tag-style version with a date: {title}"
	);
}

/// Run a git command inside a test repository root.
fn hosted_test_git(root: &std::path::Path, arguments: &[&str]) -> String {
	let output = std::process::Command::new("git")
		.args(arguments)
		.current_dir(root)
		.output()
		.unwrap_or_else(|error| panic!("git {arguments:?}: {error}"));
	assert!(
		output.status.success(),
		"git {:?} failed: {}",
		arguments,
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Create a temporary git repository with one commit on `main`.
fn git_repo_with_commit() -> tempfile::TempDir {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	hosted_test_git(root, &["init", "-b", "main"]);
	hosted_test_git(root, &["config", "user.name", "monochange tests"]);
	hosted_test_git(root, &["config", "user.email", "monochange@example.com"]);
	hosted_test_git(root, &["config", "commit.gpgsign", "false"]);
	fs::write(root.join("readme.md"), "readme")
		.unwrap_or_else(|error| panic!("write readme: {error}"));
	hosted_test_git(root, &["add", "readme.md"]);

	hosted_test_git(root, &["commit", "-m", "initial"]);
	tempdir
}

// ── Hosted release commit backend tests ──
#[test]
fn resolve_hosted_commit_options_defaults_to_public_app() {
	let options =
		resolve_hosted_commit_options(monochange_core::HostedCommitAuth::Auto, None, None);
	assert_eq!(options.url, "https://monochange.dev");
	assert_eq!(options.oidc_audience, "monochange.dev");
	assert_eq!(options.auth, monochange_core::HostedCommitAuth::Auto);
}

#[test]
fn resolve_hosted_commit_options_strips_trailing_slashes() {
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some("https://app.example.com/"),
		None,
	);
	assert_eq!(options.url, "https://app.example.com");
	assert_eq!(options.oidc_audience, "app.example.com");
}

#[test]
fn resolve_hosted_commit_options_honors_explicit_audience() {
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Oidc,
		Some("https://app.example.com"),
		Some("custom-audience"),
	);
	assert_eq!(options.oidc_audience, "custom-audience");
}

fn hosted_step_inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
	pairs
		.iter()
		.map(|(name, value)| ((*name).to_string(), vec![(*value).to_string()]))
		.collect()
}

const CONFIGURED_HOSTED_SETTINGS: ConfiguredHostedSettings<'static> = ConfiguredHostedSettings {
	auth: monochange_core::HostedCommitAuth::Token,
	url: Some("https://config.example.com"),
	oidc_audience: Some("config-audience"),
};

/// Resolve hosted options with `MONOCHANGE_HOSTED_URL` pinned to `env_url`.
fn hosted_options_with_env(
	step_inputs: &BTreeMap<String, Vec<String>>,
	configured: ConfiguredHostedSettings<'_>,
	env_url: Option<&str>,
) -> MonochangeResult<HostedCommitOptions> {
	with_test_env_lock(|| {
		temp_env::with_var("MONOCHANGE_HOSTED_URL", env_url, || {
			hosted_commit_options_from_step(step_inputs, configured)
		})
	})
}

#[test]
fn hosted_step_flags_override_environment_and_configuration() {
	let inputs = hosted_step_inputs(&[
		("hosted_auth", "oidc"),
		("hosted_url", "https://flag.example.com/"),
		("oidc_audience", "flag-audience"),
	]);
	let options = hosted_options_with_env(
		&inputs,
		CONFIGURED_HOSTED_SETTINGS,
		Some("https://env.example.com"),
	)
	.unwrap_or_else(|error| panic!("resolve hosted options: {error}"));
	assert_eq!(
		options,
		HostedCommitOptions {
			auth: monochange_core::HostedCommitAuth::Oidc,
			url: "https://flag.example.com".to_string(),
			oidc_audience: "flag-audience".to_string(),
		}
	);
}

#[test]
fn hosted_step_environment_url_overrides_configuration() {
	let options = hosted_options_with_env(
		&BTreeMap::new(),
		CONFIGURED_HOSTED_SETTINGS,
		Some("https://env.example.com"),
	)
	.unwrap_or_else(|error| panic!("resolve hosted options: {error}"));
	assert_eq!(
		options,
		HostedCommitOptions {
			auth: monochange_core::HostedCommitAuth::Token,
			url: "https://env.example.com".to_string(),
			oidc_audience: "config-audience".to_string(),
		}
	);
}

#[test]
fn hosted_step_configuration_applies_without_flags_or_environment() {
	// Empty values come from unset workflow inputs and must not shadow the
	// configured settings.
	let inputs = hosted_step_inputs(&[
		("hosted_auth", ""),
		("hosted_url", ""),
		("oidc_audience", ""),
	]);
	let options = hosted_options_with_env(&inputs, CONFIGURED_HOSTED_SETTINGS, Some(""))
		.unwrap_or_else(|error| panic!("resolve hosted options: {error}"));
	assert_eq!(
		options,
		HostedCommitOptions {
			auth: monochange_core::HostedCommitAuth::Token,
			url: "https://config.example.com".to_string(),
			oidc_audience: "config-audience".to_string(),
		}
	);
}

#[test]
fn hosted_step_defaults_to_the_public_app() {
	let configured = ConfiguredHostedSettings {
		auth: monochange_core::HostedCommitAuth::Auto,
		url: None,
		oidc_audience: None,
	};
	let options = hosted_options_with_env(&BTreeMap::new(), configured, None)
		.unwrap_or_else(|error| panic!("resolve hosted options: {error}"));
	assert_eq!(
		options,
		resolve_hosted_commit_options(monochange_core::HostedCommitAuth::Auto, None, None)
	);
}

#[test]
fn hosted_step_rejects_unknown_auth_values() {
	let inputs = hosted_step_inputs(&[("hosted_auth", "password")]);
	let error = hosted_options_with_env(&inputs, CONFIGURED_HOSTED_SETTINGS, None)
		.expect_err("unknown hosted auth must fail");
	assert!(
		error.to_string().contains("invalid hosted auth `password`"),
		"error should name the rejected value: {error}"
	);
}

#[test]
fn hosted_oidc_audience_ignores_scheme_and_trailing_slash() {
	assert_eq!(
		hosted_oidc_audience("https://monochange.dev"),
		"monochange.dev"
	);
	assert_eq!(
		hosted_oidc_audience("http://localhost:3000/"),
		"localhost:3000"
	);
}

#[test]
fn hosted_commit_file_reads_content_and_marks_deletions() {
	let root = tempfile::tempdir().expect("tempdir");
	fs::write(root.path().join("changelog.md"), "notes").expect("write changelog");

	let present = hosted_commit_file(root.path(), std::path::Path::new("changelog.md"))
		.unwrap_or_else(|error| panic!("read present file: {error}"));
	assert_eq!(present.path, "changelog.md");
	assert_eq!(present.content.as_deref(), Some("notes"));

	let deleted = hosted_commit_file(root.path(), std::path::Path::new(".changeset/old.md"))
		.unwrap_or_else(|error| panic!("read missing file: {error}"));
	assert_eq!(deleted.path, ".changeset/old.md");
	assert!(deleted.content.is_none());
}

#[test]
fn build_hosted_commit_request_for_github_targets_the_release_branch() {
	let root = git_repo_with_commit();

	let prepared = PreparedReleaseCommit {
		message: CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: Some("release body".to_string()),
		},
		tracked_paths: vec![std::path::PathBuf::from("changelog.md")],
	};
	fs::write(root.path().join("changelog.md"), "notes").expect("write changelog");

	let request = crate::tests::block_on_in_context(build_hosted_commit_request_for_github(
		root.path(),
		&prepared,
		false,
		"monochange/monochange",
		&HostedCommitBranches {
			release: "monochange/release/release".to_string(),
			base: "main".to_string(),
		},
	))
	.unwrap_or_else(|error| panic!("build hosted commit request: {error}"));

	assert_eq!(request.provider, "github");
	assert_eq!(request.owner, "monochange");
	assert_eq!(request.repository, "monochange");
	assert_eq!(request.branch, "monochange/release/release");
	assert_eq!(request.base_branch.as_deref(), Some("main"));
	assert_eq!(request.subject, "chore(release): prepare release");
	assert_eq!(request.body, "release body");
	assert!(request.files.is_empty(), "contents are attached separately");
	assert_eq!(request.tree, None);
	assert_eq!(
		request.base_commit,
		hosted_test_git(root.path(), &["rev-parse", "HEAD"])
	);
}

fn hosted_tree_request(root: &std::path::Path) -> HostedCommitRequest {
	HostedCommitRequest {
		owner: "acme".to_string(),
		repository: "widgets".to_string(),
		base_commit: hosted_test_git(root, &["rev-parse", "HEAD"]),
		files: Vec::new(),
		..hosted_request_fixture()
	}
}

#[test]
fn hosted_commit_contents_use_a_tree_built_with_the_workflow_token() {
	let root = git_repo_with_commit();
	fs::write(root.path().join("changelog.md"), "notes").expect("write changelog");
	let mut request = hosted_tree_request(root.path());
	let base_commit = request.base_commit.clone();
	let server = MockServer::start();
	let commit = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path(format!("/repos/acme/widgets/git/commits/{base_commit}"));
		then.status(200).json_body(serde_json::json!({
			"sha": base_commit,
			"message": "initial",
			"tree": { "sha": "base_tree" },
			"parents": [],
			"verification": { "verified": false, "reason": "unsigned" },
		}));
	});
	let blob = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/repos/acme/widgets/git/blobs");
		then.status(201)
			.json_body(serde_json::json!({ "sha": "unexpected_blob" }));
	});
	let tree = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/repos/acme/widgets/git/trees")
			.json_body_includes(r#"{"base_tree":"base_tree"}"#)
			.json_body_includes(r#"{"tree":[{"path":"changelog.md","content":"notes"}]}"#);
		then.status(201)
			.json_body(serde_json::json!({ "sha": "release_tree" }));
	});
	let _env_lock = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);

	crate::tests::block_on_in_context(temp_env::async_with_vars(
		[("GITHUB_TOKEN", Some("workflow-token"))],
		attach_hosted_commit_contents(
			root.path(),
			&mut request,
			&[std::path::PathBuf::from("changelog.md")],
			Some(&server.base_url()),
		),
	))
	.unwrap_or_else(|error| panic!("attach hosted commit contents: {error}"));

	commit.assert();
	blob.assert_calls(0);
	tree.assert();
	assert_eq!(request.tree.as_deref(), Some("release_tree"));
	assert!(request.files.is_empty(), "no file contents are sent");
}

#[test]
fn hosted_commit_request_outlasts_the_provider_timeout() {
	assert!(HOSTED_COMMIT_REQUEST_TIMEOUT >= Duration::from_secs(120));
	assert!(HOSTED_COMMIT_REQUEST_TIMEOUT > monochange_hosting::PROVIDER_HTTP_TIMEOUT);
}

#[test]
fn hosted_commit_contents_fall_back_to_files_without_a_workflow_token() {
	let root = git_repo_with_commit();
	fs::write(root.path().join("changelog.md"), "notes").expect("write changelog");
	let mut request = hosted_tree_request(root.path());
	let _env_lock = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);

	crate::tests::block_on_in_context(temp_env::async_with_vars(
		[("GITHUB_TOKEN", None::<&str>), ("GH_TOKEN", None)],
		attach_hosted_commit_contents(
			root.path(),
			&mut request,
			&[std::path::PathBuf::from("changelog.md")],
			None,
		),
	))
	.unwrap_or_else(|error| panic!("attach hosted commit contents: {error}"));

	assert_eq!(request.tree, None);
	assert_eq!(request.files.len(), 1);
	assert_eq!(request.files[0].path, "changelog.md");
	assert_eq!(request.files[0].content.as_deref(), Some("notes"));
}

#[test]
fn build_hosted_commit_request_for_github_rejects_malformed_repository() {
	let root = git_repo_with_commit();
	let prepared = PreparedReleaseCommit {
		message: CommitMessage {
			subject: "subject".to_string(),
			body: None,
		},
		tracked_paths: Vec::new(),
	};
	let error = crate::tests::block_on_in_context(build_hosted_commit_request_for_github(
		root.path(),
		&prepared,
		true,
		"monochange-only",
		&HostedCommitBranches {
			release: "monochange/release/release".to_string(),
			base: "main".to_string(),
		},
	))
	.expect_err("repository without slash must fail");
	assert!(
		error.to_string().contains("owner/repo"),
		"error should explain the required format: {error}"
	);
}

#[test]
fn hosted_commit_file_sends_absolute_release_records_as_repository_relative_paths() {
	// `CommitRelease` tracks the release record by its absolute path; the
	// monochange app rejects anything that is not repository-relative.
	let root = tempfile::tempdir().expect("tempdir");
	let record = root.path().join(".monochange/releases/abc123/release.json");
	fs::create_dir_all(record.parent().expect("record parent")).expect("create record dir");
	fs::write(&record, "{}").expect("write record");

	let file = hosted_commit_file(root.path(), &record)
		.unwrap_or_else(|error| panic!("read release record: {error}"));
	assert_eq!(file.path, ".monochange/releases/abc123/release.json");
	assert_eq!(file.content.as_deref(), Some("{}"));
}

#[rstest::rstest]
#[case::default_source(None, "step commit-release", "monochange/release/release", "main")]
#[case::configured_source(
	Some(("releases/", "trunk")),
	"release",
	"releases/release",
	"trunk"
)]
fn hosted_commit_branches_follow_the_release_request_branch(
	#[case] pull_requests: Option<(&str, &str)>,
	#[case] command: &str,
	#[case] release: &str,
	#[case] base: &str,
) {
	let source = pull_requests.map(|(branch_prefix, base)| {
		let mut source = source_configuration(SourceProvider::GitHub);
		source.pull_requests.branch_prefix = branch_prefix.to_string();
		source.pull_requests.base = base.to_string();
		source
	});
	let branches = hosted_commit_branches(
		source.as_ref(),
		command,
		&monochange_core::cohort::CohortSelector::Default,
	);
	assert_eq!(branches.release, release);
	assert_eq!(branches.base, base);
	// The hosted commit must land on the branch the release request opens.
	if let Some(source) = &source {
		let mut manifest = sample_manifest();
		manifest.command = command.to_string();
		assert_eq!(
			build_source_change_request(source, &manifest).head_branch,
			branches.release
		);
	}
}

#[test]
fn cohort_hosted_commits_use_their_own_branch_and_idempotency_key() {
	let backend = monochange_core::cohort::CohortSelector::parse("backend").unwrap();
	let default = monochange_core::cohort::CohortSelector::Default;
	let mut source = source_configuration(SourceProvider::GitHub);
	source.pull_requests.branch_prefix = "releases/".to_string();
	let mut manifest = sample_manifest();
	manifest.command = "release-pr".to_string();

	for (cohort, expected) in [
		(&backend, "releases/backend"),
		(&default, "releases/release-pr"),
	] {
		let branches = hosted_commit_branches(Some(&source), &manifest.command, cohort);
		let request = build_cohort_source_change_request(
			&source,
			&manifest,
			cohort,
			&BTreeMap::new(),
			None,
			None,
		)
		.unwrap();
		assert_eq!(branches.release, expected);
		assert_eq!(request.head_branch, expected);
		assert!(request.body.contains(&format!("- cohort: `{cohort}`")));
	}

	let key = || Some("acme/app:1:1:CommitRelease".to_string());
	assert_eq!(cohort_idempotency_key(key(), &default), key());
	assert_eq!(
		cohort_idempotency_key(key(), &backend),
		Some("acme/app:1:1:CommitRelease:backend".to_string())
	);
	assert_eq!(cohort_idempotency_key(None, &backend), None);
}

#[test]
fn cohort_release_request_bodies_obey_every_usable_limit() {
	let backend = monochange_core::cohort::CohortSelector::parse("backend").unwrap();
	let default = monochange_core::cohort::CohortSelector::Default;
	let manifest = sample_manifest();
	let mut source = source_configuration(SourceProvider::GitHub);
	let upstreams = BTreeMap::from([(
		"platform".to_string(),
		BTreeSet::from(["api".to_string(), "types".to_string()]),
	)]);

	for (cohort, upstreams) in [
		(&backend, &BTreeMap::new()),
		(&backend, &upstreams),
		(&default, &upstreams),
	] {
		let mut rejected = 0;

		for limit in 1..1_000 {
			source.pull_requests.max_body_chars = Some(limit);
			let Ok(request) = build_cohort_source_change_request(
				&source, &manifest, cohort, upstreams, None, None,
			) else {
				rejected += 1;
				assert_eq!(limit, rejected, "only the smallest limits are rejected");
				continue;
			};
			let body = request.body;
			let metadata = monochange_hosting::cohort::parse_cohort_metadata(&body);
			assert!(body.chars().count() <= limit, "limit {limit}: {body}");
			assert_eq!(
				metadata.map(|metadata| metadata.cohort),
				Some(cohort.id().to_string())
			);
		}

		assert!((1..200).contains(&rejected), "rejected {rejected} limits");
	}
}

const CUT_BASE: &str = "0123456789abcdef0123456789abcdef01234567";

fn cohort_selector(id: &str) -> monochange_core::cohort::CohortSelector {
	monochange_core::cohort::CohortSelector::parse(id).unwrap()
}

fn cut_source() -> SourceConfiguration {
	let mut source = source_configuration(SourceProvider::GitHub);
	source.pull_requests.strategy = monochange_core::ReleasePullRequestStrategy::Cut;
	source.pull_requests.cut.branch_template = "release/{{ cohort }}/{{ cut_id }}".to_string();
	source
}

/// A release every cohort could make: its tag does not name an owner.
fn shared_version_manifest() -> ReleaseManifest {
	let mut manifest = sample_manifest();
	manifest.version = Some("2.0.0".to_string());
	manifest.release_targets[0].version_format = VersionFormat::Primary;
	manifest.release_targets[0].tag_name = "v2.0.0".to_string();
	manifest
}

fn cohort_cut_request(
	source: &SourceConfiguration,
	manifest: &ReleaseManifest,
	cohort: &str,
) -> MonochangeResult<SourceChangeRequest> {
	build_cohort_source_change_request(
		source,
		manifest,
		&cohort_selector(cohort),
		&BTreeMap::new(),
		None,
		Some(CUT_BASE),
	)
}

/// Read the cut back the way a provider does, which rejects duplicate markers.
fn parse_cohort_cut(
	source: &SourceConfiguration,
	request: &SourceChangeRequest,
	cohort: &str,
) -> monochange_hosting::cut::CohortCutMetadata {
	monochange_hosting::cut::parse_cohort_cut_metadata_comment(
		&request.body,
		&source.pull_requests.branch_prefix,
		&[cohort_selector(cohort)],
	)
	.unwrap_or_else(|error| panic!("{error}: {}", request.body))
	.expect("the body must have cut metadata")
}

#[test]
fn cohorts_cutting_the_same_version_get_their_own_requests() {
	let root = monochange_test_helpers::fs::fixture_path_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-cut-default-templates",
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(&root).unwrap();
	let manifest = shared_version_manifest();

	for (id, head_branch, suffix) in [
		("default", "monochange/release/v2.0.0", ""),
		("backend", "monochange/release/backend/v2.0.0", " (backend)"),
		(
			"frontend",
			"monochange/release/frontend/v2.0.0",
			" (frontend)",
		),
	] {
		let source = cohort::effective_source(&loaded, &cohort_selector(id)).unwrap();
		let request = cohort_cut_request(&source, &manifest, id).unwrap();
		let metadata = parse_cohort_cut(&source, &request, id);

		assert_eq!(request.base_branch, format!("release/{id}/v2.0.0"));
		assert_eq!(request.head_branch, head_branch);
		assert_eq!(
			request.title,
			format!("chore(release): prepare release{suffix}")
		);
		assert_eq!(request.commit_message.subject, request.title);
		assert_eq!(
			request.labels.contains(&format!("release:{id}")),
			id != "default"
		);
		assert!(request.body.contains(&format!("- cohort: `{id}`\n")));

		assert_eq!(
			metadata.cohort.as_ref().map(ToString::to_string),
			(id != "default").then(|| id.to_string())
		);
		assert_eq!(
			metadata.cut,
			monochange_hosting::cut::CutMetadata {
				cut_id: "v2.0.0".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: request.base_branch.clone(),
				head_branch: request.head_branch.clone(),
				cut_base_commit: CUT_BASE.to_string(),
				release_commit: None,
				targets: vec!["sdk@2.0.0".to_string()],
			}
		);
	}
}

#[test]
fn cohort_cuts_render_custom_templates_and_upstreams() {
	let mut source = cut_source();
	source.pull_requests.cut.branch_template =
		"trains/{{ major }}.{{ minor }}/{{ cohort }}".to_string();
	source.pull_requests.title = "ship {{ cut_id }} from {{ base }}".to_string();
	source.pull_requests.commit_subject = Some("release {{ version }}".to_string());
	let upstreams = BTreeMap::from([(
		"platform".to_string(),
		BTreeSet::from(["types".to_string()]),
	)]);
	let fingerprint = CohortFingerprint::new(&[1; 32], &[2; 32]);
	let backend = cohort_selector("backend");

	let request = build_cohort_source_change_request(
		&source,
		&shared_version_manifest(),
		&backend,
		&upstreams,
		Some(&fingerprint),
		Some(CUT_BASE),
	)
	.unwrap();

	assert_eq!(request.base_branch, "trains/2.0/backend");
	assert_eq!(request.head_branch, "monochange/release/backend/v2.0.0");
	assert_eq!(request.title, "ship v2.0.0 from main");
	assert_eq!(request.commit_message.subject, "release 2.0.0");
	assert!(request.body.contains("  - `platform`: `types`\n"));
	assert_eq!(
		monochange_hosting::cohort::parse_cohort_fingerprint(&request.body, &backend),
		Some(fingerprint)
	);
	assert_eq!(
		parse_cohort_cut(&source, &request, "backend")
			.cut
			.cut_base_branch,
		"trains/2.0/backend"
	);

	source.pull_requests.cut.branch_template = "release/{{ unknown }}".to_string();
	let error = cohort_cut_request(&source, &shared_version_manifest(), "backend").unwrap_err();
	assert!(error.to_string().contains("unsupported placeholder"));
}

#[test]
fn cohort_cuts_need_the_full_id_of_their_base_commit() {
	let source = cut_source();
	let manifest = shared_version_manifest();
	let build = |commit: Option<&str>| {
		build_cohort_source_change_request(
			&source,
			&manifest,
			&cohort_selector("backend"),
			&BTreeMap::new(),
			None,
			commit,
		)
	};

	let error = build(None).unwrap_err().to_string();
	assert!(error.contains("cohort `backend` has no base commit"));

	for commit in [
		"",
		"HEAD",
		"main",
		"0123456",
		"--upload-pack=0123456789abcdef0123456789",
		&"g".repeat(40),
		&"0".repeat(40),
		&"0".repeat(64),
		&format!("{CUT_BASE}\n"),
	] {
		let error = build(Some(commit)).unwrap_err().to_string();
		assert!(
			error.contains(&format!("invalid base commit `{commit}`")),
			"{error}"
		);
	}

	for commit in [CUT_BASE.to_string(), "a".repeat(64)] {
		let request = build(Some(&commit)).unwrap();
		let metadata = parse_cohort_cut(&source, &request, "backend");
		assert_eq!(metadata.cut.cut_base_commit, commit);
	}
}

#[rstest::rstest]
fn cohort_cut_bodies_obey_every_usable_limit(
	#[values("backend", "default")] cohort: &str,
	#[values(true, false)] status_banner: bool,
) {
	let mut manifest = shared_version_manifest();
	manifest.changelogs[0].notes.sections[0].entries =
		vec!["- Added batching — café 🚀 日本語 ✨".to_string()];
	let mut source = cut_source();
	source.pull_requests.cut.status_banner = status_banner;
	let mut unbounded = source.clone();
	unbounded.pull_requests.max_body_chars = None;
	let untruncated = cohort_cut_request(&unbounded, &manifest, cohort).unwrap();
	assert_eq!(untruncated.body_truncation, None);
	let untruncated_chars = untruncated.body.chars().count();
	assert!(
		untruncated.body.len() > untruncated_chars,
		"non-ASCII release notes must make the byte length differ from the character count"
	);
	let expected_original_chars = untruncated_chars;
	let mut rejected = 0;
	let mut truncated = 0;

	for limit in 1..1_500 {
		source.pull_requests.max_body_chars = Some(limit);
		let request = match cohort_cut_request(&source, &manifest, cohort) {
			Ok(request) => request,
			Err(error) => {
				rejected += 1;
				assert_eq!(limit, rejected, "only the smallest limits are rejected");
				assert!(
					error
						.to_string()
						.contains(&format!("`max_body_chars = {limit}` cannot hold"))
				);
				continue;
			}
		};
		let body = &request.body;

		assert!(body.chars().count() <= limit, "limit {limit}: {body}");
		assert_eq!(
			parse_cohort_cut(&source, &request, cohort)
				.cut
				.cut_base_commit,
			CUT_BASE
		);
		assert_eq!(
			monochange_hosting::cohort::parse_cohort_metadata(body)
				.map(|metadata| metadata.cohort)
				.as_deref(),
			Some(cohort)
		);

		for marker in [
			monochange_hosting::cut::CUT_STATUS_START,
			monochange_hosting::cut::CUT_STATUS_END,
		] {
			assert_eq!(body.matches(marker).count(), usize::from(status_banner));
		}

		if let Some(truncation) = request.body_truncation {
			truncated += 1;
			assert_eq!(truncation.max_chars, limit);
			assert_eq!(truncation.original_chars, expected_original_chars);
			assert!(truncation.original_chars > limit);
		}
	}

	assert!(
		(300..1_000).contains(&rejected),
		"rejected {rejected} limits"
	);
	assert!(truncated > 0, "some limits must shorten the release notes");
}

#[test]
fn cohort_cut_bodies_stay_unbounded_without_a_provider_limit() {
	let mut source = cut_source();
	let mut manifest = shared_version_manifest();
	manifest.changelogs[0].notes.sections[0].entries = vec![format!("- {}", "n".repeat(70_000))];

	source.pull_requests.max_body_chars = Some(1_000_000);
	let github = cohort_cut_request(&source, &manifest, "backend").unwrap();
	assert!(github.body.chars().count() <= monochange_core::GITHUB_PULL_REQUEST_BODY_LIMIT);
	assert!(github.body_truncation.is_some());
	parse_cohort_cut(&source, &github, "backend");

	source.provider = SourceProvider::GitLab;
	source.pull_requests.max_body_chars = None;
	let gitlab = cohort_cut_request(&source, &manifest, "backend").unwrap();
	assert!(gitlab.body.chars().count() > 70_000);
	assert_eq!(gitlab.body_truncation, None);
	parse_cohort_cut(&source, &gitlab, "backend");
}

#[test]
fn cohort_cut_markers_stay_unique_when_release_notes_quote_them() {
	let source = cut_source();
	let mut manifest = shared_version_manifest();
	let mut foreign = source.clone();
	foreign.pull_requests.base = "attacker".to_string();
	let quoted = cohort_cut_request(&foreign, &manifest, "frontend")
		.unwrap()
		.body;
	manifest.changelogs[0].notes.sections[0].entries = vec![format!("- quoted {quoted}")];

	let request = cohort_cut_request(&source, &manifest, "backend").unwrap();
	let metadata = parse_cohort_cut(&source, &request, "backend");

	assert!(request.body.contains("- quoted"));
	assert_eq!(metadata.cut.base_branch, "main");
	assert_eq!(
		request
			.body
			.matches(monochange_hosting::cut::CUT_STATUS_START)
			.count(),
		1
	);
}

#[test]
fn rolling_cohorts_and_legacy_cuts_keep_their_requests() {
	let manifest = shared_version_manifest();
	let rolling = source_configuration(SourceProvider::GitHub);
	let backend = cohort_selector("backend");
	let build = |commit| {
		build_cohort_source_change_request(
			&rolling,
			&manifest,
			&backend,
			&BTreeMap::new(),
			None,
			commit,
		)
		.unwrap()
	};
	let request = build(None);

	assert_eq!(request, build(Some("ignored")));
	assert_eq!(request.base_branch, "main");
	assert_eq!(request.head_branch, "monochange/release/backend");
	assert!(!request.body.contains("monochange:cut-"));

	let mut legacy = cut_source();
	legacy.pull_requests.cut.branch_template = "release/{{ cut_id }}".to_string();
	let request = build_source_change_request_with_cut_base(&legacy, &manifest, Some(CUT_BASE));
	let expected = r#"<!-- monochange:cut-meta:start {"cut_id":"v2.0.0","base_branch":"main","cut_base_branch":"release/v2.0.0","head_branch":"monochange/release/v2.0.0","cut_base_commit":"0123456789abcdef0123456789abcdef01234567","targets":["sdk@2.0.0"]} monochange:cut-meta:end -->"#;

	assert_eq!(request.base_branch, "release/v2.0.0");
	assert_eq!(request.head_branch, "monochange/release/v2.0.0");
	assert!(
		request
			.body
			.starts_with(monochange_hosting::cut::CUT_STATUS_START)
	);
	assert!(request.body.ends_with(expected), "{}", request.body);
	assert!(!request.body.contains("cohort"));
}

#[test]
fn hosted_commit_idempotency_key_needs_run_environment() {
	// GitHub Actions exports these for every runner, so unset them before
	// asserting that no stable retry key exists outside a workflow run.
	temp_env::with_vars(
		[
			("GITHUB_REPOSITORY", None::<&str>),
			("GITHUB_RUN_ID", None),
			("GITHUB_RUN_ATTEMPT", None),
		],
		|| assert!(hosted_commit_idempotency_key().is_none()),
	);
}

#[test]
fn release_backend_parses_from_step_input_strings() {
	assert_eq!(
		"local".parse::<monochange_core::ReleaseBackend>().unwrap(),
		monochange_core::ReleaseBackend::Local
	);
	assert_eq!(
		"hosted".parse::<monochange_core::ReleaseBackend>().unwrap(),
		monochange_core::ReleaseBackend::Hosted
	);
	assert!("deploy".parse::<monochange_core::ReleaseBackend>().is_err());

	assert_eq!(
		"auto".parse::<monochange_core::HostedCommitAuth>().unwrap(),
		monochange_core::HostedCommitAuth::Auto
	);
	assert_eq!(
		"oidc".parse::<monochange_core::HostedCommitAuth>().unwrap(),
		monochange_core::HostedCommitAuth::Oidc
	);
	assert_eq!(
		"token"
			.parse::<monochange_core::HostedCommitAuth>()
			.unwrap(),
		monochange_core::HostedCommitAuth::Token
	);
	assert!(
		"password"
			.parse::<monochange_core::HostedCommitAuth>()
			.is_err()
	);
}

// ── Hosted release commit network and auth tests ──
use httpmock::MockServer;
use monochange_core::HostedCommitFile;

use crate::tests::TEST_ENV_LOCK;

fn hosted_request_fixture() -> HostedCommitRequest {
	HostedCommitRequest {
		provider: "github".to_string(),
		owner: "monochange".to_string(),
		repository: "monochange".to_string(),
		branch: "monochange/release/release".to_string(),
		base_branch: Some("main".to_string()),
		base_commit: "abc123".to_string(),
		subject: "chore(release): prepare release".to_string(),
		body: String::new(),
		files: vec![HostedCommitFile {
			path: "changelog.md".to_string(),
			content: Some("notes".to_string()),
		}],
		dry_run: false,
		idempotency_key: Some("monochange/monochange:1:1:CommitRelease".to_string()),
		tree: None,
		cut_base_branch: None,
		additional_parents: Vec::new(),
		allow_base_ancestor: false,
	}
}

#[tokio::test]
async fn send_hosted_commit_request_parses_success_response() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits")
			.header("Authorization", "Bearer monochange-token");
		then.status(200).json_body(serde_json::json!({
			"commit": "def456",
			"verified": true,
			"status": "completed",
		}));
	});
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);
	let response =
		send_hosted_commit_request(&hosted_request_fixture(), &options, "monochange-token")
			.await
			.unwrap_or_else(|error| panic!("send hosted commit request: {error}"));
	assert_eq!(response.commit.as_deref(), Some("def456"));
	assert!(response.verified);
	assert_eq!(response.status.as_deref(), Some("completed"));

	mock.assert();
}

#[tokio::test]
async fn send_hosted_commit_request_reports_http_errors() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits");
		then.status(503).body("app not configured");
	});
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);
	let error = send_hosted_commit_request(&hosted_request_fixture(), &options, "monochange-token")
		.await
		.expect_err("server error must fail");
	assert!(
		error.to_string().contains("503") && error.to_string().contains("app not configured"),
		"error should include status and body: {error}"
	);
}

#[tokio::test]
async fn send_hosted_commit_request_rejects_invalid_json() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits");
		then.status(200).body("<html>not json</html>");
	});
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);
	let error = send_hosted_commit_request(&hosted_request_fixture(), &options, "monochange-token")
		.await
		.expect_err("invalid JSON must fail");
	assert!(
		error.to_string().contains("invalid JSON"),
		"error should explain the response was invalid JSON: {error}"
	);
}

#[test]
fn build_hosted_commit_request_requires_github_repository_environment() {
	let root = git_repo_with_commit();
	let prepared = PreparedReleaseCommit {
		message: CommitMessage {
			subject: "subject".to_string(),
			body: None,
		},
		tracked_paths: Vec::new(),
	};
	let _env_lock = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	crate::tests::block_on_in_context(temp_env::async_with_vars(
		[("GITHUB_REPOSITORY", None::<&str>)],
		async {
			let error = build_hosted_commit_request(
				root.path(),
				&prepared,
				true,
				&hosted_commit_branches(
					None,
					"release",
					&monochange_core::cohort::CohortSelector::Default,
				),
			)
			.await
			.expect_err("missing GITHUB_REPOSITORY must fail");
			assert!(
				error.to_string().contains("GITHUB_REPOSITORY"),
				"error should name the missing env: {error}"
			);
		},
	));
}

// ── Hosted release auth tests (lock-protected env vars only) ──
fn with_test_env_lock<T>(action: impl FnOnce() -> T) -> T {
	let _env_lock = TEST_ENV_LOCK
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	action()
}

#[test]
fn hosted_bearer_token_reads_monochange_token_secret() {
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Token,
					None,
					None,
				);
				let token = hosted_commit_bearer_token(&options)
					.await
					.unwrap_or_else(|error| panic!("bearer token: {error}"));
				assert_eq!(token, "monochange-token");
			},
		));
	});
}

#[test]
fn hosted_bearer_token_auto_falls_back_without_oidc_environment() {
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Auto,
					None,
					None,
				);
				let token = hosted_commit_bearer_token(&options)
					.await
					.unwrap_or_else(|error| panic!("bearer token: {error}"));
				assert_eq!(token, "monochange-token");
			},
		));
	});
}

#[test]
fn hosted_bearer_token_errors_without_any_credentials() {
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", None::<&str>),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Token,
					None,
					None,
				);
				let error = hosted_commit_bearer_token(&options)
					.await
					.expect_err("missing credentials must fail");
				assert!(
					error.to_string().contains("MONOCHANGE_TOKEN"),
					"error should name the missing secret: {error}"
				);
			},
		));
	});
}

#[test]
fn hosted_oidc_token_requests_configured_audience() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/oidc")
			.query_param("audience", "monochange.dev")
			.header("Authorization", "Bearer runner-token");
		then.status(200)
			.json_body(serde_json::json!({ "value": "oidc-jwt" }));
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				(
					"ACTIONS_ID_TOKEN_REQUEST_URL",
					Some(server.url("/oidc").as_str()),
				),
				("ACTIONS_ID_TOKEN_REQUEST_TOKEN", Some("runner-token")),
				("MONOCHANGE_TOKEN", None::<&str>),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Auto,
					None,
					None,
				);
				let token = hosted_commit_bearer_token(&options)
					.await
					.unwrap_or_else(|error| panic!("bearer token: {error}"));
				assert_eq!(token, "oidc-jwt");
			},
		));
	});
	mock.assert();
}

#[test]
fn hosted_oidc_token_errors_without_runner_environment() {
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
				("ACTIONS_ID_TOKEN_REQUEST_TOKEN", None::<&str>),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Oidc,
					None,
					None,
				);
				let error = hosted_commit_bearer_token(&options)
					.await
					.expect_err("oidc mode without runner env must fail");
				assert!(
					error.to_string().contains("ACTIONS_ID_TOKEN_REQUEST_URL"),
					"error should name the missing env: {error}"
				);
			},
		));
	});
}

#[test]
fn hosted_oidc_token_reports_error_statuses() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::GET).path("/oidc");
		then.status(403);
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				(
					"ACTIONS_ID_TOKEN_REQUEST_URL",
					Some(server.url("/oidc").as_str()),
				),
				("ACTIONS_ID_TOKEN_REQUEST_TOKEN", Some("runner-token")),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Oidc,
					None,
					None,
				);
				let error = hosted_commit_bearer_token(&options)
					.await
					.expect_err("oidc endpoint error must fail");
				assert!(
					error.to_string().contains("403"),
					"error should include the status: {error}"
				);
				assert!(
					error.to_string().contains("id-token: write"),
					"a client error should point at the job permission: {error}"
				);
			},
		));
	});
}

#[test]
fn send_hosted_commit_request_reports_connection_failures() {
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		// Port 9 (discard) on localhost refuses connections without a listener.
		Some("http://127.0.0.1:9"),
		None,
	);
	let error = crate::tests::block_on_in_context(send_hosted_commit_request(
		&hosted_request_fixture(),
		&options,
		"monochange-token",
	))
	.expect_err("unreachable host must fail");
	assert!(
		error
			.to_string()
			.contains("hosted CommitRelease request failed"),
		"error should explain the request failure: {error}"
	);
}

#[test]
fn hosted_commit_file_reports_unreadable_paths() {
	let root = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	// A directory cannot be read as a file, so the read must fail loudly.
	std::fs::create_dir(root.path().join("not-a-file.md"))
		.unwrap_or_else(|error| panic!("create dir: {error}"));
	let error = hosted_commit_file(root.path(), std::path::Path::new("not-a-file.md"))
		.expect_err("directory read must fail");
	assert!(
		error.to_string().contains("read hosted commit file"),
		"error should name the unreadable path: {error}"
	);
}

#[test]
fn hosted_oidc_token_errors_without_request_token() {
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				(
					"ACTIONS_ID_TOKEN_REQUEST_URL",
					Some("http://127.0.0.1:9/oidc"),
				),
				("ACTIONS_ID_TOKEN_REQUEST_TOKEN", None::<&str>),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Oidc,
					None,
					None,
				);
				let error = hosted_commit_bearer_token(&options)
					.await
					.expect_err("oidc mode without the request token must fail");
				assert!(
					error.to_string().contains("ACTIONS_ID_TOKEN_REQUEST_TOKEN"),
					"error should name the missing env: {error}"
				);
			},
		));
	});
}

#[test]
fn hosted_oidc_token_reports_connection_failures() {
	let error = crate::tests::block_on_in_context(request_github_actions_oidc_token(
		"http://127.0.0.1:9/oidc",
		"runner-token",
		&[std::time::Duration::ZERO],
		"CommitRelease",
	))
	.expect_err("unreachable oidc endpoint must fail");
	let message = error.to_string();
	assert!(
		message.contains("OIDC token request failed after 2 attempts"),
		"error should explain the oidc request failure: {message}"
	);
	assert!(
		message.contains("rerun the job"),
		"error should say what to do: {message}"
	);
}

#[test]
fn hosted_oidc_token_retries_server_errors() {
	let server = MockServer::start();
	let unavailable = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/oidc")
			.header("Authorization", "Bearer runner-token");
		then.status(503);
	});
	let error = crate::tests::block_on_in_context(request_github_actions_oidc_token(
		&server.url("/oidc"),
		"runner-token",
		&[std::time::Duration::ZERO, std::time::Duration::ZERO],
		"CommitRelease",
	))
	.expect_err("an endpoint that stays unavailable must fail");
	unavailable.assert_calls(3);
	let message = error.to_string();
	assert!(
		message.contains("status 503 Service Unavailable after 3 attempts"),
		"error should report the status and the attempts: {message}"
	);
	assert!(
		message.contains("GitHub outage"),
		"error should blame GitHub rather than the workspace: {message}"
	);
}

#[test]
fn hosted_oidc_token_retries_rate_limits() {
	let server = MockServer::start();
	let limited = server.mock(|when, then| {
		when.method(httpmock::Method::GET).path("/oidc");
		then.status(429);
	});
	let error = crate::tests::block_on_in_context(request_github_actions_oidc_token(
		&server.url("/oidc"),
		"runner-token",
		&[std::time::Duration::ZERO],
		"CommitRelease",
	))
	.expect_err("an endpoint that stays rate limited must fail");
	limited.assert_calls(2);
	let message = error.to_string();
	assert!(
		message.contains("was still rate limited after 2 attempts"),
		"error should say the request was rate limited: {message}"
	);
	assert!(
		message.contains("rerun the job in a few minutes"),
		"error should say what to do: {message}"
	);
}

#[test]
fn hosted_oidc_token_recovers_after_a_server_error() {
	use std::io::Read;
	use std::io::Write;

	// httpmock answers every request the same way, so a raw listener serves
	// one 503 and then the token, closing each connection between them.
	let listener =
		std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("bind: {error}"));
	let address = listener
		.local_addr()
		.unwrap_or_else(|error| panic!("address: {error}"));
	let server = std::thread::spawn(move || {
		let body = r#"{"value":"oidc-jwt"}"#;
		let responses = [
			"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
				.to_string(),
			format!(
				"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
				 Connection: close\r\n\r\n{body}",
				body.len()
			),
		];
		for response in responses {
			let (mut stream, _) = listener
				.accept()
				.unwrap_or_else(|error| panic!("accept: {error}"));
			let mut request = [0_u8; 4096];
			let _ = stream.read(&mut request);
			stream
				.write_all(response.as_bytes())
				.unwrap_or_else(|error| panic!("write: {error}"));
		}
	});
	let token = crate::tests::block_on_in_context(request_github_actions_oidc_token(
		&format!("http://{address}/oidc"),
		"runner-token",
		&[std::time::Duration::ZERO],
		"CommitRelease",
	))
	.unwrap_or_else(|error| panic!("token after one retry: {error}"));
	assert_eq!(token, "oidc-jwt");
	server
		.join()
		.unwrap_or_else(|_| panic!("server thread panicked"));
}

#[test]
fn hosted_oidc_token_rejects_invalid_payloads() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::GET).path("/oidc");
		then.status(200).body("<html>not json</html>");
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				(
					"ACTIONS_ID_TOKEN_REQUEST_URL",
					Some(server.url("/oidc").as_str()),
				),
				("ACTIONS_ID_TOKEN_REQUEST_TOKEN", Some("runner-token")),
			],
			async {
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Oidc,
					None,
					None,
				);
				let error = hosted_commit_bearer_token(&options)
					.await
					.expect_err("non-json oidc payload must fail");
				assert!(
					error
						.to_string()
						.contains("OIDC token response was invalid"),
					"error should explain the invalid payload: {error}"
				);
			},
		));
	});
}

// ── Hosted release request endpoint tests ──
fn hosted_change_request_fixture() -> SourceChangeRequest {
	SourceChangeRequest {
		provider: monochange_core::SourceProvider::GitHub,
		repository: "acme/actions".to_string(),
		owner: "acme".to_string(),
		repo: "actions".to_string(),
		base_branch: "main".to_string(),
		head_branch: "monochange/release/release".to_string(),
		title: "chore(release): prepare release".to_string(),
		body: "## Prepared release".to_string(),
		labels: vec!["release".to_string()],
		auto_merge: true,
		commit_message: CommitMessage {
			subject: "chore(release): prepare release".to_string(),
			body: None,
		},
		body_truncation: None,
	}
}

fn hosted_request_options(server: &MockServer) -> HostedCommitOptions {
	resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	)
}

#[test]
fn hosted_release_request_result_reports_created_pull_requests() {
	let server = MockServer::start();
	let mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-requests")
			.header("Authorization", "Bearer monochange-token")
			.body_includes("\"title\":\"chore(release): prepare release\"")
			.body_includes("\"labels\":[\"release\"]");
		then.status(200).json_body(serde_json::json!({
			"number": 42,
			"operation": "created",
			"url": "https://github.com/acme/actions/pull/42",
		}));
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = hosted_request_options(&server);
				let result = hosted_release_request_result(
					false,
					&options,
					&hosted_change_request_fixture(),
					&[std::path::PathBuf::from("crates/core/CHANGELOG.md")],
				)
				.await
				.unwrap_or_else(|error| panic!("hosted release request: {error}"));
				assert_eq!(
					result,
					"acme/actions #42 (created) via monochange app".to_string()
				);
			},
		));
	});
	mock.assert();
}

#[test]
fn hosted_release_request_result_reports_missing_outcome_fields() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-requests");
		then.status(200).json_body(serde_json::json!({
			"head_branch": "monochange/release/release",
		}));
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = hosted_request_options(&server);
				let result = hosted_release_request_result(
					false,
					&options,
					&hosted_change_request_fixture(),
					&[],
				)
				.await
				.unwrap_or_else(|error| panic!("hosted release request: {error}"));
				assert_eq!(
					result,
					"acme/actions (no pull request) via monochange app".to_string()
				);
			},
		));
	});
}

#[test]
fn hosted_release_request_result_reports_http_errors() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-requests");
		then.status(503).body("app not configured");
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = hosted_request_options(&server);
				let error = hosted_release_request_result(
					false,
					&options,
					&hosted_change_request_fixture(),
					&[],
				)
				.await
				.expect_err("server error must fail");
				assert!(
					error.to_string().contains("503")
						&& error.to_string().contains("app not configured"),
					"error should include status and body: {error}"
				);
			},
		));
	});
}

#[test]
fn hosted_release_request_result_reports_invalid_json() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-requests");
		then.status(200).body("<html>not json</html>");
	});
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = hosted_request_options(&server);
				let error = hosted_release_request_result(
					false,
					&options,
					&hosted_change_request_fixture(),
					&[],
				)
				.await
				.expect_err("invalid JSON must fail");
				assert!(
					error.to_string().contains("invalid JSON"),
					"error should explain the invalid payload: {error}"
				);
			},
		));
	});
}

#[test]
fn hosted_release_request_result_dry_run_reports_without_network() {
	let options =
		resolve_hosted_commit_options(monochange_core::HostedCommitAuth::Token, None, None);
	let result = crate::tests::block_on_in_context(hosted_release_request_result(
		true,
		&options,
		&hosted_change_request_fixture(),
		&[],
	))
	.unwrap_or_else(|error| panic!("dry-run hosted release request: {error}"));
	assert!(
		result.starts_with("dry-run acme/actions monochange/release/release -> main"),
		"dry-run summary keeps the repository and branches: {result}"
	);
}

#[test]
fn hosted_release_request_result_reports_connection_failures() {
	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				// Port 9 (discard) on loopback refuses connections.
				let options = resolve_hosted_commit_options(
					monochange_core::HostedCommitAuth::Token,
					Some("http://127.0.0.1:9"),
					None,
				);
				let error = hosted_release_request_result(
					false,
					&options,
					&hosted_change_request_fixture(),
					&[],
				)
				.await
				.expect_err("unreachable hosted app must fail");
				assert!(
					error
						.to_string()
						.contains("hosted OpenReleaseRequest request failed"),
					"error should explain the request failure: {error}"
				);
			},
		));
	});
}

#[test]
fn hosted_commit_sync_release_supports_dry_run_and_merge_pr_additional_parents() {
	let root = git_repo_with_commit();
	fs::write(root.path().join("CHANGELOG.md"), "## 1.1.0\n\n- Synced\n").expect("write changelog");
	let mut source = source_configuration(SourceProvider::GitHub);
	source.owner = "acme".to_string();
	source.repo = "actions".to_string();

	let report = crate::release_cut::SyncReleaseReport {
		mode: monochange_core::SyncMode::MergePr,
		status: "completed".to_string(),
		dry_run: false,
		cut_id: Some("v1.1.0".to_string()),
		synced_tags: vec!["v1.1.0".to_string()],
		synced_commits: vec!["1111111111111111111111111111111111111111".to_string()],
		deleted_changesets: Vec::new(),
		updated_changelogs: vec![PathBuf::from("CHANGELOG.md")],
		synced_record_paths: Vec::new(),
		updated_manifests: Vec::new(),
		changed_files: vec![PathBuf::from("CHANGELOG.md")],
		..Default::default()
	};
	let request = SourceChangeRequest {
		head_branch: "monochange/sync-release".to_string(),
		base_branch: "main".to_string(),
		title: "chore(release): sync v1.1.0".to_string(),
		body: "sync body".to_string(),
		labels: vec!["release".to_string()],
		auto_merge: false,
		commit_message: CommitMessage {
			subject: "chore(release): sync v1.1.0".to_string(),
			body: Some("Synced release metadata".to_string()),
		},
		..hosted_change_request_fixture()
	};

	let dry_options =
		resolve_hosted_commit_options(monochange_core::HostedCommitAuth::Token, None, None);
	let dry_report = crate::tests::block_on_in_context(hosted_commit_sync_release(
		root.path(),
		true,
		&source,
		&report,
		&request,
		false,
		&dry_options,
	))
	.unwrap_or_else(|error| panic!("dry-run hosted sync commit: {error}"));
	assert!(dry_report.dry_run);
	assert_eq!(dry_report.status, "dry_run");
	assert_eq!(dry_report.commit, None);
	assert_eq!(dry_report.verified, None);
	assert_eq!(
		dry_report.tracked_paths,
		vec![PathBuf::from("CHANGELOG.md")]
	);

	let server = MockServer::start();
	let commit_mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits")
			.header("Authorization", "Bearer monochange-token")
			.json_body_includes(
				r#"{"allow_base_ancestor":true,"additional_parents":["1111111111111111111111111111111111111111"]}"#,
			);
		then.status(200).json_body(serde_json::json!({
			"commit": "2222222222222222222222222222222222222222",
			"verified": true,
			"status": "completed",
		}));
	});

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("MONOCHANGE_TOKEN", Some("monochange-token")),
				("GITHUB_TOKEN", None::<&str>),
				("GH_TOKEN", None::<&str>),
				("ACTIONS_ID_TOKEN_REQUEST_URL", None::<&str>),
			],
			async {
				let options = hosted_request_options(&server);
				let live_report = hosted_commit_sync_release(
					root.path(),
					false,
					&source,
					&report,
					&request,
					false,
					&options,
				)
				.await
				.unwrap_or_else(|error| panic!("live hosted sync commit: {error}"));
				assert!(!live_report.dry_run);
				assert_eq!(live_report.status, "completed");
				assert_eq!(
					live_report.commit.as_deref(),
					Some("2222222222222222222222222222222222222222")
				);
				assert_eq!(live_report.verified, Some(true));
			},
		));
	});
	commit_mock.assert();
}

#[test]
fn cut_source_helpers_dispatch_github_and_fallback_for_other_providers() {
	let gitlab = source_configuration(SourceProvider::GitLab);
	let active_pr = monochange_core::ActiveCutPullRequest {
		number: 10,
		head_branch: "monochange/release/v1.0.0".to_string(),
		base_branch: "release/v1.0.0".to_string(),
		title: "release".to_string(),
		body: "body".to_string(),
		url: "https://gitlab.com/acme/actions/-/merge_requests/10".to_string(),
		head_sha: Some("abc".to_string()),
	};
	let request = hosted_change_request_fixture();

	crate::tests::block_on_in_context(async {
		assert!(
			publish_pushed_source_change_request(&gitlab, &request, "abc")
				.await
				.expect_err("gitlab pushed cut PR unsupported")
				.to_string()
				.contains("not yet supported")
		);
		assert_eq!(
			lookup_latest_green_commit_for_source(&gitlab, "main")
				.await
				.unwrap(),
			None
		);
		assert_eq!(
			find_active_cut_pull_request_for_source(&gitlab)
				.await
				.unwrap(),
			None
		);
		assert!(
			update_cut_pull_request_banner_for_source(&gitlab, &active_pr, "banner")
				.await
				.expect_err("gitlab cut banner unsupported")
				.to_string()
				.contains("not yet supported")
		);
		supersede_cut_pull_request_for_source(&gitlab, 10, 11, "https://example.com/11")
			.await
			.unwrap();
		assert!(
			!delete_cut_branch_for_source(&gitlab, "release/v1.0.0")
				.await
				.unwrap()
		);
	});

	let server = MockServer::start();
	let mut github = source_configuration(SourceProvider::GitHub);
	github.api_url = Some(server.base_url());
	let comment_mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST).path(format!(
			"/repos/{}/{}/issues/10/comments",
			github.owner, github.repo
		));
		then.status(201).json_body(serde_json::json!({ "id": 1 }));
	});
	let close_mock = server.mock(|when, then| {
		when.method(httpmock::Method::PATCH)
			.path(format!("/repos/{}/{}/pulls/10", github.owner, github.repo));
		then.status(200)
			.json_body(serde_json::json!({ "number": 10 }));
	});
	let delete_mock = server.mock(|when, then| {
		when.method(httpmock::Method::DELETE).path(format!(
			"/repos/{}/{}/git/refs/heads/release/v1.0.0",
			github.owner, github.repo
		));
		then.status(204);
	});

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[("GITHUB_TOKEN", Some("test-token"))],
			async {
				supersede_cut_pull_request_for_source(&github, 10, 11, "https://example.com/11")
					.await
					.unwrap_or_else(|error| panic!("supersede github PR: {error}"));
				assert!(
					delete_cut_branch_for_source(&github, "release/v1.0.0")
						.await
						.unwrap_or_else(|error| panic!("delete github cut branch: {error}"))
				);
			},
		));
	});
	comment_mock.assert();
	close_mock.assert();
	delete_mock.assert();
}

fn load_frozen_release_record_schema(version: &str) -> serde_json::Value {
	let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
		"../../docs/src/schemas/release-record.v{version}.schema.json"
	));
	serde_json::from_str(
		&fs::read_to_string(&path)
			.unwrap_or_else(|error| panic!("read schema {}: {error}", path.display())),
	)
	.unwrap_or_else(|error| panic!("parse schema {}: {error}", path.display()))
}

fn assert_matches_release_record_schema_contract(value: &serde_json::Value, version: &str) {
	let schema = load_frozen_release_record_schema(version);
	let properties = schema["properties"]
		.as_object()
		.expect("schema properties object");
	let required = schema["required"]
		.as_array()
		.expect("schema required array");
	let object = value.as_object().expect("release record JSON object");

	assert_eq!(
		object
			.get("schema_version")
			.and_then(serde_json::Value::as_str),
		Some(version),
		"expected durable release record schema_version `{version}`"
	);
	for field in required {
		let field_name = field.as_str().expect("required field name");
		assert!(
			object.contains_key(field_name),
			"missing required field `{field_name}` for v{version} schema"
		);
	}
	for key in object.keys() {
		assert!(
			properties.contains_key(key),
			"unexpected property `{key}` not allowed by frozen v{version} schema (additionalProperties: false)"
		);
	}
}

#[test]
fn durable_release_record_writes_v0_12_compatible_output_for_normal_and_cut_legacy_releases() {
	let tmp = tempdir().unwrap();
	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");

	// Internal representation stays at current schema version (0.13).
	let internal = build_release_record(None, &manifest);
	assert_eq!(
		internal.schema_version,
		monochange_core::RELEASE_RECORD_SCHEMA_VERSION
	);

	// Normal legacy release writes v0.12-compatible durable JSON without cohort fields.
	let normal_path = write_release_record_file(tmp.path(), None, &manifest).unwrap();
	let normal_json = fs::read_to_string(&normal_path).unwrap();
	let normal_value: serde_json::Value = serde_json::from_str(&normal_json).unwrap();
	assert_matches_release_record_schema_contract(
		&normal_value,
		LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION,
	);
	assert!(normal_value.get("cohort").is_none());
	assert!(normal_value.get("handoff_changesets").is_none());
	assert!(normal_value.get("cut_base_commit").is_none());
	// Commit-time validation accepts the v0.12-compatible file without rewrite.
	validate_release_record_file(tmp.path(), None, &manifest, false).unwrap();
	// Current v0.13 readers migrate 0.12 -> 0.13 cleanly in memory.
	let parsed_normal =
		monochange_core::cohort::parse_cohort_release_record_json(&normal_json).unwrap();
	assert_eq!(
		parsed_normal.record.schema_version,
		monochange_core::RELEASE_RECORD_SCHEMA_VERSION
	);
	assert_eq!(parsed_normal.cohort, None);
	assert!(parsed_normal.handoff_changesets.is_empty());

	// Cut legacy release writes v0.12-compatible durable JSON with cut_base_commit.
	let cut_tmp = tempdir().unwrap();
	let cut_path = write_release_record_file_with_cut_base(
		cut_tmp.path(),
		None,
		&manifest,
		Some("deadbeef1234567890"),
	)
	.unwrap();
	let cut_json = fs::read_to_string(&cut_path).unwrap();
	let cut_value: serde_json::Value = serde_json::from_str(&cut_json).unwrap();
	assert_matches_release_record_schema_contract(
		&cut_value,
		LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION,
	);
	assert_eq!(
		cut_value
			.get("cut_base_commit")
			.and_then(serde_json::Value::as_str),
		Some("deadbeef1234567890")
	);
	assert!(cut_value.get("cohort").is_none());
	assert!(cut_value.get("handoff_changesets").is_none());
	validate_release_record_file(cut_tmp.path(), None, &manifest, false).unwrap();
	let parsed_cut = monochange_core::cohort::parse_cohort_release_record_json(&cut_json).unwrap();
	assert_eq!(
		parsed_cut.record.cut_base_commit.as_deref(),
		Some("deadbeef1234567890")
	);
	assert_eq!(
		parsed_cut.record.schema_version,
		monochange_core::RELEASE_RECORD_SCHEMA_VERSION
	);
}

#[test]
fn durable_release_record_never_relabels_cohort_or_handoff_payloads_as_v0_12() {
	let manifest = minimal_manifest_with_target("pkg-a", "1.0.0");
	let base = build_release_record(None, &manifest);
	let v0_12_schema =
		load_frozen_release_record_schema(LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION);
	let v0_12_properties = v0_12_schema["properties"]
		.as_object()
		.expect("v0.12 schema properties");

	// Legacy shape emits 0.12 even if internal schema_version is 0.13.
	let legacy_json = serialize_durable_release_record(&base).unwrap();
	let legacy_value: serde_json::Value = serde_json::from_str(&legacy_json).unwrap();
	assert_matches_release_record_schema_contract(
		&legacy_value,
		LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION,
	);

	// Cohort payload always emits 0.13 even if caller sets schema_version to 0.12.
	let mut cohort_base = base.clone();
	cohort_base.schema_version = LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION.to_string();
	let cohort_record = monochange_core::cohort::CohortReleaseRecord {
		record: cohort_base,
		cohort: Some("backend".to_string()),
		handoff_changesets: Vec::new(),
	};
	let cohort_json = serialize_durable_cohort_release_record(&cohort_record).unwrap();
	let cohort_value: serde_json::Value = serde_json::from_str(&cohort_json).unwrap();
	assert_matches_release_record_schema_contract(
		&cohort_value,
		monochange_core::RELEASE_RECORD_SCHEMA_VERSION,
	);
	assert_eq!(
		cohort_value
			.get("cohort")
			.and_then(serde_json::Value::as_str),
		Some("backend")
	);
	assert!(cohort_value.get("handoff_changesets").is_none());
	assert!(!v0_12_properties.contains_key("cohort"));
	let parsed_cohort =
		monochange_core::cohort::parse_cohort_release_record_json(&cohort_json).unwrap();
	assert_eq!(parsed_cohort.cohort.as_deref(), Some("backend"));
	assert!(parsed_cohort.handoff_changesets.is_empty());

	// Handoff-only payload (default cohort) also emits 0.13 and is never relabeled 0.12.
	let mut handoff_base = base;
	handoff_base.schema_version = LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION.to_string();
	let handoff_record = monochange_core::cohort::CohortReleaseRecord {
		record: handoff_base,
		cohort: None,
		handoff_changesets: vec![".changeset/handoff-mobile.md".to_string()],
	};
	let handoff_json = serialize_durable_cohort_release_record(&handoff_record).unwrap();
	let handoff_value: serde_json::Value = serde_json::from_str(&handoff_json).unwrap();
	assert_matches_release_record_schema_contract(
		&handoff_value,
		monochange_core::RELEASE_RECORD_SCHEMA_VERSION,
	);
	assert!(handoff_value.get("cohort").is_none());
	assert_eq!(
		handoff_value["handoff_changesets"],
		serde_json::json!([".changeset/handoff-mobile.md"])
	);
	assert!(!v0_12_properties.contains_key("handoff_changesets"));
	let parsed_handoff =
		monochange_core::cohort::parse_cohort_release_record_json(&handoff_json).unwrap();
	assert_eq!(parsed_handoff.cohort, None);
	assert_eq!(
		parsed_handoff.handoff_changesets,
		vec![".changeset/handoff-mobile.md".to_string()]
	);

	// Future-version rejection stays strictly intact (0.14 is rejected).
	let mut future_value = handoff_value;
	future_value["schema_version"] = serde_json::json!("0.14");
	let future_err = monochange_core::cohort::parse_cohort_release_record_json(
		&serde_json::to_string(&future_value).unwrap(),
	)
	.expect_err("future schema_version 0.14 must still be rejected");
	assert!(matches!(
		future_err,
		monochange_core::ReleaseRecordError::UnsupportedSchemaVersionValue(version) if version == "0.14"
	));
}

#[test]
fn cohort_release_records_and_deduplication_stay_isolated_per_cohort() {
	let tmp = tempdir().unwrap();
	let root = tmp.path();
	let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
	let sdk = monochange_core::cohort::CohortSelector::named("sdk").unwrap();
	let default_cohort = monochange_core::cohort::CohortSelector::Default;

	let backend_manifest = minimal_manifest_with_target("api", "1.1.0");
	let backend_paths = ReleasePaths::from_manifest_for_cohort(root, &backend_manifest, &backend);
	assert!(
		backend_paths
			.relative
			.to_string_lossy()
			.starts_with(".monochange/releases/backend-"),
		"named cohort record path must be cohort-prefixed: {:?}",
		backend_paths.relative
	);

	let handoffs = [PathBuf::from(".changeset/handoff-1.md")];
	let backend_record_path = write_release_record_file_for_cohort(
		root,
		None,
		&backend_manifest,
		&backend,
		&handoffs,
		None,
	)
	.unwrap();
	let backend_record: serde_json::Value =
		serde_json::from_str(&fs::read_to_string(&backend_record_path).unwrap()).unwrap();
	assert_eq!(backend_record["schema_version"], "0.13");
	assert_eq!(backend_record["cohort"], "backend");
	assert_eq!(
		backend_record["handoff_changesets"],
		serde_json::json!([".changeset/handoff-1.md"])
	);
	validate_release_record_file_for_cohort(root, None, &backend_manifest, &backend, &[], false)
		.expect_err("the record lists a hand-off the prepared release did not write");
	validate_release_record_file_for_cohort(
		root,
		None,
		&backend_manifest,
		&backend,
		&handoffs,
		false,
	)
	.unwrap();

	// Same target id/version in `sdk` writes to `sdk-<hash>` and does NOT deduplicate `backend`'s record!
	let sdk_record_path =
		write_release_record_file_for_cohort(root, None, &backend_manifest, &sdk, &[], None)
			.unwrap();
	assert_ne!(backend_record_path, sdk_record_path);
	assert!(
		backend_record_path.is_file(),
		"writing sdk record must not delete backend's record"
	);
	assert!(sdk_record_path.is_file());

	// Default cohort uses unprefixed `<hash>` and schema `0.12` without `cohort`.
	let default_record_path = write_release_record_file_for_cohort(
		root,
		None,
		&backend_manifest,
		&default_cohort,
		&[],
		None,
	)
	.unwrap();
	let default_record: serde_json::Value =
		serde_json::from_str(&fs::read_to_string(&default_record_path).unwrap()).unwrap();
	assert_eq!(default_record["schema_version"], "0.12");
	assert!(default_record.get("cohort").is_none());
	assert!(backend_record_path.is_file());
	assert!(sdk_record_path.is_file());

	// Manifest JSON includes `cohort` only for named cohorts.
	let named_json: serde_json::Value = serde_json::from_str(
		&render_release_manifest_json_for_cohort(OutputFormat::Json, &backend_manifest, &backend)
			.unwrap(),
	)
	.unwrap();
	assert_eq!(named_json["cohort"], "backend");
	let default_json: serde_json::Value = serde_json::from_str(
		&render_release_manifest_json_for_cohort(
			OutputFormat::Json,
			&backend_manifest,
			&default_cohort,
		)
		.unwrap(),
	)
	.unwrap();
	assert!(default_json.get("cohort").is_none());
}

#[test]
fn find_active_cohort_cut_pull_request_for_source_routes_github_and_skips_other_providers() {
	let backend = monochange_core::cohort::CohortSelector::named("backend").unwrap();
	let sdk = monochange_core::cohort::CohortSelector::named("sdk").unwrap();
	let default = monochange_core::cohort::CohortSelector::Default;

	let gitlab = source_configuration(SourceProvider::GitLab);
	crate::tests::block_on_in_context(async {
		assert_eq!(
			find_active_cohort_cut_pull_request_for_source(&gitlab, &backend)
				.await
				.unwrap(),
			None
		);
	});

	let server = MockServer::start();
	let mut github = source_configuration(SourceProvider::GitHub);
	github.api_url = Some(server.base_url());
	github.pull_requests.strategy = monochange_core::ReleasePullRequestStrategy::Cut;
	github.pull_requests.cut.branch_template = "release/{{ cohort }}/{{ cut_id }}".to_string();

	let commit_sha = "1111111111111111111111111111111111111111";
	let repo = format!("{}/{}", github.owner, github.repo);
	let default_meta = monochange_hosting::cut::render_cohort_cut_metadata_comment(
		&monochange_hosting::cut::CohortCutMetadata {
			cut: monochange_hosting::cut::CutMetadata {
				cut_id: "v1.0.1".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: "release/default/v1.0.1".to_string(),
				head_branch: "monochange/release/v1.0.1".to_string(),
				cut_base_commit: commit_sha.to_string(),
				release_commit: None,
				targets: vec!["cli@1.0.1".to_string()],
			},
			cohort: None,
		},
	);
	let backend_meta = monochange_hosting::cut::render_cohort_cut_metadata_comment(
		&monochange_hosting::cut::CohortCutMetadata {
			cut: monochange_hosting::cut::CutMetadata {
				cut_id: "v1.0.1".to_string(),
				base_branch: "main".to_string(),
				cut_base_branch: "release/backend/v1.0.1".to_string(),
				head_branch: "monochange/release/backend/v1.0.1".to_string(),
				cut_base_commit: commit_sha.to_string(),
				release_commit: None,
				targets: vec!["api@1.0.1".to_string()],
			},
			cohort: Some(monochange_core::cohort::CohortId::new("backend").unwrap()),
		},
	);

	let pulls_mock = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path(format!("/repos/{}/{}/pulls", github.owner, github.repo))
			.query_param("state", "open")
			.query_param("sort", "created")
			.query_param("direction", "asc");
		then.status(200).json_body(serde_json::json!([
			{
				"number": 10,
				"state": "open",
				"title": "chore(release): prepare release v1.0.1",
				"body": format!("## Default cut\n\n{default_meta}"),
				"html_url": format!("https://github.com/{repo}/pull/10"),
				"head": {
					"ref": "monochange/release/v1.0.1",
					"sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
					"repo": { "full_name": repo }
				},
				"base": {
					"ref": "release/default/v1.0.1",
					"sha": commit_sha,
					"repo": { "full_name": repo }
				}
			},
			{
				"number": 20,
				"state": "open",
				"title": "chore(release): prepare release v1.0.1 (backend)",
				"body": format!("## Backend cut\n\n{backend_meta}"),
				"html_url": format!("https://github.com/{repo}/pull/20"),
				"head": {
					"ref": "monochange/release/backend/v1.0.1",
					"sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
					"repo": { "full_name": repo }
				},
				"base": {
					"ref": "release/backend/v1.0.1",
					"sha": commit_sha,
					"repo": { "full_name": repo }
				}
			}
		]));
	});

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[("GITHUB_TOKEN", Some("test-token"))],
			async {
				let found_backend =
					find_active_cohort_cut_pull_request_for_source(&github, &backend)
						.await
						.unwrap()
						.expect("backend cut PR");
				assert_eq!(found_backend.number, 20);
				assert_eq!(
					found_backend.head_branch,
					"monochange/release/backend/v1.0.1"
				);

				let found_default =
					find_active_cohort_cut_pull_request_for_source(&github, &default)
						.await
						.unwrap()
						.expect("default cut PR");
				assert_eq!(found_default.number, 10);
				assert_eq!(found_default.head_branch, "monochange/release/v1.0.1");

				assert_eq!(
					find_active_cohort_cut_pull_request_for_source(&github, &sdk)
						.await
						.unwrap(),
					None
				);
			},
		));
	});

	pulls_mock.assert_calls(3);
}

fn commit_test_context(root: &Path, dry_run: bool, cut_base_commit: Option<String>) -> CliContext {
	let cut_context = crate::release_cut::CutExecutionContext {
		cut_base_commit,
		..Default::default()
	};
	CliContext {
		root: root.to_path_buf(),
		dry_run,
		quiet: true,
		show_diff: false,
		output_format: OutputFormat::Json,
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
		cut_context,
		step_outputs: BTreeMap::new(),
		command_logs: Vec::new(),
		command_results: Vec::new(),
	}
}

fn commit_test_manifest(tag_name: &str, version: &str) -> ReleaseManifest {
	let mut manifest = shared_version_manifest();
	manifest.version = Some(version.to_string());
	manifest.release_targets[0].version = version.to_string();
	manifest.release_targets[0].tag_name = tag_name.to_string();
	manifest.changed_files = vec![PathBuf::from("changelog.md")];
	manifest.changelogs.clear();
	manifest.deleted_changesets.clear();
	manifest
}

fn git_branch_exists(root: &Path, branch: &str) -> bool {
	std::process::Command::new("git")
		.args([
			"show-ref",
			"--verify",
			"--quiet",
			&format!("refs/heads/{branch}"),
		])
		.current_dir(root)
		.status()
		.is_ok_and(|status| status.success())
}

#[allow(clippy::too_many_arguments)]
async fn preflight_and_commit_local(
	root: &Path,
	context: &CliContext,
	source: Option<&SourceConfiguration>,
	manifest: &ReleaseManifest,
	scope: ReleaseCommitScope<'_>,
	no_verify: bool,
	update_release_json: bool,
	stage_all: bool,
) -> MonochangeResult<CommitReleaseReport> {
	let plan = preflight_release_commit(root, context, source, manifest, scope).await?;
	commit_release_for_cohort(
		root,
		context,
		source,
		manifest,
		&plan,
		no_verify,
		update_release_json,
		stage_all,
	)
	.await
}

#[allow(clippy::too_many_arguments)]
async fn preflight_and_commit_hosted(
	root: &Path,
	context: &CliContext,
	source: Option<&SourceConfiguration>,
	manifest: &ReleaseManifest,
	scope: ReleaseCommitScope<'_>,
	update_release_json: bool,
	stage_all: bool,
	options: &HostedCommitOptions,
) -> MonochangeResult<CommitReleaseReport> {
	let plan = preflight_release_commit(root, context, source, manifest, scope).await?;
	hosted_commit_release_for_cohort(
		root,
		context,
		source,
		manifest,
		&plan,
		update_release_json,
		stage_all,
		options,
	)
	.await
}

#[test]
fn cohort_cut_commits_separate_same_version_siblings_and_match_request_branches() {
	let fixture_root = monochange_test_helpers::fs::fixture_path_from(
		env!("CARGO_MANIFEST_DIR"),
		"cohorts/valid-cut-default-templates",
	);
	let loaded =
		monochange_config::load_workspace_configuration_with_cohorts(&fixture_root).unwrap();
	let manifest = commit_test_manifest("v2.0.0", "2.0.0");

	// 1. Local backend: default, backend, and frontend cutting the same v2.0.0
	// each create their own cut base branch without clobbering siblings.
	let local_repo = git_repo_with_commit();
	let local_root = local_repo.path();
	let m1 = hosted_test_git(local_root, &["rev-parse", "HEAD"]);

	crate::tests::block_on_in_context(async {
		for id in ["default", "backend", "frontend"] {
			let selector = cohort_selector(id);
			let source = cohort::effective_source(&loaded, &selector).unwrap();
			let expected_request = build_cohort_source_change_request(
				&source,
				&manifest,
				&selector,
				&BTreeMap::new(),
				None,
				Some(&m1),
			)
			.unwrap();

			hosted_test_git(local_root, &["checkout", "--detach", &m1]);
			fs::write(local_root.join("changelog.md"), format!("notes for {id}\n")).unwrap();
			write_release_record_file_for_cohort(
				local_root,
				Some(&source),
				&manifest,
				&selector,
				&[],
				Some(&m1),
			)
			.unwrap();
			let context = commit_test_context(local_root, false, Some(m1.clone()));
			let plan = preflight_release_commit(
				local_root,
				&context,
				Some(&source),
				&manifest,
				ReleaseCommitScope::Cohort(&selector),
			)
			.await
			.unwrap_or_else(|error| panic!("preflight local commit for {id}: {error}"));
			let report = commit_release_for_cohort(
				local_root,
				&context,
				Some(&source),
				&manifest,
				&plan,
				true,
				false,
				false,
			)
			.await
			.unwrap_or_else(|error| panic!("local commit for {id}: {error}"));

			assert!(!report.dry_run);
			assert_eq!(report.status, "completed");
			assert_eq!(report.subject, expected_request.commit_message.subject);
			let commit_sha = report.commit.expect("local commit sha");
			assert_eq!(
				hosted_test_git(local_root, &["rev-parse", &format!("{commit_sha}^")]),
				m1
			);
			assert_eq!(
				hosted_test_git(
					local_root,
					&[
						"rev-parse",
						&format!("refs/heads/{}", expected_request.base_branch)
					],
				),
				m1
			);
		}
	});

	for branch in [
		"release/default/v2.0.0",
		"release/backend/v2.0.0",
		"release/frontend/v2.0.0",
	] {
		assert!(
			git_branch_exists(local_root, branch),
			"expected sibling cut branch `{branch}` to coexist"
		);
		assert_eq!(
			hosted_test_git(local_root, &["rev-parse", &format!("refs/heads/{branch}")]),
			m1
		);
	}
	assert!(!git_branch_exists(local_root, "release/v2.0.0"));

	// 2. Hosted backend: each cohort sends the exact cut head/base branches
	// and frozen base commit produced by `build_cohort_source_change_request`.
	let hosted_repo = git_repo_with_commit();
	let hosted_root = hosted_repo.path();
	let hosted_m1 = hosted_test_git(hosted_root, &["rev-parse", "HEAD"]);
	fs::write(hosted_root.join("changelog.md"), "hosted cut notes\n").unwrap();

	let server = MockServer::start();
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("GITHUB_RUN_ID", Some("42")),
				("GITHUB_RUN_ATTEMPT", Some("1")),
				("GITHUB_TOKEN", None::<&str>),
				("GH_TOKEN", None::<&str>),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				for (id, expected_head, expected_base, expected_key) in [
					(
						"default",
						"monochange/release/v2.0.0",
						"release/default/v2.0.0",
						"acme/widgets:42:1:CommitRelease",
					),
					(
						"backend",
						"monochange/release/backend/v2.0.0",
						"release/backend/v2.0.0",
						"acme/widgets:42:1:CommitRelease:backend",
					),
					(
						"frontend",
						"monochange/release/frontend/v2.0.0",
						"release/frontend/v2.0.0",
						"acme/widgets:42:1:CommitRelease:frontend",
					),
				] {
					let selector = cohort_selector(id);
					let source = cohort::effective_source(&loaded, &selector).unwrap();
					let expected_request = build_cohort_source_change_request(
						&source,
						&manifest,
						&selector,
						&BTreeMap::new(),
						None,
						Some(&hosted_m1),
					)
					.unwrap();
					assert_eq!(expected_request.head_branch, expected_head);
					assert_eq!(expected_request.base_branch, expected_base);

					write_release_record_file_for_cohort(
						hosted_root,
						Some(&source),
						&manifest,
						&selector,
						&[],
						Some(&hosted_m1),
					)
					.unwrap();

					let mock = server
						.mock_async(|when, then| {
							when.method(httpmock::Method::POST)
								.path("/api/release-commits")
								.header("Authorization", "Bearer hosted-token")
								.json_body_includes(
									serde_json::json!({
										"branch": expected_head,
										"base_branch": "main",
										"cut_base_branch": expected_base,
										"base_commit": hosted_m1,
										"allow_base_ancestor": true,
										"subject": expected_request.commit_message.subject,
										"idempotency_key": expected_key,
									})
									.to_string(),
								);
							then.status(200).json_body(serde_json::json!({
								"commit": format!("{id}-commit-sha"),
								"verified": true,
								"status": "completed",
							}));
						})
						.await;

					let context = commit_test_context(hosted_root, false, Some(hosted_m1.clone()));
					let plan = preflight_release_commit(
						hosted_root,
						&context,
						Some(&source),
						&manifest,
						ReleaseCommitScope::Cohort(&selector),
					)
					.await
					.unwrap_or_else(|error| panic!("preflight hosted commit for {id}: {error}"));
					let report = hosted_commit_release_for_cohort(
						hosted_root,
						&context,
						Some(&source),
						&manifest,
						&plan,
						false,
						false,
						&options,
					)
					.await
					.unwrap_or_else(|error| panic!("hosted commit for {id}: {error}"));

					mock.assert_calls_async(1).await;
					assert_eq!(
						report.commit.as_deref(),
						Some(format!("{id}-commit-sha").as_str())
					);
					assert_eq!(report.verified, Some(true));
					assert_eq!(report.status, "completed");
				}
			},
		));
	});
}

#[test]
fn cohort_cut_commits_honor_config_overrides_for_both_backends() {
	let backend = cohort_selector("backend");
	let mut source = cut_source();
	source.pull_requests.base = "trunk".to_string();
	source.pull_requests.branch_prefix = "cuts/team/".to_string();
	source.pull_requests.cut.branch_template =
		"trains/{{ major }}.{{ minor }}/{{ cohort }}".to_string();
	source.pull_requests.commit_subject = Some("release {{ cut_id }} from {{ base }}".to_string());
	let manifest = commit_test_manifest("v2.0.0", "2.0.0");

	let repo = git_repo_with_commit();
	let root = repo.path();
	let m1 = hosted_test_git(root, &["rev-parse", "HEAD"]);
	fs::write(root.join("changelog.md"), "override notes\n").unwrap();
	write_release_record_file_for_cohort(root, Some(&source), &manifest, &backend, &[], Some(&m1))
		.unwrap();

	let expected_request = build_cohort_source_change_request(
		&source,
		&manifest,
		&backend,
		&BTreeMap::new(),
		None,
		Some(&m1),
	)
	.unwrap();
	assert_eq!(expected_request.base_branch, "trains/2.0/backend");
	assert_eq!(expected_request.head_branch, "cuts/team/backend/v2.0.0");
	assert_eq!(
		expected_request.commit_message.subject,
		"release v2.0.0 from trunk"
	);

	// Hosted backend uses overridden base, branch_prefix, cut.branch_template, and commit_subject.
	let server = MockServer::start();
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);
	let hosted_mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits")
			.json_body_includes(
				serde_json::json!({
					"branch": "cuts/team/backend/v2.0.0",
					"base_branch": "trunk",
					"cut_base_branch": "trains/2.0/backend",
					"base_commit": m1,
					"allow_base_ancestor": true,
					"subject": "release v2.0.0 from trunk",
				})
				.to_string(),
			);
		then.status(200).json_body(serde_json::json!({
			"commit": "override-sha",
			"verified": true,
			"status": "completed",
		}));
	});

	let context = commit_test_context(root, false, Some(m1.clone()));
	let shared_plan = crate::tests::block_on_in_context(preflight_release_commit(
		root,
		&context,
		Some(&source),
		&manifest,
		ReleaseCommitScope::Cohort(&backend),
	))
	.unwrap();

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("GITHUB_TOKEN", None::<&str>),
				("GH_TOKEN", None::<&str>),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				let report = hosted_commit_release_for_cohort(
					root,
					&context,
					Some(&source),
					&manifest,
					&shared_plan,
					false,
					false,
					&options,
				)
				.await
				.unwrap();
				assert_eq!(report.commit.as_deref(), Some("override-sha"));
			},
		));
	});
	hosted_mock.assert_calls(1);

	// Local backend reuses the same validated plan and creates the overridden cut base branch at M1.
	crate::tests::block_on_in_context(async {
		let report = commit_release_for_cohort(
			root,
			&context,
			Some(&source),
			&manifest,
			&shared_plan,
			true,
			false,
			false,
		)
		.await
		.unwrap();
		assert_eq!(report.subject, "release v2.0.0 from trunk");
		assert_eq!(
			hosted_test_git(root, &["rev-parse", "refs/heads/trains/2.0/backend"]),
			m1
		);
	});
}

#[test]
fn cohort_cut_commit_dry_run_allows_legitimate_historical_base_and_keeps_head() {
	let repo = git_repo_with_commit();
	let root = repo.path();
	let m1 = hosted_test_git(root, &["rev-parse", "HEAD"]);
	fs::write(root.join("readme.md"), "m2").unwrap();
	hosted_test_git(root, &["add", "readme.md"]);
	hosted_test_git(root, &["commit", "-m", "second"]);
	fs::write(root.join("readme.md"), "m3").unwrap();
	hosted_test_git(root, &["add", "readme.md"]);
	hosted_test_git(root, &["commit", "-m", "third"]);
	let m3 = hosted_test_git(root, &["rev-parse", "HEAD"]);
	assert_ne!(m1, m3);

	let source = cut_source();
	let manifest = commit_test_manifest("v2.0.0", "2.0.0");
	let server = MockServer::start();
	let unexpected_rpc = server.mock(|when, then| {
		when.any_request();
		then.status(500);
	});
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				for id in ["backend", "default"] {
					let selector = cohort_selector(id);
					let context = commit_test_context(root, true, Some(m1.clone()));

					let local_report = preflight_and_commit_local(
						root,
						&context,
						Some(&source),
						&manifest,
						ReleaseCommitScope::Cohort(&selector),
						true,
						true,
						false,
					)
					.await
					.unwrap();
					assert!(local_report.dry_run);
					assert_eq!(local_report.status, "dry_run");
					assert!(local_report.commit.is_none());

					let hosted_report = preflight_and_commit_hosted(
						root,
						&context,
						Some(&source),
						&manifest,
						ReleaseCommitScope::Cohort(&selector),
						true,
						false,
						&options,
					)
					.await
					.unwrap();
					assert!(hosted_report.dry_run);
					assert_eq!(hosted_report.status, "dry_run");
					assert!(hosted_report.commit.is_none());
				}
			},
		));
	});

	assert_eq!(hosted_test_git(root, &["rev-parse", "HEAD"]), m3);
	assert!(!root.join(".monochange/releases").exists());
	assert!(!git_branch_exists(root, "release/backend/v2.0.0"));
	assert!(!git_branch_exists(root, "release/default/v2.0.0"));
	unexpected_rpc.assert_calls(0);
}

#[test]
fn cohort_cut_commits_reject_early_without_record_git_or_network_side_effects() {
	let repo = git_repo_with_commit();
	let root = repo.path();
	let m1 = hosted_test_git(root, &["rev-parse", "HEAD"]);
	fs::write(root.join("readme.md"), "m2").unwrap();
	hosted_test_git(root, &["add", "readme.md"]);
	hosted_test_git(root, &["commit", "-m", "second"]);
	let m2 = hosted_test_git(root, &["rev-parse", "HEAD"]);
	fs::write(root.join("readme.md"), "m3").unwrap();
	hosted_test_git(root, &["add", "readme.md"]);
	hosted_test_git(root, &["commit", "-m", "third"]);
	let m3 = hosted_test_git(root, &["rev-parse", "HEAD"]);

	let manifest = commit_test_manifest("v2.0.0", "2.0.0");
	let github_server = MockServer::start();
	let github_any = github_server.mock(|when, then| {
		when.any_request();
		then.status(500);
	});
	let hosted_server = MockServer::start();
	let hosted_any = hosted_server.mock(|when, then| {
		when.any_request();
		then.status(500);
	});
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&hosted_server.base_url()),
		None,
	);
	let mut base_source = cut_source();
	base_source.api_url = Some(github_server.base_url());

	let mut invalid_template_source = base_source.clone();
	invalid_template_source.pull_requests.cut.branch_template = "release/{{ unknown }}".to_string();

	let mut overlapping_branch_source = base_source.clone();
	overlapping_branch_source.pull_requests.cut.branch_template = "main".to_string();

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("GITHUB_TOKEN", Some("workflow-token")),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				let zero_sha = "0".repeat(40);
				let cases = [
					(
						"missing base live named",
						&base_source,
						"backend",
						None,
						false,
						"has no base commit",
					),
					(
						"missing base dry-run named",
						&base_source,
						"backend",
						None,
						true,
						"has no base commit",
					),
					(
						"missing base live default",
						&base_source,
						"default",
						None,
						false,
						"has no base commit",
					),
					(
						"invalid HEAD base",
						&base_source,
						"backend",
						Some("HEAD"),
						false,
						"invalid base commit",
					),
					(
						"invalid short base dry-run",
						&base_source,
						"backend",
						Some("0123456"),
						true,
						"invalid base commit",
					),
					(
						"invalid zero base",
						&base_source,
						"default",
						Some(zero_sha.as_str()),
						false,
						"invalid base commit",
					),
					(
						"unsupported template placeholder",
						&invalid_template_source,
						"backend",
						Some(m3.as_str()),
						false,
						"unsupported placeholder",
					),
					(
						"overlapping cut branch",
						&overlapping_branch_source,
						"backend",
						Some(m3.as_str()),
						true,
						"cannot both exist",
					),
					(
						"misaligned clean checkout",
						&base_source,
						"backend",
						Some(m1.as_str()),
						false,
						"cannot open cut release request",
					),
					(
						"misaligned default cohort checkout",
						&base_source,
						"default",
						Some(m1.as_str()),
						false,
						"cannot open cut release request",
					),
				];

				for (label, source, cohort_id, cut_base, dry_run, expected_msg) in cases {
					let selector = cohort_selector(cohort_id);
					let context =
						commit_test_context(root, dry_run, cut_base.map(ToString::to_string));

					let local_err = preflight_and_commit_local(
						root,
						&context,
						Some(source),
						&manifest,
						ReleaseCommitScope::Cohort(&selector),
						true,
						true,
						false,
					)
					.await
					.expect_err(&format!("{label}: local must fail"));
					assert!(
						local_err.to_string().contains(expected_msg),
						"{label} local: {local_err}"
					);

					let hosted_err = preflight_and_commit_hosted(
						root,
						&context,
						Some(source),
						&manifest,
						ReleaseCommitScope::Cohort(&selector),
						true,
						false,
						&options,
					)
					.await
					.expect_err(&format!("{label}: hosted must fail"));
					assert!(
						hosted_err.to_string().contains(expected_msg),
						"{label} hosted: {hosted_err}"
					);
				}

				// Also reject a 1-commit-ahead checkout when dirty (e.g. prepared edits on M2).
				hosted_test_git(root, &["checkout", "--detach", &m2]);
				fs::write(root.join("changelog.md"), "dirty on m2\n").unwrap();
				let backend = cohort_selector("backend");
				let dirty_ctx = commit_test_context(root, false, Some(m1.clone()));
				let local_dirty_err = preflight_and_commit_local(
					root,
					&dirty_ctx,
					Some(&base_source),
					&manifest,
					ReleaseCommitScope::Cohort(&backend),
					true,
					true,
					false,
				)
				.await
				.expect_err("dirty M2 checkout with M1 base must fail locally");
				assert!(
					local_dirty_err
						.to_string()
						.contains("cannot open cut release request"),
					"{local_dirty_err}"
				);
				let hosted_dirty_err = preflight_and_commit_hosted(
					root,
					&dirty_ctx,
					Some(&base_source),
					&manifest,
					ReleaseCommitScope::Cohort(&backend),
					true,
					false,
					&options,
				)
				.await
				.expect_err("dirty M2 checkout with M1 base must fail on hosted backend");
				assert!(
					hosted_dirty_err
						.to_string()
						.contains("cannot open cut release request"),
					"{hosted_dirty_err}"
				);
			},
		));
	});

	assert!(
		!root.join(".monochange/releases").exists(),
		"early failure must not write release records even with update_release_json = true"
	);
	assert_eq!(
		hosted_test_git(root, &["diff", "--cached", "--name-only"]),
		"",
		"early failure must not stage any files"
	);
	assert_eq!(hosted_test_git(root, &["rev-parse", "HEAD"]), m2);
	assert_eq!(
		hosted_test_git(root, &["branch", "--list", "release/*"]),
		""
	);
	github_any.assert_calls(0);
	hosted_any.assert_calls(0);
}

#[test]
fn legacy_no_cohort_and_rolling_commits_keep_existing_behavior() {
	let manifest = commit_test_manifest("v2.0.0", "2.0.0");

	// 1. Legacy no-cohort cut with `cut_base_commit = None` keeps HEAD fallback
	// and unscoped `release/v2.0.0` / `monochange/release/v2.0.0` branches.
	let mut legacy_source = cut_source();
	legacy_source.pull_requests.cut.branch_template = "release/{{ cut_id }}".to_string();

	let legacy_repo = git_repo_with_commit();
	let legacy_root = legacy_repo.path();
	let legacy_head = hosted_test_git(legacy_root, &["rev-parse", "HEAD"]);
	fs::write(legacy_root.join("changelog.md"), "legacy notes\n").unwrap();
	write_release_record_file(legacy_root, Some(&legacy_source), &manifest).unwrap();

	let server = MockServer::start();
	let options = resolve_hosted_commit_options(
		monochange_core::HostedCommitAuth::Token,
		Some(&server.base_url()),
		None,
	);
	let legacy_hosted_mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits")
			.json_body_includes(
				serde_json::json!({
					"branch": "monochange/release/v2.0.0",
					"base_branch": "main",
					"cut_base_branch": "release/v2.0.0",
					"base_commit": legacy_head,
					"allow_base_ancestor": true,
				})
				.to_string(),
			);
		then.status(200).json_body(serde_json::json!({
			"commit": "legacy-hosted-sha",
			"verified": true,
			"status": "completed",
		}));
	});

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("GITHUB_TOKEN", None::<&str>),
				("GH_TOKEN", None::<&str>),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				let dry_ctx = commit_test_context(legacy_root, true, None);
				let dry_report = preflight_and_commit_local(
					legacy_root,
					&dry_ctx,
					Some(&legacy_source),
					&manifest,
					ReleaseCommitScope::Legacy,
					true,
					false,
					false,
				)
				.await
				.unwrap();
				assert!(dry_report.dry_run);

				let no_source_report = preflight_and_commit_local(
					legacy_root,
					&dry_ctx,
					None,
					&manifest,
					ReleaseCommitScope::Legacy,
					true,
					false,
					false,
				)
				.await
				.unwrap();
				assert!(no_source_report.dry_run);

				let live_ctx = commit_test_context(legacy_root, false, None);
				let hosted_report = preflight_and_commit_hosted(
					legacy_root,
					&live_ctx,
					Some(&legacy_source),
					&manifest,
					ReleaseCommitScope::Legacy,
					false,
					false,
					&options,
				)
				.await
				.unwrap();
				assert_eq!(hosted_report.commit.as_deref(), Some("legacy-hosted-sha"));

				let local_report = preflight_and_commit_local(
					legacy_root,
					&live_ctx,
					Some(&legacy_source),
					&manifest,
					ReleaseCommitScope::Legacy,
					true,
					false,
					false,
				)
				.await
				.unwrap();
				assert_eq!(local_report.status, "completed");
				assert_eq!(
					hosted_test_git(legacy_root, &["rev-parse", "refs/heads/release/v2.0.0"]),
					legacy_head
				);
			},
		));
	});
	legacy_hosted_mock.assert_calls(1);

	// 2. Rolling cohort does not require a cut base and never creates cut branches.
	let rolling_source = source_configuration(SourceProvider::GitHub);
	let backend = cohort_selector("backend");
	let rolling_repo = git_repo_with_commit();
	let rolling_root = rolling_repo.path();
	let rolling_head = hosted_test_git(rolling_root, &["rev-parse", "HEAD"]);
	fs::write(rolling_root.join("changelog.md"), "rolling notes\n").unwrap();
	write_release_record_file_for_cohort(
		rolling_root,
		Some(&rolling_source),
		&manifest,
		&backend,
		&[],
		None,
	)
	.unwrap();

	let rolling_hosted_mock = server.mock(|when, then| {
		when.method(httpmock::Method::POST)
			.path("/api/release-commits")
			.json_body_includes(
				serde_json::json!({
					"branch": "monochange/release/backend",
					"base_branch": "main",
					"base_commit": rolling_head,
				})
				.to_string(),
			)
			.body_excludes("cut_base_branch")
			.body_excludes("allow_base_ancestor");
		then.status(200).json_body(serde_json::json!({
			"commit": "rolling-hosted-sha",
			"verified": true,
			"status": "completed",
		}));
	});

	with_test_env_lock(|| {
		crate::tests::block_on_in_context(temp_env::async_with_vars(
			[
				("GITHUB_REPOSITORY", Some("acme/widgets")),
				("GITHUB_TOKEN", None::<&str>),
				("GH_TOKEN", None::<&str>),
				("MONOCHANGE_TOKEN", Some("hosted-token")),
			],
			async {
				let ctx = commit_test_context(rolling_root, false, None);
				let hosted_report = preflight_and_commit_hosted(
					rolling_root,
					&ctx,
					Some(&rolling_source),
					&manifest,
					ReleaseCommitScope::Cohort(&backend),
					false,
					false,
					&options,
				)
				.await
				.unwrap();
				assert_eq!(hosted_report.commit.as_deref(), Some("rolling-hosted-sha"));

				let local_report = preflight_and_commit_local(
					rolling_root,
					&ctx,
					Some(&rolling_source),
					&manifest,
					ReleaseCommitScope::Cohort(&backend),
					true,
					false,
					false,
				)
				.await
				.unwrap();
				assert_eq!(local_report.status, "completed");
				assert_eq!(
					hosted_test_git(rolling_root, &["branch", "--list", "release/*"]),
					""
				);
			},
		));
	});
	rolling_hosted_mock.assert_calls(1);
}

#[test]
fn tracked_release_pull_request_paths_excludes_virtual_handoffs_and_preserves_ordinary_and_tracked_deletions()
 {
	let repo_dir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = repo_dir.path();

	let run_git = |args: &[&str]| {
		let output = std::process::Command::new("git")
			.current_dir(root)
			.args(args)
			.output()
			.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
		assert!(
			output.status.success(),
			"git {args:?} failed: {}",
			String::from_utf8_lossy(&output.stderr)
		);
	};

	run_git(&["init", "--initial-branch", "main"]);
	run_git(&["config", "user.name", "monochange-tests"]);
	run_git(&["config", "user.email", "monochange-tests@example.com"]);
	run_git(&["config", "commit.gpgsign", "false"]);

	fs::create_dir_all(root.join(".changeset")).expect("mkdir");
	fs::write(
		root.join("Cargo.toml"),
		"[package]\nname = \"web\"\nversion = \"1.0.0\"\n",
	)
	.expect("write Cargo.toml");
	fs::write(
		root.join(".changeset/real-disk.md"),
		"---\nweb: patch\n---\n\nReal note.\n",
	)
	.expect("write real-disk");
	fs::write(
		root.join(".changeset/handoff-1111111111111111.md"),
		"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n",
	)
	.expect("write tracked unstaged handoff");
	fs::write(
		root.join(".changeset/handoff-2222222222222222.md"),
		"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.2.0\n",
	)
	.expect("write tracked staged handoff");
	fs::write(
		root.join(".changeset/still-present.md"),
		"---\nweb: patch\n---\n\nStill present.\n",
	)
	.expect("write still-present");
	run_git(&["add", "."]);
	run_git(&["commit", "-m", "initial"]);

	// Unstaged physical deletion of ordinary and tracked handoff changesets,
	// plus staged deletion (`git rm`) of a tracked handoff changeset.
	fs::remove_file(root.join(".changeset/real-disk.md")).expect("remove real-disk");
	fs::remove_file(root.join(".changeset/handoff-1111111111111111.md"))
		.expect("remove tracked unstaged handoff");
	run_git(&["rm", ".changeset/handoff-2222222222222222.md"]);

	let mut context = crate::tests::cli_context_for_tests();
	context.root = root.to_path_buf();
	context.release_manifest_path = Some(PathBuf::from(".monochange/local/manifest.json"));

	let cli_command = CliCommandDefinition {
		name: "release".to_string(),
		help_text: None,
		dry_run: false,
		inputs: Vec::new(),
		steps: Vec::new(),
	};
	let mut manifest = build_release_manifest(
		&cli_command,
		&PreparedRelease {
			plan: ReleasePlan {
				workspace_root: root.to_path_buf(),
				decisions: Vec::new(),
				groups: Vec::new(),
				warnings: Vec::new(),
				unresolved_items: Vec::new(),
				compatibility_evidence: Vec::new(),
			},
			changeset_paths: Vec::new(),
			changesets: Vec::new(),
			released_packages: vec!["web".to_string()],
			package_publications: Vec::new(),
			version: Some("1.0.1".to_string()),
			group_version: None,
			release_targets: Vec::new(),
			changed_files: vec![PathBuf::from("Cargo.toml")],
			changelogs: Vec::new(),
			updated_changelogs: Vec::new(),
			deleted_changesets: vec![
				PathBuf::from(".changeset/real-disk.md"),
				PathBuf::from(".changeset/untracked-ordinary.md"),
				PathBuf::from(".changeset/still-present.md"),
				PathBuf::from(".changeset/handoff-1111111111111111.md"),
				PathBuf::from(".changeset/handoff-2222222222222222.md"),
				PathBuf::from(".changeset/handoff-0123456789abcdef.md"),
			],
			dry_run: false,
			versioning: ResolvedReleaseValues::default(),
		},
		Some("release"),
	);

	let tracked = tracked_release_pull_request_paths(&context, &manifest);
	assert_eq!(
		tracked,
		vec![
			PathBuf::from(".changeset/handoff-1111111111111111.md"),
			PathBuf::from(".changeset/handoff-2222222222222222.md"),
			PathBuf::from(".changeset/real-disk.md"),
			PathBuf::from(".changeset/still-present.md"),
			PathBuf::from(".changeset/untracked-ordinary.md"),
			PathBuf::from(".monochange/local/manifest.json"),
			PathBuf::from("Cargo.toml"),
		],
		"ordinary paths (including missing untracked ones) and tracked handoff deletions must stay tracked while canonical missing virtual handoffs are excluded"
	);

	// Ordinary-only deletions fast path never invokes git and preserves all entries.
	manifest.deleted_changesets = vec![
		PathBuf::from(".changeset/real-disk.md"),
		PathBuf::from(".changeset/untracked-ordinary.md"),
	];
	assert_eq!(
		tracked_release_pull_request_paths(&context, &manifest),
		vec![
			PathBuf::from(".changeset/real-disk.md"),
			PathBuf::from(".changeset/untracked-ordinary.md"),
			PathBuf::from(".monochange/local/manifest.json"),
			PathBuf::from("Cargo.toml"),
		]
	);

	// Non-git directory (uncertainty) preserves canonical missing handoff paths rather
	// than silently dropping potential deletions.
	let non_git_dir = tempfile::tempdir().expect("non-git tempdir");
	let mut non_git_ctx = crate::tests::cli_context_for_tests();
	non_git_ctx.root = non_git_dir.path().to_path_buf();
	manifest.deleted_changesets = vec![PathBuf::from(".changeset/handoff-0123456789abcdef.md")];
	assert_eq!(
		tracked_release_pull_request_paths(&non_git_ctx, &manifest),
		vec![
			PathBuf::from(".changeset/handoff-0123456789abcdef.md"),
			PathBuf::from("Cargo.toml"),
		]
	);
}
