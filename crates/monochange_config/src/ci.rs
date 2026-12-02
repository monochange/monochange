//! `[ci]` configuration for the conditional CI gatekeeper.
//!
//! The `[ci]` table in `monochange.toml` is the single declarative source for
//! CI gate decisions: which jobs exist, whether each job defaults to running or
//! skipping, how strictly changes are evaluated, which workspace packages each
//! job builds, and which contexts always run everything.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use monochange_core::MonochangeError;
use monochange_core::MonochangeResult;
use serde::Deserialize;
use serde::Serialize;

use super::load_raw_configuration;

/// Decision providers recognized by legacy `[ci].provider` and `--provider`.
pub const CI_PROVIDERS: &[&str] = &[
	"graph",
	"opencode-go",
	"openrouter",
	"cloudflare",
	"jev",
	"openai-compatible",
];
/// External AI providers recognized by `[ci.model].provider`.
pub const CI_MODEL_PROVIDERS: &[&str] = &[
	"opencode-go",
	"opencode-go-decision",
	"openrouter",
	"cloudflare",
	"jev",
	"openai-compatible",
];
/// Maximum decision threshold value in basis points (`10_000` equals `1.0`).
pub const MAX_DECISION_THRESHOLD_BPS: u16 = 10_000;
/// Built-in default `noul` probability thresholds for `opencode-go-decision`.
///
/// The built-in thresholds (`0.70` / `0.50` / `0.30` / `0.05`) were checked post hoc against a 20-scenario held-out set: no missed must-run job at balanced, strict or pedantic for either model at these defaults (lenient is not covered); a tuned flat 0.65 vector was rejected (see `evals/ci-gatekeeper/report-decision-v2.md`).
/// Pin `[ci.model.thresholds]` if you need stable behaviour.
pub const DEFAULT_DECISION_THRESHOLDS: CiModelThresholds = CiModelThresholds {
	lenient_bps: 7_000,
	balanced_bps: 5_000,
	strict_bps: 3_000,
	pedantic_bps: 500,
};
/// Default legacy provider: the deterministic workspace graph.
pub const DEFAULT_CI_PROVIDER: &str = "graph";
/// Default action for a job unless monochange decides otherwise.
pub const DEFAULT_CI_DEFAULT: CiDefault = CiDefault::Run;
/// Default decision rigor when `[ci].rigor` is omitted.
pub const DEFAULT_CI_RIGOR: CiRigor = CiRigor::Balanced;
/// Default consecutive skips allowed on `main` before a forced run.
pub const DEFAULT_MAX_SKIPS_ON_MAIN: u32 = 5;
/// Default consecutive skips allowed on `main` before a forced run.
pub const DEFAULT_AFTER_SKIPS_ON_MAIN: u32 = DEFAULT_MAX_SKIPS_ON_MAIN;
/// Events that always run every job regardless of the graph or model verdict.
pub const DEFAULT_UNCONDITIONAL_EVENTS: &[&str] = &["schedule", "workflow_dispatch"];
/// Branch and ref globs that always run every job.
pub const DEFAULT_UNCONDITIONAL_BRANCHES: &[&str] =
	&["release/*", "monochange/release/*", "refs/tags/v*"];
/// Toolchain paths that always run every job.
pub const DEFAULT_UNCONDITIONAL_PATHS: &[&str] =
	&["Cargo.lock", "rust-toolchain.toml", ".github/workflows/**"];
/// Changed paths that never trigger a job on their own.
pub const DEFAULT_IGNORE_PATHS: &[&str] = &["**/*.md", "docs/**"];

/// What a job does unless monochange decides otherwise.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "ci_default"))]
pub enum CiDefault {
	/// Run the job unless monochange decides to skip it (default).
	#[default]
	Run,
	/// Skip the job unless monochange explicitly decides to run it.
	Skip,
}

impl CiDefault {
	/// Stable `snake_case` name used in config, prompts, and decision reasons.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Run => "run",
			Self::Skip => "skip",
		}
	}
}

impl fmt::Display for CiDefault {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// How strictly monochange decides whether a job must run.
///
/// Ordered from least strict to most strict (`lenient < balanced < strict < pedantic`),
/// so pull request labels (`ci:rigor:<level>`) can only raise rigor and the `main`
/// branch enforces a floor of `strict`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "ci_rigor"))]
pub enum CiRigor {
	/// Run only when the change clearly affects what the job tests; prefer skipping. The model may veto graph runs.
	Lenient,
	/// Run when the change is likely to affect what the job tests (default). The model may veto graph runs.
	#[default]
	Balanced,
	/// Run whenever the job could plausibly be affected; when unsure, run. The model cannot veto graph runs for `default = "run"` jobs or unowned-file runs for any job.
	Strict,
	/// Run unless the change certainly cannot affect the job; disables `[ci.ignore].paths` so unowned ignored files (such as README or changeset edits) run every job not excluding them and cannot be vetoed by the model.
	Pedantic,
}

impl CiRigor {
	/// Stable `snake_case` name used in config, prompts, labels, and decision reasons.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Lenient => "lenient",
			Self::Balanced => "balanced",
			Self::Strict => "strict",
			Self::Pedantic => "pedantic",
		}
	}

	/// Parse a rigor level name case-insensitively.
	#[must_use]
	pub fn parse(value: &str) -> Option<Self> {
		match value.trim().to_ascii_lowercase().as_str() {
			"lenient" => Some(Self::Lenient),
			"balanced" => Some(Self::Balanced),
			"strict" => Some(Self::Strict),
			"pedantic" => Some(Self::Pedantic),
			_ => None,
		}
	}
}

