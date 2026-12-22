use monochange_test_helpers::copy_directory;
use monochange_test_helpers::git;
use monochange_test_helpers::git_output_trimmed;

use super::*;

fn committed_fixture() -> tempfile::TempDir {
	let tempdir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
	copy_directory(
		&monochange_test_helpers::fs::fixture_path_from(
			env!("CARGO_MANIFEST_DIR"),
			"analysis/cargo-public-api-diff/before",
		),
		tempdir.path(),
	);
	git(tempdir.path(), &["init"]);
	git(tempdir.path(), &["config", "user.name", "monochange-tests"]);
	git(
		tempdir.path(),
		&["config", "user.email", "monochange-tests@example.com"],
	);
	git(tempdir.path(), &["add", "."]);
	git(tempdir.path(), &["commit", "-m", "base"]);

	tempdir
}

#[test]
fn tree_entries_are_sorted_blobs_without_submodules() {
	let entries = parse_tree_entries(
		"100644 blob bbb\tcrates/core-extra/lib.rs\n160000 commit ccc\tvendor/dep\n100644 blob aaa\tcrates/core/lib.rs\n",
	);

	assert_eq!(
		entries,
		[
			(PathBuf::from("crates/core/lib.rs"), "aaa".to_string()),
			(PathBuf::from("crates/core-extra/lib.rs"), "bbb".to_string()),
		]
	);
}

#[test]
fn tree_entries_match_whole_directory_names() {
	let entries = parse_tree_entries(
		"100644 blob a\tcrates/core-extra/lib.rs\n100644 blob b\tcrates/core/lib.rs\n100644 blob c\tcrates/core/src/a.rs\n100644 blob d\treadme.md\n",
	);
	let under = |root: &str| {
		entries_under(&entries, Path::new(root))
			.iter()
			.map(|(_, id)| id.as_str())
			.collect::<Vec<_>>()
	};

	assert_eq!(under("crates/core"), ["b", "c"]);
	assert_eq!(under("crates/missing"), Vec::<&str>::new());
	assert_eq!(under("").len(), 4);
	assert!(entry_at(&entries, Path::new("readme.md")).is_some());
	assert!(entry_at(&entries, Path::new("missing.md")).is_none());
}

#[test]
fn snapshots_hold_the_requested_blobs_of_each_tree() {
	let repository = committed_fixture();
	let root = repository.path();
	let tree = git_output_trimmed(root, &["rev-parse", "HEAD^{tree}"]);
	let entries =
		read_tree_entries(root, &tree).unwrap_or_else(|error| panic!("list tree: {error}"));
	let package = Path::new("crates/core");
	let source = PathBuf::from("crates/core/src/lib.rs");
	let object_ids = entries_under(&entries, package)
		.iter()
		.chain(entry_at(&entries, &source))
		.map(|(_, object_id)| object_id.clone())
		.collect::<Vec<_>>();
	let snapshots = GitSnapshots::read(root, BTreeMap::from([(tree.clone(), entries)]), object_ids)
		.unwrap_or_else(|error| panic!("read blobs: {error}"));

	let files = snapshots.files_under(&tree, package);
	let by_path = snapshots.files_at(&tree, &[source.clone(), PathBuf::from("missing.rs")]);

	let library = files
		.iter()
		.find(|file| file.path == Path::new("src/lib.rs"))
		.unwrap_or_else(|| panic!("library source in {files:?}"));
	assert_eq!(
		by_path,
		BTreeMap::from([(source, library.contents.clone())])
	);
	assert!(snapshots.files_under("another tree", package).is_empty());
}

#[test]
fn unknown_trees_report_the_git_error() {
	let repository = committed_fixture();
	let error = read_tree_entries(repository.path(), "missing-tree")
		.expect_err("an unknown tree should fail")
		.render();

	assert!(error.contains("git ls-tree failed"), "{error}");
}
