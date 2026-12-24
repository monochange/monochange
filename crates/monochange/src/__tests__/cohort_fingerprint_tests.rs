#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;

use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::BumpSeverity;
use monochange_core::LockfileCommandDefinition;
use monochange_core::ShellConfig;
use monochange_test_helpers::fs::copy_directory;
use monochange_test_helpers::fs::fixture_path_from;
use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::git::git;
use rstest::rstest;
use semver::Version;
use tempfile::TempDir;

use super::*;
use crate::PreparedReleaseExecution;
use crate::cohort_fence::pending_upstream_cohorts;
use crate::workspace_ops::discover_release_workspace;
use crate::workspace_ops::prepare_release_execution_with_loaded_for_cohort;
use crate::workspace_ops::preview_cohort_release_read_only;

const COHORTS: [&str; 4] = ["default", "backend", "frontend", "sdk"];

/// The fixture as a committed repository, so that source analysis can run.
fn workspace() -> TempDir {
	let tempdir = setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts-affected/workspace");

	for args in [
		&["init", "--quiet", "-b", "main"][..],
		&["config", "user.name", "Test User"],
		&["config", "user.email", "test@example.com"],
		&["add", "--all"],
		&["commit", "--quiet", "-m", "initial"],
	] {
		git(tempdir.path(), args);
	}

	tempdir
}

fn apply(root: &Path, overlay: &str) {
	let overlay = format!("cohorts-affected/{overlay}");
	copy_directory(
		&fixture_path_from(env!("CARGO_MANIFEST_DIR"), &overlay),
		root,
	);
}

fn selector(cohort: &str) -> CohortSelector {
	CohortSelector::parse(cohort).unwrap_or_else(|error| panic!("cohort {cohort}: {error}"))
}

fn load(root: &Path) -> LoadedWorkspaceConfiguration {
	load_workspace_configuration_with_cohorts(root)
		.unwrap_or_else(|error| panic!("load configuration: {error}"))
}

/// Prepare a release like a dry run of the release request does.
async fn dry_run(
	root: &Path,
	loaded: &LoadedWorkspaceConfiguration,
	cohort: &CohortSelector,
) -> PreparedReleaseExecution {
	prepare_release_execution_with_loaded_for_cohort(root, loaded, cohort, true, false, true)
		.await
		.unwrap_or_else(|error| panic!("prepare {}: {error}", cohort.id()))
}

/// Fingerprint of each cohort's release request, or `None` without a release.
async fn fingerprints(root: &Path) -> BTreeMap<&'static str, Option<CohortFingerprint>> {
	let loaded = load(root);
	let discovery = discover_release_workspace(root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover packages: {error}"));
	let mut fingerprints = BTreeMap::new();

	for cohort in COHORTS {
		let selector = selector(cohort);
		let execution = dry_run(root, &loaded, &selector).await;
		let released = execution
			.prepared_release
			.plan
			.decisions
			.iter()
			.filter(|decision| decision.recommended_bump.is_release())
			.map(|decision| decision.package_id.as_str())
			.collect();
		let upstreams = pending_upstream_cohorts(
			root,
			&loaded,
			&discovery.packages,
			&released,
			&selector,
			&execution.handoff_changesets,
		)
		.unwrap_or_else(|error| panic!("upstreams of {cohort}: {error}"));

		fingerprints.insert(
			cohort,
			execution
				.cohort_fingerprint
				.map(|fingerprint| with_upstreams(fingerprint, &upstreams)),
		);
	}

	fingerprints
}

/// Name each cohort whose fingerprint differs, with the digests that do.
fn differences(
	before: &BTreeMap<&'static str, Option<CohortFingerprint>>,
	after: &BTreeMap<&'static str, Option<CohortFingerprint>>,
) -> Vec<String> {
	COHORTS
		.iter()
		.filter_map(|cohort| {
			let (Some(before), Some(after)) = (&before[cohort], &after[cohort]) else {
				return (before[cohort] != after[cohort]).then(|| format!("{cohort}: release"));
			};
			let changesets = before.changesets() != after.changesets();
			let writes = before.writes() != after.writes();

			match (changesets, writes) {
				(true, true) => Some(format!("{cohort}: changesets, writes")),
				(true, false) => Some(format!("{cohort}: changesets")),
				(false, true) => Some(format!("{cohort}: writes")),
				(false, false) => None,
			}
		})
		.collect()
}

