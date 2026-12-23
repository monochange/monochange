#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;

use monochange_config::load_workspace_configuration_with_cohorts;
use monochange_core::BumpSeverity;
use monochange_core::LockfileCommandDefinition;
use monochange_core::ShellConfig;
use monochange_test_helpers::fs::copy_directory;
use monochange_test_helpers::fs::fixture_path_from;
use monochange_test_helpers::fs::setup_fixture_from;
use rstest::rstest;
use semver::Version;
use tempfile::TempDir;

use super::*;
use crate::cohort_fence::pending_upstream_cohorts;
use crate::workspace_ops::discover_release_workspace;
use crate::workspace_ops::preview_cohort_release_read_only;

const COHORTS: [&str; 4] = ["default", "backend", "frontend", "sdk"];

fn workspace() -> TempDir {
	setup_fixture_from(env!("CARGO_MANIFEST_DIR"), "cohorts-affected/workspace")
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

/// Fingerprint of each cohort's release request, or `None` without a release.
async fn fingerprints(root: &Path) -> BTreeMap<&'static str, Option<CohortFingerprint>> {
	let loaded = load(root);
	let discovery = discover_release_workspace(root, &loaded.configuration)
		.unwrap_or_else(|error| panic!("discover packages: {error}"));
	let mut fingerprints = BTreeMap::new();

	for cohort in COHORTS {
		let selector = selector(cohort);
		let execution = preview_cohort_release_read_only(root, &loaded, &selector)
			.await
			.unwrap_or_else(|error| panic!("prepare {cohort}: {error}"));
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
#[case::unrelated_source(&["unrelated-source"], &[], &[])]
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

#[tokio::test]
async fn equal_workspaces_have_equal_fingerprints_in_any_directory() {
	let first = workspace();
	let second = workspace();

	assert_eq!(
		fingerprints(first.path()).await,
		fingerprints(second.path()).await
	);
}

/// The inputs of a release of `web`, whose plan writes nothing.
struct Release {
	tempdir: TempDir,
	loaded: LoadedWorkspaceConfiguration,
	discovery: DiscoveryReport,
	plan: ReleasePlan,
	cohort: CohortSelector,
}

impl Release {
	async fn new() -> Self {
		let tempdir = workspace();
		let root = tempdir.path();
		let loaded = load(root);
		let cohort = selector("frontend");
		let plan = preview_cohort_release_read_only(root, &loaded, &cohort)
			.await
			.unwrap_or_else(|error| panic!("plan the release: {error}"))
			.prepared_release
			.plan;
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
			planned_paths: planned_paths.iter().map(PathBuf::from).collect(),
		})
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
