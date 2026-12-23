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

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use monochange_config::LoadedWorkspaceConfiguration;
use monochange_config::OVERRIDES_CONFIG_PATH;
use monochange_core::DiscoveryReport;
use monochange_core::PackageRecord;
use monochange_core::ReleasePlan;
use monochange_core::cohort::CohortSelector;
use monochange_core::cohort::prerelease_state_relative_path;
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
	/// Path and contents of each changeset the release was planned from.
	pub(crate) changesets: Vec<(&'a Path, &'a str)>,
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
	/// Returns `None` when an input is outside the workspace or cannot be read,
	/// because the fingerprint could not cover it.
	pub(crate) fn capture(inputs: &ReleaseInputs<'_>) -> Option<Self> {
		let paths = inputs.paths();
		let changesets = inputs.changesets_digest()?;
		let writes = inputs.writes_digest(&paths)?;

		Some(Self {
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
			.all(|path| self.paths.contains(&path_key(root, path)))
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
	fn paths(&self) -> BTreeSet<String> {
		let configuration = &self.loaded.configuration;
		let members = self.members();
		let releasing = members
			.iter()
			.copied()
			.filter(|package| self.releases(package))
			.collect::<Vec<_>>();
		let mut paths = release_input_paths(
			self.root,
			configuration,
			&members,
			&releasing,
			&self.planned_paths,
		);

		paths.extend([CONFIG_PATH, OVERRIDES_CONFIG_PATH].map(ToString::to_string));
		paths.insert(path_key(
			self.root,
			&prerelease_state_relative_path(self.cohort),
		));

		if let Ok(records) = fs::read_dir(self.root.join(RELEASE_RECORD_DIR)) {
			paths.extend(
				records
					.flatten()
					.map(|record| path_key(self.root, &record.path().join("release.json")))
					.filter(|path| is_release_record_of(path, self.cohort)),
			);
		}

		for package in releasing {
			let commands = &configuration
				.ecosystem_settings(package.ecosystem)
				.lockfile_commands;

			if commands.is_empty() {
				continue;
			}

			let manifest = PathBuf::from(path_key(self.root, &package.manifest_path));
			let directories = manifest
				.ancestors()
				.skip(1)
				.chain(commands.iter().filter_map(|command| command.cwd.as_deref()));

			for directory in directories {
				paths.extend(
					lockfile_names(package.ecosystem)
						.iter()
						.map(|name| path_key(self.root, &directory.join(name))),
				);
			}
		}

		paths
	}

	fn changesets_digest(&self) -> Option<[u8; 32]> {
		let mut changesets = self
			.changesets
			.iter()
			.map(|(path, contents)| (path_key(self.root, path), contents))
			.collect::<Vec<_>>();
		changesets.sort();
		let mut digest = InputDigest::new("changesets");
		digest.field(self.cohort.id());

		for (path, contents) in changesets {
			if !is_workspace_path(&path) {
				return None;
			}

			digest.field(&path);
			digest.field(contents);
		}

		Some(digest.finish())
	}

	fn writes_digest(&self, paths: &BTreeSet<String>) -> Option<[u8; 32]> {
		let mut digest = InputDigest::new("writes");
		digest.field(self.cohort.id());
		digest.count(paths.len());

		for path in paths {
			if !is_workspace_path(path) {
				return None;
			}

			digest.field(path);

			match fs::read(self.root.join(path)) {
				Ok(contents) => {
					digest.count(1);
					digest.field(contents);
				}
				Err(error) if error.kind() == ErrorKind::NotFound => digest.count(0),
				Err(error) => {
					tracing::debug!(%error, path, "release request gets no cohort fingerprint");
					return None;
				}
			}
		}

		for fact in self.package_facts() {
			for field in fact {
				digest.field(field);
			}
		}

		Some(digest.finish())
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

/// Absolute paths and paths that leave the workspace depend on the machine.
fn is_workspace_path(path: &str) -> bool {
	Path::new(path)
		.components()
		.all(|component| matches!(component, Component::Normal(_)))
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