impl fmt::Display for CiRigor {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// Model configuration resolved from `[ci].model` or legacy `[ci].provider`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CiModel {
	/// Deterministic workspace dependency graph only (default).
	#[default]
	Off,
	/// Hosted monochange.dev account model (reserved; not yet supported by this CLI version).
	Account,
	/// External AI provider configured via `[ci.model]` or legacy `[ci].provider`.
	Provider(CiModelProvider),
}

/// Validated per-rigor `noul` probability thresholds for `opencode-go-decision`,
/// stored as integer basis points (`0..=10_000`, where `10_000` equals `1.0`).
///
/// Decimal values in `monochange.toml` (`[0.0, 1.0]`) are converted by rounding
/// to the nearest basis point during validation, and the merged thresholds must
/// satisfy `pedantic <= strict <= balanced <= lenient`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CiModelThresholds {
	/// Minimum `noul` probability in basis points for `lenient` rigor (default `7000` = `0.70`).
	pub lenient_bps: u16,
	/// Minimum `noul` probability in basis points for `balanced` rigor (default `5000` = `0.50`).
	pub balanced_bps: u16,
	/// Minimum `noul` probability in basis points for `strict` rigor (default `3000` = `0.30`).
	pub strict_bps: u16,
	/// Minimum `noul` probability in basis points for `pedantic` rigor (default `500` = `0.05`).
	pub pedantic_bps: u16,
}

impl Default for CiModelThresholds {
	fn default() -> Self {
		DEFAULT_DECISION_THRESHOLDS
	}
}

impl CiModelThresholds {
	/// Return the threshold for `rigor` in basis points (`0..=10_000`).
	#[must_use]
	pub const fn basis_points(self, rigor: CiRigor) -> u16 {
		match rigor {
			CiRigor::Lenient => self.lenient_bps,
			CiRigor::Balanced => self.balanced_bps,
			CiRigor::Strict => self.strict_bps,
			CiRigor::Pedantic => self.pedantic_bps,
		}
	}

	/// Return the threshold for `rigor` as a probability in `[0.0, 1.0]`.
	#[must_use]
	pub fn probability(self, rigor: CiRigor) -> f64 {
		f64::from(self.basis_points(rigor)) / f64::from(MAX_DECISION_THRESHOLD_BPS)
	}

	/// Format the threshold for `rigor` as a decimal string with at least two fractional digits.
	#[must_use]
	pub fn format_threshold(self, rigor: CiRigor) -> String {
		let bps = self.basis_points(rigor);
		let value = f64::from(bps) / f64::from(MAX_DECISION_THRESHOLD_BPS);

		if bps.is_multiple_of(100) {
			format!("{value:.2}")
		} else if bps.is_multiple_of(10) {
			format!("{value:.3}")
		} else {
			format!("{value:.4}")
		}
	}
}

/// External AI model provider settings from `[ci.model]`.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiModelProvider {
	/// Provider name (`opencode-go`, `opencode-go-decision`, `openrouter`, `cloudflare`, `jev`, or `openai-compatible`).
	pub provider: String,
	/// Optional model identifier to request from the provider.
	pub name: Option<String>,
	/// Optional environment variable name holding the provider API key.
	pub api_key_env: Option<String>,
	/// Optional endpoint URL override for the provider.
	pub url: Option<String>,
	/// Resolved per-rigor `noul` probability thresholds (set only for `opencode-go-decision`).
	pub thresholds: Option<CiModelThresholds>,
}

impl CiModelProvider {
	/// Create a provider configuration with only its `provider` name populated.
	#[must_use]
	pub fn new(provider: impl Into<String>) -> Self {
		Self {
			provider: provider.into(),
			name: None,
			api_key_env: None,
			url: None,
			thresholds: None,
		}
	}
}

/// Contexts that force every job to run, including default-skip jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiRunEverything {
	/// Events that force every job to run.
	pub events: Vec<String>,
	/// Branch and ref globs that force every job to run.
	pub branches: Vec<String>,
	/// Changed paths that force every job to run.
	pub paths: Vec<String>,
	/// Consecutive skips allowed on `main` before a forced verification run.
	pub after_skips_on_main: u32,
}

impl Default for CiRunEverything {
	fn default() -> Self {
		Self {
			events: default_run_everything_events(),
			branches: default_run_everything_branches(),
			paths: default_run_everything_paths(),
			after_skips_on_main: DEFAULT_AFTER_SKIPS_ON_MAIN,
		}
	}
}

/// Changed paths that never trigger a job on their own unless rigor is `pedantic`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiIgnore {
	/// Changed file globs ignored unless claimed by a job or running under `pedantic` rigor.
	pub paths: Vec<String>,
}

impl Default for CiIgnore {
	fn default() -> Self {
		Self {
			paths: default_ignore_paths(),
		}
	}
}

