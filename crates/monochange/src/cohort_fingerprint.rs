//! Fingerprint of the inputs one rolling cohort release was prepared from.
//!
//! The release request stores it in its cohort marker. A later run can prepare
//! the release again without writing, and leave the request alone when both
//! fingerprints are equal.
//!
//! `changesets` covers the path and contents of the cohort's own changesets.
//! `writes` covers:
//!
//! - the configuration files, the cohort's prerelease state and release records,
//!   and every file the release may write, as they were before it wrote anything,
//!   including the ones that did not exist;
//! - the current version and bump of each released package, and the versions of
//!   the packages of other cohorts that it depends on;
//! - the unreleased upstream cohorts that the release request lists.
//!
//! Inputs without a stable identity stay out: commit ids, dates, provider
//! metadata of the changesets, environment variables that `values` read, and
//! the monochange version. Whether the pull request has conflicts or must be up
//! to date is for its provider to say.
//!
//! An input that is not a plain file inside the workspace has no fingerprint.
//! Symbolic links are never followed, because what they lead to can change
//! without a change in the workspace.

use std::collections::BTreeSet;
use std::fmt::Display;
use std::fs;
use std::fs::FileType;
use std::io::ErrorKind;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::OVERRIDES_CONFIG_PATH;
use monochange_core::DiscoveryReport;
use monochange_core::Ecosystem;
use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use monochange_core::PackageRecord;
use monochange_core::ReleasePlan;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::prerelease_state_relative_path;
use monochange_core::normalize_path;
use monochange_hosting::cohort::CohortFingerprint;
use monochange_hosting::cohort::PendingUpstreamCohorts;
use ring::digest::Context;
use ring::digest::SHA256;

use crate::cohort_affected::CONFIG_PATH;
use crate::cohort_affected::RELEASE_RECORD_DIR;
use crate::cohort_affected::is_release_record_of;
use crate::cohort_affected::lockfile_names;
use crate::cohort_affected::path_key;
use crate::cohort_affected::release_input_paths;
use crate::workspace_ops::package_config_id;

/// The planned release whose inputs are captured.
pub(crate) struct ReleaseInputs<'a> {
	pub(crate) root: &'a Path,
	pub(crate) loaded: &'a LoadedWorkspaceConfiguration,
	pub(crate) cohort: &'a CohortSelector,
	pub(crate) discovery: &'a DiscoveryReport,
	pub(crate) plan: &'a ReleasePlan,
	/// Path and contents of each on-disk changeset the release was planned from.
	pub(crate) changesets: Vec<(&'a Path, &'a str)>,
	/// Path and contents of each proven virtual changeset (such as an unsynced
	/// handoff blob) the release was planned from without a file on disk.
	pub(crate) virtual_changesets: Vec<(&'a Path, &'a str)>,
	/// Files the plan writes, before lockfile commands add theirs.
	pub(crate) planned_paths: Vec<PathBuf>,
}

/// A fingerprint taken before the release wrote anything.
#[derive(Debug)]
pub(crate) struct CapturedInputs {
	fingerprint: CohortFingerprint,
	paths: BTreeSet<String>,
}

impl CapturedInputs {
	/// Read the inputs of a release that has not written anything yet.
	///
	/// Returns `None` when an input is outside the workspace, is reached through
	/// a symbolic link, or cannot be read, because the fingerprint could not
	/// cover it. An input that does not exist is covered as missing.
	pub(crate) fn capture(inputs: &ReleaseInputs<'_>) -> Option<Self> {
		Self::try_capture(inputs)
			.inspect_err(|error| {
				tracing::debug!(%error, "release request gets no cohort fingerprint");
			})
			.ok()
	}

	fn try_capture(inputs: &ReleaseInputs<'_>) -> MonochangeResult<Self> {
		let paths = inputs.paths()?;
		let changesets = inputs.changesets_digest()?;
		let writes = inputs.writes_digest(&paths)?;

		Ok(Self {
			fingerprint: CohortFingerprint::new(&changesets, &writes),
			paths,
		})
	}

	/// Return the fingerprint if it covers every file the release changed.
	///
	/// A lockfile command can change files that nothing announces beforehand.
	/// Their earlier contents are lost, so such a release has no fingerprint.
	pub(crate) fn covering(
		self,
		root: &Path,
		changed_files: &[PathBuf],
	) -> Option<CohortFingerprint> {
		changed_files
			.iter()
			.all(|path| workspace_key(root, path).is_ok_and(|key| self.paths.contains(&key)))
			.then_some(self.fingerprint)
	}
}

/// Add the upstream cohorts that a release request lists to its fingerprint.
///
/// They are only known when the request is built, which can be after the
/// release was prepared.
#[must_use]
pub(crate) fn with_upstreams(
	fingerprint: CohortFingerprint,
	upstreams: &PendingUpstreamCohorts,
) -> CohortFingerprint {
	let mut digest = InputDigest::new("upstreams");
	digest.field(fingerprint.writes());

	for (cohort, owners) in upstreams {
		digest.field(cohort);
		digest.count(owners.len());

		for owner in owners {
			digest.field(owner);
		}
	}

	fingerprint.with_writes(&digest.finish())
}

