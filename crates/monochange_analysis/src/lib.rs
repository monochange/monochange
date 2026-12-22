#![doc(
	html_logo_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-512.png",
	html_favicon_url = "https://raw.githubusercontent.com/monochange/monochange/main/assets/favicon.ico"
)]
#![forbid(clippy::indexing_slicing)]
//! <!-- {=monochangeAnalysisCrateDocs|trim|linePrefix:"//! ":true} -->
//! `monochange_analysis` orchestrates ecosystem-specific semantic analyzers over a git change frame.
//!
//! Reach for this crate when you want to turn a git diff frame into package-scoped semantic analyses and suggested changesets without moving ecosystem logic into one place.
//!
//! ## Why use it?
//!
//! - select the change frame to inspect with git-aware detection
//! - discover packages at both comparison endpoints and load before/after package snapshots
//! - dispatch to the right ecosystem analyzer and return structured semantic diffs for CLI, MCP, and CI automation
//!
//! ## Best for
//!
//! - suggesting changeset boundaries from pull-request or branch diffs
//! - feeding assistant workflows with structured semantic analyses
//! - sharing one analysis pipeline across every supported ecosystem
//!
//! ## Public entry points
//!
//! - `ChangeFrame::detect(root)` selects the git frame to analyze
//! - `analyze_changes(root, frame, config)` returns package analyses and suggested changesets
//! - `AnalysisSession::new(root, config)` caches package discovery by immutable Git tree while it analyzes several comparison frames
//!
//! Core contracts and semantic diff types live in `monochange_core`; ecosystem crates implement the analyzers.
//! <!-- {/monochangeAnalysisCrateDocs} -->

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;

#[cfg(feature = "cargo")]
use monochange_cargo::semantic_analyzer_with_settings as cargo_semantic_analyzer;
use monochange_config::apply_version_groups;
use monochange_config::load_workspace_configuration;
use monochange_core::CargoSemverChecksSettings;
use monochange_core::Ecosystem;
use monochange_core::EffectiveReleaseIdentity;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageAnalysisContext;
use monochange_core::PackagePathMatch;
use monochange_core::PackagePathMatcher;
use monochange_core::PackageRecord;
use monochange_core::SemanticAnalyzer;
use monochange_core::WorkspaceConfiguration;
use monochange_core::git;
use monochange_core::normalize_path;
use monochange_core::relative_to_root;
#[cfg(feature = "dart")]
use monochange_dart::semantic_analyzer as dart_semantic_analyzer;
#[cfg(feature = "deno")]
use monochange_deno::semantic_analyzer as deno_semantic_analyzer;
#[cfg(feature = "npm")]
use monochange_npm::semantic_analyzer_session as npm_semantic_analyzer;
use rayon::prelude::*;
use serde::Deserialize;
use serde::Serialize;
use walkdir::WalkDir;

const MAX_DISCOVERY_FILE_SIZE: usize = 4 * 1024 * 1024;

pub mod frame;
mod git_snapshots;

pub use frame::ChangeFrame;
pub use frame::FrameError;
pub use frame::PrEnvironment;
use git_snapshots::GitSnapshots;
use git_snapshots::MAX_SNAPSHOT_FILE_SIZE;
use git_snapshots::TreeEntry;
pub use monochange_core::AnalyzedFileChange;
pub use monochange_core::DetectionLevel;
pub use monochange_core::FileChangeKind;
pub use monochange_core::PackageSnapshot;
pub use monochange_core::PackageSnapshotFile;
pub use monochange_core::SemanticAnalysisCompleteness;
pub use monochange_core::SemanticAnalysisOutcome;
pub use monochange_core::SemanticAnalyzerEvidence;
pub use monochange_core::SemanticChange;
pub use monochange_core::SemanticChangeAssessment;
pub use monochange_core::SemanticChangeCategory;
pub use monochange_core::SemanticChangeKind;

/// Placeholder grouping configuration reserved for future lifecycle tooling.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GroupingThresholds {
	/// Maximum number of semantic changes to surface before callers may prefer summarization.
	pub max_detailed_changes: usize,
}

impl Default for GroupingThresholds {
	fn default() -> Self {
		Self {
			max_detailed_changes: 50,
		}
	}
}

/// Configuration for semantic change analysis.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AnalysisConfig {
	/// Requested detail level.
	pub detection_level: DetectionLevel,
	/// Reserved for future changeset-grouping helpers.
	pub thresholds: GroupingThresholds,
	/// Maximum number of package summaries a downstream caller wants to post-process.
	pub max_suggestions: usize,
}

impl Default for AnalysisConfig {
	fn default() -> Self {
		Self {
			detection_level: DetectionLevel::Signature,
			thresholds: GroupingThresholds::default(),
			max_suggestions: 10,
		}
	}
}

/// Semantic analysis for one package.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PackageChangeAnalysis {
	/// Preferred package id for display, using the configured package id when available.
	pub package_id: String,
	/// Underlying discovered package record id.
	pub package_record_id: String,
	/// Package manifest name.
	pub package_name: String,
	/// Package ecosystem.
	pub ecosystem: Ecosystem,
	/// Release identity resolved from the comparison endpoints.
	#[serde(default, skip_serializing)]
	pub release_identity: Option<EffectiveReleaseIdentity>,
	/// Analyzer id that produced the semantic diff.
	pub analyzer_id: Option<String>,
	/// Package-relative changed files.
	pub changed_files: Vec<PathBuf>,
	/// Structured semantic diffs.
	pub semantic_changes: Vec<SemanticChange>,
	/// Non-fatal package analysis warnings.
	pub warnings: Vec<String>,
}

/// Complete semantic analysis for the requested frame.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ChangeAnalysis {
	/// Frame analyzed.
	pub frame: ChangeFrame,
	/// Requested detail level.
	pub detection_level: DetectionLevel,
	/// Discovered workspace packages used for dependency propagation.
	#[serde(default, skip_serializing)]
	pub packages: Vec<PackageRecord>,
	/// Semantic diffs grouped by package id.
	pub package_analyses: BTreeMap<String, PackageChangeAnalysis>,
	/// Root-level warnings such as unmatched paths or missing analyzers.
	pub warnings: Vec<String>,
}

/// Explicit refs used for release-aware multi-frame semantic analysis.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseTrajectoryRefs {
	/// Release baseline ref, usually a workspace tag.
	pub release_ref: String,
	/// Default branch ref representing current `main`.
	pub main_ref: String,
	/// Head ref representing the current branch or PR head.
	pub head_ref: String,
}

/// Release-aware semantic analyses for three comparison frames.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseTrajectoryFrames {
	/// Semantic analysis between the last release baseline and current `main`.
	pub release_to_main: ChangeAnalysis,
	/// Semantic analysis between current `main` and the current head/branch.
	pub main_to_head: ChangeAnalysis,
	/// Semantic analysis between the last release baseline and the current head/branch.
	pub release_to_head: ChangeAnalysis,
}

/// Raw multi-frame semantic evidence for release-aware compatibility reasoning.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReleaseTrajectoryAnalysis {
	/// Resolved refs used for the three comparison frames.
	pub refs: ReleaseTrajectoryRefs,
	/// Per-frame semantic analyses.
	pub frames: ReleaseTrajectoryFrames,
	/// Root-level warnings about baseline resolution.
	pub warnings: Vec<String>,
}

#[derive(Default)]
struct AnalyzerRegistry {
	analyzers: Vec<Box<dyn SemanticAnalyzer>>,
}

impl AnalyzerRegistry {
	fn new(cargo_semver_checks: CargoSemverChecksSettings) -> Self {
		let analyzers: Vec<Box<dyn SemanticAnalyzer>> = vec![
			#[cfg(feature = "cargo")]
			Box::new(cargo_semantic_analyzer(cargo_semver_checks)),
			#[cfg(feature = "npm")]
			Box::new(npm_semantic_analyzer()),
			#[cfg(feature = "deno")]
			Box::new(deno_semantic_analyzer()),
			#[cfg(feature = "dart")]
			Box::new(dart_semantic_analyzer()),
		];

		Self { analyzers }
	}

	fn analyzer_for(&self, package: &PackageRecord) -> Option<&dyn SemanticAnalyzer> {
		self.analyzers
			.iter()
			.find(|analyzer| analyzer.applies_to(package))
			.map(AsRef::as_ref)
	}
}

#[derive(Debug, Clone)]
struct SnapshotTargets {
	before: SnapshotTarget,
	after: SnapshotTarget,
}

#[derive(Debug, Clone)]
enum SnapshotTarget {
	GitRevision(String),
	WorkingTree,
	GitIndex,
}

/// One side of a comparison and the immutable label its snapshots carry. For
/// Git revisions the label is the tree id.
#[derive(Debug, Clone, Copy)]
struct SnapshotSide<'a> {
	target: &'a SnapshotTarget,
	label: &'a str,
}

