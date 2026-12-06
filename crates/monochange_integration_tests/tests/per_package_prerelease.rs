//! Extensive scenario tests for per-package and per-group prerelease mode via
//! `.monochange/overrides.toml` (and inline `[package.<id>].prerelease` /
//! `[group.<id>].prerelease` settings).
//!
//! Scenarios covered:
//! 1. Already-released package (`1.0.0`) enters `rc` prerelease mode via
//!    `.monochange/overrides.toml` for a breaking change (`2.0.0-rc.1` -> `2.0.0-rc.2`
//!    -> graduates to `2.0.0`) while a sibling package releases stably (`1.0.1`, `1.0.2`).
//! 2. Never-released packages in prerelease mode:
//!    - `0.0.0` with `base = "planned"` + major -> `0.1.0-alpha.1` -> graduates to `0.1.0`
//!    - `0.1.0` with `base = "current-stable"` -> `0.1.0-alpha.0` -> `0.1.0-alpha.1`
//!    - `0.1.0-alpha.0` manifest with no prior state file -> advances to `0.1.0-alpha.1`
//!    - tag-versioned package (`version_source = "tag"`, `initial_version = "0.1.0"`, no tags)
//! 3. Grouped packages (`[group.sdk]` = `["core", "cli", "experimental"]`) where ONLY
//!    `experimental` is overridden to prerelease mode via `.monochange/overrides.toml`:
//!    - solo prerelease of `experimental` without triggering `group.sdk`
//!    - simultaneous stable `group.sdk` (`1.0.1`) + prerelease `experimental` (`2.0.0-rc.0`)
//!    - direct group-targeted changeset (`sdk: minor`) settling stable members while
//!      keeping the file for `experimental`
//!    - never-released `experimental` (`0.1.0`) incubating alongside `group.sdk` (`1.4.0`),
//!      then graduating back into lockstep with the group
//!    - full graduation of `experimental` back into `group.sdk`
//! 4. Group-wide override (`[group.sdk] prerelease = "rc"`) and single-member opt-out
//!    (`[package.core] prerelease = false`).
//! 5. Multiple packages on different channels (`alpha` vs `rc`), channel promotion
//!    (`alpha` -> `rc`), severity escalation (`1.1.0-rc.1` -> `2.0.0-rc.1`), and
//!    partial graduation (one package graduates while another stays in prerelease).
//! 6. Mixed dependency graph:
//!    - stable dependent is NOT bumped or synced to a prerelease dependency (warning emitted)
//!    - prerelease dependent IS bumped and synced when a stable dependency releases
//!    - prerelease dependent IS bumped and synced when a prerelease dependency releases
//! 7. Mixed publishing (`publish_packages = false` vs `true`), floating tags (stable moves,
//!    prerelease skips), and `write_manifests = false` on a single package.
//! 8. `.monochange/overrides.toml` validation errors (unknown package/group, invalid channel,
//!    missing `base_version` for `base = "fixed"`).
//! 9. End-to-end mixed release pipeline (`validate`, `check`, `prepare-release`,
//!    `commit-release`, `release-record`, `tag-release`, and `publish-release --dry-run`)
//!    for standalone and detached-group-member mixed releases.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use monochange_test_helpers::copy_directory;
use monochange_test_helpers::get_cargo_bin;
use monochange_test_helpers::git::git;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

fn fixture_path(relative: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../fixtures/tests")
		.join(relative)
}

fn setup_fixture(relative: &str) -> TempDir {
	let tempdir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
	let root = tempdir.path();
	copy_directory(&fixture_path(relative), root);
	git(root, &["init", "--initial-branch", "main"]);
	git(root, &["config", "user.name", "monochange-tests"]);
	git(
		root,
		&["config", "user.email", "monochange-tests@example.com"],
	);
	git(root, &["add", "."]);
	git(root, &["commit", "-m", "initial"]);
	tempdir
}

fn run_monochange_raw(root: &Path, args: &[&str]) -> std::process::Output {
	Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env_remove("RUST_LOG")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-04-07")
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("run monochange {args:?}: {error}"))
}

fn monochange_json(root: &Path, args: &[&str]) -> Value {
	let output = run_monochange_raw(root, args);
	assert!(
		output.status.success(),
		"monochange {args:?} failed\nstdout:\n{}\nstderr:\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
		panic!(
			"parse monochange {args:?} json: {error}\nstdout:\n{}",
			String::from_utf8_lossy(&output.stdout)
		)
	})
}

fn prepare_release(root: &Path) -> Value {
	monochange_json(root, &["step", "prepare-release", "--format", "json"])
}

fn prepare_release_allow_empty(root: &Path) -> Value {
	monochange_json(root, &["run", "prepare-ci", "--format", "json"])
}

