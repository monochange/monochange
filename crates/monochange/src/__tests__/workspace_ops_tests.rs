#![allow(clippy::disallowed_methods)]
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use monochange_core::ChangelogSettings;
use monochange_core::ChangesetContext;
use monochange_core::ChangesetRevision;
use monochange_core::HostedActorRef;
use monochange_core::HostedActorSourceKind;
use monochange_core::HostedCommitRef;
use monochange_core::HostingCapabilities;
use monochange_core::HostingProviderKind;
use monochange_core::PackageDefinition;
use monochange_core::PreparedChangeset;
use monochange_core::ProviderMergeRequestSettings;
use monochange_core::ProviderReleaseSettings;
use monochange_core::ShellConfig;
use monochange_core::SourceConfiguration;
use monochange_core::SourceProvider;
use monochange_core::VersionFormat;
use monochange_core::VersionSource;
use monochange_core::WorkspaceConfiguration;
use monochange_test_helpers::workspace_ops::collect_workspace_files;
use monochange_test_helpers::workspace_ops::copy_workspace_file;
use monochange_test_helpers::workspace_ops::copy_workspace_tree;
use monochange_test_helpers::workspace_ops::ensure_parent_directory;
use monochange_test_helpers::workspace_ops::read_optional_file;
use monochange_test_helpers::workspace_ops::remap_workspace_path;
use monochange_test_helpers::workspace_ops::run_lockfile_command;
use monochange_test_helpers::workspace_ops::strip_workspace_prefix;

use super::*;

fn setup_fixture(relative: &str) -> tempfile::TempDir {
	monochange_test_helpers::fs::setup_fixture_from(env!("CARGO_MANIFEST_DIR"), relative)
}

#[cfg(unix)]
fn make_executable(path: &Path) {
	let metadata = fs::metadata(path).unwrap_or_else(|error| panic!("metadata: {error}"));
	let mut permissions = metadata.permissions();
	permissions.set_mode(0o755);
	fs::set_permissions(path, permissions)
		.unwrap_or_else(|error| panic!("set permissions: {error}"));
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

/// Runs a freshly written script again while `exec` reports `ETXTBSY`: a child
/// that another test forks while the script is still open for writing keeps
/// the write handle until it execs, and the kernel refuses to run the file.
fn retry_while_text_file_busy<T>(
	mut run: impl FnMut() -> MonochangeResult<T>,
) -> MonochangeResult<T> {
	let mut attempts = 0;

	loop {
		let result = run();

		match &result {
			Err(error) if attempts < 50 && error.to_string().contains("Text file busy") => {
				attempts += 1;
				std::thread::sleep(std::time::Duration::from_millis(20));
			}
			_ => return result,
		}
	}
}

fn sample_changeset_with_context() -> PreparedChangeset {
	PreparedChangeset {
		path: PathBuf::from(".changeset/feature.md"),
		summary: Some("feature".to_string()),
		details: None,
		targets: Vec::new(),
		context: Some(ChangesetContext {
			provider: HostingProviderKind::GenericGit,
			host: None,
			capabilities: HostingCapabilities::default(),
			introduced: Some(ChangesetRevision {
				actor: Some(HostedActorRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					id: None,
					login: Some("ifiokjr".to_string()),
					display_name: Some("Ifiok Jr.".to_string()),
					url: None,
					source: HostedActorSourceKind::CommitAuthor,
				}),
				commit: Some(HostedCommitRef {
					provider: HostingProviderKind::GenericGit,
					host: None,
					sha: "abc1234567890".to_string(),
					short_sha: "abc1234".to_string(),
					url: None,
					authored_at: None,
					committed_at: None,
					author_name: Some("Ifiok Jr.".to_string()),
					author_email: Some("ifiok@example.com".to_string()),
				}),
				review_request: None,
			}),
			last_updated: None,
			related_issues: Vec::new(),
		}),
	}
}

fn sample_source(provider: SourceProvider) -> SourceConfiguration {
	SourceConfiguration {
		provider,

		host: match provider {
			SourceProvider::Gitea | SourceProvider::Forgejo => {
				Some("https://codeberg.org".to_string())
			}
			SourceProvider::GitHub | SourceProvider::GitLab => None,
		},

		api_url: None,

		owner: match provider {
			SourceProvider::GitLab => "group".to_string(),
			_ => "org".to_string(),
		},

		repo: "monochange".to_string(),
		releases: ProviderReleaseSettings::default(),
		pull_requests: ProviderMergeRequestSettings::default(),
	}
}

fn workspace_configuration_with_lockfile_commands() -> WorkspaceConfiguration {
	WorkspaceConfiguration {
		root_path: PathBuf::from("."),
		defaults: monochange_core::WorkspaceDefaults::default(),
		changelog: ChangelogSettings::default(),
		prerelease: monochange_core::PrereleaseConfiguration::default(),
		packages: Vec::new(),
		groups: Vec::new(),
		cli: Vec::new(),
		changesets: monochange_core::ChangesetSettings::default(),
		source: None,
		lints: monochange_core::lint::WorkspaceLintSettings::default(),
		cargo: monochange_core::EcosystemSettings {
			lockfile_commands: vec![LockfileCommandDefinition {
				command: "cargo metadata".to_string(),
				cwd: None,
				shell: ShellConfig::None,
			}],
			..monochange_core::EcosystemSettings::default()
		},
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

#[test]
fn init_rendering_helpers_cover_duplicate_names_changelogs_and_package_types() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	fs::create_dir_all(root.join("crates/core/src")).unwrap();
	fs::create_dir_all(root.join("packages/core")).unwrap();
	fs::create_dir_all(root.join("apps/cli")).unwrap();
	fs::create_dir_all(root.join("apps/mobile")).unwrap();
	fs::write(
		root.join("Cargo.toml"),
		"[workspace]\nmembers = [\"crates/core\"]\n",
	)
	.unwrap();
	fs::write(
		root.join("crates/core/Cargo.toml"),
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
	)
	.unwrap();

	fs::write(
		root.join("packages/core/package.json"),
		r#"{ "name": "core", "version": "1.0.0" }"#,
	)
	.unwrap();
	fs::write(
		root.join("apps/cli/deno.json"),
		r#"{ "name": "@acme/cli", "version": "1.0.0" }"#,
	)
	.unwrap();
	fs::write(
		root.join("apps/mobile/pubspec.yaml"),
		"name: mobile\nversion: 1.0.0\nflutter:\n  uses-material-design: true\n",
	)
	.unwrap();
	fs::create_dir_all(root.join("packages/sdk")).unwrap();
	fs::write(
		root.join("packages/sdk/package.json"),
		r#"{ "name": "@acme/sdk", "version": "1.0.0" }"#,
	)
	.unwrap();
	fs::create_dir_all(root.join("packages/dart_pkg/lib")).unwrap();
	fs::write(
		root.join("packages/dart_pkg/pubspec.yaml"),
		"name: dart_pkg\nversion: 1.0.0\n",
	)
	.unwrap();
	fs::write(root.join("packages/core/changelog.md"), "# Changelog\n").unwrap();

	let rendered = render_annotated_init_config(root, None, None)
		.unwrap_or_else(|error| panic!("render annotated config: {error}"));
	assert!(rendered.contains("type = \"cargo\""));
	assert!(rendered.contains("type = \"npm\""));
	assert!(rendered.contains("type = \"deno\""));
	assert!(rendered.contains("type = \"dart\""));
	assert!(rendered.contains("type = \"dart\""));
	assert!(rendered.contains("changelog = \"packages/core/changelog.md\""));
	assert!(rendered.contains("packages/core"));

	assert!(
		rendered.contains("[package.\"@acme/sdk\"]"),
		"scoped npm ids must render as quoted TOML keys:\n{rendered}"
	);
	assert!(
		rendered.contains("[package.\"@acme/cli\"]"),
		"scoped deno ids must render as quoted TOML keys:\n{rendered}"
	);

	let parsed: toml::Value = toml::from_str(&rendered).unwrap_or_else(|error| {
		panic!("rendered config should be valid TOML: {error}\n{rendered}")
	});
	let package_table = parsed
		.get("package")
		.and_then(toml::Value::as_table)
		.unwrap_or_else(|| panic!("rendered config should declare a package table:\n{rendered}"));
	assert!(package_table.contains_key("@acme/sdk"));
	assert!(package_table.contains_key("@acme/cli"));

	assert_eq!(
		detect_default_changelog(root, &root.join("packages/core")),
		Some(PathBuf::from("packages/core/changelog.md"))
	);
	assert_eq!(
		package_type_for_ecosystem(Ecosystem::Cargo),
		PackageType::Cargo
	);
	assert_eq!(package_type_for_ecosystem(Ecosystem::Npm), PackageType::Npm);
	assert_eq!(
		package_type_for_ecosystem(Ecosystem::Deno),
		PackageType::Deno
	);
	assert_eq!(
		package_type_for_ecosystem(Ecosystem::Dart),
		PackageType::Dart
	);
}

#[test]
fn validate_and_discover_release_workspace_cover_fallback_and_errors() {
	let empty_root = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	fs::write(empty_root.path().join("monochange.toml"), "").unwrap();
	let empty_config = load_workspace_configuration(empty_root.path())
		.unwrap_or_else(|error| panic!("load empty config: {error}"));
	validate_cargo_workspace_version_groups_with_config(empty_root.path(), &empty_config)
		.unwrap_or_else(|error| panic!("validate empty workspace: {error}"));

	let fixture = setup_fixture("monochange/release-base");
	let configuration = load_workspace_configuration(fixture.path())
		.unwrap_or_else(|error| panic!("load config: {error}"));
	let report = discover_release_workspace(fixture.path(), &configuration)
		.unwrap_or_else(|error| panic!("discover release workspace: {error}"));
	assert_eq!(report.packages.len(), 2);

	let fallback = discover_release_workspace(
		fixture.path(),
		&WorkspaceConfiguration {
			packages: Vec::new(),
			..configuration.clone()
		},
	)
	.unwrap_or_else(|error| panic!("discover fallback workspace: {error}"));
	assert!(!fallback.packages.is_empty());

	let broken = WorkspaceConfiguration {
		packages: vec![PackageDefinition {
			id: "missing".to_string(),
			path: PathBuf::from("missing"),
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
			publish: monochange_core::PublishSettings::default(),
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
		}],
		..configuration
	};
	let error = discover_release_workspace(fixture.path(), &broken)
		.err()
		.unwrap_or_else(|| panic!("expected configured package discovery error"));
	assert!(
		error.to_string().contains("failed to read")
			|| error.to_string().contains("could not be discovered")
	);

	let undetected_root = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	fs::create_dir_all(undetected_root.path().join("empty-package"))
		.unwrap_or_else(|error| panic!("create empty package dir: {error}"));
	let undetected = WorkspaceConfiguration {
		root_path: undetected_root.path().to_path_buf(),
		defaults: monochange_core::WorkspaceDefaults {
			package_type: Some(PackageType::Go),
			..monochange_core::WorkspaceDefaults::default()
		},
		changelog: ChangelogSettings::default(),
		prerelease: monochange_core::PrereleaseConfiguration::default(),
		packages: vec![PackageDefinition {
			id: "empty".to_string(),
			path: PathBuf::from("empty-package"),
			package_type: PackageType::Go,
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
			publish: monochange_core::PublishSettings::default(),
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
		}],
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
	};
	let undetected_error = discover_release_workspace(undetected_root.path(), &undetected)
		.err()
		.unwrap_or_else(|| panic!("expected configured package none-discovered error"));
	assert!(
		undetected_error
			.to_string()
			.contains("configured package `empty` at empty-package could not be discovered")
	);

	let missing_manifest_root =
		tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	fs::create_dir_all(missing_manifest_root.path().join("packages/pkg"))
		.unwrap_or_else(|error| panic!("create package dir: {error}"));
	let missing_manifest = WorkspaceConfiguration {
		root_path: missing_manifest_root.path().to_path_buf(),
		defaults: monochange_core::WorkspaceDefaults {
			package_type: Some(PackageType::Npm),
			..monochange_core::WorkspaceDefaults::default()
		},
		changelog: ChangelogSettings::default(),
		prerelease: monochange_core::PrereleaseConfiguration::default(),
		packages: vec![PackageDefinition {
			id: "pkg".to_string(),
			path: PathBuf::from("packages/pkg"),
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
			publish: monochange_core::PublishSettings::default(),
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
		}],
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
	};
	let missing_manifest_error =
		discover_release_workspace(missing_manifest_root.path(), &missing_manifest)
			.err()
			.unwrap_or_else(|| panic!("expected configured package discovery failure"));
	assert!(
		missing_manifest_error
			.to_string()
			.contains("could not be discovered")
			|| missing_manifest_error
				.to_string()
				.contains("failed to read")
	);

	let non_cargo_root = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	fs::create_dir_all(non_cargo_root.path().join("packages/web"))
		.unwrap_or_else(|error| panic!("create npm package dir: {error}"));
	fs::write(
		non_cargo_root.path().join("monochange.toml"),
		r#"
[defaults]
package_type = "npm"

[package.web]
path = "packages/web"
"#,
	)
	.unwrap_or_else(|error| panic!("write npm-only monochange config: {error}"));
	fs::write(
		non_cargo_root.path().join("packages/web/package.json"),
		r#"{ "name": "web", "version": "1.0.0" }"#,
	)
	.unwrap_or_else(|error| panic!("write package.json: {error}"));
	let non_cargo_config = load_workspace_configuration(non_cargo_root.path())
		.unwrap_or_else(|error| panic!("load npm-only config: {error}"));
	validate_cargo_workspace_version_groups_with_config(non_cargo_root.path(), &non_cargo_config)
		.unwrap_or_else(|error| panic!("validate npm-only workspace: {error}"));
}

#[test]
fn snapshot_and_change_file_helpers_cover_error_paths() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let snapshot_error =
		snapshot_directory_files(root, &root.join("missing-dir"), &mut BTreeMap::new())
			.err()
			.unwrap_or_else(|| panic!("expected snapshot error"));
	assert!(snapshot_error.to_string().contains("failed to read"));

	let fixture = setup_fixture("monochange/release-base");
	let invalid_version_error = add_change_file(
		fixture.path(),
		AddChangeFileRequest::builder()
			.package_refs(&["core".to_string()])
			.bump(BumpSeverity::Patch)
			.reason("reason")
			.version(Some("not-a-version"))
			.build(),
	)
	.err()
	.unwrap_or_else(|| panic!("expected invalid version error"));
	assert!(
		invalid_version_error
			.to_string()
			.contains("invalid explicit version")
	);

	let blocking_parent = fixture.path().join("blocked");
	fs::write(&blocking_parent, "file").unwrap();
	let write_error = add_interactive_change_files(
		fixture.path(),
		&interactive::InteractiveChangeResult {
			targets: vec![interactive::InteractiveTarget {
				id: "core".to_string(),
				bump: BumpSeverity::Patch,
				version: None,
				change_type: None,
			}],
			caused_by: Vec::new(),
			reason: "reason".to_string(),
			details: None,
		},
		Some(&blocking_parent.join("feature.md")),
	)
	.err()
	.unwrap_or_else(|| panic!("expected interactive write error"));
	assert!(write_error.to_string().contains("failed to create"));

	let blocking_output = fixture.path().join(".changeset");
	let add_change_write_error = add_change_file(
		fixture.path(),
		AddChangeFileRequest::builder()
			.package_refs(&["core".to_string()])
			.bump(BumpSeverity::Patch)
			.reason("reason")
			.output(Some(blocking_output.as_path()))
			.build(),
	)
	.err()
	.unwrap_or_else(|| panic!("expected add_change_file write error"));
	assert!(
		add_change_write_error
			.to_string()
			.contains("failed to write")
	);

	let blocked_parent = fixture.path().join("parent-file");
	fs::write(&blocked_parent, "file").unwrap();
	let add_change_parent_error = add_change_file(
		fixture.path(),
		AddChangeFileRequest::builder()
			.package_refs(&["core".to_string()])
			.bump(BumpSeverity::Patch)
			.reason("reason")
			.output(Some(blocked_parent.join("feature.md").as_path()))
			.build(),
	)
	.err()
	.unwrap_or_else(|| panic!("expected add_change_file parent creation error"));
	assert!(
		add_change_parent_error
			.to_string()
			.contains("failed to create")
	);

	let interactive_write_error = add_interactive_change_files(
		fixture.path(),
		&interactive::InteractiveChangeResult {
			targets: vec![interactive::InteractiveTarget {
				id: "core".to_string(),
				bump: BumpSeverity::Patch,
				version: None,
				change_type: None,
			}],
			caused_by: Vec::new(),
			reason: "reason".to_string(),
			details: Some("extra details".to_string()),
		},
		Some(blocking_output.as_path()),
	)
	.err()
	.unwrap_or_else(|| panic!("expected add_interactive_change_files write error"));
	assert!(
		interactive_write_error
			.to_string()
			.contains("failed to write")
	);

	let interactive_default_output = add_interactive_change_files(
		fixture.path(),
		&interactive::InteractiveChangeResult {
			targets: vec![interactive::InteractiveTarget {
				id: "core".to_string(),
				bump: BumpSeverity::Patch,
				version: None,
				change_type: None,
			}],
			caused_by: Vec::new(),
			reason: "reason".to_string(),
			details: None,
		},
		None,
	)
	.unwrap_or_else(|error| panic!("write interactive default changeset: {error}"));
	assert_eq!(interactive_default_output.len(), 1);
	assert!(interactive_default_output[0].starts_with(fixture.path().join(".changeset")));
	assert!(interactive_default_output[0].exists());
}

