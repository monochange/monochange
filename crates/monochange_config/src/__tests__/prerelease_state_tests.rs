use std::path::PathBuf;

use monochange_core::PackageDefinition;
use monochange_test_helpers::copy_directory;
use monochange_test_helpers::fs::fixture_path_from;
use tempfile::TempDir;

use super::*;
use crate::load_workspace_configuration_with_cohorts;
use crate::validate_workspace;

fn workspace(overlays: &[&str]) -> (TempDir, LoadedWorkspaceConfiguration) {
	let tempdir = TempDir::new().unwrap();
	let fixture = |name: &str| {
		fixture_path_from(
			env!("CARGO_MANIFEST_DIR"),
			&format!("cohorts-prerelease/{name}"),
		)
	};
	copy_directory(&fixture("workspace"), tempdir.path());

	for overlay in overlays {
		copy_directory(&fixture(&format!("overlays/{overlay}")), tempdir.path());
	}

	let loaded = load_workspace_configuration_with_cohorts(tempdir.path()).unwrap();
	(tempdir, loaded)
}

fn check(overlays: &[&str], selected: Option<&str>) -> Result<(), String> {
	let (tempdir, loaded) = workspace(overlays);
	let selector = selected.map(|id| CohortSelector::parse(id).unwrap());

	validate_prerelease_state_ownership(tempdir.path(), &loaded, selector.as_ref())
		.map_err(|error| error.to_string())
}

#[test]
fn prerelease_state_in_the_owning_file_passes_for_every_cohort() {
	for selected in [None, Some("default"), Some("backend"), Some("sdk")] {
		assert_eq!(check(&[], selected), Ok(()));
		assert_eq!(check(&["migrated-state"], selected), Ok(()));
	}
}

#[test]
fn prerelease_state_problems_are_limited_to_the_selected_cohort() {
	let backend = check(&["shared-state"], Some("backend")).unwrap_err();
	assert!(backend.contains("package `api`"));
	assert!(backend.contains("`.monochange/prerelease-state/backend.json`"));
	assert!(!backend.contains("sdk"));

	let sdk = check(&["shared-state"], Some("sdk")).unwrap_err();
	assert!(sdk.contains("group `sdk`"));
	assert!(sdk.contains("package `js`"));
	assert!(!sdk.contains("package `api`"));

	// The default cohort owns the file, so it must not plan over foreign entries.
	let default = check(&["shared-state"], Some("default")).unwrap_err();
	assert!(default.contains("package `api`") && default.contains("group `sdk`"));
	assert!(!default.contains("package `docs`"));

	assert_eq!(check(&["shared-state"], Some("web")), Ok(()));
	assert_eq!(check(&["shared-state"], None), Err(default));
}

#[test]
fn prerelease_state_of_undeclared_cohorts_is_reported() {
	let renamed = check(&["renamed-cohort-state"], Some("backend")).unwrap_err();
	assert!(renamed.contains("prerelease-state/platform.json"));
	assert_eq!(check(&["renamed-cohort-state"], Some("sdk")), Ok(()));

	assert_eq!(check(&["orphaned-state"], Some("backend")), Ok(()));
	let orphaned = check(&["orphaned-state"], None).unwrap_err();
	assert!(orphaned.contains("belongs to no declared cohort"));
	assert!(orphaned.contains("prerelease-state/retired.json"));
	assert!(!orphaned.contains("move the entries"));

	let both = check(&["orphaned-state", "renamed-cohort-state"], None).unwrap_err();
	assert!(both.contains("records package `api`") && both.contains("retired.json"));

	// Without cohorts the default file owns everything.
	let removed = check(&["migrated-state", "no-cohorts"], Some("default")).unwrap_err();
	assert!(removed.contains("move it to `.monochange/prerelease-state.json`"));
	assert_eq!(check(&["shared-state", "no-cohorts"], None), Ok(()));
}