fn write_file(root: &Path, relative: &str, contents: &str) {
	let path = root.join(relative);
	if let Some(parent) = path.parent() {
		std::fs::create_dir_all(parent)
			.unwrap_or_else(|error| panic!("mkdir {}: {error}", parent.display()));
	}
	std::fs::write(&path, contents)
		.unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

fn read_file(root: &Path, relative: &str) -> String {
	std::fs::read_to_string(root.join(relative))
		.unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

fn commit_all(root: &Path, message: &str) {
	git(root, &["add", "."]);
	git(root, &["commit", "-m", message]);
}

fn read_state(root: &Path) -> Value {
	serde_json::from_str(&read_file(root, ".monochange/prerelease-state.json"))
		.unwrap_or_else(|error| panic!("parse prerelease-state.json: {error}"))
}

fn target_summary(prepared: &Value) -> Vec<Value> {
	prepared["release_targets"]
		.as_array()
		.unwrap_or_else(|| panic!("release_targets should be array"))
		.iter()
		.map(|t| {
			json!({
				"id": t["id"],
				"kind": t["kind"],
				"version": t["version"],
				"tag_name": t["tag_name"],
				"tag": t["tag"],
				"release": t["release"],
				"members": t["members"],
			})
		})
		.collect()
}

fn publication_summary(prepared: &Value) -> Vec<Value> {
	prepared["package_publications"]
		.as_array()
		.unwrap_or_else(|| panic!("package_publications should be array"))
		.iter()
		.map(|p| {
			json!({
				"package": p["package"],
				"version": p["version"],
			})
		})
		.collect()
}

fn notes_for(prepared: &Value, owner: &str) -> Option<String> {
	prepared["changelogs"]
		.as_array()?
		.iter()
		.find(|c| c["owner_id"] == json!(owner))
		.and_then(|c| c["rendered"].as_str())
		.map(str::to_string)
}

fn git_output(root: &Path, args: &[&str]) -> String {
	let output = Command::new("git")
		.current_dir(root)
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("git {args:?}: {error}"));
	assert!(
		output.status.success(),
		"git {args:?} failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Scenario 1: Already-released package (`1.0.0`) enters `rc` prerelease mode via
/// `.monochange/overrides.toml` for a breaking change (`2.0.0-rc.1` -> `2.0.0-rc.2`
/// -> graduates to `2.0.0`) while sibling `utils` continues releasing stably (`1.0.1`, `1.0.2`).
#[test]
fn scenario_1_already_released_package_rc_lifecycle_alongside_stable_sibling() {
	let tempdir = setup_fixture("prerelease/per-package-mixed");
	let root = tempdir.path();
	let original_monochange_toml = read_file(root, "monochange.toml");

	// Branch override puts ONLY `core` in `rc` prerelease mode (1-based numbering).
	write_file(
		root,
		".monochange/overrides.toml",
		r#"[package.core.prerelease]
channel = "rc"
start_number = 1
"#,
	);
	write_file(
		root,
		".changeset/breaking-core.md",
		"---\ncore: major\n---\n\n#### redesign core API for v2\n",
	);
	write_file(
		root,
		".changeset/fix-utils.md",
		"---\nutils: patch\n---\n\n#### fix utils formatting edge case\n",
	);
	commit_all(root, "add core rc override and changesets");

	// Run 1: core -> 2.0.0-rc.1 (prerelease), utils -> 1.0.1 (stable).
	let run1 = prepare_release(root);
	assert_eq!(
		target_summary(&run1),
		vec![
			json!({
				"id": "core",
				"kind": "package",
				"version": "2.0.0-rc.1",
				"tag_name": "core/v2.0.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["core"],
			}),
			json!({
				"id": "utils",
				"kind": "package",
				"version": "1.0.1",
				"tag_name": "utils/v1.0.1",
				"tag": true,
				"release": true,
				"members": ["utils"],
			}),
		]
	);
	// Stable `utils` is published; prerelease `core` skips publishing by default.
	assert_eq!(
		publication_summary(&run1),
		vec![json!({ "package": "utils", "version": "1.0.1" })]
	);
	// Stable `utils` changelog written & changeset deleted; prerelease `core`
	// changelog skipped & changeset preserved!
	assert!(root.join("crates/utils/CHANGELOG.md").exists());
	assert!(!root.join("crates/core/CHANGELOG.md").exists());
	assert!(!root.join(".changeset/fix-utils.md").exists());
	assert!(root.join(".changeset/breaking-core.md").exists());
	assert!(
		notes_for(&run1, "core")
			.unwrap_or_default()
			.contains("redesign core API for v2")
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"2.0.0-rc.1\""));
	assert!(read_file(root, "crates/utils/Cargo.toml").contains("version = \"1.0.1\""));
	assert_eq!(
		read_file(root, "monochange.toml"),
		original_monochange_toml,
		"monochange.toml must stay untouched"
	);
	commit_all(root, "release utils 1.0.1 and core 2.0.0-rc.1");

	// Run 2 (no-op check): running with allow-empty-changesets while ONLY the
	// already-covered `breaking-core.md` exists must NOT cut a spurious rc.2!
	let noop = prepare_release_allow_empty(root);
	assert!(
		target_summary(&noop).is_empty(),
		"already-covered prerelease changesets must not cause infinite CI loops: {noop:#?}"
	);

	// Run 3: Another stable bugfix lands for `utils` ONLY.
	// `utils` releases 1.0.2 stably; `core` stays untouched at 2.0.0-rc.1!
	write_file(
		root,
		".changeset/fix-utils-2.md",
		"---\nutils: patch\n---\n\n#### handle empty input in utils\n",
	);
	commit_all(root, "add second utils fix");

	let run3 = prepare_release(root);
	assert_eq!(
		target_summary(&run3),
		vec![json!({
			"id": "utils",
			"kind": "package",
			"version": "1.0.2",
			"tag_name": "utils/v1.0.2",
			"tag": true,
			"release": true,
			"members": ["utils"],
		})]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"2.0.0-rc.1\""));
	assert!(root.join(".monochange/prerelease-state.json").exists());
	commit_all(root, "release utils 1.0.2");

	// Run 4: A follow-up patch lands for `core`.
	// `core` advances 2.0.0-rc.1 -> 2.0.0-rc.2 (NOT 3.0.0-rc.1!), notes contain ONLY the delta.
	write_file(
		root,
		".changeset/fix-core-rc.md",
		"---\ncore: patch\n---\n\n#### polish v2 builder ergonomics\n",
	);
	commit_all(root, "add core rc.2 fix");

	let run4 = prepare_release(root);
	assert_eq!(
		target_summary(&run4),
		vec![json!({
			"id": "core",
			"kind": "package",
			"version": "2.0.0-rc.2",
			"tag_name": "core/v2.0.0-rc.2",
			"tag": true,
			"release": true,
			"members": ["core"],
		})]
	);
	let rc2_notes = notes_for(&run4, "core").unwrap_or_default();
	assert!(rc2_notes.contains("polish v2 builder ergonomics"));
	assert!(
		!rc2_notes.contains("redesign core API for v2"),
		"rc.2 delta notes must omit changeset already reported in rc.1:\n{rc2_notes}"
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"2.0.0-rc.2\""));
	commit_all(root, "release core 2.0.0-rc.2");

	// Run 5: Graduation! Remove `.monochange/overrides.toml` and run stable prepare.
	// `core` graduates cleanly from original_stable `1.0.0` + `major` -> `2.0.0`,
	// writes its full CHANGELOG.md with BOTH changesets, deletes both changesets,
	// and deletes `.monochange/prerelease-state.json`.
	std::fs::remove_file(root.join(".monochange/overrides.toml"))
		.unwrap_or_else(|error| panic!("remove overrides.toml: {error}"));
	commit_all(root, "remove overrides.toml to graduate core");

	let grad = prepare_release(root);
	assert_eq!(
		target_summary(&grad),
		vec![json!({
			"id": "core",
			"kind": "package",
			"version": "2.0.0",
			"tag_name": "core/v2.0.0",
			"tag": true,
			"release": true,
			"members": ["core"],
		})]
	);
	assert_eq!(
		publication_summary(&grad),
		vec![json!({ "package": "core", "version": "2.0.0" })]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"2.0.0\""));
	let changelog = read_file(root, "crates/core/CHANGELOG.md");
	assert!(changelog.contains("redesign core API for v2"));
	assert!(changelog.contains("polish v2 builder ergonomics"));
	assert!(!root.join(".changeset/breaking-core.md").exists());
	assert!(!root.join(".changeset/fix-core-rc.md").exists());
	assert!(!root.join(".monochange/prerelease-state.json").exists());
}