/// The changes are those that `cohorts affected` is tested with. A fingerprint
/// must differ at least for the cohorts that command selects.
#[rstest]
#[case::nothing(&[], &[], &[])]
#[case::changeset_added(&["changeset-added"], &[], &["frontend: changesets, writes"])]
#[case::changeset_edited(&["changeset-edited"], &[], &["backend: changesets"])]
#[case::changeset_renamed(&["changeset-renamed"], &[".changeset/api.md"], &["backend: changesets"])]
#[case::last_changeset_removed(&[], &[".changeset/docs.md"], &["default: release"])]
#[case::changelog(&["changelog"], &[], &["backend: writes"])]
#[case::versioned_file_removed(&[], &["packages/web/build/app.json"], &["frontend: writes"])]
#[case::release_value(&["release-value"], &[], &["frontend: writes"])]
#[case::shared_lockfile(&["cargo-lockfile"], &[], &["default: writes", "backend: writes", "sdk: writes"])]
#[case::shared_lockfile_removed(&[], &["Cargo.lock"], &["default: writes", "backend: writes", "sdk: writes"])]
#[case::own_manifest(&["own-manifest"], &[], &["default: writes"])]
#[case::upstream_version(&["dependency-version"], &[], &["frontend: writes", "sdk: writes"])]
#[case::overrides(&["overrides"], &[], &["default: writes", "backend: writes", "frontend: writes", "sdk: writes"])]
#[case::release_record(&["release-record"], &[], &["backend: writes"])]
#[case::last_upstream_changeset_removed(&[], &[".changeset/sdk.md"], &["frontend: writes", "sdk: release"])]
#[case::first_upstream_changeset_added(&["upstream-first"], &[], &["backend: changesets, writes", "frontend: writes", "sdk: writes"])]
#[case::upstream_changeset_edited(&["upstream-edited"], &[], &["sdk: changesets, writes"])]
#[tokio::test]
async fn fingerprints_follow_the_inputs_of_their_own_cohort(
	#[case] changes: &[&str],
	#[case] removed: &[&str],
	#[case] expected: &[&str],
) {
	let tempdir = workspace();
	let root = tempdir.path();
	let before = fingerprints(root).await;

	for change in changes {
		apply(root, &format!("changes/{change}"));
	}

	for path in removed {
		fs::remove_file(root.join(path)).unwrap_or_else(|error| panic!("remove {path}: {error}"));
	}

	assert!(before.values().all(Option::is_some));
	assert_eq!(differences(&before, &fingerprints(root).await), expected);
}

/// Source files are not inputs themselves, but comparing them can raise a bump.
#[tokio::test]
async fn source_changes_matter_only_when_they_raise_a_bump() {
	async fn web_bump(root: &Path) -> BumpSeverity {
		dry_run(root, &load(root), &selector("frontend"))
			.await
			.prepared_release
			.plan
			.decisions
			.iter()
			.find(|decision| decision.package_id.contains("web"))
			.unwrap_or_else(|| panic!("`web` should be planned"))
			.recommended_bump
	}

	let tempdir = workspace();
	let root = tempdir.path();
	let before = fingerprints(root).await;

	for path in ["crates/api/src/lib.rs", "packages/web/src/index.js"] {
		let source = fs::read_to_string(root.join(path))
			.unwrap_or_else(|error| panic!("read {path}: {error}"));
		fs::write(root.join(path), format!("{source}\n// A comment.\n"))
			.unwrap_or_else(|error| panic!("write {path}: {error}"));
	}

	assert_eq!(web_bump(root).await, BumpSeverity::Patch);
	assert!(before.values().all(Option::is_some));
	assert_eq!(
		differences(&before, &fingerprints(root).await),
		[""; 0],
		"no bump changed"
	);

	apply(root, "changes/unrelated-source");

	assert!(web_bump(root).await > BumpSeverity::Patch);
	assert_eq!(
		differences(&before, &fingerprints(root).await),
		["frontend: writes"]
	);
}

