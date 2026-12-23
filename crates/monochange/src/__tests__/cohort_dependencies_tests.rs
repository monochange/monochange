use std::path::PathBuf;

use insta::assert_snapshot;
use monochange_config::load_workspace_configuration_with_cohorts;
use rstest::rstest;

use super::*;
use crate::workspace_ops::discover_release_workspace;
use crate::workspace_ops::package_config_id;

fn fixture_root() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests/cohorts-published-dependencies")
}

#[test]
fn published_dependencies_cover_every_section_that_consumers_install() {
	let root = fixture_root();
	let loaded = load_workspace_configuration_with_cohorts(&root).unwrap();
	let packages = discover_release_workspace(&root, &loaded.configuration)
		.unwrap()
		.packages;
	let mut lines = Vec::new();

	for consumer in &packages {
		for dependency in published_dependencies(consumer, &packages).unwrap() {
			lines.push(format!(
				"{} -> {} {}",
				package_config_id(consumer),
				package_config_id(dependency.upstream),
				dependency.constraint.as_deref().unwrap_or("(no version)"),
			));
		}
	}

	lines.sort();
	assert_snapshot!(lines.join("\n"));
}

#[rstest]
#[case::plain("api", "^1.0.0", Ecosystem::Npm, "api", "^1.0.0")]
#[case::npm_alias("alias", "npm:@acme/api@^1.0.0", Ecosystem::Npm, "@acme/api", "^1.0.0")]
#[case::npm_alias_without_range("alias", "npm:@acme/api", Ecosystem::Npm, "@acme/api", "")]
#[case::npm_protocol_range("api", "npm:^1.0.0", Ecosystem::Npm, "api", "^1.0.0")]
#[case::jsr(
	"alias",
	"jsr:@acme/api@^1.0.0",
	Ecosystem::Deno,
	"@acme/api",
	"^1.0.0"
)]
#[case::jsr_module("alias", "jsr:/@acme/api@1/mod", Ecosystem::Deno, "@acme/api", "1")]
#[case::jsr_module_without_range("alias", "jsr:@acme/api/mod", Ecosystem::Deno, "@acme/api", "")]
#[case::unscoped_module_without_range("alias", "npm:api/mod", Ecosystem::Npm, "api", "")]
#[case::workspace("api", "workspace:~", Ecosystem::Npm, "api", "workspace:~")]
#[case::workspace_range("api", "workspace:^1.0.0", Ecosystem::Npm, "api", "workspace:^1.0.0")]
#[case::workspace_alias(
	"alias",
	"workspace:@acme/api@*",
	Ecosystem::Npm,
	"@acme/api",
	"workspace:*"
)]
#[case::workspace_path(
	"api",
	"workspace:packages/api",
	Ecosystem::Npm,
	"api",
	"workspace:packages/api"
)]
#[case::file("api", "file:../api", Ecosystem::Npm, "api", "file:../api")]
fn specifiers_resolve_to_the_package_they_install(
	#[case] key: &str,
	#[case] constraint: &str,
	#[case] ecosystem: Ecosystem,
	#[case] name: &str,
	#[case] expected: &str,
) {
	assert_eq!(
		requirement(Ecosystem::Npm, key, Some(constraint)),
		Requirement {
			ecosystem,
			name: name.to_string(),
			constraint: Some(expected.to_string()),
		}
	);
}

#[rstest]
#[case::cargo(Ecosystem::Cargo, "npm/app/package.json", "failed to parse")]
#[case::npm(Ecosystem::Npm, "cargo/app/Cargo.toml", "failed to parse")]
#[case::missing(Ecosystem::Npm, "npm/missing/package.json", "failed to read")]
fn unreadable_manifests_are_errors(
	#[case] ecosystem: Ecosystem,
	#[case] manifest: &str,
	#[case] expected: &str,
) {
	let root = fixture_root();
	let package = PackageRecord::new(
		ecosystem,
		"app",
		root.join(manifest),
		root,
		None,
		monochange_core::PublishState::Public,
	);
	let error = published_dependencies(&package, &[])
		.unwrap_err()
		.to_string();

	assert!(error.contains(expected), "{error}");
}