/// Scenario 2: Never-released packages in prerelease mode across all 4 starting shapes:
/// - `0.0.0` + `base = "planned"` + `major` -> `0.1.0-alpha.1` -> graduates to `0.1.0`
/// - `0.1.0` + `base = "current-stable"` -> `0.1.0-alpha.0` -> `0.1.0-alpha.1`
/// - `0.1.0-alpha.0` manifest with no prior state -> advances to `0.1.0-alpha.1`
/// - tag-versioned package (`version_source = "tag"`, `initial_version = "0.1.0"`, zero tags)
#[test]
fn scenario_2_never_released_packages_in_prerelease_mode() {
	let tempdir = setup_fixture("prerelease/per-package-never-released");
	let root = tempdir.path();

	write_file(
		root,
		".monochange/overrides.toml",
		r#"[package.fresh-zero.prerelease]
channel = "alpha"
start_number = 1
base = "planned"

[package.fresh-point-one.prerelease]
channel = "alpha"
base = "current-stable"

[package.fresh-pre.prerelease]
channel = "alpha"
base = "current-stable"

[package.fresh-tag.prerelease]
channel = "rc"
start_number = 1
base = "current-stable"
"#,
	);
	write_file(
		root,
		".changeset/initial.md",
		r#"---
fresh-zero: major
fresh-point-one: minor
fresh-pre: patch
fresh-tag: minor
---

#### initial preview release
"#,
	);
	commit_all(
		root,
		"add never-released prerelease overrides and initial changeset",
	);

	let run1 = prepare_release(root);
	assert_eq!(
		target_summary(&run1),
		vec![
			json!({
				"id": "fresh-point-one",
				"kind": "package",
				"version": "0.1.0-alpha.0",
				"tag_name": "fresh-point-one/v0.1.0-alpha.0",
				"tag": true,
				"release": true,
				"members": ["fresh-point-one"],
			}),
			json!({
				"id": "fresh-pre",
				"kind": "package",
				"version": "0.1.0-alpha.1",
				"tag_name": "fresh-pre/v0.1.0-alpha.1",
				"tag": true,
				"release": true,
				"members": ["fresh-pre"],
			}),
			json!({
				"id": "fresh-tag",
				"kind": "package",
				"version": "0.1.0-rc.1",
				"tag_name": "fresh-tag/v0.1.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["fresh-tag"],
			}),
			json!({
				"id": "fresh-zero",
				"kind": "package",
				"version": "0.1.0-alpha.1",
				"tag_name": "fresh-zero/v0.1.0-alpha.1",
				"tag": true,
				"release": true,
				"members": ["fresh-zero"],
			}),
		]
	);
	commit_all(root, "prepare initial prereleases");

	// Follow-up change to `fresh-zero` and `fresh-point-one` advances both counters.
	write_file(
		root,
		".changeset/followup.md",
		r#"---
fresh-zero: patch
fresh-point-one: patch
---

#### iterate on initial preview
"#,
	);
	commit_all(root, "add followup preview changeset");

	let run2 = prepare_release(root);
	assert_eq!(
		target_summary(&run2),
		vec![
			json!({
				"id": "fresh-point-one",
				"kind": "package",
				"version": "0.1.0-alpha.1",
				"tag_name": "fresh-point-one/v0.1.0-alpha.1",
				"tag": true,
				"release": true,
				"members": ["fresh-point-one"],
			}),
			json!({
				"id": "fresh-zero",
				"kind": "package",
				"version": "0.1.0-alpha.2",
				"tag_name": "fresh-zero/v0.1.0-alpha.2",
				"tag": true,
				"release": true,
				"members": ["fresh-zero"],
			}),
		]
	);
	commit_all(root, "prepare second prerelease");

	// Graduate ONLY `fresh-zero`: `0.0.0` + `major` (pre-1.0 shifted to minor) -> `0.1.0`!
	write_file(
		root,
		".monochange/overrides.toml",
		r#"[package.fresh-point-one.prerelease]
channel = "alpha"
base = "current-stable"

[package.fresh-pre.prerelease]
channel = "alpha"
base = "current-stable"

[package.fresh-tag.prerelease]
channel = "rc"
start_number = 1
base = "current-stable"
"#,
	);
	commit_all(root, "graduate fresh-zero");

	let grad = prepare_release(root);
	assert_eq!(
		target_summary(&grad),
		vec![json!({
			"id": "fresh-zero",
			"kind": "package",
			"version": "0.1.0",
			"tag_name": "fresh-zero/v0.1.0",
			"tag": true,
			"release": true,
			"members": ["fresh-zero"],
		})]
	);
	assert!(read_file(root, "crates/fresh-zero/Cargo.toml").contains("version = \"0.1.0\""));
	assert!(root.join("crates/fresh-zero/CHANGELOG.md").exists());
	// Other never-released packages remain in prerelease-state.json!
	let state = read_state(root);
	assert!(state["packages"]["cargo:crates/fresh-zero/Cargo.toml"].is_null());
	assert!(state["packages"]["cargo:crates/fresh-point-one/Cargo.toml"].is_object());
}