#[tokio::test]
async fn equal_workspaces_have_equal_fingerprints_in_any_directory() {
	let first = workspace();
	let second = workspace();

	assert_eq!(
		fingerprints(first.path()).await,
		fingerprints(second.path()).await
	);
}

/// `cohorts affected` plans every pending cohort and renders no request.
#[tokio::test]
async fn read_only_previews_plan_the_release_without_a_fingerprint() {
	let tempdir = workspace();
	let root = tempdir.path();
	let loaded = load(root);

	for cohort in COHORTS {
		let selector = selector(cohort);
		let preview = preview_cohort_release_read_only(root, &loaded, &selector)
			.await
			.unwrap_or_else(|error| panic!("preview {cohort}: {error}"));
		let dry_run = dry_run(root, &loaded, &selector).await;

		assert!(preview.cohort_fingerprint.is_none(), "{cohort}");
		assert!(dry_run.cohort_fingerprint.is_some(), "{cohort}");
		assert_eq!(
			preview.prepared_release.changed_files, dry_run.prepared_release.changed_files,
			"{cohort}"
		);
	}
}

/// The inputs of a cohort's release, whose plan writes nothing.
struct Release {
	tempdir: TempDir,
	loaded: LoadedWorkspaceConfiguration,
	discovery: DiscoveryReport,
	plan: ReleasePlan,
	cohort: CohortSelector,
}

impl Release {
	/// The release of `web`, the only member of its cohort.
	async fn new() -> Self {
		Self::of("frontend").await
	}

	async fn of(cohort: &str) -> Self {
		let tempdir = workspace();
		let root = tempdir.path();
		let loaded = load(root);
		let cohort = selector(cohort);
		let plan = dry_run(root, &loaded, &cohort).await.prepared_release.plan;
		let discovery = discover_release_workspace(root, &loaded.configuration)
			.unwrap_or_else(|error| panic!("discover packages: {error}"));

		Self {
			tempdir,
			loaded,
			discovery,
			plan,
			cohort,
		}
	}

	fn capture(
		&self,
		changesets: &[(&str, &str)],
		planned_paths: &[&str],
	) -> Option<CapturedInputs> {
		self.capture_with_virtual(changesets, &[], planned_paths)
	}

	fn capture_with_virtual(
		&self,
		changesets: &[(&str, &str)],
		virtual_changesets: &[(&str, &str)],
		planned_paths: &[&str],
	) -> Option<CapturedInputs> {
		CapturedInputs::capture(&ReleaseInputs {
			root: self.tempdir.path(),
			loaded: &self.loaded,
			cohort: &self.cohort,
			discovery: &self.discovery,
			plan: &self.plan,
			changesets: changesets
				.iter()
				.map(|(path, contents)| (Path::new(*path), *contents))
				.collect(),
			virtual_changesets: virtual_changesets
				.iter()
				.map(|(path, contents)| (Path::new(*path), *contents))
				.collect(),
			planned_paths: planned_paths.iter().map(PathBuf::from).collect(),
		})
	}

	fn write(&self, path: &str, contents: &str) {
		let path = self.tempdir.path().join(path);

		fs::create_dir_all(path.parent().unwrap_or(&path))
			.and_then(|()| fs::write(&path, contents))
			.unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
	}

	fn fingerprint(&self, changesets: &[(&str, &str)], planned: &[&str]) -> CohortFingerprint {
		self.capture(changesets, planned)
			.unwrap_or_else(|| panic!("inputs should be readable"))
			.fingerprint
	}
}

