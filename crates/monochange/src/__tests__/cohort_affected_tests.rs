#![allow(clippy::disallowed_methods)]

use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::LockfileCommandDefinition;
use monochange_core::PublishState;
use monochange_core::ReleasePullRequestStrategy;
use monochange_core::ShellConfig;
use monochange_core::cohort::CrossCohortBumps;
use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::git::git;
use monochange_test_helpers::git::git_output_trimmed;
use rstest::rstest;
use tempfile::TempDir;

use super::*;
use crate::cohort::CohortPendingChangesets;

const BLOB: &str = "1111111111111111111111111111111111111111";
const OTHER_BLOB: &str = "2222222222222222222222222222222222222222";
const ZERO_BLOB: &str = "0000000000000000000000000000000000000000";

fn commit_all(root: &Path, message: &str) {
	git(root, &["add", "--all"]);
	git(root, &["commit", "--quiet", "-m", message]);
}

fn workspace() -> TempDir {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts-affected/workspace");
	let root = tempdir.path();
	git(root, &["init", "--quiet", "-b", "main"]);
	git(root, &["config", "user.name", "Test User"]);
	git(root, &["config", "user.email", "test@example.com"]);
	commit_all(root, "initial commit");
	tempdir
}

fn load(root: &Path) -> LoadedWorkspaceConfiguration {
	load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load configuration: {error}"))
}

fn write(root: &Path, path: &str, contents: impl AsRef<[u8]>) {
	let path = root.join(path);
	let directory = path.parent().expect("file should have a parent");
	fs::create_dir_all(directory).unwrap_or_else(|error| panic!("create directory: {error}"));
	fs::write(path, contents).unwrap_or_else(|error| panic!("write file: {error}"));
}

fn replace(root: &Path, path: &str, from: &str, to: &str) {
	let contents =
		fs::read_to_string(root.join(path)).unwrap_or_else(|error| panic!("read file: {error}"));
	assert!(contents.contains(from), "{path} should contain {from}");
	write(root, path, contents.replace(from, to));
}

async fn report(root: &Path, since: &str) -> AffectedCohortsReport {
	build_affected_cohorts_report(root, &load(root), since)
		.await
		.unwrap_or_else(|error| panic!("build report since {since}: {error}"))
}

/// Pairs of cohort id and reason kinds for the affected cohorts.
fn selected(report: &AffectedCohortsReport) -> Vec<(&str, Vec<AffectedReasonKind>)> {
	report
		.cohorts
		.iter()
		.filter(|entry| entry.affected)
		.map(|entry| {
			let kinds = entry.reasons.iter().map(|reason| reason.kind).collect();

			(entry.cohort.id.as_str(), kinds)
		})
		.collect()
}

#[test]
fn raw_diffs_keep_the_blob_of_the_compared_commit() {
	let output = format!(
		":100644 100644 {BLOB} {OTHER_BLOB} M\0edited file.md\0:000000 100644 {ZERO_BLOB} {BLOB} A\0added.md\0:100644 000000 {OTHER_BLOB} {ZERO_BLOB} D\0removed.md\0"
	);

	assert_eq!(
		parse_raw_diff(&output),
		BTreeMap::from([
			("added.md".to_string(), None),
			("edited file.md".to_string(), Some(BLOB.to_string())),
			("removed.md".to_string(), Some(OTHER_BLOB.to_string())),
		])
	);
	assert!(parse_raw_diff("").is_empty());
}

#[test]
fn status_entries_keep_the_blob_of_the_checked_out_commit() {
	let output = [
		format!("1 .M N... 100644 100644 100644 {BLOB} {OTHER_BLOB} edited file.md"),
		format!("1 A. N... 000000 100644 100644 {ZERO_BLOB} {BLOB} staged.md"),
		format!(
			"u UU N... 100644 100644 100644 100644 {BLOB} {OTHER_BLOB} {ZERO_BLOB} conflicted file.md"
		),
		"? untracked file.md".to_string(),
		"! ignored.md".to_string(),
		"# branch.head main".to_string(),
		"malformed".to_string(),
	]
	.join("\0");

	assert_eq!(
		parse_status(&output),
		vec![
			("edited file.md", Some(BLOB.to_string())),
			("staged.md", None),
			("conflicted file.md", Some(OTHER_BLOB.to_string())),
			("untracked file.md", None),
		]
	);
}

#[rstest]
#[case::sha1(&"0".repeat(40), true)]
#[case::sha256(&"0".repeat(64), true)]
#[case::short(&"0".repeat(39), false)]
#[case::commit(BLOB, false)]
#[case::empty("", false)]
fn zero_object_ids_are_recognized(#[case] value: &str, #[case] expected: bool) {
	assert_eq!(is_zero_object_id(value), expected);
}