/// Scenario 3a & 3b & 3e: Grouped packages (`[group.sdk]` = `["core", "cli", "experimental"]`)
/// where ONLY `experimental` has a prerelease override in `.monochange/overrides.toml`.
#[test]
fn scenario_3_grouped_package_detached_for_prerelease_then_rejoins_group() {
	let tempdir = setup_fixture("prerelease/per-package-grouped");
	let root = tempdir.path();

	write_file(
		root,
		".monochange/overrides.toml",
		"[package.experimental]\nprerelease = \"rc\"\n",
	);

	// 3a: Only `experimental` has a breaking change.
	// `group.sdk` (`core`, `cli`) MUST NOT release at all!
	write_file(
		root,
		".changeset/exp-breaking.md",
		"---\nexperimental: major\n---\n\n#### experimental v2 architecture\n",
	);
	commit_all(root, "override experimental to rc and add major changeset");

	let solo = prepare_release(root);
	assert_eq!(
		target_summary(&solo),
		vec![json!({
			"id": "experimental",
			"kind": "package",
			"version": "2.0.0-rc.0",
			"tag_name": "experimental/v2.0.0-rc.0",
			"tag": true,
			"release": true,
			"members": ["experimental"],
		})]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"1.0.0\""));
	assert!(read_file(root, "crates/cli/Cargo.toml").contains("version = \"1.0.0\""));
	assert!(read_file(root, "crates/experimental/Cargo.toml").contains("version = \"2.0.0-rc.0\""));
	assert!(!root.join("CHANGELOG.md").exists());
	commit_all(root, "prepare experimental 2.0.0-rc.0");

	// 3b: Now `core` gets a `patch` AND `experimental` gets a `patch`.
	// `group.sdk` (`core`, `cli`) releases stably at `1.0.1` (`v1.0.1`, members = ["core", "cli"]),
	// while `experimental` advances to `2.0.0-rc.1` (`experimental/v2.0.0-rc.1`)!
	write_file(
		root,
		".changeset/core-fix.md",
		"---\ncore: patch\n---\n\n#### fix core bug\n",
	);
	write_file(
		root,
		".changeset/exp-fix.md",
		"---\nexperimental: patch\n---\n\n#### fix experimental rc bug\n",
	);
	commit_all(root, "add core patch and experimental rc patch");

	let mixed = prepare_release(root);
	assert_eq!(
		target_summary(&mixed),
		vec![
			json!({
				"id": "experimental",
				"kind": "package",
				"version": "2.0.0-rc.1",
				"tag_name": "experimental/v2.0.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["experimental"],
			}),
			json!({
				"id": "sdk",
				"kind": "group",
				"version": "1.0.1",
				"tag_name": "v1.0.1",
				"tag": true,
				"release": true,
				"members": ["core", "cli"],
			}),
		]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"1.0.1\""));
	assert!(read_file(root, "crates/cli/Cargo.toml").contains("version = \"1.0.1\""));
	assert!(read_file(root, "crates/experimental/Cargo.toml").contains("version = \"2.0.0-rc.1\""));
	let group_changelog = read_file(root, "CHANGELOG.md");
	assert!(group_changelog.contains("fix core bug"));
	assert!(
		!group_changelog.contains("experimental v2 architecture"),
		"stable group changelog must not leak detached prerelease breaking changes:\n{group_changelog}"
	);
	assert!(!root.join(".changeset/core-fix.md").exists());
	assert!(root.join(".changeset/exp-breaking.md").exists());
	assert!(root.join(".changeset/exp-fix.md").exists());
	commit_all(root, "release sdk 1.0.1 and experimental 2.0.0-rc.1");

	// 3e: Graduation! Remove `.monochange/overrides.toml`.
	// `experimental` rejoins `group.sdk` and its preserved `major` changeset now
	// moves ALL 3 members of `group.sdk` into lockstep at `2.0.0`!
	std::fs::remove_file(root.join(".monochange/overrides.toml"))
		.unwrap_or_else(|error| panic!("remove overrides: {error}"));
	commit_all(root, "graduate experimental back into group.sdk");

	let rejoin = prepare_release(root);
	assert_eq!(
		target_summary(&rejoin),
		vec![json!({
			"id": "sdk",
			"kind": "group",
			"version": "2.0.0",
			"tag_name": "v2.0.0",
			"tag": true,
			"release": true,
			"members": ["core", "cli", "experimental"],
		})]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"2.0.0\""));
	assert!(read_file(root, "crates/cli/Cargo.toml").contains("version = \"2.0.0\""));
	assert!(read_file(root, "crates/experimental/Cargo.toml").contains("version = \"2.0.0\""));
	assert!(!root.join(".monochange/prerelease-state.json").exists());
}

/// Scenario 3c: A changeset directly targets `[group.sdk]` (`sdk: minor`) while
/// `experimental` is in prerelease mode. Stable members settle on Run 1 and are
/// NOT re-bumped on Run 2 while the shared changeset remains on disk for `experimental`.
#[test]
fn scenario_3c_group_targeted_changeset_settles_stable_members_without_rebumping() {
	let tempdir = setup_fixture("prerelease/per-package-grouped");
	let root = tempdir.path();

	write_file(
		root,
		".monochange/overrides.toml",
		"[package.experimental]\nprerelease = \"rc\"\n",
	);
	write_file(
		root,
		".changeset/sdk-feature.md",
		"---\nsdk: minor\n---\n\n#### add shared sdk feature\n",
	);
	commit_all(root, "add group-targeted changeset with experimental in rc");

	// Run 1: sdk (`core`, `cli`) -> 1.1.0; experimental -> 1.1.0-rc.0.
	let run1 = prepare_release(root);
	assert_eq!(
		target_summary(&run1),
		vec![
			json!({
				"id": "experimental",
				"kind": "package",
				"version": "1.1.0-rc.0",
				"tag_name": "experimental/v1.1.0-rc.0",
				"tag": true,
				"release": true,
				"members": ["experimental"],
			}),
			json!({
				"id": "sdk",
				"kind": "group",
				"version": "1.1.0",
				"tag_name": "v1.1.0",
				"tag": true,
				"release": true,
				"members": ["core", "cli"],
			}),
		]
	);
	// Shared file kept on disk, with `core` and `cli` marked settled in prerelease-state.json.
	assert!(root.join(".changeset/sdk-feature.md").exists());
	let state = read_state(root);
	let settled = state["settled_changeset_targets"][".changeset/sdk-feature.md"]
		.as_array()
		.unwrap_or_else(|| panic!("settled targets should be recorded: {state:#?}"));
	assert_eq!(settled.len(), 2);
	commit_all(root, "prepare sdk 1.1.0 and experimental 1.1.0-rc.0");

	// Run 2: New patch ONLY for `experimental`.
	// `sdk` (`core`, `cli`) MUST NOT re-bump from the preserved `.changeset/sdk-feature.md`!
	write_file(
		root,
		".changeset/exp-polish.md",
		"---\nexperimental: patch\n---\n\n#### polish experimental\n",
	);
	commit_all(root, "add experimental polish");

	let run2 = prepare_release(root);
	assert_eq!(
		target_summary(&run2),
		vec![json!({
			"id": "experimental",
			"kind": "package",
			"version": "1.1.0-rc.1",
			"tag_name": "experimental/v1.1.0-rc.1",
			"tag": true,
			"release": true,
			"members": ["experimental"],
		})]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"1.1.0\""));
	assert!(read_file(root, "crates/cli/Cargo.toml").contains("version = \"1.1.0\""));
}