#[tokio::test]
async fn changesets_are_sorted_by_path_and_keep_their_boundaries() {
	let release = Release::new().await;

	for path in ["a.md", "b.md", "c.md", ".md"] {
		release.write(path, "");
	}

	let digest = |changesets: &[(&str, &str)]| {
		release
			.fingerprint(changesets, &[])
			.changesets()
			.to_string()
	};
	let base = digest(&[("a.md", "one"), ("b.md", "two")]);

	assert_eq!(digest(&[("b.md", "two"), ("a.md", "one")]), base);

	for changed in [
		&[("a.md", "two"), ("b.md", "one")][..],
		&[("a.md", "one"), ("c.md", "two")],
		&[("a.md", "one")],
		&[("a.md", "oneb"), (".md", "two")],
		&[],
	] {
		assert_ne!(digest(changed), base, "{changed:?}");
	}
}

#[tokio::test]
async fn absent_and_empty_files_have_different_fingerprints() {
	let release = Release::new().await;
	let path = ".changeset/handoff-1.md";
	let planned = release.fingerprint(&[], &[path]);

	assert_ne!(planned, release.fingerprint(&[], &[]));

	fs::write(release.tempdir.path().join(path), "")
		.unwrap_or_else(|error| panic!("write handoff: {error}"));

	assert_ne!(planned, release.fingerprint(&[], &[path]));
}

#[tokio::test]
async fn inputs_that_cannot_be_covered_have_no_fingerprint() {
	let release = Release::new().await;

	assert!(release.capture(&[], &["../outside.md"]).is_none());
	assert!(release.capture(&[], &["/outside.md"]).is_none());
	assert!(release.capture(&[("/outside.md", "")], &[]).is_none());
	assert!(
		release.capture(&[], &["crates"]).is_none(),
		"a directory cannot be read as a file"
	);
	assert!(
		release
			.capture(&[], &["package.json/planned.txt"])
			.is_none(),
		"a file cannot be read as a directory"
	);
	assert!(
		release.capture(&[], &["crates/../planned.txt"]).is_none(),
		"the parent of a linked directory is elsewhere"
	);
	assert!(
		release.capture(&[], &[""]).is_none(),
		"the workspace itself is not a file"
	);
}

/// A crate can name its workspace with a path such as `../..`, which leads
/// elsewhere when a directory on the way is a link.
#[tokio::test]
async fn cargo_workspaces_reached_through_a_parent_have_no_fingerprint() {
	let mut release = Release::of("backend").await;
	let root = release.tempdir.path().to_path_buf();

	assert!(release.capture(&[], &[]).is_some());

	let api = release
		.discovery
		.packages
		.iter_mut()
		.find(|package| package.name == "api")
		.unwrap_or_else(|| panic!("`api` should be discovered"));
	api.workspace_root = root.join("crates/api/../..");

	assert!(api.workspace_root.join("Cargo.toml").is_file());
	assert_eq!(
		path_key(&root, &api.workspace_root.join("Cargo.toml")),
		"Cargo.toml"
	);
	assert!(release.capture(&[], &[]).is_none());
}

#[tokio::test]
async fn changesets_must_be_files_of_the_workspace() {
	let release = Release::new().await;

	assert!(release.capture(&[(".changeset/web.md", "")], &[]).is_some());

	for path in [".changeset/gone.md", ".changeset", "package.json/web.md"] {
		assert!(release.capture(&[(path, "")], &[]).is_none(), "{path}");
	}
}

