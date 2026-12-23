use std::path::PathBuf;

use insta::assert_snapshot;
use monochange_core::DependencyKind;
use monochange_core::Ecosystem;
use monochange_core::PackageDependency;
use monochange_core::PackageRecord;
use monochange_core::PublishState;
use rstest::rstest;
use semver::Version;

use super::*;

fn parse_version(version: &str) -> Version {
	Version::parse(version).unwrap_or_else(|error| panic!("version: {error}"))
}

#[rstest]
// Cargo: a bare version is a caret range.
#[case::cargo_compatible(Ecosystem::Cargo, "1.0.0", "1.5.0", Fit::Accepts)]
#[case::cargo_major(Ecosystem::Cargo, "1.0.0", "2.0.0", Fit::Excludes)]
#[case::cargo_unstable_minor(Ecosystem::Cargo, "0.1.0", "0.2.0", Fit::Excludes)]
#[case::cargo_exact(Ecosystem::Cargo, "=1.0.0", "1.0.1", Fit::Excludes)]
#[case::cargo_wide(Ecosystem::Cargo, ">=1, <3", "2.0.0", Fit::Accepts)]
// npm: a bare version is exact, and alternatives widen a range.
#[case::npm_caret(Ecosystem::Npm, "^1.0.0", "1.5.0", Fit::Accepts)]
#[case::npm_caret_major(Ecosystem::Npm, "^1.0.0", "2.0.0", Fit::Excludes)]
#[case::npm_exact(Ecosystem::Npm, "1.0.0", "1.0.1", Fit::Excludes)]
#[case::npm_same_exact(Ecosystem::Npm, "1.0.1", "1.0.1", Fit::Accepts)]
#[case::npm_wildcard_minor(Ecosystem::Npm, "1.x", "1.5.0", Fit::Accepts)]
#[case::npm_wildcard_major(Ecosystem::Npm, "1.x", "2.0.0", Fit::Excludes)]
#[case::npm_alternative(Ecosystem::Npm, "^1.0.0 || ^2.0.0", "2.1.0", Fit::Accepts)]
#[case::npm_no_alternative(Ecosystem::Npm, "^1.0.0 || ^2.0.0", "3.0.0", Fit::Excludes)]
#[case::npm_spaced_bounds(Ecosystem::Npm, ">= 1.0.0 < 3.0.0", "2.0.0", Fit::Accepts)]
#[case::npm_outside_spaced_bounds(Ecosystem::Npm, ">= 1.0.0 < 2.0.0", "2.0.0", Fit::Excludes)]
#[case::npm_outside_bounds(Ecosystem::Npm, ">=1.0.0 <2.0.0", "2.0.0", Fit::Excludes)]
#[case::npm_any(Ecosystem::Npm, "*", "2.0.0", Fit::Accepts)]
#[case::npm_empty(Ecosystem::Npm, "", "2.0.0", Fit::Accepts)]
#[case::deno_caret(Ecosystem::Deno, "^1.0.0", "2.0.0", Fit::Excludes)]
#[case::dart_caret(Ecosystem::Dart, "^1.0.0", "2.0.0", Fit::Excludes)]
#[case::dart_bounds(Ecosystem::Dart, ">=1.0.0 <3.0.0", "2.0.0", Fit::Accepts)]
// Python: commas join specifiers.
#[case::python_minimum(Ecosystem::Python, ">=1.0.0", "2.0.0", Fit::Accepts)]
#[case::python_bounds(Ecosystem::Python, ">=1.0,<2", "2.0.0", Fit::Excludes)]
#[case::python_pinned(Ecosystem::Python, "==1.0.0", "1.0.1", Fit::Excludes)]
#[case::python_pinned_wildcard(Ecosystem::Python, "==1.*", "1.5.0", Fit::Accepts)]
#[case::python_compatible_patch(Ecosystem::Python, "~=1.4.2", "1.4.9", Fit::Accepts)]
#[case::python_compatible_patch_minor(Ecosystem::Python, "~=1.4.2", "1.5.0", Fit::Excludes)]
#[case::python_compatible_minor(Ecosystem::Python, "~=0.4", "0.9.0", Fit::Accepts)]
#[case::python_compatible_minor_major(Ecosystem::Python, "~=0.4", "1.0.0", Fit::Excludes)]
// Go: a requirement is a minimum within one major version.
#[case::go_newer(Ecosystem::Go, "v1.0.0", "1.5.0", Fit::Accepts)]
#[case::go_major(Ecosystem::Go, "v1.0.0", "2.0.0", Fit::Excludes)]
#[case::go_first_major(Ecosystem::Go, "v0.9.0", "1.0.0", Fit::Accepts)]
// These follow the package in the workspace.
#[case::workspace_any(Ecosystem::Npm, "workspace:*", "2.0.0", Fit::Accepts)]
#[case::workspace_caret(Ecosystem::Npm, "workspace:^", "2.0.0", Fit::Accepts)]
#[case::workspace_tilde(Ecosystem::Npm, "workspace:~", "2.0.0", Fit::Accepts)]
#[case::npm_link(Ecosystem::Npm, "link:../api", "2.0.0", Fit::Accepts)]
#[case::npm_portal(Ecosystem::Npm, "portal:../api", "2.0.0", Fit::Accepts)]
// A range can stand behind a protocol or a package name.
#[case::workspace_range(Ecosystem::Npm, "workspace:^1.0.0", "2.0.0", Fit::Excludes)]
#[case::workspace_wide_range(Ecosystem::Npm, "workspace:>=1 <3", "2.0.0", Fit::Accepts)]
#[case::npm_alias(Ecosystem::Npm, "npm:@acme/api@^1.0.0", "2.0.0", Fit::Excludes)]
#[case::npm_alias_of_another(Ecosystem::Npm, "npm:@fork/api@^1.0.0", "2.0.0", Fit::Accepts)]
#[case::deno_without_a_range(Ecosystem::Deno, "jsr:@acme/api", "2.0.0", Fit::Accepts)]
// Anything else is left for a person to judge.
#[case::bare_caret(Ecosystem::Npm, "^", "2.0.0", Fit::Unknown)]
#[case::npm_catalog(Ecosystem::Npm, "catalog:", "2.0.0", Fit::Unknown)]
#[case::python_url(
	Ecosystem::Python,
	"@ https://example.com/api.whl",
	"2.0.0",
	Fit::Unknown
)]
#[case::npm_tag(Ecosystem::Npm, "latest", "2.0.0", Fit::Unknown)]
#[case::npm_path(Ecosystem::Npm, "file:../api", "2.0.0", Fit::Accepts)]
#[case::npm_hyphen(Ecosystem::Npm, "1.0.0 - 1.9.0", "2.0.0", Fit::Unknown)]
#[case::npm_partly_readable(Ecosystem::Npm, "^1.0.0 || latest", "2.0.0", Fit::Unknown)]
#[case::npm_dangling_operator(Ecosystem::Npm, "^1.0.0 <", "2.0.0", Fit::Unknown)]
#[case::deno_specifier(Ecosystem::Deno, "jsr:@acme/api@^1.0.0", "2.0.0", Fit::Excludes)]
#[case::dart_path(Ecosystem::Dart, "path: ../api", "2.0.0", Fit::Unknown)]
#[case::dart_any(Ecosystem::Dart, "any", "2.0.0", Fit::Accepts)]
#[case::go_replacement(Ecosystem::Go, "main", "2.0.0", Fit::Unknown)]
fn specifiers_are_compared_with_the_new_version(
	#[case] ecosystem: Ecosystem,
	#[case] constraint: &str,
	#[case] version: &str,
	#[case] expected: Fit,
) {
	assert_eq!(
		Specifier::parse(constraint).fit(ecosystem, "@acme/api", &parse_version(version)),
		expected
	);
}