/// Scenario 3d: Never-released `experimental` (`0.1.0`) incubates inside `group.sdk`
/// (`core` & `cli` at `1.4.0`), then removes override and joins `group.sdk` at `1.5.0`.
#[test]
fn scenario_3d_never_released_package_incubates_inside_mature_group() {
	let tempdir = setup_fixture("prerelease/per-package-grouped");
	let root = tempdir.path();

	// Mature group at 1.4.0, newly added `experimental` at 0.1.0.
	write_file(
		root,
		"crates/core/Cargo.toml",
		"[package]\nname = \"sdk-core\"\nversion = \"1.4.0\"\nedition = \"2021\"\n",
	);
	write_file(
		root,
		"crates/cli/Cargo.toml",
		"[package]\nname = \"sdk-cli\"\nversion = \"1.4.0\"\nedition = \"2021\"\n",
	);
	write_file(
		root,
		"crates/experimental/Cargo.toml",
		"[package]\nname = \"sdk-experimental\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
	);
	write_file(
		root,
		".monochange/overrides.toml",
		"[package.experimental.prerelease]\nchannel = \"alpha\"\nbase = \"current-stable\"\n",
	);
	write_file(
		root,
		".changeset/core-patch.md",
		"---\ncore: patch\n---\n\n#### stable group fix\n",
	);
	write_file(
		root,
		".changeset/exp-init.md",
		"---\nexperimental: minor\n---\n\n#### prototype experimental api\n",
	);
	commit_all(root, "mature group with incubating experimental package");

	let run1 = prepare_release(root);
	assert_eq!(
		target_summary(&run1),
		vec![
			json!({
				"id": "experimental",
				"kind": "package",
				"version": "0.1.0-alpha.0",
				"tag_name": "experimental/v0.1.0-alpha.0",
				"tag": true,
				"release": true,
				"members": ["experimental"],
			}),
			json!({
				"id": "sdk",
				"kind": "group",
				"version": "1.4.1",
				"tag_name": "v1.4.1",
				"tag": true,
				"release": true,
				"members": ["core", "cli"],
			}),
		]
	);
	commit_all(root, "release sdk 1.4.1 and experimental 0.1.0-alpha.0");

	// Now graduate `experimental` into `group.sdk`: all 3 synchronize to `1.5.0`!
	std::fs::remove_file(root.join(".monochange/overrides.toml"))
		.unwrap_or_else(|error| panic!("remove overrides: {error}"));
	commit_all(root, "graduate experimental into sdk group");

	let run2 = prepare_release(root);
	assert_eq!(
		target_summary(&run2),
		vec![json!({
			"id": "sdk",
			"kind": "group",
			"version": "1.5.0",
			"tag_name": "v1.5.0",
			"tag": true,
			"release": true,
			"members": ["core", "cli", "experimental"],
		})]
	);
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"1.5.0\""));
	assert!(read_file(root, "crates/cli/Cargo.toml").contains("version = \"1.5.0\""));
	assert!(read_file(root, "crates/experimental/Cargo.toml").contains("version = \"1.5.0\""));
}

/// Scenario 4: Group-level prerelease override (`[group.sdk] prerelease = "rc"`)
/// AND single-member opt-out (`[package.core] prerelease = false`).
#[test]
fn scenario_4_group_prerelease_override_and_single_member_opt_out() {
	let tempdir = setup_fixture("prerelease/per-package-grouped");
	let root = tempdir.path();

	// First: whole group `sdk` in `rc` mode -> single group target `v2.0.0-rc.0`.
	write_file(
		root,
		".monochange/overrides.toml",
		"[group.sdk]\nprerelease = \"rc\"\n",
	);
	write_file(
		root,
		".changeset/breaking.md",
		"---\ncli: major\n---\n\n#### breaking cli overhaul\n",
	);
	commit_all(root, "group-wide rc override");

	let group_rc = prepare_release(root);
	assert_eq!(
		target_summary(&group_rc),
		vec![json!({
			"id": "sdk",
			"kind": "group",
			"version": "2.0.0-rc.0",
			"tag_name": "v2.0.0-rc.0",
			"tag": true,
			"release": true,
			"members": ["core", "cli", "experimental"],
		})]
	);

	// Now test opting ONE member (`core`) OUT of `[group.sdk]` prerelease in a fresh repo!
	let tempdir2 = setup_fixture("prerelease/per-package-grouped");
	let root2 = tempdir2.path();
	write_file(
		root2,
		".monochange/overrides.toml",
		"[group.sdk]\nprerelease = \"rc\"\n\n[package.core]\nprerelease = false\n",
	);
	write_file(
		root2,
		".changeset/core-patch.md",
		"---\ncore: patch\n---\n\n#### stable patch for opted-out core\n",
	);
	write_file(
		root2,
		".changeset/cli-major.md",
		"---\ncli: major\n---\n\n#### breaking cli preview\n",
	);
	commit_all(root2, "group rc with core opted out");

	let opt_out = prepare_release(root2);
	assert_eq!(
		target_summary(&opt_out),
		vec![
			json!({
				"id": "core",
				"kind": "package",
				"version": "1.0.1",
				"tag_name": "core/v1.0.1",
				"tag": true,
				"release": true,
				"members": ["core"],
			}),
			json!({
				"id": "sdk",
				"kind": "group",
				"version": "2.0.0-rc.0",
				"tag_name": "v2.0.0-rc.0",
				"tag": true,
				"release": true,
				"members": ["cli", "experimental"],
			}),
		]
	);
	assert!(root2.join("crates/core/CHANGELOG.md").exists());
	assert!(!root2.join("CHANGELOG.md").exists());
}

