use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use monochange_cargo::cargo_publish_readiness_blockers;
use monochange_cargo::publish_blocked_message;
use monochange_cargo::write_cargo_placeholder_manifest;
use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackagePublicationTarget;
use monochange_core::PackageRecord;
use monochange_core::PublishRegistry;
use monochange_core::RegistryKind;
use monochange_core::SourceConfiguration;
use monochange_core::TrustedPublishingMode;
use monochange_core::VersionFormat;
use monochange_core::WorkspaceConfiguration;
use monochange_dart::write_dart_placeholder_manifest;
use monochange_deno::write_jsr_placeholder_manifest;
use monochange_github::format_manual_trust_context;
use monochange_github::resolve_github_trust_context;
use monochange_github::verify_github_trust_context;
use monochange_go::write_go_placeholder_manifest;
use monochange_npm::render_npm_trust_command;
use monochange_npm::write_npm_placeholder_manifest;
use monochange_publish::PackagePublishExecutionResult;
pub(crate) use monochange_publish::PackagePublishOutcome;
pub(crate) use monochange_publish::PackagePublishReport;
pub(crate) use monochange_publish::PackagePublishRunMode;
pub(crate) use monochange_publish::PackagePublishStatus;
pub(crate) use monochange_publish::PackagePublishSummary;
use monochange_publish::PlaceholderManifestWriterRegistry;
use monochange_publish::PublishProgressEvent;
use monochange_publish::PublishProgressReporter;
use monochange_publish::PublishReadinessRegistry;
use monochange_publish::PublishReleaseTags;
pub(crate) use monochange_publish::PublishRequest;
use monochange_publish::PublishTrustHandler;
use monochange_publish::TrustedPublishingIdentity;
pub(crate) use monochange_publish::TrustedPublishingOutcome;
pub(crate) use monochange_publish::TrustedPublishingStatus;
use monochange_publish::assign_publish_run_scopes;
pub(crate) use monochange_publish::build_placeholder_requests;
use monochange_publish::build_publish_command_builder;
pub(crate) use monochange_publish::build_release_requests;
use monochange_publish::configured_package_publication_targets;
use monochange_publish::configured_release_tags;
use monochange_publish::current_env_map;
use monochange_publish::detect_trusted_publishing_identity;
use monochange_publish::disabled_trust_outcome;
use monochange_publish::manual_setup_url;
use monochange_publish::merge_publish_resume_report;
use monochange_publish::provider_registry_trust_capability;
use monochange_publish::read_publish_report_artifact;
use monochange_publish::reject_npm_token_environment;
use monochange_publish::resume_publish_requests;
use monochange_publish::select_release_publication_targets;
use monochange_publish::set_npm_publish_otp_for_requests;
use monochange_publish::trusted_publishing_capability_message;
use monochange_publish::trusted_publishing_capability_message_for_builtin;
use monochange_publish::try_execute_publish_requests_with_process_and_progress;
use monochange_python::write_python_placeholder_manifest;

use crate::PreparedRelease;
use crate::discover_release_workspace;
use crate::output::ProgressFormat;
use crate::output::ProgressReporter;
use crate::release_record::discover_newest_release_record;

