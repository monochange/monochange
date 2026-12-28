use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_core::Ecosystem;
use monochange_core::GitHubTrustContext;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackagePublicationTarget;
use monochange_core::PackageType;
use monochange_core::RegistryKind;
use monochange_core::ReleaseRecordDiscovery;
use monochange_core::SourceConfiguration;
use monochange_core::WorkspaceConfiguration;
use monochange_github::resolve_configured_github_trust_context;
use monochange_publish::CratesIoGitHubTrustedPublisher;
use monochange_publish::CratesIoTrustedPublishingClient;
use serde::Deserialize;
use serde::Serialize;

use crate::OutputFormat;
use crate::PreparedRelease;
use crate::cohort_fence::CrossCohortDependencyCheck;
use crate::cohort_fence::check_upstream_versions;
use crate::output::text::Outcome;
use crate::output::text::TableCell;
use crate::output::text::TextReport;
use crate::output::text::TextTheme;
use crate::output::text::Tone;
use crate::output::text::plural;
use crate::package_publish;
use crate::release_record::discover_newest_release_record;
use crate::trusted_publishing_readiness::TrustedPublishingReadiness;
use crate::trusted_publishing_readiness::TrustedPublishingReadinessStatus;

const PUBLISH_READINESS_KIND: &str = "monochange.publishReadiness";
const PUBLISH_READINESS_SCHEMA_VERSION: u64 = 3;
const FNV_OFFSET_BASIS: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct PublishReadinessOptions {
	pub from: String,
	pub selected_packages: BTreeSet<String>,
	pub format: OutputFormat,
	pub output: Option<PathBuf>,
	pub cross_cohort_dependencies: CrossCohortDependencyCheck,
	pub require_published: bool,
	pub require_trusted_publisher: bool,
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
struct PublishReadinessRequirements {
	require_published: bool,
	require_trusted_publisher: bool,
}

impl PublishReadinessRequirements {
	fn any(self) -> bool {
		self.require_published || self.require_trusted_publisher
	}
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PublishRequirementStatus {
	Satisfied,
	NotRequired,
	Blocked,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct PublishRequirementCheck {
	pub status: PublishRequirementStatus,
	pub message: String,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PublishReadinessGlobalStatus {
	Ready,
	Blocked,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PublishReadinessPackageStatus {
	Ready,
	AlreadyPublished,
	Unsupported,
	Blocked,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct PublishReadinessPackage {
	pub package: String,
	pub ecosystem: Ecosystem,
	pub registry: String,
	pub version: String,
	pub status: PublishReadinessPackageStatus,
	pub message: String,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub trusted_publishing: Option<TrustedPublishingReadiness>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub published: Option<PublishRequirementCheck>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub trusted_publisher: Option<PublishRequirementCheck>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct PublishOrderFinding {
	/// Package the finding applies to; `None` for report-level findings.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub package: Option<String>,
	pub message: String,
	pub blocking: bool,
	/// Why a dependency on another cohort is not confirmed; `None` for findings
	/// about the publish order.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub kind: Option<PublishFindingKind>,
}

/// Why readiness could not confirm a version required from another cohort.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PublishFindingKind {
	/// The registry answered and serves no matching version.
	UpstreamVersionMissing,
	/// The registry did not answer, so the version may be published.
	UpstreamLookupFailed,
	/// The requirement cannot be compared with published versions.
	UpstreamRequirementUnverified,
	/// A dependency in the same cohort is blocked by one of the above.
	DependencyBlocked,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct PublishReadinessReport {
	#[serde(default = "publish_readiness_schema_version")]
	pub schema_version: u64,
	#[serde(default = "default_publish_readiness_kind")]
	pub kind: String,
	pub status: PublishReadinessGlobalStatus,
	pub from: String,
	pub resolved_commit: String,
	pub record_commit: String,
	pub package_set_fingerprint: String,
	#[serde(default = "default_publish_readiness_input_fingerprint")]
	pub input_fingerprint: String,
	pub packages: Vec<PublishReadinessPackage>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub publish_order: Vec<String>,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub order_findings: Vec<PublishOrderFinding>,
	/// How dependencies on other cohorts were checked; `None` when the
	/// workspace declares no cohorts.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cross_cohort_dependencies: Option<CrossCohortDependencyCheck>,
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub require_published: bool,
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub require_trusted_publisher: bool,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
struct PublishReadinessSource<'a> {
	from: &'a str,
	resolved_commit: &'a str,
	record_commit: &'a str,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct PackageIdentity<'a> {
	package: &'a str,
	ecosystem: Ecosystem,
	registry: &'a str,
	version: &'a str,
}

pub(crate) async fn run_publish_readiness(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	options: &PublishReadinessOptions,
) -> MonochangeResult<String> {
	let requirements = PublishReadinessRequirements {
		require_published: options.require_published,
		require_trusted_publisher: options.require_trusted_publisher,
	};
	let report = build_publish_readiness_report(
		root,
		loaded,
		&options.from,
		&options.selected_packages,
		Some(options.cross_cohort_dependencies),
		requirements,
	)
	.await?;
	options
		.output
		.as_deref()
		.map(|output| write_report_artifact(output, &report))
		.transpose()?;
	let rendered = render_report(&report, options.format)?;
	strict_readiness_exit(requirements, &report, rendered)
}

fn strict_readiness_exit(
	requirements: PublishReadinessRequirements,
	report: &PublishReadinessReport,
	rendered: String,
) -> MonochangeResult<String> {
	if !requirements.any() || report.status != PublishReadinessGlobalStatus::Blocked {
		return Ok(rendered);
	}

	let unresolved = report
		.packages
		.iter()
		.filter(|package| {
			matches!(
				package.status,
				PublishReadinessPackageStatus::Blocked | PublishReadinessPackageStatus::Unsupported
			)
		})
		.count();
	let packages = plural(report.packages.len(), "package", "packages");

	Err(MonochangeError::Reported {
		output: rendered,
		diagnostic: format!(
			"publish readiness is blocked: {unresolved} unresolved out of {packages}; resolve the per-package findings and rerun"
		),
	})
}

/// Return the packages that both `artifact_path` and a fresh check call ready,
/// or `None` when there is nothing to publish.
///
/// The set is never empty, because publish planning reads an empty set as
/// "every package".
///
/// An artifact written with `block` is checked against the registries again, so
/// it cannot vouch for a version that has since been yanked.
///
/// # Errors
///
/// Returns [`MonochangeError`] if the artifact does not match the workspace, or
/// if there are packages to publish and none of them is ready.
pub(crate) async fn publish_plan_package_filter_from_readiness_artifact(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	selected_packages: &BTreeSet<String>,
	artifact_path: &Path,
) -> MonochangeResult<Option<BTreeSet<String>>> {
	let artifact = read_report_artifact(artifact_path)?;
	let enforced = artifact
		.cross_cohort_dependencies
		.filter(|check| *check == CrossCohortDependencyCheck::Block);
	let current_report = build_publish_readiness_report_for_publish(
		root,
		loaded,
		prepared_release,
		selected_packages,
		enforced,
	)
	.await?;
	validate_publish_readiness_plan_artifact(&artifact, &current_report)?;

	let artifact_ready_packages = publish_plan_ready_package_ids(&artifact);
	let current_ready_packages = publish_plan_ready_package_ids(&current_report);
	let ready_packages = current_ready_packages
		.intersection(&artifact_ready_packages)
		.cloned()
		.collect::<BTreeSet<_>>();

	if !ready_packages.is_empty() {
		return Ok(Some(ready_packages));
	}

	if enforced.is_some() && !current_report.packages.is_empty() {
		return Err(MonochangeError::Config(
			"no selected package is ready to publish; run `monochange publish readiness --from HEAD --cross-cohort-dependencies block` and resolve its findings first".to_string(),
		));
	}

	// Only externally published packages are unsupported, and no plan
	// contains them.
	let has_packages_to_publish = current_report
		.packages
		.iter()
		.any(|package| package.status != PublishReadinessPackageStatus::Unsupported);

	if has_packages_to_publish {
		return Err(MonochangeError::Config(
			"no selected package is ready to publish in both the readiness artifact and the current check; run `monochange publish readiness --from HEAD --output <PATH>` and resolve its findings first".to_string(),
		));
	}

	Ok(None)
}

/// Build the report for a release record. `dependency_check` is `None` when
/// nobody reads the findings about other cohorts, which saves their lookups.
async fn build_publish_readiness_report(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	from: &str,
	selected_packages: &BTreeSet<String>,
	dependency_check: Option<CrossCohortDependencyCheck>,
	requirements: PublishReadinessRequirements,
) -> MonochangeResult<PublishReadinessReport> {
	let configuration = &loaded.configuration;
	let discovery = discover_newest_release_record(root, from)
		.await?
		.into_legacy();
	let input_fingerprint = publish_readiness_input_fingerprint(root, configuration)?;
	#[allow(clippy::let_and_return, unused_must_use)]
	let publish_report = {
		// patch-coverage:ignore-start -- the dry-run await's error branch is only attributable from the spawned binary; the success path is covered by the publish-readiness integration test and the empty-publications unit test.
		package_publish::run_publish_packages_with_publications(
			root,
			configuration,
			&discovery.record.package_publications,
			selected_packages,
			true,
			false,
		)
		.await?
		// patch-coverage:ignore-end
	};
	// patch-coverage:ignore-start -- llvm-cov attributes this Ok-return region to the caller; covered by the empty-publications unit test and the publish-readiness integration test.
	let (requests, workspace_packages) = rebuild_publish_requests(
		root,
		configuration,
		&discovery.record.package_publications,
		selected_packages,
	)?;
	// patch-coverage:ignore-end
	build_report_from_publish_report(
		ReportBuildContext {
			root,
			configuration,
			source: configuration.source.as_ref(),
			record_order: Some(&discovery.record.package_publications),
			requests,
			workspace_packages,
			env_map: monochange_publish::current_env_map(),
			registry_transport: None,
			cross_cohort: dependency_check.map(|check| (loaded, check)),
			requirements,
		},
		source_from_discovery(&discovery),
		&publish_report,
		input_fingerprint,
	)
	.await
}

async fn build_publish_readiness_report_for_publish(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	prepared_release: Option<&PreparedRelease>,
	selected_packages: &BTreeSet<String>,
	dependency_check: Option<CrossCohortDependencyCheck>,
) -> MonochangeResult<PublishReadinessReport> {
	let configuration = &loaded.configuration;

	if let Some(prepared_release) = prepared_release {
		let input_fingerprint = publish_readiness_input_fingerprint(root, configuration)?;
		let publication_targets =
			package_publish::release_record_package_publications_from_prepared_or_ref(
				root,
				Some(prepared_release),
				"HEAD",
			)
			.await?
			.publications;
		let publish_report = package_publish::run_publish_packages(
			root,
			configuration,
			Some(prepared_release),
			selected_packages,
			true,
			false,
		)
		.await?;
		let (requests, workspace_packages) =
			rebuild_publish_requests(root, configuration, &publication_targets, selected_packages)?;
		let source = PublishReadinessSource {
			from: "prepared-release",
			resolved_commit: "prepared-release",
			record_commit: "prepared-release",
		};
		return build_report_from_publish_report(
			ReportBuildContext {
				root,
				configuration,
				source: configuration.source.as_ref(),
				record_order: None,
				requests,
				workspace_packages,
				env_map: monochange_publish::current_env_map(),
				registry_transport: None,
				cross_cohort: dependency_check.map(|check| (loaded, check)),
				requirements: PublishReadinessRequirements::default(),
			},
			source,
			&publish_report,
			input_fingerprint,
		)
		.await;
	}

	build_publish_readiness_report(
		root,
		loaded,
		"HEAD",
		selected_packages,
		dependency_check,
		PublishReadinessRequirements::default(),
	)
	.await
}

/// Rebuild the dependency-corrected publish requests the dry-run used so
/// trusted-publishing readiness can join dry-run outcomes to their effective
/// per-package trust settings.
fn rebuild_publish_requests(
	root: &Path,
	configuration: &WorkspaceConfiguration,
	publication_targets: &[PackagePublicationTarget],
	selected_packages: &BTreeSet<String>,
) -> MonochangeResult<(
	Vec<monochange_publish::PublishRequest>,
	Vec<monochange_core::PackageRecord>,
)> {
	let workspace = crate::workspace_ops::discover_release_workspace(root, configuration)?;
	// patch-coverage:ignore-start -- the error branch requires a custom-registry publication, which built-in publishing rejects before readiness runs.
	let requests = monochange_publish::build_release_requests(
		configuration,
		&workspace.packages,
		publication_targets,
		selected_packages,
	)?;
	// patch-coverage:ignore-end
	// patch-coverage:ignore-start -- llvm-cov attributes this Ok-return region to the spawned binary; exercised by the empty-publications unit test and the publish-readiness integration test.
	Ok((requests, workspace.packages))
	// patch-coverage:ignore-end
}

fn publish_request_key(
	package_id: &str,
	registry: &str,
	version: &str,
) -> (String, String, String) {
	(
		package_id.to_string(),
		registry.to_string(),
		version.to_string(),
	)
}

fn disabled_trust_readiness_fallback() -> TrustedPublishingReadiness {
	TrustedPublishingReadiness {
		status: TrustedPublishingReadinessStatus::Disabled,
		message: "trusted publishing could not be evaluated because the publish request was not found; publish runs verify trust settings separately".to_string(),
	}
}

struct ReportBuildContext<'a> {
	root: &'a Path,
	configuration: &'a WorkspaceConfiguration,
	source: Option<&'a SourceConfiguration>,
	record_order: Option<&'a [PackagePublicationTarget]>,
	/// Dependency-corrected publish requests rebuilt with the same publication
	/// targets the dry-run publish used; joined to dry-run outcomes by
	/// (package id, registry, version) for trusted-publishing checks.
	requests: Vec<monochange_publish::PublishRequest>,
	workspace_packages: Vec<monochange_core::PackageRecord>,
	/// Publish-time environment variables used for trusted-publishing checks.
	env_map: BTreeMap<String, String>,
	/// Registry transport override for trusted-publishing probes; `None` uses
	/// the current environment's registry endpoints.
	registry_transport: Option<(
		&'a monochange_publish::Client,
		&'a monochange_publish::RegistryEndpoints,
	)>,
	/// Cohort ownership and what to do about versions that other cohorts have
	/// not published; `None` skips the check.
	cross_cohort: Option<(&'a LoadedWorkspaceConfiguration, CrossCohortDependencyCheck)>,
	/// Opt-in strict readiness requirements that block and fail closed.
	requirements: PublishReadinessRequirements,
}

async fn build_report_from_publish_report(
	context: ReportBuildContext<'_>,
	source: PublishReadinessSource<'_>,
	report: &package_publish::PackagePublishReport,
	input_fingerprint: String,
) -> MonochangeResult<PublishReadinessReport> {
	let env_map = context.env_map.clone();
	let mut request_by_key = BTreeMap::new();

	for request in &context.requests {
		request_by_key.insert(
			publish_request_key(
				request.package_id.as_str(),
				request.registry.to_string().as_str(),
				request.version.as_str(),
			),
			request,
		);
	}

	let mut packages = Vec::with_capacity(report.packages.len());

	for outcome in &report.packages {
		let key = publish_request_key(
			outcome.package.as_str(),
			outcome.registry.as_str(),
			outcome.version.as_str(),
		);
		let request = request_by_key.get(&key).copied();

		let trust_readiness = match request {
			Some(request) if context.requirements.require_trusted_publisher => {
				crate::trusted_publishing_readiness::check_configured_trusted_publishing_readiness(
					context.root,
					context.source,
					request,
					&env_map,
				)
			}
			Some(request) if context.requirements.require_published => {
				crate::trusted_publishing_readiness::check_published_only_trust_readiness(
					request, &env_map,
				)
			}
			Some(request) => {
				crate::trusted_publishing_readiness::check_trusted_publishing_readiness(
					context.root,
					context.source,
					request,
					&env_map,
					context.registry_transport,
				)
				.await
			}
			None => disabled_trust_readiness_fallback(),
		};

		let blocked_by_trust = trust_readiness.status == TrustedPublishingReadinessStatus::Blocked;
		packages.push(PublishReadinessPackage {
			package: outcome.package.clone(),
			ecosystem: outcome.ecosystem,
			registry: outcome.registry.clone(),
			version: outcome.version.clone(),
			status: if blocked_by_trust {
				PublishReadinessPackageStatus::Blocked
			} else {
				readiness_status_from_publish_status(outcome.status)
			},
			message: if blocked_by_trust {
				trust_readiness.message.clone()
			} else {
				outcome.message.clone()
			},

			trusted_publishing: Some(trust_readiness),
			published: None,
			trusted_publisher: None,
		});
	}

	let publish_order = packages
		.iter()
		.map(|package| package.package.clone())
		.collect::<Vec<_>>();
	let mut order_findings = publication_order_findings(&context, &publish_order);
	let cross_cohort = context
		.cross_cohort
		.filter(|(loaded, _)| loaded.has_cohorts());

	if let Some((loaded, check)) = cross_cohort {
		// A published package cannot change any more, so nothing depends on
		// this check for it and an interrupted run can resume.
		let consumers = packages
			.iter()
			.filter(|package| package.status != PublishReadinessPackageStatus::AlreadyPublished)
			.map(|package| package.package.as_str())
			.collect();
		let findings = check_upstream_versions(
			loaded,
			&context.workspace_packages,
			&consumers,
			check,
			|| {
				match context.registry_transport {
					Some((client, endpoints)) => Ok((client.clone(), endpoints.clone())),
					None => {
						Ok((
							monochange_publish::registry_client()?,
							monochange_publish::RegistryEndpoints::from_env(),
						))
					}
				}
			},
		)
		.await?;
		order_findings.extend(findings);
	}

	apply_order_findings(&mut packages, &order_findings);

	if context.requirements.any() {
		apply_strict_publish_requirements(&context, &env_map, &request_by_key, &mut packages).await;
	}

	let status = if packages.iter().any(|package| {
		matches!(
			package.status,
			PublishReadinessPackageStatus::Unsupported | PublishReadinessPackageStatus::Blocked
		)
	}) {
		PublishReadinessGlobalStatus::Blocked
	} else {
		PublishReadinessGlobalStatus::Ready
	};

	let package_set_fingerprint = package_set_fingerprint(&packages);
	Ok(PublishReadinessReport {
		schema_version: PUBLISH_READINESS_SCHEMA_VERSION,
		kind: PUBLISH_READINESS_KIND.to_string(),
		status,
		from: source.from.to_string(),
		resolved_commit: source.resolved_commit.to_string(),
		record_commit: source.record_commit.to_string(),
		package_set_fingerprint,
		input_fingerprint,
		packages,
		publish_order,
		order_findings,
		cross_cohort_dependencies: cross_cohort.map(|(_, check)| check),
		require_published: context.requirements.require_published,
		require_trusted_publisher: context.requirements.require_trusted_publisher,
	})
}

/// Validate the planned publish order against the workspace dependency graph
/// and the release-record publication order.
fn publication_order_findings(
	context: &ReportBuildContext<'_>,
	publish_order: &[String],
) -> Vec<PublishOrderFinding> {
	let mut findings = Vec::new();

	if publish_order.is_empty() {
		return findings;
	}

	let positions = publish_order
		.iter()
		.enumerate()
		.map(|(position, package_id)| (package_id.as_str(), position))
		.collect::<BTreeMap<_, _>>();
	let edges = monochange_publish::publish_order_dependency_edges(
		context.configuration,
		&context.workspace_packages,
	);
	let config_ids_by_record_id =
		monochange_publish::config_ids_by_package_record_id(&context.workspace_packages);

	let mut order_violations = edges
		.iter()
		.filter_map(|edge| {
			let from_id = config_ids_by_record_id.get(&edge.from_package_id)?;
			let to_id = config_ids_by_record_id.get(&edge.to_package_id)?;
			let from_position = positions.get(from_id.as_str()).copied()?;
			let to_position = positions.get(to_id.as_str()).copied()?;
			(to_position > from_position).then(|| (from_id.clone(), to_id.clone(), edge.clone()))
		})
		.collect::<Vec<_>>();
	order_violations.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));

	for (from_id, to_id, edge) in order_violations {
		findings.push(PublishOrderFinding {
			package: Some(from_id),
			message: format!(
				"publishes before its dependency `{to_id}` ({}, {}) even though the publish plan should order dependencies first",
				edge.dependency_kind,
				edge.source_field.as_deref().unwrap_or("unknown field")
			),
			blocking: true,
			kind: None,
		});
	}

	if let Some(record_order) = context.record_order {
		let record_ids = record_order
			.iter()
			.filter(|publication| positions.contains_key(publication.package.as_str()))
			.map(|publication| publication.package.clone())
			.collect::<Vec<_>>();

		if record_ids != publish_order {
			findings.push(PublishOrderFinding {
				package: None,
				message: format!(
					"release record publication order ({}) differs from the dependency-corrected publish order ({}); publishing follows the dependency-corrected order",
					record_ids.join(", "),
					publish_order.join(", ")
				),
				blocking: false,
				kind: None,
			});
		}
	}

	findings
}

fn apply_order_findings(
	packages: &mut [PublishReadinessPackage],
	findings: &[PublishOrderFinding],
) {
	for finding in findings {
		let Some(package_id) = finding.package.as_deref().filter(|_| finding.blocking) else {
			continue;
		};

		for package in packages
			.iter_mut()
			.filter(|package| package.package == package_id)
		{
			package.status = PublishReadinessPackageStatus::Blocked;
			package.message.clone_from(&finding.message);
		}
	}
}

async fn apply_strict_publish_requirements(
	context: &ReportBuildContext<'_>,
	env_map: &BTreeMap<String, String>,
	request_by_key: &BTreeMap<(String, String, String), &monochange_publish::PublishRequest>,
	packages: &mut [PublishReadinessPackage],
) {
	let requirements = context.requirements;
	let mut pinned_probe_client = None;
	let mut probe_client_error = None;
	let mut pinned_probe_endpoints = None;

	if requirements.require_published && context.registry_transport.is_none() {
		match monochange_publish::registry_client() {
			Ok(client) => pinned_probe_client = Some(client),
			// patch-coverage:ignore-start -- registry client build failure requires a broken TLS/network environment.
			Err(error) => probe_client_error = Some(error.render()),
			// patch-coverage:ignore-end
		}
		pinned_probe_endpoints = Some(monochange_publish::RegistryEndpoints::from_env());
	}

	let probe_client = context
		.registry_transport
		.map(|(client, _)| client)
		.or(pinned_probe_client.as_ref());
	let probe_endpoints = context
		.registry_transport
		.map(|(_, endpoints)| endpoints)
		.or(pinned_probe_endpoints.as_ref());
	let mut trusted_publisher_client = requirements
		.require_trusted_publisher
		.then(|| build_trusted_publisher_client(context, env_map));

	for package in packages.iter_mut() {
		let request = request_by_key
			.get(&publish_request_key(
				&package.package,
				&package.registry,
				&package.version,
			))
			.copied();
		let mut strict_blockers = Vec::new();
		let mut published_check = None;
		let mut trusted_publisher_check = None;

		if requirements.require_published {
			let check = match request {
				Some(request) => {
					check_published_requirement(
						package,
						request,
						probe_client,
						probe_endpoints,
						probe_client_error.as_deref(),
					)
					.await
				}
				None => {
					blocked_requirement(format!(
						"no publish request was found for `{}` {} on {}; readiness could not verify that the package has a published registry version",
						package.package, package.version, package.registry
					))
				}
			};

			if check.status == PublishRequirementStatus::Blocked {
				strict_blockers.push(check.message.clone());
			}
			published_check = Some(check);
		}

		if requirements.require_trusted_publisher {
			let check = match request {
				None => {
					blocked_requirement(format!(
						"no publish request was found for `{}`; readiness could not verify its trusted publisher configuration",
						package.package
					))
				}
				Some(request) => {
					match trusted_publisher_client.as_mut() {
						Some(Ok(client)) => {
							check_trusted_publisher_requirement(context, request, client).await
						}
						// patch-coverage:ignore-start -- HTTP client initialization failure requires a broken TLS/network environment.
						Some(Err(error)) => {
							blocked_requirement(format!(
								"trusted publisher could not be verified for `{}`: {error}",
								package.package
							))
						}
						None => {
							blocked_requirement(format!(
								"trusted publisher lookup is unavailable for `{}`",
								package.package
							))
						} // patch-coverage:ignore-end
					}
				}
			};

			if check.status == PublishRequirementStatus::Blocked {
				strict_blockers.push(check.message.clone());
			} else if check.status == PublishRequirementStatus::Satisfied
				&& package.trusted_publishing.as_ref().is_some_and(|trust| {
					trust.status == TrustedPublishingReadinessStatus::ManualVerificationRequired
				}) {
				package.trusted_publishing = Some(TrustedPublishingReadiness {
					status: TrustedPublishingReadinessStatus::Verified,
					message: check.message.clone(),
				});
			}
			trusted_publisher_check = Some(check);
		}

		if !strict_blockers.is_empty() {
			let mut messages = Vec::with_capacity(strict_blockers.len() + 1);
			if package.status == PublishReadinessPackageStatus::Blocked
				&& !package.message.is_empty()
			{
				messages.push(package.message.clone());
			}
			for blocker in strict_blockers {
				if !messages.contains(&blocker) {
					messages.push(blocker);
				}
			}
			package.status = PublishReadinessPackageStatus::Blocked;
			package.message = messages.join("; ");
		}
		package.published = published_check;
		package.trusted_publisher = trusted_publisher_check;
	}
}

fn build_trusted_publisher_client(
	context: &ReportBuildContext<'_>,
	env_map: &BTreeMap<String, String>,
) -> Result<CratesIoTrustedPublishingClient, String> {
	match context.registry_transport {
		// Injected transport is test-only; production always uses the fixed
		// first-party endpoint in `first_party`, ignoring registry endpoint
		// environment overrides.
		Some((client, endpoints)) => {
			Ok(CratesIoTrustedPublishingClient::with_transport(
				client.clone(),
				endpoints.crates_io_api.clone(),
				env_map,
			)
			.with_min_interval(std::time::Duration::ZERO))
		}
		None => {
			CratesIoTrustedPublishingClient::first_party(env_map).map_err(|error| error.render())
		}
	}
}

async fn check_published_requirement(
	package: &PublishReadinessPackage,
	request: &monochange_publish::PublishRequest,
	client: Option<&monochange_publish::Client>,
	endpoints: Option<&monochange_publish::RegistryEndpoints>,
	client_error: Option<&str>,
) -> PublishRequirementCheck {
	let (Some(client), Some(endpoints)) = (client, endpoints) else {
		return blocked_requirement(format!(
			"could not verify that `{}` has a published version on {}: {}",
			package.package,
			package.registry,
			client_error.unwrap_or("registry transport is unavailable")
		));
	};

	match monochange_publish::registry_package_exists_with_transport(request, client, endpoints)
		.await
	{
		Ok(Some(true)) => {
			satisfied_requirement(format!(
				"`{}` has at least one published version on {} (0.0.0 counts)",
				package.package, package.registry
			))
		}
		Ok(Some(false)) => {
			blocked_requirement(format!(
				"`{}` has no published version on {} (0.0.0 counts); run `monochange publish placeholder` for this release, then rerun `monochange publish readiness --from HEAD --require-published --output <PATH>`",
				package.package, package.registry
			))
		}
		Ok(None) => {
			blocked_requirement(format!(
				"`{}` publishes to {}, which `--require-published` cannot verify through monochange's package-existence probe; supported registries are npm, crates.io, and pub.dev",
				package.package, package.registry
			))
		}
		Err(error) => {
			blocked_requirement(format!(
				"could not verify whether `{}` has a published version on {}: {}; rerun when the registry responds",
				package.package,
				package.registry,
				error.render()
			))
		}
	}
}

async fn check_trusted_publisher_requirement(
	context: &ReportBuildContext<'_>,
	request: &monochange_publish::PublishRequest,
	client: &mut CratesIoTrustedPublishingClient,
) -> PublishRequirementCheck {
	let package = &request.package_id;

	if !request.trusted_publishing.enabled {
		return requirement_check(
			PublishRequirementStatus::NotRequired,
			format!(
				"trusted publishing is disabled for `{package}`; no trusted publisher configuration is required"
			),
		);
	}

	if request.registry != RegistryKind::CratesIo {
		return blocked_requirement(format!(
			"`{package}` enables trusted publishing for {}, but `--require-trusted-publisher` can confirm registry-side trusted publishers only for crates.io; keep trusted publishing enabled and verify that registry's trusted publisher settings separately, or omit `--require-trusted-publisher` for this selection",
			request.registry
		));
	}

	let expected = match resolve_configured_github_trust_context(
		context.source,
		&request.trusted_publishing,
	) {
		Ok(expected) => expected,
		Err(error) => {
			return blocked_requirement(format!(
				"trusted publisher could not be verified for `{package}`: {error}"
			));
		}
	};

	let configs = match client.github_configs(&request.package_name).await {
		Ok(configs) => configs,
		Err(error) => {
			return blocked_requirement(format!(
				"trusted publisher could not be verified for `{package}`: {}",
				error.render()
			));
		}
	};

	if configs
		.iter()
		.any(|config| crates_io_github_trusted_publisher_matches(config, &expected))
	{
		return satisfied_requirement(format!(
			"crates.io trusted publisher for `{package}` matches {}",
			format_trust_context(&expected)
		));
	}

	let count = configs.len();
	blocked_requirement(format!(
		"crates.io trusted publisher for `{package}` does not match {}; found {count} configured trusted publisher(s) for the crate. Update the Trusted Publishing settings at https://crates.io/crates/{}/settings so repository owner and name, workflow filename, and environment match; strict verification never uses the current runner's OIDC identity",
		format_trust_context(&expected),
		request.package_name
	))
}

fn crates_io_github_trusted_publisher_matches(
	config: &CratesIoGitHubTrustedPublisher,
	expected: &GitHubTrustContext,
) -> bool {
	let Some((owner, repository)) = expected.repository.split_once('/') else {
		return false;
	};

	config.repository_owner.eq_ignore_ascii_case(owner)
		&& config.repository_name.eq_ignore_ascii_case(repository)
		&& config.workflow_filename == expected.workflow
		&& trusted_publisher_environment_matches(
			config.environment.as_deref(),
			expected.environment.as_deref(),
		)
}

fn trusted_publisher_environment_matches(registry: Option<&str>, expected: Option<&str>) -> bool {
	let normalize = |value: Option<&str>| {
		value
			.map(str::trim)
			.filter(|value| !value.is_empty())
			.map(str::to_string)
	};

	match (normalize(registry), normalize(expected)) {
		(None, None) => true,
		(Some(registry), Some(expected)) => registry.eq_ignore_ascii_case(&expected),
		_ => false,
	}
}

fn format_trust_context(context: &GitHubTrustContext) -> String {
	let mut rendered = format!(
		"repository `{}` and workflow `{}`",
		context.repository, context.workflow
	);

	if let Some(environment) = &context.environment {
		let _ = write!(rendered, " and environment `{environment}`");
	} else {
		rendered.push_str(" and no environment");
	}

	rendered
}

fn requirement_check(status: PublishRequirementStatus, message: String) -> PublishRequirementCheck {
	PublishRequirementCheck { status, message }
}

fn blocked_requirement(message: String) -> PublishRequirementCheck {
	requirement_check(PublishRequirementStatus::Blocked, message)
}

fn satisfied_requirement(message: String) -> PublishRequirementCheck {
	requirement_check(PublishRequirementStatus::Satisfied, message)
}

fn source_from_discovery(discovery: &ReleaseRecordDiscovery) -> PublishReadinessSource<'_> {
	PublishReadinessSource {
		from: &discovery.input_ref,
		resolved_commit: &discovery.resolved_commit,
		record_commit: &discovery.record_commit,
	}
}

fn publish_readiness_input_fingerprint(
	root: &Path,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<String> {
	let paths = publish_readiness_input_paths(root, configuration);
	let mut hash = FNV_OFFSET_BASIS;
	hash = update_input_fingerprint_hash(hash, b"monochange.publishReadiness.inputs.v1");

	for path in paths {
		let relative = readiness_relative_path(root, &path);
		let contents = fs::read(&path).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to read publish readiness input {}: {error}",
				path.display()
			))
		})?;
		hash = update_input_fingerprint_hash(hash, relative.as_bytes());
		hash = update_input_fingerprint_hash(hash, b"\0");
		hash = update_input_fingerprint_hash(hash, contents.len().to_string().as_bytes());
		hash = update_input_fingerprint_hash(hash, b"\0");
		hash = update_input_fingerprint_hash(hash, &contents);
		hash = update_input_fingerprint_hash(hash, b"\0");
	}

	Ok(format!("fnv1a64:{hash:016x}"))
}

fn publish_readiness_input_paths(
	root: &Path,
	configuration: &WorkspaceConfiguration,
) -> BTreeSet<PathBuf> {
	let mut paths = BTreeSet::new();
	insert_existing_path(&mut paths, root.join("monochange.toml"));

	for package in &configuration.packages {
		let package_root = root.join(&package.path);

		for manifest in package_manifest_names(package.package_type) {
			insert_existing_path(&mut paths, package_root.join(manifest));
		}

		insert_lockfile_paths(&mut paths, &package_root);
	}

	insert_publish_tooling_paths(&mut paths, root);
	insert_lockfile_paths(&mut paths, root);
	paths
}

fn insert_publish_tooling_paths(paths: &mut BTreeSet<PathBuf>, root: &Path) {
	for path in [
		"Cargo.toml",
		"package.json",
		"pnpm-workspace.yaml",
		".npmrc",
		".yarnrc",
		".yarnrc.yml",
		".cargo/config.toml",
		".cargo/config",
		"rust-toolchain.toml",
		"rust-toolchain",
		"pyproject.toml",
		"setup.cfg",
		"setup.py",
		"uv.toml",
		"poetry.toml",
		"pdm.toml",
		"deno.json",
		"deno.jsonc",
		"pubspec.yaml",
	] {
		insert_existing_path(paths, root.join(path));
	}
}

fn insert_lockfile_paths(paths: &mut BTreeSet<PathBuf>, root: &Path) {
	for path in [
		"Cargo.lock",
		"package-lock.json",
		"npm-shrinkwrap.json",
		"pnpm-lock.yaml",
		"yarn.lock",
		"bun.lock",
		"bun.lockb",
		"deno.lock",
		"pubspec.lock",
		"uv.lock",
		"poetry.lock",
		"pdm.lock",
	] {
		insert_existing_path(paths, root.join(path));
	}
}

fn package_manifest_names(package_type: PackageType) -> &'static [&'static str] {
	package_manifest_names_for_type(package_type.as_str())
}

fn package_manifest_names_for_type(package_type: &str) -> &'static [&'static str] {
	match package_type {
		"cargo" => &["Cargo.toml"],
		"npm" => &["package.json"],
		"deno" => &["deno.json", "deno.jsonc"],
		"dart" | "flutter" => &["pubspec.yaml"],
		"python" => &["pyproject.toml"],
		_ => &[],
	}
}