/// Scenario 5: Multiple packages on DIFFERENT prerelease channels (`core` on `alpha`,
/// `utils` on `rc`), channel promotion (`alpha` -> `rc`), severity escalation
/// (`1.1.0-rc.1` -> `2.0.0-rc.1`), and partial graduation.
#[test]
fn scenario_5_different_channels_promotion_escalation_and_partial_graduation() {
	let tempdir = setup_fixture("prerelease/per-package-mixed");
	let root = tempdir.path();

	write_file(
		root,
		".monochange/overrides.toml",
		r#"[prerelease]
start_number = 1

[package.core]
prerelease = "alpha"

[package.utils]
prerelease = "rc"
"#,
	);
	write_file(
		root,
		".changeset/core-feat.md",
		"---\ncore: minor\n---\n\n#### core minor feature\n",
	);
	write_file(
		root,
		".changeset/utils-feat.md",
		"---\nutils: minor\n---\n\n#### utils minor feature\n",
	);
	commit_all(root, "core on alpha and utils on rc");

	// Run 1: core -> 1.1.0-alpha.1, utils -> 1.1.0-rc.1 (shared start_number = 1 from [prerelease]!).
	let run1 = prepare_release(root);
	assert_eq!(
		target_summary(&run1),
		vec![
			json!({
				"id": "core",
				"kind": "package",
				"version": "1.1.0-alpha.1",
				"tag_name": "core/v1.1.0-alpha.1",
				"tag": true,
				"release": true,
				"members": ["core"],
			}),
			json!({
				"id": "utils",
				"kind": "package",
				"version": "1.1.0-rc.1",
				"tag_name": "utils/v1.1.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["utils"],
			}),
		]
	);
	commit_all(root, "prepare core alpha.1 and utils rc.1");

	// Run 2: Promote `core` from `alpha` -> `rc` (no new changeset needed!),
	// while `utils` gets a `major` changeset escalating `1.1.0-rc.1` -> `2.0.0-rc.1`!
	write_file(
		root,
		".monochange/overrides.toml",
		r#"[prerelease]
start_number = 1

[package.core]
prerelease = "rc"

[package.utils]
prerelease = "rc"
"#,
	);
	write_file(
		root,
		".changeset/utils-breaking.md",
		"---\nutils: major\n---\n\n#### utils breaking change\n",
	);
	commit_all(root, "promote core to rc and escalate utils to major");

	let run2 = prepare_release(root);
	assert_eq!(
		target_summary(&run2),
		vec![
			json!({
				"id": "core",
				"kind": "package",
				"version": "1.1.0-rc.1",
				"tag_name": "core/v1.1.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["core"],
			}),
			json!({
				"id": "utils",
				"kind": "package",
				"version": "2.0.0-rc.1",
				"tag_name": "utils/v2.0.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["utils"],
			}),
		]
	);
	// Channel switch restarts core's release notes so `core minor feature` reappears for rc.1.
	assert!(
		notes_for(&run2, "core")
			.unwrap_or_default()
			.contains("core minor feature")
	);
	commit_all(root, "prepare core 1.1.0-rc.1 and utils 2.0.0-rc.1");

	// Run 3: Partial graduation — remove ONLY `core` from overrides.toml while `utils` stays on `rc`.
	write_file(
		root,
		".monochange/overrides.toml",
		"[prerelease]\nstart_number = 1\n\n[package.utils]\nprerelease = \"rc\"\n",
	);
	commit_all(root, "graduate core while keeping utils in rc");

	let run3 = prepare_release(root);
	assert_eq!(
		target_summary(&run3),
		vec![json!({
			"id": "core",
			"kind": "package",
			"version": "1.1.0",
			"tag_name": "core/v1.1.0",
			"tag": true,
			"release": true,
			"members": ["core"],
		})]
	);
	assert!(root.join("crates/core/CHANGELOG.md").exists());
	assert!(!root.join("crates/utils/CHANGELOG.md").exists());
	assert!(!root.join(".changeset/core-feat.md").exists());
	assert!(root.join(".changeset/utils-feat.md").exists());
	assert!(root.join(".changeset/utils-breaking.md").exists());
	let state = read_state(root);
	assert!(state["packages"]["cargo:crates/core/Cargo.toml"].is_null());
	assert_eq!(
		state["packages"]["cargo:crates/utils/Cargo.toml"]["latest_prerelease_version"],
		json!("2.0.0-rc.1")
	);
}

/// Scenario 6: Mixed dependency graph:
/// - Stable `app` depends on prerelease `core`: `core` -> `2.0.0-rc.1` does NOT bump `app`
///   and does NOT rewrite `app/Cargo.toml` to depend on `2.0.0-rc.1`, emitting a warning.
/// - Prerelease `experimental` depends on prerelease `core`: DOES receive propagated bump
///   and syncs its dependency to `2.0.0-rc.1`.
/// - Prerelease `experimental` depends on stable `core`: DOES receive propagated bump
///   and syncs its dependency to `1.1.0`.
#[test]
fn scenario_6_mixed_dependency_graph_isolation_and_propagation() {
	// Part A: `core` and `experimental` in prerelease, `app` stays stable.
	let tempdir = setup_fixture("prerelease/per-package-dependencies");
	let root = tempdir.path();

	write_file(
		root,
		".monochange/overrides.toml",
		r#"[prerelease]
start_number = 1

[package.core]
prerelease = "rc"

[package.experimental]
prerelease = "rc"
"#,
	);
	write_file(
		root,
		".changeset/core-breaking.md",
		"---\ncore: major\n---\n\n#### breaking core change\n",
	);
	commit_all(root, "prerelease core and experimental, stable app");

	let run_a = prepare_release(root);
	assert_eq!(
		target_summary(&run_a),
		vec![
			json!({
				"id": "core",
				"kind": "package",
				"version": "2.0.0-rc.1",
				"tag_name": "core/v2.0.0-rc.1",
				"tag": true,
				"release": true,
				"members": ["core"],
			}),
			json!({
				"id": "experimental",
				"kind": "package",
				"version": "1.0.1-rc.1",
				"tag_name": "experimental/v1.0.1-rc.1",
				"tag": true,
				"release": true,
				"members": ["experimental"],
			}),
		]
	);
	// Stable `app` MUST NOT be bumped and MUST keep `deps-core` at `1.0.0`.
	let app_toml = read_file(root, "crates/app/Cargo.toml");
	assert!(app_toml.contains("version = \"1.0.0\""));
	assert!(
		!app_toml.contains("2.0.0-rc.1"),
		"stable app must never sync dependency constraint to prerelease version:\n{app_toml}"
	);
	// Prerelease `experimental` DOES sync to `2.0.0-rc.1`.
	let exp_toml = read_file(root, "crates/experimental/Cargo.toml");
	assert!(exp_toml.contains("version = \"1.0.1-rc.1\""));
	assert!(exp_toml.contains("2.0.0-rc.1"));
	// A clear warning must explain why `app` was withheld.
	let plan_warnings = run_a["plan"]["warnings"]
		.as_array()
		.unwrap_or_else(|| panic!("warnings array"));
	assert!(
		plan_warnings.iter().any(|w| {
			w.as_str().is_some_and(|s| {
				s.contains("stable package `app` depends on prerelease package `core`")
			})
		}),
		"expected stable-on-prerelease warning, got: {plan_warnings:#?}"
	);

	// Part B: `core` is STABLE (`1.1.0`), `experimental` is in prerelease (`rc`).
	let tempdir_b = setup_fixture("prerelease/per-package-dependencies");
	let root_b = tempdir_b.path();

	write_file(
		root_b,
		".monochange/overrides.toml",
		"[package.experimental]\nprerelease = \"rc\"\n",
	);
	write_file(
		root_b,
		".changeset/core-minor.md",
		"---\ncore: minor\n---\n\n#### add stable core feature\n",
	);
	commit_all(
		root_b,
		"stable core feature with prerelease experimental dependent",
	);

	let run_b = prepare_release(root_b);
	assert_eq!(
		target_summary(&run_b),
		vec![
			json!({
				"id": "app",
				"kind": "package",
				"version": "1.0.1",
				"tag_name": "app/v1.0.1",
				"tag": true,
				"release": true,
				"members": ["app"],
			}),
			json!({
				"id": "core",
				"kind": "package",
				"version": "1.1.0",
				"tag_name": "core/v1.1.0",
				"tag": true,
				"release": true,
				"members": ["core"],
			}),
			json!({
				"id": "experimental",
				"kind": "package",
				"version": "1.0.1-rc.0",
				"tag_name": "experimental/v1.0.1-rc.0",
				"tag": true,
				"release": true,
				"members": ["experimental"],
			}),
		]
	);
	assert!(read_file(root_b, "crates/experimental/Cargo.toml").contains("1.1.0"));
}

