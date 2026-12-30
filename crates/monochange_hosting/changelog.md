# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## [0.27.2](https://github.com/monochange/monochange/releases/tag/v0.27.2) (2026-12-30)

### Changed

- **No package-specific changes were recorded; `monochange_hosting` was updated to 0.27.2 as part of group `main`.**

## [0.27.1](https://github.com/monochange/monochange/releases/tag/v0.27.1) (2026-12-27)

### 🚀 Feature

#### Preserve exact original length when shortening cohort release requests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1018](https://github.com/monochange/monochange/pull/1018)

Cohort release pull requests now report the true character count of the full body before shortening, so body-limit warnings and truncation metadata no longer carry an off-by-one error. Standard prepared release bodies reserve only their heading layout, keeping exact-fit requests complete and honoring body limits when truncation removes the heading.

`monochange_hosting::cohort` adds `build_prepared_cohort_change_request_with_fingerprint` for callers whose builder renders the standard prepared-release heading. Existing generic builders keep their worst-case reservation and custom layout, while the prepared-body builder budgets only the standard header overhead. Provider crates keep their interfaces and inherit the corrected prepared-body handling:

```rust
use monochange_hosting::cohort::build_prepared_cohort_change_request_with_fingerprint;

let request = build_prepared_cohort_change_request_with_fingerprint(
    &source,
    &cohort,
    &upstreams,
    None,
    |bounded| build_source_change_request(bounded, &manifest),
)?;
```

#### Name frozen cut branches and metadata per release cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1013](https://github.com/monochange/monochange/pull/1013)

Provider integrations can now give each release cohort its own frozen cut branches and record the owner in the cut metadata, so two cohorts that cut the same version no longer share a branch.

`resolve_cohort_cut_branches` takes the cohort's effective settings and its own manifest. `{{ cohort }}` in `cut.branch_template` renders as the cohort id:

```rust
use monochange_core::cohort::CohortSelector;
use monochange_hosting::cut::resolve_cohort_cut_branches;

let cohort = CohortSelector::named("backend")?;
let branches = resolve_cohort_cut_branches(&source, &manifest, &cohort)?;

// With branch_template = "release/{{ cohort }}/{{ cut_id }}"
assert_eq!(branches.cut_base_branch, "release/backend/v1.4.0");
assert_eq!(branches.head_branch, "monochange/release/backend/v1.4.0");
```

A named cohort's head branch is always `{branch_prefix}/{cohort}/{cut_id}`. The function returns an error for unsupported placeholders, invalid Git branch names, and branches that cannot exist next to each other.

`CohortCutMetadata` adds `"cohort": "backend"` to the cut metadata JSON of named cohorts. Write it with `render_cohort_cut_metadata_comment` and read it with `parse_cohort_cut_metadata_comment(body, branch_prefix, cohorts)`, where `cohorts` lists the owners you accept. The parser returns `None` when the body has no cut metadata. It returns an error for duplicate or incomplete blocks, invalid or unexpected cohorts, and blocks whose head branch or release cohort marker belongs to another cohort.

`resolve_cut_branches`, `CutMetadata`, and `parse_cut_metadata_comment` are unchanged. Metadata without `cohort` belongs to the `default` cohort, which writes the same JSON as before. `parse_cut_metadata_comment` ignores `cohort`, so use the new parser wherever a workspace can have named cohorts.

#### Show and check dependencies on unreleased cohorts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1001](https://github.com/monochange/monochange/pull/1001)

A cohort can be released before the changes it needs from another cohort. Release pull requests now show this, and publish readiness can stop it. Workspaces without `[cohort.*]` are unaffected.

**Release pull requests:** The body lists every other cohort that has pending changesets for a package or group the release depends on. It is rebuilt on every update:

```markdown
- cohort: `backend`
- unreleased changes in upstream cohorts (release them first if this release needs their changes):
  - `sdk`: `core`
```

**Publish readiness:** `monochange publish readiness` checks that the registry of each upstream package serves a version in the required range. By default, a missing version is a warning and the status does not change. To block the package instead, use the new option:

```bash
monochange publish readiness --from HEAD --cross-cohort-dependencies block
```

In a workflow, set the step input:

```toml
[cli.publish-check]
steps = [
	{ type = "PublishReadiness", inputs = { from = "HEAD", cross_cohort_dependencies = "block" } },
]
```

Each entry in `order_findings` that comes from this check has a `kind`: `upstream_version_missing`, `upstream_lookup_failed`, `upstream_requirement_unverified`, or `dependency_blocked`. With `block`, a failed lookup blocks as well. The command still exits successfully when packages are blocked, so read `status` from its JSON output.

`plan-publish-rate-limits --readiness` repeats the check for an artifact written with `block`, and fails when no package is ready.

In `monochange_hosting`, `build_cohort_change_request_with_upstreams` builds a request that includes the list. In `monochange_publish`, `registry_installable_versions` returns the versions of a package that are not yanked, and `go_proxy_version_exists` checks one Go module version:

```rust
let versions =
	registry_installable_versions(&client, &endpoints, RegistryKind::CratesIo, "core").await?;
```

#### Record the inputs of a cohort's release in its release pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1005](https://github.com/monochange/monochange/pull/1005)

The hidden marker at the end of a rolling cohort's release pull request now also holds two digests, so later automation can tell whether preparing the release again would use the same recorded inputs:

```html
<!-- monochange:cohort-meta {"cohort":"backend","changesets":"v1:<sha256>","writes":"v1:<sha256>"} -->
```

- **`changesets`** covers the path and contents of every changeset the release was planned from.
- **`writes`** covers the monochange configuration, the cohort's prerelease state and release records, and every file the release may write, as they were before the release changed them. It also covers the versions and bumps behind the plan, and the unreleased upstream cohorts that the pull request lists.

A dry run and a real run of the same release record the same digests, whatever the checkout's directory. Commit ids and the contents of source files that the release does not write are not recorded themselves. They can still change `writes` through a bump: preparing a release compares source code, so a source-only change that raises a pending bump changes the digest. To compare, preview the release request and read its marker:

```bash
monochange run release-pr --cohort backend --dry-run --format json --jq .release_request.body
```

The marker only names the cohort, as before, when the digests could not cover every input or do not fit:

- an input cannot be read, is reached through a symbolic link, is not a regular file, or is outside the workspace. An input that does not exist is recorded as missing.
- a lockfile command changed a file other than a known lockfile.
- a prepared release artifact comes from an earlier version.
- `max_body_chars` is too small for the digests.

Workspaces without `[cohort.*]` get the same release pull request as before.

In `monochange_hosting`, `parse_cohort_fingerprint` reads the digests of one cohort from a pull request body, and returns `None` if the last marker belongs to another cohort or has no supported digests. `build_cohort_change_request_with_fingerprint` and `render_cohort_metadata_with_fingerprint` write them. `CohortMetadata`, `parse_cohort_metadata`, and the existing builders are unchanged:

```rust
let opened = parse_cohort_fingerprint(&pull_request_body, &cohort);
let has_same_inputs =
	opened.is_some() && opened == parse_cohort_fingerprint(&preview_body, &cohort);
```

Equal digests only mean that the recorded inputs are the same. They do not mean that updating the pull request can be skipped: it may have conflicts, have to be up to date with its base, or have been edited since, and the digests leave out dates, provider metadata, environment variables, and the monochange version.

#### Give every rolling release cohort its own release pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #995](https://github.com/monochange/monochange/pull/995)

`CommitRelease` and `OpenReleaseRequest` now write release pull requests for `[cohort.*]` workspaces through both the local and hosted backends. Workspaces without `[cohort.*]` keep their branch, title, labels, body, and JSON output.

- **One pull request per cohort:** Named cohorts use the head branch `<branch_prefix>/<cohort>` whatever the command is called, apply `[cohort.<id>.pull_requests]` overrides, render `{{ cohort }}` in `title` and `commit_subject` (or append `(<cohort>)`), and add a `release:<cohort>` label. The `default` cohort keeps `<branch_prefix>/<command>`. Hosted commits land on the same branch, with one idempotency key per cohort.
- **Empty cohorts:** `OpenReleaseRequest` closes the selected cohort's own open pull request when nothing is pending, and reports `empty_cohort` in JSON. Pull requests on other branches, bases, forks, or without the cohort's marker stay open.
- **Safety checks:** Writes fail when a command name would put the `default` cohort on a named cohort's branch, when release pull requests are disabled, when another cohort's release branch is checked out (named or `default`), when Git cannot read the checked-out branch, or when `max_body_chars` cannot hold the cohort line and marker.
- **Publishing:** `tag-release`, `publish-release`, `publish-packages`, `plan-publish-rate-limits`, and `release-record` follow the newest release record of any cohort, and JSON output names a named `cohort`. `PublishRelease` sends GitHub `make_latest` explicitly when cohorts are configured.
- **Pull request lookup:** The Gitea, Forgejo, and GitLab adapters now read every page and check the head branch, base, and repository of each result before updating a pull request, and GitHub skips forks. Previously the first listed pull request was used.

Library callers can use the new `monochange_hosting::cohort` module, `CohortSelector::resolve_pull_request_settings`, `CohortSelector::render_release_subject`, `CohortSelector::release_label`, `render_cohort_template`, `close_cohort_pull_request` (`close_cohort_merge_request` on GitLab), `monochange_github::publish_release_requests_with_latest_policy`, and `write_publish_report_artifact_for_cohort`. Existing functions and types are unchanged.