fn insert_existing_path(paths: &mut BTreeSet<PathBuf>, path: PathBuf) {
	if path.is_file() {
		paths.insert(path);
	}
}

fn readiness_relative_path(root: &Path, path: &Path) -> String {
	path.strip_prefix(root)
		.unwrap_or(path)
		.to_string_lossy()
		.replace('\\', "/")
}

fn update_input_fingerprint_hash(mut hash: u64, bytes: &[u8]) -> u64 {
	for byte in bytes {
		hash ^= u64::from(*byte);
		hash = hash.wrapping_mul(FNV_PRIME);
	}

	hash
}

fn validate_readiness_input_fingerprint(
	artifact: &PublishReadinessReport,
	current: &PublishReadinessReport,
) -> MonochangeResult<()> {
	if artifact.input_fingerprint == current.input_fingerprint {
		return Ok(());
	}

	Err(MonochangeError::Config(
		"publish readiness artifact inputs are stale; workspace config, manifests, lockfiles, or publish tooling inputs changed, so rerun `monochange publish readiness --from HEAD --output <PATH>`".to_string(),
	))
}

fn readiness_status_from_publish_status(
	status: package_publish::PackagePublishStatus,
) -> PublishReadinessPackageStatus {
	match status {
		// A deferred or out-of-scope package publishes from its own release
		// tag run; the current ref decides only which run publishes it.
		package_publish::PackagePublishStatus::Planned
		| package_publish::PackagePublishStatus::Published
		| package_publish::PackagePublishStatus::Staged
		| package_publish::PackagePublishStatus::DeferredToTag
		| package_publish::PackagePublishStatus::SkippedOutOfScope => {
			PublishReadinessPackageStatus::Ready
		}
		package_publish::PackagePublishStatus::SkippedExisting => {
			PublishReadinessPackageStatus::AlreadyPublished
		}
		package_publish::PackagePublishStatus::SkippedExternal => {
			PublishReadinessPackageStatus::Unsupported
		}
		package_publish::PackagePublishStatus::Blocked
		| package_publish::PackagePublishStatus::Failed => PublishReadinessPackageStatus::Blocked,
	}
}