#[test]
fn run_lockfile_command_in_place_reports_failures() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	let parse_error = run_lockfile_command_in_place(
		root,
		&LockfileCommandExecution {
			command: "'".to_string(),
			cwd: root.to_path_buf(),
			shell: ShellConfig::None,
		},
	)
	.err()
	.unwrap_or_else(|| panic!("expected parse error"));
	assert!(parse_error.to_string().contains("failed to parse command"));

	let empty_error = run_lockfile_command_in_place(
		root,
		&LockfileCommandExecution {
			command: "   ".to_string(),
			cwd: root.to_path_buf(),
			shell: ShellConfig::None,
		},
	)
	.err()
	.unwrap_or_else(|| panic!("expected empty command error"));
	assert!(
		empty_error
			.to_string()
			.contains("lockfile command must not be empty")
	);

	let spawn_error = run_lockfile_command_in_place(
		root,
		&LockfileCommandExecution {
			command: "definitely-not-a-real-command".to_string(),
			cwd: root.to_path_buf(),
			shell: ShellConfig::None,
		},
	)
	.err()
	.unwrap_or_else(|| panic!("expected spawn error"));
	assert!(
		spawn_error
			.to_string()
			.contains("failed to run lockfile command")
	);

	let error = run_lockfile_command_in_place(
		root,
		&LockfileCommandExecution {
			command: "false".to_string(),
			cwd: root.to_path_buf(),
			shell: ShellConfig::Default,
		},
	)
	.err()
	.unwrap_or_else(|| panic!("expected error from failing command"));

	assert!(error.to_string().contains("failed"));

	let both_script = root.join("both.sh");
	fs::write(
		&both_script,
		"#!/bin/sh\necho useful stdout\necho bad stderr >&2\nexit 8\n",
	)
	.unwrap_or_else(|error| panic!("write both script: {error}"));
	fs::set_permissions(&both_script, fs::Permissions::from_mode(0o755))
		.unwrap_or_else(|error| panic!("chmod both script: {error}"));
	let both_error = retry_while_text_file_busy(|| {
		run_lockfile_command_in_place(
			root,
			&LockfileCommandExecution {
				command: both_script.display().to_string(),
				cwd: root.to_path_buf(),
				shell: ShellConfig::None,
			},
		)
	})
	.err()
	.unwrap_or_else(|| panic!("expected both-streams error"));
	let both_text = both_error.to_string();
	assert!(both_text.contains("useful stdout"), "{both_text}");
	assert!(both_text.contains("bad stderr"), "{both_text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_source_changeset_context_dispatches_non_dry_gitlab_and_gitea_enrichment() {
	let mut gitlab_changesets = vec![sample_changeset_with_context()];
	apply_source_changeset_context(
		&sample_source(SourceProvider::GitLab),
		false,
		&mut gitlab_changesets,
	)
	.await;
	let gitlab_context = gitlab_changesets
		.first()
		.and_then(|changeset| changeset.context.as_ref())
		.unwrap_or_else(|| panic!("expected GitLab context"));
	assert_eq!(gitlab_context.provider, HostingProviderKind::GitLab);
	assert_eq!(gitlab_context.host.as_deref(), Some("gitlab.com"));
	assert_eq!(
		gitlab_context
			.introduced
			.as_ref()
			.and_then(|revision| revision.commit.as_ref())
			.and_then(|commit| commit.url.as_deref()),
		Some("https://gitlab.com/group/monochange/-/commit/abc1234567890")
	);

	let mut gitea_changesets = vec![sample_changeset_with_context()];
	apply_source_changeset_context(
		&sample_source(SourceProvider::Gitea),
		false,
		&mut gitea_changesets,
	)
	.await;
	let gitea_context = gitea_changesets
		.first()
		.and_then(|changeset| changeset.context.as_ref())
		.unwrap_or_else(|| panic!("expected Gitea context"));
	assert_eq!(gitea_context.provider, HostingProviderKind::Gitea);
	assert_eq!(gitea_context.host.as_deref(), Some("codeberg.org"));
	assert_eq!(
		gitea_context
			.introduced
			.as_ref()
			.and_then(|revision| revision.commit.as_ref())
			.and_then(|commit| commit.url.as_deref()),
		Some("https://codeberg.org/org/monochange/commit/abc1234567890")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn prepare_release_execution_materializes_configured_lockfile_commands() {
	let fixture = monochange_test_helpers::fs::setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"monochange/cargo-lock-release",
	);
	make_executable(&fixture.path().join("tools/bin/cargo"));
	let config_path = fixture.path().join("monochange.toml");
	let mut config = fs::read_to_string(&config_path)
		.unwrap_or_else(|error| panic!("read monochange.toml: {error}"));
	config.push_str(
		r#"

[[ecosystems.cargo.lockfile_commands]]
command = "tools/bin/cargo"
cwd = "."
"#,
	);
	fs::write(&config_path, config)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));

	let prepared = Box::pin(prepare_release_execution_with_file_diffs(
		fixture.path(),
		false,
		false,
		false,
	))
	.await
	.unwrap_or_else(|error| panic!("prepare release: {error}"));

	assert!(
		prepared
			.phase_timings
			.iter()
			.any(|phase| phase.label == "materialize lockfile command updates")
	);
	assert_eq!(
		fs::read_to_string(fixture.path().join("Cargo.lock"))
			.unwrap_or_else(|error| panic!("read Cargo.lock: {error}"))
			.trim(),
		"[[package]]\nname = \"workflow-core\"\nversion = \"1.1.0\""
	);
}

#[test]
fn dependency_sync_updates_report_manifest_parse_errors() {
	let root = PathBuf::from("/workspace");
	let core = monochange_core::PackageRecord::new(
		monochange_core::Ecosystem::Deno,
		"core",
		root.join("core/deno.json"),
		root.clone(),
		Some(semver::Version::parse("1.0.0").unwrap()),
		monochange_core::PublishState::Public,
	);
	let app = monochange_core::PackageRecord::new(
		monochange_core::Ecosystem::Deno,
		"app",
		root.join("app/deno.json"),
		root.clone(),
		Some(semver::Version::parse("1.0.0").unwrap()),
		monochange_core::PublishState::Public,
	);
	let discovery = monochange_core::DiscoveryReport {
		workspace_root: root.clone(),
		packages: vec![core, app],
		dependencies: Vec::new(),
		version_groups: Vec::new(),
		warnings: Vec::new(),
	};
	let plan = monochange_core::ReleasePlan {
		workspace_root: root.clone(),
		decisions: vec![monochange_core::ReleaseDecision {
			package_id: "deno:core/deno.json".to_string(),
			trigger_type: "direct-change".to_string(),
			recommended_bump: monochange_core::BumpSeverity::Minor,
			planned_version: Some(semver::Version::parse("1.1.0").unwrap()),
			group_id: None,
			reasons: Vec::new(),
			upstream_sources: Vec::new(),
			warnings: Vec::new(),
		}],
		groups: Vec::new(),
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	};
	let updates = vec![
		FileUpdate {
			path: root.join("core/deno.json"),
			content: br#"{"name":"core","version":"1.1.0"}"#.to_vec(),
		},
		FileUpdate {
			path: root.join("app/deno.json"),
			content: b"{".to_vec(),
		},
	];

	let error = build_dependency_sync_updates(&root, &discovery, &plan, &updates).unwrap_err();

	assert!(
		error
			.to_string()
			.contains("failed to parse deno json for sync"),
		"error: {error}"
	);
}

fn test_package(
	root: &std::path::Path,
	name: &str,
	version: &str,
) -> monochange_core::PackageRecord {
	monochange_core::PackageRecord::new(
		monochange_core::Ecosystem::Cargo,
		name,
		root.join(format!("crates/{name}/Cargo.toml")),
		root.to_path_buf(),
		Some(semver::Version::parse(version).unwrap()),
		monochange_core::PublishState::Public,
	)
}

#[test]
fn grouped_no_changeset_prerelease_plan_updates_group_and_state() {
	let root = std::path::PathBuf::from("/workspace");
	let mut member = test_package(&root, "member", "1.2.3");
	member.version_group_id = Some("suite".to_string());
	let discovery = monochange_core::DiscoveryReport {
		workspace_root: root.clone(),
		packages: vec![member],
		dependencies: Vec::new(),
		version_groups: vec![monochange_core::VersionGroup {
			group_id: "suite".to_string(),
			display_name: "Suite".to_string(),
			members: vec!["cargo:crates/member/Cargo.toml".to_string()],
			member_max_bumps: std::collections::BTreeMap::new(),
			mismatch_detected: false,
		}],
		warnings: Vec::new(),
	};
	let mut plan = synthesize_no_changeset_prerelease_plan(&discovery);
	let config = monochange_core::PrereleaseConfiguration {
		enabled: true,
		..Default::default()
	};

	apply_prerelease_versions_to_plan(&mut plan, &discovery, None, &config).unwrap();
	assert_eq!(plan.groups.len(), 1);
	assert_eq!(
		plan.groups[0].planned_version.as_ref().unwrap().to_string(),
		"1.2.3-alpha.0"
	);
	assert_eq!(
		plan.decisions[0].planned_version,
		plan.groups[0].planned_version
	);

	let prepared = build_prerelease_state_update(
		&root,
		&CohortSelector::Default,
		&plan,
		&discovery,
		None,
		&config,
		&[],
	)
	.unwrap();
	let state: serde_json::Value = serde_json::from_slice(&prepared.state_update.content).unwrap();
	assert_eq!(
		state["groups"]["suite"]["latest_prerelease_version"],
		serde_json::json!("1.2.3-alpha.0")
	);
}

// -- seed_versions_from_tag_list --
#[rstest::rstest]
#[case::package("go/custom-tag-baseline/workspace")]
#[case::group("go/custom-group-tag-baseline/workspace")]
fn seed_custom_tag_baseline_uses_configured_owner_instead_of_native_name(#[case] fixture: &str) {
	let root = monochange_test_helpers::fixture_path!(fixture);
	let configuration =
		load_workspace_configuration(&root).expect("custom tag fixture configuration");
	let mut discovery = crate::discover_workspace(&root).expect("custom tag fixture discovery");
	let tag_path = root.parent().expect("scenario directory").join("tags.txt");
	let tags = std::fs::read_to_string(tag_path).expect("read tag fixture");
	let tags = tags.lines().map(str::to_string).collect::<Vec<_>>();
	seed_versions_from_tag_list(&configuration, &mut discovery, &tags);

	assert_eq!(
		discovery
			.packages
			.first()
			.expect("Go module")
			.current_version,
		Some(semver::Version::new(1, 10, 0))
	);
	assert!(discovery.warnings.is_empty());
}

fn go_release_configuration(root: &std::path::Path, body: &str) -> WorkspaceConfiguration {
	std::fs::write(root.join("go.mod"), "module example.com/api\n\ngo 1.22\n")
		.unwrap_or_else(|error| panic!("write go.mod: {error}"));
	std::fs::write(root.join("monochange.toml"), body)
		.unwrap_or_else(|error| panic!("write monochange.toml: {error}"));
	load_workspace_configuration(root)
		.unwrap_or_else(|error| panic!("load workspace configuration: {error}"))
}

fn go_release_record(config_id: Option<&str>) -> monochange_core::PackageRecord {
	let mut record = monochange_core::PackageRecord::new(
		monochange_core::Ecosystem::Go,
		"api",
		std::path::PathBuf::from("go.mod"),
		std::path::PathBuf::from("."),
		None,
		monochange_core::PublishState::Public,
	);

	if let Some(config_id) = config_id {
		record
			.metadata
			.insert("config_id".to_string(), config_id.to_string());
	}

	record
}

fn discovery_with_packages(packages: Vec<monochange_core::PackageRecord>) -> DiscoveryReport {
	DiscoveryReport {
		workspace_root: std::path::PathBuf::from("."),
		packages,
		dependencies: Vec::new(),
		version_groups: Vec::new(),
		warnings: Vec::new(),
	}
}

#[test]
fn seed_versions_from_tag_list_warns_when_no_tag_matches() {
	let fixture = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let configuration = go_release_configuration(
		fixture.path(),
		"[package.\"go:go.mod\"]\npath = \".\"\ntype = \"go\"\nversion_format = \"primary\"\ntag = true\n",
	);
	let mut discovery = discovery_with_packages(vec![go_release_record(None)]);

	seed_versions_from_tag_list(
		&configuration,
		&mut discovery,
		&["other/v1.0.0".to_string()],
	);

	assert!(discovery.packages[0].current_version.is_none());
	assert_eq!(discovery.warnings.len(), 1);
	assert!(
		discovery.warnings[0]
			.contains("no release tag matching `v<version>` found for package `go:go.mod`")
	);
}

fn discover_seed_fixture(
	fixture: &str,
) -> (
	PathBuf,
	monochange_config::LoadedWorkspaceConfiguration,
	DiscoveryReport,
) {
	let root = monochange_test_helpers::fixture_path!(fixture);
	let mut loaded = monochange_config::load_workspace_configuration_with_cohorts(&root)
		.unwrap_or_else(|error| panic!("load fixture {fixture}: {error}"));
	for package in &mut loaded.configuration.packages {
		package.tag = true;
	}
	for group in &mut loaded.configuration.groups {
		group.tag = true;
	}
	let discovery = discover_release_workspace(&root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover fixture {fixture}: {error}"));
	(root, loaded, discovery)
}

fn discovered_version(discovery: &DiscoveryReport, config_id: &str) -> Option<semver::Version> {
	discovery
		.packages
		.iter()
		.find(|package| {
			package
				.metadata
				.get("config_id")
				.is_some_and(|id| id == config_id)
		})
		.unwrap_or_else(|| panic!("missing discovered package `{config_id}`"))
		.current_version
		.clone()
}

fn package_definition_mut<'a>(
	loaded: &'a mut monochange_config::LoadedWorkspaceConfiguration,
	config_id: &str,
) -> &'a mut PackageDefinition {
	loaded
		.configuration
		.packages
		.iter_mut()
		.find(|package| package.id == config_id)
		.unwrap_or_else(|| panic!("missing configured package `{config_id}`"))
}

fn tag_list(tags: &[&str]) -> Vec<String> {
	tags.iter().map(|tag| (*tag).to_string()).collect()
}

fn seed_versions_with_loaded(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	discovery: &mut DiscoveryReport,
	sorted_tags: &[String],
) {
	seed_versions_from_tag_list_with_owner_strategy(
		&loaded.configuration,
		discovery,
		sorted_tags,
		|owner_id| owner_uses_cut_strategy(loaded, owner_id),
	);
}

#[test]
fn seed_versions_with_loaded_seeds_cut_cohort_owners_when_global_strategy_is_rolling() {
	let (_root, loaded, mut discovery) = discover_seed_fixture("cohorts/valid-cut-overrides");
	assert!(workspace_needs_tag_seeding_with_loaded(&loaded, &discovery));

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&[
			"docs/v9.0.0",
			"unrelated/v9.0.0",
			"engine/v2.0.0",
			"bindings/v9.0.0",
			"v4.0.0",
		]),
	);

	assert_eq!(
		discovered_version(&discovery, "docs"),
		Some(semver::Version::new(0, 4, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "engine"),
		Some(semver::Version::new(2, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "js"),
		Some(semver::Version::new(4, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "swift"),
		Some(semver::Version::new(4, 0, 0))
	);
	assert!(discovery.warnings.is_empty());
}

#[test]
fn seed_versions_with_loaded_respects_rolling_override_under_global_cut() {
	let (_root, loaded, mut discovery) =
		discover_seed_fixture("cohorts/valid-single-cut-and-rolling");
	assert!(workspace_needs_tag_seeding_with_loaded(&loaded, &discovery));

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&["app/v9.0.0", "core/v9.0.0", "v2.0.0"]),
	);

	assert_eq!(
		discovered_version(&discovery, "app"),
		Some(semver::Version::new(1, 2, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "core"),
		Some(semver::Version::new(2, 0, 0))
	);
	assert!(discovery.warnings.is_empty());
}

#[test]
fn seed_versions_with_loaded_uses_cohort_definitions_without_resolved_settings() {
	let (_root, mut loaded, mut discovery) = discover_seed_fixture("cohorts/valid-cut-overrides");
	loaded.resolved_cohorts.clear();
	assert!(workspace_needs_tag_seeding_with_loaded(&loaded, &discovery));

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&["docs/v9.0.0", "engine/v2.0.0", "v4.0.0"]),
	);

	assert_eq!(
		discovered_version(&discovery, "docs"),
		Some(semver::Version::new(0, 4, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "engine"),
		Some(semver::Version::new(2, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "js"),
		Some(semver::Version::new(4, 0, 0))
	);

	let (_root, mut loaded, mut discovery) =
		discover_seed_fixture("cohorts/valid-single-cut-and-rolling");
	loaded.resolved_cohorts.clear();

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&["app/v9.0.0", "v2.0.0"]),
	);

	assert_eq!(
		discovered_version(&discovery, "app"),
		Some(semver::Version::new(1, 2, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "core"),
		Some(semver::Version::new(2, 0, 0))
	);
}

