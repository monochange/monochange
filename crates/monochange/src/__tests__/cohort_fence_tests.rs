#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;

use httpmock::Method::GET;
use httpmock::MockServer;
use insta::assert_snapshot;
use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_test_helpers::copy_directory;
use rstest::rstest;
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::workspace_ops::discover_release_workspace;

fn fixture(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests")
		.join(relative)
}

fn load(root: &Path) -> (LoadedWorkspaceConfiguration, Vec<PackageRecord>) {
	let loaded = load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load configuration: {error}"));
	let discovery = discover_release_workspace(root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover workspace: {error}"));

	(loaded, discovery.packages)
}

/// Registries that serve `version` of every package in the polyglot fixture.
fn registries(server: &MockServer, version: &'static str) {
	server.mock(|when, then| {
		when.method(GET).path_prefix("/npm/");
		then.status(200)
			.json_body(json!({ "versions": { version: {} } }));
	});
	server.mock(|when, then| {
		when.method(GET).path_prefix("/crates/");
		then.status(200)
			.body(json!({ "vers": version, "yanked": false }).to_string());
	});
	server.mock(|when, then| {
		when.method(GET).path_prefix("/pub/");
		then.status(200)
			.json_body(json!({ "versions": [{ "version": version }] }));
	});
	server.mock(|when, then| {
		when.method(GET).path_prefix("/pypi/");
		then.status(200)
			.json_body(json!({ "releases": { version: [{ "yanked": false }] } }));
	});
	server.mock(|when, then| {
		when.method(GET).path_prefix("/jsr/");
		then.status(200)
			.json_body(json!({ "versions": { version: {} } }));
	});
	server.mock(|when, then| {
		when.method(GET)
			.path_prefix("/go/")
			.path_suffix(format!("/@v/v{version}.info"));
		then.status(200).json_body(json!({}));
	});
}

fn endpoints(server: &MockServer) -> RegistryEndpoints {
	RegistryEndpoints {
		npm_registry: server.url("/npm"),
		crates_io_api: server.url("/unused"),
		crates_io_index: server.url("/crates"),
		pub_dev_api: server.url("/pub"),
		jsr_base: server.url("/jsr"),
		pypi_api: server.url("/pypi"),
		go_proxy: server.url("/go"),
		cocoapods_trunk_api: server.url("/unused"),
		maven_central: server.url("/unused"),
	}
}

async fn check(
	root: &Path,
	server: &MockServer,
	consumers: &[&str],
	check: CrossCohortDependencyCheck,
) -> Vec<PublishOrderFinding> {
	let (loaded, packages) = load(root);

	check_upstream_versions(
		&loaded,
		&packages,
		&consumers.iter().copied().collect(),
		check,
		|| Ok((monochange_publish::registry_client()?, endpoints(server))),
	)
	.await
	.unwrap_or_else(|error| panic!("check upstream versions: {error}"))
}

fn render(findings: &[PublishOrderFinding], server: &MockServer) -> String {
	findings
		.iter()
		.map(|finding| {
			format!(
				"{:?} blocking={} {}",
				finding.kind, finding.blocking, finding.message
			)
		})
		.collect::<Vec<_>>()
		.join("\n")
		.replace(&server.base_url(), "[registry]")
}

const POLYGLOT_CONSUMERS: &[&str] = &[
	"cargo-app",
	"dart-app",
	"deno-app",
	"go-app",
	"npm-app",
	"python-app",
	"python-poetry-app",
	"unknown",
];

#[rstest]
// The workspace versions are published: only what no registry can confirm stays.
#[case::published("1.2.0")]
// Within some ranges, but below the versions this workspace requires.
#[case::outdated("1.1.0")]
#[tokio::test(flavor = "multi_thread")]
async fn requirements_are_checked_on_the_registry_of_each_ecosystem(#[case] version: &'static str) {
	let server = MockServer::start();
	registries(&server, version);
	let findings = check(
		&fixture("cohorts-published-dependencies"),
		&server,
		POLYGLOT_CONSUMERS,
		CrossCohortDependencyCheck::Warn,
	)
	.await;

	assert_snapshot!(
		format!("polyglot_{}", version.replace('.', "_")),
		render(&findings, &server)
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_lookups_are_not_reported_as_missing_versions() {
	let server = MockServer::start();
	server.mock(|when, then| {
		when.method(GET);
		then.status(503);
	});
	let findings = check(
		&fixture("cohorts-published-dependencies"),
		&server,
		&["cargo-app", "go-app"],
		CrossCohortDependencyCheck::Block,
	)
	.await;

	assert_snapshot!(render(&findings, &server));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_package_is_looked_up_once() {
	let server = MockServer::start();
	let lookup = server.mock(|when, then| {
		when.method(GET).path("/crates/ca/rg/cargo-runtime");
		then.status(200).body(r#"{"vers":"1.2.0"}"#);
	});
	registries(&server, "1.2.0");
	check(
		&fixture("cohorts-published-dependencies"),
		&server,
		&["cargo-app"],
		CrossCohortDependencyCheck::Warn,
	)
	.await;

	// `cargo-app` requires it with two different ranges.
	assert_eq!(lookup.calls(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn packages_without_upstream_cohorts_need_no_registry() {
	let (loaded, packages) = load(&fixture("cohorts-published-dependencies"));
	let findings = check_upstream_versions(
		&loaded,
		&packages,
		&BTreeSet::from(["cargo-runtime", "npm-dev"]),
		CrossCohortDependencyCheck::Block,
		|| panic!("no lookup is needed"),
	)
	.await
	.unwrap();

	assert_eq!(findings, Vec::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn custom_registries_cannot_be_verified() {
	let server = MockServer::start();
	let root = TempDir::new().unwrap();
	copy_directory(
		&fixture("cohorts-dependency-readiness/workspace"),
		root.path(),
	);
	copy_directory(
		&fixture("cohorts-dependency-readiness/custom-registry"),
		root.path(),
	);
	let findings = check(
		root.path(),
		&server,
		&["cli", "icons", "web"],
		CrossCohortDependencyCheck::Block,
	)
	.await;

	assert_snapshot!(render(&findings, &server));
}

#[test]
fn dependency_check_input_accepts_only_its_choices() {
	use CrossCohortDependencyCheck::Block;
	use CrossCohortDependencyCheck::Warn;

	assert_eq!(CrossCohortDependencyCheck::parse(None).unwrap(), Warn);
	assert_eq!(
		CrossCohortDependencyCheck::parse(Some("warn")).unwrap(),
		Warn
	);
	assert_eq!(
		CrossCohortDependencyCheck::parse(Some("block")).unwrap(),
		Block
	);
	assert_snapshot!(
		CrossCohortDependencyCheck::parse(Some("error"))
			.unwrap_err()
			.to_string()
	);
}

/// Render the pending upstream cohorts of a release of `released`.
fn pending(root: &Path, cohort: &str, released: &[&str], own: &[&str]) -> String {
	let (loaded, packages) = load(root);
	let released = packages
		.iter()
		.filter(|package| released.contains(&package_config_id(package)))
		.map(|package| package.id.as_str())
		.collect::<BTreeSet<_>>();
	let cohort = CohortSelector::parse(cohort).unwrap();
	let own = own.iter().map(PathBuf::from).collect::<Vec<_>>();
	let upstreams =
		pending_upstream_cohorts(root, &loaded, &packages, &released, &cohort, &own).unwrap();

	upstreams
		.iter()
		.map(|(cohort, owners)| {
			let owners = owners.iter().map(String::as_str).collect::<Vec<_>>();
			format!("{cohort}: {}", owners.join(", "))
		})
		.collect::<Vec<_>>()
		.join("; ")
}

#[rstest]
// `web` needs `api` of the `core` group directly and `storage` through `cache`,
// which has no changes itself. Its development dependency does not count.
#[case::direct_and_transitive("sdk", &["web"], &[], "backend: core; default: storage")]
// `icons` shares a group with `web`, so both release together.
#[case::released_group("sdk", &["icons"], &[], "backend: core; default: storage")]
// Pending changesets that nothing here depends on.
#[case::unrelated("sdk", &["cli"], &[], "")]
// Its own changesets are not upstream, and `none` releases nothing.
#[case::own_and_none("default", &["storage"], &[], "")]
// `api` and `sdk` packages depend on each other in a cycle.
#[case::cycle("backend", &["api"], &[], "default: storage; sdk: ui")]
#[case::own_handoff("backend", &["api"], &[".changeset/ui-change.md"], "default: storage")]
fn pending_upstreams_follow_published_dependencies(
	#[case] cohort: &str,
	#[case] released: &[&str],
	#[case] own: &[&str],
	#[case] expected: &str,
) {
	assert_eq!(
		pending(&fixture("cohorts-pending-upstreams"), cohort, released, own),
		expected
	);
}