fn publish_plan_ready_package_ids(report: &PublishReadinessReport) -> BTreeSet<String> {
	let mut package_readiness = BTreeMap::<String, bool>::new();

	for package in &report.packages {
		let is_ready = matches!(
			package.status,
			PublishReadinessPackageStatus::Ready | PublishReadinessPackageStatus::AlreadyPublished
		);
		package_readiness
			.entry(package.package.clone())
			.and_modify(|ready| *ready &= is_ready)
			.or_insert(is_ready);
	}

	package_readiness
		.into_iter()
		.filter_map(|(package, ready)| ready.then_some(package))
		.collect()
}

fn write_report_artifact(output: &Path, report: &PublishReadinessReport) -> MonochangeResult<()> {
	output
		.parent()
		.filter(|parent| !parent.as_os_str().is_empty())
		.map(create_report_artifact_directory)
		.transpose()?;
	let body = serde_json::to_string_pretty(report).map_err(publish_readiness_json_error)?;
	fs::write(output, format!("{body}\n")).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to write publish readiness output {}: {error}",
			output.display()
		))
	})
}

fn read_report_artifact(input: &Path) -> MonochangeResult<PublishReadinessReport> {
	let body = fs::read_to_string(input).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to read publish readiness artifact {}: {error}",
			input.display()
		))
	})?;
	serde_json::from_str(&body).map_err(publish_readiness_json_error)
}