pub(crate) async fn try_run_placeholder_publish_with_progress(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	selected_packages: &BTreeSet<String>,
	dry_run: bool,
	npm_otp: Option<&str>,
	progress: &dyn PublishProgressReporter,
) -> PackagePublishExecutionResult {
	let discovery = discover_release_workspace(root, configuration).map_err(|error| {
		monochange_publish::PackagePublishFailure::new(
			error,
			PackagePublishReport {
				mode: PackagePublishRunMode::Placeholder,
				dry_run,
				packages: Vec::new(),
			},
		)
	})?;
	let mut requests =
		build_placeholder_requests(root, configuration, &discovery.packages, selected_packages)
			.map_err(|error| {
				monochange_publish::PackagePublishFailure::new(
					error,
					PackagePublishReport {
						mode: PackagePublishRunMode::Placeholder,
						dry_run,
						packages: Vec::new(),
					},
				)
			})?;

	if let Some(otp) = npm_otp.filter(|otp| !otp.is_empty()) {
		set_npm_publish_otp_for_requests(&mut requests, otp);
	}

	try_execute_publish_requests_with_process_and_progress(
		root,
		configuration.source.as_ref(),
		PackagePublishRunMode::Placeholder,
		dry_run,
		&requests,
		&build_publish_command_builder(),
		&placeholder_manifest_writer_registry(),
		&publish_readiness_registry(configuration.source.as_ref()),
		&CliPublishTrustHandler,
		progress,
	)
	.await
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PublishOutputOptions {
	pub(crate) stream_output: bool,
	pub(crate) quiet: bool,
}

/// Which packages of the release a publish run considers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PublishRefScope {
	/// Consider every package, whatever the CI run's git ref. Readiness
	/// checks use this.
	#[default]
	EveryPackage,
	/// Decide from the CI run's git ref which packages this run publishes
	/// (see `monochange_publish::plan_publish_run_scopes`). Publish runs use
	/// this.
	RunRef,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PublishPackagesOptions<'a> {
	pub(crate) publish_all_configured_packages: bool,
	pub(crate) dry_run: bool,
	pub(crate) resume_path: Option<&'a Path>,
	pub(crate) fail_on_duplicate: bool,
	pub(crate) output: PublishOutputOptions,
	pub(crate) ref_scope: PublishRefScope,
}

pub(crate) async fn run_publish_packages(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	selected_packages: &BTreeSet<String>,
	dry_run: bool,
	stream_output: bool,
) -> MonochangeResult<PackagePublishReport> {
	run_publish_packages_with_resume(
		root,
		configuration,
		prepared_release,
		selected_packages,
		&BTreeSet::new(),
		&BTreeSet::new(),
		PublishPackagesOptions {
			dry_run,
			output: PublishOutputOptions {
				stream_output,
				quiet: false,
			},
			..PublishPackagesOptions::default()
		},
	)
	.await
}

pub(crate) async fn run_publish_packages_with_resume(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	selected_packages: &BTreeSet<String>,
	selected_groups: &BTreeSet<String>,
	selected_ecosystems: &BTreeSet<Ecosystem>,
	options: PublishPackagesOptions<'_>,
) -> MonochangeResult<PackagePublishReport> {
	try_run_publish_packages_with_resume(
		root,
		configuration,
		prepared_release,
		selected_packages,
		selected_groups,
		selected_ecosystems,
		options,
	)
	.await
	.map_err(monochange_publish::PackagePublishFailure::into_error)
}

