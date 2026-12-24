#![allow(clippy::disallowed_methods)]

use monochange_test_helpers::copy_directory;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output_trimmed;
use rstest::rstest;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

use super::*;

/// The `release-cut/basic` workspace on `main`, with a frozen branch for `v1.1.0`
/// whose tip has `release_record`, and itself as `origin`.
struct CutRepository {
	directory: TempDir,
	loaded: LoadedWorkspaceConfiguration,
	source: SourceConfiguration,
}

impl CutRepository {
	fn new(release_record: &str) -> Self {
		let directory = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let root = directory.path();
		copy_directory(
			&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/tests/release-cut/basic"),
			root,
		);
		git(root, &["init", "--quiet", "--initial-branch", "main"]);
		git(root, &["config", "user.name", "Test User"]);
		git(root, &["config", "user.email", "test@example.com"]);
		git(root, &["config", "commit.gpgsign", "false"]);
		git(root, &["remote", "add", "origin", "."]);
		git(root, &["add", "--all"]);
		git(root, &["commit", "--quiet", "-m", "initial"]);
		git(root, &["checkout", "--quiet", "-b", "release/v1.1.0"]);
		write_record(root, release_record);
		git(root, &["add", "--all"]);
		git(root, &["commit", "--quiet", "-m", "release"]);
		git(root, &["checkout", "--quiet", "main"]);
		let loaded = monochange_config::load_workspace_configuration_with_cohorts(root)
			.unwrap_or_else(|error| panic!("configuration: {error}"));
		let source = loaded
			.configuration
			.source
			.clone()
			.unwrap_or_else(|| panic!("source"));

		Self {
			directory,
			loaded,
			source,
		}
	}

	fn root(&self) -> &Path {
		self.directory.path()
	}

	fn release_commit(&self) -> String {
		git_output_trimmed(self.root(), &["rev-parse", "release/v1.1.0"])
	}

	async fn find(&self) -> MonochangeResult<Option<UntaggedCut>> {
		let refs = read_remote_refs(self.root(), &self.source).await?;

		find_untagged_cut(
			self.root(),
			&self.loaded,
			&CohortSelector::Default,
			&self.source,
			&refs,
		)
		.await
	}
}

fn write_record(root: &Path, contents: &str) {
	let directory = root.join(RECORD_DIRECTORY).join("abc123");
	std::fs::create_dir_all(&directory)
		.and_then(|()| std::fs::write(directory.join("release.json"), contents))
		.unwrap_or_else(|error| panic!("write record: {error}"));
}

/// The record of `v1.1.0`, whose target creates a tag only if `tag` is set.
fn release_record(tag: bool) -> Value {
	json!({
		"schema_version": "0.12",
		"kind": "monochange.releaseRecord",
		"created_at": "2026-09-10T00:00:00Z",
		"command": "release",
		"version": "1.1.0",
		"release_targets": [{
			"id": "core",
			"kind": "package",
			"version": "1.1.0",
			"version_format": "primary",
			"tag": tag,
			"release": true,
			"tag_name": "v1.1.0",
			"members": [],
		}],
		"released_packages": ["core"],
		"changed_files": [],
	})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_is_done_when_it_is_tagged_or_synced() {
	let repository = CutRepository::new(&release_record(true).to_string());
	let commit = repository.release_commit();
	let cut = repository
		.find()
		.await
		.unwrap_or_else(|error| panic!("{error}"));
	assert_eq!(
		cut,
		Some(UntaggedCut {
			branch: "release/v1.1.0".to_string(),
			next_command: format!("monochange step tag-release --from {commit}"),
			commit: commit.clone(),
			cohort: None,
			tags: vec!["v1.1.0".to_string()],
		})
	);
	git(repository.root(), &["tag", "v1.1.0", &commit]);
	assert_eq!(repository.find().await.ok(), Some(None));

	// Nothing tags this release, so only its synced record shows that it is done.
	let repository = CutRepository::new(&release_record(false).to_string());
	assert!(matches!(repository.find().await, Ok(Some(cut)) if cut.tags.is_empty()));
	let mut synced = release_record(false);
	synced["synced_from_commit"] = repository.release_commit().into();
	write_record(repository.root(), &synced.to_string());
	assert_eq!(repository.find().await.ok(), Some(None));
}

#[tokio::test(flavor = "multi_thread")]
async fn unreadable_records_never_pass_as_an_abandoned_cut() {
	let mut newer = release_record(true);
	newer["schema_version"] = "99.0".into();
	let repository = CutRepository::new(&newer.to_string());
	let error = repository.find().await.err().map(|error| error.to_string());
	assert!(
		error
			.as_ref()
			.is_some_and(|error| error.contains("unsupported schema_version 99.0")),
		"{error:?}"
	);

	// A file that monochange did not write is not a release.
	let repository = CutRepository::new("{}");
	assert_eq!(repository.find().await.ok(), Some(None));

	let repository = CutRepository::new(&release_record(true).to_string());
	let blob = git_output_trimmed(
		repository.root(),
		&[
			"rev-parse",
			"release/v1.1.0:.monochange/releases/abc123/release.json",
		],
	);
	let object = repository
		.root()
		.join(".git/objects")
		.join(&blob[..2])
		.join(&blob[2..]);
	std::fs::remove_file(object).unwrap_or_else(|error| panic!("remove blob: {error}"));
	let error = repository.find().await.err().map(|error| error.to_string());
	assert!(
		error
			.as_ref()
			.is_some_and(|error| error.contains("cannot read `.monochange/releases")),
		"{error:?}"
	);
}

#[rstest]
#[case::cut_id("release/{{ cut_id }}", "release/v1.1.0", true)]
#[case::unrelated("release/{{ cut_id }}", "feature/v1.1.0", false)]
#[case::source_branch("{{ cut_id }}", "main", false)]
#[case::cohort("cuts/{{ cohort }}/{{ cut_id }}", "cuts/default/v1.1.0", true)]
#[case::other_cohort("cuts/{{ cohort }}/{{ cut_id }}", "cuts/sdk/v1.1.0", false)]
#[case::normalized("/release//next cut-{{ cut_id }}", "release/next-cut-v1.1.0", true)]
#[case::static_name("release/next", "release/next", true)]
fn branches_are_matched_loosely_with_the_template(
	#[case] template: &str,
	#[case] branch: &str,
	#[case] expected: bool,
) {
	let mut source = CutRepository::new("{}").source;
	source.pull_requests.cut.branch_template = template.to_string();

	assert_eq!(
		can_be_cut_base(&source, &CohortSelector::Default, branch),
		expected
	);
}