```toml
[cohort.backend]
members = ["api", "worker"]

[cohort.backend.pull_requests]
title = "chore(release): prepare {{ cohort }} release"
labels = ["release"]
```

```bash
monochange run release-pr --cohort backend
```

Run `OpenReleaseRequest` even when no changesets are pending, so an empty cohort's pull request can be closed. Closing uses the job's own provider token, which needs `pull-requests: write` on GitHub.

### 🐛 Fixed

#### Describe `/refresh` correctly in the status banner of frozen releases

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1040](https://github.com/monochange/monochange/pull/1040)

The banner of a frozen release pull request promised that `/refresh` cuts from the latest green commit, even with `source_commit = "head"`, which cuts from the newest commit whether its checks passed or not. The banner now names only the branch:

```text
before: comment `/refresh` to re-cut from the latest green commit on `main`.
after:  comment `/refresh` to re-cut from `main`.
```

What `/refresh` does has not changed. Open pull requests show the new text the next time a release run updates their banner. The [frozen release cuts guide](https://monochange.dev/book/guide/16-frozen-release-cuts) shows it too.

## [0.27.0](https://github.com/monochange/monochange/releases/tag/v0.27.0) (2026-12-14)

### 🐛 Fixed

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

## [0.26.0](https://github.com/monochange/monochange/releases/tag/v0.26.0) (2026-12-10)

### 🐛 Fixed

#### Revamp CLI help, MCP descriptions, bundled agent skill, and MDT crate docs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

Reorganizes and validates the CLI, MCP server, bundled agent skill, and Rust crate documentation against current workspace behavior from shared `mdt` templates:

- **Self-sufficient CLI help and MCP guidance**: Updates root and subcommand `--help` text (`cli.rs`, `cli_after_long_help.md`) and `monochange mcp` tool descriptions (`mcp.rs`) to document all supported ecosystems, the 12 MCP tools, the `skip_cli_snapshots = true` safety boundary, and offline skill commands (`monochange skill`, `monochange skill read <topic>`).
- **Complete 24-file bundled agent skill**: Expands `@monochange/skill` and `crates/monochange/skill/` with dedicated modules for ecosystems (`ecosystems`), MCP integration (`mcp`), rolling/cut release workflows (`release-workflows`), conditional CI gating (`ci-gatekeeper`), and product feedback components (`feedback`), alongside refreshed agent-grade examples (`mixed-workspace`, `mcp-and-ci`).
- **Unified MDT crate documentation**: Moves all publishable crates from `#![doc = include_str!("crate_docs.md")]` to direct `//!` module doc comments synchronized with crate `readme.md` files via `.templates/crates.t.md`, cleans superfluous inline comments, and fixes misplaced rustdoc comments in `monochange_go` and `xtask`.

## [0.25.0](https://github.com/monochange/monochange/releases/tag/v0.25.0) (2026-12-04)

### 🐛 Fixed

#### Keep `rustls` 0.23.48 builds warning-free under `-D warnings`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #946](https://github.com/monochange/monochange/pull/946)

- Scope `#[allow(deprecated)]` to the `rustls::crypto::ring::default_provider()` calls in `monochange_hosting::ensure_rustls_provider`, `monochange_publish::registry_client`, and `monochange_test_helpers::install_rustls_ring_provider` (and reuse `monochange_hosting::ensure_rustls_provider` in `monochange::ci::provider`), keeping `ring` for musl/Windows ARM64 cross-compilation and license policy compatibility while allowing `rustls 0.23.48+`.
- Update `Cargo.lock` to `rustls 0.23.48` so CI validates against the latest `rustls` patch release directly on `main`.

## [0.24.0](https://github.com/monochange/monochange/releases/tag/v0.24.0) (2026-12-03)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.24.0 as part of group `main`.

## [0.23.0](https://github.com/monochange/monochange/releases/tag/v0.23.0) (2026-11-28)

### 🚀 Feature

#### Add sticky frozen release cuts and non-blocking post-release sync

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #924](https://github.com/monochange/monochange/pull/924)

High-velocity repositories where `main` advances faster than CI run times can now set `[source.pull_requests].strategy = "cut"` to cut a frozen release branch (`release/<cut_id>`) from a green commit on `main`, keep the Cut PR undisturbed while updating an idempotent status banner on subsequent pushes to `main`, and explicitly re-cut on demand with `--refresh` or `/refresh`.

Adds workspace-wide `[defaults].version_source` (`"manifest"` or `"tag"`), tag- and record-aware release planning (skipping changesets consumed by unsynced published tags and carrying forward rendered changelog entries chronologically), and the `SyncRelease` and `OpenSyncRequest` CLI steps supporting `semantic_pr`, `bookkeeping_only`, `merge_pr` (two-parent bridge commits without raw merge conflicts), and `none` sync modes.

```toml
[source.releases]
branches = ["release/*"]

[source.pull_requests]
strategy = "cut"
base = "main"

[source.pull_requests.cut]
branch_template = "release/{{ cut_id }}"
trigger = "sticky"
source_commit = "latest_green"

[source.pull_requests.sync]
mode = "semantic_pr"
```

#### Show rate-limit retries instead of waiting silently

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #923](https://github.com/monochange/monochange/pull/923)

A command that hit a rate limit used to sit without output while it waited to retry, so a release job looked hung for minutes. Every retry wait is now announced as a warning just before monochange waits, with what is retried, how long the wait is, and which retry it is:

```text
warning: GitHub rate limit hit, retrying GET /repos/acme/widgets/releases/tags/v1.2.0 in 1m (retry 1 of 3)
warning: monochange app rate limit hit, retrying hosted CommitRelease in 30s (retry 1 of 3)
```

In GitHub Actions each line is a `::warning` annotation, and with `--progress-format json` it is a `warning` event. `--quiet` hides them like any other warning.

**GitHub API (`monochange_github`).** Clients now use octocrab's `RetryConfig::HandleRateLimits`. A `429`, or a `403` that carries `retry-after` or `x-ratelimit-remaining: 0`, waits as long as GitHub asks (at least a minute for a `429` with no hint) and is retried up to three times. Before, a `429` was retried immediately three times, which GitHub's guidance warns can get an integration banned, and a primary rate limit failed at once. A `5xx` is still retried immediately and is now announced. Release tree writes keep their own capped backoff from the previous release, and changeset enrichment still skips rather than waits. GitHub clients also gain a 10 second connect timeout and a 60 second read timeout, so a stalled connection fails instead of hanging the command.

**Hosted operations (`monochange`).** When the monochange app answers `CommitRelease`, `OpenReleaseRequest`, or `monochange gh workflow run` with `429`, the CLI waits for the app's `Retry-After` (30 seconds without one) and sends the request again, up to three times, over RPC and over the REST fallback. A `Retry-After` longer than five minutes fails at once. Either way the error says what happened:

```text
hosted CommitRelease failed with HTTP 429 Too Many Requests: rate_limited. The monochange app kept rate limiting this request after 3 retries; rerun the job in a few minutes
```

The GitHub Actions OIDC token request now also retries a `429`, and its existing retries after a `5xx` or a dropped connection are announced.

**Forgejo (`monochange_forgejo`).** Release and pull request calls now use the shared provider client with its 10 second connect and 30 second request timeouts, like GitLab and Gitea. Before, they had no timeout and could wait forever on an unresponsive server.

**`monochange_hosting`.** The new `retry` module holds the shared pieces: `warn_retry(&RetryNotice { .. })` emits the warning, `retry_after(&headers)` reads a `Retry-After` in seconds, and `format_wait` renders a wait such as `2m 30s`.

## [0.22.1](https://github.com/monochange/monochange/releases/tag/v0.22.1) (2026-11-27)

### Changed

- **No package-specific changes were recorded; `monochange_hosting` was updated to 0.22.1 as part of group `main`.**

## [0.22.0](https://github.com/monochange/monochange/releases/tag/v0.22.0) (2026-11-25)

### 🚀 Feature

#### Keep GitHub release notes and release PRs within body limits

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #880](https://github.com/monochange/monochange/pull/880)

Large release notes now retain metadata and whole entries up to GitHub's 125,000-character limit, reserving room for a link to the complete changelog at the release tag. Smaller notes remain unchanged. Entries that cannot fit are omitted whole. Non-Markdown formats fall back to the changelog link.

Release PR limits now also cover oversized target lists and changelog pointers. Those descriptions become a short continuation notice; the committed changelog files retain every detail.

No configuration is required. To choose smaller bodies:

```toml
[source.releases]
max_body_chars = 100000

[source.pull_requests]
max_body_chars = 60000
```

GitHub caps cannot be raised by configuration. Library callers can use `monochange_hosting::body_limit::bound_body(body, boundaries, notice, max_chars)` to retain complete blocks while budgeting for a continuation notice. `ProviderReleaseSettings` gains `max_body_chars: Option<usize>`; struct literals can use `..Default::default()` for the default cap.

## [0.21.1](https://github.com/monochange/monochange/releases/tag/v0.21.1) (2026-11-08)

### Changed

- **No package-specific changes were recorded; `monochange_hosting` was updated to 0.21.1 as part of group `main`.**

## [0.21.0](https://github.com/monochange/monochange/releases/tag/v0.21.0) (2026-10-22)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.21.0 as part of group `main`.

## [0.20.1](https://github.com/monochange/monochange/releases/tag/v0.20.1) (2026-10-21)

### Changed

- **No package-specific changes were recorded; `monochange_hosting` was updated to 0.20.1 as part of group `main`.**

## [0.20.0](https://github.com/monochange/monochange/releases/tag/v0.20.0) (2026-10-21)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.20.0 as part of group `main`.

## [0.19.1](https://github.com/monochange/monochange/releases/tag/v0.19.1) (2026-10-20)

### Changed

- **No package-specific changes were recorded; `monochange_hosting` was updated to 0.19.1 as part of group `main`.**

## [0.19.0](https://github.com/monochange/monochange/releases/tag/v0.19.0) (2026-10-19)

### 🐛 Fixed

#### Commit hosted releases to the release pull request branch

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #789](https://github.com/monochange/monochange/pull/789)

Workflows that call the hosted backend from a push to `main` sent the release commit to the branch that triggered the run (`GITHUB_HEAD_REF`, then `GITHUB_REF_NAME`), so the monochange app was asked to commit onto `main` instead of the release pull request branch. Hosted `CommitRelease` now always targets the branch that `OpenReleaseRequest` opens, derived from `[source.pull_requests]` `branch_prefix`, and reports the configured `base` branch so the app can tell a stale run from a refresh.

Built-in step commands also derived the release branch from the step name, so `monochange step open-release-request` opened `monochange/release/step-open-release-request`. `release_pull_request_branch` in `monochange_hosting` now maps every `step <name>` command to the default `release` branch for all providers:

```bash
monochange step commit-release --commit-backend hosted
monochange step open-release-request --backend hosted
# before: commit to `main`, pull request from `monochange/release/step-open-release-request`
# after:  both use `monochange/release/release`
```

The hosted request also sent the release record by its absolute runner path (for example `/home/runner/work/repo/repo/.monochange/releases/<id>/release.json`), which the app rejects as not repository-relative. Release records are now sent as `.monochange/releases/<id>/release.json`.

Workflows that set `GITHUB_HEAD_REF` to the release branch to work around this can drop that override.

## [0.18.0](https://github.com/monochange/monochange/releases/tag/v0.18.0) (2026-10-08)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.18.0 as part of group `main`.

## [0.17.1](https://github.com/monochange/monochange/releases/tag/v0.17.1) (2026-10-07)

### Changed

- **No package-specific changes were recorded; `monochange_hosting` was updated to 0.17.1 as part of group `main`.**

## [0.17.0](https://github.com/monochange/monochange/releases/tag/v0.17.0) (2026-10-06)

### 🐛 Fixed

#### Use the coloured monochange identity in documentation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #749](https://github.com/monochange/monochange/pull/749)

The README, crate documentation, and guide now use the selected flowing monochange mark in violet and indigo, with matching light and dark wordmarks. Square mark-only images keep the identity readable in organization avatars, Rust documentation navigation, and browser tabs.

Existing Rust documentation image URLs remain valid and receive the new artwork when this change reaches the default branch. No API, configuration, or release behavior changes.

## [0.16.0](https://github.com/monochange/monochange/releases/tag/v0.16.0) (2026-09-30)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.16.0 as part of group `main`.

## [0.15.0](https://github.com/monochange/monochange/releases/tag/v0.15.0) (2026-09-28)

### 💥 Breaking Change

#### Merge grouped release notes into one deduplicated change list

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725) · _Related issues:_ [#725](https://github.com/monochange/monochange/issues/725)

Grouped releases rendered one section per member package, so a change shared by several packages was printed once per package under a repeated `## Features` heading. A group release now lists every change once, in its configured section, with the packages it affects named in the entry itself.

The `[changelog.style].package_label_placement` setting and its `release_notes` override are removed. Packages are always metadata about a change, rendered as a `_Packages:_` line directly above the `_Owner:_` line, so the single-package inline form (`- 🟠 **pkg**: summary`) and the `after_heading`/`after_change` values no longer exist. Remove the key from `monochange.toml`; the strict config parser rejects the unknown field.

```toml
[changelog.style]
# Remove this key; package labels are always rendered above the owner line.
# package_label_placement = "after_heading"
```

Affected packages keep their per-package bump symbols, so a merged entry still shows which package was major and which was minor. A compact entry keeps the package line beside the bullet text:

```markdown
## Fixes

- **Fix shared bug.** _Packages:_ 🟠 _core_, 🟢 _cli_ _Owner:_ @ifiokjr · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725)
```

An expanded entry — a breaking change, or any change whose body has a code block or several paragraphs — renders the package line directly beneath its heading, above the explanation:

```markdown
### Split the release note renderer

_Packages:_ 🔴 _core_, 🟠 _app_, 🟢 _cli_ _Owner:_ @ifiokjr · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725)

One changeset targets three packages with three different change types, so the group release publishes it once in the breaking section.
```

The group `include` filter is unchanged for changelog files: `include = ["app"]` still curates the committed changelog. A provider release body is no longer derived from that filtered file, so a filter that hides internal notes from a changelog cannot publish a release that claims nothing happened. The `uncovered_member_changelogs`, `grouped_member_release_body`, and `push_member_changelogs` helpers are deleted from `monochange_hosting` and their duplicate in `monochange_github`.

The published configuration contract changed, so the schemas advance to `v0.8`; the `0.7` → `0.8` migration edge accepts existing release records unchanged.

### 🚀 Feature

#### Bound the release request body so it cannot outgrow the provider limit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #729](https://github.com/monochange/monochange/pull/729) · _Closed issues:_ [#724](https://github.com/monochange/monochange/issues/724)

> **Breaking change:** `SourceChangeRequest` gained a required `body_truncation` field, so exhaustive struct literals no longer compile without it.
>
> Set it to `None` when you build a request by hand. The field is optional on the wire, so JSON written by an older version still deserializes, and provider request builders populate it for you.

```rust
let request = SourceChangeRequest {
	// ...
	body_truncation: None,
};
```

A release pull request that stayed open while changesets kept merging grew its body through the update call, which providers do not bound the way they bound the create call. GitHub then rejected the create call that replaces the pull request with `status 422` and `body is too long (maximum: 65536 characters)`, at step 5/5 and with no mention of a setting that fixes it.

Every provider now bounds the rendered body on both paths.

Three public changes in `monochange_core`:

```rust
// before
pub struct ProviderMergeRequestSettings {
	pub enabled: bool,
	pub branch_prefix: String,
	pub base: String,
	pub title: String,
	pub commit_subject: Option<String>,
	pub labels: Vec<String>,
	pub auto_merge: bool,
	pub verified_commits: bool,
}

// after
pub struct ProviderMergeRequestSettings {
	// ...
	pub body_style: ProviderPullRequestBodyStyle,
	pub max_body_chars: Option<usize>,
}

// New: how much of the release notes the request body carries.
pub enum ProviderPullRequestBodyStyle {
	Full,
	Summary,
}

// New helper, plus a per-provider default on `SourceProvider`.
let limit = settings.effective_max_body_chars(SourceProvider::GitHub); // Some(65_536)
```

`SourceChangeRequest` gained a `body_truncation: Option<SourceChangeRequestBodyTruncation>` field, so consumers of the JSON release request can see when and how much the body was shortened instead of inferring it from the length.

```rust
pub struct SourceChangeRequestBodyTruncation {
	pub max_chars: usize,
	pub original_chars: usize,
	pub dropped_entries: usize,
}
```

`monochange_hosting` gained `render_release_pull_request_body`, which returns the bounded body plus the truncation report, and `release_pull_request_body_for_source`, which applies the configured style and limit. `monochange_github` previously carried private copies of `release_pull_request_body` and `release_pull_request_branch` that were byte-identical to the shared versions; both now come from `monochange_hosting`, so the GitHub and non-GitHub renderers cannot drift apart again.

When GitHub rejects a create call for body length, the error now names the setting instead of only echoing the API payload:

```text
GitHub API POST `/repos/{owner}/{repo}/pulls` failed: status 422; ...;
the rendered release pull request body exceeded GitHub's 65536 character limit. Set
`[source.pull_requests].body_style = "summary"` ... or lower `[source.pull_requests].max_body_chars`
```

`[source.pull_requests].max_body_chars` must be greater than `0`; `monochange_config` rejects a zero value at load time.

### 🐛 Fixed

#### Use h2 sections without version titles in provider release bodies

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725) · _Related issues:_ [#725](https://github.com/monochange/monochange/issues/725)

Provider release bodies duplicated the release title (`## <version>`) that already ships as the release `name`, and rendered sections as `###` with expanded entries as `####`.

The body now drops the version title header and promotes one level to match knope-style releases where the body starts at `## <section>`:

```markdown
Before (body duplicated the release name):

## sdk 1.2.0 (2026-04-06)

Group summary

### Features

- group feature

After (title lives in the release name, body starts at h2):

Group summary

## Features

- group feature
```

The release `name` is unchanged and still includes the date by default. Grouped fallbacks also drop the title and the member wrapper, listing each member package as an h2 section with its own h3 subsections. Changelog files keep the version title and h3 sections.

## [0.14.0](https://github.com/monochange/monochange/releases/tag/v0.14.0) (2026-09-19)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.14.0 as part of group `main`.

## [0.13.0](https://github.com/monochange/monochange/releases/tag/v0.13.0) (2026-09-13)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.13.0 as part of group `main`.

## [0.12.0](https://github.com/monochange/monochange/releases/tag/v0.12.0) (2026-09-12)

### Changed

#### No package-specific changes were recorded; `monochange_hosting` was updated to 0.12.0 as part of group `main`.

## [0.11.1](https://github.com/monochange/monochange/releases/tag/v0.11.1) (2026-09-10)

### 🐛 Fixed

#### Ship crate_docs.md in published crate tarballs

These crates embed their crate-level docs from `src/crate_docs.md` through `include_str!`, but their explicit `package.include` lists only covered `*.rs` files, so `cargo package` built tarballs whose `lib.rs` referenced a missing file. The 0.11.0 crates.io rollout failed at `monochange_core` with `couldn't read src/crate_docs.md` and every crate ordered after it went unpublished; a `cargo publish` of any of these crates failed deterministically.

Each manifest now includes the file:

```toml
include = ["src/**/*.rs", "Cargo.toml", "src/crate_docs.md", "readme.md"]
```

A `packaging_manifests` integration test fails CI when a crate embeds `src/crate_docs.md` without shipping it, so this class of publish failure cannot land again.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #678](https://github.com/monochange/monochange/pull/678)

## [0.11.0](https://github.com/monochange/monochange/releases/tag/v0.11.0) (2026-09-09)

### 🐛 Fixed

#### refresh docs and validate doc samples in tests

Every crate's crate-level docs (lib.rs doc comments) now come from the same shared mdt block that feeds its readme, so the two surfaces can no longer drift. Crate docs that had fallen behind the code were rewritten: `monochange_analysis` documents the semantic-analyzer architecture, `monochange_lint` documents the real `Linter`/`lint_workspace` API instead of removed entry points, `monochange_linting` carries the authoring guidance, `monochange_graph` documents the current `build_release_plan` signature with `bump_propagation`, and the `monochange_go`/`monochange_python` intros match the actual adapters.

Documentation samples that declare a complete `monochange.toml` are now validated in tests against the real configuration loader, which caught and fixed several stale samples: the removed `[release_notes]`/`change_templates`/`extra_changelog_sections` options were replaced with the current `[changelog]` API, knope-migration samples no longer use the unsupported `dependency` versioned-file syntax, and `monochange step placeholder-publish` invocations dropped the removed `--from`/`--output` flags.

Command references now distinguish `monochange versions sync` from the read-only `versions list` (and mention the deprecation of bare `monochange versions`), the `publish-packages` reference documents `--all`, `--stream-output`, and `--fail-on-duplicate`, the `comment-released-issues` reference documents `--from-ref` and `--auto-close-issues`, the retarget-release reference no longer documents a `format` input the step does not accept, and the knope-migration and `init --provider` claims now match what those commands actually generate. The skill gained the type-scoped `changesets/types/<type>` lint rules from the linting reference.

New doc-sample validation tests in `monochange_integration_tests` (`docs_code_samples.rs`) parse every fenced `toml` sample in the guide through `load_workspace_configuration`, so documentation samples fail CI when the configuration surface changes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #656](https://github.com/monochange/monochange/pull/656)

## [0.10.0](https://github.com/monochange/monochange/releases/tag/v0.10.0) (2026-09-03)

### 🚀 Feature

#### select the changelog output used for hosted releases

Hosted release providers can now publish a configured changelog output instead of always using the implicit developer changelog. This lets a repository keep detailed package notes for maintainers while selecting concise user-facing notes for GitHub, GitLab, Gitea, or Forgejo releases.

```toml
[source.releases]
changelog_output = "user_notes"

[changelog.outputs.user_notes]
stream = "user"
path = "release-notes/{{ id }}/{{ version }}.md"
format = "monochange"
mode = "release"
targets = ["app"]
```

The default remains `changelog_output = "default"`, preserving existing release bodies. Configuration validation rejects unknown output names, and provider rendering only falls back to an empty body when the selected stream genuinely has no notes—it never substitutes developer content from another stream.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #652](https://github.com/monochange/monochange/pull/652)

## [0.9.2](https://github.com/monochange/monochange/releases/tag/v0.9.2) (2026-08-29)

<details>
<summary><strong>📖 Documentation</strong></summary>

#### add the monochange logo across readme, docs.rs, and the mdBook

Every published crate now renders the monochange mark on docs.rs through `html_logo_url`, and docs.rs pages use the matching favicon through `html_favicon_url`. The mark itself is a chunky lowercase `mc` monogram with a version-bump arrow in the negative space.

- the readme gains a top-level hero logo that follows the reader's theme: a light variant on light GitHub themes and a light-on-dark variant on dark themes, using the `picture` element with `prefers-color-scheme`
- the mdBook in `docs/` picks up a new `favicon.png`
- `assets/` holds the exported logo sizes (280, 512, 1024), the dark variant, and a multi-size `favicon.ico`
- a reserve mark (the navy Converge badge) is kept under `assets/reserve/` for a future rebrand

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #641](https://github.com/monochange/monochange/pull/641)

</details>

## [0.9.1](https://github.com/monochange/monochange/releases/tag/v0.9.1) (2026-08-19)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.9.1 as part of group `main`.

## [0.9.0](https://github.com/monochange/monochange/releases/tag/v0.9.0) (2026-08-14)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.9.0 as part of group `main`.

## [0.8.4](https://github.com/monochange/monochange/releases/tag/v0.8.4) (2026-07-11)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.8.4 as part of group `main`.

## [0.8.3](https://github.com/monochange/monochange/releases/tag/v0.8.3) (2026-06-29)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.8.3 as part of group `main`.

## [0.8.2](https://github.com/monochange/monochange/releases/tag/v0.8.2) (2026-06-18)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.8.2 as part of group `main`.

## [0.8.1](https://github.com/monochange/monochange/releases/tag/v0.8.1) (2026-06-09)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.8.1 as part of group `main`.

## [0.8.0](https://github.com/monochange/monochange/releases/tag/v0.8.0) (2026-06-04)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.8.0 as part of group `main`.

## [0.7.0](https://github.com/monochange/monochange/releases/tag/v0.7.0) (2026-06-03)

### 🐛 Fixed

#### Limit group release member changelogs to fallback notes

Group release notes now keep the group changelog focused when group-facing notes exist. Member package changelog details are only included as fallback content when the group changelog has no meaningful release notes, avoiding duplicate package changelog sections in normal group releases.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #583](https://github.com/monochange/monochange/pull/583)

#### Harden dark-area performance feedback

Provider API clients now set explicit connection and request timeouts so release and pull-request operations against GitLab, Gitea, Forgejo, and GitHub fail with context instead of appearing to hang indefinitely.

External command steps now emit heartbeat progress while a child process is still running but not producing stdout or stderr, giving users and agents feedback during slow lockfile, registry, and publish commands.

CLI progress now emits machine-readable phase status events for discovery, release preparation, provider API, registry readiness, rate-limit planning, placeholder publish, and package publish steps.

Discovery benchmarks now cover generated npm, Deno, Python, Go, and mixed-ecosystem repositories at 50, 100, and 500 packages.

Python discovery now skips `.egg-info` directories by suffix instead of treating `*.egg-info` as a literal directory name, avoiding unnecessary scans of package metadata in large Python repositories.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #581](https://github.com/monochange/monochange/pull/581)

## [0.6.8](https://github.com/monochange/monochange/releases/tag/v0.6.8) (2026-05-31)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.8 as part of group `main`.

## [0.6.7](https://github.com/monochange/monochange/releases/tag/v0.6.7) (2026-05-30)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.7 as part of group `main`.

## [0.6.6](https://github.com/monochange/monochange/releases/tag/v0.6.6) (2026-05-29)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.6 as part of group `main`.

## [0.6.5](https://github.com/monochange/monochange/releases/tag/v0.6.5) (2026-05-29)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.5 as part of group `main`.

## [0.6.4](https://github.com/monochange/monochange/releases/tag/v0.6.4) (2026-05-28)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.4 as part of group `main`.

## [0.6.3](https://github.com/monochange/monochange/releases/tag/v0.6.3) (2026-05-28)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.3 as part of group `main`.

## [0.6.2](https://github.com/monochange/monochange/releases/tag/v0.6.2) (2026-05-27)

### 🐛 Fixed

#### Refresh documentation audit coverage

Updates documentation, CLI help text, package README content, and packaged skill guidance so the documented command surface matches the current monochange CLI and release workflow behavior.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #546](https://github.com/monochange/monochange/pull/546)

## [0.6.1](https://github.com/monochange/monochange/releases/tag/v0.6.1) (2026-05-24)

### Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.6.1 as part of group `main`.

## [0.6.0](https://github.com/monochange/monochange/releases/tag/v0.6.0) (2026-05-23)

### 💥 Breaking Change

#### Async migration: Tokio async runtime end-to-end

This is a **breaking change** that migrates the entire CLI and workspace from synchronous I/O to Tokio async. All public APIs that previously returned `Result<T, E>` directly now return `impl Future<Output = Result<T, E>>` and must be `.await`ed.

The migration was made to reduce release-planning latency by overlapping external work, adding cancellation and timeout boundaries around hosted-source requests, and removing repeated manifest discovery from common policy paths. On a 200-package / 500-changeset / 500-commit fixture, the direct step-command benchmark matrix improved across every measured command with `0` regressions. Across the eight-command matrix, wall-clock time dropped by about **45% on average** (geometric mean about **3.0× faster**, arithmetic mean about **8.3× faster** because the fastest policy paths improved dramatically).

Notable wins:

- `mc step:affected-packages --dry-run --format json` improved from `1442.3 ms` to `35.8 ms` — about **40.3× faster** — by using configuration-only package/group indexes for changeset-policy checks instead of paying full manifest discovery cost.
- The explicit no-changeset affected-package path now completes in about `7.7 ms`, roughly **159× faster** than the pre-optimization async implementation.
- `mc step:diagnose-changesets --dry-run --format json` improved from `3072.2 ms` to `184.9 ms` — about **16.6× faster** — by using the same fast config-id path before falling back to discovery.
- `mc step:prepare-release --dry-run --format json` improved from `2374.8 ms` to `858.5 ms` — about **2.8× faster** — while retaining deterministic release output.
- Short command startup stayed fast by using a current-thread Tokio runtime for `mc`, `monochange`, and `xtask`; previously noisy commands such as `step:config` and `step:display-versions` now benchmark faster than `main`.

##### Breaking changes — Public API signatures

###### `monochange_core`

- **`git_command`** now returns `std::process::Command` (unchanged for inspection compatibility), but all execution functions (`git_checkout`, `git_clone`, `git_commit`, `git_push`, `git_fetch`, `git_merge`, `git_default_branch_name`, `git_rebase`, `git_create_branch`, `git_delete_branch`, `git_tag_create`, `git_read_tree`, `git_status`, etc.) are now `async fn` returning `impl Future`. Callers must `.await` these.
- **`DiscoverOptions`**, **`discover_workspace`**, and all git helper functions are now async.

###### `monochange_hosting`

- **All provider trait methods** (`verify_release_branch`, `publish_release`, `retarget_release_tags`, `create_release_pull_request`, `update_release_pull_request`, `find_existing_pull_request`, `find_existing_merge_request`, `find_existing_release`, `enrich_changeset_context`, `default_branch_name`, `no_identity`) are now `async fn`. Implementors must update their trait implementations.
- Provider lookup functions (`get_hosting_provider`, `get_provider`) remain sync.

###### `monochange_github`, `monochange_gitea`, `monochange_gitlab`, `monochange_forgejo`

- **All public sync entry points** that previously used `Runtime::new().block_on()` internally are now `async fn`; the sync bridge helper is kept only for tests. Public `async fn` signatures include:
  - `publish_release`, `find_existing_pull_request`, `find_existing_release`, `default_branch_name`, `create_change_request`, `verify_release_branch`, `retarget_release_tags`, `enrich_changeset_context`, `no_identity`
- **`reqwest::blocking::Client`** replaced with async `reqwest::Client` throughout.
- **`github_runtime()` / `gitea_runtime()` / etc.** removed from public API (only available as `#[cfg(test)]` helpers).

###### `monochange_publish`

- **`filter_pending_publish_requests`**, **`filter_pending_publish_requests_with_transport`**, **`registry_version_exists`**, **`crates_io_version_exists`**, **`crates_io_index_version_exists`** are now `async fn`. Callers must `.await`.
- **`execute_publish_requests`**, **`execute_publish_requests_with_progress`**, **`execute_publish_requests_with_process`**, **`execute_publish_requests_with_process_and_progress`**, and **`run_placeholder_publish`** are now async.
- **`reqwest::blocking::Client`** replaced with async `reqwest::Client` throughout.
- **`registry_client()`** is now a sync function returning `MonochangeResult<Client>` (no longer async).

###### `monochange`

- **`cli_runtime::block_on_in_context`** is now a `#[cfg(test)]` `pub(crate)` helper for compatibility tests; production code awaits async APIs directly.
- **`publish_source_change_request`**, **`publish_readiness::publish_plan_package_filter_from_readiness_artifact`**, **`plan_publish_rate_limits`**, and all async CLI step handlers are now `async fn`.
- **`run_publish_packages`**, **`run_publish_packages_with_resume`** remain async.
- **`run_placeholder_publish`** and **`execute_publish_requests_with_process`** are now async and should be awaited directly.
- **Test files** converted from `#[test]` to `#[tokio::test(flavor = "multi_thread")]` where they call async code.

##### Migration guide

1. Any code calling `monochange_core::git::*` functions must `.await` the result.
2. Any code using `monochange_hosting` provider traits must implement `async fn` methods.
3. Any code calling `monochange_publish::*` async functions must be in an async context.
4. Tests that call async code must use `#[tokio::test(flavor = "multi_thread")]`.
5. Replace `reqwest::blocking::Client` with `reqwest::Client` (async) in all custom code.
6. Avoid new sync-to-async bridges in production code; prefer async callers and `.await`. `block_on_in_context` is retained only for test compatibility boundaries.

```rust
// Before (sync):
let result = monochange_core::git::git_checkout(&repo_dir, branch)?;

// After (async, must await):
let result = monochange_core::git::git_checkout(&repo_dir, branch).await?;

// Before (sync):
let pending = monochange_publish::filter_pending_publish_requests(&config)?;

// After (async, must await):
let pending = monochange_publish::filter_pending_publish_requests(&config).await?;
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #440](https://github.com/monochange/monochange/pull/440) _Introduced in:_ [`10ef5bd`](https://github.com/monochange/monochange/commit/10ef5bda1e30003018408c9a6c1758af69e781aa) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63) _Closed issues:_ [#407](https://github.com/monochange/monochange/issues/407)

### 🐛 Fixed

#### Add dist profile and ring TLS backend for binary size reduction

- Add `[profile.dist]` for optimized CI/release builds (LTO, codegen-units=1, strip)
- Feature-gate `rmcp`/MCP server behind `mcp` feature (default-enabled, ~313 KiB savings when disabled)
- Replace `EnvFilter` with `LevelFilter` in tracing setup (~1.4 MiB savings from removing tracing-log and regex)
- Switch TLS backend from `aws-lc-rs` to `ring` (~2.5 MiB binary size reduction)
- Install ring crypto provider at startup (required for rustls-no-provider)
- Remove `default-features = true` on `reqwest` workspace references (was re-enabling default TLS)
- Wire `dist` profile into binary-size CI job and release workflow
- Remove redundant `CARGO_PROFILE_RELEASE_*` env vars from release workflow
- Add `build:dist` and `test:dist` devenv scripts for dist-profile validation
- Add `test_dist` CI job to run tests against dist-optimized build
- Add `build dist profile` step to CI build job (Linux only)

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #521](https://github.com/monochange/monochange/pull/521) _Introduced in:_ [`a49bbc1`](https://github.com/monochange/monochange/commit/a49bbc1eb8f04699e99de01d159de67c8f48a160) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

#### Include member changelogs in grouped provider release notes

Provider release notes now supplement filtered or empty group changelog bodies with member package changelog entries, so grouped releases do not publish the "No group-facing notes" fallback when member packages have release notes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #528](https://github.com/monochange/monochange/pull/528) _Introduced in:_ [`3e58d5a`](https://github.com/monochange/monochange/commit/3e58d5a0c35d55896f3b2c489c55b6cbd069c1e9)

#### Add optional full release staging

Release commit and release request steps now support a `stage_all` input/config field that defaults to `false`. When enabled, the release commit stages every non-ignored working tree change, so generated lockfile updates like `pnpm-lock.yaml` can be included alongside configured release manifests and changelogs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #520](https://github.com/monochange/monochange/pull/520) _Introduced in:_ [`035dcb3`](https://github.com/monochange/monochange/commit/035dcb345cca8586440451836fa06fb631596c20) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

## [0.5.1](https://github.com/monochange/monochange/releases/tag/v0.5.1) (2026-05-15)

### 📝 Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.5.1 as part of group `main`.

## [0.5.0](https://github.com/monochange/monochange/releases/tag/v0.5.0) (2026-05-14)

### 🚀 Feature

#### Publish all configured packages

Add a `--all` flag to the PublishPackages CLI step so migration workflows can publish every configured package, including packages that were not part of the prepared release record.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #461](https://github.com/monochange/monochange/pull/461) _Introduced in:_ [`3d956cd`](https://github.com/monochange/monochange/commit/3d956cd3e34747e088add98fe0358251f388782f) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

## [0.4.2](https://github.com/monochange/monochange/releases/tag/v0.4.2) (2026-05-10)

### 🚀 Feature

#### Order publish plans by dependencies

Order publish plans by workspace dependencies before applying registry rate-limit windows, and run CI publishing as one dependency-ordered publish operation.

This keeps dependent packages from publishing before their internal dependencies are available and adds realistic fixture coverage for non-alphabetical cargo dependency graphs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #364](https://github.com/monochange/monochange/pull/364) _Introduced in:_ [`67eae95`](https://github.com/monochange/monochange/commit/67eae951e6a35a9b4c7c6489e89cd4779e44234e) _Last updated in:_ [`2392845`](https://github.com/monochange/monochange/commit/2392845ec29289e3f219aca20ac343cf79ee965e)

## [0.4.1](https://github.com/monochange/monochange/releases/tag/v0.4.1) (2026-05-10)

### 📝 Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.4.1 as part of group `main`.

## [0.4.0](https://github.com/monochange/monochange/releases/tag/v0.4.0) (2026-05-09)

### 🐛 Fixed

#### Add Forgejo source provider

Add Forgejo as a hosted source provider for releases and release pull requests.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #401](https://github.com/monochange/monochange/pull/401) _Introduced in:_ [`86026ac`](https://github.com/monochange/monochange/commit/86026acb83e338fe8d07c200fb8e38693616b6e8)

#### Move release record generation from commit_release to prepare_release

The release record JSON is now written during the `PrepareRelease` CLI step instead of the `CommitRelease` step. This gives users a formatting preview and the opportunity to review or edit the record before it is committed.

##### What changed

- `ReleaseManifest` and `PreparedRelease` no longer store a `release_record_path` field. The path is derived on demand via the new `ReleasePaths` helper, which computes the hash, relative path, and absolute path from the manifest's `release_targets`.
- A new `ReleasePaths` runtime helper provides `hash`, `relative`, and `absolute` paths for any release record. Steps that need the path can call `ReleasePaths::from_manifest` or `ReleasePaths::from_record` instead of reading a cached field.
- The `PrepareRelease` step calls `write_release_record_file` to write the record to `.monochange/releases/<hash>/release.json`. The file is left unstaged for user review.
- `commit_release` now validates the pre-written record with `validate_release_record_file` instead of generating it.
- `deduplicate_overlapping_release_records` is now cached per-process to avoid redundant filesystem scans when both `write_release_record_file` and `validate_release_record_file` run in the same CLI invocation.
- `git_stage_paths_command` adds `-f` so that ignored `.monochange/releases/` files can still be staged.
- `release_path_requires_staging` explicitly allows `.monochange/releases/` paths even when gitignored.
- `write_release_record_file` skips overwriting an existing record file so that subsequent `PrepareRelease` steps (for example during `mc release-pr`) do not dirty the working tree.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #421](https://github.com/monochange/monochange/pull/421) _Introduced in:_ [`46fb400`](https://github.com/monochange/monochange/commit/46fb40022d6275faa9f8e231764643665248b773) _Closed issues:_ [#418](https://github.com/monochange/monochange/issues/418)

#### Remove grouped release member summaries

Grouped release notes no longer include generated changed or synchronized member lists, keeping the release note summary focused on the group release itself.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #395](https://github.com/monochange/monochange/pull/395) _Introduced in:_ [`2d012ff`](https://github.com/monochange/monochange/commit/2d012ff900a612f4aed6e4d7034c8c876f50aeae) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

### 🧪 Testing

#### Normalize Rust unit test file layout

Move Rust unit tests into colocated `__tests__/` directories and name each file after the module under test with a `_tests.rs` suffix.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #428](https://github.com/monochange/monochange/pull/428) _Introduced in:_ [`b61cc3e`](https://github.com/monochange/monochange/commit/b61cc3e66989fd83ffb16a31568d2f46d7075216)

## [0.3.4](https://github.com/monochange/monochange/releases/tag/v0.3.4) (2026-05-06)

### 🐛 Fixed

#### Preserve publish batch dependency order

Carry prior packages into later publish-plan batches so dependency-ordered publish requests remain available when registry rate limits split a release into multiple jobs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #389](https://github.com/monochange/monochange/pull/389) _Introduced in:_ [`12d3582`](https://github.com/monochange/monochange/commit/12d35826c3b0a8768bbf05c82b1e999a0e9ca30a)

#### Use npm for trusted npm publishing

Route trusted npm publishes through the npm CLI even in pnpm-managed workspaces so npm's OIDC trusted publishing flow can exchange the GitHub Actions identity for a short-lived publish credential. The release workflow also relies on devenv environment cleaning directly instead of the removed `strip:env` wrapper.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #388](https://github.com/monochange/monochange/pull/388) _Introduced in:_ [`72773bc`](https://github.com/monochange/monochange/commit/72773bc438167b55c26bb7c3f5dd9d7a21c99084)

## [0.3.3](https://github.com/monochange/monochange/releases/tag/v0.3.3) (2026-05-06)

### 🐛 Fixed

#### preserve GitHub OIDC environment variables in devenv

The development environment's `devenv.yaml` now keeps the GitHub Actions and OIDC identity variables that monochange needs to detect trusted publishing when running inside `devenv shell`. Previously, `strip: env` removed these variables and caused built-in publishing to fail with "No supported CI provider identity was detected."

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #386](https://github.com/monochange/monochange/pull/386) _Introduced in:_ [`fd1a798`](https://github.com/monochange/monochange/commit/fd1a798e57234fc465c33537077ec6acf0a47db8)

## [0.3.2](https://github.com/monochange/monochange/releases/tag/v0.3.2) (2026-05-06)

### 📝 Changed

- No package-specific changes were recorded; `monochange_hosting` was updated to 0.3.2 as part of group `main`.

## [0.3.1](https://github.com/monochange/monochange/releases/tag/v0.3.1) (2026-05-05)

### 🐛 Fixed

#### Preserve rendered changelog metadata in release records

Release records now store full changelog metadata so publish flows reconstructed from git history can use the rendered release notes instead of falling back to minimal release bodies.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #356](https://github.com/monochange/monochange/pull/356) _Introduced in:_ [`6f38c00`](https://github.com/monochange/monochange/commit/6f38c003a77fcc4a95e33ae1c344340bbcce1017)

#### Preserve configured changelog sections for scalar change types

Configured changelog types now take precedence over scalar bump names so generated release notes retain their intended sections. Local telemetry JSONL writes now append complete event lines to avoid malformed records during concurrent command runs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #363](https://github.com/monochange/monochange/pull/363) _Introduced in:_ [`8c8c9dc`](https://github.com/monochange/monochange/commit/8c8c9dc98f6a95d2c8a2d55fb986a66c08f29312)

#### Filter placeholder publish reports to packages that need action

`mc placeholder-publish` now hides already-published and skipped packages from the default report so dry runs focus on packages that still need placeholder publishing, and real runs focus on packages that were published or failed.

Pass `--show-all` to include the full package report when auditing every selected package.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #372](https://github.com/monochange/monochange/pull/372) _Introduced in:_ [`26f20e6`](https://github.com/monochange/monochange/commit/26f20e6347429e57bc94aea06a40eec81f85c54d)

#### Publish packages in dependency order without readiness artifacts

Package publishing now derives release work directly from prepared release or `HEAD` release state, orders internal publish-relevant dependencies before dependents, and rejects publish-relevant dependency cycles while allowing development-only cycles.

The publish order now works like this:

1. Build the selected publish requests from the prepared release or `HEAD` release state.
2. Materialize the workspace dependency graph.
3. Consider only dependencies where **both packages are part of the selected publish set**.
4. Ignore development dependency edges.
5. Topologically sort the publish requests so dependencies are emitted before dependents.

So for a tree like:

```text
core        # no dependencies
utils       # depends on core
api         # depends on utils
app         # depends on core, utils, api
```

the publish order becomes:

```text
core
utils
api
app
```

If multiple packages are independent at the same depth, their order is deterministic by package id, registry, and version.

A package with no selected dependencies is eligible first. A package is not published until all of its selected publish-relevant dependencies have been ordered before it. Dependencies outside the selected publish set do not block ordering. Development-only cycles are ignored. Runtime, build, peer, workspace, and unknown dependency cycles fail before publishing anything, with a cycle diagnostic.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #364](https://github.com/monochange/monochange/pull/364) _Introduced in:_ [`67eae95`](https://github.com/monochange/monochange/commit/67eae951e6a35a9b4c7c6489e89cd4779e44234e)

#### Make release workspace publishing preserve Cargo verification

`monochange_test_helpers` is now publishable so crates that use the shared helpers in their dev-dependencies can still pass Cargo's normal publish verification. `monochange_core` no longer dev-depends on the helper crate: its integration-style discovery filter coverage now lives in the unpublished `monochange_integration_tests` crate, preventing a dependency cycle between the published core crate and the test helper crate.

Package publishing keeps Cargo verification enabled and still runs JavaScript registry tooling without inherited `LD_LIBRARY_PATH`, preserving PNPM support while avoiding Nix/devenv library-path leakage into system Node.js launchers.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #368](https://github.com/monochange/monochange/pull/368) _Introduced in:_ [`b79eef1`](https://github.com/monochange/monochange/commit/b79eef170a01234b69b2b83c8ebd4ef946a079ac)

#### Use `GITHUB_TOKEN` for Git Data API to create verified commits

The `release-pr` workflow now passes `GITHUB_COMMIT_TOKEN` (set to `secrets.GITHUB_TOKEN`) specifically for Git Database API operations (blob, tree, commit creation, and ref updates). This allows GitHub to automatically sign commits with the `web-flow` GPG key, producing verified commits on release pull requests.

The `GH_TOKEN` (PAT) continues to be used for all other GitHub API operations like pull request creation and updates.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #371](https://github.com/monochange/monochange/pull/371) _Introduced in:_ [`3770b48`](https://github.com/monochange/monochange/commit/3770b48bab6b41c80086a0d3e2e4e6a9a7540c39)

#### Verified release PR commits and heading hierarchy fix

##### Verified release PR commits

Release PR commits for GitHub now create fresh blobs and trees via the GitHub Git Database API instead of reusing the tree of the original unsigned commit. This ensures the replacement commit is properly signed and verified.

The implementation reads tracked files from disk, detects file modes (regular, executable, symlink), and creates new blobs for each file before assembling a fresh tree. It also correctly handles root commits that have no parents.

##### Heading hierarchy fix

The PR body section titles were rendering at `####` (h4), which made them siblings to individual change entries. They now render at `###` (h3), restoring the correct heading hierarchy.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #365](https://github.com/monochange/monochange/pull/365) _Introduced in:_ [`ff947f1`](https://github.com/monochange/monochange/commit/ff947f1d1f2c4d38bd16529d5b7b62c8233a66cc)

### 📦 Other

#### Resolve git identity from token for release PR commits

The `release-pr` workflow now queries the GitHub API for the authenticated user's `id`, `login`, and `name`, then constructs the standard GitHub noreply email (`{id}+{login}@users.noreply.github.com`) for `git config user.email`. This replaces the previous hardcoded `github-actions[bot]` identity, so release PR commits are properly attributed to the account that owns the `RELEASE_PR_MERGE_TOKEN`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #367](https://github.com/monochange/monochange/pull/367) _Introduced in:_ [`920bf04`](https://github.com/monochange/monochange/commit/920bf04ba34aa7050e0dc6a9be5c488c9431d085)

#### Use the current monochange CLI when publishing release tags

The publish workflow now builds the `mc` binary from the workflow commit before checking out the release tag. Publish jobs still operate on the requested release tag's files and release state, but they execute the current workflow version of `mc` so post-release publishing fixes apply when rerunning publication for an older tag.

The workflow keeps full branch and tag history available after switching to the release tag so publish-time release branch reachability checks still work. The release workflow also dispatches `publish.yml` at the current workflow commit, allowing a fixed publish workflow to publish an older release tag.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #366](https://github.com/monochange/monochange/pull/366) _Introduced in:_ [`9bb5ca9`](https://github.com/monochange/monochange/commit/9bb5ca9ca5315f60a1079a55470f7b77ff8e3ea2) _Related issues:_ [#364](https://github.com/monochange/monochange/issues/364)

## [0.3.0](https://github.com/monochange/monochange/releases/tag/v0.3.0) (2026-04-30)

### 🧪 Testing

#### Add mutation regression coverage

Add cargo-mutants regression coverage for `monochange_analysis`, `monochange_config`, `monochange_core`, and `monochange_hosting`.

- `monochange_analysis`: add tests for `latest_workspace_release_tag` to ignore namespaced tags, `snapshot_files_from_working_tree` and `read_text_file_from_git_object` for medium/exact-size files, `detect_raw_pr_environment` to reject non-PR events across CI providers, `default_branch_name` with origin HEAD symbolic ref, `get_merge_base` returning actual merge base, and `ChangeFrame::changed_files` distinguishing working directory from staged-only.
- `monochange_config`: add fixture-backed tests and proptests for ecosystem versioned-file inheritance, explicit group bump inference, and changelog validation defaults to close mutation gaps in release-planning configuration loading.
- `monochange_core`: add fixture-backed tests for discovery filtering around parent `.git` directories outside the workspace root and block-comment stripping edge cases in JSON helper logic.
- `monochange_hosting`: add HTTP-mock tests for error paths in `get_json`, `get_optional_json`, `post_json`, `put_json`, and `patch_json` to kill mutants on status-code checks. Update `Cargo.toml` to include `src/*.rs` in the distribution manifest so `__tests.rs` builds correctly with `httpmock` as a dev-dependency.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #277](https://github.com/monochange/monochange/pull/277) _Introduced in:_ [`4c411d9`](https://github.com/monochange/monochange/commit/4c411d9efe84aaefbe2231ac16e4065249fc2a06) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add changelog section thresholds

`monochange` changelog rendering can now hide or collapse sections based on each section's configured priority. This lets you keep high-signal sections expanded while moving low-priority notes into collapsible markdown blocks or omitting them entirely.

Add the new workspace setting under `[changelog.section_thresholds]`:

```toml
[changelog.section_thresholds]
collapse = 50
ignored = 100
```

With that configuration:

- sections with `priority < 50` stay fully expanded
- sections with `priority >= 50` render inside markdown `<details>` blocks
- sections with `priority > 100` are omitted from the rendered changelog

**Before:** every configured `changelog.sections` entry rendered normally once it had entries.

```toml
[changelog.sections]
feat = { heading = "Added", priority = 20 }
docs = { heading = "Documentation", priority = 40 }
other = { heading = "Other", priority = 50 }
```

```md
## 1.2.3

### 🚀 Feature

- ship a new release workflow

### 📦 Other

- internal cleanup note
```

**After:** lower-priority sections can collapse automatically.

```toml
[changelog.sections]
feat = { heading = "Added", priority = 20 }
docs = { heading = "Documentation", priority = 40 }
other = { heading = "Other", priority = 50 }

[changelog.section_thresholds]
collapse = 50
ignored = 100
```

```md
## 1.2.3

### 🚀 Feature

- ship a new release workflow

<details>
<summary><strong>Other</strong></summary>

- internal cleanup note

</details>
```

This release also updates the generated init config and workspace config annotations so the new thresholds are documented where `monochange.toml` is authored.

> **Breaking change for Rust library consumers** — `monochange_core::ReleaseNotesSection` and `monochange_core::ChangelogSettings` now carry the new changelog-threshold metadata, so manual struct literals must include the added fields.

**Before (`monochange_core`):**

```rust
ReleaseNotesSection {
    title: "Documentation".to_string(),
    entries: vec!["- update migration guide".to_string()],
}

ChangelogSettings {
    templates,
    sections,
    types,
}
```

**After:**

```rust
ReleaseNotesSection {
    title: "Documentation".to_string(),
    collapsed: true,
    entries: vec!["- update migration guide".to_string()],
}

ChangelogSettings {
    templates,
    sections,
    section_thresholds,
    types,
}
```

_Owner:_ Ifiok Jr. _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`4426b99`](https://github.com/monochange/monochange/commit/4426b9916791ceff82957f61837be1e681988c9a) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

### 📝 Changed

#### Update repository URLs

Update repository references from `ifiokjr/monochange` to `monochange/monochange`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #284](https://github.com/monochange/monochange/pull/284) _Introduced in:_ [`021a6cb`](https://github.com/monochange/monochange/commit/021a6cbc86f812a7879b211e83ced5074dccf740) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add release branch policy enforcement

monochange can now enforce that release tags and registry publishing only run from commits that are reachable from configured release branches. This moves release-branch safety from ad hoc CI shell checks into reusable CLI behavior that works in detached CI checkouts.

**Before (`monochange.toml`):**

```toml
[source]
provider = "github"
owner = "acme"
repo = "widgets"
```

Release workflows had to add their own branch guard scripts before running commands such as `mc tag-release` or `mc publish`.

**After (`monochange.toml`):**

```toml
[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["main", "release/*"]
enforce_for_tags = true
enforce_for_publish = true
enforce_for_commit = false
```

`mc tag-release`, `PublishRelease`, and `PublishPackages` now reject release refs that are not reachable from one of the configured release branch patterns. `CommitRelease` remains usable on release-preparation branches by default, but projects can opt into the same guard with `enforce_for_commit = true`.

**Before (manual CI guard):**

```bash
git fetch origin main
# custom shell checks here
mc tag-release --from v1.2.0 --push
```

**After (CLI-native guard):**

```bash
mc step:verify-release-branch --from v1.2.0
mc tag-release --from v1.2.0 --push
```

The explicit `step:verify-release-branch` command is available for pipelines that want an early, named verification step, while mutation commands still enforce the policy internally when the relevant `enforce_for_*` setting is enabled.

**Before (`monochange_core::ProviderReleaseSettings`):**

```rust
ProviderReleaseSettings {
    enabled,
    draft,
    prerelease,
    generate_notes,
    source,
}
```

**After:**

```rust
ProviderReleaseSettings {
    enabled,
    draft,
    prerelease,
    generate_notes,
    source,
    branches,
    enforce_for_tags,
    enforce_for_publish,
    enforce_for_commit,
}
```

Callers constructing `ProviderReleaseSettings` directly should include the release branch policy fields or use `ProviderReleaseSettings::default()` to keep the default `main` branch policy.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #321](https://github.com/monochange/monochange/pull/321) _Introduced in:_ [`e888554`](https://github.com/monochange/monochange/commit/e888554ca981816b80f5135086e8b226ee8f0a20) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#310](https://github.com/monochange/monochange/issues/310)

#### Commit release PR messages from a file

Commit generated release pull request messages from a temporary file and include detailed commit diagnostics when git cannot create the release commit.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #328](https://github.com/monochange/monochange/pull/328) _Introduced in:_ [`7c4f80a`](https://github.com/monochange/monochange/commit/7c4f80a217cf16716221d701ef3fe52c1ea65443) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add no-verify support to release automation

> **Breaking change** — library consumers that construct `monochange_core::CliStepDefinition::CommitRelease` or `OpenReleaseRequest`, or that call the exported git/provider release helpers directly, must now handle the new `no_verify` field/argument.

Release automation can now bypass local git hooks when creating the generated release commit and when pushing the release request branch. This is useful for CI-driven `mc release-pr` flows where repository hooks depend on tools that are not available in the runner environment.

**Before (`monochange.toml`):**

```toml
[cli.release-pr]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "markdown"], default = "markdown" },
]
steps = [
	{ type = "CommitRelease", name = "create release commit" },
	{ type = "OpenReleaseRequest", name = "create the pr" },
]
```

**After:**

```toml
[cli.release-pr]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "markdown"], default = "markdown" },
	{ name = "no_verify", type = "boolean", default = true },
]
steps = [
	{ type = "CommitRelease", name = "create release commit", inputs = { no_verify = "{{ inputs.no_verify }}" } },
	{ type = "OpenReleaseRequest", name = "create the pr", inputs = { no_verify = "{{ inputs.no_verify }}" } },
]
```

That keeps the `mc release-pr` invocation the same while making hook bypass explicit in config:

```bash
mc release-pr
```

For crate consumers, the step and git helper APIs now carry the same flag through the full release-request pipeline.

**Before (`monochange_core` / hosting adapters):**

```rust
// before
CliStepDefinition::CommitRelease { name, when, inputs }
CliStepDefinition::OpenReleaseRequest { name, when, inputs }

git_commit_paths_command(root, &message)
git_push_branch_command(root, branch)
```

**After:**

```rust
// after
CliStepDefinition::CommitRelease { name, when, no_verify, inputs }
CliStepDefinition::OpenReleaseRequest { name, when, no_verify, inputs }

git_commit_paths_command(root, &message, no_verify)
git_push_branch_command(root, branch, no_verify)
```

Provider-facing release helpers in `monochange_hosting`, `monochange_github`, `monochange_gitlab`, and `monochange_gitea` now forward that flag so a single `no_verify` choice applies consistently to commit creation and branch push operations.

_Owner:_ Ifiok Jr. _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`8b73540`](https://github.com/monochange/monochange/commit/8b7354011d99194a74450ad6907bcff5978b8e28) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Consolidate affected-package configuration

> **Breaking change** — affected-package policy now lives in `[changesets.affected]`. Configurations using the previous `[changesets.verify]` section must rename it, and configurations using the hosted-source affected-package policy section (`[source.bot.changesets]` in older configs, or `[source.affected]` in prerelease configs) must move `enabled`, `required`, `skip_labels`, `comment_on_failure`, `changed_paths`, and `ignored_paths` into `[changesets.affected]`.

Move affected-package policy settings into the changesets configuration:

```toml
[changesets.affected]
enabled = true
required = true
skip_labels = ["no-changeset-required"]
comment_on_failure = true
changed_paths = ["Cargo.toml", "Cargo.lock"]
ignored_paths = ["**/tests/**"]
```

The Rust configuration model now exposes `ChangesetSettings::affected` with `ChangesetAffectedSettings`; the previous `ChangesetSettings::verify`, `SourceConfiguration::bot`, `SourceConfiguration::affected`, `ProviderChangesetBotSettings`, `ProviderAffectedSettings`, and `ProviderBotSettings` types or fields have been removed.

The `mc affected` policy command now reports `skipped` when it runs on a generated release pull request branch whose name starts with `source.pull_requests.branch_prefix`, allowing CI to ignore those branches.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #340](https://github.com/monochange/monochange/pull/340) _Introduced in:_ [`d5d8856`](https://github.com/monochange/monochange/commit/d5d8856b1522cd4ad70eeb06abd4d33ad7f0c9b6)

## [0.2.0](https://github.com/monochange/monochange/releases/tag/v0.2.0) (2026-04-21)

### 🚀 Feature

#### add per-crate Codecov coverage flags and crate-specific coverage badges

monochange now uploads one Codecov coverage flag per public crate while keeping the existing workspace-wide upload.

**Before:**

- Codecov only received the overall workspace LCOV upload
- crate READMEs linked their coverage badge to the shared repository-wide Codecov page
- Codecov patch coverage enforced a 100% target for PR status checks

**After:**

- CI splits the workspace LCOV report into one upload per public crate using a Codecov flag named after the crate
- each published crate README now points its coverage badge at that crate’s own Codecov flag page, for example `?flag=monochange_core`
- the repository keeps the overall workspace coverage upload and lowers the Codecov patch coverage status target to 95%

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #255](https://github.com/monochange/monochange/pull/255) _Introduced in:_ [`26e13ff`](https://github.com/monochange/monochange/commit/26e13fff071e93dc32fe071a5771232c980ebd46) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 📝 Changed

#### move crate include lists into published manifests

The published library crates in this workspace now declare their `include` file lists in each crate's own `Cargo.toml` instead of inheriting that setting from `[workspace.package]`.

**Before (`crates/monochange_core/Cargo.toml`):**

```toml
[package]
include = { workspace = true }
readme = "readme.md"
```

The package contents depended on the root workspace manifest carrying:

```toml
[workspace.package]
include = ["src/**/*.rs", "Cargo.toml", "readme.md"]
```

**After:**

```toml
[package]
include = ["src/**/*.rs", "Cargo.toml", "readme.md"]
readme = "readme.md"
```

This keeps each published crate self-contained when packaging, auditing, or updating manifest metadata and avoids relying on a shared workspace-level `include` definition for crates.io package contents.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #227](https://github.com/monochange/monochange/pull/227) _Introduced in:_ [`78af3c2`](https://github.com/monochange/monochange/commit/78af3c244a4090965b455e2879b33a160e28da77) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### align provider and hosting release examples with package publication metadata

The hosting/provider crates in this PR all moved together around the same outward shape change: `ReleaseManifest` now carries `package_publications`, and the provider-facing examples and compatibility fixtures now show that field consistently.

**Before:**

```rust
let manifest = ReleaseManifest {
    release_targets: vec![target],
    released_packages: vec!["workflow-core".to_string()],
    changed_files: Vec::new(),
    ..todo!()
};
```

**After:**

```rust
let manifest = ReleaseManifest {
    release_targets: vec![target],
    released_packages: vec!["workflow-core".to_string()],
    package_publications: Vec::new(),
    changed_files: Vec::new(),
    ..todo!()
};
```

`monochange_github` updates its public example to match the new manifest shape, while `monochange_hosting`, `monochange_gitlab`, and `monochange_gitea` now exercise the same field in their compatibility coverage instead of lagging behind `monochange_core`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #205](https://github.com/monochange/monochange/pull/205) _Introduced in:_ [`62801a7`](https://github.com/monochange/monochange/commit/62801a789eca1186717abc5619407d59aa4584b6) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 🔨 Refactor

#### align crate docs and readability with the workspace style guide

This pass improves readability and documentation consistency across the workspace without changing release behavior or public APIs.

**What changed:**

- extracted shared crate-level docs into `.templates/crates.t.md` and reused them from Rust `lib.rs` module docs and crate readmes
- added missing readmes and module docs for `monochange_analysis`, `monochange_hosting`, and `monochange_test_helpers`
- rewrote a few nested control-flow sections into flatter early-return or `match`-based forms in `monochange`, `monochange_config`, `monochange_gitea`, `monochange_gitlab`, `monochange_npm`, and the shared test helpers
- replaced duplicated fixture-copy helpers in `monochange_cargo` and `monochange_core` tests with the shared `monochange_test_helpers::copy_directory` utility

**Before:**

```rust
if let Some(existing_pr) = &existing {
    if content_matches {
        // skipped response
    } else {
        // update response
    }
} else {
    // create response
}
```

**After:**

```rust
match existing {
    Some(existing_pr) if content_matches => {
        // skipped response
    }
    Some(existing_pr) => {
        // update response
    }
    None => {
        // create response
    }
}
```

The result is more consistent crate documentation, less duplicated prose, and flatter control flow in a few high-traffic code paths.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #224](https://github.com/monochange/monochange/pull/224) _Introduced in:_ [`d0f76ed`](https://github.com/monochange/monochange/commit/d0f76ed56fa18e0ca9d9ec20fa9e44d413014db7) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

## [0.1.0](https://github.com/monochange/monochange/releases/tag/v0.1.0) (2026-04-13)

### 💥 Breaking Change

#### 🚀 Initial public release of monochange

**monochange** is a Rust-based release-planning toolkit for monorepos that span multiple package ecosystems. It is designed from the ground up to support the modern, AI-driven development landscape where agents and automation play a central role in software delivery.

##### What is monochange?

In today's agent-driven development environment, managing releases across diverse package ecosystems (Rust, JavaScript/TypeScript, Dart, Python, etc.) becomes increasingly complex. monochange provides a unified, programmatic interface for:

- **Change tracking**: Structured changesets that capture intent across multiple packages
- **Release planning**: Automated versioning and changelog generation
- **Multi-ecosystem support**: Native handling of Cargo, NPM, Dart, Deno, and more
- **CI/CD integration**: Seamless workflows for Gitea, GitHub, and GitLab
- **Graph-based dependency analysis**: Understanding package relationships across your monorepo

##### Why monochange matters for AI-driven workflows

As development teams increasingly rely on AI agents to generate code, manage dependencies, and orchestrate releases, monochange provides the structured foundation these agents need to operate effectively. It transforms release management from a manual, error-prone process into a deterministic, automatable workflow.

##### What's included in this release

This first release includes:

- Core changeset management engine
- Multi-ecosystem package detection and versioning
- Hosting provider integrations (Gitea, GitHub, GitLab)
- Semantic versioning utilities
- Configurable release workflows
- CLI tooling for validation and release orchestration

For complete feature details, architecture overview, and usage examples, see the [documentation](https://docs.rs/monochange).

_Owner:_ Ifiok Jr. _Introduced in:_ [`4542b5a`](https://github.com/monochange/monochange/commit/4542b5aee8b63a86c7ffc0ea9436090162a18056)