pub(crate) async fn try_run_publish_packages_with_resume(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	selected_packages: &BTreeSet<String>,
	selected_groups: &BTreeSet<String>,
	selected_ecosystems: &BTreeSet<Ecosystem>,
	options: PublishPackagesOptions<'_>,
) -> PackagePublishExecutionResult {
	let progress = ProgressReporter::named(
		"publish packages",
		options.dry_run,
		options.output.quiet,
		ProgressFormat::Auto,
	);
	try_run_publish_packages_with_resume_and_progress(
		root,
		configuration,
		prepared_release,
		"HEAD",
		selected_packages,
		selected_groups,
		selected_ecosystems,
		options,
		&progress,
	)
	.await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn try_run_publish_packages_with_resume_and_progress(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	from: &str,
	selected_packages: &BTreeSet<String>,
	selected_groups: &BTreeSet<String>,
	selected_ecosystems: &BTreeSet<Ecosystem>,
	options: PublishPackagesOptions<'_>,
	progress: &dyn PublishProgressReporter,
) -> PackagePublishExecutionResult {
	let release = release_publications(
		root,
		configuration,
		prepared_release,
		options.publish_all_configured_packages,
		from,
	)
	.await
	.map_err(|error| {
		monochange_publish::PackagePublishFailure::new(
			error,
			PackagePublishReport {
				mode: PackagePublishRunMode::Release,
				dry_run: options.dry_run,
				packages: Vec::new(),
			},
		)
	})?;

	let selected_targets = select_release_publication_targets(
		&configuration.groups,
		&release.publications,
		selected_packages,
		selected_groups,
		selected_ecosystems,
	);

	try_run_publish_packages_with_publications_and_resume_and_progress(
		root,
		configuration,
		ReleasePublicationSelection {
			publication_targets: &selected_targets.publication_targets,
			selected_packages: &selected_targets.selected_packages,
			release_publications: &release.publications,
			release_tags: release.release_tags.as_ref(),
		},
		options,
		progress,
	)
	.await
}

/// The publications one run publishes, and the release they belong to.
struct ReleasePublicationSelection<'a> {
	/// The release's publications after `--ecosystem` selection.
	publication_targets: &'a [PackagePublicationTarget],
	/// The `--package` and `--group` selection; empty selects every package.
	selected_packages: &'a BTreeSet<String>,
	/// Every publication of the release: which packages a run publishes
	/// depends on all of them, whatever the selection.
	release_publications: &'a [PackagePublicationTarget],
	/// The release's tags; `None` renders them from configuration.
	release_tags: Option<&'a PublishReleaseTags>,
}

pub(crate) async fn run_publish_packages_with_publications(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	publication_targets: &[PackagePublicationTarget],
	selected_packages: &BTreeSet<String>,
	dry_run: bool,
	stream_output: bool,
) -> MonochangeResult<PackagePublishReport> {
	run_publish_packages_with_publications_and_resume(
		root,
		configuration,
		publication_targets,
		selected_packages,
		PublishPackagesOptions {
			dry_run,
			output: PublishOutputOptions {
				stream_output,
				quiet: false,
			},
			..PublishPackagesOptions::default()
		},
	)
	.await
}

async fn run_publish_packages_with_publications_and_resume(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	publication_targets: &[PackagePublicationTarget],
	selected_packages: &BTreeSet<String>,
	options: PublishPackagesOptions<'_>,
) -> MonochangeResult<PackagePublishReport> {
	try_run_publish_packages_with_publications_and_resume(
		root,
		configuration,
		publication_targets,
		selected_packages,
		options,
	)
	.await
	.map_err(monochange_publish::PackagePublishFailure::into_error)
}

async fn try_run_publish_packages_with_publications_and_resume(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	publication_targets: &[PackagePublicationTarget],
	selected_packages: &BTreeSet<String>,
	options: PublishPackagesOptions<'_>,
) -> PackagePublishExecutionResult {
	let progress = ProgressReporter::named(
		"publish packages",
		options.dry_run,
		options.output.quiet,
		ProgressFormat::Auto,
	);
	try_run_publish_packages_with_publications_and_resume_and_progress(
		root,
		configuration,
		ReleasePublicationSelection {
			publication_targets,
			selected_packages,
			release_publications: publication_targets,
			release_tags: None,
		},
		options,
		&progress,
	)
	.await
}