/// Resolved `[ci]` settings with every default applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiSettings {
	/// Default action for jobs that do not set `[ci.jobs.<id>].default`.
	pub default: CiDefault,
	/// Default decision rigor for jobs that do not set `[ci.jobs.<id>].rigor`.
	pub rigor: CiRigor,
	/// Model configuration (`off`, `account`, or external provider).
	pub model: CiModel,
	/// Rules that force every job (including default-skip jobs) to run.
	pub run_everything: CiRunEverything,
	/// Changed paths ignored unless claimed by a job or running under `pedantic` rigor.
	pub ignore: CiIgnore,
	/// Configured jobs keyed by their GitHub job id.
	pub jobs: BTreeMap<String, CiJob>,
	/// Deprecation warnings produced while resolving legacy `[ci]` keys.
	pub deprecation_warnings: Vec<String>,
}

/// One `[ci.jobs.<id>]` entry: overrides, root packages, and non-Cargo inputs.
///
/// `packages` lists only the ROOT packages the job builds or tests; globs are
/// allowed and expand against every workspace package. Transitive, dev, and
/// build dependencies of a root also run the job, so a new crate matching a
/// root glob is covered with zero configuration edits. Table entries pin the
/// cargo feature selection the job actually builds so optional dependencies
/// only run the job when the selection activates them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CiJob {
	/// Optional override of `[ci].default` for this job.
	pub default: Option<CiDefault>,
	/// Optional override of `[ci].rigor` for this job.
	pub rigor: Option<CiRigor>,
	/// Root packages (ids, names, or globs) whose changes run this job.
	pub packages: Vec<CiJobPackage>,
	/// Non-package file globs whose changes run this job.
	pub paths: Vec<String>,
	/// Whether the job always runs regardless of the graph or model verdict.
	pub always: bool,
}

/// The cargo feature selection a job builds a root package with.
///
/// The string form of a `packages` entry resolves to [`FeatureSelection::AllFeatures`]:
/// the conservative pre-selection behaviour that follows every edge, including
/// optional ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureSelection {
	/// Build with every feature; every dependency edge counts.
	AllFeatures,
	/// Build with the package's `default` feature (when it defines one) plus
	/// these features.
	DefaultsPlus(Vec<String>),
	/// Build with exactly these features, without the defaults.
	Only(Vec<String>),
}

/// One `[ci.jobs.<id>].packages` entry: a root package and the feature
/// selection the job builds it with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiJobPackage {
	/// Root package id, name, or glob.
	pub name: String,
	/// Cargo feature selection the job builds this root with.
	pub selection: FeatureSelection,
}

impl CiJobPackage {
	/// Human-readable label used in decision reasons.
	///
	/// The all-features form keeps the bare name so string entries read
	/// exactly as before; feature-aware entries spell out their selection.
	#[must_use]
	pub fn label(&self) -> String {
		match &self.selection {
			FeatureSelection::AllFeatures => self.name.clone(),
			FeatureSelection::DefaultsPlus(features) => {
				if features.is_empty() {
					format!("{} (default features)", self.name)
				} else {
					format!("{} (default + {})", self.name, features.join(","))
				}
			}
			FeatureSelection::Only(features) => {
				if features.is_empty() {
					format!("{} (no default features)", self.name)
				} else {
					format!("{} ({})", self.name, features.join(","))
				}
			}
		}
	}
}

/// Conditional CI gatekeeper configuration under `[ci]` in `monochange.toml`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_configuration"))]
pub(crate) struct RawCiConfiguration {
	/// What a job does unless monochange decides otherwise: `"run"` (default) or `"skip"`.
	#[serde(default)]
	default: Option<CiDefault>,
	/// How strictly monochange decides whether jobs must run: `"lenient"`, `"balanced"` (default), `"strict"`, or `"pedantic"`.
	#[serde(default)]
	rigor: Option<CiRigor>,
	/// Model configuration: `"off"` (dependency graph only, default), `"account"` (monochange.dev, reserved), or a `[ci.model]` provider table.
	#[serde(default)]
	model: Option<RawCiModel>,
	/// Whole-run triggers and per-job skip limits under `[ci.run_everything]`.
	#[serde(default)]
	run_everything: Option<RawCiRunEverything>,
	/// Changed file globs that never trigger a job on their own unless rigor is `"pedantic"`.
	#[serde(default)]
	ignore: Option<RawCiIgnore>,
	/// Configured CI jobs keyed by their kebab-case GitHub job id.
	#[serde(default)]
	jobs: BTreeMap<String, RawCiJob>,
	/// Deprecated: use `[ci].model = "off"` or `[ci.model].provider` instead.
	#[serde(default)]
	provider: Option<String>,
	/// Deprecated: use `[ci].rigor = "balanced"` (was `true`) or `"strict"` (was `false`) instead.
	#[serde(default)]
	ai_can_skip: Option<bool>,
	/// Deprecated: use `[ci.run_everything].after_skips_on_main` instead.
	#[serde(default)]
	max_skips_on_main: Option<u32>,
	/// Deprecated: use `[ci.run_everything].events` instead.
	#[serde(default)]
	unconditional_events: Option<Vec<String>>,
	/// Deprecated: use `[ci.run_everything].branches` instead.
	#[serde(default)]
	unconditional_branches: Option<Vec<String>>,
	/// Deprecated: use `[ci.run_everything].paths` instead.
	#[serde(default)]
	unconditional_paths: Option<Vec<String>>,
	/// Deprecated: use `[ci.ignore].paths` instead.
	#[serde(default)]
	ignore_paths: Option<Vec<String>>,
}