/// Scenario 7: Mixed publishing (`publish_packages = true`), floating tags (stable moves,
/// prerelease skips), and `write_manifests = false` on one package.
#[test]
fn scenario_7_mixed_publishing_floating_tags_and_write_manifests() {
	let tempdir = setup_fixture("prerelease/per-package-mixed");
	let root = tempdir.path();

	write_file(
		root,
		".monochange/overrides.toml",
		r#"[package.core.prerelease]
channel = "rc"
start_number = 1
publish_packages = true
write_manifests = false
"#,
	);
	write_file(
		root,
		".changeset/both.md",
		"---\ncore: major\nutils: patch\n---\n\n#### ship utils patch and core rc\n",
	);
	commit_all(root, "mixed publish + write_manifests = false on core");

	let prepared = prepare_release(root);
	assert_eq!(
		publication_summary(&prepared),
		vec![
			json!({ "package": "core", "version": "2.0.0-rc.1" }),
			json!({ "package": "utils", "version": "1.0.1" }),
		]
	);
	// `utils` manifest updated; `core` manifest untouched due to `write_manifests = false`.
	assert!(read_file(root, "crates/utils/Cargo.toml").contains("version = \"1.0.1\""));
	assert!(read_file(root, "crates/core/Cargo.toml").contains("version = \"1.0.0\""));

	// Commit release record and tag: floating tag `utils/v1` MUST be created,
	// while floating tag `core/v2` MUST be skipped because `core` is a prerelease!
	commit_all(root, "prepare mixed release");
	monochange_json(
		root,
		&[
			"step",
			"tag-release",
			"--from",
			"HEAD",
			"--push=false",
			"--format",
			"json",
		],
	);
	assert!(!git_output(root, &["tag", "-l", "utils/v1.0.1"]).is_empty());
	assert!(!git_output(root, &["tag", "-l", "utils/v1"]).is_empty());
	assert!(!git_output(root, &["tag", "-l", "core/v2.0.0-rc.1"]).is_empty());
	assert!(
		git_output(root, &["tag", "-l", "core/v2"]).is_empty(),
		"prerelease target must never create or move floating tag aliases"
	);
}

/// Scenario 8: `.monochange/overrides.toml` validation rejects unknown packages/groups,
/// invalid channels, and `base = "fixed"` without `base_version`.
#[test]
fn scenario_8_overrides_toml_validation_errors() {
	let cases = [
		(
			"[package.does-not-exist]\nprerelease = \"rc\"\n",
			"unknown package `does-not-exist`",
		),
		(
			"[group.no-such-group]\nprerelease = \"rc\"\n",
			"unknown group `no-such-group`",
		),
		(
			"[package.core]\nprerelease = \"bad channel\"\n",
			"[package.core.prerelease].channel must be a valid SemVer prerelease identifier",
		),
		(
			"[package.core.prerelease]\nbase = \"fixed\"\n",
			"[package.core.prerelease].base_version is required when base is `fixed`",
		),
	];

	for (override_toml, expected_error) in cases {
		let tempdir = setup_fixture("prerelease/per-package-mixed");
		let root = tempdir.path();
		write_file(root, ".monochange/overrides.toml", override_toml);

		let output = run_monochange_raw(root, &["step", "validate"]);
		assert!(
			!output.status.success(),
			"expected validate to fail for overrides:\n{override_toml}"
		);
		let combined = format!(
			"{}\n{}",
			String::from_utf8_lossy(&output.stdout),
			String::from_utf8_lossy(&output.stderr)
		);
		assert!(
			combined.contains(expected_error),
			"expected error containing `{expected_error}`, got:\n{combined}"
		);
	}
}