impl ReleaseInputs<'_> {
	fn releases(&self, package: &PackageRecord) -> bool {
		self.plan.decisions.iter().any(|decision| {
			decision.package_id == package.id && decision.recommended_bump.is_release()
		})
	}

	fn members(&self) -> Vec<&PackageRecord> {
		self.discovery
			.packages
			.iter()
			.filter(|package| {
				self.loaded.cohort_for_package(package_config_id(package)) == self.cohort.id()
			})
			.collect()
	}

	/// List every file whose contents the fingerprint covers.
	///
	/// A dry run and a real run must list the same files, so nothing here may
	/// depend on what lockfile commands do.
	fn paths(&self) -> MonochangeResult<BTreeSet<String>> {
		let configuration = &self.loaded.configuration;
		let members = self.members();
		let releasing = members
			.iter()
			.copied()
			.filter(|package| self.releases(package))
			.collect::<Vec<_>>();
		self.check_input_paths(&members, &releasing)?;

		let mut paths = release_input_paths(
			self.root,
			configuration,
			&members,
			&releasing,
			&self.planned_paths,
		);

		paths.extend([CONFIG_PATH, OVERRIDES_CONFIG_PATH].map(ToString::to_string));
		paths.insert(workspace_key(
			self.root,
			&prerelease_state_relative_path(self.cohort),
		)?);
		paths.extend(self.release_records()?);

		for package in releasing {
			let commands = &configuration
				.ecosystem_settings(package.ecosystem)
				.lockfile_commands;

			if commands.is_empty() {
				continue;
			}

			let manifest = PathBuf::from(workspace_key(self.root, &package.manifest_path)?);
			let directories = manifest
				.ancestors()
				.skip(1)
				.chain(commands.iter().filter_map(|command| command.cwd.as_deref()));

			for directory in directories {
				for name in lockfile_names(package.ecosystem) {
					paths.insert(workspace_key(self.root, &directory.join(name))?);
				}
			}
		}

		Ok(paths)
	}

	/// Reject paths that [`release_input_paths`] would turn into the key of
	/// another file.
	fn check_input_paths(
		&self,
		members: &[&PackageRecord],
		releasing: &[&PackageRecord],
	) -> MonochangeResult<()> {
		let configuration = &self.loaded.configuration;
		let manifests = members.iter().map(|package| package.manifest_path.clone());
		let root_manifests = releasing
			.iter()
			.filter(|package| package.ecosystem == Ecosystem::Cargo)
			.map(|package| package.workspace_root.join("Cargo.toml"));
		let values = releasing
			.iter()
			.filter_map(|package| configuration.package_by_id(package_config_id(package)))
			.flat_map(|definition| definition.values.values())
			.flat_map(|value| [&value.file, &value.hash])
			.flatten()
			.map(PathBuf::from);

		for path in manifests
			.chain(root_manifests)
			.chain(values)
			.chain(self.planned_paths.iter().cloned())
		{
			workspace_key(self.root, &path)?;
		}

		Ok(())
	}

	/// List the release records of the cohort.
	///
	/// A record that cannot be listed must not look like one that is missing.
	fn release_records(&self) -> MonochangeResult<Vec<String>> {
		let Some((directory, file_type)) = workspace_entry(self.root, RELEASE_RECORD_DIR)? else {
			return Ok(Vec::new());
		};

		if !file_type.is_dir() {
			return Err(uncovered(RELEASE_RECORD_DIR, "it is not a directory"));
		}

		let unreadable = |error| uncovered(RELEASE_RECORD_DIR, error);
		let mut records = Vec::new();

		for entry in fs::read_dir(directory).map_err(unreadable)? {
			let entry = entry.map_err(unreadable)?;
			let record = workspace_key(self.root, &entry.path().join("release.json"))?;

			if is_release_record_of(&record, self.cohort) {
				records.push(record);
			}
		}

		Ok(records)
	}

	fn changesets_digest(&self) -> MonochangeResult<[u8; 32]> {
		let mut changesets =
			Vec::with_capacity(self.changesets.len() + self.virtual_changesets.len());

		for (path, contents) in &self.changesets {
			let key = workspace_key(self.root, path)?;
			// The contents were read before, but maybe through a link.
			if workspace_file(self.root, &key)?.is_none() {
				return Err(uncovered(&key, "the changeset no longer exists"));
			}
			changesets.push((key, *contents));
		}

		for (path, contents) in &self.virtual_changesets {
			let key = workspace_key(self.root, path)?;
			// Virtual changesets come from validated git blobs and do not exist
			// on disk, but symlinks or non-regular entries along the path (and
			// unexpected regular files that should have been passed on disk)
			// are still rejected.
			if workspace_file(self.root, &key)?.is_some() {
				return Err(uncovered(
					&key,
					"virtual changeset unexpectedly exists on disk",
				));
			}
			changesets.push((key, *contents));
		}

		changesets.sort();
		let mut digest = InputDigest::new("changesets");
		digest.field(self.cohort.id());

		for (path, contents) in changesets {
			digest.field(&path);
			digest.field(contents);
		}

		Ok(digest.finish())
	}

	fn writes_digest(&self, paths: &BTreeSet<String>) -> MonochangeResult<[u8; 32]> {
		let mut digest = InputDigest::new("writes");
		digest.field(self.cohort.id());
		digest.count(paths.len());

		for path in paths {
			digest.field(path);

			let Some(file) = workspace_file(self.root, path)? else {
				digest.count(0);
				continue;
			};
			let contents = fs::read(file).map_err(|error| uncovered(path, error))?;

			digest.count(1);
			digest.field(contents);
		}

		for fact in self.package_facts() {
			for field in fact {
				digest.field(field);
			}
		}

		Ok(digest.finish())
	}

	/// Describe what the release reads about packages beyond its own files:
	/// versions can come from tags, and bumps from comparing source code.
	fn package_facts(&self) -> BTreeSet<[String; 3]> {
		let members = self.members();
		let is_member = |id: &str| members.iter().any(|member| member.id == id);
		let mut facts = BTreeSet::new();

		for package in &self.discovery.packages {
			let decision = self
				.plan
				.decisions
				.iter()
				.find(|decision| decision.package_id == package.id && is_member(&package.id));
			let consumed = !is_member(&package.id)
				&& self.discovery.dependencies.iter().any(|edge| {
					edge.to_package_id == package.id && is_member(&edge.from_package_id)
				});

			if decision.is_none() && !consumed {
				continue;
			}

			facts.insert([
				package_config_id(package).to_string(),
				package
					.current_version
					.as_ref()
					.map(ToString::to_string)
					.unwrap_or_default(),
				decision
					.map(|decision| decision.recommended_bump.to_string())
					.unwrap_or_default(),
			]);
		}

		facts
	}
}

