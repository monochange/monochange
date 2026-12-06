//! Schema validation tests for `.monochange/overrides.toml` (`overrides.schema.json`
//! and its versioned contract copies).

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;

fn workspace_root() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../..")
		.canonicalize()
		.unwrap_or_else(|error| panic!("canonicalize workspace root: {error}"))
}

fn read_json(path: &Path) -> Value {
	let contents =
		fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
	serde_json::from_str(&contents)
		.unwrap_or_else(|error| panic!("parse json {}: {error}", path.display()))
}

fn assert_valid(validator: &jsonschema::Validator, value: &Value, label: &str) {
	let errors = validator
		.iter_errors(value)
		.map(|error| error.to_string())
		.collect::<Vec<_>>();
	assert!(
		errors.is_empty(),
		"expected `{label}` to validate against overrides schema, errors:\n{}",
		errors.join("\n")
	);
}

#[test]
fn overrides_schema_validates_all_committed_fixtures_and_versioned_copy() {
	let root = workspace_root();
	let version = monochange_schema::CURRENT_SCHEMA_VERSION_TEXT;
	let current_schema =
		read_json(&root.join("crates/monochange_schema/schemas/overrides.schema.json"));
	let docs_schema = read_json(&root.join("docs/src/schemas/overrides.schema.json"));
	let versioned_schema =
		read_json(&root.join(format!("docs/src/schemas/overrides.v{version}.schema.json")));

	assert_eq!(
		current_schema, docs_schema,
		"crate and docs overrides.schema.json must agree"
	);

	// Current and versioned copy must agree on everything except `$id`.
	let mut current_without_id = current_schema.clone();
	let mut versioned_without_id = versioned_schema.clone();
	current_without_id
		.as_object_mut()
		.unwrap_or_else(|| panic!("current schema object"))
		.remove("$id");
	versioned_without_id
		.as_object_mut()
		.unwrap_or_else(|| panic!("versioned schema object"))
		.remove("$id");
	assert_eq!(current_without_id, versioned_without_id);
	assert_eq!(
		versioned_schema.pointer("/$id").and_then(Value::as_str),
		Some(
			format!(
				"https://monochange.github.io/monochange/schemas/overrides.v{version}.schema.json"
			)
			.as_str()
		)
	);

	let current_validator = jsonschema::validator_for(&current_schema)
		.unwrap_or_else(|error| panic!("compile current overrides schema: {error}"));
	let versioned_validator = jsonschema::validator_for(&versioned_schema)
		.unwrap_or_else(|error| panic!("compile versioned overrides schema: {error}"));

	// Populated helper fixture from `monochange_schema::overrides`.
	let populated: Value =
		serde_json::from_str(&monochange_schema::overrides::populated_artifact_json())
			.unwrap_or_else(|error| panic!("parse populated overrides artifact: {error}"));
	assert_valid(
		&current_validator,
		&populated,
		"populated overrides artifact",
	);
	assert_valid(
		&versioned_validator,
		&populated,
		"populated overrides artifact (versioned)",
	);

	// All 10 generated artifact fixtures in both `current` and `<version>`.
	for bucket in ["current", version] {
		let dir = root
			.join("crates/monochange_schema/schemas/artifacts")
			.join(bucket)
			.join("overrides");
		let mut count = 0_usize;
		for index in 1..=10 {
			let fixture_path = dir.join(format!("{index:02}.json"));
			assert!(
				fixture_path.exists(),
				"missing overrides artifact fixture: {}",
				fixture_path.display()
			);
			let fixture = read_json(&fixture_path);
			assert_valid(
				&current_validator,
				&fixture,
				&fixture_path.display().to_string(),
			);
			assert_valid(
				&versioned_validator,
				&fixture,
				&fixture_path.display().to_string(),
			);
			count += 1;
		}
		assert_eq!(count, 10);
	}
}

#[test]
fn overrides_schema_accepts_valid_toml_shapes_and_rejects_unknown_fields() {
	let root = workspace_root();
	let schema = read_json(&root.join("crates/monochange_schema/schemas/overrides.schema.json"));
	let validator = jsonschema::validator_for(&schema)
		.unwrap_or_else(|error| panic!("compile overrides schema: {error}"));

	let valid_toml = r#"
[prerelease]
start_number = 1
branches = ["next", "prerelease/*"]

[group.sdk]
prerelease = "beta"

[package.core]
prerelease = false

[package.experimental.prerelease]
channel = "rc"
base = "current-stable"
keep_changesets = true
changelog = false
release_notes = true
publish_packages = true
write_manifests = false
"#;
	let parsed_valid: Value = toml::from_str(valid_toml)
		.unwrap_or_else(|error| panic!("parse valid overrides toml: {error}"));
	assert_valid(&validator, &parsed_valid, "valid overrides toml");

	let invalid_cases = [
		("unknown top-level key", "unknown_root = true\n"),
		(
			"unknown package field",
			"[package.core]\nversion = \"2.0.0\"\n",
		),
		(
			"unknown group field",
			"[group.sdk]\npackages = [\"core\"]\n",
		),
		(
			"unknown prerelease field",
			"[package.core.prerelease]\nchannel = \"rc\"\nnot_a_key = 1\n",
		),
	];

	for (label, raw_toml) in invalid_cases {
		let parsed: Value =
			toml::from_str(raw_toml).unwrap_or_else(|error| panic!("parse {label} toml: {error}"));
		assert!(
			!validator.is_valid(&parsed),
			"expected `{label}` to fail overrides.schema.json validation"
		);
	}
}