fn validate_publish_readiness_plan_artifact(
	artifact: &PublishReadinessReport,
	current: &PublishReadinessReport,
) -> MonochangeResult<()> {
	validate_readiness_artifact_header(artifact)?;
	validate_readiness_release_commit(artifact, current)?;
	validate_readiness_input_fingerprint(artifact, current)?;
	validate_readiness_package_subset(artifact, current)
}

fn validate_readiness_artifact_header(report: &PublishReadinessReport) -> MonochangeResult<()> {
	if report.kind != PUBLISH_READINESS_KIND {
		return Err(MonochangeError::Config(format!(
			"publish readiness artifact has kind `{}`, expected `{PUBLISH_READINESS_KIND}`",
			report.kind
		)));
	}

	if report.schema_version != PUBLISH_READINESS_SCHEMA_VERSION {
		return Err(MonochangeError::Config(format!(
			"publish readiness artifact schema version {} is not supported; expected {PUBLISH_READINESS_SCHEMA_VERSION}",
			report.schema_version
		)));
	}

	Ok(())
}

fn validate_readiness_release_commit(
	artifact: &PublishReadinessReport,
	current: &PublishReadinessReport,
) -> MonochangeResult<()> {
	if artifact.record_commit == current.record_commit {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"publish readiness artifact was generated for release record {}, but `monochange publish packages` selected {}; rerun `monochange publish readiness --from HEAD --output <PATH>`",
		artifact.record_commit, current.record_commit
	)))
}