async fn try_run_publish_packages_with_publications_and_resume_and_progress(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	selection: ReleasePublicationSelection<'_>,
	options: PublishPackagesOptions<'_>,
	progress: &dyn PublishProgressReporter,
) -> PackagePublishExecutionResult {
	let failure = |error| {
		monochange_publish::PackagePublishFailure::new(
			error,
			PackagePublishReport {
				mode: PackagePublishRunMode::Release,
				dry_run: options.dry_run,
				packages: Vec::new(),
			},
		)
	};
	let discovery = discover_release_workspace(root, configuration).map_err(|error| {
		monochange_publish::PackagePublishFailure::new(
			error,
			PackagePublishReport {
				mode: PackagePublishRunMode::Release,
				dry_run: options.dry_run,
				packages: Vec::new(),
			},
		)
	})?;
	let mut requests = build_release_requests(
		configuration,
		&discovery.packages,
		selection.publication_targets,
		selection.selected_packages,
	)
	.map_err(failure)?;
	// Plan the run before resuming and over the whole release: which
	// packages this run publishes depends on every package of the release,
	// including the ones an earlier run already published or the selection
	// leaves out.
	if options.ref_scope == PublishRefScope::RunRef {
		scope_requests_to_run_ref(
			configuration,
			&discovery.packages,
			selection.release_publications,
			&mut requests,
			selection.release_tags,
		)
		.map_err(failure)?;
	}
	monochange_publish::set_fail_on_duplicate_for_requests(
		&mut requests,
		options.fail_on_duplicate,
	);
	enable_publish_stream_output(&mut requests, options.output.stream_output);
	let previous_report = options
		.resume_path
		.map(read_publish_report_artifact)
		.transpose()
		.map_err(|error| {
			monochange_publish::PackagePublishFailure::new(
				error,
				PackagePublishReport {
					mode: PackagePublishRunMode::Release,
					dry_run: options.dry_run,
					packages: Vec::new(),
				},
			)
		})?;
	let (requests, resumed_outcomes) = resume_publish_requests(&requests, previous_report.as_ref())
		.map_err(|error| {
			monochange_publish::PackagePublishFailure::new(
				error,
				PackagePublishReport {
					mode: PackagePublishRunMode::Release,
					dry_run: options.dry_run,
					packages: Vec::new(),
				},
			)
		})?;
	let report = match try_execute_release_publish_requests(
		root,
		configuration,
		options.dry_run,
		&requests,
		&resumed_outcomes,
		progress,
	)
	.await
	{
		Ok(report) => report,
		// patch-coverage:ignore-start -- real publish preflight failures require a live registry/CI context.
		Err(error) => {
			let (error, current_report) = error.into_parts();
			let report = merge_publish_resume_report(
				PackagePublishRunMode::Release,
				options.dry_run,
				resumed_outcomes,
				current_report,
			);
			return Err(monochange_publish::PackagePublishFailure::new(
				error, report,
			));
		} // patch-coverage:ignore-end
	};
	Ok(merge_publish_resume_report(
		PackagePublishRunMode::Release,
		options.dry_run,
		resumed_outcomes,
		report,
	))
}

async fn try_execute_release_publish_requests(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	dry_run: bool,
	requests: &[PublishRequest],
	resumed_outcomes: &[PackagePublishOutcome],
	progress: &dyn PublishProgressReporter,
) -> PackagePublishExecutionResult {
	let progress = ResumedPublishProgressReporter {
		inner: progress,
		resumed: PackagePublishReport {
			mode: PackagePublishRunMode::Release,
			dry_run,
			packages: resumed_outcomes.to_vec(),
		}
		.summary(),
		resumed_ecosystems: resumed_outcomes
			.iter()
			.map(|outcome| outcome.ecosystem)
			.collect(),
	};
	try_execute_publish_requests_with_process_and_progress(
		root,
		configuration.source.as_ref(),
		PackagePublishRunMode::Release,
		dry_run,
		requests,
		&build_publish_command_builder(),
		&placeholder_manifest_writer_registry(),
		&publish_readiness_registry(configuration.source.as_ref()),
		&CliPublishTrustHandler,
		&progress,
	)
	.await
}

struct ResumedPublishProgressReporter<'a> {
	inner: &'a dyn PublishProgressReporter,
	resumed: PackagePublishSummary,
	resumed_ecosystems: BTreeSet<Ecosystem>,
}

impl PublishProgressReporter for ResumedPublishProgressReporter<'_> {
	fn report(&self, event: PublishProgressEvent) {
		self.inner.report(offset_publish_progress_event(
			event,
			self.resumed,
			&self.resumed_ecosystems,
		));
	}
}