/// Whole-run triggers (`events`, `branches`, `paths`) and per-job skip limit (`after_skips_on_main`) under `[ci.run_everything]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_run_everything"))]
pub(crate) struct RawCiRunEverything {
	/// GitHub event names that force every job to run and set `run-all=true` (defaults to `["schedule", "workflow_dispatch"]`).
	#[serde(default)]
	events: Option<Vec<String>>,
	/// Branch and ref globs that force every job to run and set `run-all=true` (defaults to `["release/*", "monochange/release/*", "refs/tags/v*"]`).
	#[serde(default)]
	branches: Option<Vec<String>>,
	/// Changed file globs that force every job to run and set `run-all=true` (defaults to `["Cargo.lock", "rust-toolchain.toml", ".github/workflows/**"]`).
	#[serde(default)]
	paths: Option<Vec<String>>,
	/// Per-job consecutive skips allowed on the main branch before forcing that job to run (defaults to `5`; does not set `run-all=true`).
	#[serde(default)]
	after_skips_on_main: Option<u32>,
}

/// File globs under `[ci.ignore]` that never trigger a job on their own unless rigor is `"pedantic"`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_ignore"))]
pub(crate) struct RawCiIgnore {
	/// Changed file globs that never trigger a job on their own unless rigor is `"pedantic"` (defaults to `["**/*.md", "docs/**"]`).
	#[serde(default)]
	paths: Option<Vec<String>>,
}

/// Built-in `[ci].model` mode (`"off"` or `"account"`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "ci_model_mode"))]
pub(crate) enum RawCiModelMode {
	/// Use only the deterministic workspace dependency graph (default).
	Off,
	/// Use monochange.dev account-managed models (reserved; not yet supported by this CLI version).
	Account,
}

impl RawCiModelMode {
	/// Stable `snake_case` name used in error messages.
	const fn as_str(self) -> &'static str {
		match self {
			Self::Off => "off",
			Self::Account => "account",
		}
	}
}

/// Model configuration under `[ci].model`: `"off"`, `"account"`, or a `[ci.model]` provider table.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(untagged, rename = "ci_model"))]
#[derive(Debug, Clone)]
pub(crate) enum RawCiModel {
	/// `"off"` runs only the workspace dependency graph; `"account"` is reserved for monochange.dev.
	Mode(RawCiModelMode),
	/// Legacy model identifier string paired with `[ci].provider`.
	#[cfg_attr(feature = "schema", schemars(skip))]
	LegacyName(String),
	/// Table form configuring an external AI provider.
	Table(RawCiModelTable),
}

impl<'de> Deserialize<'de> for RawCiModel {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: serde::Deserializer<'de>,
	{
		struct RawCiModelVisitor;

		impl<'de> serde::de::Visitor<'de> for RawCiModelVisitor {
			type Value = RawCiModel;

			fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
				formatter.write_str(r#""off", "account", or a `[ci.model]` table with `provider`"#)
			}

			fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
				match value {
					"off" => Ok(RawCiModel::Mode(RawCiModelMode::Off)),
					"account" => Ok(RawCiModel::Mode(RawCiModelMode::Account)),
					other => Ok(RawCiModel::LegacyName(other.to_string())),
				}
			}

			fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
			where
				A: serde::de::MapAccess<'de>,
			{
				let table = RawCiModelTable::deserialize(
					serde::de::value::MapAccessDeserializer::new(map),
				)?;

				Ok(RawCiModel::Table(table))
			}
		}

		deserializer.deserialize_any(RawCiModelVisitor)
	}
}

/// Optional per-rigor `noul` probability thresholds under `[ci.model.thresholds]`.
///
/// Each value is a decimal in `[0.0, 1.0]` converted to integer basis points
/// (`0..=10_000`) by rounding to the nearest basis point during validation.
/// The built-in thresholds (`0.70` / `0.50` / `0.30` / `0.05`) were checked post hoc against a 20-scenario held-out set: no missed must-run job at balanced, strict or pedantic for either model at these defaults (lenient is not covered); a tuned flat 0.65 vector was rejected (see `evals/ci-gatekeeper/report-decision-v2.md`).
/// Pin `[ci.model.thresholds]` if you need stable behaviour.
/// Use the default model `gpt-6-luna-decision` (`gemini-decision-1` remains available).
/// Valid only when `[ci.model].provider = "opencode-go-decision"`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_model_thresholds"))]
pub(crate) struct RawCiModelThresholds {
	/// Minimum `noul` probability to run a job at `lenient` rigor (`0.0` to `1.0`, default `0.70`).
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(range(min = 0.0, max = 1.0)))]
	lenient: Option<f64>,
	/// Minimum `noul` probability to run a job at `balanced` rigor (`0.0` to `1.0`, default `0.50`).
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(range(min = 0.0, max = 1.0)))]
	balanced: Option<f64>,
	/// Minimum `noul` probability to run a job at `strict` rigor (`0.0` to `1.0`, default `0.30`).
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(range(min = 0.0, max = 1.0)))]
	strict: Option<f64>,
	/// Minimum `noul` probability to run a job at `pedantic` rigor (`0.0` to `1.0`, default `0.05`).
	#[serde(default)]
	#[cfg_attr(feature = "schema", schemars(range(min = 0.0, max = 1.0)))]
	pedantic: Option<f64>,
}