fn validate_readiness_package_subset(
	artifact: &PublishReadinessReport,
	current: &PublishReadinessReport,
) -> MonochangeResult<()> {
	let artifact_packages = package_identities(&artifact.packages)?;
	let current_packages = package_identities(&current.packages)?;

	if artifact.package_set_fingerprint != package_set_fingerprint(&artifact.packages) {
		return Err(MonochangeError::Config(
			"publish readiness artifact package fingerprint does not match its package list"
				.to_string(),
		));
	}

	let missing = current_packages
		.difference(&artifact_packages)
		.map(render_package_identity)
		.collect::<Vec<_>>();

	if missing.is_empty() {
		return Ok(());
	}

	Err(MonochangeError::Config(format!(
		"publish readiness artifact does not cover selected packages: {}",
		render_package_identity_list(&missing)
	)))
}

fn package_identities(
	packages: &[PublishReadinessPackage],
) -> MonochangeResult<BTreeSet<PackageIdentity<'_>>> {
	let mut identities = BTreeSet::new();

	for package in packages {
		let identity = package_identity(package);

		if !identities.insert(identity) {
			return Err(MonochangeError::Config(format!(
				"publish readiness artifact contains duplicate package entry {}",
				render_package_identity(&identity)
			)));
		}
	}

	Ok(identities)
}