fn package(ecosystem: Ecosystem, name: &str, declared: &[(&str, &str)]) -> PackageRecord {
	let mut package = PackageRecord::new(
		ecosystem,
		name,
		PathBuf::from("manifest"),
		PathBuf::new(),
		Some(Version::new(1, 0, 0)),
		PublishState::Public,
	);
	package.declared_dependencies = declared
		.iter()
		.map(|(section, constraint)| {
			PackageDependency {
				name: "api".to_string(),
				kind: DependencyKind::Runtime,
				version_constraint: Some((*constraint).to_string()),
				optional: false,
				source_field: Some((*section).to_string()),
			}
		})
		.collect();
	package
}

/// Review the constraints on `api` 2.0.0 in `manifest`.
fn review(ecosystem: Ecosystem, manifest: &str, declared: &[(&str, &str)]) -> ConstraintReview {
	review_constraints(
		manifest,
		&package(ecosystem, "consumer", declared),
		&package(ecosystem, "api", &[]),
		&Version::new(2, 0, 0),
	)
	.unwrap_or_else(|error| panic!("review constraints: {error}"))
}

fn sorted(values: &BTreeSet<String>) -> Vec<&str> {
	values.iter().map(String::as_str).collect()
}

#[test]
fn cargo_constraints_change_one_occurrence_at_a_time() {
	let reviewed = review(
		Ecosystem::Cargo,
		r#"
[dependencies]
api = "1.0.0" # production
other = "1.0.0"
old-api = { package = "api", version = "^1", optional = true }

[build-dependencies.api]
version = "1.2"
path = "../api"

[dev-dependencies]
api = { version = ">=1.0.0, <4.0.0", path = "../api" }

[target.'cfg(unix)'.dependencies]
api = "=1.0.0"

[target.'cfg(windows)'.dev-dependencies]
api = { path = "../api" }
"#,
		&[],
	);

	assert_eq!(
		sorted(&reviewed.excluding),
		["1.0.0", "1.2", "=1.0.0", "^1"]
	);
	assert!(reviewed.unknown.is_empty());
	assert_snapshot!(reviewed.updated.unwrap_or_default());
}

