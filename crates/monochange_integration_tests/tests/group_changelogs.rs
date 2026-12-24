//! Where the text of a changeset that targets a group ends up.

use std::path::Path;
use std::process::Command;

use monochange_test_helpers::fs::setup_fixture_from;
use monochange_test_helpers::get_cargo_bin;

fn prepare_release(root: &Path) {
	let output = Command::new(get_cargo_bin("monochange"))
		.current_dir(root)
		.env("NO_COLOR", "1")
		.env("MONOCHANGE_NO_PROGRESS", "1")
		.env("MONOCHANGE_RELEASE_DATE", "2026-09-10")
		.env_remove("RUST_LOG")
		.args(["step", "prepare-release"])
		.output()
		.unwrap_or_else(|error| panic!("prepare release: {error}"));
	assert!(
		output.status.success(),
		"prepare release failed:\n{}",
		String::from_utf8_lossy(&output.stderr)
	);
}

#[test]
fn a_group_without_a_changelog_hands_its_notes_to_the_members() {
	let tempdir = setup_fixture_from(
		env!("CARGO_MANIFEST_DIR"),
		"group-changelogs/group-without-changelog",
	);
	let root = tempdir.path();
	prepare_release(root);

	let changelog = std::fs::read_to_string(root.join("crates/core/CHANGELOG.md"))
		.unwrap_or_else(|error| panic!("read changelog: {error}"));
	insta::assert_snapshot!(changelog);
}