/// Return the [`path_key`] of a path that names one file of the workspace.
///
/// `path_key` resolves `..` through symbolic links, replaces backslashes and
/// loses bytes that are not UTF-8, so the keys of such paths can name another
/// file.
fn workspace_key(root: &Path, path: &Path) -> MonochangeResult<String> {
	let joined = root.join(path);
	let is_plain = |relative: &Path| {
		relative.file_name().is_some()
			&& relative
				.components()
				.all(|component| matches!(component, Component::Normal(_)))
			&& relative
				.to_str()
				.is_some_and(|relative| cfg!(windows) || !relative.contains('\\'))
	};

	// Discovery can return paths below the resolved root.
	if ![root, &normalize_path(root)]
		.into_iter()
		.filter_map(|root| joined.strip_prefix(root).ok())
		.any(is_plain)
	{
		return Err(uncovered(
			&path.display().to_string(),
			"it does not name one workspace file",
		));
	}

	Ok(path_key(root, path))
}

/// Find a regular file of the workspace, or `None` when it does not exist.
///
/// Other file types are rejected before they are opened, because opening a
/// named pipe blocks.
fn workspace_file(root: &Path, path: &str) -> MonochangeResult<Option<PathBuf>> {
	match workspace_entry(root, path)? {
		Some((file, file_type)) if file_type.is_file() => Ok(Some(file)),
		Some(_) => Err(uncovered(path, "it is not a regular file")),
		None => Ok(None),
	}
}

/// Look up a workspace path without following symbolic links below `root`.
fn workspace_entry(root: &Path, path: &str) -> MonochangeResult<Option<(PathBuf, FileType)>> {
	let mut current = root.to_path_buf();
	let mut found: Option<FileType> = None;

	for component in Path::new(path).components() {
		if found.is_some_and(|parent| !parent.is_dir()) {
			return Err(uncovered(path, "a parent is not a directory"));
		}

		current.push(component);

		let file_type = match fs::symlink_metadata(&current) {
			Ok(metadata) => metadata.file_type(),
			Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
			Err(error) => return Err(uncovered(path, error)),
		};

		if file_type.is_symlink() {
			return Err(uncovered(path, "it is reached through a symbolic link"));
		}

		found = Some(file_type);
	}

	Ok(found.map(|file_type| (current, file_type)))
}

fn uncovered(path: &str, reason: impl Display) -> MonochangeError {
	MonochangeError::Io(format!("cannot fingerprint `{path}`: {reason}"))
}

/// SHA-256 over length-prefixed fields, so no two field lists hash the same
/// bytes.
struct InputDigest(Context);

impl InputDigest {
	fn new(purpose: &str) -> Self {
		let mut digest = Self(Context::new(&SHA256));
		digest.field("monochange.cohort-fingerprint.v1");
		digest.field(purpose);

		digest
	}

	fn count(&mut self, count: usize) {
		self.0.update(&(count as u64).to_le_bytes());
	}

	fn field(&mut self, bytes: impl AsRef<[u8]>) {
		let bytes = bytes.as_ref();
		self.count(bytes.len());
		self.0.update(bytes);
	}

	fn finish(self) -> [u8; 32] {
		let mut bytes = [0; 32];
		bytes.copy_from_slice(self.0.finish().as_ref());

		bytes
	}
}

#[cfg(test)]
#[path = "__tests__/cohort_fingerprint_tests.rs"]
mod tests;