#[derive(Debug, Clone)]
struct AnalysisWorkspace {
	cargo_semver_checks: CargoSemverChecksSettings,
	packages: Vec<PackageRecord>,
	release_identities: BTreeMap<String, EffectiveReleaseIdentity>,
	path_matchers: BTreeMap<String, PackagePathMatcher>,
	workspace_path_matchers: BTreeMap<String, Arc<PackagePathMatcher>>,
	workspace_path_matcher: Arc<PackagePathMatcher>,
	warnings: Vec<String>,
}

/// Reusable package discovery and analyzer state for several change frames.
#[non_exhaustive]
pub struct AnalysisSession {
	repo_root: PathBuf,
	configuration: WorkspaceConfiguration,
	workspace: std::sync::OnceLock<AnalysisWorkspace>,
	workspace_cache: Mutex<BTreeMap<String, AnalysisWorkspace>>,
	tree_fingerprints: Mutex<BTreeMap<String, String>>,
	tree_cache: Mutex<BTreeMap<String, String>>,
	tree_entries_cache: Mutex<BTreeMap<String, Vec<(PathBuf, String)>>>,
	snapshot_cache: Mutex<BTreeMap<(String, String), PackageSnapshot>>,
	registry: AnalyzerRegistry,
	config: AnalysisConfig,
	package_filter: Option<Vec<String>>,
}

impl AnalysisSession {
	/// Validate workspace configuration and prepare a reusable analysis session.
	///
	/// Working-tree package discovery is deferred until a frame actually targets
	/// the working tree, while Git revision discovery caches workspaces by their
	/// discovery-manifest blob fingerprint so commits that only change source
	/// files share one discovery pass.
	///
	/// # Errors
	///
	/// Returns an error if workspace configuration loading fails.
	pub fn new(repo_root: &Path, config: AnalysisConfig) -> MonochangeResult<Self> {
		let repo_root = normalize_path(repo_root);
		let configuration = load_workspace_configuration(&repo_root)?;
		Ok(Self::new_with_configuration(
			&repo_root,
			configuration,
			config,
		))
	}

	/// Prepare a reusable analysis session using an already-loaded workspace configuration.
	#[must_use]
	pub fn new_with_configuration(
		repo_root: &Path,
		configuration: WorkspaceConfiguration,
		config: AnalysisConfig,
	) -> Self {
		let repo_root = normalize_path(repo_root);
		let registry = AnalyzerRegistry::new(configuration.cargo.semver_checks.clone());

		Self {
			repo_root,
			configuration,
			workspace: std::sync::OnceLock::new(),
			workspace_cache: Mutex::new(BTreeMap::new()),
			tree_fingerprints: Mutex::new(BTreeMap::new()),
			tree_cache: Mutex::new(BTreeMap::new()),
			tree_entries_cache: Mutex::new(BTreeMap::new()),
			snapshot_cache: Mutex::new(BTreeMap::new()),
			registry,
			config,
			package_filter: None,
		}
	}

	/// Restrict analysis to matching package ids (configured id or record id).
	#[must_use]
	pub fn with_package_filter(mut self, package_filter: Option<Vec<String>>) -> Self {
		self.package_filter = package_filter;
		self
	}

	/// Analyze one frame and reuse discovery for Git trees seen by this session.
	///
	/// # Errors
	///
	/// Returns an error if git inspection, snapshot capture, or an analyzer fails.
	pub fn analyze(&self, frame: &ChangeFrame) -> MonochangeResult<ChangeAnalysis> {
		analyze_changes_in_session(self, frame)
	}

	fn preload_git_trees(&self, revisions: &[&str]) -> MonochangeResult<()> {
		let missing: Vec<&str> = {
			let cache = self.tree_cache.lock().map_err(|_| {
				MonochangeError::Discovery("git tree cache was poisoned".to_string())
			})?;
			let mut deduped = Vec::new();
			for &rev in revisions {
				if !cache.contains_key(rev) && !deduped.contains(&rev) {
					deduped.push(rev);
				}
			}
			deduped
		};

		if missing.len() <= 1 {
			return Ok(());
		}

		let objects: Vec<String> = missing
			.iter()
			.map(|revision| format!("{revision}^{{tree}}"))
			.collect();
		let mut cmd = Command::new(git::git_binary());
		cmd.current_dir(&self.repo_root).arg("rev-parse");
		for object in &objects {
			cmd.arg(object);
		}
		if let Ok(output) = cmd.output()
			&& output.status.success()
			&& let Ok(stdout) = String::from_utf8(output.stdout)
		{
			let lines: Vec<&str> = stdout
				.lines()
				.map(str::trim)
				.filter(|l| !l.is_empty())
				.collect();
			if lines.len() == missing.len()
				&& let Ok(mut cache) = self.tree_cache.lock()
			{
				for (rev, oid) in missing.into_iter().zip(lines) {
					cache.insert(rev.to_string(), oid.to_string());
				}
			}
		}

		Ok(())
	}

	fn git_tree_object_cached(&self, revision: &str) -> MonochangeResult<String> {
		if let Ok(cache) = self.tree_cache.lock()
			&& let Some(tree) = cache.get(revision)
		{
			return Ok(tree.clone());
		}

		let tree = git_tree_object(&self.repo_root, revision)?;
		if let Ok(mut cache) = self.tree_cache.lock() {
			cache.insert(revision.to_string(), tree.clone());
		}
		Ok(tree)
	}

	fn snapshot_label_cached(&self, target: &SnapshotTarget) -> MonochangeResult<String> {
		match target {
			SnapshotTarget::GitRevision(revision) => self.git_tree_object_cached(revision),
			SnapshotTarget::WorkingTree | SnapshotTarget::GitIndex => {
				snapshot_label(&self.repo_root, target)
			}
		}
	}

	/// Return the blobs of a tree, sorted by path.
	fn tree_entries(&self, tree: &str) -> MonochangeResult<Vec<TreeEntry>> {
		if let Ok(cache) = self.tree_entries_cache.lock()
			&& let Some(entries) = cache.get(tree)
		{
			return Ok(entries.clone());
		}

		let entries = git_snapshots::read_tree_entries(&self.repo_root, tree)?;
		if let Ok(mut cache) = self.tree_entries_cache.lock() {
			cache.insert(tree.to_string(), entries.clone());
		}
		Ok(entries)
	}