#[test]
fn python_constraints_keep_extras_markers_and_accepting_ranges() {
	let reviewed = review(
		Ecosystem::Python,
		r#"
[project]
dependencies = [
	"API[http]>=1.0,<2 ; python_version < '3.13'", # production
	"api>=1.0",
	"api-client>=1.0,<2",
]

[project.optional-dependencies]
test = ["api~=1.4", "api (>=1.0)"]

[tool.poetry.dependencies]
api = [
	{ version = "^1.0", python = "<3.12" },
	{ version = ">=1.0,<4", python = ">=3.12" },
]

[tool.poetry.group.dev.dependencies]
api = "^1.5"
other = "^1.5"
"#,
		&[],
	);

	assert_eq!(
		sorted(&reviewed.excluding),
		[">=1.0,<2", "^1.0", "^1.5", "~=1.4"]
	);
	assert_eq!(sorted(&reviewed.unknown), ["(>=1.0)"]);
	assert_snapshot!(reviewed.updated.unwrap_or_default());
}

#[test]
fn json_constraints_change_one_section_and_keep_their_protocol() {
	let reviewed = review(
		Ecosystem::Npm,
		r#"{
  "dependencies": { "api": "^1.0.0" },
  "devDependencies": { "api": "workspace:^1.0.0" },
  "peerDependencies": { "api": ">=1.0.0 <4.0.0" },
  "optionalDependencies": { "api": "next" }
}
"#,
		&[
			("dependencies", "^1.0.0"),
			("devDependencies", "workspace:^1.0.0"),
			("peerDependencies", ">=1.0.0 <4.0.0"),
			("optionalDependencies", "next"),
		],
	);

	assert_eq!(sorted(&reviewed.excluding), ["^1.0.0", "workspace:^1.0.0"]);
	assert_eq!(sorted(&reviewed.unknown), ["next"]);
	assert_snapshot!(reviewed.updated.unwrap_or_default());
}

#[test]
fn deno_import_keeps_its_package_and_path() {
	let reviewed = review(
		Ecosystem::Deno,
		"{ \"imports\": { \"api\": \"npm:api@^1.0.0/client\" } }\n",
		&[("imports", "npm:api@^1.0.0/client")],
	);

	assert_eq!(
		reviewed.updated.as_deref(),
		Some("{ \"imports\": { \"api\": \"npm:api@^2.0.0/client\" } }\n")
	);
}

#[test]
fn dart_constraints_change_one_section_at_a_time() {
	let reviewed = review(
		Ecosystem::Dart,
		"name: consumer\ndependencies:\n  api: ^1.0.0\ndev_dependencies:\n  api: '>=1.0.0 <4.0.0'\n",
		&[
			("dependencies", "^1.0.0"),
			("dev_dependencies", ">=1.0.0 <4.0.0"),
		],
	);

	assert_eq!(
		reviewed.updated.as_deref(),
		Some(
			"name: consumer\ndependencies:\n  api: ^2.0.0\ndev_dependencies:\n  api: '>=1.0.0 <4.0.0'\n"
		)
	);
}

#[test]
fn go_major_version_is_reported_but_not_rewritten() {
	let reviewed = review(
		Ecosystem::Go,
		"module consumer\n\nrequire api v1.0.0\n",
		&[("require", "v1.0.0")],
	);

	assert_eq!(sorted(&reviewed.excluding), ["v1.0.0"]);
	assert_eq!(reviewed.updated, None);
}

#[test]
fn accepting_constraints_need_no_update() {
	for (ecosystem, manifest) in [
		(Ecosystem::Cargo, "[dependencies]\napi = \">=1\"\n"),
		(
			Ecosystem::Python,
			"[project]\ndependencies = [\"api>=1\", \"api\"]\n",
		),
	] {
		let reviewed = review(ecosystem, manifest, &[]);

		assert_eq!(reviewed.updated, None);
		assert!(reviewed.excluding.is_empty() && reviewed.unknown.is_empty());
	}
}

