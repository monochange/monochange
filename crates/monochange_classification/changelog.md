# Changelog

All notable changes to this crate are documented here. See [keep a changelog](https://keepachangelog.com/en/1.1.0/) for the format.

## monochange_classification [0.5.1](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.5.1) (2026-12-30)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.5.1.**

## monochange_classification [0.5.0](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.5.0) (2026-12-27)

### 💥 Breaking Change

#### Reconcile breaking changes with pull request declarations

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #978](https://github.com/monochange/monochange/pull/978)

> Schema 0.5 adds a required `breaking_changes` array. Update strict validators to `classification.v0.5.schema.json` for 0.5 reports and keep the previous schema for saved 0.4 reports.

Rust consumers can replace manual joins between `report.packages`, findings and changesets with `report.breaking_changes()`. Each entry provides the package, status, strongest declaration and finding IDs. The accessor also works on older deserialized reports. Existing Rust struct literals remain valid.

```sh
monochange change classify --base origin/main --format json |
  jq '.breaking_changes[] | {package_id, status, finding_ids}'
```

The schema version follows the crate's pre-1.0 release policy. A major changeset advances the minor version from 0.4 to 0.5.

### 🐛 Fixed

- **Keep earlier CLI breaks in the release floor.** Previously, `monochange change classify --format json` could blame a follow-up pull request for an option removed on the base branch. The same command now keeps the removal in `decision.release_floor` and flags uncertain attribution with `decision.review_required`. When the release commit is the base and the checkout matches the candidate, the removal also raises `decision.enforceable_minimum` to `major`, even if the library API stayed compatible. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #978](https://github.com/monochange/monochange/pull/978)

#### Classify pull requests more than twice as fast

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #990](https://github.com/monochange/monochange/pull/990)

`monochange change classify` spends far less time waiting for git and parsing Rust. Classifying eight commits of the monochange repository starts 38 git processes instead of 261 and uses about 40% of the CPU time it did before. `monochange step affected-packages --verify` starts 11 git processes for the same range instead of 36. Reports are unchanged.

Each comparison now reads the files of every changed package through one `git cat-file --batch` process. A Rust file that is identical in several comparisons is parsed once, and tags that point to the same release commit are compared once.

Classifying uncommitted changes also reuses the file times in the repository's own index. Git then reads only the edited files instead of the whole repository.

## monochange_classification [0.4.16](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.16) (2026-12-14)

### 🚀 Feature

#### Reduce CLI binary size by 33.8% and accelerate discovery, linting, and analysis

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #965](https://github.com/monochange/monochange/pull/965)

Optimize the `monochange` CLI binary size and runtime performance across discovery, linting, release preparation, and semantic change analysis, while removing dead internal code:

- **Binary size (-33.8%: 24.36 MiB → 16.13 MiB)**: replace `octocrab` with direct `reqwest` GitHub REST calls, drop unused `octocrab` and `miette` dependencies, trim Cargo features across workspace crates, de-monomorphize `versioned_files.rs`, and configure `[profile.dist]` with `opt-level = "s"`.
- **Workspace discovery & linting (2.1×–3.2× faster)**: add `PackageRecord::new_normalized` and `DiscoveryPathFilter::from_normalized_root`, share cached root-ignore metadata and direct bounded glob walks via `workspace_glob_paths_many_with_filter`, parallelize manifest parsing and lint suites while avoiding inner Rayon contention, and cache compiled lint globs and `minijinja` environments.
- **Changeset loading, analysis & release preparation (2.9× faster `analyze`)**: add a zero-allocation scalar frontmatter fast path in `monochange_config`, share one `ChangesetLoadContext` during validation, fast-path `monochange_analysis` to the working tree when discovery files are unchanged, read `.git/HEAD` directly for `git_current_branch`, use cached `git_binary()` paths, overlap cache validation checks in `prepared_release_cache`, and fix `step display-versions --dry-run --format json`.
- **Dead code cleanup**: remove unused internal helpers (`LintRuleConfigExt`, `read_git_commit_message`, duplicate `render_unified_file_diff`, 7 duplicate non-context config helpers, and unused `templates/release-cut.yml`) and stale `#[allow(dead_code)]` attributes.

The release binary and the faster commands can be checked with:

```text
monochange --version
monochange analyze --format json
```

### 🐛 Fixed

#### Accelerate semantic analyzers, npm CLI startup, and worker git exports

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #969](https://github.com/monochange/monochange/pull/969)

`monochange_cargo` no longer holds the analyzer state mutex across `cargo-semver-checks` or git subprocesses, pools `CARGO_TARGET_DIR` directories for reuse across runs, and executes uncached matrix cells concurrently.

`monochange_npm` adds `NpmSemanticAnalyzerSession` and `semantic_analyzer_session()` backed by a reusable `--worker` Node pool, precomputes O(1) virtual directory indexes, caches disk/lib lookups, shares a single TypeScript printer, and enables `skipDefaultLibCheck` in `typescript_analyzer.mjs`. `monochange_analysis` wires `NpmSemanticAnalyzerSession` into `AnalysisSession`.

`monochange_ecmascript` adds `diff_exported_symbols_between_snapshots(...)` to skip parsing unchanged modules and non-exporting files, wired into `monochange_npm` and `monochange_deno`. `monochange_classification` hoists `git tag --merged` once per classification run and replaces the quadratic tag substring scan with an O(1) prefix/suffix matcher.

`@monochange/cli` adds an atomic POSIX `postinstall` script (`bin/postinstall.js`) that swaps `bin/monochange.js` with the verified native binary on npm/bun installs while leaving Windows, pnpm, yarn, and read-only installs on the JavaScript launcher. `@monochange/feedback-worker` streams `git cat-file --batch` incrementally with bounded write concurrency and exports `exportRepositoryDigests(...)`. `monochange_feedback` adds `.pubignore` to exclude tests and native example build scaffolding from pub.dev tarballs.

#### Reduce `monochange` CLI binary size by 2.23 MiB (-14.4%) and enforce a CI size budget

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #970](https://github.com/monochange/monochange/pull/970)

Replace heavy single-purpose dependencies and duplicate serde monomorphizations in the `monochange` binary while keeping full functional and snapshot parity:

- Replace `taplo` in `monochange_config::format_workspace_configuration` with native `toml_edit` formatting, eliminating `taplo`/`rowan` and speeding up `monochange format --check`.
- Replace `rmcp` and `schemars` in `monochange mcp` with a lightweight stdio JSON-RPC 2.0 server exposing the same 12 tools, schemas, and structured outputs. The `mcp` feature no longer pulls in `rmcp`.
- Replace `similar` in `monochange` diff rendering with a small internal Myers unified-diff implementation.
- Replace `oxc_parser` (`oxc_allocator`, `oxc_ast`, `oxc_parser`, `oxc_span`) in `monochange_ecmascript` with a zero-dependency JavaScript/TypeScript top-level export scanner.
- Eliminate duplicate `serde_json` `SliceRead` and `PrettyFormatter` monomorphizations across `monochange`, `monochange_classification`, `monochange_hosting`, `monochange_forgejo`, `monochange_github`, `monochange_npm`, and `monochange_deno`.
- Lock in the reduction with `scripts/cli-binary-size-baseline.json` and `scripts/binary-size.ts check` in CI:

```bash
cargo build --profile dist --locked -p monochange --bin monochange
node scripts/binary-size.ts check --bin target/dist/monochange
```

## monochange_classification [0.4.15](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.15) (2026-12-10)

### 🐛 Fixed

#### Revamp CLI help, MCP descriptions, bundled agent skill, and MDT crate docs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

Reorganizes and validates the CLI, MCP server, bundled agent skill, and Rust crate documentation against current workspace behavior from shared `mdt` templates:

- **Self-sufficient CLI help and MCP guidance**: Updates root and subcommand `--help` text (`cli.rs`, `cli_after_long_help.md`) and `monochange mcp` tool descriptions (`mcp.rs`) to document all supported ecosystems, the 12 MCP tools, the `skip_cli_snapshots = true` safety boundary, and offline skill commands (`monochange skill`, `monochange skill read <topic>`).
- **Complete 24-file bundled agent skill**: Expands `@monochange/skill` and `crates/monochange/skill/` with dedicated modules for ecosystems (`ecosystems`), MCP integration (`mcp`), rolling/cut release workflows (`release-workflows`), conditional CI gating (`ci-gatekeeper`), and product feedback components (`feedback`), alongside refreshed agent-grade examples (`mixed-workspace`, `mcp-and-ci`).
- **Unified MDT crate documentation**: Moves all publishable crates from `#![doc = include_str!("crate_docs.md")]` to direct `//!` module doc comments synchronized with crate `readme.md` files via `.templates/crates.t.md`, cleans superfluous inline comments, and fixes misplaced rustdoc comments in `monochange_go` and `xtask`.

## monochange_classification [0.4.14](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.14) (2026-12-04)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.14.**

## monochange_classification [0.4.13](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.13) (2026-12-03)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.13.**

## monochange_classification [0.4.12](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.12) (2026-11-28)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.12.**

## monochange_classification [0.4.11](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.11) (2026-11-27)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.11.**

## monochange_classification [0.4.10](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.10) (2026-11-25)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.10.**

## monochange_classification [0.4.9](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.9) (2026-11-08)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.9.**

## monochange_classification [0.4.8](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.8) (2026-10-22)

### 🚀 Feature

#### Validate native package ecosystems and publish registries

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #830](https://github.com/monochange/monochange/pull/830)

Configuration, release-record, and classification schemas now accept `swift`, `cocoapods`, and `gradle` ecosystem values. Configuration and release records also recognize the `cocoapods_trunk` and `maven_central` registries.

Consumers validating native package declarations against generated schemas can use the new values directly:

```toml
[package.android]
path = "platforms/android"
type = "gradle"
```

Refresh cached schema assets before validating configurations or release records containing these values.

## monochange_classification [0.4.7](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.7) (2026-10-21)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.7.**

## monochange_classification [0.4.6](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.6) (2026-10-21)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.6.**

## monochange_classification [0.4.5](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.5) (2026-10-20)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.5.**

## monochange_classification [0.4.4](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.4) (2026-10-19)

<details>
<summary><strong>🔨 Refactor</strong></summary>

- **Readability formatting across the workspace.** Apply monostyle's formatter-safe whitespace conventions and dprint normalization across every crate — blank-line separation around control flow and consistent formatting only, with no behavior changes. The repository now scores 84.5 overall on monostyle (readability 89.6) and gates future changes through `lint:monostyle`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #793](https://github.com/monochange/monochange/pull/793)

</details>

## monochange_classification [0.4.3](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.3) (2026-10-08)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.3.**

## monochange_classification [0.4.2](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.2) (2026-10-07)

### Changed

- **No package-specific changes were recorded; `monochange_classification` was updated to 0.4.2.**

## monochange_classification [0.4.1](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.1) (2026-10-06)

### 🐛 Fixed

#### Use the coloured monochange identity in documentation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #749](https://github.com/monochange/monochange/pull/749)

The README, crate documentation, and guide now use the selected flowing monochange mark in violet and indigo, with matching light and dark wordmarks. Square mark-only images keep the identity readable in organization avatars, Rust documentation navigation, and browser tabs.

Existing Rust documentation image URLs remain valid and receive the new artwork when this change reaches the default branch. No API, configuration, or release behavior changes.

## monochange_classification [0.2.0](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.2.0) (2026-09-19)

### 💥 Breaking Change

#### Report a break against main separately from the release verdict

- `decision.release_impact` reports the compatibility impact measured between the package's latest release and the candidate. A pull request that only changes an API the latest release never contained now reads `compatibility_impact: breaking` with `release_impact: additive`.
- `decision.proposed_changeset_bump` and `decision.enforceable_minimum` are capped by the release comparison, so a modeled finding can no longer propose a bump higher than the release-relative bump for the same package. Nobody holding the latest release can observe a break in an item that the release comparison does not show as changed.
- Unmodeled findings stay uncapped. They are the safety floor for a surface the analyzers cannot model, and the release comparison cannot refute them.
- `decision.release_floor` reports the accumulated unreleased bump without inheriting a break that only exists against the default branch.
- The classification report contract advances to `schema_version` `0.2`: `decision.release_impact` is new, and `decision.proposed_changeset_bump`, `decision.enforceable_minimum`, and `decision.release_floor` can be lower than in `0.1` for the same pull request.

```json
{
	"compatibility_impact": "breaking",
	"release_impact": "additive",
	"proposed_changeset_bump": "minor",
	"release_floor": "minor"
}
```

No configuration change is required. Re-run `monochange change classify` to pick up the release-relative verdict.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #712](https://github.com/monochange/monochange/pull/712)

### 🚀 Feature

#### Skip change classification on release pull requests and rename the `unknown` impact

- New crate `monochange_classification` owns the classification report contract and its schema, versioned independently of the release train.

- `monochange change classify` accepts `--label` and reads `[changesets.classification].skip_labels` (default `["release"]`). A matching label reports `skipped: true`, analyzes no packages, and exits successfully, so the release pull request monochange opens is no longer classified.
- The `unknown` compatibility impact is now `unmodeled`. The change is still outside the analyzer's modeled public surface, but the package itself is supported, so the previous name overstated how much was unknown.
- The `change-classification` GitHub Action gained a `labels` input and defaults it to the current pull request's labels. A skipped run deletes any comment left from an earlier revision.

```toml
[changesets.classification]
# Set to [] to classify every pull request.
skip_labels = ["release"]
```

```bash
monochange change classify --format json --label release
```

The published configuration contract gained `[changesets.classification]`, so the schemas advance to `v0.7`; the `0.6` → `0.7` migration edge accepts existing release records unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #709](https://github.com/monochange/monochange/pull/709)

### 🐛 Fixed

#### Accept `monochange_snapshot::SnapshotView` in the public snapshot helper

`monochange_classification` publicly depends on `monochange_snapshot`, and `run_package_snapshot` exposes a type from it directly:

```rust
pub fn run_package_snapshot(
	root: &Path,
	package_id: &str,
	save: bool,
	view: monochange_snapshot::SnapshotView,
) -> MonochangeResult<String>
```

`SnapshotView` is not re-exported from this crate, so callers must depend on `monochange_snapshot` to name the argument. That makes `monochange_snapshot` part of this package's consumer-visible surface rather than a private implementation detail: a breaking change to `SnapshotView` reaches callers of this function without any change here.

`monochange_snapshot` gained an opt-in `schema` feature and is released as `0.1.1`, so this changeset records the coupling for review. No signature changed and no caller needs to update anything. Pass `monochange_snapshot::SnapshotView::Index` for the compact surface used by the release workflow, or re-export the enum and re-classify once the analyzer models re-exports precisely.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #711](https://github.com/monochange/monochange/pull/711) · _Related issues:_ [#705](https://github.com/monochange/monochange/issues/705)

## monochange_classification [0.3.0](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.3.0) (2026-09-28)

### 💥 Breaking Change

#### Scope the classified bump to the pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #730](https://github.com/monochange/monochange/pull/730) · _Closed issues:_ [#706](https://github.com/monochange/monochange/issues/706)

- `decision.pull_request_changes` reports whether this contribution touches the package. When it is `false`, every finding came from the `release` or `releaseToDefault` interval, so `decision.proposed_changeset_bump` and `decision.enforceable_minimum` are `none`, `decision.review_required` is `false`, and the accumulated change appears only in `decision.release_floor` and `decision.release_impact`. The net candidate and the local working tree set the flag; the release comparisons never do.
- A pending changeset for a package the pull request does not modify still reports `action: review` with the summary `the pull request does not change this package; the pending changeset intent needs review`, because a changeset can intentionally describe a consumer-facing effect implemented in another package. It no longer escalates the bump or the review verdict for work an earlier merge introduced.
- The Cargo analyzer classifies a pure append to a public `const`/`static` whose declared type is `&[T]`, `[T; N]`, or `Vec<T>` and whose initializer is a literal as `additive`/`minor` with high confidence, matching `cargo semver-checks`. A removal, a reorder, an element edit, a changed element type, or a non-literal initializer stays conservative.

```json
{
	"compatibility_impact": "compatible",
	"release_impact": "breaking",
	"pull_request_changes": false,
	"proposed_changeset_bump": "none",
	"release_floor": "major",
	"review_required": false
}
```

The classification report contract advances to `schema_version` `0.3` (`SCHEMA_VERSION` regenerated with a frozen `classification.v0.3.schema.json`; the shipped v0.1 and v0.2 assets are untouched, and the schemas reference page lists the new asset). `decision.pull_request_changes` is new, and `decision.proposed_changeset_bump`, `decision.enforceable_minimum`, and `decision.review_required` can be lower for a package this pull request does not touch.

No configuration change is required. Re-run `monochange change classify` to pick up the pull-request-scoped verdict.

## monochange_classification [0.4.0](https://github.com/monochange/monochange/releases/tag/monochange_classification/v0.4.0) (2026-09-30)

### 💥 Breaking Change

#### Keep classification reports specific to the pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #743](https://github.com/monochange/monochange/pull/743)

- The report records the commits it compared in the new top-level `base_commit` and `head_commit` fields. Match `head_commit` with the pull request head to confirm a saved report is current; a changed `base_commit` shows the base branch moved since the report was built.
- Markdown and text reports list only findings the pull request produced under each package. A finding whose `comparisons` contain only `release` and `release_to_default` now appears under "Unreleased changes already on `<base>` (not part of this pull request)" and no longer counts toward the package's findings. The JSON `findings` array is unchanged, because the release floor still needs that evidence.
- `--base` is documented as the pull request's base branch. Pass it for a stacked pull request so the classifier does not attribute the parent branch's changes to the child:

```bash
monochange change classify --base origin/feature/parent --head "$PR_HEAD_SHA" --format json
```

The classification report contract advances to `schema_version` `0.4` with a frozen `classification.v0.4.schema.json`. The change is additive: readers of `0.3` reports keep working.

### 🐛 Fixed

- **Correct missing release-baseline diagnostics.** Report `no matching release tag found for this package` when classification has no release baseline. The diagnostic no longer claims that the tag lookup filters by Git reachability. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/monochange/monochange/pull/738)

## [0.1.0] - 2026-09-15

- Initial classification contract: compatibility findings, package decisions, and the skipped-report state.