/// External AI provider configuration under `[ci.model]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_model_provider"))]
pub(crate) struct RawCiModelTable {
	/// External AI provider name: `"opencode-go"`, `"opencode-go-decision"`, `"openrouter"`, `"cloudflare"`, `"jev"`, or `"openai-compatible"`.
	provider: String,
	/// Optional model identifier to request from the provider.
	#[serde(default)]
	name: Option<String>,
	/// Optional environment variable name holding the provider API key.
	#[serde(default)]
	api_key_env: Option<String>,
	/// Optional `https://` endpoint URL override for the provider.
	#[serde(default)]
	url: Option<String>,
	/// Optional per-rigor `noul` probability thresholds (valid only when `provider = "opencode-go-decision"`).
	#[serde(default)]
	thresholds: Option<RawCiModelThresholds>,
}

/// Configuration for one CI job under `[ci.jobs.<id>]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_job"))]
pub(crate) struct RawCiJob {
	/// Override `[ci].default` for this job: `"run"` or `"skip"`.
	#[serde(default)]
	default: Option<CiDefault>,
	/// Override `[ci].rigor` for this job: `"lenient"`, `"balanced"`, `"strict"`, or `"pedantic"`.
	#[serde(default)]
	rigor: Option<CiRigor>,
	/// Root packages (ids, names, globs, or cargo feature-selection tables) whose changes run this job.
	#[serde(default)]
	packages: Vec<RawCiJobPackage>,
	/// Non-package file globs whose changes run this job.
	#[serde(default)]
	paths: Vec<String>,
	/// Whether this job always runs regardless of the graph or model verdict.
	#[serde(default)]
	always: bool,
}

/// Raw `[ci.jobs.<id>].packages` entry: a bare name or a feature table.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(untagged))]
#[derive(Debug, Clone)]
pub(crate) enum RawCiJobPackage {
	/// Bare name: every feature, every edge (the conservative string form).
	Name(String),
	/// Table form pinning the cargo feature selection the job builds.
	Table(RawCiJobPackageTable),
}

impl<'de> Deserialize<'de> for RawCiJobPackage {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: serde::Deserializer<'de>,
	{
		struct RawCiJobPackageVisitor;

		impl<'de> serde::de::Visitor<'de> for RawCiJobPackageVisitor {
			type Value = RawCiJobPackage;

			fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
				formatter
					.write_str("a package name string or a feature-selection table with `name`")
			}

			fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
				Ok(RawCiJobPackage::Name(value.to_string()))
			}

			fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
			where
				A: serde::de::MapAccess<'de>,
			{
				let table = RawCiJobPackageTable::deserialize(
					serde::de::value::MapAccessDeserializer::new(map),
				)?;

				Ok(RawCiJobPackage::Table(table))
			}
		}

		deserializer.deserialize_any(RawCiJobPackageVisitor)
	}
}

/// Raw feature-selection table of one `packages` entry.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "ci_job_package"))]
pub(crate) struct RawCiJobPackageTable {
	/// Root package id, name, or glob.
	name: String,
	/// Extra features to enable on the root.
	#[serde(default)]
	features: Option<Vec<String>>,
	/// Whether the root's default feature is enabled; defaults to `true`.
	#[serde(default)]
	default_features: Option<bool>,
	/// Build with every feature; excludes `features` and `default_features`.
	#[serde(default)]
	all_features: bool,
}

/// Load `[ci]` settings from `monochange.toml`, applying defaults.
///
/// A missing `monochange.toml` yields the defaults; a malformed file, an
/// unknown provider, or mixing a legacy key with its replacement is a
/// configuration error.
#[tracing::instrument(skip_all)]
pub fn load_ci_settings(root: &Path) -> MonochangeResult<CiSettings> {
	let (_, raw) = load_raw_configuration(root)?;

	resolve_ci_settings(raw.ci)
}

/// Parse and resolve `[ci]` settings directly from a `monochange.toml` string.
pub(crate) fn parse_ci_settings_from_str(source: &str) -> MonochangeResult<CiSettings> {
	let raw: super::RawWorkspaceConfiguration = toml::from_str(source).map_err(|error| {
		MonochangeError::Config(format!("failed to parse monochange.toml: {error}"))
	})?;

	resolve_ci_settings(raw.ci)
}

/// Apply defaults to a raw `[ci]` table, reject old+new conflicts, and collect deprecation warnings.
pub(crate) fn resolve_ci_settings(raw: RawCiConfiguration) -> MonochangeResult<CiSettings> {
	let mut warnings = Vec::new();
	let legacy_ai_provider = raw
		.provider
		.as_deref()
		.filter(|provider| *provider != "graph")
		.map(ToString::to_string);
	let model = resolve_model(raw.provider, raw.model, &mut warnings)?;
	let rigor = resolve_rigor(
		raw.rigor,
		raw.ai_can_skip,
		legacy_ai_provider.as_deref(),
		&mut warnings,
	)?;
	let run_everything = resolve_run_everything(
		raw.run_everything,
		raw.unconditional_events,
		raw.unconditional_branches,
		raw.unconditional_paths,
		raw.max_skips_on_main,
		&mut warnings,
	)?;
	let ignore = resolve_ignore(raw.ignore, raw.ignore_paths, &mut warnings)?;
	let jobs = raw
		.jobs
		.into_iter()
		.map(|(id, job)| {
			let packages = job
				.packages
				.into_iter()
				.map(|package| resolve_job_package(&id, package))
				.collect::<MonochangeResult<Vec<_>>>()?;

			Ok((
				id,
				CiJob {
					default: job.default,
					rigor: job.rigor,
					packages,
					paths: job.paths,
					always: job.always,
				},
			))
		})
		.collect::<MonochangeResult<BTreeMap<_, _>>>()?;

	Ok(CiSettings {
		default: raw.default.unwrap_or(DEFAULT_CI_DEFAULT),
		rigor,
		model,
		run_everything,
		ignore,
		jobs,
		deprecation_warnings: warnings,
	})
}