fn offset_publish_progress_event(
	event: PublishProgressEvent,
	resumed: PackagePublishSummary,
	resumed_ecosystems: &BTreeSet<Ecosystem>,
) -> PublishProgressEvent {
	match event {
		PublishProgressEvent::RunStarted {
			mode,
			dry_run,
			total,
			ecosystems,
		} => {
			PublishProgressEvent::RunStarted {
				mode,
				dry_run,
				total: total + resumed.total(),
				ecosystems: resumed_ecosystems
					.iter()
					.copied()
					.chain(ecosystems)
					.collect::<BTreeSet<_>>()
					.into_iter()
					.collect(),
			}
		}
		PublishProgressEvent::RunFinished {
			mode,
			total,
			published,
			staged,
			skipped,
			failed,
		} => {
			PublishProgressEvent::RunFinished {
				mode,
				total: total + resumed.total(),
				published: published + resumed.published,
				staged: staged + resumed.staged,
				skipped: skipped
					+ resumed.planned
					+ resumed.already_exists
					+ resumed.blocked
					+ resumed.not_attempted
					+ resumed.deferred
					+ resumed.out_of_scope,
				failed: failed + resumed.failed,
			}
		}
		other => other,
	}
}

fn enable_publish_stream_output(requests: &mut [PublishRequest], stream_output: bool) {
	if !stream_output {
		return;
	}

	for request in requests {
		request
			.package_metadata
			.insert("monochange:stream_output".to_string(), "true".to_string());
	}
}

/// The packages a release publishes, and the tags it creates when a release
/// record lists them.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub(crate) struct ReleasePublications {
	pub(crate) publications: Vec<PackagePublicationTarget>,
	/// `None` when publishing every configured package without a release
	/// record; the tags are then rendered from configuration.
	pub(crate) release_tags: Option<PublishReleaseTags>,
}

/// Read the packages to publish: every configured package with
/// `publish_all_configured_packages`, otherwise the prepared release or the
/// release record at `from` (default `HEAD`).
pub(crate) async fn release_publications(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	publish_all_configured_packages: bool,
	from: &str,
) -> MonochangeResult<ReleasePublications> {
	if publish_all_configured_packages {
		let discovery = discover_release_workspace(root, configuration)?;
		let release_tags = configured_release_tags(configuration, &discovery.packages)?;
		return Ok(ReleasePublications {
			publications: configured_package_publication_targets(
				configuration,
				&discovery.packages,
			),
			release_tags: Some(release_tags),
		});
	}

	release_record_package_publications_from_prepared_or_ref(root, prepared_release, from).await
}

pub(crate) async fn release_record_package_publications_from_prepared_or_ref(
	root: &Path,
	prepared_release: Option<&PreparedRelease>,
	from: &str,
) -> MonochangeResult<ReleasePublications> {
	if let Some(prepared_release) = prepared_release {
		return Ok(ReleasePublications {
			publications: prepared_release.package_publications.clone(),
			release_tags: Some(release_tags_from_targets(
				prepared_release
					.release_targets
					.iter()
					.map(|target| (target.tag, &target.version_format, target.tag_name.as_str())),
			)),
		});
	}

	let record = discover_newest_release_record(root, from)
		.await?
		.record
		.into_record();

	Ok(ReleasePublications {
		release_tags: Some(release_tags_from_targets(
			record
				.release_targets
				.iter()
				.map(|target| (target.tag, &target.version_format, target.tag_name.as_str())),
		)),
		publications: record.package_publications,
	})
}

/// The tags a release creates: every target with `tag = true`, and the
/// primary tag from the target with `version_format = "primary"`.
fn release_tags_from_targets<'a>(
	targets: impl IntoIterator<Item = (bool, &'a VersionFormat, &'a str)>,
) -> PublishReleaseTags {
	let mut release_tags = PublishReleaseTags::default();

	for (tag, version_format, tag_name) in targets {
		if !tag {
			continue;
		}

		if version_format.is_primary() {
			release_tags.primary = Some(tag_name.to_string());
		}

		release_tags.tags.insert(tag_name.to_string());
	}

	release_tags
}

