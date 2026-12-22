use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageSnapshotFile;
use monochange_core::git;

/// Largest text file captured in a package snapshot.
pub(crate) const MAX_SNAPSHOT_FILE_SIZE: usize = 256 * 1024;

/// The path and blob id of one file in a git tree.
pub(crate) type TreeEntry = (PathBuf, String);

/// Committed files one comparison looks at, read with a single git process.
///
/// Both sides of a comparison usually differ in a handful of blobs, so a blob
/// they share is read and kept once.
#[derive(Debug, Default)]
pub(crate) struct GitSnapshots {
	trees: BTreeMap<String, Vec<TreeEntry>>,
	texts: HashMap<String, String>,
}

impl GitSnapshots {
	/// Read the text of `object_ids`, which name blobs listed in `trees`.
	/// Binary and oversized blobs are left out.
	pub(crate) fn read(
		repo_root: &Path,
		trees: BTreeMap<String, Vec<TreeEntry>>,
		mut object_ids: Vec<String>,
	) -> MonochangeResult<Self> {
		object_ids.sort_unstable();
		object_ids.dedup();
		let texts = git::read_git_texts(repo_root, &object_ids, MAX_SNAPSHOT_FILE_SIZE as u64)?;
		let texts = object_ids
			.into_iter()
			.zip(texts)
			.filter_map(|(object_id, text)| Some((object_id, text?)))
			.collect();

		Ok(Self { trees, texts })
	}

	/// Return the text files under `root`, with paths relative to it.
	pub(crate) fn files_under(&self, tree: &str, root: &Path) -> Vec<PackageSnapshotFile> {
		entries_under(self.entries(tree), root)
			.iter()
			.filter_map(|(path, object_id)| {
				Some(PackageSnapshotFile {
					path: path.strip_prefix(root).ok()?.to_path_buf(),
					contents: self.texts.get(object_id)?.clone(),
				})
			})
			.collect()
	}

	/// Return the text of each path that exists in `tree`.
	pub(crate) fn files_at(&self, tree: &str, paths: &[PathBuf]) -> BTreeMap<PathBuf, String> {
		let entries = self.entries(tree);

		paths
			.iter()
			.filter_map(|path| {
				let (path, object_id) = entry_at(entries, path)?;
				Some((path.clone(), self.texts.get(object_id)?.clone()))
			})
			.collect()
	}

	fn entries(&self, tree: &str) -> &[TreeEntry] {
		self.trees.get(tree).map_or(&[], Vec::as_slice)
	}
}

/// List every blob in `tree`, sorted by path. Submodule commits are left out.
pub(crate) fn read_tree_entries(repo_root: &Path, tree: &str) -> MonochangeResult<Vec<TreeEntry>> {
	let output = Command::new(git::git_binary())
		.current_dir(repo_root)
		.args(["-c", "core.quotepath=false", "ls-tree", "-r", tree])
		.output()
		.map_err(|error| MonochangeError::Io(format!("failed to run git ls-tree: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"git ls-tree failed: {}",
			String::from_utf8_lossy(&output.stderr).trim()
		)));
	}

	let stdout = String::from_utf8(output.stdout).map_err(|error| {
		MonochangeError::Discovery(format!("git ls-tree output is not valid utf-8: {error}"))
	})?;

	Ok(parse_tree_entries(&stdout))
}

/// Parse `<mode> <type> <id>\t<path>` lines.
fn parse_tree_entries(output: &str) -> Vec<TreeEntry> {
	let mut entries = output
		.lines()
		.filter_map(|line| {
			let (metadata, path) = line.split_once('\t')?;
			let (_, object_id) = metadata.split_once(" blob ")?;
			Some((PathBuf::from(path), object_id.to_string()))
		})
		.collect::<Vec<_>>();
	entries.sort_unstable();
	entries
}

/// Return the contiguous run of sorted `entries` below `root`.
pub(crate) fn entries_under<'a>(entries: &'a [TreeEntry], root: &Path) -> &'a [TreeEntry] {
	let start = entries.partition_point(|(path, _)| path.as_path() < root);
	let entries = entries.get(start..).unwrap_or_default();
	let end = entries.partition_point(|(path, _)| path.starts_with(root));

	entries.get(..end).unwrap_or_default()
}

/// Return the sorted entry for exactly `path`.
pub(crate) fn entry_at<'a>(entries: &'a [TreeEntry], path: &Path) -> Option<&'a TreeEntry> {
	let index = entries
		.binary_search_by(|(entry, _)| entry.as_path().cmp(path))
		.ok()?;

	entries.get(index)
}

#[cfg(test)]
#[path = "__tests__/git_snapshots_tests.rs"]
mod tests;