#[test]
fn seed_versions_with_loaded_preserves_all_rolling_owners() {
	let (_root, loaded, mut discovery) = discover_seed_fixture("cohorts/valid-rolling-and-groups");
	discovery.packages.push(monochange_core::PackageRecord::new(
		monochange_core::Ecosystem::Cargo,
		"ghost",
		PathBuf::from("ghost/Cargo.toml"),
		PathBuf::from("."),
		None,
		monochange_core::PublishState::Public,
	));
	assert!(!workspace_needs_tag_seeding_with_loaded(
		&loaded, &discovery
	));

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&["api/v9.0.0", "docs/v9.0.0", "sdk/v9.0.0", "v9.0.0"]),
	);

	assert_eq!(
		discovered_version(&discovery, "api"),
		Some(semver::Version::new(1, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "docs"),
		Some(semver::Version::new(0, 1, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "js"),
		Some(semver::Version::new(2, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "swift"),
		Some(semver::Version::new(2, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "worker"),
		Some(semver::Version::new(1, 0, 0))
	);
	assert!(discovery.warnings.is_empty());
}

#[test]
fn seed_versions_with_loaded_seeds_tag_sourced_owners_in_rolling_cohorts() {
	let (root, mut loaded, _discovery) = discover_seed_fixture("cohorts/valid-rolling-and-groups");
	package_definition_mut(&mut loaded, "docs").version_source = VersionSource::Tag;
	let mut discovery = discover_release_workspace(&root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover tag-sourced fixture: {error}"));
	assert!(workspace_needs_tag_seeding_with_loaded(&loaded, &discovery));

	seed_versions_with_loaded(&loaded, &mut discovery, &tag_list(&["docs/v5.0.0"]));

	assert_eq!(
		discovered_version(&discovery, "docs"),
		Some(semver::Version::new(5, 0, 0))
	);
	assert!(discovery.warnings.is_empty());
}

#[test]
fn seed_versions_with_loaded_uses_tag_source_initial_versions_when_no_tag_exists() {
	let (root, mut loaded, _discovery) = discover_seed_fixture("cohorts/valid-rolling-and-groups");
	let docs = package_definition_mut(&mut loaded, "docs");
	docs.version_source = VersionSource::Tag;
	docs.initial_version = Some(semver::Version::new(0, 9, 0));
	let mut discovery = discover_release_workspace(&root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover initial-version fixture: {error}"));

	seed_versions_with_loaded(&loaded, &mut discovery, &[]);

	assert_eq!(
		discovered_version(&discovery, "docs"),
		Some(semver::Version::new(0, 9, 0))
	);
	assert!(discovery.warnings.is_empty());
}

#[test]
fn seed_versions_with_loaded_preserves_no_downgrade_and_tag_disabled_owners() {
	let (_root, loaded, mut discovery) = discover_seed_fixture("cohorts/valid-cut-overrides");

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&["engine/v0.5.0", "v2.0.0"]),
	);

	assert_eq!(
		discovered_version(&discovery, "engine"),
		Some(semver::Version::new(1, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "js"),
		Some(semver::Version::new(3, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "swift"),
		Some(semver::Version::new(3, 0, 0))
	);

	let (root, mut loaded, _discovery) =
		discover_seed_fixture("cohorts/valid-single-cut-and-rolling");
	package_definition_mut(&mut loaded, "core").tag = false;
	let mut discovery = discover_release_workspace(&root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover tag-disabled fixture: {error}"));
	assert!(!workspace_needs_tag_seeding_with_loaded(
		&loaded, &discovery
	));

	seed_versions_with_loaded(&loaded, &mut discovery, &tag_list(&["v2.0.0"]));

	assert_eq!(
		discovered_version(&discovery, "core"),
		Some(semver::Version::new(1, 2, 0))
	);
	assert!(discovery.warnings.is_empty());
}

#[test]
fn seed_versions_with_loaded_preserves_no_cohort_legacy_behavior() {
	let (root, mut loaded, mut discovery) = discover_seed_fixture("cohorts/valid-no-cohorts");
	assert!(!loaded.has_cohorts());
	assert!(!workspace_needs_tag_seeding_with_loaded(
		&loaded, &discovery
	));

	seed_versions_with_loaded(
		&loaded,
		&mut discovery,
		&tag_list(&["app/v3.0.0", "v2.0.0"]),
	);

	assert_eq!(
		discovered_version(&discovery, "app"),
		Some(semver::Version::new(1, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "core"),
		Some(semver::Version::new(1, 0, 0))
	);

	loaded
		.configuration
		.source
		.as_mut()
		.unwrap_or_else(|| panic!("fixture source"))
		.pull_requests
		.strategy = monochange_core::ReleasePullRequestStrategy::Cut;
	loaded.resolved_cohorts.clear();
	let tags = tag_list(&["app/v3.0.0", "v2.0.0"]);
	let mut discovery = discover_release_workspace(&root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover legacy cut fixture: {error}"));
	assert!(workspace_needs_tag_seeding_with_loaded(&loaded, &discovery));

	seed_versions_with_loaded(&loaded, &mut discovery, &tags);

	assert_eq!(
		discovered_version(&discovery, "app"),
		Some(semver::Version::new(3, 0, 0))
	);
	assert_eq!(
		discovered_version(&discovery, "core"),
		Some(semver::Version::new(2, 0, 0))
	);

	let mut configuration_only_discovery = discover_release_workspace(&root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover configuration-only fixture: {error}"));
	seed_versions_from_tag_list(
		&loaded.configuration,
		&mut configuration_only_discovery,
		&tags,
	);
	assert_eq!(
		discovered_version(&configuration_only_discovery, "app"),
		Some(semver::Version::new(3, 0, 0))
	);
	assert_eq!(
		discovered_version(&configuration_only_discovery, "core"),
		Some(semver::Version::new(2, 0, 0))
	);
}

fn github_actions_definition(id: &str, path: &str) -> monochange_core::PackageDefinition {
	monochange_core::PackageDefinition {
		id: id.to_string(),
		path: std::path::PathBuf::from(path),
		package_type: monochange_core::PackageType::GitHubActions,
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
		version_format: monochange_core::VersionFormat::Primary,
		version_source: monochange_core::VersionSource::Tag,
		initial_version: None,
		bump_ceiling: None,
		classification_enforced: None,

		floating_tags: Vec::new(),
		publish: monochange_core::PublishSettings::default(),
		cli: None,
		display_version: None,
		values: BTreeMap::new(),
		prerelease: None,
	}
}

#[test]
fn load_configured_github_actions_package_defaults_manifest_name_without_action_file() {
	let fixture = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let definition = github_actions_definition("actions", ".");

	let record =
		load_configured_github_actions_package(fixture.path(), fixture.path(), &definition)
			.unwrap_or_else(|error| panic!("load github actions package: {error}"));

	assert!(record.manifest_path.ends_with("action.yml"));
	assert_eq!(record.name, "actions");
}

/// A release record in the committed on-disk shape.
///
/// `values` and `labels` are omitted when the flags are false, which covers the
/// record written before release values existed.
fn frozen_record_json(with_values: bool, with_labels: bool) -> String {
	let mut record = serde_json::json!({
		"changedFiles": [],
		"changelogs": [],
		"changesets": [],
		"command": "release",
		"createdAt": "2026-09-19T12:00:00Z",
		"kind": "monochange.releaseRecord",
		"schemaVersion": "0.7",
		"packagePublications": [],
		"releaseTargets": [],
		"releasedPackages": ["app"],
		"updatedChangelogs": [],
		"deletedChangesets": [],
	});

	if with_values {
		record["values"] = serde_json::json!({"app.build": "5"});
	}

	if with_labels {
		record["labels"] = serde_json::json!({"app": "2026.9.1"});
		record["labelInputs"] = serde_json::json!({
			"date": "2026-09-19",
			"time": "120000",
			"ofMonth": 1,
			"ofQuarter": 1,
			"ofYear": 1
		});
	}

	record.to_string()
}

fn versioning_plan(root: &Path, package_id: &str, version: &str) -> monochange_core::ReleasePlan {
	monochange_core::ReleasePlan {
		workspace_root: root.to_path_buf(),
		decisions: vec![monochange_core::ReleaseDecision {
			package_id: package_id.to_string(),
			trigger_type: "direct-change".to_string(),
			recommended_bump: monochange_core::BumpSeverity::Minor,
			planned_version: Some(
				semver::Version::parse(version).unwrap_or_else(|error| panic!("version: {error}")),
			),
			group_id: None,
			reasons: Vec::new(),
			upstream_sources: Vec::new(),
			warnings: Vec::new(),
		}],
		groups: Vec::new(),
		warnings: Vec::new(),
		unresolved_items: Vec::new(),
		compatibility_evidence: Vec::new(),
	}
}

#[tokio::test]
async fn resolve_release_values_for_prepare_reuses_a_frozen_record() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	// The plan is keyed by discovery record id while declared values live under
	// the configured package id, so the record carries both.
	let mut package = monochange_core::PackageRecord::new(
		monochange_core::Ecosystem::Npm,
		"app",
		root.join("package.json"),
		root.to_path_buf(),
		Some(semver::Version::parse("1.0.0").unwrap_or_else(|error| panic!("version: {error}"))),
		monochange_core::PublishState::Public,
	);
	package
		.metadata
		.insert("config_id".to_string(), "app".to_string());
	let record_id = package.id.clone();
	let plan = versioning_plan(root, &record_id, "1.1.0");
	let packages = vec![package];

	// The record is written for the identity the plan resolves to, so the
	// idempotency lookup finds it and returns the values unchanged.
	let targets = vec![monochange_core::ReleaseManifestTarget {
		id: record_id.clone(),
		kind: monochange_core::ReleaseOwnerKind::Package,
		version: "1.1.0".to_string(),
		tag: false,
		release: false,
		version_format: monochange_core::VersionFormat::default(),
		tag_name: String::new(),
		members: Vec::new(),
		rendered_title: String::new(),
		rendered_changelog_title: String::new(),
		floating_tags: Vec::new(),
	}];
	let paths = release_record_paths_for_cohort(root, &targets, &CohortSelector::Default);
	std::fs::create_dir_all(
		paths
			.absolute
			.parent()
			.unwrap_or_else(|| panic!("record parent")),
	)
	.unwrap_or_else(|error| panic!("create record dir: {error}"));
	fs::write(&paths.absolute, frozen_record_json(true, true))
		.unwrap_or_else(|error| panic!("write record: {error}"));

	let configuration = workspace_configuration_with_lockfile_commands();
	let values = resolve_release_values_for_prepare(
		root,
		&configuration,
		&packages,
		&plan,
		&CohortSelector::Default,
	)
	.await
	.unwrap_or_else(|error| panic!("resolve values: {error}"));

	assert_eq!(
		values.values_for("app").get("build"),
		Some(&"5".to_string())
	);
}

#[test]
fn ecosystem_discovery_settings_filter_discovered_packages() {
	use monochange_core::filter_discovered_packages_by_ecosystem_settings;

	fn package(manifest: &str) -> monochange_core::PackageRecord {
		monochange_core::PackageRecord::new(
			monochange_core::Ecosystem::Cargo,
			"pkg",
			PathBuf::from(manifest),
			PathBuf::from(manifest),
			None,
			monochange_core::PublishState::Public,
		)
	}

	fn configuration(settings: monochange_core::EcosystemSettings) -> WorkspaceConfiguration {
		let mut configuration = workspace_configuration_with_lockfile_commands();
		configuration.cargo = settings;
		configuration
	}

	let root = Path::new("/repo");
	let inside = package("/repo/crates/core/Cargo.toml");
	let outside = package("/repo/tools/helper/Cargo.toml");
	let mut warnings = Vec::new();

	// Defaults keep everything.
	let defaults = monochange_core::EcosystemSettings::default();
	let kept = filter_discovered_packages_by_ecosystem_settings(
		root,
		&configuration(defaults.clone()),
		vec![inside.clone(), outside.clone()],
		&mut warnings,
	);
	assert_eq!(kept.len(), 2, "default settings keep every package");

	// roots restricts discovery to packages under the listed directories.
	let mut rooted = defaults.clone();
	rooted.roots = vec!["crates".to_string()];
	let kept = filter_discovered_packages_by_ecosystem_settings(
		root,
		&configuration(rooted),
		vec![inside.clone(), outside.clone()],
		&mut warnings,
	);
	assert_eq!(
		kept.len(),
		1,
		"roots drop packages outside the listed directories"
	);
	assert_eq!(kept[0].manifest_path, inside.manifest_path);

	// exclude removes packages whose manifest matches the glob.
	let mut excluded = defaults.clone();
	excluded.exclude = vec!["tools/**".to_string()];
	let kept = filter_discovered_packages_by_ecosystem_settings(
		root,
		&configuration(excluded),
		vec![inside.clone(), outside.clone()],
		&mut warnings,
	);
	assert_eq!(kept.len(), 1, "exclude globs remove matching manifests");
	assert_eq!(kept[0].manifest_path, inside.manifest_path);

	// enabled = false drops the whole ecosystem.
	let mut disabled = defaults;
	disabled.enabled = Some(false);
	let kept = filter_discovered_packages_by_ecosystem_settings(
		root,
		&configuration(disabled),
		vec![inside, outside],
		&mut warnings,
	);
	assert!(kept.is_empty(), "enabled = false drops the ecosystem");
	assert!(
		warnings.is_empty(),
		"valid settings never warn: {warnings:?}"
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
		"git {args:?} failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn init_versioning_test_repo(root: &Path) {
	run_test_git(root, &["init", "--initial-branch", "main"]);
	run_test_git(root, &["config", "user.name", "monochange-tests"]);
	run_test_git(
		root,
		&["config", "user.email", "monochange-tests@example.com"],
	);
}

fn commit_synthetic_tree(root: &Path, message: &str) -> String {
	run_test_git(root, &["add", "-A"]);
	let tree = run_test_git(root, &["write-tree"]);
	let parent = std::process::Command::new("git")
		.current_dir(root)
		.args(["rev-parse", "--verify", "HEAD"])
		.output()
		.ok()
		.filter(|output| output.status.success())
		.map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());

	let mut cmd = std::process::Command::new("git");
	cmd.current_dir(root)
		.env("GIT_AUTHOR_NAME", "monochange-tests")
		.env("GIT_AUTHOR_EMAIL", "monochange-tests@example.com")
		.env("GIT_AUTHOR_DATE", "2026-12-21T00:00:00Z")
		.env("GIT_COMMITTER_NAME", "monochange-tests")
		.env("GIT_COMMITTER_EMAIL", "monochange-tests@example.com")
		.env("GIT_COMMITTER_DATE", "2026-12-21T00:00:00Z")
		.arg("commit-tree")
		.arg(&tree);
	if let Some(parent_sha) = parent {
		cmd.arg("-p").arg(parent_sha);
	}
	let output = cmd
		.args(["-m", message])
		.output()
		.unwrap_or_else(|error| panic!("git commit-tree: {error}"));
	assert!(
		output.status.success(),
		"git commit-tree failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let commit = String::from_utf8_lossy(&output.stdout).trim().to_string();
	run_test_git(root, &["update-ref", "HEAD", &commit]);
	commit
}

fn make_versioning_test_record(
	id: &str,
	version: &str,
	created_at: &str,
	cohort: Option<&str>,
	label_inputs: monochange_core::versioning::LabelInputs,
	cut_base_commit: Option<&str>,
	synced_from_commit: Option<&str>,
) -> monochange_core::cohort::CohortReleaseRecord {
	let mut wrapped = monochange_core::cohort::CohortReleaseRecord::from(ReleaseRecord {
		schema_version: if cohort.is_some() {
			monochange_core::RELEASE_RECORD_SCHEMA_VERSION.to_string()
		} else {
			crate::release_artifacts::LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION.to_string()
		},
		kind: monochange_core::RELEASE_RECORD_KIND.to_string(),
		created_at: created_at.to_string(),
		command: "release-pr".to_string(),
		version: Some(version.to_string()),
		versions: BTreeMap::from([(id.to_string(), version.to_string())]),
		release_targets: vec![monochange_core::ReleaseRecordTarget {
			id: id.to_string(),
			kind: ReleaseOwnerKind::Package,
			version: version.to_string(),
			version_format: VersionFormat::Primary,
			tag: true,
			release: true,
			tag_name: format!("v{version}"),
			rendered_title: String::new(),
			rendered_changelog_title: String::new(),
			members: Vec::new(),
			floating_tags: Vec::new(),
		}],
		released_packages: vec![id.to_string()],
		changed_files: vec![PathBuf::from("Cargo.toml")],
		package_publications: Vec::new(),
		updated_changelogs: Vec::new(),
		deleted_changesets: Vec::new(),
		changesets: Vec::new(),
		changelogs: Vec::new(),
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs,
		cut_base_commit: cut_base_commit.map(ToString::to_string),
		synced_from_commit: synced_from_commit.map(ToString::to_string),
		provider: None,
	});
	wrapped.cohort = cohort.map(ToString::to_string);
	wrapped
}

fn write_test_cohort_record(path: &Path, record: &monochange_core::cohort::CohortReleaseRecord) {
	fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
	fs::write(path, serde_json::to_string_pretty(record).unwrap()).expect("write");
}

#[tokio::test]
async fn previous_release_versioning_scopes_records_by_cohort() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_versioning_test_repo(root);

	// First commit on main: default cohort v1.0.0.
	let default_record = make_versioning_test_record(
		"cli",
		"1.0.0",
		"2026-12-01T00:00:00Z",
		None,
		monochange_core::versioning::LabelInputs::default(),
		None,
		None,
	);
	write_test_cohort_record(
		&root.join(".monochange/releases/default-1/release.json"),
		&default_record,
	);
	commit_synthetic_tree(root, "chore(release): default 1.0.0");

	// Second commit on main: backend cohort v2.0.0.
	let backend_record = make_versioning_test_record(
		"api",
		"2.0.0",
		"2026-12-02T00:00:00Z",
		Some("backend"),
		monochange_core::versioning::LabelInputs::default(),
		None,
		None,
	);
	write_test_cohort_record(
		&root.join(".monochange/releases/backend-2/release.json"),
		&backend_record,
	);
	commit_synthetic_tree(root, "chore(release): backend 2.0.0");

	let backend = CohortSelector::named("backend").unwrap();
	let frontend = CohortSelector::named("frontend").unwrap();

	let (default_inputs, default_version) =
		previous_release_versioning(root, &CohortSelector::Default).await;
	assert_eq!(default_inputs, None);
	assert_eq!(default_version.as_deref(), Some("1.0.0"));

	let (backend_inputs, backend_version) = previous_release_versioning(root, &backend).await;
	assert_eq!(backend_inputs, None);
	assert_eq!(backend_version.as_deref(), Some("2.0.0"));

	let (frontend_inputs, frontend_version) = previous_release_versioning(root, &frontend).await;
	assert_eq!(frontend_inputs, None);
	assert_eq!(frontend_version, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn previous_release_versioning_preserves_nonempty_context_after_coalesced_sync_commits() {
	let tempdir = tempfile::TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	init_versioning_test_repo(root);

	fs::write(
		root.join("monochange.toml"),
		r#"[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.pull_requests]
strategy = "cut"
base = "main"

[package.core]
path = "."
type = "cargo"
version_format = "primary"
tag = true
release = true
"#,
	)
	.expect("write monochange.toml");
	fs::write(
		root.join("Cargo.toml"),
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\n",
	)
	.expect("write Cargo.toml");
	let base_sha = commit_synthetic_tree(root, "initial");

	let inputs_110 = monochange_core::versioning::LabelInputs {
		date: "2026-12-01".to_string(),
		time: "100000".to_string(),
		of_month: 3,
		of_quarter: 7,
		of_year: 14,
	};
	let inputs_120 = monochange_core::versioning::LabelInputs {
		date: "2026-12-02".to_string(),
		time: "110000".to_string(),
		of_month: 4,
		of_quarter: 8,
		of_year: 15,
	};

	// Two cut release branches on default cohort with non-empty label_inputs.
	run_test_git(root, &["checkout", "-b", "release/v1.1.0", &base_sha]);
	let rec_110 = make_versioning_test_record(
		"core",
		"1.1.0",
		"2026-12-01T10:00:00Z",
		None,
		inputs_110.clone(),
		Some(&base_sha),
		None,
	);
	let path_110 = crate::release_artifacts::ReleasePaths::from_record(root, &rec_110.record);
	write_test_cohort_record(&path_110.absolute, &rec_110);
	let sha_110 = commit_synthetic_tree(root, "chore(release): prepare v1.1.0");
	run_test_git(root, &["tag", "v1.1.0", &sha_110]);

	run_test_git(root, &["checkout", "-b", "release/v1.2.0", &base_sha]);
	let rec_120 = make_versioning_test_record(
		"core",
		"1.2.0",
		"2026-12-02T11:00:00Z",
		None,
		inputs_120.clone(),
		Some(&base_sha),
		None,
	);
	let path_120 = crate::release_artifacts::ReleasePaths::from_record(root, &rec_120.record);
	write_test_cohort_record(&path_120.absolute, &rec_120);
	let sha_120 = commit_synthetic_tree(root, "chore(release): prepare v1.2.0");
	run_test_git(root, &["tag", "v1.2.0", &sha_120]);

	// Coalesce both published cuts onto `main` via actual `execute_sync_release`
	// and commit the resulting synced tree without modifying git config.
	run_test_git(root, &["checkout", "main"]);
	let loaded =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load config");
	let report = crate::release_cut::execute_sync_release(
		root,
		&loaded,
		None,
		Some(monochange_core::SyncMode::BookkeepingOnly),
		false,
	)
	.await
	.expect("sync multiple cut releases");
	assert_eq!(report.synced_record_paths.len(), 2);
	commit_synthetic_tree(root, "chore(release): sync multiple releases");

	let (default_inputs, default_version) =
		previous_release_versioning(root, &CohortSelector::Default).await;
	assert!(
		default_inputs.is_some(),
		"coalesced sync commit must not collapse previous_release_versioning to None"
	);
	let expected_first_inputs = if path_110.relative < path_120.relative {
		(&inputs_110, "1.1.0")
	} else {
		(&inputs_120, "1.2.0")
	};
	assert_eq!(default_inputs.as_ref(), Some(expected_first_inputs.0));
	assert_eq!(default_version.as_deref(), Some(expected_first_inputs.1));

	// Coalesced named-cohort sync commit also preserves non-empty `label_inputs` in cohort scope.
	let backend_inputs = monochange_core::versioning::LabelInputs {
		date: "2026-12-05".to_string(),
		time: "150000".to_string(),
		of_month: 9,
		of_quarter: 12,
		of_year: 21,
	};
	let backend_1 = make_versioning_test_record(
		"api",
		"2.1.0",
		"2026-12-05T15:00:00Z",
		Some("backend"),
		backend_inputs.clone(),
		Some(&base_sha),
		Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
	);
	let backend_2 = make_versioning_test_record(
		"api",
		"2.2.0",
		"2026-12-06T16:00:00Z",
		Some("backend"),
		inputs_120.clone(),
		Some(&base_sha),
		Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
	);
	write_test_cohort_record(
		&root.join(".monochange/releases/aaa-backend-210/release.json"),
		&backend_1,
	);
	write_test_cohort_record(
		&root.join(".monochange/releases/bbb-backend-220/release.json"),
		&backend_2,
	);
	commit_synthetic_tree(root, "chore(release): sync backend releases");

	let backend = CohortSelector::named("backend").unwrap();
	let (got_backend_inputs, got_backend_version) =
		previous_release_versioning(root, &backend).await;
	assert_eq!(got_backend_inputs.as_ref(), Some(&backend_inputs));
	assert_eq!(got_backend_version.as_deref(), Some("2.1.0"));

	// Default cohort lookup still walks past the backend-only sync commit and keeps its context.
	let (walked_default_inputs, walked_default_version) =
		previous_release_versioning(root, &CohortSelector::Default).await;
	assert_eq!(
		walked_default_inputs.as_ref(),
		Some(expected_first_inputs.0)
	);
	assert_eq!(
		walked_default_version.as_deref(),
		Some(expected_first_inputs.1)
	);
}

#[test]
fn stable_manifests_only_require_stable_dependency_versions() {
	let root = Path::new(".");
	let released = |version: &str| BTreeMap::from([("api".to_string(), version.to_string())]);
	let state = PrereleaseState {
		packages: BTreeMap::from([(
			"api".to_string(),
			PrereleaseStateEntry {
				original_stable: Version::new(1, 0, 0),
				planned_stable: Version::new(1, 1, 0),
				latest_prerelease: Version::parse("1.1.0-alpha.0").unwrap(),
				channel: None,
				release_note_changesets: BTreeSet::new(),
			},
		)]),
		..PrereleaseState::default()
	};
	let required = |current: &str, released: &BTreeMap<String, String>, state| {
		let mut package = test_package(root, "api", current);
		package.id = "api".to_string();
		stable_dependency_version(&package, released, state)
	};
	let none = BTreeMap::new();

	// A stable release wins, also when it graduates a series.
	assert_eq!(
		required("1.1.0-alpha.0", &released("1.1.0"), Some(&state)).as_deref(),
		Some("1.1.0")
	);
	// First and repeated prereleases keep the version that is still stable.
	assert_eq!(
		required("1.0.0", &released("1.1.0-alpha.0"), None).as_deref(),
		Some("1.0.0")
	);
	assert_eq!(
		required("1.1.0-alpha.0", &released("1.1.0-alpha.1"), Some(&state)).as_deref(),
		Some("1.0.0")
	);
	// Another cohort's prerelease has no known stable version.
	assert_eq!(required("1.1.0-alpha.0", &none, None), None);
	assert_eq!(required("1.0.0", &none, None).as_deref(), Some("1.0.0"));
}

// -- Cohort-scoped unsynced planning helpers --

fn write_unsynced_test_file(root: &Path, relative: &str, contents: &str) {
	let path = root.join(relative);
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)
			.unwrap_or_else(|error| panic!("mkdir {}: {error}", parent.display()));
	}
	fs::write(&path, contents).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

fn init_unsynced_cohort_workspace(root: &Path, monochange_toml: &str) {
	init_versioning_test_repo(root);
	write_unsynced_test_file(root, "monochange.toml", monochange_toml);
	write_unsynced_test_file(
		root,
		"Cargo.toml",
		"[workspace]\nmembers = [\"crates/api\", \"crates/worker\", \"crates/moved\", \"crates/sdk\", \"crates/web\", \"crates/cli\"]\nresolver = \"2\"\n",
	);
	for (dir, name) in [
		("crates/api", "api"),
		("crates/worker", "worker"),
		("crates/moved", "moved"),
		("crates/sdk", "sdk"),
		("crates/web", "web"),
		("crates/cli", "cli"),
	] {
		write_unsynced_test_file(
			root,
			&format!("{dir}/Cargo.toml"),
			&format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
		);
		write_unsynced_test_file(root, &format!("{dir}/src/lib.rs"), "");
		write_unsynced_test_file(
			root,
			&format!("{dir}/CHANGELOG.md"),
			"# Changelog\n\n## 1.0.0\n\n- Initial\n",
		);
	}
	write_unsynced_test_file(
		root,
		"docs/BACKEND_GROUP_CHANGELOG.md",
		"# Backend Group\n\n## 1.0.0\n\n- Initial\n",
	);
	write_unsynced_test_file(
		root,
		"docs/SDK_GROUP_CHANGELOG.md",
		"# SDK Group\n\n## 1.0.0\n\n- Initial\n",
	);
	write_unsynced_test_file(
		root,
		"docs/BACKEND_USER_NOTES.md",
		"# Backend Notes\n\n## 1.0.0\n\n- Initial\n",
	);
	write_unsynced_test_file(
		root,
		"docs/WEB_USER_NOTES.md",
		"# Web Notes\n\n## 1.0.0\n\n- Initial\n",
	);
	commit_synthetic_tree(root, "chore: initial cohort workspace");
}

fn cohort_unsynced_config(
	source_strategy: &str,
	backend_strategy: Option<&str>,
	sdk_strategy: Option<&str>,
	frontend_strategy: Option<&str>,
) -> String {
	let strategy_block = |cohort_id: &str, strategy: Option<&str>| {
		strategy.map_or_else(String::new, |strategy| {
			format!("\n[cohort.{cohort_id}.pull_requests]\nstrategy = \"{strategy}\"\n")
		})
	};

	format!(
		r#"[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.pull_requests]
strategy = "{source_strategy}"
base = "main"

[changelog.streams.user]

[changelog.outputs.backend_user]
stream = "user"
targets = ["api"]
path = "docs/BACKEND_USER_NOTES.md"

[changelog.outputs.backend_versioned]
stream = "user"
mode = "release"
targets = ["api"]
path = "{{{{ path }}}}/releases/{{{{ id }}}}-v{{{{ version }}}}.md"

[changelog.outputs.group_versioned]
stream = "user"
mode = "release"
targets = ["backend_group"]
path = "docs/releases/{{{{ id }}}}-{{{{ version }}}}.md"

[changelog.outputs.web_user]
stream = "user"
targets = ["web"]
path = "docs/WEB_USER_NOTES.md"

[package.api]
path = "crates/api"
type = "cargo"
changelog = "crates/api/CHANGELOG.md"

[package.worker]
path = "crates/worker"
type = "cargo"
changelog = false

[package.moved]
path = "crates/moved"
type = "cargo"
changelog = "crates/moved/CHANGELOG.md"

[package.sdk]
path = "crates/sdk"
type = "cargo"
changelog = "crates/sdk/CHANGELOG.md"

[package.web]
path = "crates/web"
type = "cargo"
changelog = "crates/web/CHANGELOG.md"

[package.cli]
path = "crates/cli"
type = "cargo"
changelog = "crates/cli/CHANGELOG.md"

[group.backend_group]
packages = ["worker"]
changelog = "docs/BACKEND_GROUP_CHANGELOG.md"

[group.sdk_group]
packages = ["sdk", "moved"]
changelog = "docs/SDK_GROUP_CHANGELOG.md"

[cohort.backend]
members = ["api", "backend_group"]
{backend_block}
[cohort.sdk]
members = ["sdk_group"]
{sdk_block}
[cohort.frontend]
members = ["web"]
{frontend_block}
"#,
		backend_block = strategy_block("backend", backend_strategy),
		sdk_block = strategy_block("sdk", sdk_strategy),
		frontend_block = strategy_block("frontend", frontend_strategy),
	)
}

fn make_unsynced_published_record(
	root: &Path,
	tag_name: &str,
	created_at: &str,
	cohort: Option<&str>,
	deleted_changesets: Vec<PathBuf>,
	handoff_changesets: Vec<String>,
	changelogs: Vec<monochange_core::ReleaseManifestChangelog>,
) -> release_cut::PublishedReleaseRecord {
	let versions = changelogs
		.iter()
		.map(|entry| (entry.owner_id.clone(), entry.notes.title.clone()))
		.collect::<BTreeMap<_, _>>();
	let release_targets = changelogs
		.iter()
		.map(|entry| {
			monochange_core::ReleaseRecordTarget {
				id: entry.owner_id.clone(),
				kind: entry.owner_kind,
				version: entry.notes.title.clone(),
				version_format: VersionFormat::Namespaced,
				tag: true,
				release: true,
				tag_name: tag_name.to_string(),
				rendered_title: entry.notes.title.clone(),
				rendered_changelog_title: entry.notes.title.clone(),
				members: Vec::new(),
				floating_tags: Vec::new(),
			}
		})
		.collect::<Vec<_>>();
	let record = ReleaseRecord {
		schema_version: if cohort.is_some() {
			monochange_core::RELEASE_RECORD_SCHEMA_VERSION.to_string()
		} else {
			crate::release_artifacts::LEGACY_COMPAT_RELEASE_RECORD_SCHEMA_VERSION.to_string()
		},
		kind: monochange_core::RELEASE_RECORD_KIND.to_string(),
		created_at: created_at.to_string(),
		command: "release".to_string(),
		version: release_targets.first().map(|target| target.version.clone()),
		versions,
		release_targets,
		released_packages: changelogs
			.iter()
			.map(|entry| entry.owner_id.clone())
			.collect(),
		changed_files: Vec::new(),
		package_publications: Vec::new(),
		updated_changelogs: changelogs.iter().map(|entry| entry.path.clone()).collect(),
		deleted_changesets,
		changesets: Vec::new(),
		changelogs,
		values: BTreeMap::new(),
		labels: BTreeMap::new(),
		label_inputs: monochange_core::versioning::LabelInputs::default(),
		cut_base_commit: None,
		synced_from_commit: None,
		provider: None,
	};
	let selector = match cohort {
		Some(id) => CohortSelector::named(id).expect("valid cohort id"),
		None => CohortSelector::Default,
	};
	let record_path =
		crate::release_artifacts::ReleasePaths::from_record_for_cohort(root, &record, &selector)
			.relative;
	release_cut::PublishedReleaseRecord {
		tag_name: tag_name.to_string(),
		commit: format!("commit-{tag_name}"),
		record_path,
		record,
		cohort: cohort.map(ToString::to_string),
		handoff_changesets,
	}
}

fn sample_manifest_changelog(
	owner_id: &str,
	owner_kind: ReleaseOwnerKind,
	output: &str,
	path: &str,
	version: &str,
	summary: &str,
) -> monochange_core::ReleaseManifestChangelog {
	monochange_core::ReleaseManifestChangelog {
		owner_id: owner_id.to_string(),
		owner_kind,
		output: output.to_string(),
		stream: if output == monochange_core::DEFAULT_CHANGELOG_OUTPUT {
			monochange_core::DEFAULT_CHANGELOG_STREAM.to_string()
		} else {
			"user".to_string()
		},
		path: PathBuf::from(path),
		format: monochange_core::ChangelogFormat::Monochange,
		notes: monochange_core::ReleaseNotesDocument {
			title: version.to_string(),
			summary: Vec::new(),
			sections: Vec::new(),
		},
		rendered: format!("## {version}\n\n- {summary}\n"),
	}
}

fn commit_unsynced_tag_record(
	root: &Path,
	base_sha: &str,
	branch: &str,
	published: &release_cut::PublishedReleaseRecord,
) -> String {
	run_test_git(root, &["checkout", "-b", branch, base_sha]);
	let mut wrapped = monochange_core::cohort::CohortReleaseRecord::from(published.record.clone());
	wrapped.cohort = published.cohort.clone();
	wrapped.handoff_changesets = published.handoff_changesets.clone();
	write_test_cohort_record(&root.join(&published.record_path), &wrapped);
	let commit = commit_synthetic_tree(root, &format!("chore(release): {}", published.tag_name));
	run_test_git(root, &["tag", &published.tag_name, &commit]);
	commit
}

#[test]
fn workspace_has_effective_cut_cohort_covers_named_implicit_default_rolling_and_legacy() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_unsynced_cohort_workspace(root, &cohort_unsynced_config("rolling", None, None, None));

	// All-rolling cohort workspace -> false.
	let all_rolling =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	assert!(!workspace_has_effective_cut_cohort(&all_rolling));

	// Named cohort cut, default rolling -> true.
	write_unsynced_test_file(
		root,
		"monochange.toml",
		&cohort_unsynced_config("rolling", Some("cut"), None, None),
	);
	let named_cut =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	assert!(workspace_has_effective_cut_cohort(&named_cut));
	assert!(
		named_cut.validate_interim_guards().is_err(),
		"interim cut guard must remain intact"
	);

	// Implicit default cut (`[source.pull_requests].strategy = "cut"`), all named rolling -> true.
	write_unsynced_test_file(
		root,
		"monochange.toml",
		&cohort_unsynced_config("cut", Some("rolling"), Some("rolling"), Some("rolling")),
	);
	let default_cut =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	assert!(workspace_has_effective_cut_cohort(&default_cut));
	assert!(default_cut.validate_interim_guards().is_err());

	// Legacy unconfigured workspaces (no source, rolling, cut).
	let mut legacy_no_source = all_rolling.clone();
	legacy_no_source.cohorts.clear();
	legacy_no_source.resolved_cohorts.clear();
	legacy_no_source.configuration.source = None;
	assert!(!workspace_has_effective_cut_cohort(&legacy_no_source));

	let mut legacy_rolling = all_rolling;
	legacy_rolling.cohorts.clear();
	legacy_rolling.resolved_cohorts.clear();
	assert!(!workspace_has_effective_cut_cohort(&legacy_rolling));

	let mut legacy_cut = default_cut;
	legacy_cut.cohorts.clear();
	legacy_cut.resolved_cohorts.clear();
	assert!(workspace_has_effective_cut_cohort(&legacy_cut));
}

#[tokio::test(flavor = "multi_thread")]
async fn pending_changesets_exclude_those_an_unsynced_cut_released() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_unsynced_cohort_workspace(
		root,
		&cohort_unsynced_config("rolling", Some("cut"), None, None),
	);
	for name in ["released", "new"] {
		write_unsynced_test_file(
			root,
			&format!(".changeset/{name}.md"),
			"---\napi: patch\n---\n\nBackend change.\n",
		);
	}
	let base = commit_synthetic_tree(root, "feat: backend changes");
	let published = make_unsynced_published_record(
		root,
		"backend/v1.0.1",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		vec![PathBuf::from(".changeset/released.md")],
		Vec::new(),
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.0.1",
			"Backend change",
		)],
	);
	commit_unsynced_tag_record(root, &base, "release/backend/v1.0.1", &published);
	run_test_git(root, &["checkout", "main"]);
	let pending = async |config: String| {
		write_unsynced_test_file(root, "monochange.toml", &config);
		let loaded =
			monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
		let changesets = crate::cohort::load_pending_changesets(root, &loaded)
			.await
			.expect("load pending changesets");

		changesets
			.iter()
			.filter_map(|changeset| changeset.path.file_name()?.to_str())
			.map(ToString::to_string)
			.collect::<Vec<_>>()
	};

	assert_eq!(
		pending(cohort_unsynced_config("rolling", Some("cut"), None, None)).await,
		["new.md"]
	);
	assert_eq!(
		pending(cohort_unsynced_config("rolling", None, None, None)).await,
		["new.md", "released.md"],
		"all-rolling workspaces do not scan tags"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn collect_unsynced_for_plan_reads_all_cohorts_when_any_cut_cohort_exists_and_keeps_legacy_and_all_rolling()
 {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_unsynced_cohort_workspace(
		root,
		&cohort_unsynced_config("rolling", Some("cut"), Some("rolling"), Some("rolling")),
	);
	let base_sha = run_test_git(root, &["rev-parse", "HEAD"]);

	let default_pub = make_unsynced_published_record(
		root,
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		vec![PathBuf::from(".changeset/cli-v1.md")],
		Vec::new(),
		vec![sample_manifest_changelog(
			"cli",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/cli/CHANGELOG.md",
			"1.1.0",
			"CLI update",
		)],
	);
	let backend_pub = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-02T00:00:00Z",
		Some("backend"),
		vec![
			PathBuf::from(".changeset/api-v1.md"),
			PathBuf::from(".changeset/moved-v1.md"),
		],
		vec![".changeset/handoff-frontend.md".to_string()],
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.1.0",
			"API update",
		)],
	);
	let sdk_pub = make_unsynced_published_record(
		root,
		"sdk/v1.1.0",
		"2026-06-03T00:00:00Z",
		Some("sdk"),
		vec![PathBuf::from(".changeset/sdk-v1.md")],
		Vec::new(),
		vec![sample_manifest_changelog(
			"sdk",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/sdk/CHANGELOG.md",
			"1.1.0",
			"SDK update",
		)],
	);

	commit_unsynced_tag_record(root, &base_sha, "release/v1.1.0", &default_pub);
	commit_unsynced_tag_record(root, &base_sha, "release/backend/v1.1.0", &backend_pub);
	commit_unsynced_tag_record(root, &base_sha, "release/sdk/v1.1.0", &sdk_pub);
	run_test_git(root, &["checkout", "main"]);
	write_unsynced_test_file(root, "README.md", "advance main\n");
	commit_synthetic_tree(root, "docs: advance main");

	// 1. Named cohort cut + rolling siblings -> single scan collects all cohorts.
	let mixed_named_cut =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let discovered = collect_unsynced_published_releases_for_plan(root, &mixed_named_cut)
		.await
		.expect("collect mixed named cut");
	assert_eq!(
		discovered
			.iter()
			.map(|item| (item.tag_name.as_str(), item.cohort.as_deref()))
			.collect::<Vec<_>>(),
		vec![
			("v1.1.0", None),
			("backend/v1.1.0", Some("backend")),
			("sdk/v1.1.0", Some("sdk")),
		]
	);

	// Even a rolling cohort skips consumed changesets across all unsynced releases
	// while keeping handoffs created by a release pending (not consumed).
	let consumed = release_cut::unsynced_consumed_changeset_paths(root, &discovered);
	assert!(consumed.contains(&PathBuf::from(".changeset/cli-v1.md")));
	assert!(consumed.contains(&PathBuf::from(".changeset/api-v1.md")));
	assert!(consumed.contains(&PathBuf::from(".changeset/moved-v1.md")));
	assert!(consumed.contains(&PathBuf::from(".changeset/sdk-v1.md")));
	assert!(
		!consumed.contains(&PathBuf::from(".changeset/handoff-frontend.md")),
		"handoff changesets created by an upstream release must never be treated as consumed"
	);

	let (stale, pending) = partition_unsynced_changeset_paths(
		root,
		vec![
			root.join(".changeset/api-v1.md"),
			root.join(".changeset/moved-v1.md"),
			root.join(".changeset/handoff-frontend.md"),
			root.join(".changeset/web-v1.md"),
		],
		&consumed,
	);
	assert_eq!(
		stale,
		vec![
			root.join(".changeset/api-v1.md"),
			root.join(".changeset/moved-v1.md"),
		]
	);
	assert_eq!(
		pending,
		vec![
			root.join(".changeset/handoff-frontend.md"),
			root.join(".changeset/web-v1.md"),
		]
	);

	// Empty consumed set keeps all discovered paths as pending.
	let (empty_stale, all_pending) = partition_unsynced_changeset_paths(
		root,
		vec![root.join(".changeset/web-v1.md")],
		&BTreeSet::new(),
	);
	assert!(empty_stale.is_empty());
	assert_eq!(all_pending, vec![root.join(".changeset/web-v1.md")]);

	// 2. Implicit default cut + all named rolling -> still collects all cohorts.
	write_unsynced_test_file(
		root,
		"monochange.toml",
		&cohort_unsynced_config("cut", Some("rolling"), Some("rolling"), Some("rolling")),
	);
	let implicit_default_cut =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let discovered_default_cut =
		collect_unsynced_published_releases_for_plan(root, &implicit_default_cut)
			.await
			.expect("collect implicit default cut");
	assert_eq!(discovered_default_cut.len(), 3);

	// 3. All-rolling cohort workspace -> skips tag scanning altogether.
	write_unsynced_test_file(
		root,
		"monochange.toml",
		&cohort_unsynced_config("rolling", None, None, None),
	);
	let all_rolling =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let discovered_rolling = collect_unsynced_published_releases_for_plan(root, &all_rolling)
		.await
		.expect("collect all rolling");
	assert!(discovered_rolling.is_empty());

	// 4. Legacy unconfigured cut workspace -> keeps default-only collection.
	let mut legacy_cut = implicit_default_cut;
	legacy_cut.cohorts.clear();
	legacy_cut.resolved_cohorts.clear();
	let discovered_legacy = collect_unsynced_published_releases_for_plan(root, &legacy_cut)
		.await
		.expect("collect legacy cut");
	assert_eq!(
		discovered_legacy
			.iter()
			.map(|item| item.tag_name.as_str())
			.collect::<Vec<_>>(),
		vec!["v1.1.0"]
	);
}

#[test]
fn scoped_changelog_carry_forward_prevents_sibling_and_moved_ownership_writes() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_unsynced_cohort_workspace(
		root,
		&cohort_unsynced_config("rolling", Some("cut"), Some("rolling"), Some("rolling")),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");

	// `backend` unsynced release includes:
	// - `api` (still in `backend`, current path) -> carry forward
	// - `backend_group` (still in `backend`, current path) -> carry forward
	// - `api` named output `backend_user` (still in `backend`, current path) -> carry forward
	// - `api` versioned output `backend_versioned` (renders with record version `1.1.0`) -> carry forward
	// - `backend_group` versioned output `group_versioned` (renders with record version `1.1.0`) -> carry forward
	// - `api` obsolete moved default changelog path (`crates/api/OLD_CHANGELOG.md`) -> skip
	// - `worker` disabled default changelog (`changelog = false` now) -> skip
	// - `api` obsolete moved named output path (`docs/OLD_BACKEND_USER_NOTES.md`) -> skip
	// - `api` versioned output with wrong version (`crates/api/releases/api-v0.9.0.md`) -> skip
	// - `api` default output with non-default stream -> skip
	// - `moved` (ownership moved from `backend` to `sdk`!) -> skip
	// - `sdk_group` (ownership moved from `backend` to `sdk`!) -> skip
	// - `api` pointing at `docs/WEB_USER_NOTES.md` (reassigned to `frontend`!) -> skip
	// - `api` pointing at removed/disabled named output `retired_output` -> skip
	// - `api` pointing at `crates/web/CHANGELOG.md` (owned by sibling `frontend`!) -> skip
	// - `removed_pkg` (removed from config) -> skip
	let mut wrong_stream_default = sample_manifest_changelog(
		"api",
		ReleaseOwnerKind::Package,
		monochange_core::DEFAULT_CHANGELOG_OUTPUT,
		"crates/api/CHANGELOG.md",
		"1.1.0",
		"Wrong stream on default output",
	);
	wrong_stream_default.stream = "user".to_string();
	let backend_unsynced = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		Vec::new(),
		Vec::new(),
		vec![
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/api/CHANGELOG.md",
				"1.1.0",
				"Backend API change",
			),
			sample_manifest_changelog(
				"backend_group",
				ReleaseOwnerKind::Group,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"docs/BACKEND_GROUP_CHANGELOG.md",
				"1.1.0",
				"Backend group change",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				"backend_user",
				"docs/BACKEND_USER_NOTES.md",
				"1.1.0",
				"Backend user note",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				"backend_versioned",
				"crates/api/releases/api-v1.1.0.md",
				"1.1.0",
				"Backend versioned release note",
			),
			sample_manifest_changelog(
				"backend_group",
				ReleaseOwnerKind::Group,
				"group_versioned",
				"docs/releases/backend_group-1.1.0.md",
				"1.1.0",
				"Backend group versioned release note",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/api/OLD_CHANGELOG.md",
				"1.1.0",
				"Obsolete moved default changelog",
			),
			sample_manifest_changelog(
				"worker",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/worker/CHANGELOG.md",
				"1.1.0",
				"Disabled package changelog",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				"backend_user",
				"docs/OLD_BACKEND_USER_NOTES.md",
				"1.1.0",
				"Obsolete moved named output",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				"backend_versioned",
				"crates/api/releases/api-v0.9.0.md",
				"1.1.0",
				"Mismatched versioned output path",
			),
			wrong_stream_default,
			sample_manifest_changelog(
				"moved",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/moved/CHANGELOG.md",
				"1.1.0",
				"Moved package change",
			),
			sample_manifest_changelog(
				"sdk_group",
				ReleaseOwnerKind::Group,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"docs/SDK_GROUP_CHANGELOG.md",
				"1.1.0",
				"Moved group change",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				"web_user",
				"docs/WEB_USER_NOTES.md",
				"1.1.0",
				"Reassigned named output",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				"retired_output",
				"docs/RETIRED_NOTES.md",
				"1.1.0",
				"Removed named output",
			),
			sample_manifest_changelog(
				"api",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/web/CHANGELOG.md",
				"1.1.0",
				"Reassigned sibling path",
			),
			sample_manifest_changelog(
				"removed_pkg",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/removed/CHANGELOG.md",
				"1.1.0",
				"Removed package",
			),
		],
	);

	// `default` unsynced release includes `cli` (still default), `moved` (moved to sdk),
	// and `deleted_default_pkg` (removed from config — must not fall back to default!).
	let default_unsynced = make_unsynced_published_record(
		root,
		"v1.1.0",
		"2026-06-02T00:00:00Z",
		None,
		Vec::new(),
		Vec::new(),
		vec![
			sample_manifest_changelog(
				"cli",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/cli/CHANGELOG.md",
				"1.1.0",
				"CLI change",
			),
			sample_manifest_changelog(
				"moved",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/moved/CHANGELOG.md",
				"1.1.0",
				"Moved from default",
			),
			sample_manifest_changelog(
				"deleted_default_pkg",
				ReleaseOwnerKind::Package,
				monochange_core::DEFAULT_CHANGELOG_OUTPUT,
				"crates/deleted/CHANGELOG.md",
				"1.1.0",
				"Removed default package",
			),
		],
	);

	// `sdk` unsynced release only has `sdk` (sibling of `backend`).
	let sdk_unsynced = make_unsynced_published_record(
		root,
		"sdk/v1.1.0",
		"2026-06-03T00:00:00Z",
		Some("sdk"),
		Vec::new(),
		Vec::new(),
		vec![sample_manifest_changelog(
			"sdk",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/sdk/CHANGELOG.md",
			"1.1.0",
			"SDK change",
		)],
	);

	let all_unsynced = vec![backend_unsynced, default_unsynced, sdk_unsynced];
	let backend = CohortSelector::named("backend").unwrap();
	let sdk = CohortSelector::named("sdk").unwrap();
	let frontend = CohortSelector::named("frontend").unwrap();

	// 1. Preparing `backend` carries only `backend`'s own still-owned changelogs.
	let mut backend_file_updates = Vec::new();
	apply_unsynced_changelog_carry_forward(
		root,
		&loaded,
		&backend,
		&all_unsynced,
		&[],
		&mut backend_file_updates,
	)
	.expect("carry forward backend");
	let backend_paths = backend_file_updates
		.iter()
		.map(|update| root_relative(root, &update.path))
		.collect::<BTreeSet<_>>();
	assert_eq!(
		backend_paths,
		BTreeSet::from([
			PathBuf::from("crates/api/CHANGELOG.md"),
			PathBuf::from("crates/api/releases/api-v1.1.0.md"),
			PathBuf::from("docs/BACKEND_GROUP_CHANGELOG.md"),
			PathBuf::from("docs/BACKEND_USER_NOTES.md"),
			PathBuf::from("docs/releases/backend_group-1.1.0.md"),
		])
	);
	let versioned_update = backend_file_updates
		.iter()
		.find(|update| {
			root_relative(root, &update.path) == Path::new("crates/api/releases/api-v1.1.0.md")
		})
		.expect("versioned output update");
	let versioned_text = String::from_utf8(versioned_update.content.clone()).expect("utf8");
	assert!(
		versioned_text.contains("## 1.1.0")
			&& versioned_text.contains("Backend versioned release note"),
		"unexpected versioned output text: {versioned_text}"
	);

	// 2. Preparing `sdk` carries only `sdk`'s own record (never `backend`'s record for `moved`).
	let mut sdk_file_updates = Vec::new();
	apply_unsynced_changelog_carry_forward(
		root,
		&loaded,
		&sdk,
		&all_unsynced,
		&[],
		&mut sdk_file_updates,
	)
	.expect("carry forward sdk");
	let sdk_paths = sdk_file_updates
		.iter()
		.map(|update| root_relative(root, &update.path))
		.collect::<BTreeSet<_>>();
	assert_eq!(
		sdk_paths,
		BTreeSet::from([PathBuf::from("crates/sdk/CHANGELOG.md")])
	);

	// 3. Preparing `default` carries only `cli`, skipping moved and removed owners.
	let mut default_file_updates = Vec::new();
	apply_unsynced_changelog_carry_forward(
		root,
		&loaded,
		&CohortSelector::Default,
		&all_unsynced,
		&[],
		&mut default_file_updates,
	)
	.expect("carry forward default");
	let default_paths = default_file_updates
		.iter()
		.map(|update| root_relative(root, &update.path))
		.collect::<BTreeSet<_>>();
	assert_eq!(
		default_paths,
		BTreeSet::from([PathBuf::from("crates/cli/CHANGELOG.md")])
	);

	// 4. Preparing rolling `frontend` (no unsynced `frontend` records) writes nothing.
	let mut frontend_file_updates = Vec::new();
	apply_unsynced_changelog_carry_forward(
		root,
		&loaded,
		&frontend,
		&all_unsynced,
		&[],
		&mut frontend_file_updates,
	)
	.expect("carry forward frontend");
	assert!(frontend_file_updates.is_empty());

	// 5. Legacy unconfigured workspace carries every record unchanged.
	let mut legacy_loaded = loaded;
	legacy_loaded.cohorts.clear();
	legacy_loaded.resolved_cohorts.clear();
	let scoped_legacy = scope_unsynced_releases_for_changelog_carry_forward(
		root,
		&legacy_loaded,
		&CohortSelector::Default,
		&all_unsynced,
	);
	assert!(matches!(scoped_legacy, std::borrow::Cow::Borrowed(_)));
	assert_eq!(scoped_legacy.len(), all_unsynced.len());
}

#[test]
fn select_deletable_stale_changesets_enforces_same_owner_history_current_ownership_and_safe_attribution()
 {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_unsynced_cohort_workspace(
		root,
		&cohort_unsynced_config("rolling", Some("cut"), Some("rolling"), Some("rolling")),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let discovery =
		discover_release_workspace(root, &loaded.configuration).expect("discover workspace");
	let changeset_context = monochange_config::build_changeset_load_context_with_cohorts(
		&loaded.configuration,
		&discovery.packages,
		&loaded.cohorts,
	);

	// Write stale changesets covering every attribution case.
	write_unsynced_test_file(
		root,
		".changeset/backend-same-owner.md",
		"---\napi: patch\n---\n\nBackend patch.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/backend-group-same-owner.md",
		"---\nbackend_group: minor\n---\n\nBackend group minor.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/default-same-owner.md",
		"---\ncli: patch\n---\n\nCLI patch.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/moved-away-to-sdk.md",
		"---\nmoved: patch\n---\n\nMoved package patch.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/split-across-cohorts.md",
		"---\napi: patch\nmoved: patch\n---\n\nPreviously same cohort, now split.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/unknown-target.md",
		"---\nghost_pkg: patch\n---\n\nRemoved package.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/shared-history.md",
		"---\napi: patch\n---\n\nListed in two cohorts' records.\n",
	);
	write_unsynced_test_file(
		root,
		".changeset/sdk-sibling.md",
		"---\nsdk: patch\n---\n\nSibling sdk patch.\n",
	);

	let backend_unsynced = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		vec![
			PathBuf::from("./.changeset/backend-same-owner.md"),
			PathBuf::from(".changeset/backend-group-same-owner.md"),
			PathBuf::from(".changeset/moved-away-to-sdk.md"),
			PathBuf::from(".changeset/split-across-cohorts.md"),
			PathBuf::from(".changeset/unknown-target.md"),
			PathBuf::from(".changeset/shared-history.md"),
			PathBuf::from(".changeset/missing-on-disk.md"),
		],
		vec![".changeset/handoff-sdk.md".to_string()],
		Vec::new(),
	);
	let default_unsynced = make_unsynced_published_record(
		root,
		"v1.1.0",
		"2026-06-02T00:00:00Z",
		None,
		vec![
			PathBuf::from(".changeset/default-same-owner.md"),
			PathBuf::from(".changeset/shared-history.md"),
		],
		Vec::new(),
		Vec::new(),
	);
	let sdk_unsynced = make_unsynced_published_record(
		root,
		"sdk/v1.1.0",
		"2026-06-03T00:00:00Z",
		Some("sdk"),
		vec![PathBuf::from(".changeset/sdk-sibling.md")],
		Vec::new(),
		Vec::new(),
	);

	let unsynced = vec![backend_unsynced, default_unsynced, sdk_unsynced];
	let all_stale = vec![
		root.join(".changeset/backend-same-owner.md"),
		PathBuf::from(".changeset/backend-group-same-owner.md"),
		root.join(".changeset/default-same-owner.md"),
		root.join(".changeset/moved-away-to-sdk.md"),
		root.join(".changeset/split-across-cohorts.md"),
		root.join(".changeset/unknown-target.md"),
		root.join(".changeset/shared-history.md"),
		root.join(".changeset/sdk-sibling.md"),
		root.join(".changeset/missing-on-disk.md"),
		root.join(".changeset/unattributed.md"),
	];

	let backend = CohortSelector::named("backend").unwrap();
	let sdk = CohortSelector::named("sdk").unwrap();
	let frontend = CohortSelector::named("frontend").unwrap();

	// Empty input -> empty output.
	assert!(
		select_deletable_stale_changeset_paths(
			root,
			&loaded,
			&backend,
			&unsynced,
			&[],
			&changeset_context,
		)
		.is_empty()
	);

	// `backend` deletes ONLY same-owner, currently-backend files; leaves sibling,
	// moved-away, multi-cohort, split, unknown, missing, and unattributed files.
	let backend_deletable = select_deletable_stale_changeset_paths(
		root,
		&loaded,
		&backend,
		&unsynced,
		&all_stale,
		&changeset_context,
	);
	assert_eq!(
		backend_deletable,
		vec![
			root.join(".changeset/backend-same-owner.md"),
			PathBuf::from(".changeset/backend-group-same-owner.md"),
		]
	);

	// `sdk` deletes ONLY `.changeset/sdk-sibling.md` — it does NOT delete
	// `.changeset/moved-away-to-sdk.md` even though `moved` now belongs to `sdk`,
	// because `backend` consumed it historically.
	let sdk_deletable = select_deletable_stale_changeset_paths(
		root,
		&loaded,
		&sdk,
		&unsynced,
		&all_stale,
		&changeset_context,
	);
	assert_eq!(sdk_deletable, vec![root.join(".changeset/sdk-sibling.md")]);

	// `default` deletes ONLY `.changeset/default-same-owner.md`.
	let default_deletable = select_deletable_stale_changeset_paths(
		root,
		&loaded,
		&CohortSelector::Default,
		&unsynced,
		&all_stale,
		&changeset_context,
	);
	assert_eq!(
		default_deletable,
		vec![root.join(".changeset/default-same-owner.md")]
	);

	// Rolling `frontend` has no same-owner unsynced history -> deletes nothing.
	let frontend_deletable = select_deletable_stale_changeset_paths(
		root,
		&loaded,
		&frontend,
		&unsynced,
		&all_stale,
		&changeset_context,
	);
	assert!(frontend_deletable.is_empty());

	// Legacy unconfigured workspace retains existing behavior (returns all stale paths).
	let mut legacy_loaded = loaded.clone();
	legacy_loaded.cohorts.clear();
	legacy_loaded.resolved_cohorts.clear();
	let legacy_deletable = select_deletable_stale_changeset_paths(
		root,
		&legacy_loaded,
		&CohortSelector::Default,
		&unsynced,
		&all_stale,
		&changeset_context,
	);
	assert_eq!(legacy_deletable, all_stale);
}

#[tokio::test(flavor = "multi_thread")]
async fn prepare_cohort_release_execution_keeps_interim_guard_all_rolling_and_legacy_cut_paths() {
	// 1. Configured workspace with a cut cohort is still blocked by the interim guard.
	let cut_cohort_dir = tempfile::TempDir::new().expect("tempdir");
	let cut_root = cut_cohort_dir.path();
	init_unsynced_cohort_workspace(
		cut_root,
		&cohort_unsynced_config("rolling", Some("cut"), None, None),
	);
	write_unsynced_test_file(
		cut_root,
		".changeset/web.md",
		"---\nweb: patch\n---\n\nFrontend change.\n",
	);
	let cut_loaded =
		monochange_config::load_workspace_configuration_with_cohorts(cut_root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();
	let guard_err = prepare_release_execution_with_loaded_for_cohort(
		cut_root,
		&cut_loaded,
		&frontend,
		true,
		false,
		false,
	)
	.await
	.expect_err("interim cut guard must remain enforced")
	.to_string();
	assert!(
		guard_err.contains("do not support `strategy = \"cut\"` yet"),
		"unexpected guard error: {guard_err}"
	);

	// 2. All-rolling cohort workspace ignores unmerged tags and never touches sibling files.
	let rolling_dir = tempfile::TempDir::new().expect("tempdir");
	let rolling_root = rolling_dir.path();
	init_unsynced_cohort_workspace(
		rolling_root,
		&cohort_unsynced_config("rolling", None, None, None),
	);
	let rolling_base = run_test_git(rolling_root, &["rev-parse", "HEAD"]);
	let stray_unsynced = make_unsynced_published_record(
		rolling_root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		vec![PathBuf::from(".changeset/web.md")],
		Vec::new(),
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.1.0",
			"Stray backend tag",
		)],
	);
	commit_unsynced_tag_record(
		rolling_root,
		&rolling_base,
		"release/backend/v1.1.0",
		&stray_unsynced,
	);
	run_test_git(rolling_root, &["checkout", "main"]);
	write_unsynced_test_file(
		rolling_root,
		".changeset/web.md",
		"---\nweb: patch\n---\n\nFrontend change.\n",
	);
	write_unsynced_test_file(
		rolling_root,
		".changeset/api.md",
		"---\napi: patch\n---\n\nBackend change.\n",
	);
	let rolling_loaded =
		monochange_config::load_workspace_configuration_with_cohorts(rolling_root).expect("load");
	let rolling_exec = prepare_release_execution_with_loaded_for_cohort(
		rolling_root,
		&rolling_loaded,
		&frontend,
		false,
		false,
		false,
	)
	.await
	.expect("prepare rolling cohort");
	assert_eq!(rolling_exec.prepared_release.released_packages, vec!["web"]);
	assert_eq!(
		rolling_exec.prepared_release.deleted_changesets,
		vec![PathBuf::from(".changeset/web.md")]
	);
	assert!(
		rolling_root.join(".changeset/api.md").is_file(),
		"sibling cohort changeset must remain untouched"
	);
	assert!(
		!fs::read_to_string(rolling_root.join("crates/api/CHANGELOG.md"))
			.expect("read api changelog")
			.contains("Stray backend tag"),
		"all-rolling cohort must not carry forward changelogs from stray tags"
	);

	// 3. Legacy unconfigured cut workspace skips consumed notes, carries forward changelogs,
	//    and deletes stale consumed notes on `!dry_run`.
	let legacy_dir = tempfile::TempDir::new().expect("tempdir");
	let legacy_root = legacy_dir.path();
	init_versioning_test_repo(legacy_root);
	write_unsynced_test_file(
		legacy_root,
		"monochange.toml",
		r#"[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.pull_requests]
strategy = "cut"
base = "main"

[package.core]
path = "."
type = "cargo"
changelog = "CHANGELOG.md"
"#,
	);
	write_unsynced_test_file(
		legacy_root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
	);
	write_unsynced_test_file(legacy_root, "src/lib.rs", "");
	write_unsynced_test_file(
		legacy_root,
		"CHANGELOG.md",
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
	);
	let legacy_base = commit_synthetic_tree(legacy_root, "chore: initial legacy workspace");
	let legacy_unsynced = make_unsynced_published_record(
		legacy_root,
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		vec![PathBuf::from(".changeset/stale.md")],
		Vec::new(),
		vec![sample_manifest_changelog(
			"core",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"CHANGELOG.md",
			"1.1.0",
			"Previous cut release",
		)],
	);
	commit_unsynced_tag_record(
		legacy_root,
		&legacy_base,
		"release/v1.1.0",
		&legacy_unsynced,
	);
	run_test_git(legacy_root, &["checkout", "main"]);
	write_unsynced_test_file(
		legacy_root,
		".changeset/stale.md",
		"---\ncore: minor\n---\n\nAlready shipped in v1.1.0.\n",
	);
	write_unsynced_test_file(
		legacy_root,
		".changeset/fresh.md",
		"---\ncore: patch\n---\n\nFresh patch.\n",
	);
	let legacy_loaded =
		monochange_config::load_workspace_configuration_with_cohorts(legacy_root).expect("load");
	let legacy_exec = prepare_release_execution_with_loaded_for_cohort(
		legacy_root,
		&legacy_loaded,
		&CohortSelector::Default,
		false,
		false,
		false,
	)
	.await
	.expect("prepare legacy cut");
	assert!(!legacy_root.join(".changeset/stale.md").exists());
	assert!(!legacy_root.join(".changeset/fresh.md").exists());
	let deleted = legacy_exec
		.prepared_release
		.deleted_changesets
		.iter()
		.cloned()
		.collect::<BTreeSet<_>>();
	assert_eq!(
		deleted,
		BTreeSet::from([
			PathBuf::from(".changeset/fresh.md"),
			PathBuf::from(".changeset/stale.md"),
		])
	);
	let changelog_text =
		fs::read_to_string(legacy_root.join("CHANGELOG.md")).expect("read changelog");
	assert!(
		changelog_text.contains("## 1.1.0") && changelog_text.contains("Previous cut release"),
		"legacy cut must carry forward unsynced changelog: {changelog_text}"
	);
	assert!(
		changelog_text.contains("Fresh patch"),
		"legacy cut must include new release note: {changelog_text}"
	);
	assert!(
		!changelog_text.contains("Already shipped in v1.1.0"),
		"legacy cut must skip already-consumed changeset: {changelog_text}"
	);
}

fn init_unsynced_handoff_repo(root: &Path, config: &str) -> String {
	init_versioning_test_repo(root);
	write_unsynced_test_file(root, "monochange.toml", config);
	write_unsynced_test_file(
		root,
		"Cargo.toml",
		"[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
	);
	for (name, extra_deps) in [
		("api", ""),
		("sdk", "api = { version = \"^1.0.0\", path = \"../api\" }\n"),
		("web", "api = { version = \"^1.0.0\", path = \"../api\" }\n"),
		("cli", "api = { version = \"^1.0.0\", path = \"../api\" }\n"),
	] {
		write_unsynced_test_file(
			root,
			&format!("crates/{name}/Cargo.toml"),
			&format!(
				"[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2021\"\n\n[dependencies]\n{extra_deps}"
			),
		);
		write_unsynced_test_file(root, &format!("crates/{name}/src/lib.rs"), "");
		write_unsynced_test_file(
			root,
			&format!("crates/{name}/CHANGELOG.md"),
			"# Changelog\n\n## 1.0.0\n\n- Initial\n",
		);
	}
	commit_synthetic_tree(root, "chore: initial cohort handoff workspace")
}

fn unsynced_handoff_config(
	source_strategy: &str,
	backend_strategy: &str,
	sdk_strategy: &str,
	frontend_strategy: &str,
	frontend_prerelease: bool,
) -> String {
	let prerelease_block = if frontend_prerelease {
		"\n[package.web.prerelease]\nenabled = true\nchannel = \"alpha\"\nkeep_changesets = true\n"
	} else {
		""
	};

	format!(
		r#"[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.pull_requests]
strategy = "{source_strategy}"
base = "main"

[package.api]
path = "crates/api"
type = "cargo"
changelog = "crates/api/CHANGELOG.md"

[package.sdk]
path = "crates/sdk"
type = "cargo"
changelog = "crates/sdk/CHANGELOG.md"

[package.web]
path = "crates/web"
type = "cargo"
changelog = "crates/web/CHANGELOG.md"
{prerelease_block}
[package.cli]
path = "crates/cli"
type = "cargo"
changelog = "crates/cli/CHANGELOG.md"

[cohort.backend]
members = ["api"]
cross_cohort_bumps = "handoff"

[cohort.backend.pull_requests]
strategy = "{backend_strategy}"

[cohort.sdk]
members = ["sdk"]
cross_cohort_bumps = "handoff"

[cohort.sdk.pull_requests]
strategy = "{sdk_strategy}"

[cohort.frontend]
members = ["web"]
cross_cohort_bumps = "handoff"

[cohort.frontend.pull_requests]
strategy = "{frontend_strategy}"
"#
	)
}

fn render_test_handoff(
	loaded: &monochange_config::LoadedWorkspaceConfiguration,
	dependents: &[&str],
	caused_by: &[&str],
	source: &str,
	version: &str,
) -> (String, String) {
	let dependents_set = dependents.iter().copied().collect::<BTreeSet<_>>();
	let caused_by_vec = caused_by
		.iter()
		.map(ToString::to_string)
		.collect::<Vec<_>>();
	let (file_name, contents) = crate::cohort_handoff::render_handoff_changeset_markdown(
		&loaded.configuration,
		&dependents_set,
		&caused_by_vec,
		source,
		&Version::parse(version).expect("semver"),
	)
	.expect("render canonical handoff");
	(format!(".changeset/{file_name}"), contents)
}

fn commit_unsynced_tag_with_handoffs(
	root: &Path,
	base_sha: &str,
	branch: &str,
	published: &release_cut::PublishedReleaseRecord,
	blobs: &[(&str, &str)],
) -> String {
	run_test_git(root, &["checkout", "-b", branch, base_sha]);
	for (path, contents) in blobs {
		write_unsynced_test_file(root, path, contents);
	}
	let mut wrapped = monochange_core::cohort::CohortReleaseRecord::from(published.record.clone());
	wrapped.cohort = published.cohort.clone();
	wrapped.handoff_changesets = published.handoff_changesets.clone();
	write_test_cohort_record(&root.join(&published.record_path), &wrapped);
	let commit = commit_synthetic_tree(root, &format!("chore(release): {}", published.tag_name));
	run_test_git(root, &["tag", &published.tag_name, &commit]);
	commit
}

#[tokio::test(flavor = "multi_thread")]
async fn unsynced_handoffs_plan_named_and_default_cohorts_with_sibling_isolation_fingerprints_and_real_commit()
 {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	let base_sha = init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("rolling", "cut", "cut", "rolling", false),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");

	// Public interim guards remain enforced on cut+cohort workspaces.
	let frontend = CohortSelector::named("frontend").unwrap();
	assert!(
		prepare_release_execution_with_loaded_for_cohort(
			root, &loaded, &frontend, true, false, false
		)
		.await
		.is_err()
	);
	assert!(
		preview_cohort_release_read_only(root, &loaded, &frontend)
			.await
			.is_err()
	);

	// Publish unsynced frozen `backend/v1.1.0` emitting handoffs for `web` (frontend),
	// `sdk` (sdk), and `cli` (implicit default). `main` has NO `.changeset/` directory.
	let (web_handoff_path, web_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["api"], "api", "1.1.0");
	let (sdk_handoff_path, sdk_handoff_contents) =
		render_test_handoff(&loaded, &["sdk"], &["api"], "api", "1.1.0");
	let (cli_handoff_path, cli_handoff_contents) =
		render_test_handoff(&loaded, &["cli"], &["api"], "api", "1.1.0");

	let backend_pub = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		vec![PathBuf::from(".changeset/api-v1.md")],
		vec![
			web_handoff_path.clone(),
			sdk_handoff_path.clone(),
			cli_handoff_path.clone(),
		],
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.1.0",
			"API feature",
		)],
	);
	commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/backend/v1.1.0",
		&backend_pub,
		&[
			(&web_handoff_path, &web_handoff_contents),
			(&sdk_handoff_path, &sdk_handoff_contents),
			(&cli_handoff_path, &cli_handoff_contents),
		],
	);
	run_test_git(root, &["checkout", "main"]);
	assert!(!root.join(".changeset").exists());

	// 1. Dry-run rolling named consumer `frontend` with ZERO disk changesets.
	let dry_exec = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("dry-run rolling frontend from virtual handoff");
	assert_eq!(dry_exec.prepared_release.released_packages, vec!["web"]);
	assert_eq!(dry_exec.prepared_release.version.as_deref(), Some("1.0.1"));
	assert_eq!(
		dry_exec.prepared_release.changeset_paths,
		vec![root.join(&web_handoff_path)]
	);
	assert!(dry_exec.prepared_release.deleted_changesets.is_empty());
	assert!(dry_exec.prepared_release.changelogs.iter().any(|entry| {
		entry.owner_id == "web" && entry.rendered.contains("Updated `api` to 1.1.0")
	}));
	let dry_fp = dry_exec
		.cohort_fingerprint
		.clone()
		.expect("virtual handoff must produce a cohort fingerprint");
	// Dry-run must not create any files on disk.
	assert!(!root.join(".changeset").exists());
	assert!(
		run_test_git(root, &["status", "--porcelain"]).is_empty(),
		"dry-run must leave working tree clean"
	);

	// 2. Dry-run implicit `default` cohort (`cli`) with ZERO disk changesets and sibling isolation.
	let default_dry = prepare_cohort_release_execution(
		root,
		&loaded,
		&CohortSelector::Default,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("dry-run implicit default cohort from virtual handoff");
	assert_eq!(default_dry.prepared_release.released_packages, vec!["cli"]);
	assert_eq!(
		default_dry.prepared_release.changeset_paths,
		vec![root.join(&cli_handoff_path)]
	);
	assert!(default_dry.cohort_fingerprint.is_some());
	assert!(!root.join(".changeset").exists());

	// 3. Real local preparation for rolling `frontend` (no live providers).
	let real_exec = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		false,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("real local preparation for rolling frontend");
	assert_eq!(real_exec.prepared_release.released_packages, vec!["web"]);
	assert_eq!(
		real_exec.prepared_release.deleted_changesets,
		vec![PathBuf::from(&web_handoff_path)]
	);
	assert_eq!(
		real_exec.cohort_fingerprint,
		Some(dry_fp.clone()),
		"real preparation fingerprint must match dry-run fingerprint"
	);
	assert!(
		!root.join(&web_handoff_path).exists(),
		"real preparation must never create virtual handoff file on disk"
	);
	assert!(
		fs::read_to_string(root.join("crates/web/CHANGELOG.md"))
			.expect("read web changelog")
			.contains("Updated `api` to 1.1.0")
	);
	assert!(
		!fs::read_to_string(root.join("crates/sdk/CHANGELOG.md"))
			.expect("read sdk changelog")
			.contains("Updated `api`"),
		"sibling cohort sdk changelog must stay untouched"
	);

	// 4. Real commit path (no live providers) writes durable record and never stages virtual file.
	let cli_command = monochange_core::CliCommandDefinition {
		name: "release".to_string(),
		help_text: None,
		dry_run: false,
		inputs: Vec::new(),
		steps: Vec::new(),
	};
	let manifest = crate::release_artifacts::build_release_manifest(
		&cli_command,
		&real_exec.prepared_release,
		Some("release"),
	);
	let record_path = crate::release_artifacts::write_release_record_file_for_cohort(
		root,
		loaded.configuration.source.as_ref(),
		&manifest,
		&frontend,
		&real_exec.handoff_changesets,
		None,
	)
	.expect("write durable release record");
	let record_text = fs::read_to_string(&record_path).expect("read record");
	assert!(
		record_text.contains(&web_handoff_path),
		"durable release record must record consumed virtual handoff: {record_text}"
	);

	let mut cli_ctx = crate::tests::cli_context_for_tests();
	cli_ctx.root = root.to_path_buf();
	cli_ctx.handoff_changesets = real_exec.handoff_changesets.clone();
	let frontend_source = crate::cohort::effective_source(&loaded, &frontend)
		.expect("resolve effective frontend source");
	let commit_plan = crate::release_artifacts::preflight_release_commit(
		root,
		&cli_ctx,
		Some(&frontend_source),
		&manifest,
		crate::release_artifacts::ReleaseCommitScope::Cohort(&frontend),
	)
	.await
	.expect("preflight rolling frontend release commit");
	let commit_report = crate::release_artifacts::commit_release_for_cohort(
		root,
		&cli_ctx,
		Some(&frontend_source),
		&manifest,
		&commit_plan,
		true,
		false,
		false,
	)
	.await
	.expect("commit rolling frontend release");
	assert!(commit_report.commit.is_some());
	assert!(
		!commit_report
			.tracked_paths
			.contains(&PathBuf::from(&web_handoff_path)),
		"virtual handoff must not appear in CommitReleaseReport.tracked_paths: {:?}",
		commit_report.tracked_paths
	);
	let committed_files = run_test_git(root, &["show", "--name-status", "--format=", "HEAD"]);
	assert!(
		!committed_files.contains(&web_handoff_path),
		"git commit must never stage or delete virtual handoff: {committed_files}"
	);
	assert!(
		committed_files.contains("crates/web/Cargo.toml")
			&& committed_files.contains("crates/web/CHANGELOG.md")
			&& committed_files.contains(".monochange/releases/frontend-"),
		"expected real release outputs in commit: {committed_files}"
	);

	// 5. Re-running planning after durable commit on `main` (while `backend/v1.1.0`
	//    is still unsynced!) excludes the already-consumed handoff so it cannot
	//    be planned twice.
	let second_run = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect("re-plan frontend after durable consume");
	assert!(
		second_run.prepared_release.released_packages.is_empty(),
		"consumed virtual handoff must not be planned twice"
	);

	// 6. Sibling cohort `sdk` STILL sees its own unconsumed virtual handoff.
	let sdk = CohortSelector::named("sdk").unwrap();
	let sdk_dry = prepare_cohort_release_execution(
		root,
		&loaded,
		&sdk,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("sdk still sees its own virtual handoff");
	assert_eq!(sdk_dry.prepared_release.released_packages, vec!["sdk"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn implicit_default_cut_handoff_and_mixed_disk_plus_virtual_commit_stage_only_real_deletions()
{
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	// Implicit `default` cohort uses `strategy = "cut"`, named `frontend` is rolling.
	let base_sha = init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("cut", "rolling", "rolling", "rolling", false),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();

	let (web_handoff_path, web_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["cli"], "cli", "1.1.0");
	let default_pub = make_unsynced_published_record(
		root,
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		vec![PathBuf::from(".changeset/cli-v1.md")],
		vec![web_handoff_path.clone()],
		vec![sample_manifest_changelog(
			"cli",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/cli/CHANGELOG.md",
			"1.1.0",
			"CLI feature",
		)],
	);
	commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/v1.1.0",
		&default_pub,
		&[(&web_handoff_path, &web_handoff_contents)],
	);
	run_test_git(root, &["checkout", "main"]);

	// Commit a real disk changeset for `web` on `main`.
	write_unsynced_test_file(
		root,
		".changeset/web-extra.md",
		"---\nweb: minor\n---\n\n# Frontend minor feature\n",
	);
	commit_synthetic_tree(root, "chore: add web disk changeset");

	// Capture fingerprint with virtual handoff, then verify matching fingerprint if
	// identical handoff were on disk.
	let virtual_dry = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("dry-run mixed disk + virtual");
	let virtual_fp = virtual_dry
		.cohort_fingerprint
		.clone()
		.expect("fingerprint expected");

	write_unsynced_test_file(root, &web_handoff_path, &web_handoff_contents);
	let disk_dry = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("dry-run deduplicated disk copy");
	assert_eq!(
		disk_dry
			.cohort_fingerprint
			.as_ref()
			.map(monochange_hosting::cohort::CohortFingerprint::changesets),
		Some(virtual_fp.changesets()),
		"pre-sync virtual handoff and identical post-sync disk handoff must share changesets digest"
	);
	fs::remove_file(root.join(&web_handoff_path)).expect("remove temp disk copy");

	// Real local preparation + real commit path.
	let exec = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		false,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("prepare mixed disk + virtual");
	assert_eq!(exec.prepared_release.version.as_deref(), Some("1.1.0"));
	assert!(!root.join(".changeset/web-extra.md").exists());
	assert!(!root.join(&web_handoff_path).exists());
	assert_eq!(
		exec.prepared_release
			.deleted_changesets
			.iter()
			.cloned()
			.collect::<BTreeSet<_>>(),
		BTreeSet::from([
			PathBuf::from(".changeset/web-extra.md"),
			PathBuf::from(&web_handoff_path),
		])
	);

	let cli_command = monochange_core::CliCommandDefinition {
		name: "release".to_string(),
		help_text: None,
		dry_run: false,
		inputs: Vec::new(),
		steps: Vec::new(),
	};
	let manifest = crate::release_artifacts::build_release_manifest(
		&cli_command,
		&exec.prepared_release,
		Some("release"),
	);
	crate::release_artifacts::write_release_record_file_for_cohort(
		root,
		loaded.configuration.source.as_ref(),
		&manifest,
		&frontend,
		&exec.handoff_changesets,
		None,
	)
	.expect("write durable release record");
	let mut cli_ctx = crate::tests::cli_context_for_tests();
	cli_ctx.root = root.to_path_buf();
	cli_ctx.handoff_changesets = exec.handoff_changesets.clone();
	let frontend_source = crate::cohort::effective_source(&loaded, &frontend)
		.expect("resolve effective frontend source");
	let commit_plan = crate::release_artifacts::preflight_release_commit(
		root,
		&cli_ctx,
		Some(&frontend_source),
		&manifest,
		crate::release_artifacts::ReleaseCommitScope::Cohort(&frontend),
	)
	.await
	.expect("preflight mixed release commit");
	let report = crate::release_artifacts::commit_release_for_cohort(
		root,
		&cli_ctx,
		Some(&frontend_source),
		&manifest,
		&commit_plan,
		true,
		false,
		false,
	)
	.await
	.expect("commit mixed release");
	assert!(
		report
			.tracked_paths
			.contains(&PathBuf::from(".changeset/web-extra.md")),
		"real deleted disk changeset must stay in tracked_paths"
	);
	assert!(
		!report
			.tracked_paths
			.contains(&PathBuf::from(&web_handoff_path)),
		"virtual handoff must stay out of tracked_paths"
	);
	let committed_files = run_test_git(root, &["show", "--name-status", "--format=", "HEAD"]);
	assert!(
		committed_files.contains("D\t.changeset/web-extra.md"),
		"real deleted disk changeset must be staged and committed as deleted: {committed_files}"
	);
	assert!(
		!committed_files.contains(&web_handoff_path),
		"virtual handoff must not appear in git commit tree changes: {committed_files}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn unsynced_handoffs_deduplicate_detect_conflicts_and_exclude_consumed_and_stale_handoffs() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	let base_sha = init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("rolling", "cut", "cut", "rolling", false),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();

	let (web_handoff_path, web_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["api"], "api", "1.1.0");
	let backend_v1 = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		Vec::new(),
		vec![web_handoff_path.clone()],
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.1.0",
			"Backend 1.1.0",
		)],
	);
	let backend_v1_commit = commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/backend/v1.1.0",
		&backend_v1,
		&[(&web_handoff_path, &web_handoff_contents)],
	);
	// Second unsynced record referencing the exact same handoff blob -> deduplicates cleanly.
	let backend_v1_dup = make_unsynced_published_record(
		root,
		"backend/v1.1.1",
		"2026-06-02T00:00:00Z",
		Some("backend"),
		Vec::new(),
		vec![web_handoff_path.clone()],
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.1.1",
			"Backend 1.1.1",
		)],
	);
	let backend_v1_dup_commit = commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/backend/v1.1.1",
		&backend_v1_dup,
		&[(&web_handoff_path, &web_handoff_contents)],
	);
	run_test_git(root, &["checkout", "main"]);

	// 1. Duplicate identical handoff across two unsynced records deduplicates to one.
	let dup_exec = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("duplicate identical unsynced handoffs should deduplicate");
	assert_eq!(dup_exec.prepared_release.changeset_paths.len(), 1);

	// 2. Identical disk copy + recorded unsynced copy deduplicates to the single disk copy.
	write_unsynced_test_file(root, &web_handoff_path, &web_handoff_contents);
	let disk_dup = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("identical disk and recorded handoff should deduplicate");
	assert_eq!(disk_dup.prepared_release.changeset_paths.len(), 1);

	// 3. Conflicting disk copy vs recorded unsynced handoff fails clearly.
	write_unsynced_test_file(
		root,
		&web_handoff_path,
		"---\nweb:\n  bump: minor\n  caused_by:\n    - api\n---\n\n# Conflicting edit\n",
	);
	let conflict_err = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect_err("conflicting disk copy must fail")
	.to_string();
	assert!(
		conflict_err.contains("conflicting handoff changeset"),
		"{conflict_err}"
	);
	fs::remove_file(root.join(&web_handoff_path)).expect("cleanup conflicting file");

	// 4. Handoff already consumed by another unsynced release record is excluded.
	let frontend_unsynced_consumer = make_unsynced_published_record(
		root,
		"frontend/v1.0.1",
		"2026-06-03T00:00:00Z",
		Some("frontend"),
		vec![PathBuf::from(&web_handoff_path)],
		Vec::new(),
		Vec::new(),
	);
	commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/frontend/v1.0.1",
		&frontend_unsynced_consumer,
		&[],
	);
	run_test_git(root, &["checkout", "main"]);
	let consumed_by_unsynced = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect("consumed handoff should be excluded");
	assert!(
		consumed_by_unsynced
			.prepared_release
			.released_packages
			.is_empty()
	);

	// Remove the unsynced consumer tag and instead mark both upstream records synced
	// on disk (stale handoff from already-synced releases) + test stale disk copy
	// consumed by a durable release on main.
	run_test_git(root, &["tag", "-d", "frontend/v1.0.1"]);
	for (pub_record, commit_sha) in [
		(&backend_v1, &backend_v1_commit),
		(&backend_v1_dup, &backend_v1_dup_commit),
	] {
		let mut synced =
			monochange_core::cohort::CohortReleaseRecord::from(pub_record.record.clone());
		synced.record.synced_from_commit = Some(commit_sha.clone());
		synced.cohort = pub_record.cohort.clone();
		synced.handoff_changesets = pub_record.handoff_changesets.clone();
		write_test_cohort_record(&root.join(&pub_record.record_path), &synced);
	}
	let after_sync = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect("synced upstream releases should emit no virtual handoffs");
	assert!(after_sync.prepared_release.released_packages.is_empty());

	// Even if a stale handoff file appears on disk after a durable release on main
	// already consumed it, it is not planned again.
	write_unsynced_test_file(root, &web_handoff_path, &web_handoff_contents);
	let durable_frontend = make_unsynced_published_record(
		root,
		"frontend/v1.0.1",
		"2026-06-04T00:00:00Z",
		Some("frontend"),
		vec![PathBuf::from(&web_handoff_path)],
		Vec::new(),
		Vec::new(),
	);
	let mut durable_wrapped =
		monochange_core::cohort::CohortReleaseRecord::from(durable_frontend.record.clone());
	durable_wrapped.cohort = Some("frontend".to_string());
	write_test_cohort_record(&root.join(&durable_frontend.record_path), &durable_wrapped);
	let stale_disk = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect("stale disk handoff already consumed durably should be excluded");
	assert!(stale_disk.prepared_release.released_packages.is_empty());

	// Corrupt durable `release.json` fails clearly when a candidate handoff exists,
	// rather than silently replaying a potentially consumed handoff.
	write_unsynced_test_file(
		root,
		".monochange/releases/corrupt-1234/release.json",
		"{bad",
	);
	let corrupt_err = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect_err("corrupt durable release record must fail when candidate handoffs exist")
	.to_string();
	assert!(
		corrupt_err.contains("failed to parse durable release record"),
		"{corrupt_err}"
	);

	// Without any candidate handoffs (no canonical disk handoffs and no unsynced
	// handoff records), the durable consumption scan is skipped so unrelated
	// workspaces stay unchanged.
	fs::remove_file(root.join(&web_handoff_path)).expect("remove disk handoff");
	write_unsynced_test_file(
		root,
		".changeset/web-ordinary.md",
		"---\nweb: patch\n---\n\n# Ordinary note\n",
	);
	let ordinary_exec = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("unrelated workspace with no candidate handoffs must skip durable handoff scan");
	assert_eq!(
		ordinary_exec.prepared_release.released_packages,
		vec!["web"]
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn unsynced_handoffs_reject_invalid_paths_missing_blobs_and_non_canonical_contents() {
	let cases = [
		(
			"traversal path",
			"../outside.md".to_string(),
			None,
			"invalid handoff changeset path",
		),
		(
			"arbitrary non-handoff file",
			".changeset/feature.md".to_string(),
			Some(("---\nweb: patch\n---\n\n# Feature\n").to_string()),
			"invalid handoff changeset path",
		),
		(
			"missing blob at release commit",
			".changeset/handoff-0123456789abcdef.md".to_string(),
			None,
			"was not found at release commit",
		),
		(
			"hash mismatch",
			".changeset/handoff-0123456789abcdef.md".to_string(),
			Some(
				"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n"
					.to_string(),
			),
			"content hash does not match",
		),
	];

	for (label, handoff_path, blob_contents, expected_err) in cases {
		let tempdir = tempfile::TempDir::new().expect("tempdir");
		let root = tempdir.path();
		let base_sha = init_unsynced_handoff_repo(
			root,
			&unsynced_handoff_config("rolling", "cut", "rolling", "rolling", false),
		);
		let loaded =
			monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
		let frontend = CohortSelector::named("frontend").unwrap();

		let backend_pub = make_unsynced_published_record(
			root,
			"backend/v1.1.0",
			"2026-06-01T00:00:00Z",
			Some("backend"),
			Vec::new(),
			vec![handoff_path.clone()],
			Vec::new(),
		);
		let blobs = blob_contents
			.as_deref()
			.map(|content| vec![(handoff_path.as_str(), content)])
			.unwrap_or_default();
		commit_unsynced_tag_with_handoffs(
			root,
			&base_sha,
			"release/backend/v1.1.0",
			&backend_pub,
			&blobs,
		);
		run_test_git(root, &["checkout", "main"]);

		let err = prepare_cohort_release_execution(
			root,
			&loaded,
			&frontend,
			true,
			false,
			false,
			SourceAnalysis::Run,
		)
		.await
		.expect_err(&format!("case `{label}` must fail"))
		.to_string();
		assert!(
			err.contains(expected_err),
			"case `{label}` expected `{expected_err}`, got `{err}`"
		);
	}

	// Forged major bump whose filename matches its hash must still be rejected.
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	let base_sha = init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("rolling", "cut", "rolling", "rolling", false),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();
	let forged =
		"---\nweb:\n  bump: major\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n";
	let forged_path = format!(
		".changeset/{}",
		monochange_graph::handoff_changeset_file_name(crate::prepared_release_cache::content_hash(
			forged.as_bytes()
		))
	);
	let backend_pub = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		Vec::new(),
		vec![forged_path.clone()],
		Vec::new(),
	);
	commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/backend/v1.1.0",
		&backend_pub,
		&[(&forged_path, forged)],
	);
	run_test_git(root, &["checkout", "main"]);
	let forged_err = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect_err("forged major bump handoff must fail")
	.to_string();
	assert!(
		forged_err.contains("non-canonical target metadata"),
		"{forged_err}"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn unsynced_handoffs_preserve_prerelease_retention_and_no_cohort_behavior() {
	// 1. Prerelease retention on consuming cohort (`keep_changesets = true`).
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	let base_sha = init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("rolling", "cut", "rolling", "rolling", true),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();
	let (web_handoff_path, web_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["api"], "api", "1.1.0");
	let backend_pub = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		Vec::new(),
		vec![web_handoff_path.clone()],
		Vec::new(),
	);
	commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/backend/v1.1.0",
		&backend_pub,
		&[(&web_handoff_path, &web_handoff_contents)],
	);
	run_test_git(root, &["checkout", "main"]);

	// First prerelease includes the virtual handoff, records it in prerelease state,
	// does NOT mark it deleted, and does NOT create `.changeset/` on disk.
	let pre1 = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		false,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("first prerelease from virtual handoff");
	assert_eq!(pre1.prepared_release.released_packages, vec!["web"]);
	assert_eq!(
		pre1.prepared_release.version.as_deref(),
		Some("1.0.1-alpha.0")
	);
	assert!(
		pre1.prepared_release.deleted_changesets.is_empty(),
		"prerelease with keep_changesets=true must retain virtual handoff"
	);
	assert!(!root.join(&web_handoff_path).exists());
	let state_text = fs::read_to_string(root.join(".monochange/prerelease-state/frontend.json"))
		.expect("read prerelease state");
	assert!(
		state_text.contains(&web_handoff_path),
		"prerelease state must record retained virtual handoff: {state_text}"
	);

	// Second prerelease run on same channel prunes unchanged prerelease.
	let pre2 = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect("second prerelease run");
	assert!(
		pre2.prepared_release.released_packages.is_empty(),
		"already-covered virtual handoff must not trigger a duplicate prerelease"
	);

	// Graduating `web` to stable consumes the virtual handoff into `deleted_changesets`
	// without attempting to delete a nonexistent file from disk.
	write_unsynced_test_file(
		root,
		"monochange.toml",
		&unsynced_handoff_config("rolling", "cut", "rolling", "rolling", false),
	);
	let stable_loaded =
		monochange_config::load_workspace_configuration_with_cohorts(root).expect("reload stable");
	let graduated = prepare_cohort_release_execution(
		root,
		&stable_loaded,
		&frontend,
		false,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("graduate to stable consuming virtual handoff");
	assert_eq!(graduated.prepared_release.version.as_deref(), Some("1.0.1"));
	assert_eq!(
		graduated.prepared_release.deleted_changesets,
		vec![PathBuf::from(&web_handoff_path)]
	);
	assert!(!root.join(&web_handoff_path).exists());

	// 2. No-cohort legacy cut workspace ignores `handoff_changesets` on unsynced records.
	let legacy_dir = tempfile::TempDir::new().expect("legacy tempdir");
	let legacy_root = legacy_dir.path();
	init_versioning_test_repo(legacy_root);
	write_unsynced_test_file(
		legacy_root,
		"monochange.toml",
		r#"[source]
provider = "github"
owner = "monochange"
repo = "monochange"

[source.pull_requests]
strategy = "cut"
base = "main"

[package.core]
path = "."
type = "cargo"
changelog = "CHANGELOG.md"
"#,
	);
	write_unsynced_test_file(
		legacy_root,
		"Cargo.toml",
		"[package]\nname = \"core\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
	);
	write_unsynced_test_file(legacy_root, "src/lib.rs", "");
	write_unsynced_test_file(
		legacy_root,
		"CHANGELOG.md",
		"# Changelog\n\n## 1.0.0\n\n- Initial\n",
	);
	let legacy_base = commit_synthetic_tree(legacy_root, "chore: initial legacy");
	let legacy_pub = make_unsynced_published_record(
		legacy_root,
		"v1.1.0",
		"2026-06-01T00:00:00Z",
		None,
		Vec::new(),
		vec!["../ignored-without-cohorts.md".to_string()],
		Vec::new(),
	);
	commit_unsynced_tag_with_handoffs(
		legacy_root,
		&legacy_base,
		"release/v1.1.0",
		&legacy_pub,
		&[],
	);
	run_test_git(legacy_root, &["checkout", "main"]);
	let legacy_loaded =
		monochange_config::load_workspace_configuration_with_cohorts(legacy_root).expect("load");
	let legacy_exec = prepare_release_execution_with_loaded_for_cohort(
		legacy_root,
		&legacy_loaded,
		&CohortSelector::Default,
		true,
		false,
		true,
	)
	.await
	.expect("no-cohort legacy cut must ignore handoff_changesets");
	assert!(legacy_exec.prepared_release.released_packages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn durable_consumed_handoff_keeps_distinct_pending_on_disk_handoff() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("rolling", "cut", "cut", "rolling", false),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();

	let (consumed_handoff_path, consumed_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["api"], "api", "1.1.0");
	let (pending_handoff_path, pending_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["api"], "api", "1.2.0");
	assert_ne!(
		consumed_handoff_path, pending_handoff_path,
		"test requires two distinct canonical handoff paths"
	);

	let durable_frontend = make_unsynced_published_record(
		root,
		"frontend/v1.0.1",
		"2026-06-04T00:00:00Z",
		Some("frontend"),
		vec![PathBuf::from(&consumed_handoff_path)],
		Vec::new(),
		Vec::new(),
	);
	let mut durable_wrapped =
		monochange_core::cohort::CohortReleaseRecord::from(durable_frontend.record.clone());
	durable_wrapped.cohort = Some("frontend".to_string());
	write_test_cohort_record(&root.join(&durable_frontend.record_path), &durable_wrapped);

	write_unsynced_test_file(root, &consumed_handoff_path, &consumed_handoff_contents);
	write_unsynced_test_file(root, &pending_handoff_path, &pending_handoff_contents);

	let exec = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		true,
		SourceAnalysis::Run,
	)
	.await
	.expect("pending distinct on-disk handoff must remain planable");

	assert_eq!(
		exec.prepared_release.changeset_paths,
		vec![root.join(&pending_handoff_path)],
		"durable consumed handoff must be omitted while pending distinct handoff remains"
	);
	assert!(
		!exec
			.prepared_release
			.changeset_paths
			.contains(&root.join(&consumed_handoff_path)),
		"durable consumed handoff must not be planned"
	);
	assert_eq!(
		exec.prepared_release
			.changesets
			.iter()
			.map(|changeset| changeset.path.clone())
			.collect::<Vec<_>>(),
		vec![PathBuf::from(&pending_handoff_path)],
		"only the pending handoff may load into the release plan"
	);
	assert_eq!(exec.prepared_release.released_packages, vec!["web"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn cohort_handoff_fingerprint_tracks_selected_changesets_and_ignores_sibling_edits() {
	let tempdir = tempfile::TempDir::new().expect("tempdir");
	let root = tempdir.path();
	let base_sha = init_unsynced_handoff_repo(
		root,
		&unsynced_handoff_config("rolling", "cut", "cut", "rolling", false),
	);
	let loaded = monochange_config::load_workspace_configuration_with_cohorts(root).expect("load");
	let frontend = CohortSelector::named("frontend").unwrap();

	let own_path = ".changeset/web-own.md";
	let sibling_path = ".changeset/sdk-sibling.md";
	write_unsynced_test_file(root, own_path, "---\nweb: patch\n---\n\n# Own web change\n");
	write_unsynced_test_file(
		root,
		sibling_path,
		"---\nsdk: patch\n---\n\n# Sibling sdk change\n",
	);
	commit_synthetic_tree(root, "chore: add cohort disk changesets");

	let disk_only = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("disk-only frontend preparation");
	assert_eq!(
		disk_only.prepared_release.changeset_paths,
		vec![root.join(own_path)],
		"sibling-only disk changeset must stay out of the selected cohort"
	);
	let disk_digest = disk_only
		.cohort_fingerprint
		.clone()
		.expect("disk-only fingerprint")
		.changesets()
		.to_string();

	let (web_handoff_path, web_handoff_contents) =
		render_test_handoff(&loaded, &["web"], &["api"], "api", "1.1.0");
	let backend_pub = make_unsynced_published_record(
		root,
		"backend/v1.1.0",
		"2026-06-01T00:00:00Z",
		Some("backend"),
		vec![PathBuf::from(".changeset/api-v1.md")],
		vec![web_handoff_path.clone()],
		vec![sample_manifest_changelog(
			"api",
			ReleaseOwnerKind::Package,
			monochange_core::DEFAULT_CHANGELOG_OUTPUT,
			"crates/api/CHANGELOG.md",
			"1.1.0",
			"API feature",
		)],
	);
	commit_unsynced_tag_with_handoffs(
		root,
		&base_sha,
		"release/backend/v1.1.0",
		&backend_pub,
		&[(&web_handoff_path, &web_handoff_contents)],
	);
	run_test_git(root, &["checkout", "main"]);

	let with_virtual = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("frontend preparation with virtual handoff");
	let mut expected_paths = vec![root.join(own_path), root.join(&web_handoff_path)];
	expected_paths.sort();
	assert_eq!(
		with_virtual.prepared_release.changeset_paths, expected_paths,
		"selected cohort must include its own disk changeset and virtual handoff"
	);
	let base_digest = with_virtual
		.cohort_fingerprint
		.clone()
		.expect("virtual handoff fingerprint")
		.changesets()
		.to_string();
	assert_ne!(
		base_digest, disk_digest,
		"virtual handoff must contribute to the selected cohort changesets digest"
	);

	write_unsynced_test_file(
		root,
		sibling_path,
		"---\nsdk: patch\n---\n\n# Sibling sdk change edited\n",
	);
	let sibling_edited = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("frontend preparation after sibling edit");
	assert_eq!(
		sibling_edited.prepared_release.changeset_paths, expected_paths,
		"sibling edit must not change the selected cohort's changeset paths"
	);
	let sibling_digest = sibling_edited
		.cohort_fingerprint
		.clone()
		.expect("sibling edit fingerprint")
		.changesets()
		.to_string();
	assert_eq!(
		sibling_digest, base_digest,
		"sibling-only edits must keep the selected cohort changesets digest stable"
	);

	write_unsynced_test_file(
		root,
		own_path,
		"---\nweb: patch\n---\n\n# Own web change edited\n",
	);
	let own_edited = prepare_cohort_release_execution(
		root,
		&loaded,
		&frontend,
		true,
		false,
		false,
		SourceAnalysis::Run,
	)
	.await
	.expect("frontend preparation after own edit");
	assert_eq!(
		own_edited.prepared_release.changeset_paths, expected_paths,
		"own edit must keep the selected cohort's changeset paths"
	);
	let own_digest = own_edited
		.cohort_fingerprint
		.clone()
		.expect("own edit fingerprint")
		.changesets()
		.to_string();
	assert_ne!(
		own_digest, sibling_digest,
		"editing the selected cohort's own changeset contents must change its changesets digest"
	);
}