	/// Load every blob the comparison needs up front, so packages analyzed in
	/// parallel share one git process instead of starting two each. Packages
	/// whose snapshot this session already has are left out.
	fn read_git_snapshots(
		&self,
		packages: &[&PackageRecord],
		changed_paths: &BTreeMap<String, Vec<(PathBuf, PathBuf)>>,
		sides: [SnapshotSide<'_>; 2],
	) -> MonochangeResult<GitSnapshots> {
		let trees = sides
			.iter()
			.filter(|side| matches!(side.target, SnapshotTarget::GitRevision(_)))
			.map(|side| side.label)
			.collect::<BTreeSet<_>>()
			.into_par_iter()
			.map(|tree| Ok((tree.to_string(), self.tree_entries(tree)?)))
			.collect::<MonochangeResult<BTreeMap<_, _>>>()?;
		let mut object_ids = BTreeSet::new();

		for (tree, entries) in &trees {
			for package in packages {
				if self.cached_snapshot(tree, package).is_none()
					&& let Some(root) = package_root_relative(&self.repo_root, package)
				{
					object_ids.extend(git_snapshots::entries_under(entries, &root));
				}

				let changed_files = changed_paths.get(&package.id).into_iter().flatten();
				object_ids.extend(
					changed_files.filter_map(|(path, _)| git_snapshots::entry_at(entries, path)),
				);
			}
		}

		let object_ids = object_ids
			.into_iter()
			.map(|(_, object_id)| object_id.clone())
			.collect::<Vec<_>>();
		GitSnapshots::read(&self.repo_root, trees, object_ids)
	}

	fn cached_snapshot(&self, label: &str, package: &PackageRecord) -> Option<PackageSnapshot> {
		let key = (label.to_string(), package.id.clone());

		self.snapshot_cache.lock().ok()?.get(&key).cloned()
	}

	fn snapshot_package(
		&self,
		package: &PackageRecord,
		package_root: &Path,
		side: SnapshotSide<'_>,
		git_files: &GitSnapshots,
	) -> MonochangeResult<PackageSnapshot> {
		if let Some(snapshot) = self.cached_snapshot(side.label, package) {
			return Ok(snapshot);
		}

		let files = match side.target {
			SnapshotTarget::WorkingTree => {
				snapshot_files_from_working_tree(&self.repo_root, package_root)?
			}
			SnapshotTarget::GitRevision(_) => git_files.files_under(side.label, package_root),
			SnapshotTarget::GitIndex => snapshot_files_from_index(&self.repo_root, package_root)?,
		};
		let snapshot = PackageSnapshot {
			label: side.label.to_string(),
			files,
		};

		if let Ok(mut cache) = self.snapshot_cache.lock() {
			cache.insert(
				(side.label.to_string(), package.id.clone()),
				snapshot.clone(),
			);
		}
		Ok(snapshot)
	}

	fn read_text_files(
		&self,
		side: SnapshotSide<'_>,
		git_files: &GitSnapshots,
		paths: &[PathBuf],
	) -> MonochangeResult<BTreeMap<PathBuf, String>> {
		match side.target {
			SnapshotTarget::WorkingTree => {
				Ok(paths
					.iter()
					.filter_map(|path| {
						let contents = read_working_tree_text(&self.repo_root.join(path))?;
						Some((path.clone(), contents))
					})
					.collect())
			}
			SnapshotTarget::GitRevision(_) => Ok(git_files.files_at(side.label, paths)),
			SnapshotTarget::GitIndex => {
				let files = build_git_object_snapshot_files_with_limit(
					&self.repo_root,
					Path::new(""),
					":",
					paths,
					MAX_SNAPSHOT_FILE_SIZE,
				)?;

				Ok(files
					.into_iter()
					.map(|file| (file.path, file.contents))
					.collect())
			}
		}
	}

	/// Return the discovered packages of a revision this session already saw.
	fn known_workspace(&self, revision: &str) -> Option<AnalysisWorkspace> {
		let tree = self.git_tree_object_cached(revision).ok()?;
		let fingerprint = self.tree_fingerprints.lock().ok()?.get(&tree).cloned()?;

		self.workspace_cache.lock().ok()?.get(&fingerprint).cloned()
	}

	fn working_tree_workspace(&self) -> MonochangeResult<AnalysisWorkspace> {
		if let Some(workspace) = self.workspace.get() {
			return Ok(workspace.clone());
		}

		let workspace =
			discover_analysis_workspace_with_configuration(&self.repo_root, &self.configuration)?;
		let _ = self.workspace.set(workspace.clone());
		Ok(workspace)
	}

	fn workspace_for_target(&self, target: &SnapshotTarget) -> MonochangeResult<AnalysisWorkspace> {
		match target {
			SnapshotTarget::WorkingTree => self.working_tree_workspace(),
			SnapshotTarget::GitRevision(revision) => {
				let tree = self.git_tree_object_cached(revision)?;
				if let Some(workspace) = self.known_workspace(revision) {
					return Ok(workspace);
				}

				let entries = self.tree_entries(&tree)?;
				let (fingerprint, discovery_entries) = git_discovery_manifest_fingerprint(&entries);

				{
					let cache = self.workspace_cache.lock().map_err(|_| {
						MonochangeError::Discovery(
							"package-discovery workspace cache was poisoned".to_string(),
						)
					})?;
					if let Some(workspace) = cache.get(&fingerprint) {
						let cloned = workspace.clone();
						drop(cache);
						if let Ok(mut fps) = self.tree_fingerprints.lock() {
							fps.insert(tree, fingerprint);
						}
						return Ok(cloned);
					}
				}

				let workspace = discover_analysis_workspace_from_revision_entries(
					&self.repo_root,
					&discovery_entries,
				)?;
				let mut cache = self.workspace_cache.lock().map_err(|_| {
					MonochangeError::Discovery(
						"package-discovery workspace cache was poisoned".to_string(),
					)
				})?;
				cache.insert(fingerprint.clone(), workspace.clone());
				drop(cache);
				if let Ok(mut fps) = self.tree_fingerprints.lock() {
					fps.insert(tree, fingerprint);
				}
				Ok(workspace)
			}
			SnapshotTarget::GitIndex => {
				discover_analysis_workspace_from_snapshot(&self.repo_root, target)
			}
		}
	}
}

fn git_tree_object(repo_root: &Path, revision: &str) -> MonochangeResult<String> {
	let object = format!("{revision}^{{tree}}");
	let output = Command::new(git::git_binary())
		.current_dir(repo_root)
		.args(["rev-parse", "--verify", &object])
		.output()
		.map_err(|error| {
			MonochangeError::Discovery(format!("failed to resolve git tree `{object}`: {error}"))
		})?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"failed to resolve git tree `{object}`: {}",
			String::from_utf8_lossy(&output.stderr).trim()
		)));
	}

	String::from_utf8(output.stdout)
		.map(|value| value.trim().to_string())
		// patch-coverage:ignore-start -- `git rev-parse` emits an ASCII object id; invalid output requires replacing Git itself.
		.map_err(|error| {
			MonochangeError::Discovery(format!("git tree `{object}` is not valid utf-8: {error}"))
		})
	// patch-coverage:ignore-end
}

/// Analyze changes for the requested frame.
///
/// # Errors
///
/// Returns an error if workspace discovery, git inspection, or analyzer
/// execution fails.
pub fn analyze_changes(
	repo_root: &Path,
	frame: &ChangeFrame,
	config: &AnalysisConfig,
) -> MonochangeResult<ChangeAnalysis> {
	AnalysisSession::new(repo_root, config.clone())?.analyze(frame)
}

fn revision_matches_working_tree_discovery_files(repo_root: &Path, revision: &str) -> bool {
	let (diff_res, untracked_res) = std::thread::scope(|scope| {
		let untracked_handle = scope.spawn(|| {
			Command::new(git::git_binary())
				.current_dir(repo_root)
				.args([
					"-c",
					"core.quotepath=false",
					"ls-files",
					"--others",
					"--exclude-standard",
				])
				.output()
		});
		let diff_output = Command::new(git::git_binary())
			.current_dir(repo_root)
			.args([
				"-c",
				"core.quotepath=false",
				"diff",
				"--name-only",
				revision,
			])
			.output();
		let untracked_output = untracked_handle.join().ok();
		(diff_output, untracked_output)
	});

	let Ok(diff_output) = diff_res else {
		return false;
	};
	let Some(Ok(untracked_output)) = untracked_res else {
		return false;
	};
	if !diff_output.status.success() || !untracked_output.status.success() {
		return false;
	}

	let Ok(diff_stdout) = std::str::from_utf8(&diff_output.stdout) else {
		return false;
	};
	if diff_stdout
		.lines()
		.any(|line| !line.is_empty() && is_discovery_file(Path::new(line)))
	{
		return false;
	}

	let Ok(untracked_stdout) = std::str::from_utf8(&untracked_output.stdout) else {
		return false;
	};
	!untracked_stdout
		.lines()
		.any(|line| !line.is_empty() && is_discovery_file(Path::new(line)))
}