fn package_set_fingerprint(packages: &[PublishReadinessPackage]) -> String {
	let mut identities = BTreeSet::new();

	// Collecting would compile a merge sort just for this set.
	for package in packages {
		identities.insert(package_identity(package));
	}

	let mut fingerprint = String::new();

	for identity in identities {
		if !fingerprint.is_empty() {
			fingerprint.push('\n');
		}

		write_package_identity(&mut fingerprint, &identity);
	}

	fingerprint
}

fn package_identity(package: &PublishReadinessPackage) -> PackageIdentity<'_> {
	PackageIdentity {
		package: package.package.as_str(),
		ecosystem: package.ecosystem,
		registry: package.registry.as_str(),
		version: package.version.as_str(),
	}
}

fn render_package_identity(identity: &PackageIdentity<'_>) -> String {
	let mut rendered = String::new();
	write_package_identity(&mut rendered, identity);
	rendered
}

fn write_package_identity(output: &mut String, identity: &PackageIdentity<'_>) {
	let _ = write!(
		output,
		"{} {:?} {} {}",
		identity.package, identity.ecosystem, identity.registry, identity.version
	);
}

fn render_package_identity_list(identities: &[String]) -> String {
	if identities.is_empty() {
		return "none".to_string();
	}

	let mut rendered = String::new();

	for identity in identities {
		if !rendered.is_empty() {
			rendered.push_str(", ");
		}

		rendered.push_str(identity);
	}

	rendered
}