/// Scenario 9: End-to-end sanity check of a mixed prerelease + stable release across
/// `step validate`, `check`, `step prepare-release`, `step commit-release`,
/// `step release-record`, `step tag-release`, and `step publish-release --dry-run`
/// for both independent packages and a group with a detached prerelease member whose
/// package has no package-level changelog.
#[test]
fn scenario_9_mixed_release_full_pipeline_validate_commit_record_tag_and_publish_release() {
	// Part A: Independent mixed release (`core` in rc, `utils` stable).
	{
		let tempdir = setup_fixture("prerelease/per-package-mixed");
		let root = tempdir.path();

		write_file(
			root,
			".monochange/overrides.toml",
			r#"[package.core.prerelease]
channel = "rc"
start_number = 1
"#,
		);
		write_file(
			root,
			".changeset/breaking-core.md",
			"---\ncore: major\n---\n\n#### redesign core API for v2\n",
		);
		write_file(
			root,
			".changeset/fix-utils.md",
			"---\nutils: patch\n---\n\n#### fix utils formatting edge case\n",
		);
		commit_all(root, "add mixed changesets and rc override");

		let validate = run_monochange_raw(root, &["step", "validate"]);
		assert!(
			validate.status.success(),
			"validate failed:\n{}\n{}",
			String::from_utf8_lossy(&validate.stdout),
			String::from_utf8_lossy(&validate.stderr)
		);
		let check = run_monochange_raw(root, &["check"]);
		assert!(
			check.status.success(),
			"check failed:\n{}\n{}",
			String::from_utf8_lossy(&check.stdout),
			String::from_utf8_lossy(&check.stderr)
		);

		let prepared = prepare_release(root);
		assert_eq!(target_summary(&prepared).len(), 2);

		let commit = run_monochange_raw(root, &["step", "commit-release"]);
		assert!(
			commit.status.success(),
			"commit-release failed:\n{}\n{}",
			String::from_utf8_lossy(&commit.stdout),
			String::from_utf8_lossy(&commit.stderr)
		);

		// Post-commit validation & check must stay green with prerelease state + overrides present.
		let post_validate = run_monochange_raw(root, &["step", "validate"]);
		assert!(
			post_validate.status.success(),
			"post-commit validate failed:\n{}",
			String::from_utf8_lossy(&post_validate.stderr)
		);

		// Release record resolves cleanly from HEAD.
		let record = monochange_json(
			root,
			&[
				"step",
				"release-record",
				"--from",
				"HEAD",
				"--format",
				"json",
			],
		);
		assert_eq!(record["record"]["kind"], json!("monochange.releaseRecord"));
		assert_eq!(
			record["record"]["versions"],
			json!({ "core": "2.0.0-rc.1", "utils": "1.0.1" })
		);

		// Tag release creates exact tags for both and floating tag ONLY for stable `utils`.
		monochange_json(
			root,
			&[
				"step",
				"tag-release",
				"--from",
				"HEAD",
				"--push=false",
				"--format",
				"json",
			],
		);
		assert!(!git_output(root, &["tag", "-l", "core/v2.0.0-rc.1"]).is_empty());
		assert!(git_output(root, &["tag", "-l", "core/v2"]).is_empty());
		assert!(!git_output(root, &["tag", "-l", "utils/v1.0.1"]).is_empty());
		assert!(!git_output(root, &["tag", "-l", "utils/v1"]).is_empty());

		// Hosted publish-release --dry-run marks ONLY `core` as prerelease and includes
		// delta notes for `core` even though `crates/core/CHANGELOG.md` was NOT written!
		let publish_release = monochange_json(
			root,
			&[
				"step",
				"publish-release",
				"--from-ref",
				"HEAD",
				"--dry-run",
				"--format",
				"json",
			],
		);
		let releases = publish_release["releases"]
			.as_array()
			.unwrap_or_else(|| panic!("expected releases array: {publish_release:#?}"));
		assert_eq!(
			releases.len(),
			2,
			"expected 2 releases: {publish_release:#?}"
		);
		let core_release = releases
			.iter()
			.find(|r| r["target_id"] == json!("core"))
			.unwrap_or_else(|| panic!("missing core release: {releases:#?}"));
		let utils_release = releases
			.iter()
			.find(|r| r["target_id"] == json!("utils"))
			.unwrap_or_else(|| panic!("missing utils release: {releases:#?}"));
		assert_eq!(core_release["prerelease"], json!(true));
		assert_eq!(utils_release["prerelease"], json!(false));
		assert!(
			core_release["body"]
				.as_str()
				.unwrap_or_default()
				.contains("redesign core API for v2"),
			"core prerelease body missing delta notes: {core_release:#?}"
		);
		assert!(
			utils_release["body"]
				.as_str()
				.unwrap_or_default()
				.contains("fix utils formatting edge case"),
			"utils stable release body missing notes: {utils_release:#?}"
		);
		assert!(!root.join("crates/core/CHANGELOG.md").exists());
		assert!(root.join("crates/utils/CHANGELOG.md").exists());
	}

	// Part B: Grouped workspace where ONLY the group has a changelog (`[defaults].changelog`
	// absent) and ONLY `experimental` is detached into `rc` prerelease mode.
	{
		let tempdir = setup_fixture("prerelease/per-package-grouped");
		let root = tempdir.path();
		let config = read_file(root, "monochange.toml")
			.replace("changelog = \"{{ path }}/CHANGELOG.md\"\n", "");
		write_file(root, "monochange.toml", &config);
		write_file(
			root,
			".monochange/overrides.toml",
			r#"[package.experimental.prerelease]
channel = "rc"
start_number = 1
"#,
		);
		write_file(
			root,
			".changeset/core-fix.md",
			"---\ncore: patch\n---\n\n#### harden sdk core parser\n",
		);
		write_file(
			root,
			".changeset/exp-v2.md",
			"---\nexperimental: major\n---\n\n#### prototype experimental streaming engine\n",
		);
		commit_all(root, "group-only changelog with detached prerelease member");

		let prepared = prepare_release(root);
		assert_eq!(
			target_summary(&prepared),
			vec![
				json!({
					"id": "experimental",
					"kind": "package",
					"version": "2.0.0-rc.1",
					"tag_name": "experimental/v2.0.0-rc.1",
					"tag": true,
					"release": true,
					"members": ["experimental"],
				}),
				json!({
					"id": "sdk",
					"kind": "group",
					"version": "1.0.1",
					"tag_name": "v1.0.1",
					"tag": true,
					"release": true,
					"members": ["core", "cli"],
				}),
			]
		);

		let commit = run_monochange_raw(root, &["step", "commit-release"]);
		assert!(
			commit.status.success(),
			"grouped commit-release failed:\n{}",
			String::from_utf8_lossy(&commit.stderr)
		);

		let publish_release = monochange_json(
			root,
			&[
				"step",
				"publish-release",
				"--from-ref",
				"HEAD",
				"--dry-run",
				"--format",
				"json",
			],
		);
		let releases = publish_release["releases"]
			.as_array()
			.unwrap_or_else(|| panic!("expected releases array: {publish_release:#?}"));
		let sdk_release = releases
			.iter()
			.find(|r| r["target_id"] == json!("sdk"))
			.unwrap_or_else(|| panic!("missing sdk release: {releases:#?}"));
		let exp_release = releases
			.iter()
			.find(|r| r["target_id"] == json!("experimental"))
			.unwrap_or_else(|| panic!("missing experimental release: {releases:#?}"));
		assert_eq!(sdk_release["prerelease"], json!(false));
		assert_eq!(exp_release["prerelease"], json!(true));
		assert!(
			exp_release["body"]
				.as_str()
				.unwrap_or_default()
				.contains("prototype experimental streaming engine"),
			"detached member must still get hosted prerelease notes even without package changelog: {exp_release:#?}"
		);
		assert!(
			!root.join("crates/experimental/CHANGELOG.md").exists(),
			"virtual release-notes target must not write a changelog file on disk"
		);
		assert!(root.join("CHANGELOG.md").exists());
		assert!(
			!read_file(root, "CHANGELOG.md").contains("prototype experimental streaming engine"),
			"detached prerelease note must not leak into stable group CHANGELOG.md"
		);
	}
}