fn analyze_changes_in_session(
	session: &AnalysisSession,
	frame: &ChangeFrame,
) -> MonochangeResult<ChangeAnalysis> {
	let targets = resolve_snapshot_targets(&session.repo_root, frame)?;
	let (changed_paths, workspace) = match (&targets.before, &targets.after) {
		(SnapshotTarget::GitRevision(before_rev), SnapshotTarget::GitRevision(after_rev)) => {
			let _ = session.preload_git_trees(&[before_rev.as_str(), after_rev.as_str()]);
			let known_before = session.known_workspace(before_rev);
			let known_after = session.known_workspace(after_rev);
			let (changed_paths_res, matches_working_tree) = std::thread::scope(|scope| {
				let changed_handle = scope.spawn(|| frame.changed_files(&session.repo_root));
				let matches_wt = known_before.is_none()
					&& known_after.is_none()
					&& revision_matches_working_tree_discovery_files(
						&session.repo_root,
						before_rev,
					);
				let changed_paths = changed_handle.join().unwrap_or_else(|_| {
					Err(FrameError::Git(
						"changed_files discovery worker panicked".to_string(),
					))
				});
				(changed_paths, matches_wt)
			});
			let changed_paths = changed_paths_res?;
			let discovery_changed = changed_paths.iter().any(|path| is_discovery_file(path));
			// Without manifest changes both sides discover the same packages.
			let reusable_after = known_after.filter(|_| !discovery_changed);
			let before_workspace = if let Some(workspace) = known_before.or(reusable_after) {
				workspace
			} else if matches_working_tree {
				session.working_tree_workspace()?
			} else {
				session.workspace_for_target(&targets.before)?
			};
			let workspace = if discovery_changed {
				let after_workspace = session.workspace_for_target(&targets.after)?;
				merge_analysis_workspaces(before_workspace, after_workspace)
			} else {
				before_workspace
			};
			(changed_paths, workspace)
		}
		(SnapshotTarget::GitRevision(before_rev), SnapshotTarget::WorkingTree) => {
			let (changed_paths_res, after_workspace_res) = std::thread::scope(|scope| {
				let changed_handle = scope.spawn(|| frame.changed_files(&session.repo_root));
				let after_workspace = session.working_tree_workspace();
				let changed_paths = changed_handle.join().unwrap_or_else(|_| {
					Err(FrameError::Git(
						"changed_files discovery worker panicked".to_string(),
					))
				});
				(changed_paths, after_workspace)
			});
			let changed_paths = changed_paths_res?;
			let after_workspace = after_workspace_res?;
			let discovery_changed = changed_paths.iter().any(|path| is_discovery_file(path));
			let workspace = if !discovery_changed
				&& (before_rev == "HEAD"
					|| revision_matches_working_tree_discovery_files(
						&session.repo_root,
						before_rev,
					)) {
				after_workspace
			} else {
				let before_workspace = session.workspace_for_target(&targets.before)?;
				merge_analysis_workspaces(before_workspace, after_workspace)
			};
			(changed_paths, workspace)
		}
		_ => {
			let (changed_paths_res, before_workspace_res) = std::thread::scope(|scope| {
				let changed_handle = scope.spawn(|| frame.changed_files(&session.repo_root));
				let before_workspace = session.workspace_for_target(&targets.before);
				let changed_paths = changed_handle.join().unwrap_or_else(|_| {
					Err(FrameError::Git(
						"changed_files discovery worker panicked".to_string(),
					))
				});
				(changed_paths, before_workspace)
			});
			let changed_paths = changed_paths_res?;
			let before_workspace = before_workspace_res?;
			let after_workspace = session.workspace_for_target(&targets.after)?;
			let workspace = merge_analysis_workspaces(before_workspace, after_workspace);
			(changed_paths, workspace)
		}
	};
	let changed_paths = changed_paths
		.into_iter()
		.filter(|path| workspace.workspace_path_matcher.classify(path) != PackagePathMatch::Ignored)
		.collect::<Vec<_>>();
	let mut warnings = workspace.warnings.clone();
	let (package_changed_paths, matched_paths) = match_package_changed_paths(
		&session.repo_root,
		&workspace.packages,
		&workspace.path_matchers,
		&workspace.workspace_path_matchers,
		&changed_paths,
		session.package_filter.as_deref(),
	);

	for path in changed_paths {
		if !matched_paths.contains(&path) {
			warnings.push(format!(
				"changed path `{}` did not match any configured package",
				path.display()
			));
		}
	}

	let packages_to_analyze: Vec<&PackageRecord> = workspace
		.packages
		.iter()
		.filter(|package| package_changed_paths.contains_key(&package.id))
		.collect();

	if packages_to_analyze.is_empty() {
		return Ok(ChangeAnalysis {
			frame: frame.clone(),
			detection_level: session.config.detection_level,
			packages: workspace.packages,
			package_analyses: BTreeMap::new(),
			warnings,
		});
	}

	// Snapshot labels depend only on the target, so resolve them once instead
	// of per package; a working-tree label stages the whole tree, and staging
	// it for every package would repeat identical work N times.
	let (before_label_res, after_label_res) = std::thread::scope(|scope| {
		let before_handle = scope.spawn(|| session.snapshot_label_cached(&targets.before));
		let after_label = session.snapshot_label_cached(&targets.after);
		let before_label = before_handle.join().unwrap_or_else(|_| {
			Err(MonochangeError::Discovery(
				"before snapshot label worker panicked".to_string(),
			))
		});
		(before_label, after_label)
	});
	let before_label = before_label_res?;
	let after_label = after_label_res?;
	let before = SnapshotSide {
		target: &targets.before,
		label: &before_label,
	};
	let after = SnapshotSide {
		target: &targets.after,
		label: &after_label,
	};
	let git_files = session.read_git_snapshots(
		&packages_to_analyze,
		&package_changed_paths,
		[before, after],
	)?;

	// Package analyses run in parallel: each one captures snapshots and may
	// spawn a per-ecosystem analyzer subprocess, which is exactly the work
	// worth spreading across cores. `par_iter` keeps result order, so the
	// analysis stays deterministic.
	let analyses = packages_to_analyze
		.par_iter()
		.map(|package| {
			analyze_package_in_session(
				session,
				&workspace,
				package,
				package_changed_paths
					.get(&package.id)
					.expect("filter guarantees the package has inputs"),
				(before, after),
				&git_files,
			)
		})
		.collect::<MonochangeResult<Vec<_>>>()?;

	let mut package_analyses = BTreeMap::new();
	for analysis in analyses {
		let package_id = analysis.package_id.clone();
		package_analyses.insert(package_id, analysis);
	}

	Ok(ChangeAnalysis {
		frame: frame.clone(),
		detection_level: session.config.detection_level,
		packages: workspace.packages,
		package_analyses,
		warnings,
	})
}

/// Capture both snapshots and run the package's semantic analyzer.
///
/// Called from a rayon worker, so everything it touches is shared state that
/// must stay `Sync`; the snapshots and analysis result are worker-local.
fn analyze_package_in_session(
	session: &AnalysisSession,
	workspace: &AnalysisWorkspace,
	package: &PackageRecord,
	matched_changed_paths: &[(PathBuf, PathBuf)],
	(before, after): (SnapshotSide<'_>, SnapshotSide<'_>),
	git_files: &GitSnapshots,
) -> MonochangeResult<PackageChangeAnalysis> {
	let package_root = package_root_relative(&session.repo_root, package)
		.expect("analyzed packages should have a repository-relative root");
	let package_matcher = workspace.path_matchers.get(&package.id);
	let workspace_matcher = workspace
		.workspace_path_matchers
		.get(&package.id)
		.unwrap_or(&workspace.workspace_path_matcher);
	let (before_res, after_res) = rayon::join(
		|| session.snapshot_package(package, &package_root, before, git_files),
		|| session.snapshot_package(package, &package_root, after, git_files),
	);
	let mut before_snapshot = before_res?;
	let mut after_snapshot = after_res?;
	let changed_files = build_analyzed_file_changes_from_snapshots(
		session,
		&package_root,
		matched_changed_paths,
		(before, &before_snapshot),
		(after, &after_snapshot),
		git_files,
	)?;
	let lifecycle_change = package_lifecycle_change(package, &before_snapshot, &after_snapshot);
	filter_snapshot_files(
		&mut before_snapshot,
		&package_root,
		workspace_matcher,
		package_matcher,
	);
	filter_snapshot_files(
		&mut after_snapshot,
		&package_root,
		workspace_matcher,
		package_matcher,
	);

	let package_id = preferred_package_id(package);
	let package_changed_files = changed_files
		.iter()
		.map(|file| file.package_path.clone())
		.collect::<Vec<_>>();

	let analyzer = session.registry.analyzer_for(package).expect(
		"semantic analyzer registry should cover all discovered ecosystems when all default features are enabled",
	);

	let context = PackageAnalysisContext {
		repo_root: &session.repo_root,
		package,
		detection_level: session.config.detection_level,
		changed_files: &changed_files,
		before_snapshot: Some(&before_snapshot),
		after_snapshot: Some(&after_snapshot),
	};
	let mut result = analyzer.analyze_package(&context)?;

	if let Some(lifecycle_change) = lifecycle_change {
		result.semantic_changes.push(lifecycle_change);
	}

	let release_identity = workspace.release_identities.get(&package_id).cloned();
	Ok(PackageChangeAnalysis {
		package_id,
		package_record_id: package.id.clone(),
		package_name: package.name.clone(),
		ecosystem: package.ecosystem,
		release_identity,
		analyzer_id: Some(result.analyzer_id),
		changed_files: package_changed_files,
		semantic_changes: result.semantic_changes,
		warnings: result.warnings,
	})
}

fn package_lifecycle_change(
	package: &PackageRecord,
	before: &PackageSnapshot,
	after: &PackageSnapshot,
) -> Option<SemanticChange> {
	let manifest_path = package.manifest_path.file_name().map(PathBuf::from)?;
	let before_has_manifest = before.files.iter().any(|file| file.path == manifest_path);
	let after_has_manifest = after.files.iter().any(|file| file.path == manifest_path);

	let kind = match (before_has_manifest, after_has_manifest) {
		(true, false) => SemanticChangeKind::Removed,
		(false, true) => SemanticChangeKind::Added,
		_ => return None,
	};

	let descriptor = format!("{} package `{}`", package.ecosystem, package.name);

	let summary = match kind {
		SemanticChangeKind::Added => format!("added {descriptor}"),
		SemanticChangeKind::Removed => format!("removed {descriptor}"),
		// patch-coverage:ignore-start -- the match above constructs only added or removed lifecycle changes.
		_ => return None,
		// patch-coverage:ignore-end
	};

	let mut change = SemanticChange::new(
		SemanticChangeCategory::Package,
		kind,
		"package",
		package.name.clone(),
		summary,
		manifest_path,
	);
	change.before_signature = before_has_manifest.then(|| descriptor.clone());
	change.after_signature = after_has_manifest.then_some(descriptor);
	Some(change)
}

/// Analyze three release-aware semantic frames using explicit refs.
///
/// # Errors
///
/// Returns an error if any frame analysis or ref resolution fails.
pub fn analyze_release_trajectory_for_refs(
	repo_root: &Path,
	refs: &ReleaseTrajectoryRefs,
	config: &AnalysisConfig,
) -> MonochangeResult<ReleaseTrajectoryAnalysis> {
	// One session across the three ranges: shared refs resolve to the same
	// trees, so the session's workspace cache discovers each tree once
	// instead of re-running discovery per range.
	let session = AnalysisSession::new(repo_root, config.clone())?;
	analyze_release_trajectory_for_refs_in_session(&session, refs)
}

