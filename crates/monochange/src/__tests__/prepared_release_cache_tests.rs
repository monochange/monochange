#![allow(clippy::disallowed_methods)]
use std::process::Command;

use monochange_config::load_workspace_configuration;
use monochange_test_helpers::fs::setup_scenario_workspace_from;
use tempfile::TempDir;

use super::*;

fn first_hash_for_path(path: &Path, hashes: Vec<String>) -> MonochangeResult<String> {
	hashes.into_iter().next().ok_or_else(|| {
		MonochangeError::Config(format!(
			"failed to hash {}: git returned no hash",
			path.display()
		))
	})
}

async fn hash_file_at_path(root: &Path, path: &Path) -> MonochangeResult<String> {
	let relative_path = root_relative(root, path);
	let relative = relative_path.to_string_lossy().into_owned();
	let hashes = hash_files_at_paths(root, &[relative]).await?;
	first_hash_for_path(path, hashes)
}

fn setup_prepared_release_repo() -> TempDir {
	let tempdir = setup_scenario_workspace_from(
		env!("CARGO_MANIFEST_DIR"),
		"prepared-release/source-github-follow-up",
	);
	let root = tempdir.path();
	git(root, &["init", "-b", "main"]);
	git(root, &["config", "user.name", "monochange tests"]);
	git(root, &["config", "user.email", "monochange@example.com"]);
	git(root, &["config", "commit.gpgsign", "false"]);
	git(root, &["add", "."]);
	git(
		root,
		&["-c", "commit.gpgsign=false", "commit", "-m", "initial"],
	);

	tempdir
}