#[tokio::test]
async fn virtual_changesets_match_on_disk_digests_and_reject_unsafe_or_existing_paths() {
	let release = Release::new().await;
	let handoff_path = ".changeset/handoff-0123456789abcdef.md";
	let handoff_body =
		"---\nweb:\n  bump: patch\n  caused_by:\n    - api\n---\n\n# Updated `api` to 1.1.0\n";

	// Missing disk changeset in `changesets` is still rejected.
	assert!(
		release
			.capture(&[(handoff_path, handoff_body)], &[])
			.is_none()
	);

	// Proven virtual changeset not on disk is covered in the fingerprint.
	let virtual_fp = release
		.capture_with_virtual(&[], &[(handoff_path, handoff_body)], &[])
		.expect("virtual handoff should fingerprint")
		.fingerprint;
	let empty_fp = release.fingerprint(&[], &[]);
	assert_ne!(virtual_fp.changesets(), empty_fp.changesets());
	assert_eq!(virtual_fp.writes(), empty_fp.writes());

	// Changing virtual handoff contents changes the changesets digest.
	let changed_fp = release
		.capture_with_virtual(&[], &[(handoff_path, "different\n")], &[])
		.expect("changed virtual handoff should fingerprint")
		.fingerprint;
	assert_ne!(virtual_fp.changesets(), changed_fp.changesets());

	// Unsafe virtual paths and existing disk files passed as virtual are rejected.
	for invalid in [
		"../outside.md",
		"/outside.md",
		".changeset",
		"package.json/handoff.md",
		".changeset/web.md",
	] {
		assert!(
			release
				.capture_with_virtual(&[], &[(invalid, handoff_body)], &[])
				.is_none(),
			"{invalid}"
		);
	}

	// Materializing the exact same file on disk and passing it as an on-disk
	// changeset produces the exact same fingerprint as before sync.
	release.write(handoff_path, handoff_body);
	let disk_fp = release.fingerprint(&[(handoff_path, handoff_body)], &[]);
	assert_eq!(disk_fp, virtual_fp);
}

const RECORDS: &str = ".monochange/releases";

#[tokio::test]
async fn missing_release_records_are_not_mistaken_for_unlisted_ones() {
	let release = Release::new().await;
	let records = release.tempdir.path().join(RECORDS);
	let missing = release.fingerprint(&[], &[]);

	fs::create_dir_all(&records).unwrap_or_else(|error| panic!("create records: {error}"));

	assert_eq!(release.fingerprint(&[], &[]), missing);

	// The records of other cohorts are not read.
	release.write(".monochange/releases/sdk-ab12/release.json", "{}");
	release.write(".monochange/releases/README.md", "");

	assert_eq!(release.fingerprint(&[], &[]), missing);

	release.write(".monochange/releases/frontend-ab12/release.json", "{}");

	assert_ne!(release.fingerprint(&[], &[]), missing);

	release.write(".monochange/releases/frontend-cd34", "not a directory");

	assert!(release.capture(&[], &[]).is_none());

	fs::remove_dir_all(&records).unwrap_or_else(|error| panic!("remove records: {error}"));
	release.write(RECORDS, "not a directory");

	assert!(release.capture(&[], &[]).is_none());
}

/// Inputs that only Unix file systems have, or that need its permissions.
#[cfg(unix)]
mod unix {
	use std::ffi::OsStr;
	use std::os::unix::ffi::OsStrExt;
	use std::os::unix::fs::PermissionsExt;
	use std::os::unix::fs::symlink;
	use std::process::Command;

	use super::*;

	const RECORD: &str = ".monochange/releases/frontend-ab12/release.json";

	fn link(target: &Path, link: &Path) {
		fs::create_dir_all(link.parent().unwrap_or(link))
			.and_then(|()| symlink(target, link))
			.unwrap_or_else(|error| panic!("link {}: {error}", link.display()));
	}

	/// Capture while the mode of `path` allows nobody to access it, and return
	/// whether the user could still read it, as root can.
	fn capture_without_access(release: &Release, path: &str) -> (Option<CapturedInputs>, bool) {
		let path = release.tempdir.path().join(path);
		let set_mode = |mode| {
			fs::set_permissions(&path, fs::Permissions::from_mode(mode))
				.unwrap_or_else(|error| panic!("chmod {}: {error}", path.display()));
		};
		let mode = fs::metadata(&path)
			.unwrap_or_else(|error| panic!("inspect {}: {error}", path.display()))
			.permissions()
			.mode();

		set_mode(0o000);

		let is_readable = if path.is_dir() {
			fs::read_dir(&path).is_ok()
		} else {
			fs::File::open(&path).is_ok()
		};
		let captured = release.capture(&[], &["planned/file.txt"]);

		set_mode(mode);

		(captured, is_readable)
	}