#[test]
fn shared_cargo_entries_change_only_when_they_exclude_the_version() {
	let manifest = "[workspace.dependencies]\napi = { version = \"1.0.0\", path = \"api\" }\nother = \"1.0.0\"\nwide = { package = \"api\", version = \">=1\" }\n";
	let update = |version: Version| {
		update_cargo_workspace_dependencies(manifest, "api", &version)
			.unwrap_or_else(|error| panic!("shared entries: {error}"))
	};

	assert_eq!(update(Version::new(1, 5, 0)), None);
	assert_eq!(
		update(Version::new(2, 0, 0)),
		Some(manifest.replacen("1.0.0", "2.0.0", 1))
	);
}

#[test]
fn malformed_manifest_is_an_error() {
	let error = review_constraints(
		"[dependencies",
		&package(Ecosystem::Cargo, "consumer", &[]),
		&package(Ecosystem::Cargo, "api", &[]),
		&Version::new(2, 0, 0),
	);

	assert!(matches!(error, Err(MonochangeError::Config(_))));
}

#[rstest]
#[case::caret(Some("workspace:^"), Some("^1.5.0"))]
#[case::tilde(Some("workspace:~"), Some("~1.5.0"))]
#[case::exact(Some("workspace:*"), Some("=1.5.0"))]
#[case::bare(Some("workspace:"), Some("=1.5.0"))]
#[case::explicit(Some("workspace:^1.2.0"), Some("^1.2.0"))]
#[case::range(Some(" ^1.2.0 "), Some("^1.2.0"))]
#[case::any(Some("any"), Some("*"))]
#[case::empty(Some(""), Some("*"))]
#[case::none(None, Some("*"))]
fn published_ranges_replace_the_workspace_protocol(
	#[case] constraint: Option<&str>,
	#[case] expected: Option<&str>,
) {
	let version = parse_version("1.5.0");

	assert_eq!(
		published_range(constraint, Some(&version)).as_deref(),
		expected
	);
}

#[test]
fn workspace_ranges_need_a_workspace_version() {
	for constraint in ["workspace:*", "workspace:^", "workspace:~"] {
		assert_eq!(published_range(Some(constraint), None), None);
	}
	assert_eq!(
		published_range(Some("workspace:^1.0.0"), None).as_deref(),
		Some("^1.0.0")
	);
}

#[rstest]
#[case::cargo_compatible(Ecosystem::Cargo, "1.2.0", &["1.0.0", "1.4.1"], Availability::Available)]
#[case::cargo_too_old(Ecosystem::Cargo, "1.5.0", &["1.0.0", "1.4.1"], Availability::Missing)]
#[case::cargo_next_major(Ecosystem::Cargo, "1.5.0", &["2.0.0"], Availability::Missing)]
#[case::npm_exact(Ecosystem::Npm, "=1.5.0", &["1.5.0"], Availability::Available)]
#[case::npm_exact_other(Ecosystem::Npm, "1.5.0", &["1.5.1"], Availability::Missing)]
#[case::npm_alternatives(Ecosystem::Npm, "^1.0.0 || ^3.0.0", &["2.0.0", "3.1.0"], Availability::Available)]
#[case::npm_prerelease_only(Ecosystem::Npm, "^1.5.0", &["1.5.0-rc.1"], Availability::Missing)]
#[case::npm_prerelease_range(Ecosystem::Npm, "^1.5.0-rc.1", &["1.5.0-rc.2"], Availability::Available)]
#[case::any(Ecosystem::Npm, "*", &["0.1.0"], Availability::Available)]
#[case::nothing_published(Ecosystem::Npm, "*", &[], Availability::Missing)]
#[case::python_short_version(Ecosystem::Python, ">=1.4", &["1.4"], Availability::Available)]
#[case::python_major_only(Ecosystem::Python, ">=1.4", &["2"], Availability::Available)]
#[case::python_same_prerelease(Ecosystem::Python, "==1.4.0rc1", &["1.4.0rc1"], Availability::Available)]
// `1.5.0.post1` satisfies the range, which semver cannot tell.
#[case::python_post_release(Ecosystem::Python, ">=1.5", &["1.4.0", "1.5.0.post1"], Availability::Unknown)]
#[case::npm_tag(Ecosystem::Npm, "latest", &["1.0.0"], Availability::Unknown)]
#[case::npm_catalog(Ecosystem::Npm, "catalog:", &["1.0.0"], Availability::Unknown)]
#[case::npm_file(Ecosystem::Npm, "file:../api", &["1.0.0"], Availability::Unknown)]
fn ranges_are_compared_with_every_published_version(
	#[case] ecosystem: Ecosystem,
	#[case] range: &str,
	#[case] published: &[&str],
	#[case] expected: Availability,
) {
	let published = published.iter().map(ToString::to_string).collect();

	assert_eq!(range_availability(ecosystem, range, &published), expected);
}
