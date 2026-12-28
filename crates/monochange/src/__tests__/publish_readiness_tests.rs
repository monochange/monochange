#![allow(clippy::disallowed_methods)]
use super::*;

fn trusted_registry_client() -> monochange_publish::Client {
	monochange_publish::registry_client().unwrap_or_else(|error| panic!("registry client: {error}"))
}

fn trusted_registry_not_found() -> &'static [u8] {
	b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
}

fn trusted_registry_mock(
	response: &'static [u8],
) -> (
	monochange_publish::RegistryEndpoints,
	std::thread::JoinHandle<()>,
) {
	let listener = std::net::TcpListener::bind("127.0.0.1:0")
		.unwrap_or_else(|error| panic!("bind registry mock: {error}"));
	let address = listener
		.local_addr()
		.unwrap_or_else(|error| panic!("registry mock address: {error}"));
	listener
		.set_nonblocking(true)
		.unwrap_or_else(|error| panic!("set nonblocking: {error}"));
	let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
	let thread = std::thread::spawn(move || {
		while std::time::Instant::now() < deadline {
			match listener.accept() {
				Ok((mut stream, _)) => {
					// macOS accepted sockets inherit the listener's O_NONBLOCK
					// flag; switch back to blocking before reading or writing.
					stream
						.set_nonblocking(false)
						.unwrap_or_else(|error| panic!("set blocking: {error}"));
					let mut request = [0_u8; 2048];
					let _ = std::io::Read::read(&mut stream, &mut request);
					let _ = std::io::Write::write_all(&mut stream, response);
					return;
				}
				Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
					std::thread::sleep(std::time::Duration::from_millis(25));
				}
				Err(_) => return,
			}
		}
	});
	let mut endpoints = monochange_publish::RegistryEndpoints::from_env();
	endpoints.npm_registry = format!("http://{address}");
	(endpoints, thread)
}

fn sample_publish_outcome(
	status: package_publish::PackagePublishStatus,
) -> package_publish::PackagePublishOutcome {
	package_publish::PackagePublishOutcome {
		package: "core".to_string(),
		ecosystem: Ecosystem::Cargo,
		registry: "crates_io".to_string(),
		version: "1.2.3".to_string(),
		status,
		message: "ready to publish core 1.2.3".to_string(),
		placeholder: false,
		trusted_publishing: package_publish::TrustedPublishingOutcome {
			status: package_publish::TrustedPublishingStatus::Disabled,
			repository: None,
			workflow: None,
			environment: None,
			setup_url: None,
			message: "trusted publishing disabled".to_string(),
		},
		command: None,
		stdout: None,
		stderr: None,
		rate_limit: None,
		deferred_to: None,
	}
}

fn sample_source() -> PublishReadinessSource<'static> {
	PublishReadinessSource {
		from: "HEAD",
		resolved_commit: "resolved123",
		record_commit: "record123",
	}
}

fn sample_readiness_report(packages: Vec<PublishReadinessPackage>) -> PublishReadinessReport {
	PublishReadinessReport {
		schema_version: PUBLISH_READINESS_SCHEMA_VERSION,
		kind: PUBLISH_READINESS_KIND.to_string(),
		status: PublishReadinessGlobalStatus::Ready,
		from: "HEAD".to_string(),
		resolved_commit: "resolved123".to_string(),
		record_commit: "record123".to_string(),
		package_set_fingerprint: package_set_fingerprint(&packages),
		input_fingerprint: "fnv1a64:sample".to_string(),
		packages,
		publish_order: Vec::new(),
		order_findings: Vec::new(),
		cross_cohort_dependencies: None,
		require_published: false,
		require_trusted_publisher: false,
	}
}

fn sample_report_context(root: &Path) -> ReportBuildContext<'_> {
	ReportBuildContext {
		root,
		configuration: Box::leak(Box::new(sample_configuration(root))),
		source: None,
		record_order: None,
		requests: Vec::new(),
		workspace_packages: Vec::new(),
		env_map: BTreeMap::new(),
		registry_transport: None,
		cross_cohort: None,
		requirements: PublishReadinessRequirements::default(),
	}
}

fn sample_readiness_package() -> PublishReadinessPackage {
	PublishReadinessPackage {
		package: "core".to_string(),
		ecosystem: Ecosystem::Cargo,
		registry: "crates.io".to_string(),
		version: "1.2.3".to_string(),
		status: PublishReadinessPackageStatus::Ready,
		message: "ready to publish core 1.2.3".to_string(),
		trusted_publishing: None,
		published: None,
		trusted_publisher: None,
	}
}

fn readiness_package(
	package: &str,
	registry: &str,
	status: PublishReadinessPackageStatus,
) -> PublishReadinessPackage {
	PublishReadinessPackage {
		package: package.to_string(),
		registry: registry.to_string(),
		status,
		message: format!("{package} readiness"),
		..sample_readiness_package()
	}
}