/// Analyze three release-aware semantic frames using an existing [`AnalysisSession`].
///
/// # Errors
///
/// Returns an error if any frame analysis or ref resolution fails.
pub fn analyze_release_trajectory_for_refs_in_session(
	session: &AnalysisSession,
	refs: &ReleaseTrajectoryRefs,
) -> MonochangeResult<ReleaseTrajectoryAnalysis> {
	let release_to_main =
		analyze_custom_range_in_session(session, &refs.release_ref, &refs.main_ref)?;
	let main_to_head = analyze_custom_range_in_session(session, &refs.main_ref, &refs.head_ref)?;
	let release_to_head =
		analyze_custom_range_in_session(session, &refs.release_ref, &refs.head_ref)?;
	let mut warnings = Vec::new();

	if refs.main_ref == refs.head_ref {
		warnings.push(
			"release trajectory head matches main; `main_to_head` only reflects changes currently on the default branch"
				.to_string(),
		);
	}

	Ok(ReleaseTrajectoryAnalysis {
		refs: refs.clone(),
		frames: ReleaseTrajectoryFrames {
			release_to_main,
			main_to_head,
			release_to_head,
		},
		warnings,
	})
}

/// Analyze three release-aware semantic frames using the latest workspace tag,
/// the detected default branch, and the current branch.
///
/// # Errors
///
/// Returns an error if release-baseline or branch resolution fails.
pub async fn analyze_release_trajectory(
	repo_root: &Path,
	config: &AnalysisConfig,
) -> MonochangeResult<ReleaseTrajectoryAnalysis> {
	let repo_root = normalize_path(repo_root);
	let refs = ReleaseTrajectoryRefs {
		release_ref: latest_workspace_release_tag(&repo_root).await?,
		main_ref: default_branch_ref(&repo_root)?,
		head_ref: git::git_current_branch(&repo_root).await?,
	};

	analyze_release_trajectory_for_refs(&repo_root, &refs, config)
}

fn analyze_custom_range_in_session(
	session: &AnalysisSession,
	base: &str,
	head: &str,
) -> MonochangeResult<ChangeAnalysis> {
	session.analyze(&ChangeFrame::CustomRange {
		base: base.to_string(),
		head: head.to_string(),
	})
}

fn preferred_package_id(package: &PackageRecord) -> String {
	package
		.metadata
		.get("config_id")
		.cloned()
		.unwrap_or_else(|| package.id.clone())
}

async fn latest_workspace_release_tag(repo_root: &Path) -> MonochangeResult<String> {
	let output = git::git_command_output(repo_root, &["tag", "--list", "--sort=-v:refname"])
		.await
		.map_err(|error| MonochangeError::Io(format!("failed to list git tags: {error}")))?;

	if !output.status.success() {
		return Err(MonochangeError::Config(format!(
			"failed to list git tags: {}",
			git::git_error_detail(&output)
		)));
	}

	String::from_utf8_lossy(&output.stdout)
		.lines()
		.map(str::trim)
		.find(|tag| tag.starts_with('v') && !tag.contains('/'))
		.map(ToString::to_string)
		.ok_or_else(|| {
			MonochangeError::Config(
				"failed to resolve a workspace release baseline from git tags".to_string(),
			)
		})
}

fn default_branch_ref(repo_root: &Path) -> MonochangeResult<String> {
	frame::default_branch_name(repo_root).map_err(Into::into)
}

fn discover_analysis_workspace(root: &Path) -> MonochangeResult<AnalysisWorkspace> {
	let configuration = load_workspace_configuration(root)?;
	discover_analysis_workspace_with_configuration(root, &configuration)
}

fn discover_analysis_workspace_with_configuration(
	root: &Path,
	configuration: &WorkspaceConfiguration,
) -> MonochangeResult<AnalysisWorkspace> {
	let configured_ecosystems: Option<BTreeSet<Ecosystem>> = if configuration.packages.is_empty() {
		None
	} else {
		Some(
			configuration
				.packages
				.iter()
				.map(|package| Ecosystem::from(package.package_type))
				.collect(),
		)
	};
	let should_discover = |ecosystem: Ecosystem| {
		configured_ecosystems
			.as_ref()
			.is_none_or(|ecosystems| ecosystems.contains(&ecosystem))
	};

	let mut packages = Vec::new();
	let mut warnings = Vec::new();

	type EcosystemDiscoveryFn = fn(&Path) -> MonochangeResult<monochange_core::AdapterDiscovery>;
	let mut tasks: Vec<EcosystemDiscoveryFn> = Vec::new();

	#[cfg(feature = "cargo")]
	if should_discover(Ecosystem::Cargo) {
		if configuration.packages.is_empty() {
			tasks.push(monochange_cargo::discover_cargo_packages);
		} else {
			let cargo_paths: Vec<PathBuf> = configuration
				.packages
				.iter()
				.filter(|package| package.package_type == monochange_core::PackageType::Cargo)
				.map(|package| root.join(&package.path))
				.filter(|path| path.join(monochange_cargo::CARGO_MANIFEST_FILE).is_file())
				.collect();
			if !cargo_paths.is_empty() {
				let loaded = monochange_cargo::load_configured_cargo_packages(root, &cargo_paths)?;
				packages.extend(loaded.into_iter().flatten());
			}
		}
	}
	#[cfg(feature = "npm")]
	if should_discover(Ecosystem::Npm) {
		if configuration.packages.is_empty() {
			tasks.push(monochange_npm::discover_npm_packages);
		} else {
			let npm_paths: Vec<PathBuf> = configuration
				.packages
				.iter()
				.filter(|package| package.package_type == monochange_core::PackageType::Npm)
				.map(|package| root.join(&package.path))
				.filter(|path| path.join(monochange_npm::PACKAGE_JSON_FILE).is_file())
				.collect();
			if !npm_paths.is_empty() {
				let loaded = monochange_npm::load_configured_npm_packages(root, &npm_paths)?;
				packages.extend(loaded.into_iter().flatten());
			}
		}
	}
	#[cfg(feature = "deno")]
	if should_discover(Ecosystem::Deno) {
		tasks.push(monochange_deno::discover_deno_packages);
	}
	#[cfg(feature = "dart")]
	if should_discover(Ecosystem::Dart) {
		if configuration.packages.is_empty() {
			tasks.push(monochange_dart::discover_dart_packages);
		} else {
			let dart_paths: Vec<PathBuf> = configuration
				.packages
				.iter()
				.filter(|package| package.package_type == monochange_core::PackageType::Dart)
				.map(|package| root.join(&package.path))
				.filter(|path| path.join(monochange_dart::PUBSPEC_FILE).is_file())
				.collect();
			if !dart_paths.is_empty() {
				let loaded = monochange_dart::load_configured_dart_packages(root, &dart_paths)?;
				packages.extend(loaded.into_iter().flatten());
			}
		}
	}

	if tasks.len() <= 1 {
		for discover in tasks {
			let discovery = discover(root)?;
			warnings.extend(discovery.warnings);
			packages.extend(discovery.packages);
		}
	} else {
		let results: Vec<MonochangeResult<monochange_core::AdapterDiscovery>> =
			std::thread::scope(|scope| {
				let handles: Vec<_> = tasks
					.into_iter()
					.map(|discover| scope.spawn(move || discover(root)))
					.collect();
				handles
					.into_iter()
					.map(|handle| {
						handle.join().unwrap_or_else(|_| {
							Err(MonochangeError::Discovery(
								"analysis ecosystem discovery worker panicked".to_string(),
							))
						})
					})
					.collect()
			});
		for result in results {
			let discovery = result?;
			warnings.extend(discovery.warnings);
			packages.extend(discovery.packages);
		}
	}

	normalize_package_ids(root, &mut packages);
	packages.sort_by(|left, right| left.id.cmp(&right.id));
	packages.dedup_by(|left, right| left.id == right.id);

	let (_, version_group_warnings) = apply_version_groups(&mut packages, configuration)?;
	warnings.extend(version_group_warnings);

	if !configuration.packages.is_empty() {
		packages.retain(|package| package.metadata.contains_key("config_id"));
	} // patch-coverage:ignore-start patch-coverage:ignore-end -- configured-package filtering is exercised by every configured analysis fixture; llvm-cov attributes the closing brace inconsistently.

	let workspace_path_matcher = Arc::new(PackagePathMatcher::new(
		"workspace",
		Path::new(""),
		&[],
		&configuration.changesets.affected.ignored_paths,
	));
	let workspace_path_matchers = packages
		.iter()
		.map(|package| (package.id.clone(), Arc::clone(&workspace_path_matcher)))
		.collect();
	let path_matchers = packages
		.iter()
		.filter_map(|package| {
			let config_id = package.metadata.get("config_id")?;
			let definition = configuration.package_by_id(config_id)?;
			Some((
				package.id.clone(),
				PackagePathMatcher::new(
					config_id,
					&definition.path,
					&definition.additional_paths,
					&definition.ignored_paths,
				),
			))
		})
		.collect();
	let release_identities = packages
		.iter()
		.filter_map(|package| {
			let package_id = preferred_package_id(package);
			configuration
				.effective_release_identity(&package_id)
				.map(|identity| (package_id, identity))
		})
		.collect();

	Ok(AnalysisWorkspace {
		cargo_semver_checks: configuration.cargo.semver_checks.clone(),
		packages,
		release_identities,
		path_matchers,
		workspace_path_matchers,
		workspace_path_matcher,
		warnings,
	})
}