fn publish_readiness_json_error(error: impl std::fmt::Display) -> MonochangeError {
	MonochangeError::Config(format!("publish readiness JSON: {error}"))
}

fn create_report_artifact_directory(parent: &Path) -> MonochangeResult<()> {
	fs::create_dir_all(parent).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create publish readiness output directory {}: {error}",
			parent.display()
		))
	})
}

fn render_report(
	report: &PublishReadinessReport,
	format: OutputFormat,
) -> MonochangeResult<String> {
	match format {
		OutputFormat::Json | OutputFormat::JsonMin => {
			format
				.render_json_value(report, "publish readiness report")
				.map(|mut body| {
					body.push('\n');
					body
				})
				.map_err(publish_readiness_json_error)
		}
		OutputFormat::Markdown => Ok(render_markdown_report(report)),
		OutputFormat::Text => Ok(render_text_report(report)),
	}
}
fn render_text_report(report: &PublishReadinessReport) -> String {
	let mut text = TextReport::new(TextTheme::for_stdout());
	text.fields(&[
		("Ref", report.from.clone()),
		(
			"Record commit",
			crate::short_commit_sha(&report.record_commit),
		),
	]);

	if !report.publish_order.is_empty() {
		text.section("Publish order", None);
		text.indented(&report.publish_order.join(" → "), Tone::Plain);
	}

	let trusted = report
		.packages
		.iter()
		.filter_map(|package| {
			package
				.trusted_publishing
				.as_ref()
				.map(|trust| (package, trust))
		})
		.collect::<Vec<_>>();

	if !trusted.is_empty() {
		text.section("Trusted publishing", Some(trusted.len()));
		let rows = trusted
			.iter()
			.map(|(package, trust)| {
				vec![
					TableCell::new(&package.package, Tone::Heading),
					TableCell::new(
						trust_readiness_status_label(trust.status).replace('_', " "),
						Tone::Muted,
					),
					TableCell::plain(&trust.message),
				]
			})
			.collect::<Vec<_>>();
		text.table(&rows);
	}

	if report.packages.is_empty() {
		text.paragraph("No packages are selected for publishing.", Tone::Muted);
	} else {
		text.section("Packages", Some(report.packages.len()));
		let rows = report
			.packages
			.iter()
			.map(|package| {
				let (label, tone) = readiness_package_status_display(package.status);
				vec![
					TableCell::new(&package.package, Tone::Heading),
					TableCell::new(&package.version, Tone::Value),
					TableCell::new(&package.registry, Tone::Muted),
					TableCell::new(label, tone),
					TableCell::plain(&package.message),
				]
			})
			.collect::<Vec<_>>();
		text.table(&rows);
	}

	if !report.order_findings.is_empty() {
		text.section("Order findings", Some(report.order_findings.len()));
		text.list(
			report.order_findings.iter().map(|finding| {
				let symbol = if finding.blocking { "✖" } else { "•" };
				format!("{symbol} {}", finding.message)
			}),
			usize::MAX,
		);
	}

	let blocked = report
		.packages
		.iter()
		.filter(|package| package.status == PublishReadinessPackageStatus::Blocked)
		.count();
	let packages = plural(report.packages.len(), "package", "packages");

	match report.status {
		PublishReadinessGlobalStatus::Ready => {
			text.summary(Outcome::Success, "Ready to publish", &[packages]);
		}
		PublishReadinessGlobalStatus::Blocked => {
			text.summary(
				Outcome::Failure,
				"Publishing is blocked",
				&[format!("{blocked} of {packages} blocked")],
			);
		}
	}

	text.render()
}