	#[rstest]
	#[case::record_root(RECORDS)]
	#[case::record_directory(".monochange/releases/frontend-ab12")]
	#[case::record(RECORD)]
	#[case::parent_of_records(".monochange")]
	#[case::planned_file("planned/file.txt")]
	#[case::planned_directory("planned")]
	#[tokio::test]
	async fn inaccessible_inputs_have_no_fingerprint(#[case] path: &str) {
		let release = Release::new().await;
		release.write(RECORD, "{}");
		release.write("planned/file.txt", "");

		let accessible = release.fingerprint(&[], &["planned/file.txt"]);
		let (captured, is_readable) = capture_without_access(&release, path);

		assert_eq!(
			captured.map(|captured| captured.fingerprint),
			is_readable.then_some(accessible)
		);
	}

	/// Each link leads to a readable file, except for the broken ones.
	#[rstest]
	#[case::record(RECORD, "release.json")]
	#[case::record_directory(".monochange/releases/frontend-ab12", "")]
	#[case::record_root(RECORDS, "")]
	#[case::parent_of_records(".monochange", "")]
	#[case::planned_file("planned/file.txt", "release.json")]
	#[case::planned_directory("planned", "")]
	#[case::broken_record(RECORD, "gone")]
	#[case::broken_record_root(RECORDS, "gone")]
	#[case::broken_planned_file("planned/file.txt", "gone")]
	#[case::broken_planned_directory("planned", "gone")]
	#[tokio::test]
	async fn linked_inputs_have_no_fingerprint(#[case] path: &str, #[case] target: &str) {
		let release = Release::new().await;
		let outside = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		fs::write(outside.path().join("release.json"), "{}")
			.unwrap_or_else(|error| panic!("write outside file: {error}"));

		assert!(release.capture(&[], &["planned/file.txt"]).is_some());

		link(
			&outside.path().join(target),
			&release.tempdir.path().join(path),
		);

		assert!(release.capture(&[], &["planned/file.txt"]).is_none());
	}

	#[tokio::test]
	async fn linked_changesets_have_no_fingerprint() {
		let release = Release::new().await;
		let root = release.tempdir.path();
		link(&root.join("package.json"), &root.join(".changeset/link.md"));
		link(&root.join(".changeset"), &root.join("linked"));

		for path in [".changeset/link.md", "linked/web.md"] {
			assert!(release.capture(&[(path, "")], &[]).is_none(), "{path}");
		}
	}

	/// The workspace can be opened through a link, such as `/tmp` on macOS.
	#[tokio::test]
	async fn links_above_the_workspace_do_not_matter() {
		let release = Release::new().await;
		let outside = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let root = outside.path().join("workspace");
		link(release.tempdir.path(), &root);

		assert_eq!(
			fingerprints(&root).await,
			fingerprints(release.tempdir.path()).await
		);
	}

	#[tokio::test]
	async fn named_pipes_are_rejected_without_opening_them() {
		let release = Release::new().await;
		let status = Command::new("mkfifo")
			.arg(release.tempdir.path().join("pipe"))
			.status()
			.unwrap_or_else(|error| panic!("mkfifo: {error}"));

		assert!(status.success());

		// Changesets are checked but not read. If pipes were accepted, this would
		// fail at once, while the planned file below would block on reading one.
		assert!(release.capture(&[("pipe", "")], &[]).is_none());
		assert!(release.capture(&[], &["pipe"]).is_none());
	}

	#[tokio::test]
	async fn paths_that_share_a_key_with_another_file_have_no_fingerprint() {
		let release = Release::new().await;

		assert!(release.capture(&[], &["crates\\file"]).is_none());

		let not_utf8 = Path::new(OsStr::from_bytes(b"file-\xff"));

		assert!(workspace_key(release.tempdir.path(), not_utf8).is_err());

		release.write(".monochange/releases/frontend-ab\\12/release.json", "{}");

		assert!(release.capture(&[], &[]).is_none());
	}
}

#[tokio::test]
async fn files_changed_without_notice_drop_the_fingerprint() {
	let release = Release::new().await;
	let root = release.tempdir.path();
	let covering = |changed: &[&str]| {
		let changed = changed.iter().map(PathBuf::from).collect::<Vec<_>>();

		release
			.capture(&[], &["planned.txt"])
			.and_then(|captured| captured.covering(root, &changed))
	};

	assert!(covering(&["planned.txt", "packages/web/package.json"]).is_some());
	assert!(covering(&["planned.txt", "surprise.txt"]).is_none());
}