/// Resolve `[ci].model` and legacy `[ci].provider`.
fn resolve_model(
	legacy_provider: Option<String>,
	raw_model: Option<RawCiModel>,
	warnings: &mut Vec<String>,
) -> MonochangeResult<CiModel> {
	match (legacy_provider, raw_model) {
		(Some(provider), Some(RawCiModel::Table(_))) => {
			Err(MonochangeError::Config(format!(
				"`[ci]` sets legacy `provider = \"{provider}\"` together with `[ci.model]`; remove `provider` and configure `[ci.model]` only"
			)))
		}
		(Some(provider), Some(RawCiModel::Mode(mode))) => {
			Err(MonochangeError::Config(format!(
				"`[ci]` sets legacy `provider = \"{provider}\"` together with `model = \"{}\"`; remove `provider` and use `model` only",
				mode.as_str()
			)))
		}
		(Some(provider), Some(RawCiModel::LegacyName(name))) => {
			resolve_legacy_provider(&provider, Some(name), warnings)
		}
		(Some(provider), None) => resolve_legacy_provider(&provider, None, warnings),
		(None, None | Some(RawCiModel::Mode(RawCiModelMode::Off))) => Ok(CiModel::Off),
		(None, Some(RawCiModel::Mode(RawCiModelMode::Account))) => Ok(CiModel::Account),
		(None, Some(RawCiModel::LegacyName(other))) => {
			Err(MonochangeError::Config(format!(
				r#"unsupported `[ci].model` value `{other}`; expected `"off"`, `"account"`, or `[ci.model] provider = ..., name = "{other}"`"#
			)))
		}
		(None, Some(RawCiModel::Table(table))) => resolve_model_table(table),
	}
}

/// Resolve legacy `[ci].provider` (with optional legacy string `[ci].model`).
fn resolve_legacy_provider(
	provider: &str,
	model_name: Option<String>,
	warnings: &mut Vec<String>,
) -> MonochangeResult<CiModel> {
	if !CI_PROVIDERS.contains(&provider) {
		return Err(MonochangeError::Config(format!(
			"unsupported `[ci]` provider `{provider}`; expected one of: {}",
			CI_PROVIDERS.join(", ")
		)));
	}

	if provider == "graph" {
		warnings.push(
			r#"`[ci].provider = "graph"` is deprecated; replace it with `[ci].model = "off"` (run `monochange migrate ci-config`)"#
				.to_string(),
		);

		if model_name.is_some() {
			warnings.push(
				r#"`[ci].model` as a bare model name string is deprecated; remove it when using `[ci].model = "off"`, or move it to `[ci.model].name`"#
					.to_string(),
			);
		}

		return Ok(CiModel::Off);
	}

	if model_name.is_some() {
		warnings.push(format!(
			"`[ci].provider = \"{provider}\"` and string `[ci].model` are deprecated; replace them with `[ci.model]` (`provider` and `name`) (run `monochange migrate ci-config`)"
		));
	} else {
		warnings.push(format!(
			"`[ci].provider = \"{provider}\"` is deprecated; replace it with `[ci.model]` (`provider = \"{provider}\"`) (run `monochange migrate ci-config`)"
		));
	}

	Ok(CiModel::Provider(CiModelProvider {
		provider: provider.to_string(),
		name: model_name,
		api_key_env: None,
		url: None,
		thresholds: None,
	}))
}

/// Resolve `[ci.model]` table.
fn resolve_model_table(table: RawCiModelTable) -> MonochangeResult<CiModel> {
	if table.provider == "graph" {
		return Err(MonochangeError::Config(format!(
			r#"unsupported `[ci.model]` provider `graph`; use `[ci].model = "off"` for graph-only mode, or one of: {}"#,
			CI_MODEL_PROVIDERS.join(", ")
		)));
	}

	if !CI_MODEL_PROVIDERS.contains(&table.provider.as_str()) {
		return Err(MonochangeError::Config(format!(
			"unsupported `[ci.model]` provider `{}`; expected one of: {}",
			table.provider,
			CI_MODEL_PROVIDERS.join(", ")
		)));
	}

	let url = match table.url {
		Some(raw_url) => {
			let trimmed = raw_url.trim();
			let after_scheme = trimmed
				.get(.."https://".len())
				.filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
				.and_then(|_| trimmed.get("https://".len()..));
			let has_host = after_scheme.is_some_and(|rest| {
				let host = rest.split(['/', '?', '#']).next().unwrap_or("");
				!host.is_empty() && !host.chars().any(char::is_whitespace)
			});

			if !has_host {
				return Err(MonochangeError::Config(format!(
					"`[ci.model].url` must use an `https://` URL with a host, got `{raw_url}`"
				)));
			}

			Some(trimmed.to_string())
		}
		None => None,
	};

	let thresholds = resolve_model_thresholds(&table.provider, table.thresholds)?;

	Ok(CiModel::Provider(CiModelProvider {
		provider: table.provider,
		name: table.name,
		api_key_env: table.api_key_env,
		url,
		thresholds,
	}))
}