fn readiness_package_status_display(status: PublishReadinessPackageStatus) -> (&'static str, Tone) {
	match status {
		PublishReadinessPackageStatus::Ready => ("ready", Tone::Success),
		PublishReadinessPackageStatus::AlreadyPublished => ("already published", Tone::Muted),
		PublishReadinessPackageStatus::Unsupported => ("unsupported", Tone::Warning),
		PublishReadinessPackageStatus::Blocked => ("blocked", Tone::Error),
	}
}

fn render_markdown_report(report: &PublishReadinessReport) -> String {
	let mut output = String::new();
	let _ = writeln!(output, "## Publish readiness");
	output.push('\n');
	let _ = writeln!(
		output,
		"- Status: `{}`",
		readiness_global_status_label(report.status)
	);
	let _ = writeln!(output, "- Release ref: `{}`", report.from);
	let _ = writeln!(output, "- Release record: `{}`", report.record_commit);
	output.push('\n');

	if report.packages.is_empty() {
		output.push_str("No packages selected for publishing.\n");
	} else {
		output
			.push_str("| Package | Version | Registry | Status | Trusted publishing | Message |\n");
		output.push_str("| --- | --- | --- | --- | --- | --- |\n");

		for package in &report.packages {
			let trust_label = package.trusted_publishing.as_ref().map_or_else(
				|| "`-`".to_string(),
				|trust| format!("`{}`", trust_readiness_status_label(trust.status)),
			);
			let _ = writeln!(
				output,
				"| `{}` | `{}` | `{}` | `{}` | {} | {} |",
				package.package,
				package.version,
				package.registry,
				readiness_package_status_label(package.status),
				trust_label,
				package.message.replace('|', "\\|")
			);
		}
	}

	if !report.publish_order.is_empty() {
		output.push('\n');
		let _ = writeln!(
			output,
			"- Publish order: `{}`",
			report.publish_order.join(", ")
		);
	}

	for finding in &report.order_findings {
		let _ = writeln!(
			output,
			"- Order finding ({}): {}",
			if finding.blocking { "blocking" } else { "note" },
			finding.message
		);
	}

	output
}

fn readiness_global_status_label(status: PublishReadinessGlobalStatus) -> &'static str {
	match status {
		PublishReadinessGlobalStatus::Ready => "ready",
		PublishReadinessGlobalStatus::Blocked => "blocked",
	}
}

fn readiness_package_status_label(status: PublishReadinessPackageStatus) -> &'static str {
	match status {
		PublishReadinessPackageStatus::Ready => "ready",
		PublishReadinessPackageStatus::AlreadyPublished => "already_published",
		PublishReadinessPackageStatus::Unsupported => "unsupported",
		PublishReadinessPackageStatus::Blocked => "blocked",
	}
}

fn trust_readiness_status_label(status: TrustedPublishingReadinessStatus) -> &'static str {
	match status {
		TrustedPublishingReadinessStatus::Disabled => "disabled",
		TrustedPublishingReadinessStatus::ManualVerificationRequired => {
			"manual_verification_required"
		}
		TrustedPublishingReadinessStatus::Verified => "verified",
		TrustedPublishingReadinessStatus::Blocked => "blocked",
	}
}

fn publish_readiness_schema_version() -> u64 {
	PUBLISH_READINESS_SCHEMA_VERSION
}

fn default_publish_readiness_kind() -> String {
	PUBLISH_READINESS_KIND.to_string()
}

fn default_publish_readiness_input_fingerprint() -> String {
	String::new()
}

#[cfg(test)]
#[path = "__tests__/publish_readiness_tests.rs"]
mod tests;