fn sample_configuration(root: &Path) -> WorkspaceConfiguration {
	WorkspaceConfiguration {
		root_path: root.to_path_buf(),
		defaults: monochange_core::WorkspaceDefaults::default(),
		changelog: monochange_core::ChangelogSettings::default(),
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

fn sample_package_definition(
	id: &str,
	path: &str,
	package_type: PackageType,
) -> monochange_core::PackageDefinition {
	monochange_core::PackageDefinition {
		id: id.to_string(),
		path: PathBuf::from(path),
		package_type,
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
		version_format: monochange_core::VersionFormat::default(),
		version_source: monochange_core::VersionSource::default(),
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
fn publish_readiness_input_fingerprint_tracks_publish_inputs() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let mut configuration = sample_configuration(root);
	configuration.packages = vec![
		sample_package_definition("cargo", "crates/core", PackageType::Cargo),
		sample_package_definition("npm", "packages/web", PackageType::Npm),
		sample_package_definition("deno", "packages/deno", PackageType::Deno),
		sample_package_definition("dart", "packages/dart", PackageType::Dart),
		sample_package_definition("dart", "packages/flutter", PackageType::Dart),
		sample_package_definition("python", "packages/python", PackageType::Python),
	];

	write_test_file(root.join("monochange.toml"), b"[workspace]\n");
	write_test_file(root.join("Cargo.toml"), b"[workspace]\n");
	write_test_file(root.join("package.json"), br#"{"private":true}"#);
	write_test_file(root.join("pnpm-lock.yaml"), b"lockfileVersion: '9.0'\n");
	write_test_file(root.join(".npmrc"), b"provenance=true\n");
	write_test_file(
		root.join("crates/core/Cargo.toml"),
		b"[package]\nname='core'\n",
	);
	write_test_file(root.join("crates/core/Cargo.lock"), b"version = 4\n");
	write_test_file(root.join("packages/web/package.json"), br#"{"name":"web"}"#);

	write_test_file(
		root.join("packages/web/pnpm-lock.yaml"),
		b"lockfileVersion: '9.0'\n",
	);
	write_test_file(root.join("packages/deno/deno.jsonc"), b"{}\n");
	write_test_file(root.join("packages/dart/pubspec.yaml"), b"name: dart\n");
	write_test_file(
		root.join("packages/flutter/pubspec.yaml"),
		b"name: flutter\n",
	);
	write_test_file(
		root.join("packages/python/pyproject.toml"),
		b"[project]\nname='python'\n",
	);

	let paths = publish_readiness_input_paths(root, &configuration);
	let relative_paths: BTreeSet<_> = paths
		.iter()
		.map(|path| readiness_relative_path(root, path))
		.collect();
	let expected_paths = BTreeSet::from([
		".npmrc".to_string(),
		"Cargo.toml".to_string(),
		"crates/core/Cargo.lock".to_string(),
		"crates/core/Cargo.toml".to_string(),
		"monochange.toml".to_string(),
		"package.json".to_string(),
		"packages/dart/pubspec.yaml".to_string(),
		"packages/deno/deno.jsonc".to_string(),
		"packages/flutter/pubspec.yaml".to_string(),
		"packages/python/pyproject.toml".to_string(),
		"packages/web/package.json".to_string(),
		"packages/web/pnpm-lock.yaml".to_string(),
		"pnpm-lock.yaml".to_string(),
	]);
	assert_eq!(relative_paths, expected_paths);
	assert!(package_manifest_names_for_type("unknown").is_empty());

	let initial_fingerprint = publish_readiness_input_fingerprint(root, &configuration)
		.unwrap_or_else(|error| panic!("initial fingerprint: {error}"));
	write_test_file(
		root.join("packages/web/package.json"),
		br#"{"name":"web","type":"module"}"#,
	);
	let changed_fingerprint = publish_readiness_input_fingerprint(root, &configuration)
		.unwrap_or_else(|error| panic!("changed fingerprint: {error}"));

	assert_ne!(initial_fingerprint, changed_fingerprint);
	assert!(initial_fingerprint.starts_with("fnv1a64:"));
}

fn write_test_file(path: impl AsRef<Path>, contents: &[u8]) {
	let path = path.as_ref();
	let parent = path.parent().unwrap_or(Path::new("."));
	fs::create_dir_all(parent)
		.unwrap_or_else(|error| panic!("create {}: {error}", parent.display()));
	fs::write(path, contents).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

#[test]
fn render_report_supports_json_text_and_markdown() {
	let mut report = sample_readiness_report(vec![sample_readiness_package()]);
	report.publish_order = vec!["core".to_string()];
	report.order_findings.push(PublishOrderFinding {
		package: None,
		message: "release record publication order differs".to_string(),
		blocking: false,
		kind: None,
	});
	report.packages[0].trusted_publishing = Some(TrustedPublishingReadiness {
		status: TrustedPublishingReadinessStatus::ManualVerificationRequired,
		message: "verify the registry-side trusted publisher configuration".to_string(),
	});

	let text = render_report(&report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("text report: {error}"));
	insta::assert_snapshot!(text);
	let markdown = render_report(&report, OutputFormat::Markdown)
		.unwrap_or_else(|error| panic!("markdown report: {error}"));
	assert!(markdown.contains("## Publish readiness"));
	assert!(markdown.contains("Release record: `record123`"));
	assert!(markdown.contains("Trusted publishing"));
	assert!(markdown.contains("Publish order: `core`"));
	assert!(markdown.contains("Order finding (note)"));

	let json = render_report(&report, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("json report: {error}"));
	assert!(json.contains("\"status\": \"ready\""));
	assert!(json.contains("\"kind\": \"monochange.publishReadiness\""));
	assert!(json.contains("\"trusted_publishing\""));
	assert!(json.contains("\"publish_order\""));
	assert!(json.contains("\"order_findings\""));

	let blocked_report = sample_readiness_report(vec![PublishReadinessPackage {
		trusted_publishing: Some(TrustedPublishingReadiness {
			status: TrustedPublishingReadinessStatus::Blocked,
			message: "blocked".to_string(),
		}),
		..sample_readiness_package()
	}]);
	let blocked_text = render_report(&blocked_report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("blocked text report: {error}"));
	assert!(
		blocked_text.contains("Trusted publishing (1)\n  core  blocked  blocked"),
		"{blocked_text}"
	);

	let disabled_report = sample_readiness_report(vec![PublishReadinessPackage {
		trusted_publishing: Some(TrustedPublishingReadiness {
			status: TrustedPublishingReadinessStatus::Disabled,
			message: "trusted publishing is disabled".to_string(),
		}),
		..sample_readiness_package()
	}]);
	let disabled_text = render_report(&disabled_report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("disabled text report: {error}"));
	assert!(
		disabled_text.contains("  core  disabled  trusted publishing is disabled"),
		"{disabled_text}"
	);
}

#[test]
fn deserialize_report_uses_schema_and_kind_defaults() {
	let report: PublishReadinessReport = serde_json::from_value(serde_json::json!({
		"status": "ready",
		"from": "HEAD",
		"resolved_commit": "resolved123",
		"record_commit": "record123",
		"package_set_fingerprint": "packages:none",
		"packages": []
	}))
	.unwrap_or_else(|error| panic!("deserialize defaulted report: {error}"));

	assert_eq!(report.schema_version, PUBLISH_READINESS_SCHEMA_VERSION);
	assert_eq!(report.kind, PUBLISH_READINESS_KIND);
}

#[test]
fn write_and_read_report_artifact_cover_success_and_io_errors() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let report = sample_readiness_report(vec![sample_readiness_package()]);
	let output = tempdir.path().join("nested/readiness.json");

	write_report_artifact(&output, &report)
		.unwrap_or_else(|error| panic!("write readiness artifact: {error}"));
	let body = fs::read_to_string(&output)
		.unwrap_or_else(|error| panic!("read readiness artifact: {error}"));
	assert!(body.contains("\"package\": \"core\""));
	let loaded = read_report_artifact(&output)
		.unwrap_or_else(|error| panic!("load readiness artifact: {error}"));
	assert_eq!(loaded, report);

	let missing_error = read_report_artifact(&tempdir.path().join("missing.json"))
		.expect_err("missing readiness artifact should fail");
	assert!(
		missing_error
			.to_string()
			.contains("failed to read publish readiness artifact")
	);
	fs::write(&output, "{").unwrap_or_else(|error| panic!("write invalid json: {error}"));
	let parse_error =
		read_report_artifact(&output).expect_err("invalid readiness artifact should fail");
	assert!(parse_error.to_string().contains("publish readiness JSON"));

	let parent_file = tempdir.path().join("parent-file");
	fs::write(&parent_file, "not a directory")
		.unwrap_or_else(|error| panic!("write parent file: {error}"));
	let create_dir_error = write_report_artifact(&parent_file.join("readiness.json"), &report)
		.expect_err("file parent should fail directory creation");
	assert!(
		create_dir_error
			.to_string()
			.contains("failed to create publish readiness output directory")
	);

	let write_error = write_report_artifact(tempdir.path(), &report)
		.expect_err("directory output should fail file write");
	assert!(
		write_error
			.to_string()
			.contains("failed to write publish readiness output")
	);
}

#[test]
fn validate_publish_readiness_plan_artifact_rejects_tampering_and_missing_coverage() {
	let current = sample_readiness_report(vec![
		readiness_package("core", "crates.io", PublishReadinessPackageStatus::Ready),
		readiness_package("web", "crates.io", PublishReadinessPackageStatus::Ready),
	]);

	let mut tampered = current.clone();
	tampered.package_set_fingerprint = "tampered".to_string();
	let tampered_error = validate_publish_readiness_plan_artifact(&tampered, &current)
		.expect_err("tampered planning artifact should fail validation");
	assert!(tampered_error.to_string().contains("package fingerprint"));

	let missing = sample_readiness_report(vec![readiness_package(
		"core",
		"crates.io",
		PublishReadinessPackageStatus::Ready,
	)]);
	let missing_error = validate_publish_readiness_plan_artifact(&missing, &current)
		.expect_err("planning artifact missing current package should fail");
	assert!(
		missing_error
			.to_string()
			.contains("does not cover selected packages")
	);
}

fn trust_request_for(
	registry: &str,
	version: &str,
	enabled: bool,
) -> monochange_publish::PublishRequest {
	let mut request = monochange_publish::PublishRequest {
		package_id: "core".to_string(),
		package_name: "core".to_string(),
		ecosystem: Ecosystem::Cargo,
		manifest_path: PathBuf::from("Cargo.toml"),
		package_root: PathBuf::from("."),
		registry: monochange_core::RegistryKind::CratesIo,
		package_manager: None,
		package_metadata: BTreeMap::new(),
		mode: monochange_core::PublishMode::Builtin,
		flow: monochange_core::PublishFlow::Direct,
		version: version.to_string(),
		placeholder: false,
		trusted_publishing: monochange_core::TrustedPublishingSettings {
			enabled,
			..Default::default()
		},
		attestations: monochange_core::PublishAttestationSettings::default(),
		timeout: monochange_core::PublishTimeoutSettings::default(),
		fail_on_duplicate: false,
		placeholder_readme: "placeholder".to_string(),
		release_tag: None,
		run_scope: monochange_publish::PublishRunScope::Publish,
	};

	if registry != "crates_io" {
		request.package_id = "web".to_string();
		request.package_name = "web".to_string();
		request.ecosystem = Ecosystem::Npm;
		request.registry = monochange_core::RegistryKind::Npm;
	}

	request
}

#[tokio::test(flavor = "multi_thread")]
async fn build_report_flags_packages_publishing_before_their_dependencies() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let mut configuration = sample_configuration(root);
	configuration.npm.publish_order.dependency_fields = Some(vec![
		"dependencies".to_string(),
		"devDependencies".to_string(),
	]);

	let mut app = monochange_core::PackageRecord::new(
		Ecosystem::Npm,
		"app".to_string(),
		root.join("app/package.json"),
		root.to_path_buf(),
		None,
		monochange_core::PublishState::Public,
	);
	app.metadata
		.insert("config_id".to_string(), "app".to_string());
	app.declared_dependencies
		.push(monochange_core::PackageDependency {
			name: "ui".to_string(),
			kind: monochange_core::DependencyKind::Development,
			version_constraint: None,
			optional: false,
			source_field: Some("devDependencies".to_string()),
		});
	let mut ui = monochange_core::PackageRecord::new(
		Ecosystem::Npm,
		"ui".to_string(),
		root.join("ui/package.json"),
		root.to_path_buf(),
		None,
		monochange_core::PublishState::Public,
	);
	ui.metadata
		.insert("config_id".to_string(), "ui".to_string());

	let npm_outcome = |package: &str, version: &str| {
		let mut outcome = sample_publish_outcome(package_publish::PackagePublishStatus::Planned);
		outcome.package = package.to_string();
		outcome.ecosystem = Ecosystem::Npm;
		outcome.registry = "npmjs".to_string();
		outcome.version = version.to_string();
		outcome
	};
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![npm_outcome("app", "2.0.0"), npm_outcome("ui", "1.0.0")],
	};

	let mut context = sample_report_context(root);
	context.configuration = Box::leak(Box::new(configuration));
	context.workspace_packages = vec![app, ui];

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	assert_eq!(
		readiness.publish_order,
		vec!["app".to_string(), "ui".to_string()]
	);
	let blocking: Vec<_> = readiness
		.order_findings
		.iter()
		.filter(|finding| finding.blocking)
		.collect();
	assert_eq!(blocking.len(), 1);
	assert_eq!(blocking[0].package.as_deref(), Some("app"));
	assert!(blocking[0].message.contains("ui"));
	assert!(blocking[0].message.contains("devDependencies"));

	let app_row = readiness
		.packages
		.iter()
		.find(|package| package.package == "app")
		.unwrap();
	assert_eq!(app_row.status, PublishReadinessPackageStatus::Blocked);
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
}

#[tokio::test(flavor = "multi_thread")]
async fn build_report_notes_release_record_order_mismatch_without_blocking() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let mut app = monochange_core::PackageRecord::new(
		Ecosystem::Npm,
		"app".to_string(),
		root.join("app/package.json"),
		root.to_path_buf(),
		None,
		monochange_core::PublishState::Public,
	);
	app.metadata
		.insert("config_id".to_string(), "app".to_string());
	let mut ui = monochange_core::PackageRecord::new(
		Ecosystem::Npm,
		"ui".to_string(),
		root.join("ui/package.json"),
		root.to_path_buf(),
		None,
		monochange_core::PublishState::Public,
	);
	ui.metadata
		.insert("config_id".to_string(), "ui".to_string());

	let npm_outcome = |package: &str| {
		let mut outcome = sample_publish_outcome(package_publish::PackagePublishStatus::Planned);
		outcome.package = package.to_string();
		outcome.ecosystem = Ecosystem::Npm;
		outcome.registry = "npmjs".to_string();
		outcome
	};
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![npm_outcome("app"), npm_outcome("ui")],
	};

	let mut context = sample_report_context(root);
	context.workspace_packages = vec![app, ui];
	let record_publication = |package: &str| {
		PackagePublicationTarget {
			package: package.to_string(),
			ecosystem: Ecosystem::Npm,
			registry: None,
			version: "1.0.0".to_string(),
			mode: monochange_core::PublishMode::Builtin,
			flow: monochange_core::PublishFlow::Direct,
			trusted_publishing: monochange_core::TrustedPublishingSettings::default(),
			attestations: monochange_core::PublishAttestationSettings::default(),
			timeout: monochange_core::PublishTimeoutSettings::default(),
			fail_on_duplicate: false,
		}
	};
	let record_order = vec![record_publication("ui"), record_publication("app")];
	context.record_order = Some(&record_order);

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	assert!(readiness.order_findings.iter().any(|finding| {
		!finding.blocking && finding.package.is_none() && finding.message.contains("release record")
	}));
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Ready);
}