/// Validate and merge `[ci.model.thresholds]`, converting decimals to integer basis points.
fn resolve_model_thresholds(
	provider: &str,
	raw: Option<RawCiModelThresholds>,
) -> MonochangeResult<Option<CiModelThresholds>> {
	if provider != "opencode-go-decision" {
		if raw.is_some() {
			return Err(MonochangeError::Config(format!(
				r#"`[ci.model.thresholds]` is only supported when `[ci.model].provider = "opencode-go-decision"`, not `{provider}`"#
			)));
		}

		return Ok(None);
	}

	let Some(raw) = raw else {
		return Ok(Some(DEFAULT_DECISION_THRESHOLDS));
	};

	let merged = CiModelThresholds {
		lenient_bps: resolve_threshold_bps(
			"lenient",
			raw.lenient,
			DEFAULT_DECISION_THRESHOLDS.lenient_bps,
		)?,
		balanced_bps: resolve_threshold_bps(
			"balanced",
			raw.balanced,
			DEFAULT_DECISION_THRESHOLDS.balanced_bps,
		)?,
		strict_bps: resolve_threshold_bps(
			"strict",
			raw.strict,
			DEFAULT_DECISION_THRESHOLDS.strict_bps,
		)?,
		pedantic_bps: resolve_threshold_bps(
			"pedantic",
			raw.pedantic,
			DEFAULT_DECISION_THRESHOLDS.pedantic_bps,
		)?,
	};

	if !(merged.pedantic_bps <= merged.strict_bps
		&& merged.strict_bps <= merged.balanced_bps
		&& merged.balanced_bps <= merged.lenient_bps)
	{
		return Err(MonochangeError::Config(format!(
			"`[ci.model.thresholds]` must satisfy `pedantic <= strict <= balanced <= lenient`, got pedantic={}, strict={}, balanced={}, lenient={}",
			merged.format_threshold(CiRigor::Pedantic),
			merged.format_threshold(CiRigor::Strict),
			merged.format_threshold(CiRigor::Balanced),
			merged.format_threshold(CiRigor::Lenient),
		)));
	}

	Ok(Some(merged))
}

/// Validate a decimal probability in `[0.0, 1.0]` and round it to the nearest basis point.
fn resolve_threshold_bps(
	name: &str,
	value: Option<f64>,
	default_bps: u16,
) -> MonochangeResult<u16> {
	let Some(value) = value else {
		return Ok(default_bps);
	};

	if !value.is_finite() || !(0.0..=1.0).contains(&value) {
		return Err(MonochangeError::Config(format!(
			"`[ci.model.thresholds].{name}` must be a finite number between 0.0 and 1.0, got `{value}`"
		)));
	}

	let rounded = (value * f64::from(MAX_DECISION_THRESHOLD_BPS)).round();

	Ok((rounded as u16).min(MAX_DECISION_THRESHOLD_BPS))
}

/// Resolve `[ci].rigor` and legacy `[ci].ai_can_skip`.
///
/// A legacy config naming an AI `provider` (`!= "graph"`) with neither `rigor`
/// nor `ai_can_skip` preserves the previous `ai_can_skip = false` default by
/// resolving to `CiRigor::Strict` with a deprecation warning. New-shape configs
/// and `provider = "graph"` default to `CiRigor::Balanced`.
fn resolve_rigor(
	rigor: Option<CiRigor>,
	ai_can_skip: Option<bool>,
	legacy_ai_provider: Option<&str>,
	warnings: &mut Vec<String>,
) -> MonochangeResult<CiRigor> {
	match (rigor, ai_can_skip) {
		(Some(new_rigor), Some(legacy)) => {
			Err(MonochangeError::Config(format!(
				"`[ci]` sets legacy `ai_can_skip = {legacy}` together with `rigor = \"{new_rigor}\"`; remove `ai_can_skip` and use `rigor` only"
			)))
		}
		(Some(new_rigor), None) => Ok(new_rigor),
		(None, Some(true)) => {
			warnings.push(
				r#"`[ci].ai_can_skip = true` is deprecated; replace it with `[ci].rigor = "balanced"` (run `monochange migrate ci-config`)"#
					.to_string(),
			);
			Ok(CiRigor::Balanced)
		}
		(None, Some(false)) => {
			warnings.push(
				r#"`[ci].ai_can_skip = false` is deprecated; replace it with `[ci].rigor = "strict"` (run `monochange migrate ci-config`)"#
					.to_string(),
			);
			Ok(CiRigor::Strict)
		}
		(None, None) => {
			if let Some(provider) = legacy_ai_provider {
				warnings.push(format!(
					"`[ci].provider = \"{provider}\"` without `rigor` or `ai_can_skip` defaults to `rigor = \"strict\"` (matching the previous `ai_can_skip = false` default); migrate to `[ci.model]` and set `rigor` explicitly (run `monochange migrate ci-config`)"
				));
				Ok(CiRigor::Strict)
			} else {
				Ok(DEFAULT_CI_RIGOR)
			}
		}
	}
}

