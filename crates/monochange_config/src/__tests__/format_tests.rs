use super::*;

const UNSORTED_CONFIGURATION: &str = r#"#:schema ./schema.json

# =============================================================================
# project configuration
# =============================================================================

[cli.release]
help_text = "Release packages"

[group.zeta]
packages = ["zeta-tool", "alpha-tool"]

# The package comment moves with its table.
[package.zeta]
path = "packages/zeta"

[defaults]
parent_bump = "patch"

[package.alpha]
path = "packages/alpha"

[group.alpha]
packages = [
	"delta-tool",
	"charlie-tool",
]

[changelog]
templates = ["- {{ summary }}"]

[version_scheme.calver]
template = "{{ year }}.{{ month }}"
"#;

#[test]
fn formatting_is_idempotent() {
	let once = format_workspace_configuration(UNSORTED_CONFIGURATION).unwrap();
	let twice = format_workspace_configuration(&once).unwrap();

	assert_eq!(once, twice);
}

#[test]
fn formats_deployments_and_nested_package_tables() {
	let source = r#"
[[deployments]]
name = "docs"
trigger = "release_published"

[defaults]
parent_bump = "patch"

[package.web]
path = "packages/web"

[package.web.publish]
enabled = false

[[package.web.deployments]]
name = "nested"

[[deployments]]
name = "app"
trigger = "workflow"
"#;

	insta::assert_snapshot!(format_workspace_configuration(source).unwrap());
}

#[test]
fn keeps_child_comments_when_the_first_table_changes() {
	let source = r#"
[defaults]
parent_bump = "patch"

# Packages

# Zeta comment.
[package.zeta]
path = "packages/zeta"

# Alpha comment.
[package.alpha]
path = "packages/alpha"
"#;

	insta::assert_snapshot!(format_workspace_configuration(source).unwrap());
}

#[test]
fn formats_repository_monochange_toml_without_drift_and_handles_arrays_and_inline_tables() {
	let workspace_toml = std::fs::read_to_string(
		std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../monochange.toml"),
	)
	.unwrap_or_else(|error| panic!("read repository monochange.toml: {error}"));
	let formatted = format_workspace_configuration(&workspace_toml)
		.unwrap_or_else(|error| panic!("format repository monochange.toml: {error}"));
	similar_asserts::assert_eq!(formatted, workspace_toml);

	let wide_and_inline = r#"[defaults]
parent_bump="patch"
short = [ "a" , "b" ]
wide = ["alpha-package-name", "beta-package-name", "gamma-package-name", "delta-package-name", "epsilon-package-name"]
meta = {a="1",b="2"}
"#;
	let rendered = format_workspace_configuration(wide_and_inline)
		.unwrap_or_else(|error| panic!("format wide_and_inline: {error}"));
	assert!(rendered.contains("parent_bump = \"patch\"\n"));
	assert!(rendered.contains("short = [\"a\", \"b\"]\n"));
	assert!(rendered.contains("wide = [\n\t\"alpha-package-name\",\n"));
	assert!(rendered.contains("meta = { a = \"1\", b = \"2\" }\n"));
	assert_eq!(
		format_workspace_configuration(&rendered)
			.unwrap_or_else(|error| panic!("reformat wide_and_inline: {error}")),
		rendered
	);
}

#[test]
fn orders_cohorts_after_groups_sorts_members_and_drops_deployments_from_root_order() {
	assert!(!ROOT_SECTION_ORDER.contains(&"deployments"));
	assert!(ROOT_SECTION_ORDER.contains(&"cohort"));

	let source = r#"
[lints]
use = ["changesets/recommended"]

[cohort.sdk]
members = ["zeta", "alpha"]
latest = false

[cohort.backend]
members = ["worker", "api"]

[cohort.backend.pull_requests]
strategy = "rolling"

[group.core]
packages = ["b", "a"]

[package.api]
path = "crates/api"
"#;

	let formatted = format_workspace_configuration(source)
		.unwrap_or_else(|error| panic!("format cohort configuration: {error}"));
	let group_pos = formatted.find("[group.core]").expect("group section");
	let backend_pos = formatted.find("[cohort.backend]").expect("backend cohort");
	let sdk_pos = formatted.find("[cohort.sdk]").expect("sdk cohort");
	let lints_pos = formatted.find("[lints]").expect("lints section");

	assert!(group_pos < backend_pos);
	assert!(backend_pos < sdk_pos);
	assert!(sdk_pos < lints_pos);
	assert!(formatted.contains("members = [\"api\", \"worker\"]"));
	assert!(formatted.contains("members = [\"alpha\", \"zeta\"]"));
	assert_eq!(
		format_workspace_configuration(&formatted)
			.unwrap_or_else(|error| panic!("reformat cohort configuration: {error}")),
		formatted
	);
}