/// Decide which of `requests` this CI run publishes, from the run's git ref
/// and the whole release: every publication in `release_publications` and
/// the tags the release creates (rendered from configuration when
/// `release_tags` is `None`).
pub(crate) fn scope_requests_to_run_ref(
	configuration: &WorkspaceConfiguration,
	packages: &[PackageRecord],
	release_publications: &[PackagePublicationTarget],
	requests: &mut [PublishRequest],
	release_tags: Option<&PublishReleaseTags>,
) -> MonochangeResult<()> {
	scope_requests_to_run_ref_with_env(
		configuration,
		packages,
		release_publications,
		requests,
		release_tags,
		&current_env_map(),
	)
}

pub(crate) fn scope_requests_to_run_ref_with_env(
	configuration: &WorkspaceConfiguration,
	packages: &[PackageRecord],
	release_publications: &[PackagePublicationTarget],
	requests: &mut [PublishRequest],
	release_tags: Option<&PublishReleaseTags>,
	env_map: &BTreeMap<String, String>,
) -> MonochangeResult<()> {
	let release_requests = build_release_requests(
		configuration,
		packages,
		release_publications,
		&BTreeSet::new(),
	)?;
	let release_tags = match release_tags {
		Some(release_tags) => release_tags.clone(),
		None => configured_release_tags(configuration, packages)?,
	};
	assign_publish_run_scopes(requests, &release_requests, &release_tags, env_map);

	Ok(())
}

struct CliPublishTrustHandler;

impl PublishTrustHandler for CliPublishTrustHandler {
	fn trust_outcome_for_skip(
		&self,
		request: &PublishRequest,
		source: Option<&SourceConfiguration>,
		root: &Path,
		env_map: &BTreeMap<String, String>,
	) -> TrustedPublishingOutcome {
		trust_outcome_for_skip(request, source, root, env_map)
	}

	fn planned_trust_outcome(
		&self,
		request: &PublishRequest,
		source: Option<&SourceConfiguration>,
		root: &Path,
		env_map: &BTreeMap<String, String>,
	) -> TrustedPublishingOutcome {
		planned_trust_outcome(request, source, root, env_map)
	}

	fn enforce_release_trust_prerequisites(
		&self,
		request: &PublishRequest,
		source: Option<&SourceConfiguration>,
		root: &Path,
		env_map: &BTreeMap<String, String>,
	) -> MonochangeResult<()> {
		enforce_release_trust_prerequisites(request, source, root, env_map)
	}
}

fn enforce_release_trust_prerequisites(
	request: &PublishRequest,
	source: Option<&SourceConfiguration>,
	root: &Path,
	env_map: &BTreeMap<String, String>,
) -> MonochangeResult<()> {
	if !request.trusted_publishing.enabled {
		return Ok(());
	}

	let registry = PublishRegistry::Builtin(request.registry);
	let identity = detect_trusted_publishing_identity(env_map);
	let capability_message = trusted_publishing_capability_message(&registry, &identity);
	let preferred = request.trusted_publishing.mode == TrustedPublishingMode::Preferred;

	if !identity.is_verifiable_by_env() {
		if preferred {
			return Ok(());
		}
		return Err(MonochangeError::Config(format!(
			"`{}` requires trusted publishing from a verifiable CI/OIDC identity before built-in release publishing can continue; local/manual publishing is not allowed when `publish.trusted_publishing = true`. {capability_message} Run `monochange publish packages` from the configured CI workflow, set `publish.trusted_publishing.mode = \"preferred\"` to fall back to local credentials when no CI identity is available, or set `publish.trusted_publishing = false` to opt out.",
			request.package_id,
		)));
	}

	let capability = provider_registry_trust_capability(&registry, identity.provider());

	if !capability.trusted_publishing || !capability.ci_identity_verifiable {
		if preferred {
			return Ok(());
		}
		return Err(MonochangeError::Config(format!(
			"`{}` cannot enforce trusted publishing for {} from {}. {capability_message} Set `publish.trusted_publishing.mode = \"preferred\"` to fall back to standard credentials, or `publish.trusted_publishing = false` to opt out for unsupported registries/providers.",
			request.package_id,
			request.registry,
			identity.provider().label(),
		)));
	}

	if request.registry == RegistryKind::Npm {
		reject_npm_token_environment(request, env_map)?;
	}

	let TrustedPublishingIdentity::GitHubActions {
		repository,
		workflow,
		environment,
		..
	} = identity
	else {
		return Ok(());
	};

	let expected = resolve_github_trust_context(root, source, &request.trusted_publishing, env_map)
		.map_err(|error| MonochangeError::Config(format!("{error}. {capability_message}")))?;
	verify_github_trust_context(
		request,
		root,
		env_map,
		&expected,
		repository.as_deref(),
		workflow.as_deref(),
		environment.as_deref(),
	)
}