#[tokio::test(flavor = "multi_thread")]
async fn build_report_blocks_packages_when_trusted_publishing_readiness_blocks() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let mut request = monochange_publish::PublishRequest {
		registry: monochange_core::RegistryKind::Npm,
		ecosystem: Ecosystem::Npm,
		..trust_request_for("crates_io", "1.2.3", true)
	};
	request.trusted_publishing.repository = Some("acme/widgets".to_string());
	request.trusted_publishing.workflow = Some("release.yml".to_string());
	std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
	std::fs::write(root.join(".github/workflows/release.yml"), "jobs: {}").unwrap();

	let mut context = sample_report_context(root);
	context.requests = vec![request];
	context.env_map = BTreeMap::from([
		("GITHUB_ACTIONS".to_string(), "true".to_string()),
		("GITHUB_REPOSITORY".to_string(), "acme/widgets".to_string()),
		(
			"GITHUB_WORKFLOW_REF".to_string(),
			"acme/widgets/.github/workflows/release.yml@refs/heads/main".to_string(),
		),
		("GITHUB_JOB".to_string(), "publish".to_string()),
	]);
	let client = trusted_registry_client();
	let (endpoints, server) = trusted_registry_mock(trusted_registry_not_found());
	context.registry_transport = Some((&client, &endpoints));

	let mut outcome = sample_publish_outcome(package_publish::PackagePublishStatus::Planned);
	outcome.registry = "npm".to_string();
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![outcome],
	};

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	server
		.join()
		.unwrap_or_else(|_| panic!("registry mock thread"));
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Blocked);
	assert!(package.message.contains("monochange publish placeholder"));
	let trust = package.trusted_publishing.as_ref().unwrap();
	assert_eq!(
		trust.status,
		crate::trusted_publishing_readiness::TrustedPublishingReadinessStatus::Blocked
	);
}