/// Identify the manifests that decide package discovery in one tree.
fn git_discovery_manifest_fingerprint(entries: &[TreeEntry]) -> (String, Vec<TreeEntry>) {
	let entries = entries
		.iter()
		.filter(|(path, _)| is_discovery_file(path))
		.cloned()
		.collect::<Vec<_>>();
	let mut fingerprint = String::with_capacity(entries.len() * 64);

	for (path, oid) in &entries {
		fingerprint.push_str(&path.to_string_lossy());
		fingerprint.push('\0');
		fingerprint.push_str(oid);
		fingerprint.push('\n');
	}

	(fingerprint, entries)
}

fn discover_analysis_workspace_from_revision_entries(
	repo_root: &Path,
	entries: &[(PathBuf, String)],
) -> MonochangeResult<AnalysisWorkspace> {
	// patch-coverage:ignore-start -- temporary-directory allocation failures depend on host-level I/O exhaustion or permissions.
	let snapshot = tempfile::tempdir().map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create a temporary workspace for package discovery: {error}"
		))
	})?;
	// patch-coverage:ignore-end
	materialize_discovery_files_for_entries(repo_root, entries, snapshot.path())?;
	let mut workspace = discover_analysis_workspace(snapshot.path())?;
	rebase_discovered_workspace(&mut workspace, snapshot.path(), repo_root)?;
	Ok(workspace)
}

fn discover_analysis_workspace_from_snapshot(
	repo_root: &Path,
	target: &SnapshotTarget,
) -> MonochangeResult<AnalysisWorkspace> {
	// patch-coverage:ignore-start -- temporary-directory allocation failures depend on host-level I/O exhaustion or permissions.
	let snapshot = tempfile::tempdir().map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create a temporary workspace for package discovery: {error}"
		))
	})?;
	// patch-coverage:ignore-end
	materialize_discovery_files(repo_root, target, snapshot.path())?;
	let mut workspace = discover_analysis_workspace(snapshot.path())?;
	rebase_discovered_workspace(&mut workspace, snapshot.path(), repo_root)?;
	Ok(workspace)
}

fn materialize_discovery_files(
	repo_root: &Path,
	target: &SnapshotTarget,
	destination: &Path,
) -> MonochangeResult<()> {
	let (paths, object_prefix) = match target {
		SnapshotTarget::GitRevision(revision) => {
			(
				git_list_files(repo_root, &["ls-tree", "-r", "--name-only", revision])?,
				format!("{revision}:"),
			)
		}
		SnapshotTarget::GitIndex => {
			(
				git_list_files(repo_root, &["ls-files", "--cached"])?,
				":".to_string(),
			)
		}
		SnapshotTarget::WorkingTree => {
			return Err(MonochangeError::Discovery(
				"working-tree discovery should use the existing workspace".to_string(),
			));
		}
	};

	let paths = paths
		.into_iter()
		.filter(|path| is_discovery_file(path))
		.collect::<Vec<_>>();
	materialize_discovery_files_for_paths(repo_root, &object_prefix, &paths, destination)
}

fn materialize_discovery_files_for_entries(
	repo_root: &Path,
	entries: &[(PathBuf, String)],
	destination: &Path,
) -> MonochangeResult<()> {
	let paths: Vec<PathBuf> = entries.iter().map(|(path, _)| path.clone()).collect();
	validate_discovery_paths(&paths)?;

	let files = if entries.is_empty() {
		Vec::new()
	} else {
		build_git_object_snapshot_files_by_oid(repo_root, entries, MAX_DISCOVERY_FILE_SIZE)?
	};

	write_materialized_discovery_files(&paths, &files, destination)
}

fn materialize_discovery_files_for_paths(
	repo_root: &Path,
	object_prefix: &str,
	paths: &[PathBuf],
	destination: &Path,
) -> MonochangeResult<()> {
	validate_discovery_paths(paths)?;

	let files = if paths.is_empty() {
		Vec::new()
	} else {
		build_git_object_snapshot_files_with_limit(
			repo_root,
			Path::new(""),
			object_prefix,
			paths,
			MAX_DISCOVERY_FILE_SIZE,
		)?
	};

	write_materialized_discovery_files(paths, &files, destination)
}

fn write_materialized_discovery_files(
	paths: &[PathBuf],
	files: &[PackageSnapshotFile],
	destination: &Path,
) -> MonochangeResult<()> {
	let materialized_paths = files
		.iter()
		.map(|file| file.path.clone())
		.collect::<BTreeSet<_>>();

	let mut missing_bun_lockb = Vec::new();
	for path in paths {
		if materialized_paths.contains(path) {
			continue;
		}
		if path.file_name().is_some_and(|name| name == "bun.lockb") {
			missing_bun_lockb.push(path);
			continue;
		}
		return Err(MonochangeError::Discovery(format!(
			"snapshot discovery file `{}` is not valid utf-8 or exceeds {} bytes",
			path.display(),
			MAX_DISCOVERY_FILE_SIZE
		)));
	}

	let mut parents = BTreeSet::new();
	for file in files {
		let output_path = destination.join(&file.path);
		if let Some(parent) = output_path.parent()
			&& parent != destination
		{
			parents.insert(parent.to_path_buf());
		}
	}
	for path in &missing_bun_lockb {
		let output_path = destination.join(path);
		if let Some(parent) = output_path.parent()
			&& parent != destination
		{
			parents.insert(parent.to_path_buf());
		}
	}
	for parent in parents {
		fs::create_dir_all(&parent).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to create snapshot directory {}: {error}",
				parent.display()
			))
		})?;
	}

	files.par_iter().try_for_each(|file| {
		let output_path = destination.join(&file.path);
		fs::write(&output_path, file.contents.as_bytes()).map_err(|error| {
			MonochangeError::Io(format!(
				"failed to write snapshot file {}: {error}",
				output_path.display()
			))
		})
	})?;

	for path in missing_bun_lockb {
		write_discovery_file(destination, path, &[])?;
	}

	Ok(())
}

fn validate_discovery_paths(paths: &[PathBuf]) -> MonochangeResult<()> {
	for path in paths {
		if !is_safe_repository_path(path) {
			return Err(MonochangeError::Discovery(format!(
				"refused to materialize unsafe repository path `{}`",
				path.display()
			)));
		}
	}

	Ok(())
}

fn write_discovery_file(destination: &Path, path: &Path, contents: &[u8]) -> MonochangeResult<()> {
	let output_path = destination.join(path);
	let parent = output_path.parent().unwrap_or(destination);
	fs::create_dir_all(parent).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create snapshot directory {}: {error}",
			parent.display()
		))
	})?;
	fs::write(&output_path, contents).map_err(|error| {
		MonochangeError::Io(format!(
			"failed to write snapshot file {}: {error}",
			output_path.display()
		))
	})
}

/// Retain workspace controls for every configured ecosystem so snapshot
/// configuration validation does not depend on semantic-analyzer support.
fn is_discovery_file(path: &Path) -> bool {
	path.file_name()
		.and_then(|name| name.to_str())
		.is_some_and(|name| {
			matches!(
				name,
				".gitignore"
					| "action.yml" | "action.yaml"
					| "Cargo.toml" | "bun.lockb"
					| "deno.json" | "deno.jsonc"
					| "go.mod" | "monochange.toml"
					| "package.json"
					| "pnpm-workspace.yaml"
					| "pubspec.yaml"
					| "pyproject.toml"
			)
		})
}

fn is_safe_repository_path(path: &Path) -> bool {
	!path.as_os_str().is_empty()
		&& path.components().all(|component| {
			matches!(
				component,
				std::path::Component::Normal(_) | std::path::Component::CurDir
			)
		})
}

fn rebase_discovered_workspace(
	workspace: &mut AnalysisWorkspace,
	snapshot_root: &Path,
	repo_root: &Path,
) -> MonochangeResult<()> {
	let normalized_snapshot_root = normalize_path(snapshot_root);
	for package in &mut workspace.packages {
		let manifest = package
			.manifest_path
			.strip_prefix(&normalized_snapshot_root)
			.or_else(|_| package.manifest_path.strip_prefix(snapshot_root))
			.ok()
			.map(Path::to_path_buf)
			.or_else(|| relative_to_root(snapshot_root, &package.manifest_path))
			.ok_or_else(|| {
				MonochangeError::Discovery(format!(
					"snapshot package manifest {} is outside {}",
					package.manifest_path.display(),
					snapshot_root.display()
				))
			})?;
		let package_workspace = package
			.workspace_root
			.strip_prefix(&normalized_snapshot_root)
			.or_else(|_| package.workspace_root.strip_prefix(snapshot_root))
			.ok()
			.map(Path::to_path_buf)
			.or_else(|| relative_to_root(snapshot_root, &package.workspace_root))
			.ok_or_else(|| {
				MonochangeError::Discovery(format!(
					"snapshot package workspace {} is outside {}",
					package.workspace_root.display(),
					snapshot_root.display()
				))
			})?;
		package.manifest_path = repo_root.join(manifest);
		package.workspace_root = repo_root.join(package_workspace);
	}

	normalize_package_ids(repo_root, &mut workspace.packages);

	let snapshot_display = snapshot_root.display().to_string();
	let repo_display = repo_root.display().to_string();

	for warning in &mut workspace.warnings {
		*warning = warning.replace(&snapshot_display, &repo_display);
	}

	Ok(())
}