#[rstest]
#[case::changeset(".changeset/api.md", true)]
#[case::other_extension(".changeset/config.json", false)]
#[case::without_extension(".changeset/api", false)]
#[case::nested(".changeset/archive/api.md", false)]
#[case::outside("docs/api.md", false)]
#[case::other_workspace("products/.changeset/api.md", false)]
fn only_markdown_directly_in_the_changeset_directory_is_a_changeset(
	#[case] path: &str,
	#[case] expected: bool,
) {
	assert_eq!(is_changeset_path(path), expected);
}

#[rstest]
#[case::default(None, ".monochange/releases/0123abcd/release.json", true)]
#[case::default_ignores_named(None, ".monochange/releases/backend-0123abcd/release.json", false)]
#[case::named(
	Some("backend"),
	".monochange/releases/backend-0123abcd/release.json",
	true
)]
#[case::named_ignores_default(Some("backend"), ".monochange/releases/0123abcd/release.json", false)]
#[case::longer_id(
	Some("backend"),
	".monochange/releases/backend-next-0123abcd/release.json",
	false
)]
#[case::other_id(
	Some("backend"),
	".monochange/releases/sdk-0123abcd/release.json",
	false
)]
#[case::no_directory(None, ".monochange/releases/0123abcd", false)]
#[case::elsewhere(None, ".monochange/local/0123abcd/release.json", false)]
fn release_records_belong_to_one_cohort(
	#[case] cohort: Option<&str>,
	#[case] path: &str,
	#[case] expected: bool,
) {
	let cohort = cohort.map_or(CohortSelector::Default, |id| {
		CohortSelector::named(id).unwrap_or_else(|error| panic!("cohort id: {error}"))
	});

	assert_eq!(is_release_record_of(path, &cohort), expected);
}

#[rstest]
#[case::json(
	"package.json",
	r#"{"version":"1.0.0"}"#,
	r#"{"version":"1.1.0"}"#,
	true
)]
#[case::json_other(
	"package.json",
	r#"{"version":"1.0.0"}"#,
	r#"{"version":"1.0.0","private":true}"#,
	false
)]
#[case::cargo(
	"Cargo.toml",
	"[package]\nversion = \"1.0.0\"",
	"[package]\nversion = \"1.1.0\"",
	true
)]
#[case::cargo_other(
	"Cargo.toml",
	"[package]\nversion = \"1.0.0\"",
	"[package]\nversion = \"1.0.0\"\nedition = \"2024\"",
	false
)]
#[case::cargo_inherited(
	"Cargo.toml",
	"[package]\nversion = \"1.0.0\"",
	"[package]\nversion.workspace = true",
	true
)]
#[case::python(
	"pyproject.toml",
	"[project]\nversion = \"1.0.0\"",
	"[project]\nversion = \"1.0.0\"\nname = \"app\"",
	false
)]
#[case::poetry(
	"pyproject.toml",
	"[tool.poetry]\nversion = \"1.0.0\"",
	"[tool.poetry]\nversion = \"2.0.0\"",
	true
)]
#[case::dart("pubspec.yaml", "version: 1.0.0", "version: 1.0.0\nname: app", false)]
#[case::version_added("package.json", "{}", r#"{"version":"1.0.0"}"#, true)]
#[case::unknown_format("go.mod", "module app", "module app", true)]
#[case::malformed("package.json", "{", "{", true)]
fn manifest_versions_are_compared(
	#[case] path: &str,
	#[case] before: &str,
	#[case] after: &str,
	#[case] expected: bool,
) {
	assert_eq!(version_changed(path, before, after), expected);
}