#[test]
fn prerelease_state_named_after_the_default_cohort_is_not_the_default_file() {
	let (tempdir, loaded) = workspace(&["migrated-state"]);
	let directory = tempdir.path().join(COHORT_PRERELEASE_STATE_DIR);
	fs::rename(
		tempdir.path().join(PRERELEASE_STATE_PATH),
		directory.join("default.json"),
	)
	.unwrap();

	let error = validate_prerelease_state_ownership(
		tempdir.path(),
		&loaded,
		Some(&CohortSelector::Default),
	)
	.unwrap_err()
	.to_string();
	assert!(error.contains("`.monochange/prerelease-state/default.json` records package `docs`"));
	assert!(error.contains("move it to `.monochange/prerelease-state.json`"));
}

#[test]
fn prerelease_state_that_cannot_be_read_blocks_every_cohort() {
	for selected in [None, Some("backend"), Some("sdk")] {
		let malformed = check(&["malformed-backend-state"], selected).unwrap_err();
		assert!(malformed.contains("failed to parse"));
		assert!(malformed.contains("restore the file from git history"));

		let unsupported = check(&["unsupported-backend-state"], selected).unwrap_err();
		assert!(unsupported.contains("unsupported schema_version 99"));
	}

	// A directory with a state file name, and a file in place of the directory.
	let (tempdir, loaded) = workspace(&[]);
	let directory = tempdir.path().join(COHORT_PRERELEASE_STATE_DIR);
	fs::create_dir_all(directory.join("backend.json")).unwrap();
	let error = validate_prerelease_state_ownership(tempdir.path(), &loaded, None).unwrap_err();
	assert!(matches!(error, MonochangeError::Io(_)), "{error}");

	fs::remove_dir_all(&directory).unwrap();
	fs::write(&directory, "").unwrap();
	let error = validate_prerelease_state_ownership(tempdir.path(), &loaded, None).unwrap_err();
	assert!(matches!(error, MonochangeError::Io(_)), "{error}");
}

#[test]
fn prerelease_state_directory_ignores_files_that_are_not_json() {
	let (tempdir, loaded) = workspace(&["migrated-state"]);
	let directory = tempdir.path().join(COHORT_PRERELEASE_STATE_DIR);
	fs::write(directory.join("README.md"), "# Notes\n").unwrap();

	validate_prerelease_state_ownership(tempdir.path(), &loaded, None).unwrap();
	let listed = cohort_state_files(tempdir.path())
		.unwrap()
		.into_iter()
		.map(|file| file.cohort)
		.collect::<Vec<_>>();
	assert_eq!(listed, ["backend", "sdk"]);
}

#[test]
fn prerelease_state_validation_covers_leftover_cohort_files() {
	let (tempdir, _) = workspace(&["migrated-state", "all-stable"]);
	fs::remove_file(tempdir.path().join(PRERELEASE_STATE_PATH)).unwrap();
	let error = validate_workspace(tempdir.path()).unwrap_err().to_string();
	assert!(error.contains("prerelease mode is disabled"));
	assert!(error.contains("stable release of cohort `backend`"));

	fs::remove_dir_all(tempdir.path().join(COHORT_PRERELEASE_STATE_DIR)).unwrap();
	validate_workspace(tempdir.path()).unwrap();
}

#[test]
fn prerelease_state_record_ids_resolve_to_configured_packages() {
	let (_tempdir, loaded) = workspace(&[]);
	let mut configuration = loaded.configuration;
	let mut package = |id: &str, package_type| {
		let mut definition: PackageDefinition = configuration.packages[0].clone();
		definition.id = id.to_string();
		definition.path = PathBuf::from("tools/shared");
		definition.package_type = package_type;
		configuration.packages.push(definition);
	};
	package("shared-module", PackageType::Go);
	package("shared-action", PackageType::GitHubActions);

	let resolve = |record_id| configured_package_id(&configuration, record_id);
	assert_eq!(resolve("cargo:crates/api/Cargo.toml"), Some("api"));
	assert_eq!(resolve("go:tools/shared/go.mod"), Some("shared-module"));
	assert_eq!(resolve("go:tools/shared/action.yml"), Some("shared-action"));
	assert_eq!(resolve("npm:crates/api/package.json"), None);
	assert_eq!(resolve("cargo:crates/gone/Cargo.toml"), None);
	assert_eq!(resolve("not-a-record-id"), None);
}