fn merge_analysis_workspaces(
	before: AnalysisWorkspace,
	after: AnalysisWorkspace,
) -> AnalysisWorkspace {
	let mut packages = before
		.packages
		.into_iter()
		.map(|package| (package.id.clone(), package))
		.collect::<BTreeMap<_, _>>();
	packages.extend(
		after
			.packages
			.into_iter()
			.map(|package| (package.id.clone(), package)),
	);
	let mut path_matchers = before.path_matchers;
	path_matchers.extend(after.path_matchers);
	let mut workspace_path_matchers = before.workspace_path_matchers;
	workspace_path_matchers.extend(after.workspace_path_matchers);
	let mut release_identities = before.release_identities;
	release_identities.extend(after.release_identities);
	let mut warnings = before.warnings;
	warnings.extend(after.warnings);
	warnings.sort();
	warnings.dedup();

	AnalysisWorkspace {
		cargo_semver_checks: after.cargo_semver_checks,
		packages: packages.into_values().collect(),
		release_identities,
		path_matchers,
		workspace_path_matchers,
		workspace_path_matcher: after.workspace_path_matcher,
		warnings,
	}
}

fn normalize_package_ids(root: &Path, packages: &mut [PackageRecord]) {
	let normalized_root = normalize_path(root);
	for package in packages {
		let Some(relative_manifest) = package
			.manifest_path
			.strip_prefix(&normalized_root)
			.or_else(|_| package.manifest_path.strip_prefix(root))
			.ok()
			.map(Path::to_path_buf)
			.or_else(|| relative_to_root(root, &package.manifest_path))
		else {
			continue;
		};
		package.id = format!(
			"{}:{}",
			package.ecosystem.as_str(),
			relative_manifest.display()
		);
	}
}

#[allow(clippy::type_complexity)]
fn match_package_changed_paths(
	repo_root: &Path,
	packages: &[PackageRecord],
	path_matchers: &BTreeMap<String, PackagePathMatcher>,
	workspace_path_matchers: &BTreeMap<String, Arc<PackagePathMatcher>>,
	changed_paths: &[PathBuf],
	package_filter: Option<&[String]>,
) -> (BTreeMap<String, Vec<(PathBuf, PathBuf)>>, BTreeSet<PathBuf>) {
	let mut per_package = BTreeMap::<String, Vec<(PathBuf, PathBuf)>>::new();
	let mut matched_paths = BTreeSet::<PathBuf>::new();

	for changed_path in changed_paths {
		let package_matches = packages_for_path(
			repo_root,
			packages,
			path_matchers,
			workspace_path_matchers,
			changed_path,
		);

		for package in package_matches {
			matched_paths.insert(changed_path.clone());

			if let Some(filter) = package_filter {
				let preferred = preferred_package_id(package);
				if !filter
					.iter()
					.any(|target| target == &preferred || target == &package.id)
				{
					continue;
				}
			}

			let package_root = package_root_relative(repo_root, package)
				.expect("package path matching should only return packages with a resolvable root");
			let package_path = changed_path
				.strip_prefix(&package_root)
				.map_or_else(|_| changed_path.clone(), Path::to_path_buf);
			per_package
				.entry(package.id.clone())
				.or_default()
				.push((changed_path.clone(), package_path));
		}
	}

	for entries in per_package.values_mut() {
		entries.sort_by(|left, right| left.1.cmp(&right.1));
	}

	(per_package, matched_paths)
}

fn build_analyzed_file_changes_from_snapshots(
	session: &AnalysisSession,
	package_root: &Path,
	matched_changed_paths: &[(PathBuf, PathBuf)],
	(before, before_snapshot): (SnapshotSide<'_>, &PackageSnapshot),
	(after, after_snapshot): (SnapshotSide<'_>, &PackageSnapshot),
	git_files: &GitSnapshots,
) -> MonochangeResult<Vec<AnalyzedFileChange>> {
	let mut outside_paths = BTreeSet::<PathBuf>::new();
	for (changed_path, _) in matched_changed_paths {
		if changed_path.strip_prefix(package_root).is_err() {
			outside_paths.insert(changed_path.clone());
		}
	}

	let (outside_before, outside_after) = if outside_paths.is_empty() {
		(BTreeMap::new(), BTreeMap::new())
	} else {
		let paths_vec: Vec<PathBuf> = outside_paths.into_iter().collect();
		let (before_res, after_res) = rayon::join(
			|| session.read_text_files(before, git_files, &paths_vec),
			|| session.read_text_files(after, git_files, &paths_vec),
		);
		(before_res?, after_res?)
	};

	let mut changes = Vec::with_capacity(matched_changed_paths.len());
	for (changed_path, package_path) in matched_changed_paths {
		let (before_contents, after_contents) = if changed_path.strip_prefix(package_root).is_ok() {
			let before = before_snapshot
				.files
				.binary_search_by(|file| file.path.cmp(package_path))
				.ok()
				.and_then(|idx| before_snapshot.files.get(idx))
				.map(|file| file.contents.clone());
			let after = after_snapshot
				.files
				.binary_search_by(|file| file.path.cmp(package_path))
				.ok()
				.and_then(|idx| after_snapshot.files.get(idx))
				.map(|file| file.contents.clone());
			(before, after)
		} else {
			(
				outside_before.get(changed_path).cloned(),
				outside_after.get(changed_path).cloned(),
			)
		};

		let kind = classify_file_change(before_contents.as_ref(), after_contents.as_ref());
		changes.push(AnalyzedFileChange {
			path: changed_path.clone(),
			package_path: package_path.clone(),
			kind,
			before_contents,
			after_contents,
		});
	}

	Ok(changes)
}

fn packages_for_path<'a>(
	repo_root: &Path,
	packages: &'a [PackageRecord],
	path_matchers: &BTreeMap<String, PackagePathMatcher>,
	workspace_path_matchers: &BTreeMap<String, Arc<PackagePathMatcher>>,
	changed_path: &Path,
) -> Vec<&'a PackageRecord> {
	let configured_matches = packages
		.iter()
		.filter(|package| {
			// Most packages do not own the path, and finding that out only takes
			// a prefix check, so run the workspace-wide globs last.
			path_matchers
				.get(&package.id)
				.is_some_and(|matcher| matcher.classify(changed_path) == PackagePathMatch::Touched)
				&& !workspace_path_matchers
					.get(&package.id)
					.is_some_and(|matcher| {
						matcher.classify(changed_path) == PackagePathMatch::Ignored
					})
		})
		.collect::<Vec<_>>();

	if !configured_matches.is_empty() {
		return configured_matches;
	}

	let mut matches = packages
		.iter()
		.filter(|package| !path_matchers.contains_key(&package.id))
		.filter(|package| {
			!workspace_path_matchers
				.get(&package.id)
				.is_some_and(|matcher| matcher.classify(changed_path) == PackagePathMatch::Ignored)
		})
		.filter_map(|package| {
			let package_root = package_root_relative(repo_root, package)?;
			(changed_path == package_root || changed_path.starts_with(&package_root))
				.then_some((package_root.components().count(), package))
		})
		.collect::<Vec<_>>();

	let Some(longest_match) = matches.iter().map(|(depth, _)| *depth).max() else {
		return Vec::new();
	};

	matches.retain(|(depth, _)| *depth == longest_match);
	matches.into_iter().map(|(_, package)| package).collect()
}

fn package_root_relative(repo_root: &Path, package: &PackageRecord) -> Option<PathBuf> {
	let package_root = package
		.manifest_path
		.parent()
		.unwrap_or(&package.workspace_root);
	relative_to_root(repo_root, package_root)
}

fn filter_snapshot_files(
	snapshot: &mut PackageSnapshot,
	package_root: &Path,
	workspace_matcher: &PackagePathMatcher,
	package_matcher: Option<&PackagePathMatcher>,
) {
	snapshot.files.retain(|file| {
		let repository_path = package_root.join(&file.path);
		workspace_matcher.classify(&repository_path) != PackagePathMatch::Ignored
			&& !package_matcher.is_some_and(|matcher| {
				matcher.classify(&repository_path) == PackagePathMatch::Ignored
			})
	});
}

fn classify_file_change(before: Option<&String>, after: Option<&String>) -> FileChangeKind {
	match (before, after) {
		(None, Some(_)) => FileChangeKind::Added,
		(Some(_), None) => FileChangeKind::Deleted,
		_ => FileChangeKind::Modified,
	}
}