#[test]
fn package_references_find_dependencies_in_every_manifest_shape() {
	let references = |path: &str, contents: &str, name: &str| {
		package_references(parse_manifest(path, contents).as_ref(), contents, name)
			.into_iter()
			.collect::<Vec<_>>()
	};

	assert_eq!(
		references(
			"package.json",
			r#"{"name":"web","dependencies":{"sdk-js":"^1.0.0","react":"^19.0.0"},"devDependencies":{"alias":"npm:sdk-js@^1.0.0"}}"#,
			"sdk-js"
		),
		vec![
			r#"/dependencies/sdk-js="^1.0.0""#,
			r#"/devDependencies/alias="npm:sdk-js@^1.0.0""#,
		]
	);
	assert_eq!(
		references(
			"Cargo.toml",
			"[dependencies]\nserde = \"1\"\ntypes = { package = \"api_types\", version = \"1.0.0\" }",
			"api-types"
		),
		vec![
			r#"/dependencies/types/package="api_types""#,
			r#"/dependencies/types={"package":"api_types","version":"1.0.0"}"#,
		]
	);
	assert_eq!(
		references(
			"pyproject.toml",
			"[project]\ndependencies = [\"My_Lib.Core>=1.0\", \"requests>=2\"]",
			"my-lib-core"
		),
		vec![r#"/project/dependencies="My_Lib.Core>=1.0""#]
	);
	assert_eq!(
		references(
			"pubspec.yaml",
			"dependencies:\n  core:\n    path: ../core\n  http: ^1.0.0",
			"core"
		),
		vec![
			r#"/dependencies/core/path="../core""#,
			r#"/dependencies/core={"path":"../core"}"#,
		]
	);
	assert_eq!(
		references(
			"go.mod",
			"module example.com/app\n\n\trequire example.com/core v1.0.0\n",
			"example.com/core"
		),
		vec!["require example.com/core v1.0.0"]
	);
	assert_eq!(
		references(
			"package.json",
			r#"{"workspaces":[{"core":"1.0.0"}]}"#,
			"core"
		),
		vec![r#"/workspaces/core="1.0.0""#]
	);
	assert!(references("package.json", r#"{"dependencies":{"react":"1"}}"#, "core").is_empty());
}

#[rstest]
#[case::cargo(Ecosystem::Cargo, &["Cargo.lock"])]
#[case::npm(Ecosystem::Npm, &["package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml", "yarn.lock", "bun.lock", "bun.lockb"])]
#[case::deno(Ecosystem::Deno, &["deno.lock"])]
#[case::dart(Ecosystem::Dart, &["pubspec.lock"])]
#[case::python(Ecosystem::Python, &["uv.lock", "poetry.lock", "pdm.lock", "Pipfile.lock"])]
#[case::go(Ecosystem::Go, &["go.sum", "go.work.sum"])]
#[case::swift(Ecosystem::Swift, &["Package.resolved"])]
#[case::cocoapods(Ecosystem::CocoaPods, &["Podfile.lock"])]
#[case::gradle(Ecosystem::Gradle, &["gradle.lockfile"])]
fn every_ecosystem_names_its_lockfiles(#[case] ecosystem: Ecosystem, #[case] expected: &[&str]) {
	assert_eq!(lockfile_names(ecosystem), expected);
}

#[test]
fn lockfiles_are_refreshed_for_packages_below_them_and_for_command_directories() {
	let tempdir = workspace();
	let root = tempdir.path();
	let mut loaded = load(root);
	let discovery = discover_release_workspace(root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover workspace: {error}"));
	let package = PackageRecord::new(
		Ecosystem::Npm,
		"web",
		root.join("packages/web/package.json"),
		root.to_path_buf(),
		None,
		PublishState::Public,
	);
	let refreshes = |loaded: &LoadedWorkspaceConfiguration, path: &str, deleted: bool| {
		PlannedRelease {
			root,
			loaded,
			discovery: &discovery,
			members: Vec::new(),
			releasing: Vec::new(),
			written_paths: BTreeSet::new(),
			versioned_patterns: Vec::new(),
		}
		.refreshes_lockfile(&package, Path::new(path), deleted)
	};

	// The preview lists existing lockfiles, so only a deleted one counts here.
	assert!(!refreshes(&loaded, "pnpm-lock.yaml", false));
	assert!(refreshes(&loaded, "pnpm-lock.yaml", true));
	assert!(refreshes(&loaded, "packages/web/package-lock.json", true));
	assert!(!refreshes(
		&loaded,
		"packages/sdk-js/package-lock.json",
		true
	));
	assert!(!refreshes(&loaded, "Cargo.lock", true));

	loaded.configuration.npm.lockfile_commands = vec![LockfileCommandDefinition {
		command: "pnpm install".to_string(),
		cwd: Some(PathBuf::from("tools")),
		shell: ShellConfig::None,
	}];

	assert!(refreshes(&loaded, "pnpm-lock.yaml", false));
	assert!(refreshes(&loaded, "tools/pnpm-lock.yaml", false));
	assert!(!refreshes(&loaded, "examples/pnpm-lock.yaml", false));
	assert!(!refreshes(&loaded, "tools/package.json", false));
}

#[tokio::test]
async fn since_resolves_names_to_commits_and_rejects_everything_else() {
	let tempdir = workspace();
	let root = tempdir.path();
	git(
		root,
		&["-c", "tag.gpgsign=false", "tag", "-a", "base", "-m", "base"],
	);
	let commit = git_output_trimmed(root, &["rev-parse", "HEAD"]);

	assert_eq!(
		resolve_since(root, " base ")
			.await
			.unwrap_or_else(|error| panic!("resolve a tag: {error}")),
		SinceRevision {
			reference: "base".to_string(),
			commit,
		}
	);

	for (reference, message) in [
		("", "invalid `--since` value ``"),
		("--all", "invalid `--since` value `--all`"),
		(ZERO_BLOB, "all-zero commit"),
		(
			"missing",
			"could not resolve `--since` ref `missing` to a commit;",
		),
		("^HEAD", "could not resolve `--since` ref `^HEAD`"),
		("HEAD:monochange.toml", "could not resolve `--since` ref"),
	] {
		let error = resolve_since(root, reference)
			.await
			.expect_err("ref should be rejected")
			.to_string();
		assert!(error.contains(message), "{reference}: {error}");
	}

	let outside = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let error = resolve_since(outside.path(), "HEAD")
		.await
		.expect_err("a directory without git should be rejected")
		.to_string();
	assert!(error.contains("not a git repository"), "{error}");

	let error = read_only_git_stdout(outside.path(), &["status"], "failed to list changes")
		.await
		.expect_err("git should fail")
		.to_string();
	assert!(error.contains("failed to list changes: "), "{error}");

	let error = read_only_git(&root.join("missing"), &["status"])
		.await
		.expect_err("git should not start")
		.to_string();
	assert!(error.contains("failed to run git"), "{error}");
}

#[tokio::test]
async fn workspace_changes_combine_commits_with_the_working_tree() {
	let tempdir = workspace();
	let root = tempdir.path();
	write(root, "data.bin", [0xff, 0xfe]);
	commit_all(root, "add data");
	let base = git_output_trimmed(root, &["rev-parse", "HEAD"]);
	let original = fs::read_to_string(root.join(".changeset/api.md"))
		.unwrap_or_else(|error| panic!("read changeset: {error}"));
	write(root, ".changeset/api.md", "first");
	write(root, "data.bin", "text");
	commit_all(root, "edit files");
	write(root, ".changeset/api.md", "second");
	write(root, "new file.txt", "new");
	fs::remove_file(root.join(".changeset/web.md"))
		.unwrap_or_else(|error| panic!("remove changeset: {error}"));
	let changes = WorkspaceChanges::since(root, &base)
		.await
		.unwrap_or_else(|error| panic!("list changes: {error}"));

	assert_eq!(
		changes.paths().map(String::as_str).collect::<Vec<_>>(),
		vec![
			".changeset/api.md",
			".changeset/web.md",
			"data.bin",
			"new file.txt"
		]
	);
	assert!(changes.contains("data.bin"));
	assert!(!changes.contains("Cargo.toml"));
	// The committed and the uncommitted edit share the contents at `base`.
	assert_eq!(
		changes.previous_contents(root, ".changeset/api.md").await,
		PreviousContents::Text(original)
	);
	assert_eq!(
		changes.previous_contents(root, "data.bin").await,
		PreviousContents::Unreadable
	);
	assert_eq!(
		changes.previous_contents(root, "new file.txt").await,
		PreviousContents::Absent
	);
	assert_eq!(
		changes.previous_contents(root, "Cargo.toml").await,
		PreviousContents::Absent
	);

	let missing_blob = WorkspaceChanges {
		previous_blobs: BTreeMap::from([("gone.md".to_string(), Some(BLOB.to_string()))]),
	};
	assert_eq!(
		missing_blob.previous_contents(root, "gone.md").await,
		PreviousContents::Unreadable
	);
}

#[tokio::test]
async fn unreadable_manifests_count_as_read_by_the_release() {
	let tempdir = workspace();
	let root = tempdir.path();
	let path = "packages/web/package.json";
	replace(root, path, "\"web\"", "\"site\"");
	let changes = WorkspaceChanges::since(root, "HEAD")
		.await
		.unwrap_or_else(|error| panic!("list changes: {error}"));

	assert!(!reads_changed_manifest(root, &changes, path, true, &["sdk-js"]).await);

	replace(root, path, "\"1.0.0\"", "\"1.1.0\"");

	assert!(reads_changed_manifest(root, &changes, path, true, &["sdk-js"]).await);
	assert!(!reads_changed_manifest(root, &changes, path, false, &["sdk-js"]).await);

	replace(root, path, "^1.0.0", "^1.0.1");

	assert!(reads_changed_manifest(root, &changes, path, false, &["other", "sdk-js"]).await);
	assert!(!reads_changed_manifest(root, &changes, path, false, &["other"]).await);

	fs::remove_file(root.join(path)).unwrap_or_else(|error| panic!("remove manifest: {error}"));

	assert!(reads_changed_manifest(root, &changes, path, false, &[]).await);
	assert!(
		reads_changed_manifest(root, &WorkspaceChanges::default(), path, false, &[]).await,
		"a manifest without an earlier version is new"
	);
}

#[tokio::test]
async fn reports_select_the_cohorts_a_change_belongs_to() {
	let tempdir = workspace();
	let root = tempdir.path();

	assert_eq!(selected(&report(root, "HEAD").await), vec![]);

	write(root, "crates/api/src/lib.rs", "pub fn changed() {}\n");

	assert_eq!(selected(&report(root, "HEAD").await), vec![]);

	write(
		root,
		".changeset/theme.md",
		"---\nweb: minor\n---\n\n# Add a theme\n",
	);
	write(root, "crates/api/CHANGELOG.md", "# Changelog\n");
	write(root, ".monochange/prerelease-state.json", "{}");

	// Planning stops for every cohort, and each job reports the broken state.
	assert_eq!(
		selected(&report(root, "HEAD").await),
		vec![
			("default", vec![AffectedReasonKind::ReleaseState]),
			("backend", vec![AffectedReasonKind::Planning]),
			("frontend", vec![AffectedReasonKind::Changesets]),
			("sdk", vec![AffectedReasonKind::Planning]),
		]
	);

	fs::remove_file(root.join(".monochange/prerelease-state.json"))
		.unwrap_or_else(|error| panic!("remove state: {error}"));
	let report = report(root, "HEAD").await;

	assert_eq!(
		selected(&report),
		vec![
			("backend", vec![AffectedReasonKind::ReleaseFiles]),
			("frontend", vec![AffectedReasonKind::Changesets]),
		]
	);
	assert_eq!(report.affected, vec!["backend", "frontend"]);
}

#[tokio::test]
async fn a_cohort_without_a_release_ignores_its_files() {
	let tempdir = workspace();
	let root = tempdir.path();
	fs::remove_file(root.join(".changeset/docs.md"))
		.unwrap_or_else(|error| panic!("remove changeset: {error}"));
	commit_all(root, "drop the changeset");

	assert_eq!(
		selected(&report(root, "HEAD~1").await),
		vec![("default", vec![AffectedReasonKind::Changesets])]
	);

	write(root, "crates/docs/CHANGELOG.md", "# Changelog\n");
	replace(root, "crates/docs/Cargo.toml", "2021", "2024");

	assert_eq!(selected(&report(root, "HEAD").await), vec![]);
}

#[tokio::test]
async fn manifests_of_other_cohorts_select_the_releases_that_read_them() {
	let tempdir = workspace();
	let root = tempdir.path();
	replace(root, "packages/sdk-js/package.json", "1.0.0", "1.1.0");
	let version = report(root, "HEAD").await;

	assert_eq!(
		selected(&version),
		vec![
			("frontend", vec![AffectedReasonKind::Dependencies]),
			("sdk", vec![AffectedReasonKind::ReleaseFiles]),
		]
	);
	assert_eq!(
		version.cohorts[2].reasons[0].paths,
		vec!["packages/sdk-js/package.json"]
	);

	commit_all(root, "raise the version");
	replace(root, "packages/web/package.json", "^1.0.0", ">=1.0.0");

	assert_eq!(
		selected(&report(root, "HEAD").await),
		vec![
			("frontend", vec![AffectedReasonKind::ReleaseFiles]),
			("sdk", vec![AffectedReasonKind::Dependencies]),
		]
	);
}

#[tokio::test]
async fn upstream_changesets_select_the_releases_that_list_them() {
	let tempdir = workspace();
	let root = tempdir.path();
	fs::remove_file(root.join(".changeset/sdk.md")).expect("remove changeset");
	let removed = report(root, "HEAD").await;

	assert_eq!(
		selected(&removed),
		vec![
			("frontend", vec![AffectedReasonKind::UpstreamChangesets]),
			("sdk", vec![AffectedReasonKind::Changesets]),
		]
	);
	assert_eq!(
		removed.cohorts[2].reasons[0].paths,
		vec![".changeset/sdk.md"]
	);

	commit_all(root, "drop the last upstream changeset");

	assert_eq!(selected(&report(root, "HEAD").await), vec![]);

	// `web` no longer needs `api-types` when `sdk-core` drops it.
	replace(root, ".changeset/api.md", "api:", "api-types:");
	commit_all(root, "change another upstream package");
	replace(root, "crates/sdk-core/Cargo.toml", "api-types", "other");

	assert!(
		selected(&report(root, "HEAD").await)
			.contains(&("frontend", vec![AffectedReasonKind::Dependencies]))
	);
}

/// Planning fails first on a manifest that is already broken, so this one
/// breaks after the release was planned.
#[tokio::test]
async fn an_unreadable_upstream_manifest_stops_the_dependency_walk() {
	let tempdir = workspace();
	let root = tempdir.path();
	let loaded = load(root);
	let cohort = CohortSelector::parse("frontend").expect("cohort id");
	let execution = preview_cohort_release_read_only(root, &loaded, &cohort)
		.await
		.expect("plan the release");
	let discovery =
		discover_release_workspace(root, &loaded.configuration).expect("discover packages");
	let release = PlannedRelease::new(root, &loaded, "frontend", &execution, &discovery);
	let changesets = ChangedChangesets {
		current_owners: vec![(".changeset/sdk.md".to_string(), "sdk".to_string())],
		..ChangedChangesets::default()
	};
	let pending = PendingUpstreams::new(root, &loaded, "frontend", &changesets, &[]);

	assert_eq!(
		pending.required_owners(&release).expect("walk upstreams"),
		BTreeSet::from(["api-types", "sdk", "web"])
	);

	write(root, "crates/sdk-core/Cargo.toml", "[package");
	let error = pending
		.required_owners(&release)
		.expect_err("the manifest is broken")
		.to_string();

	assert!(error.contains("sdk-core"), "{error}");

	// Nothing is pending upstream, so no manifest is read.
	let nothing = ChangedChangesets::default();
	let pending = PendingUpstreams::new(root, &loaded, "frontend", &nothing, &[]);

	assert!(
		pending
			.required_owners(&release)
			.expect("skip the walk")
			.is_empty()
	);
}

#[test]
fn upstream_changes_leave_out_what_the_release_request_does_not_list() {
	let tempdir = workspace();
	let root = tempdir.path();
	let loaded = load(root);
	let owners = |owners: &[(&str, &str)]| {
		owners
			.iter()
			.map(|(name, owner)| (format!(".changeset/{name}.md"), (*owner).to_string()))
			.collect::<Vec<_>>()
	};
	let changesets = ChangedChangesets {
		previous_owners: owners(&[("kept", "api"), ("old", "sdk"), ("gone", "docs")]),
		current_owners: owners(&[
			("kept", "api"),
			("new", "sdk"),
			("own", "web"),
			("handoff", "api-types"),
			("added", "api-types"),
		]),
		..ChangedChangesets::default()
	};
	let changed = |own: &[&str], required: &[&str]| {
		let own = own.iter().map(PathBuf::from).collect::<Vec<_>>();
		let required = required.iter().copied().collect();

		PendingUpstreams::new(root, &loaded, "frontend", &changesets, &own)
			.changed_paths(&required)
			.into_iter()
			.cloned()
			.collect::<Vec<_>>()
	};
	let every_owner = ["api", "api-types", "docs", "sdk", "web"];

	assert_eq!(
		changed(&[".changeset/handoff.md"], &every_owner),
		vec![".changeset/added.md", ".changeset/gone.md"]
	);
	assert_eq!(
		changed(
			&[".changeset/handoff.md", ".changeset/added.md"],
			&["api-types"]
		),
		Vec::<String>::new()
	);
	assert_eq!(changed(&[], &["api", "sdk", "web"]), Vec::<String>::new());
}

#[tokio::test]
async fn deleted_release_files_select_the_cohorts_that_wrote_them() {
	let tempdir = workspace();
	let root = tempdir.path();
	fs::remove_file(root.join("packages/web/build/app.json")).expect("remove versioned file");

	assert_eq!(
		selected(&report(root, "HEAD").await),
		vec![("frontend", vec![AffectedReasonKind::ReleaseFiles])]
	);

	commit_all(root, "remove the versioned file");
	fs::remove_file(root.join("Cargo.lock")).expect("remove lockfile");

	assert_eq!(
		selected(&report(root, "HEAD").await),
		vec![
			("default", vec![AffectedReasonKind::ReleaseFiles]),
			("backend", vec![AffectedReasonKind::ReleaseFiles]),
			("sdk", vec![AffectedReasonKind::ReleaseFiles]),
		]
	);
}

#[tokio::test]
async fn former_cargo_workspaces_are_read_from_the_compared_commit() {
	let tempdir = workspace();
	let root = tempdir.path();
	let changes = WorkspaceChanges {
		previous_blobs: BTreeMap::from([
			("Cargo.toml".to_string(), Some(BLOB.to_string())),
			("crates/Cargo.toml".to_string(), None),
		]),
	};
	let unchanged = WorkspaceChanges::default();

	// Git has no such blob, so the earlier manifest may have been a workspace.
	assert!(was_cargo_workspace(root, &changes, "Cargo.toml").await);
	assert!(!was_cargo_workspace(root, &changes, "crates/Cargo.toml").await);
	assert!(was_cargo_workspace(root, &unchanged, "Cargo.toml").await);
	assert!(!was_cargo_workspace(root, &unchanged, "crates/api/Cargo.toml").await);
	assert!(!was_cargo_workspace(root, &unchanged, "missing/Cargo.toml").await);
}

#[tokio::test]
async fn a_lost_cargo_root_selects_the_releases_below_it() {
	let tempdir = workspace();
	let root = tempdir.path();
	let expected = vec![
		("default", vec![AffectedReasonKind::ReleaseFiles]),
		("backend", vec![AffectedReasonKind::ReleaseFiles]),
		("sdk", vec![AffectedReasonKind::ReleaseFiles]),
	];
	write(root, "Cargo.toml", "[workspace");

	assert_eq!(selected(&report(root, "HEAD").await), expected);

	fs::remove_file(root.join("Cargo.toml")).expect("remove the workspace manifest");
	let lost = report(root, "HEAD").await;

	assert_eq!(selected(&lost), expected);
	assert_eq!(lost.cohorts[0].reasons[0].paths, vec!["Cargo.toml"]);

	// It was no workspace at the compared commit any more.
	commit_all(root, "remove the workspace manifest");
	write(root, "Cargo.toml", "[profile.release]\nlto = true\n");

	assert_eq!(selected(&report(root, "HEAD").await), vec![]);
}

#[tokio::test]
async fn unreadable_earlier_changesets_select_every_cohort_and_say_why() {
	let tempdir = workspace();
	let root = tempdir.path();
	write(
		root,
		".changeset/theme.md",
		"---\nunknown: minor\n---\n\n# Theme\n",
	);
	commit_all(root, "add a broken changeset");
	fs::remove_file(root.join(".changeset/theme.md")).expect("remove changeset");
	let report = report(root, "HEAD").await;

	assert_eq!(
		report.affected,
		vec!["default", "backend", "frontend", "sdk"]
	);

	for entry in &report.cohorts {
		assert_eq!(
			entry.reasons,
			vec![AffectedReason {
				kind: AffectedReasonKind::Changesets,
				paths: vec![".changeset/theme.md".to_string()],
				message: Some(
					"the previous version could not be read, so its cohort is unknown".to_string()
				),
			}]
		);
	}
}

#[tokio::test]
async fn the_affected_subcommand_renders_the_requested_format() {
	let tempdir = workspace();
	let root = tempdir.path();
	write(
		root,
		".changeset/theme.md",
		"---\nweb: minor\n---\n\n# Add a theme\n",
	);
	let matches = crate::cli::build_cohorts_subcommand()
		.try_get_matches_from([
			"cohorts", "affected", "--since", "HEAD", "--format", "json-min",
		])
		.expect("parse arguments");
	let output = crate::cohort::run_cohorts_subcommand(root, &matches)
		.await
		.expect("run subcommand");
	let output = serde_json::from_str::<Value>(&output).expect("parse JSON");

	assert_eq!(output["since"]["ref"], "HEAD");
	assert_eq!(output["affected"], serde_json::json!(["frontend"]));
}

#[test]
fn earlier_changesets_belong_to_the_cohorts_of_their_configured_targets() {
	let tempdir = workspace();
	let root = tempdir.path();
	let loaded = load(root);
	let cohorts = |contents: &str| {
		previous_changeset(root, &loaded, ".changeset/removed.md", contents).map(|changeset| {
			changeset_cohorts(&loaded, &changeset)
				.into_iter()
				.collect::<Vec<_>>()
		})
	};

	assert_eq!(
		cohorts("---\nsdk: minor\n---\n\n# Add retries\n"),
		Some(vec!["sdk".to_string()])
	);
	assert_eq!(
		cohorts("---\nweb:\n  version: \"2.0.0\"\n---\n\n# Release 2.0\n"),
		Some(vec!["frontend".to_string()])
	);
	assert_eq!(cohorts("---\nunknown: minor\n---\n\n# Add retries\n"), None);
	assert_eq!(cohorts("no front matter"), None);
}

fn entry(id: &str, count: usize, reasons: Vec<AffectedReason>) -> AffectedCohortEntry {
	AffectedCohortEntry {
		cohort: CohortListEntry {
			id: id.to_string(),
			members: vec![id.to_string()],
			strategy: ReleasePullRequestStrategy::Rolling,
			latest: false,
			cross_cohort_bumps: CrossCohortBumps::Handoff,
			release_branch: format!("monochange/release/{id}"),
			pending_changesets: CohortPendingChangesets {
				count,
				paths: Vec::new(),
			},
			waiting_handoffs: Vec::new(),
		},
		affected: !reasons.is_empty(),
		reasons,
	}
}

#[test]
fn text_lists_every_reason_and_leaves_the_section_out_without_one() {
	let kinds = [
		AffectedReasonKind::Configuration,
		AffectedReasonKind::History,
		AffectedReasonKind::Changesets,
		AffectedReasonKind::ReleaseState,
		AffectedReasonKind::ReleaseFiles,
		AffectedReasonKind::Dependencies,
		AffectedReasonKind::Planning,
	];
	let reasons = kinds
		.into_iter()
		.map(|kind| {
			AffectedReason {
				kind,
				paths: vec!["a.md".to_string(), "b.md".to_string()],
				message: (kind == AffectedReasonKind::Changesets).then(|| "explained".to_string()),
			}
		})
		.collect();
	let since = SinceRevision {
		reference: "main".to_string(),
		commit: BLOB.to_string(),
	};
	let mut report = AffectedCohortsReport {
		since,
		affected: vec!["backend".to_string()],
		cohorts: vec![
			entry("default", 0, Vec::new()),
			entry("backend", 2, reasons),
		],
	};

	insta::assert_snapshot!(
		"affected_text_with_reasons",
		render_affected_cohorts(&report, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render text: {error}"))
	);
	assert_eq!(
		render_affected_cohorts(&report, OutputFormat::Markdown)
			.unwrap_or_else(|error| panic!("render markdown: {error}")),
		render_affected_cohorts(&report, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render text: {error}"))
	);

	let kinds = serde_json::to_value(&report)
		.unwrap_or_else(|error| panic!("serialize report: {error}"))["cohorts"][1]["reasons"]
		.as_array()
		.expect("reasons should be a list")
		.iter()
		.map(|reason| reason["kind"].as_str().unwrap_or_default().to_string())
		.collect::<Vec<_>>();
	assert_eq!(
		kinds,
		vec![
			"configuration",
			"history",
			"changesets",
			"release_state",
			"release_files",
			"dependencies",
			"planning",
		]
	);

	report.cohorts.pop();
	report.affected.clear();

	insta::assert_snapshot!(
		"affected_text_without_reasons",
		render_affected_cohorts(&report, OutputFormat::Text)
			.unwrap_or_else(|error| panic!("render text: {error}"))
	);
}

async fn missing_changesets(root: &Path, cohort: &str) -> Option<String> {
	let cohort = CohortSelector::parse(cohort).expect("parse cohort");

	ensure_committed_changesets_exist(root, &load(root), &cohort)
		.await
		.err()
		.map(|error| error.to_string())
}

#[tokio::test]
async fn only_uncommitted_deletions_of_its_changesets_stop_a_cohort() {
	let tempdir = workspace();
	let root = tempdir.path();
	replace(root, ".changeset/web.md", "Fix", "Correct");
	write(root, ".changeset/new.md", "---\nsdk: patch\n---\n\n# New\n");
	assert_eq!(missing_changesets(root, "frontend").await, None);
	assert_eq!(missing_changesets(root, "sdk").await, None);

	fs::remove_file(root.join(".changeset/api.md")).expect("remove changeset");
	git(root, &["rm", "--quiet", ".changeset/docs.md"]);
	let backend = missing_changesets(root, "backend").await.expect("error");
	let default = missing_changesets(root, "default").await.expect("error");

	assert!(
		backend.contains("cannot prepare cohort `backend`")
			&& backend.contains("deleted them: `.changeset/api.md`. "),
		"{backend}"
	);
	assert!(
		default.contains("cannot prepare cohort `default`")
			&& default.contains("deleted them: `.changeset/docs.md`. "),
		"{default}"
	);
	assert_eq!(missing_changesets(root, "frontend").await, None);
	assert_eq!(missing_changesets(root, "sdk").await, None);

	commit_all(root, "drop the changesets");
	assert_eq!(missing_changesets(root, "backend").await, None);
	assert_eq!(missing_changesets(root, "default").await, None);
}

#[tokio::test]
async fn a_missing_changeset_of_an_unknown_cohort_stops_every_cohort() {
	let tempdir = workspace();
	let root = tempdir.path();
	write(root, ".changeset/theme.md", "---\nunknown: minor\n---\n");
	commit_all(root, "add a broken changeset");
	fs::remove_file(root.join(".changeset/theme.md")).expect("remove changeset");

	for cohort in ["default", "backend", "frontend", "sdk"] {
		let error = missing_changesets(root, cohort).await.expect("error");
		assert!(error.contains("`.changeset/theme.md`"), "{error}");
	}
}

#[tokio::test]
async fn a_workspace_without_commits_has_no_missing_changesets() {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts-affected/workspace");
	let root = tempdir.path();
	git(root, &["init", "--quiet", "-b", "main"]);

	assert_eq!(missing_changesets(root, "backend").await, None);
}

/// An unreadable commit says nothing about its changesets, so it must not look
/// like a branch without commits.
#[rstest]
#[case::invalid_branch(".git/refs/heads/main", "invalid")]
#[case::empty_branch(".git/refs/heads/main", "")]
#[case::missing_commit(".git/refs/heads/main", BLOB)]
#[case::invalid_head(".git/HEAD", "invalid")]
#[tokio::test]
async fn an_unreadable_commit_stops_the_cohort(#[case] file: &str, #[case] contents: &str) {
	let tempdir = workspace();
	let root = tempdir.path();
	write(root, file, contents);
	let error = missing_changesets(root, "backend").await.expect("error");

	assert!(error.contains("failed to"), "{error}");
}