#[test]
fn blocked_readiness_reports_end_with_the_blocked_count() {
	let mut blocked = sample_readiness_package();
	blocked.status = PublishReadinessPackageStatus::Blocked;
	blocked.message = "version already exists with different content".to_string();
	let mut published = sample_readiness_package();
	published.package = "app".to_string();
	published.status = PublishReadinessPackageStatus::AlreadyPublished;
	let mut unsupported = sample_readiness_package();
	unsupported.package = "docs".to_string();

	unsupported.status = PublishReadinessPackageStatus::Unsupported;
	let mut report = sample_readiness_report(vec![blocked, published, unsupported]);
	report.status = PublishReadinessGlobalStatus::Blocked;
	report.order_findings.push(PublishOrderFinding {
		package: Some("core".to_string()),
		message: "core must publish before app".to_string(),
		blocking: true,
		kind: None,
	});

	let text = render_report(&report, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("text report: {error}"));
	insta::assert_snapshot!(text);

	let empty = render_report(&sample_readiness_report(Vec::new()), OutputFormat::Text)
		.unwrap_or_else(|error| panic!("empty text report: {error}"));
	assert!(
		empty.contains("No packages are selected for publishing."),
		"{empty}"
	);
}

fn strict_endpoints(server: &httpmock::MockServer) -> monochange_publish::RegistryEndpoints {
	let mut endpoints = monochange_publish::RegistryEndpoints::from_env();
	endpoints.crates_io_api = server.url("/api/v1");
	endpoints.crates_io_index = server.url("/index");
	endpoints.npm_registry = server.url("/npm");
	endpoints.pub_dev_api = server.url("/pub");
	endpoints
}

fn real_github_config(
	crate_name: &str,
	repository_owner: &str,
	repository_name: &str,
	workflow_filename: &str,
	environment: Option<&str>,
) -> serde_json::Value {
	serde_json::json!({
		"crate": crate_name,
		"created_at": "2026-01-01T00:00:00Z",
		"environment": environment,
		"id": 1,
		"repository_name": repository_name,
		"repository_owner": repository_owner,
		"repository_owner_id": 42,
		"workflow_filename": workflow_filename,
	})
}

fn github_configs_response(
	records: impl IntoIterator<Item = serde_json::Value>,
) -> serde_json::Value {
	let records = records.into_iter().collect::<Vec<_>>();
	let total = records.len();
	serde_json::json!({
		"github_configs": records,
		"meta": {"total": total, "next_page": null}
	})
}

fn strict_outcome(
	request: &monochange_publish::PublishRequest,
	status: package_publish::PackagePublishStatus,
) -> package_publish::PackagePublishOutcome {
	let mut outcome = sample_publish_outcome(status);
	outcome.package.clone_from(&request.package_id);
	outcome.ecosystem = request.ecosystem;
	outcome.registry = request.registry.to_string();
	outcome.version.clone_from(&request.version);
	outcome.message = format!(
		"ready to publish {} {}",
		request.package_name, request.version
	);
	outcome
}

fn strict_request(
	package_id: &str,
	package_name: &str,
	registry: monochange_core::RegistryKind,
	ecosystem: Ecosystem,
	trust_enabled: bool,
) -> monochange_publish::PublishRequest {
	let registry_key = registry.as_str();
	let mut request = trust_request_for(registry_key, "1.2.3", trust_enabled);
	request.package_id = package_id.to_string();
	request.package_name = package_name.to_string();
	request.registry = registry;
	request.ecosystem = ecosystem;
	request
}

fn strict_env_without_token() -> BTreeMap<String, String> {
	BTreeMap::from([
		("GITHUB_ACTIONS".to_string(), "true".to_string()),
		("GITHUB_REPOSITORY".to_string(), "pr-fork/repo".to_string()),
		(
			"GITHUB_WORKFLOW_REF".to_string(),
			"pr-fork/repo/.github/workflows/ci.yml@refs/pull/1/merge".to_string(),
		),
		("GITHUB_JOB".to_string(), "test".to_string()),
	])
}

fn strict_env() -> BTreeMap<String, String> {
	let mut env = strict_env_without_token();
	env.insert(
		"CARGO_REGISTRY_TOKEN".to_string(),
		"dummy-read-token".to_string(),
	);
	env
}