fn resolve_snapshot_targets(
	repo_root: &Path,
	frame: &ChangeFrame,
) -> Result<SnapshotTargets, FrameError> {
	match frame {
		ChangeFrame::WorkingDirectory => {
			Ok(SnapshotTargets {
				before: SnapshotTarget::GitRevision("HEAD".to_string()),
				after: SnapshotTarget::WorkingTree,
			})
		}
		ChangeFrame::StagedOnly => {
			Ok(SnapshotTargets {
				before: SnapshotTarget::GitRevision("HEAD".to_string()),
				after: SnapshotTarget::GitIndex,
			})
		}
		ChangeFrame::BranchRange { base, head } | ChangeFrame::CustomRange { base, head } => {
			Ok(SnapshotTargets {
				before: SnapshotTarget::GitRevision(base.clone()),
				after: SnapshotTarget::GitRevision(head.clone()),
			})
		}
		ChangeFrame::PullRequest { target, pr_branch } => {
			Ok(SnapshotTargets {
				before: SnapshotTarget::GitRevision(git_merge_base(repo_root, target, pr_branch)?),
				after: SnapshotTarget::GitRevision(pr_branch.clone()),
			})
		}
	}
}

fn git_merge_base(repo_root: &Path, base: &str, head: &str) -> Result<String, FrameError> {
	let output = Command::new(git::git_binary())
		.current_dir(repo_root)
		.args(["merge-base", base, head])
		.output()
		.map_err(|error| FrameError::Git(format!("failed to run git merge-base: {error}")))?;

	if !output.status.success() {
		return Err(FrameError::Git(format!(
			"git merge-base {base} {head} failed"
		)));
	}

	String::from_utf8(output.stdout)
		.map_err(|error| FrameError::Git(format!("invalid utf-8 from git merge-base: {error}")))
		.map(|value| value.trim().to_string())
}

fn snapshot_label(repo_root: &Path, target: &SnapshotTarget) -> MonochangeResult<String> {
	match target {
		SnapshotTarget::GitRevision(revision) => git_tree_object(repo_root, revision),
		SnapshotTarget::WorkingTree => working_tree_object(repo_root),
		SnapshotTarget::GitIndex => git_index_tree_object(repo_root),
	}
}

fn working_tree_object(repo_root: &Path) -> MonochangeResult<String> {
	// patch-coverage:ignore-start -- exercising temporary-directory allocation failure requires exhausting OS resources.
	let temporary = tempfile::tempdir().map_err(|error| {
		MonochangeError::Io(format!(
			"failed to create a temporary index for semantic analysis: {error}"
		))
	})?;
	// patch-coverage:ignore-end
	let index = temporary.path().join("index");
	let _ = git::copy_git_index(repo_root, &index);
	git_with_index(repo_root, &index, &["read-tree", "--reset", "HEAD"])?;
	git_with_index(repo_root, &index, &["add", "--all", "--", "."])?;
	git_with_index(repo_root, &index, &["write-tree"])
}

fn git_index_tree_object(repo_root: &Path) -> MonochangeResult<String> {
	let output = Command::new(git::git_binary())
		.current_dir(repo_root)
		.args(["write-tree"])
		.output()
		.map_err(|error| MonochangeError::Io(format!("failed to run git write-tree: {error}")))?;
	git_object_output(output, "git write-tree")
}

fn git_with_index(repo_root: &Path, index: &Path, args: &[&str]) -> MonochangeResult<String> {
	let output = Command::new(git::git_binary())
		.current_dir(repo_root)
		.env("GIT_INDEX_FILE", index)
		.args(args)
		.output()
		.map_err(|error| MonochangeError::Io(format!("failed to run git {args:?}: {error}")))?;
	git_object_output(output, &format!("git {args:?}"))
}

fn git_object_output(output: std::process::Output, operation: &str) -> MonochangeResult<String> {
	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"{operation} failed while resolving a semantic-analysis snapshot: {}",
			String::from_utf8_lossy(&output.stderr).trim()
		)));
	}

	String::from_utf8(output.stdout)
		.map(|value| value.trim().to_string())
		// patch-coverage:ignore-start -- Git emits ASCII object ids; invalid output requires replacing the executable after spawn.
		.map_err(|error| {
			MonochangeError::Discovery(format!(
				"{operation} returned invalid UTF-8 while resolving a semantic-analysis snapshot: {error}"
			))
		})
	// patch-coverage:ignore-end
}

#[allow(clippy::unnecessary_wraps)]
fn snapshot_files_from_working_tree(
	repo_root: &Path,
	package_root: &Path,
) -> MonochangeResult<Vec<PackageSnapshotFile>> {
	let absolute_root = repo_root.join(package_root);

	if !absolute_root.exists() {
		return Ok(Vec::new());
	}

	let mut files = Vec::new();

	for entry in WalkDir::new(&absolute_root)
		.into_iter()
		.filter_entry(|entry| {
			!(entry.depth() > 0
				&& entry.file_type().is_dir()
				&& should_skip_directory(entry.path()))
		})
		.filter_map(Result::ok)
	{
		let entry_path = entry.path();

		if !entry.file_type().is_file() {
			continue;
		}

		let relative_to_package = entry_path
			.strip_prefix(&absolute_root)
			.unwrap_or(entry_path);
		let Some(contents) = read_working_tree_text(entry_path) else {
			continue;
		};

		files.push(PackageSnapshotFile {
			path: relative_to_package.to_path_buf(),
			contents,
		});
	}

	files.sort_by(|left, right| left.path.cmp(&right.path));
	Ok(files)
}

fn should_skip_directory(path: &Path) -> bool {
	path.file_name().is_some_and(|name| {
		matches!(
			name.to_string_lossy().as_ref(),
			".git" | "target" | "node_modules" | "dist" | "build"
		)
	})
}

fn read_working_tree_text(path: &Path) -> Option<String> {
	let metadata = fs::metadata(path).ok()?;
	(metadata.len() <= 256 * 1024).then_some(())?;
	fs::read_to_string(path).ok()
}

fn build_git_object_snapshot_files_by_oid(
	repo_root: &Path,
	entries: &[(PathBuf, String)],
	max_file_size: usize,
) -> MonochangeResult<Vec<PackageSnapshotFile>> {
	let (paths, objects): (Vec<_>, Vec<_>) = entries.iter().cloned().unzip();
	let texts = git::read_git_texts(repo_root, &objects, max_file_size as u64)?;

	Ok(snapshot_files_from_texts(Path::new(""), &paths, texts))
}

/// Read every path as one `git cat-file --batch` run.
///
/// `object_prefix` selects where each path is read from: `"{revision}:"` for a
/// committed tree or `":"` for the index.
fn build_git_object_snapshot_files_with_limit(
	repo_root: &Path,
	package_root: &Path,
	object_prefix: &str,
	paths: &[PathBuf],
	max_file_size: usize,
) -> MonochangeResult<Vec<PackageSnapshotFile>> {
	let objects = paths
		.iter()
		.map(|path| format!("{object_prefix}{}", path.to_string_lossy()))
		.collect::<Vec<_>>();
	let texts = git::read_git_texts(repo_root, &objects, max_file_size as u64)?;

	Ok(snapshot_files_from_texts(package_root, paths, texts))
}

fn snapshot_files_from_texts(
	package_root: &Path,
	paths: &[PathBuf],
	texts: Vec<Option<String>>,
) -> Vec<PackageSnapshotFile> {
	let mut files = paths
		.iter()
		.zip(texts)
		.filter_map(|(path, contents)| {
			Some(PackageSnapshotFile {
				path: path.strip_prefix(package_root).ok()?.to_path_buf(),
				contents: contents?,
			})
		})
		.collect::<Vec<_>>();
	files.sort_by(|left, right| left.path.cmp(&right.path));

	files
}

fn snapshot_files_from_index(
	repo_root: &Path,
	package_root: &Path,
) -> MonochangeResult<Vec<PackageSnapshotFile>> {
	let package_root_text = git_package_pathspec(package_root);
	let args = ["ls-files", "--cached", "--", package_root_text.as_str()];
	let paths = git_list_files(repo_root, &args)?;
	build_git_object_snapshot_files_with_limit(
		repo_root,
		package_root,
		":",
		&paths,
		MAX_SNAPSHOT_FILE_SIZE,
	)
}

fn git_package_pathspec(package_root: &Path) -> String {
	if package_root.as_os_str().is_empty() {
		".".to_string()
	} else {
		package_root.to_string_lossy().into_owned()
	}
}

fn git_list_files(repo_root: &Path, args: &[&str]) -> MonochangeResult<Vec<PathBuf>> {
	let output = Command::new(git::git_binary())
		.current_dir(repo_root)
		.args(args)
		.output()
		.map_err(|error| {
			MonochangeError::Discovery(format!("failed to run git {args:?}: {error}"))
		})?;

	if !output.status.success() {
		return Err(MonochangeError::Discovery(format!(
			"git {:?} failed with status {}",
			args, output.status
		)));
	}

	let stdout = String::from_utf8(output.stdout).map_err(|error| {
		MonochangeError::Discovery(format!("git {args:?} returned invalid utf-8: {error}"))
	})?;

	Ok(stdout
		.lines()
		.filter(|line| !line.is_empty())
		.map(PathBuf::from)
		.collect())
}

#[cfg(test)]
#[path = "__tests__/lib_tests.rs"]
mod tests;