fn git(root: &Path, args: &[&str]) {
	let mut command = Command::new("git");
	command.current_dir(root).args(args);
	for variable in [
		"GIT_DIR",
		"GIT_WORK_TREE",
		"GIT_COMMON_DIR",
		"GIT_INDEX_FILE",
		"GIT_OBJECT_DIRECTORY",
		"GIT_ALTERNATE_OBJECT_DIRECTORIES",
	] {
		command.env_remove(variable);
	}
	let output = command
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed: {}{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
}

fn explicit_artifact_path(root: &Path) -> PathBuf {
	root.join(".monochange/local/unit-prepared-release.json")
}

#[test]
fn prepared_release_artifact_write_error_reports_io_and_serialization_context() {
	let path = Path::new("cache.json");
	let io_error = serde_json::Error::io(std::io::Error::other("disk full"));
	let message = prepared_release_artifact_write_error(path, &io_error).to_string();
	assert!(message.contains("failed to write prepared release artifact cache.json"));

	let serialization_error =
		serde_json::from_str::<serde_json::Value>("{invalid json").unwrap_err();
	let message = prepared_release_artifact_write_error(path, &serialization_error).to_string();
	assert!(message.contains("failed to serialize prepared release artifact"));
}

#[tokio::test(flavor = "multi_thread")]
async fn load_prepared_release_execution_returns_cached_release_with_message_and_timings() {
	let tempdir = setup_prepared_release_repo();
	let root = tempdir.path();
	let artifact_path = explicit_artifact_path(root);
	let configuration = load_workspace_configuration(root)
		.unwrap_or_else(|error| panic!("load workspace configuration: {error}"));
	let prepared = Box::pin(
		crate::workspace_ops::prepare_release_execution_with_file_diffs(root, false, true, false),
	)
	.await
	.unwrap_or_else(|error| panic!("prepare release execution: {error}"));
	save_prepared_release_execution_for_cohort(
		root,
		&configuration,
		&prepared.prepared_release,
		&prepared.handoff_changesets,
		None,
		&prepared.file_diffs,
		Some(&artifact_path),
		&CohortSelector::Default,
		"release",
		None,
	)
	.await
	.unwrap_or_else(|error| panic!("save prepared release artifact: {error}"));

	let loaded = load_prepared_release_execution_for_cohort(
		root,
		&configuration,
		Some(&artifact_path),
		&CohortSelector::Default,
		false,
		true,
	)
	.await
	.unwrap_or_else(|error| panic!("load prepared release execution: {error}"))
	.unwrap_or_else(|| panic!("expected cached prepared release"));

	assert!(loaded.message.contains("reused prepared release artifact"));
	assert_eq!(loaded.originating_command.as_deref(), Some("release"));
	assert_eq!(loaded.execution.prepared_release, prepared.prepared_release);
	assert_eq!(loaded.execution.file_diffs, prepared.file_diffs);
	assert_eq!(loaded.execution.phase_timings.len(), 1);
	assert_eq!(
		loaded.execution.phase_timings[0].label,
		"load prepared release artifact"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn read_status_hash_and_ignore_helpers_report_non_git_cases() {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();

	let read_error = read_prepared_release_artifact(&root.join("missing.json"))
		.err()
		.unwrap_or_else(|| panic!("expected missing artifact error"));
	assert!(
		read_error
			.to_string()
			.contains("failed to read prepared release artifact")
	);

	let status_error = git_status_snapshot(root, None)
		.await
		.err()
		.unwrap_or_else(|| panic!("expected non-git status error"));
	assert!(
		status_error
			.to_string()
			.contains("failed to read git status")
	);

	let hash_error = hash_file_at_path(root, &root.join("missing.txt"))
		.await
		.err()
		.unwrap_or_else(|| panic!("expected hash-object failure"));
	assert!(hash_error.to_string().contains("failed to hash"));

	ensure_monochange_artifact_ignored(root, &root.join(".monochange/local/cache.json"))
		.await
		.unwrap_or_else(|error| panic!("non-git artifact ignore should succeed: {error}"));
}

#[test]
fn input_fingerprint_changes_when_overrides_toml_changes() {
	let tempdir = setup_prepared_release_repo();
	let root = tempdir.path();
	let configuration = load_workspace_configuration(root).expect("load config");
	let specs: Vec<(PackageType, PathBuf)> = configuration
		.packages
		.iter()
		.map(|package| (package.package_type, package.path.clone()))
		.collect();

	let before =
		prepared_release_input_fingerprint_for_specs(root, &specs, &CohortSelector::Default)
			.expect("fingerprint before");
	let overrides_path = monochange_config::overrides_config_path(root);
	fs::create_dir_all(overrides_path.parent().expect("parent")).expect("mkdir .monochange");
	fs::write(&overrides_path, "[package.core]\nprerelease = \"rc\"\n").expect("write overrides");
	let after_add =
		prepared_release_input_fingerprint_for_specs(root, &specs, &CohortSelector::Default)
			.expect("fingerprint after add");
	assert_ne!(before, after_add);

	fs::write(&overrides_path, "[package.core]\nprerelease = \"beta\"\n").expect("edit overrides");
	let after_edit =
		prepared_release_input_fingerprint_for_specs(root, &specs, &CohortSelector::Default)
			.expect("fingerprint after edit");
	assert_ne!(after_add, after_edit);
}

#[test]
fn prepared_release_cache_path_keys_named_cohorts_and_keeps_default_path() {
	let root = Path::new("/workspace");
	assert_eq!(
		prepared_release_cache_path(root, &CohortSelector::Default),
		root.join(".monochange/local/prepared-release-cache.json")
	);
	let backend = CohortSelector::named("backend").unwrap();
	assert_eq!(
		prepared_release_cache_path(root, &backend),
		root.join(".monochange/local/prepared-release-cache.backend.json")
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn maybe_load_prepared_release_execution_for_cohort_rejects_mismatched_cohort() {
	let tempdir = setup_prepared_release_repo();
	let root = tempdir.path();
	let configuration = load_workspace_configuration(root).expect("load config");
	let prepared = Box::pin(
		crate::workspace_ops::prepare_release_execution_with_file_diffs(root, true, false, false),
	)
	.await
	.expect("prepare release execution");
	let backend = CohortSelector::named("backend").unwrap();
	let sdk = CohortSelector::named("sdk").unwrap();
	let artifact_path = prepared_release_cache_path(root, &backend);
	save_prepared_release_execution_for_cohort(
		root,
		&configuration,
		&prepared.prepared_release,
		&prepared.handoff_changesets,
		None,
		&prepared.file_diffs,
		Some(&artifact_path),
		&backend,
		"prepare-release",
		None,
	)
	.await
	.expect("save backend cache");

	let err = maybe_load_prepared_release_execution_for_cohort(
		root,
		&configuration,
		Some(&artifact_path),
		&sdk,
		true,
		false,
	)
	.await
	.expect_err("explicit cross-cohort cache must fail");
	assert!(err.to_string().contains("cohort `backend`"));
	assert!(err.to_string().contains("cohort `sdk`"));
}

#[test]
fn input_fingerprint_tracks_only_the_selected_cohort_prerelease_state() {
	let tempdir = setup_prepared_release_repo();
	let root = tempdir.path();
	let backend = CohortSelector::named("backend").unwrap();
	let selectors = [
		CohortSelector::Default,
		backend.clone(),
		CohortSelector::named("sdk").unwrap(),
	];
	let fingerprints = || {
		selectors.each_ref().map(|cohort| {
			prepared_release_input_fingerprint_for_specs(root, &[], cohort).expect("fingerprint")
		})
	};
	let write_state = |cohort: &CohortSelector, contents: &str| {
		let path = prerelease_state_path(root, cohort);
		fs::create_dir_all(path.parent().expect("parent")).expect("create state directory");
		fs::write(path, contents).expect("write state");
	};

	let initial = fingerprints();
	write_state(&backend, "{\"counter\": 0}");
	let [default, named, other] = fingerprints();
	assert_eq!([&default, &other], [&initial[0], &initial[2]]);
	assert_ne!(named, initial[1]);

	write_state(&backend, "{\"counter\": 1}");
	assert_ne!(fingerprints()[1], named);

	write_state(&CohortSelector::Default, "{}");
	let changed = fingerprints();
	assert_ne!(changed[0], default);
	assert_eq!(changed[2], other);

	fs::remove_file(prerelease_state_path(root, &backend)).expect("delete state");
	assert_eq!(fingerprints()[1], initial[1]);
}