#[allow(clippy::too_many_arguments)]
fn trust_outcome_for_skip(
	request: &PublishRequest,
	source: Option<&SourceConfiguration>,
	root: &Path,
	env_map: &BTreeMap<String, String>,
) -> TrustedPublishingOutcome {
	if !request.trusted_publishing.enabled {
		disabled_trust_outcome()
	} else if request.registry == RegistryKind::Npm {
		match resolve_github_trust_context(root, source, &request.trusted_publishing, env_map) {
			Ok(context) => {
				let command = render_npm_trust_command(request, &context);
				TrustedPublishingOutcome {
					status: TrustedPublishingStatus::Configured,
					repository: Some(context.repository),
					workflow: Some(context.workflow),
					environment: context.environment,
					setup_url: Some(manual_setup_url(request)),
					message: format!(
						"npm trusted publishing is expected for this package; rerun `{command}` if you need to repair it manually"
					),
				}
			}
			Err(_) => planned_trust_outcome(request, source, root, env_map),
		}
	} else {
		manual_trust_outcome(request, source, root, env_map)
	}
}

fn planned_trust_outcome(
	request: &PublishRequest,
	source: Option<&SourceConfiguration>,
	root: &Path,
	env_map: &BTreeMap<String, String>,
) -> TrustedPublishingOutcome {
	if !request.trusted_publishing.enabled {
		disabled_trust_outcome()
	} else if request.registry == RegistryKind::Npm {
		match resolve_github_trust_context(root, source, &request.trusted_publishing, env_map) {
			Ok(context) => {
				let command = render_npm_trust_command(request, &context);
				TrustedPublishingOutcome {
					status: TrustedPublishingStatus::Planned,
					repository: Some(context.repository),
					workflow: Some(context.workflow),
					environment: context.environment,
					setup_url: Some(manual_setup_url(request)),
					message: format!("would configure npm trusted publishing with `{command}`"),
				}
			}
			Err(_) => manual_trust_outcome(request, source, root, env_map),
		}
	} else {
		manual_trust_outcome(request, source, root, env_map)
	}
}

fn publish_readiness_registry(source: Option<&SourceConfiguration>) -> PublishReadinessRegistry {
	let source = source.cloned();
	let mut registry = PublishReadinessRegistry::new().with_checker(
		RegistryKind::CratesIo,
		Box::new(|root, request| {
			let blockers = cargo_publish_readiness_blockers(root, request)?;
			if blockers.is_empty() {
				Ok(None)
			} else {
				Ok(Some(publish_blocked_message(request, &blockers)))
			}
		}),
	);
	// Trusted-publishing preflight checks apply to every built-in registry so
	// a package whose trust configuration cannot support the publish aborts
	// before any registry mutation. They are environment-aware checkers: they
	// receive the publish executor's environment map instead of reading the
	// process environment, so CI runner identities do not leak into tests
	// that construct their own environments.
	for registry_kind in [
		RegistryKind::Npm,
		RegistryKind::CratesIo,
		RegistryKind::PubDev,
		RegistryKind::Jsr,
		RegistryKind::Pypi,
		RegistryKind::GoProxy,
		RegistryKind::CocoaPodsTrunk,
		RegistryKind::MavenCentral,
	] {
		let source = source.clone();
		registry = registry.with_env_checker(
			registry_kind,
			Box::new(move |root, request, env_map| {
				Ok(
					crate::trusted_publishing_readiness::trusted_publishing_project_blocker_message(
						root,
						source.as_ref(),
						request,
						env_map,
					),
				)
			}),
		);
	}
	registry
}