fn strict_context<'a>(
	root: &'a Path,
	requests: Vec<monochange_publish::PublishRequest>,
	env_map: BTreeMap<String, String>,
	requirements: PublishReadinessRequirements,
	transport: Option<(
		&'a monochange_publish::Client,
		&'a monochange_publish::RegistryEndpoints,
	)>,
) -> ReportBuildContext<'a> {
	ReportBuildContext {
		root,
		configuration: Box::leak(Box::new(sample_configuration(root))),
		source: None,
		record_order: None,
		requests,
		workspace_packages: Vec::new(),
		env_map,
		registry_transport: transport,
		cross_cohort: None,
		requirements,
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_require_published_checks_any_existing_version_and_fails_closed() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let server = httpmock::MockServer::start();
	let existing = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/core");
		then.status(200).json_body(serde_json::json!({
			"crate": {"id": "core", "max_version": "0.0.0"},
			"versions": [{"num": "0.0.0"}]
		}));
	});
	let missing = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/missing");
		then.status(404);
	});
	let broken = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/broken");
		then.status(500).body("secret-upstream-body");
	});

	let core = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		false,
	);
	let missing_request = strict_request(
		"missing",
		"missing",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		false,
	);
	let broken_request = strict_request(
		"broken",
		"broken",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		false,
	);
	let mut unsupported = strict_request("py", "py", RegistryKind::Pypi, Ecosystem::Python, false);
	unsupported.registry = RegistryKind::Pypi;
	let requests = vec![core, missing_request, broken_request, unsupported];
	let outcomes = requests
		.iter()
		.map(|request| strict_outcome(request, package_publish::PackagePublishStatus::Planned))
		.collect::<Vec<_>>();
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: outcomes,
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let context = strict_context(
		root,
		requests,
		strict_env(),
		PublishReadinessRequirements {
			require_published: true,
			require_trusted_publisher: false,
		},
		Some((&client, &endpoints)),
	);

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	existing.assert();
	missing.assert();
	broken.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	assert!(readiness.require_published);
	assert!(!readiness.require_trusted_publisher);
	let by_package = readiness
		.packages
		.iter()
		.map(|package| (package.package.as_str(), package))
		.collect::<BTreeMap<_, _>>();
	let core = by_package["core"];
	assert_eq!(core.status, PublishReadinessPackageStatus::Ready);
	let published = core.published.as_ref().expect("published check");
	assert_eq!(published.status, PublishRequirementStatus::Satisfied);
	assert!(
		published.message.contains("0.0.0 counts"),
		"{}",
		published.message
	);

	let missing = by_package["missing"];
	assert_eq!(missing.status, PublishReadinessPackageStatus::Blocked);
	let published = missing.published.as_ref().expect("published check");
	assert_eq!(published.status, PublishRequirementStatus::Blocked);
	assert!(
		published.message.contains("no published version"),
		"{}",
		published.message
	);
	assert!(published.message.contains("monochange publish placeholder"));

	let broken = by_package["broken"];
	assert_eq!(broken.status, PublishReadinessPackageStatus::Blocked);
	let published = broken.published.as_ref().expect("published check");
	assert_eq!(published.status, PublishRequirementStatus::Blocked);
	assert!(
		published.message.contains("could not verify"),
		"{}",
		published.message
	);
	assert!(
		!published.message.contains("secret-upstream-body"),
		"{}",
		published.message
	);

	let unsupported = by_package["py"];
	assert_eq!(unsupported.status, PublishReadinessPackageStatus::Blocked);
	let published = unsupported.published.as_ref().expect("published check");
	assert_eq!(published.status, PublishRequirementStatus::Blocked);
	assert!(
		published.message.contains("cannot verify"),
		"{}",
		published.message
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_require_published_ignores_trusted_publishing_workflow_oidc_and_token() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let server = httpmock::MockServer::start();
	let existing = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/core");
		then.status(200).json_body(serde_json::json!({
			"crate": {"id": "core", "max_version": "1.2.3"}
		}));
	});
	let trusted_lookup = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs");
		then.status(500);
	});
	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		true,
	);
	request.trusted_publishing.repository = Some("owner/repo".to_string());
	// No publish.trusted_publishing.workflow is configured, no workflow file
	// exists on disk, and neither case exposes OIDC credentials or a token.
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let requirements = PublishReadinessRequirements {
		require_published: true,
		require_trusted_publisher: false,
	};
	let env_cases = [
		("local", BTreeMap::new()),
		(
			"release PR without OIDC or token",
			BTreeMap::from([
				("GITHUB_ACTIONS".to_string(), "true".to_string()),
				(
					"GITHUB_WORKFLOW_REF".to_string(),
					"owner/repo/.github/workflows/release-pr.yml@refs/pull/42/merge".to_string(),
				),
			]),
		),
	];

	for (case, env_map) in env_cases {
		let context = strict_context(
			root,
			vec![request.clone()],
			env_map,
			requirements,
			Some((&client, &endpoints)),
		);
		let readiness = build_report_from_publish_report(
			context,
			sample_source(),
			&report,
			"fnv1a64:sample".to_string(),
		)
		.await
		.unwrap();

		assert_eq!(
			readiness.status,
			PublishReadinessGlobalStatus::Ready,
			"{case}"
		);
		let package = &readiness.packages[0];
		assert_eq!(
			package.status,
			PublishReadinessPackageStatus::Ready,
			"{case}"
		);
		assert_eq!(
			package.published.as_ref().expect("published check").status,
			PublishRequirementStatus::Satisfied,
			"{case}"
		);
		let trust = package
			.trusted_publishing
			.as_ref()
			.expect("trusted publishing readiness");
		assert_eq!(
			trust.status,
			TrustedPublishingReadinessStatus::ManualVerificationRequired,
			"{case}: {}",
			trust.message
		);
		assert!(
			trust
				.message
				.contains("does not evaluate trusted publishing workflow"),
			"{case}: {}",
			trust.message
		);
		assert!(package.trusted_publisher.is_none(), "{case}");
	}

	assert_eq!(existing.calls(), 2);
	assert_eq!(trusted_lookup.calls(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_trusted_publisher_match_reports_verified_without_other_trust_blocker() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	write_test_file(
		root.join(".github/workflows/publish.yml"),
		b"jobs:\n  publish:\n    environment: release\n",
	);
	let server = httpmock::MockServer::start();
	let mut matching = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core",
				"owner",
				"repo",
				"publish.yml",
				Some("release"),
			)]));
	});
	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		true,
	);
	request.trusted_publishing.repository = Some("owner/repo".to_string());
	request.trusted_publishing.workflow = Some("publish.yml".to_string());
	request.trusted_publishing.environment = Some("release".to_string());
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let context = strict_context(
		root,
		vec![request.clone()],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	matching.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Ready);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Ready);
	let trust = package
		.trusted_publishing
		.as_ref()
		.expect("trusted publishing readiness");
	assert_eq!(trust.status, TrustedPublishingReadinessStatus::Verified);
	assert!(
		trust
			.message
			.contains("crates.io trusted publisher for `core` matches"),
		"{}",
		trust.message
	);
	assert!(
		!trust
			.message
			.contains("configured trusted publishing identity"),
		"{}",
		trust.message
	);
	assert_eq!(
		package
			.trusted_publisher
			.as_ref()
			.expect("trusted publisher check")
			.status,
		PublishRequirementStatus::Satisfied
	);
	let json = render_report(&readiness, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("json report: {error}"));
	let parsed: serde_json::Value =
		serde_json::from_str(json.trim()).unwrap_or_else(|error| panic!("parsed JSON: {error}"));
	assert_eq!(
		parsed["packages"][0]["trusted_publishing"]["status"],
		"verified"
	);
	let text = render_report(&readiness, OutputFormat::Text)
		.unwrap_or_else(|error| panic!("text report: {error}"));
	assert!(
		text.contains("core  verified  crates.io trusted publisher"),
		"{text}"
	);
	matching.delete();

	std::fs::remove_file(root.join(".github/workflows/publish.yml"))
		.unwrap_or_else(|error| panic!("remove workflow: {error}"));
	let matching_without_workflow = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core",
				"owner",
				"repo",
				"publish.yml",
				Some("release"),
			)]));
	});
	let context = strict_context(
		root,
		vec![request],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	matching_without_workflow.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Blocked);
	assert_eq!(
		package
			.trusted_publisher
			.as_ref()
			.expect("trusted publisher check")
			.status,
		PublishRequirementStatus::Satisfied
	);
	let trust = package
		.trusted_publishing
		.as_ref()
		.expect("trusted publishing readiness");
	assert_eq!(trust.status, TrustedPublishingReadinessStatus::Blocked);
	assert!(
		trust.message.contains("does not exist"),
		"{}",
		trust.message
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_require_trusted_publisher_uses_configured_identity_not_runner_oidc() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	write_test_file(
		root.join(".github/workflows/publish.yml"),
		b"jobs:\n  publish:\n    environment: release\n",
	);
	let server = httpmock::MockServer::start();
	let package_exists = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/core");
		then.status(200).json_body(serde_json::json!({
			"crate": {"id": "core", "max_version": "1.2.3"}
		}));
	});
	let mut runner_identity = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core", "pr-fork", "repo", "ci.yml", None,
			)]));
	});

	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		true,
	);
	request.trusted_publishing.repository = Some("acme/widgets".to_string());
	request.trusted_publishing.workflow = Some("publish.yml".to_string());
	request.trusted_publishing.environment = Some("release".to_string());
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let context = strict_context(
		root,
		vec![request.clone()],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	assert_eq!(package_exists.calls(), 0);
	runner_identity.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Blocked);
	let check = package
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check.message.contains("does not match"),
		"{}",
		check.message
	);
	assert!(
		check.message.contains("repository `acme/widgets`"),
		"{}",
		check.message
	);
	assert!(
		check.message.contains("workflow `publish.yml`"),
		"{}",
		check.message
	);
	assert!(
		check.message.contains("environment `release`"),
		"{}",
		check.message
	);
	assert!(!check.message.contains("pr-fork"), "{}", check.message);
	runner_identity.delete();

	let matching = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core",
				"acme",
				"widgets",
				"publish.yml",
				Some("release"),
			)]));
	});
	let context = strict_context(
		root,
		vec![request.clone()],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	matching.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Ready);
	let check = readiness.packages[0]
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::Satisfied);
	assert!(check.message.contains("matches"), "{}", check.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_readiness_passes_on_release_pr_runner_without_oidc_and_fails_wrong_publisher() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	write_test_file(
		root.join(".github/workflows/publish.yml"),
		b"jobs:\n  publish:\n    environment: release\n",
	);
	let server = httpmock::MockServer::start();
	let package_exists = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/core");
		then.status(200).json_body(serde_json::json!({
			"crate": {"id": "core", "max_version": "1.2.3"}
		}));
	});
	let mut matching = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core",
				"owner",
				"repo",
				"publish.yml",
				Some("release"),
			)]));
	});
	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		true,
	);
	request.trusted_publishing.repository = Some("owner/repo".to_string());
	request.trusted_publishing.workflow = Some("publish.yml".to_string());
	request.trusted_publishing.environment = Some("release".to_string());
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let requirements = PublishReadinessRequirements {
		require_published: true,
		require_trusted_publisher: true,
	};
	let release_pr_env = BTreeMap::from([
		("GITHUB_ACTIONS".to_string(), "true".to_string()),
		(
			"GITHUB_WORKFLOW_REF".to_string(),
			"owner/repo/.github/workflows/release-pr.yml@refs/pull/42/merge".to_string(),
		),
		(
			"CARGO_REGISTRY_TOKEN".to_string(),
			"dummy-read-token".to_string(),
		),
	]);

	let context = strict_context(
		root,
		vec![request.clone()],
		release_pr_env.clone(),
		requirements,
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	assert!(package_exists.calls() >= 1);
	matching.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Ready);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Ready);
	let trust = package
		.trusted_publishing
		.as_ref()
		.expect("trusted publishing readiness");
	assert_eq!(
		trust.status,
		crate::trusted_publishing_readiness::TrustedPublishingReadinessStatus::Verified
	);
	assert!(
		trust
			.message
			.contains("crates.io trusted publisher for `core` matches"),
		"{}",
		trust.message
	);
	assert_eq!(
		package.published.as_ref().expect("published check").status,
		PublishRequirementStatus::Satisfied
	);
	assert_eq!(
		package
			.trusted_publisher
			.as_ref()
			.expect("trusted publisher check")
			.status,
		PublishRequirementStatus::Satisfied
	);
	let rendered = render_report(&readiness, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("json report: {error}"));
	let output = strict_readiness_exit(requirements, &readiness, rendered)
		.expect("strict readiness should succeed on a release PR runner");
	assert!(output.contains("\"status\": \"ready\""), "{output}");
	matching.delete();

	let mut wrong_crate = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core-other",
				"owner",
				"repo",
				"publish.yml",
				Some("release"),
			)]));
	});
	let context = strict_context(
		root,
		vec![request.clone()],
		release_pr_env.clone(),
		requirements,
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	wrong_crate.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	assert!(
		readiness.packages[0].message.contains("instead of `core`"),
		"{}",
		readiness.packages[0].message
	);
	let rendered = render_report(&readiness, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("json report: {error}"));
	let error = strict_readiness_exit(requirements, &readiness, rendered)
		.expect_err("wrong crate must exit nonzero");
	let MonochangeError::Reported { output, diagnostic } = error else {
		panic!("expected reported error");
	};
	assert_eq!(
		diagnostic,
		"publish readiness is blocked: 1 unresolved out of 1 package; resolve the per-package findings and rerun"
	);
	let parsed: serde_json::Value =
		serde_json::from_str(output.trim()).unwrap_or_else(|error| panic!("blocked JSON: {error}"));
	assert_eq!(parsed["status"], "blocked");
	wrong_crate.delete();

	let wrong_publisher = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(vec![real_github_config(
				"core",
				"other",
				"repo",
				"publish.yml",
				Some("release"),
			)]));
	});
	let context = strict_context(
		root,
		vec![request],
		release_pr_env,
		requirements,
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	wrong_publisher.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	assert!(
		readiness.packages[0].message.contains("does not match"),
		"{}",
		readiness.packages[0].message
	);
	let rendered = render_report(&readiness, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("json report: {error}"));
	let error = strict_readiness_exit(requirements, &readiness, rendered)
		.expect_err("wrong publisher must exit nonzero");
	let MonochangeError::Reported { diagnostic, .. } = error else {
		panic!("expected reported error");
	};
	assert_eq!(
		diagnostic,
		"publish readiness is blocked: 1 unresolved out of 1 package; resolve the per-package findings and rerun"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_require_trusted_publisher_fails_closed_for_missing_credentials_config_and_registry()
{
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	write_test_file(
		root.join(".github/workflows/publish.yml"),
		b"jobs:\n  publish:\n    environment: release\n",
	);
	write_test_file(
		root.join(".github/workflows/ci.yml"),
		b"jobs:\n  test: {}\n",
	);
	let server = httpmock::MockServer::start();
	let package_exists = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/core");
		then.status(200).json_body(serde_json::json!({
			"crate": {"id": "core", "max_version": "1.2.3"}
		}));
	});
	let npm_exists = server.mock(|when, then| {
		when.method(httpmock::Method::GET).path("/npm/web");
		then.status(200)
			.json_body(serde_json::json!({"versions": {"1.0.0": {}}}));
	});
	let mut no_token_lookup = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs");
		then.status(200)
			.json_body(github_configs_response(Vec::new()));
	});

	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		true,
	);
	request.trusted_publishing.repository = Some("acme/widgets".to_string());
	request.trusted_publishing.workflow = Some("publish.yml".to_string());
	request.trusted_publishing.environment = Some("release".to_string());
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);

	let context = strict_context(
		root,
		vec![request.clone()],
		strict_env_without_token(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let check = readiness.packages[0]
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check.message.contains("CARGO_REGISTRY_TOKEN"),
		"{}",
		check.message
	);
	assert_eq!(no_token_lookup.calls(), 0);
	no_token_lookup.delete();

	let empty_configs = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200)
			.json_body(github_configs_response(Vec::new()));
	});
	let context = strict_context(
		root,
		vec![request.clone()],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	empty_configs.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let check = readiness.packages[0]
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check.message.contains("does not match"),
		"{}",
		check.message
	);
	assert!(check.message.contains("found 0"), "{}", check.message);

	let mut untrusted_request = request.clone();
	untrusted_request.trusted_publishing.enabled = false;
	let untrusted_report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&untrusted_request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let context = strict_context(
		root,
		vec![untrusted_request],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&untrusted_report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Ready);
	let check = readiness.packages[0]
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::NotRequired);
	assert!(check.message.contains("disabled"), "{}", check.message);

	let npm_request = strict_request("web", "web", RegistryKind::Npm, Ecosystem::Npm, true);
	let npm_report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&npm_request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let context = strict_context(
		root,
		vec![npm_request],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&npm_report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(npm_exists.calls(), 0);
	assert_eq!(package_exists.calls(), 0);
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let check = readiness.packages[0]
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check.message.contains("only for crates.io"),
		"{}",
		check.message
	);

	let mut missing_workflow = request.clone();
	missing_workflow.trusted_publishing.workflow = None;
	let missing_workflow_report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&missing_workflow,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let context = strict_context(
		root,
		vec![missing_workflow],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&missing_workflow_report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let check = readiness.packages[0]
		.trusted_publisher
		.as_ref()
		.expect("trusted publisher check");
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check
			.message
			.contains("publish.trusted_publishing.workflow"),
		"{}",
		check.message
	);
	assert!(
		check.message.contains("GITHUB_WORKFLOW_REF"),
		"{}",
		check.message
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_mode_blocks_missing_requests_and_fails_missing_upstream_records() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	let server = httpmock::MockServer::start();
	let bad_response = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200).body(
			r#"{"github_configs": [], "meta": {"total": 0, "next_page": null}, "secret": "secret-response-body-that-must-not-leak"}"#,
		);
	});
	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		false,
	);
	request.trusted_publishing.enabled = false;
	let outcome = strict_outcome(&request, package_publish::PackagePublishStatus::Planned);
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![outcome],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let context = strict_context(
		root,
		Vec::new(),
		strict_env(),
		PublishReadinessRequirements {
			require_published: true,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Blocked);
	assert!(
		package.message.contains("no publish request"),
		"{}",
		package.message
	);
	assert_eq!(
		package.published.as_ref().expect("published check").status,
		PublishRequirementStatus::Blocked
	);
	assert_eq!(
		package
			.trusted_publisher
			.as_ref()
			.expect("trusted publisher check")
			.status,
		PublishRequirementStatus::Blocked
	);

	// A disabled-trust package does not need the crates.io API, so its
	// response body is never parsed or leaked.
	let bad_response_context = strict_context(
		root,
		vec![request],
		strict_env(),
		PublishReadinessRequirements {
			require_published: true,
			require_trusted_publisher: false,
		},
		Some((&client, &endpoints)),
	);
	let readiness = build_report_from_publish_report(
		bad_response_context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	assert_eq!(bad_response.calls(), 0);
	assert!(
		!readiness.packages[0]
			.message
			.contains("secret-response-body")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_trusted_publisher_blocks_missing_or_malformed_records_without_leaking_body() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	write_test_file(
		root.join(".github/workflows/publish.yml"),
		b"jobs:\n  publish:\n    environment: release\n",
	);
	let server = httpmock::MockServer::start();
	let package_exists = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/crates/core");
		then.status(200).json_body(serde_json::json!({
			"crate": {"id": "core", "max_version": "1.2.3"}
		}));
	});
	let malformed = server.mock(|when, then| {
		when.method(httpmock::Method::GET)
			.path("/api/v1/trusted_publishing/github_configs")
			.query_param("crate", "core");
		then.status(200).body(
			r#"{"missing": "github_configs", "secret": "secret-response-body-that-must-not-leak"}"#,
		);
	});
	let mut request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		true,
	);
	request.trusted_publishing.repository = Some("acme/widgets".to_string());
	request.trusted_publishing.workflow = Some("publish.yml".to_string());
	request.trusted_publishing.environment = Some("release".to_string());
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: vec![strict_outcome(
			&request,
			package_publish::PackagePublishStatus::Planned,
		)],
	};
	let client = monochange_publish::crates_io_trusted_publishing_client()
		.unwrap_or_else(|error| panic!("client: {error}"));
	let endpoints = strict_endpoints(&server);
	let context = strict_context(
		root,
		vec![request],
		strict_env(),
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		Some((&client, &endpoints)),
	);

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();
	assert_eq!(package_exists.calls(), 0);
	malformed.assert();
	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Blocked);
	let package = &readiness.packages[0];
	assert_eq!(package.status, PublishReadinessPackageStatus::Blocked);
	assert!(
		package.message.contains("unreadable response"),
		"{}",
		package.message
	);
	assert!(
		!package.message.contains("secret-response-body"),
		"{}",
		package.message
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_requirements_build_production_transports_for_empty_reports() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let report = package_publish::PackagePublishReport {
		mode: package_publish::PackagePublishRunMode::Release,
		dry_run: true,
		packages: Vec::new(),
	};
	let context = strict_context(
		tempdir.path(),
		Vec::new(),
		strict_env(),
		PublishReadinessRequirements {
			require_published: true,
			require_trusted_publisher: true,
		},
		None,
	);

	let readiness = build_report_from_publish_report(
		context,
		sample_source(),
		&report,
		"fnv1a64:sample".to_string(),
	)
	.await
	.unwrap();

	assert_eq!(readiness.status, PublishReadinessGlobalStatus::Ready);
	assert!(readiness.require_published);
	assert!(readiness.require_trusted_publisher);
	assert!(readiness.packages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_published_check_reports_unavailable_transport() {
	let package = sample_readiness_package();
	let request = strict_request(
		"core",
		"core",
		RegistryKind::CratesIo,
		Ecosystem::Cargo,
		false,
	);
	let check = check_published_requirement(
		&package,
		&request,
		None,
		None,
		Some("registry client failed"),
	)
	.await;
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check.message.contains("registry client failed"),
		"{}",
		check.message
	);

	let check = check_published_requirement(&package, &request, None, None, None).await;
	assert_eq!(check.status, PublishRequirementStatus::Blocked);
	assert!(
		check.message.contains("registry transport is unavailable"),
		"{}",
		check.message
	);
}

#[test]
fn strict_readiness_exit_only_fails_opt_in_and_preserves_rendered_output() {
	let mut blocked = sample_readiness_package();
	blocked.status = PublishReadinessPackageStatus::Blocked;
	blocked.message = "missing trusted publisher".to_string();
	let mut report = sample_readiness_report(vec![blocked]);
	report.status = PublishReadinessGlobalStatus::Blocked;
	report.require_trusted_publisher = true;
	let rendered = render_report(&report, OutputFormat::Json)
		.unwrap_or_else(|error| panic!("json report: {error}"));

	assert!(
		strict_readiness_exit(
			PublishReadinessRequirements::default(),
			&report,
			rendered.clone()
		)
		.is_ok()
	);
	let error = strict_readiness_exit(
		PublishReadinessRequirements {
			require_published: false,
			require_trusted_publisher: true,
		},
		&report,
		rendered.clone(),
	)
	.expect_err("strict blocked readiness must fail");
	let MonochangeError::Reported { output, diagnostic } = error else {
		panic!("expected reported error");
	};
	assert_eq!(output, rendered);
	assert!(diagnostic.contains("blocked"), "{diagnostic}");
	assert!(
		diagnostic.contains("1 unresolved out of 1 package"),
		"{diagnostic}"
	);
	assert!(output.contains("\"require_trusted_publisher\": true"));
	assert!(output.contains("\"missing trusted publisher\""));

	let report = sample_readiness_report(vec![sample_readiness_package()]);
	assert!(
		strict_readiness_exit(
			PublishReadinessRequirements {
				require_published: true,
				require_trusted_publisher: true,
			},
			&report,
			"{}".to_string(),
		)
		.is_ok()
	);
}

#[test]
fn strict_trusted_publisher_matching_checks_all_identity_fields() {
	let expected = GitHubTrustContext {
		repository: "Acme/Widgets".to_string(),
		workflow: "publish.yml".to_string(),
		environment: Some("Release".to_string()),
	};
	let matching = CratesIoGitHubTrustedPublisher {
		repository_owner: "acme".to_string(),
		repository_name: "widgets".to_string(),
		workflow_filename: "publish.yml".to_string(),
		environment: Some("release".to_string()),
	};
	assert!(crates_io_github_trusted_publisher_matches(
		&matching, &expected
	));

	let mut wrong_owner = matching.clone();
	wrong_owner.repository_owner = "other".to_string();
	assert!(!crates_io_github_trusted_publisher_matches(
		&wrong_owner,
		&expected
	));
	let mut wrong_repo = matching.clone();
	wrong_repo.repository_name = "other".to_string();
	assert!(!crates_io_github_trusted_publisher_matches(
		&wrong_repo,
		&expected
	));
	let mut wrong_workflow = matching.clone();
	wrong_workflow.workflow_filename = "ci.yml".to_string();
	assert!(!crates_io_github_trusted_publisher_matches(
		&wrong_workflow,
		&expected
	));
	let mut wrong_environment = matching.clone();
	wrong_environment.environment = Some("other".to_string());
	assert!(!crates_io_github_trusted_publisher_matches(
		&wrong_environment,
		&expected
	));
	let no_environment = CratesIoGitHubTrustedPublisher {
		repository_owner: "acme".to_string(),
		repository_name: "widgets".to_string(),
		workflow_filename: "publish.yml".to_string(),
		environment: None,
	};
	assert!(!crates_io_github_trusted_publisher_matches(
		&no_environment,
		&expected
	));
	let no_environment_expected = GitHubTrustContext {
		repository: "acme/widgets".to_string(),
		workflow: "publish.yml".to_string(),
		environment: None,
	};
	assert!(crates_io_github_trusted_publisher_matches(
		&no_environment,
		&no_environment_expected
	));
	assert!(trusted_publisher_environment_matches(Some(""), None));
	assert!(!trusted_publisher_environment_matches(
		Some("release"),
		None
	));
	assert_eq!(
		format_trust_context(&expected),
		"repository `Acme/Widgets` and workflow `publish.yml` and environment `Release`"
	);
	assert_eq!(
		format_trust_context(&no_environment_expected),
		"repository `acme/widgets` and workflow `publish.yml` and no environment"
	);
	assert!(!crates_io_github_trusted_publisher_matches(
		&matching,
		&GitHubTrustContext {
			repository: "invalid".to_string(),
			workflow: "publish.yml".to_string(),
			environment: None,
		}
	));
}