#[tokio::test]
async fn lockfile_commands_add_every_lockfile_they_may_refresh() {
	let mut release = Release::new().await;
	let covers = |release: &Release, path: &str| {
		release
			.capture(&[], &[])
			.unwrap_or_else(|| panic!("inputs should be readable"))
			.paths
			.contains(path)
	};

	assert!(!covers(&release, "pnpm-lock.yaml"));

	release.loaded.configuration.npm.lockfile_commands = vec![LockfileCommandDefinition {
		command: "pnpm install".to_string(),
		cwd: Some(PathBuf::from("tools")),
		shell: ShellConfig::None,
	}];

	for path in [
		"pnpm-lock.yaml",
		"packages/web/package-lock.json",
		"tools/yarn.lock",
	] {
		assert!(covers(&release, path), "{path}");
	}

	assert!(!covers(&release, "packages/sdk-js/pnpm-lock.yaml"));
	assert!(!covers(&release, "Cargo.lock"));
}

/// Lockfile commands only run for the packages that are released.
#[tokio::test]
async fn members_that_are_not_released_add_no_lockfiles() {
	let mut release = Release::of("backend").await;
	release.loaded.configuration.cargo.lockfile_commands = vec![LockfileCommandDefinition {
		command: "cargo update".to_string(),
		cwd: None,
		shell: ShellConfig::None,
	}];
	let paths = release
		.capture(&[], &[])
		.unwrap_or_else(|| panic!("inputs should be readable"))
		.paths;

	// Both packages are members, so both manifests are inputs.
	assert!(paths.contains("crates/api/Cargo.toml"));
	assert!(paths.contains("crates/api-types/Cargo.toml"));

	// Only `api` has a changeset.
	assert!(paths.contains("crates/api/Cargo.lock"));
	assert!(!paths.contains("crates/api-types/Cargo.lock"));
}

/// Neither value is in a file of the release when versions come from tags or
/// source analysis raised the bump.
#[tokio::test]
async fn versions_and_bumps_are_inputs_of_their_own() {
	let mut release = Release::new().await;
	let base = release.fingerprint(&[], &[]);

	for name in ["web", "sdk-js", "api"] {
		let mut discovery = release.discovery.clone();
		let package = discovery
			.packages
			.iter_mut()
			.find(|package| package.name == name)
			.unwrap_or_else(|| panic!("package {name}"));
		package.current_version = Some(Version::new(9, 0, 0));
		let original = std::mem::replace(&mut release.discovery, discovery);

		// `web` does not depend on `api`.
		assert_eq!(
			release.fingerprint(&[], &[]) == base,
			name == "api",
			"{name}"
		);
		release.discovery = original;
	}

	for decision in &mut release.plan.decisions {
		if decision.recommended_bump.is_release() {
			decision.recommended_bump = BumpSeverity::Major;
		}
	}

	assert_ne!(release.fingerprint(&[], &[]), base);
}

#[test]
fn upstream_lists_change_only_the_writes_digest() {
	let fingerprint = CohortFingerprint::new(&[1; 32], &[2; 32]);
	let render = |upstreams: &[(&str, &[&str])]| {
		let upstreams = upstreams
			.iter()
			.map(|(cohort, owners)| {
				let owners = owners.iter().map(ToString::to_string).collect();

				((*cohort).to_string(), owners)
			})
			.collect();

		with_upstreams(fingerprint.clone(), &upstreams)
	};
	let renderings = [
		render(&[]),
		render(&[("sdk", &["core"])]),
		render(&[("sdk", &["core", "js"])]),
		render(&[("sdk", &["core"]), ("web", &["js"])]),
		render(&[("web", &["core"])]),
	];

	for (index, rendering) in renderings.iter().enumerate() {
		assert_eq!(rendering.changesets(), fingerprint.changesets());
		assert!(!renderings[..index].contains(rendering), "{index}");
	}
}