pub(crate) fn placeholder_manifest_writer_registry() -> PlaceholderManifestWriterRegistry {
	PlaceholderManifestWriterRegistry::new()
		.with_writer(
			RegistryKind::Npm,
			Box::new(|placeholder_dir, request, _root, source| {
				write_npm_placeholder_manifest(placeholder_dir, request, source)
			}),
		)
		.with_writer(
			RegistryKind::CratesIo,
			Box::new(|placeholder_dir, request, root, source| {
				write_cargo_placeholder_manifest(placeholder_dir, request, root, source)
			}),
		)
		.with_writer(
			RegistryKind::PubDev,
			Box::new(|placeholder_dir, request, _root, source| {
				write_dart_placeholder_manifest(placeholder_dir, request, source)
			}),
		)
		.with_writer(
			RegistryKind::Jsr,
			Box::new(|placeholder_dir, request, _root, source| {
				write_jsr_placeholder_manifest(placeholder_dir, request, source)
			}),
		)
		.with_writer(
			RegistryKind::Pypi,
			Box::new(|placeholder_dir, request, _root, source| {
				write_python_placeholder_manifest(placeholder_dir, request, source)
			}),
		)
		.with_writer(
			RegistryKind::GoProxy,
			Box::new(|placeholder_dir, request, _root, _source| {
				write_go_placeholder_manifest(placeholder_dir, request)
			}),
		)
}

fn manual_trust_outcome(
	request: &PublishRequest,
	source: Option<&SourceConfiguration>,
	root: &Path,
	env_map: &BTreeMap<String, String>,
) -> TrustedPublishingOutcome {
	let setup_url = manual_setup_url(request);

	match resolve_github_trust_context(root, source, &request.trusted_publishing, env_map) {
		Ok(context) => {
			let message = if request.registry == RegistryKind::Npm {
				let command = render_npm_trust_command(request, &context);
				format!(
					"configure trusted publishing for `{}` before the next built-in release publish by running `{command}`; you can also open {} and register {} there",
					request.package_name,
					setup_url,
					format_manual_trust_context(&context),
				)
			} else {
				format!(
					"configure trusted publishing manually for `{}` before the next built-in release publish; open {} and register {} there",
					request.package_name,
					setup_url,
					format_manual_trust_context(&context),
				)
			};

			TrustedPublishingOutcome {
				status: TrustedPublishingStatus::ManualActionRequired,
				repository: Some(context.repository),
				workflow: Some(context.workflow),
				environment: context.environment,
				setup_url: Some(setup_url),
				message,
			}
		}
		Err(error) => {
			let capability_message =
				trusted_publishing_capability_message_for_builtin(request.registry, env_map);
			TrustedPublishingOutcome {
				status: TrustedPublishingStatus::ManualActionRequired,
				repository: request.trusted_publishing.repository.clone(),
				workflow: request.trusted_publishing.workflow.clone(),
				environment: request.trusted_publishing.environment.clone(),
				setup_url: Some(setup_url.clone()),
				message: format!(
					"configure trusted publishing manually for `{}` before the next built-in release publish; open {} and finish the GitHub context setup first: {}. {capability_message}",
					request.package_name, setup_url, error,
				),
			}
		}
	}
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::cloned_ref_to_slice_refs)]
#[path = "__tests__/package_publish_tests.rs"]
mod tests;