/// Resolve `[ci.run_everything]` and legacy unconditional / skip-limit keys.
fn resolve_run_everything(
	table: Option<RawCiRunEverything>,
	legacy_events: Option<Vec<String>>,
	legacy_branches: Option<Vec<String>>,
	legacy_paths: Option<Vec<String>>,
	legacy_max_skips: Option<u32>,
	warnings: &mut Vec<String>,
) -> MonochangeResult<CiRunEverything> {
	let table = table.unwrap_or_default();

	let events = resolve_legacy_field(
		table.events,
		legacy_events,
		"unconditional_events",
		"run_everything.events",
		default_run_everything_events,
		warnings,
	)?;
	let branches = resolve_legacy_field(
		table.branches,
		legacy_branches,
		"unconditional_branches",
		"run_everything.branches",
		default_run_everything_branches,
		warnings,
	)?;
	let paths = resolve_legacy_field(
		table.paths,
		legacy_paths,
		"unconditional_paths",
		"run_everything.paths",
		default_run_everything_paths,
		warnings,
	)?;
	let after_skips_on_main = resolve_legacy_field(
		table.after_skips_on_main,
		legacy_max_skips,
		"max_skips_on_main",
		"run_everything.after_skips_on_main",
		|| DEFAULT_AFTER_SKIPS_ON_MAIN,
		warnings,
	)?;

	Ok(CiRunEverything {
		events,
		branches,
		paths,
		after_skips_on_main,
	})
}

/// Resolve `[ci.ignore]` and legacy `[ci].ignore_paths`.
fn resolve_ignore(
	table: Option<RawCiIgnore>,
	legacy_paths: Option<Vec<String>>,
	warnings: &mut Vec<String>,
) -> MonochangeResult<CiIgnore> {
	let table = table.unwrap_or_default();
	let paths = resolve_legacy_field(
		table.paths,
		legacy_paths,
		"ignore_paths",
		"ignore.paths",
		default_ignore_paths,
		warnings,
	)?;

	Ok(CiIgnore { paths })
}

/// Resolve one pair of new and legacy keys, rejecting conflicts and recording deprecations.
fn resolve_legacy_field<T>(
	new_value: Option<T>,
	legacy_value: Option<T>,
	legacy_name: &str,
	new_name: &str,
	default: impl FnOnce() -> T,
	warnings: &mut Vec<String>,
) -> MonochangeResult<T> {
	match (new_value, legacy_value) {
		(Some(_), Some(_)) => {
			Err(MonochangeError::Config(format!(
				"`[ci]` sets legacy `{legacy_name}` together with `{new_name}`; remove `{legacy_name}` and use `{new_name}` only"
			)))
		}
		(Some(value), None) => Ok(value),
		(None, Some(value)) => {
			warnings.push(format!(
				"`[ci].{legacy_name}` is deprecated; replace it with `[ci].{new_name}` (run `monochange migrate ci-config`)"
			));
			Ok(value)
		}
		(None, None) => Ok(default()),
	}
}

/// Resolve one `packages` entry, rejecting contradictory selections.
///
/// `all_features = true` excludes `features` and `default_features`, and globs
/// must keep the all-features form because a glob expands to many packages
/// that share no feature set.
fn resolve_job_package(job_id: &str, package: RawCiJobPackage) -> MonochangeResult<CiJobPackage> {
	let (name, selection) = match package {
		RawCiJobPackage::Name(name) => (name, FeatureSelection::AllFeatures),
		RawCiJobPackage::Table(table) => {
			if table.all_features && (table.features.is_some() || table.default_features.is_some())
			{
				return Err(MonochangeError::Config(format!(
					"job `{job_id}` package `{}` sets `all_features = true` together with `features` or `default_features`; choose one form",
					table.name
				)));
			}

			let selection = if table.all_features {
				FeatureSelection::AllFeatures
			} else if table.default_features.unwrap_or(true) {
				FeatureSelection::DefaultsPlus(table.features.unwrap_or_default())
			} else {
				FeatureSelection::Only(table.features.unwrap_or_default())
			};

			(table.name, selection)
		}
	};

	if selection != FeatureSelection::AllFeatures && name.contains(['*', '?', '[', ']']) {
		return Err(MonochangeError::Config(format!(
			"job `{job_id}` package `{name}` combines a glob with a feature selection; globs always resolve to every feature"
		)));
	}

	Ok(CiJobPackage { name, selection })
}

/// Default `[ci.run_everything].events`.
fn default_run_everything_events() -> Vec<String> {
	DEFAULT_UNCONDITIONAL_EVENTS
		.iter()
		.map(|value| (*value).to_string())
		.collect()
}

/// Default `[ci.run_everything].branches`.
fn default_run_everything_branches() -> Vec<String> {
	DEFAULT_UNCONDITIONAL_BRANCHES
		.iter()
		.map(|value| (*value).to_string())
		.collect()
}

/// Default `[ci.run_everything].paths`.
fn default_run_everything_paths() -> Vec<String> {
	DEFAULT_UNCONDITIONAL_PATHS
		.iter()
		.map(|value| (*value).to_string())
		.collect()
}

/// Default `[ci.ignore].paths`.
fn default_ignore_paths() -> Vec<String> {
	DEFAULT_IGNORE_PATHS
		.iter()
		.map(|value| (*value).to_string())
		.collect()
}

#[cfg(test)]
#[path = "__tests__/ci_tests.rs"]
mod tests;
