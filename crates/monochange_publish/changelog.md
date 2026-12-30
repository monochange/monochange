# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## [0.27.2](https://github.com/monochange/monochange/releases/tag/v0.27.2) (2026-12-30)

### 🚀 Feature

#### Require published versions and trusted publishers in strict readiness

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1046](https://github.com/monochange/monochange/pull/1046)

A release can pass default publish readiness while a package has never been published or its crates.io trusted-publisher record was never configured. Two opt-in flags now close those gaps before publishing, without changing the default readiness report or exit status.

**Before:**

```bash
monochange publish readiness --from HEAD --output .monochange/local/readiness.json
```

**After:**

```bash
monochange publish readiness --from HEAD \
  --require-published \
  --require-trusted-publisher \
  --output .monochange/local/readiness.json
```

In workflow configuration use the matching step inputs:

```toml
[[cli.publish-check.steps]]
type = "PublishReadiness"
inputs = { from = "HEAD", require_published = true, require_trusted_publisher = true, output = ".monochange/local/readiness.json" }
```

- `--require-published` requires every selected package to have any published registry version, including `0.0.0`, on npm, crates.io, or pub.dev. It is independent of trusted publishing and reuses the existing package-existence probe.
- `--require-trusted-publisher` applies only to packages with trusted publishing enabled. It confirms a matching crates.io GitHub trusted-publisher record (repository owner, repository name, workflow filename, and environment) against the intended identity configured through `publish.trusted_publishing` and `[source]`, validates the configured workflow file on disk, and never uses the current pull request runner's OIDC identity or current workflow matching. The crates.io response must identify the queried crate in its `crate` field; missing or mismatched records fail closed. It requires a dedicated scoped `CARGO_REGISTRY_TOKEN` (`trusted_publishing` is a privileged endpoint scope, not a read-only scope), calls only the fixed first-party HTTPS endpoint without redirects or endpoint environment overrides, paces requests at one per second, and never includes the token or response bodies in logs or diagnostics.
- Unsupported registries or trust configurations, missing credentials or records, mismatches, malformed responses, missing publish requests, and network failures block the affected package with an actionable message. Keep trusted publishing enabled on unsupported registries and omit the strict flag or verify that registry separately. With either flag set, blocked readiness exits nonzero—including JSON output—after writing the `output` artifact and rendering the complete report.

Strict readiness resolves the configured publisher identity and workflow file, so it can run as a required release pull request check on trusted release PRs from trusted automation in a protected environment; never expose the token to untrusted pull request code or fork pull requests. Run strict checks only in trusted contexts on trusted release trees because readiness still performs publish dry-run validation that can execute package build scripts; registry credential environment variables are not forwarded to dry-run subprocesses. The `PublishReadiness` report records the enabled flags plus per-package `published` and `trusted_publisher` checks.

Library additions include `monochange_publish::CratesIoTrustedPublishingClient` for the fixed-endpoint lookup and `monochange_github::resolve_configured_github_trust_context` for configured-identity verification:

```rust
let mut client = monochange_publish::CratesIoTrustedPublishingClient::first_party(&env_map)?;
let configs = client.github_configs("my-crate").await?;
```

## [0.27.1](https://github.com/monochange/monochange/releases/tag/v0.27.1) (2026-12-27)

### 🚀 Feature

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

#### Stop publish dry runs from uploading Python packages and tagging Go modules

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1045](https://github.com/monochange/monochange/pull/1045)

`monochange publish packages --dry-run` and `monochange publish readiness` ran the real publish command for packages on PyPI and Go modules, then reported them as planned. With working PyPI credentials that uploaded the release. For a Go module it created the git tag locally, and a later real publish from the same clone then failed because the tag already existed.

Both commands now publish nothing for these packages. The `command` field of the JSON report shows what they run instead:

```text
# before
sh -c uv build --out-dir dist && uv publish --trusted-publishing always dist/*
git tag api/v1.2.3

# after
sh -c uv build --out-dir dist
git tag --list api/v1.2.3
```

If you ran either command in a repository with Python packages or Go modules, check PyPI for a version you didn't mean to release, and `git tag --list` for tags you didn't create.

## [0.27.0](https://github.com/monochange/monochange/releases/tag/v0.27.0) (2026-12-14)

### Changed

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.27.0 as part of group `main`.

## [0.26.0](https://github.com/monochange/monochange/releases/tag/v0.26.0) (2026-12-10)

### 🚀 Feature

#### Mark SemVer prereleases per target on hosted releases and publish npm dist-tags

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #949](https://github.com/monochange/monochange/pull/949)

Mixed releases that ship both stable versions (such as `1.0.1`) and prerelease versions (such as `2.0.0-rc.1`) in the same manifest now set prerelease metadata per release target instead of relying only on a single repository-wide setting:

- **GitHub, Gitea, and Forgejo (`build_release_requests`)**: sets `prerelease = true` whenever either `[source.releases].prerelease = true` or `target.version` is a SemVer prerelease, leaving stable targets in the same manifest marked as stable releases.
- **npm and pnpm publishing (`build_npm_release_publish_command`)**: passes `--tag <dist-tag>` for SemVer prerelease versions using the leading non-numeric prerelease identifier (e.g. `2.0.0-rc.1` → `--tag rc`, `0.1.0-alpha.0` → `--tag alpha`, numeric-only `1.0.0-0` → `--tag next`), preventing prereleases from accidentally replacing npm's `latest` dist-tag.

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

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.24.0 as part of group `main`.

## [0.23.0](https://github.com/monochange/monochange/releases/tag/v0.23.0) (2026-11-28)

### 💥 Breaking Change

#### Plan which packages a publish run may upload from its git ref

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #911](https://github.com/monochange/monochange/pull/911)

> **Breaking change:** `PublishRequest`, `PackagePublishOutcome`, and `PackagePublishSummary` gained fields, `PackagePublishStatus` gained two variants, and `pub_dev_trusted_publishing_ref_error` is removed. See [the 0.23 migration guide](https://monochange.github.io/monochange/guide/migrations/0.23.html).

The executor now defers a trusted pub.dev package to its own release tag instead of failing the run, and a run on such a package's own tag skips packages that publish in another run. Callers building these types with every field, or matching `PackagePublishStatus` exhaustively, must handle:

- `PublishRequest::release_tag: Option<PublishReleaseTag>`, the tag the package's release creates. `build_release_requests` fills it in; `None` means no tag.
- `PublishRequest::run_scope: PublishRunScope`, which the executor reads in release mode. `build_release_requests` sets `PublishRunScope::Publish`.
- `PackagePublishOutcome::deferred_to: Option<PublishDeferral>`, with the `reason` (`PublishDeferralReason`), `tag`, `ref`, and optional `command` of the run that publishes a deferred package.
- `PackagePublishSummary::deferred` and `PackagePublishSummary::out_of_scope`, omitted from JSON when zero, and `PackagePublishSummary::this_run`.
- `PackagePublishStatus::DeferredToTag` and `PackagePublishStatus::SkippedOutOfScope`. Neither fails the run, and `--resume` plans both again.

```rust
use monochange_publish::PublishRunScope;
use monochange_publish::assign_publish_run_scopes;
use monochange_publish::configured_release_tags;
use monochange_publish::current_env_map;

// before: monochange_publish::pub_dev_trusted_publishing_ref_error(&request, &env)
// after: plan the whole release against its tags, then read the scope of
// each selected request
let release_tags = configured_release_tags(&configuration, &packages)?;
assign_publish_run_scopes(&mut requests, &release_requests, &release_tags, &current_env_map());
for request in &requests {
    match &request.run_scope {
        PublishRunScope::Publish => {}
        PublishRunScope::DeferredToTag { deferral, .. } => {
            if let Some(command) = &deferral.command {
                println!("{}: {command}", request.package_id);
            }
        }
        PublishRunScope::OutOfScope { message } => println!("{message}"),
        PublishRunScope::MissingReleaseTag => {}
    }
}
```

`missing_release_tag_errors(&configuration, discover_packages)` lists the trusted pub.dev packages that need `tag = true`, and calls `discover_packages` only when the configuration has a candidate. `publish_is_tag_bound(&request, &env)` reports whether a request can only publish from its tag.

## [0.22.1](https://github.com/monochange/monochange/releases/tag/v0.22.1) (2026-11-27)

### Changed

- **No package-specific changes were recorded; `monochange_publish` was updated to 0.22.1 as part of group `main`.**

## [0.22.0](https://github.com/monochange/monochange/releases/tag/v0.22.0) (2026-11-25)

### 🐛 Fixed

- **Pass npm one-time passwords to pnpm 12 publishes.** `monochange publish placeholder --otp <CODE>` and OTP-enabled release publishes now set `PNPM_CONFIG_OTP` alongside `NPM_CONFIG_OTP` on the publish command. pnpm 12 ignores `NPM_CONFIG_*` variables, so pnpm workspaces previously failed with `ERR_PNPM_OTP_NON_INTERACTIVE` even when a code was supplied. The OTP recovery hints now name both variables. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #897](https://github.com/monochange/monochange/pull/897)

## [0.21.1](https://github.com/monochange/monochange/releases/tag/v0.21.1) (2026-11-08)

### 🐛 Fixed

- **Probe registries concurrently while filtering pending publishes.** Publish readiness and placeholder flows check every package against its registry before publishing, one HTTP round trip at a time. Those probes now run eight at a time, so a release with many packages spends the longest single registry round trip (plus a bounded tail) instead of the sum of every package's latency. Results keep the input order, external-mode packages stay unprobed, and errors surface exactly as before. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #838](https://github.com/monochange/monochange/pull/838)

## [0.21.0](https://github.com/monochange/monochange/releases/tag/v0.21.0) (2026-10-22)

### 💥 Breaking Change

#### Add native ecosystem fields to Rust configuration and endpoint structs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #830](https://github.com/monochange/monochange/pull/830)

> Rust callers constructing `WorkspaceConfiguration` or `RegistryEndpoints` with struct literals must initialize the new fields.

`WorkspaceConfiguration` now carries `swift`, `cocoapods`, and `gradle` settings. Add these entries to an existing struct literal:

```rust
swift: EcosystemSettings::default(),
cocoapods: EcosystemSettings::default(),
gradle: EcosystemSettings::default(),
```

Previously serialized workspace configurations remain readable: omitted native ecosystem settings deserialize to their defaults.

For `RegistryEndpoints`, prefer `RegistryEndpoints::from_env()` and override the endpoints needed by your caller. Existing explicit struct literals need these additional fields:

```rust
cocoapods_trunk_api: "https://trunk.cocoapods.org/api/v1".to_string(),
maven_central: "https://repo1.maven.org/maven2".to_string(),
```

The built-in registry defaults remain available when the corresponding environment overrides are absent.

### 🚀 Feature

#### Add swift, cocoapods, and gradle ecosystems

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #830](https://github.com/monochange/monochange/pull/830)

monochange now plans and publishes native Apple and Android packages alongside the existing ecosystems: Swift Package Manager packages (`Package.swift`, versions resolved from repository tags), CocoaPods pods (`.podspec` and `.podspec.json`, published to the CocoaPods trunk with `pod trunk push`), and Gradle libraries (`gradle.properties` with the `VERSION_NAME` convention, published to Maven Central through `./gradlew publishAndReleaseToMavenCentral`).

Configure the new ecosystems with `[ecosystems.swift]`, `[ecosystems.cocoapods]`, and `[ecosystems.gradle]`, or type packages directly:

```toml
[package.apple]
path = "platforms/apple"
type = "swift"

[package.pod]
path = "platforms/pod"
type = "cocoapods"

[package.android]
path = "platforms/android"
type = "gradle"
```

Swift support uses source-control distribution through tags and provider releases. Swift package registries are outside the built-in publish flow. Set `trusted_publishing = false` for cocoapods and gradle packages since neither the trunk nor Maven Central supports OIDC trusted publishing. Duplicate-version detection queries the CocoaPods trunk API and `repo1.maven.org` Maven metadata, and typed versioned files rewrite active podspec `s.version` declarations and selected Gradle properties during release preparation.

Gradle publish dry runs append `--dry-run` so Gradle only displays its task graph. CocoaPods dry runs retain the selected podspec and validation flags when switching to `pod spec lint`. Both CocoaPods and Gradle require real releases and do not support placeholder name reservation.

## [0.20.1](https://github.com/monochange/monochange/releases/tag/v0.20.1) (2026-10-21)

### Changed

- **No package-specific changes were recorded; `monochange_publish` was updated to 0.20.1 as part of group `main`.**

## [0.20.0](https://github.com/monochange/monochange/releases/tag/v0.20.0) (2026-10-21)

### 💥 Breaking Change

#### Record registry rate-limit rejections on publish outcomes

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #813](https://github.com/monochange/monochange/pull/813)

> Constructing `PackagePublishOutcome` outside this crate now requires the new `rate_limit` field.

`PackagePublishOutcome` gained `rate_limit: Option<PublishRateLimitHit>`, set when a registry refused the upload because of its rate limit. `PublishRateLimitHit` carries the registry's `reason`, `retry_at` (an RFC 3339 UTC timestamp), and `docs_url`. The field is skipped in JSON when it is `None`, so existing serialized reports still deserialize.

Add the field to every struct literal:

```rust
PackagePublishOutcome {
	// ...existing fields
	stderr: None,
	rate_limit: None,
}
```

New exports: `detect_rate_limit_hit(registry, output, now)` recognises a 429 or "rate limit exceeded" response in publish command output, `PublishRateLimitHit::render_message` and `render_retry_at` format it for people, `registry_display_name` maps `crates_io` to `crates.io` and similar, and `CRATES_IO_RATE_LIMIT_DOCS` links crates.io's limits page. `ensure_publish_report_succeeded` reports a rate-limited run as `<registry> rate limit stopped publishing at <package> <version>: …` with the reason, retry time, limits page, and a `help:` line.

### 🐛 Fixed

#### Suggest `monochange publish` subcommands instead of `monochange step` publish steps

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #811](https://github.com/monochange/monochange/pull/811)

Diagnostics, generated files, and help text now point at the `monochange publish` parent command instead of the equivalent `monochange step` publish steps:

- The npm one-time-password recovery hint now reads `monochange publish placeholder --otp <CODE>` instead of `monochange step placeholder-publish --otp <CODE>`.
- Trusted-publishing, readiness, and resume diagnostics suggest `monochange publish packages` and `monochange publish readiness`.
- `monochange init --provider github` writes a release workflow that runs `monochange publish packages`, and the GitHub Actions and GitLab CI batch snippets rendered by `monochange step plan-publish-rate-limits` call `monochange publish packages`.
- `monochange help step publish-packages`, `step publish-readiness`, and `step placeholder-publish` point at the preferred `monochange publish` subcommand.
- The bundled agent skill and the `@monochange/cli` readme recommend the `monochange publish` subcommands, so agents stop suggesting the `monochange step` publish forms.

The `monochange step publish-packages`, `step publish-readiness`, and `step placeholder-publish` commands still work and accept the same inputs, so existing workflows need no change. To adopt the preferred spelling in CI:

```yaml
- run: monochange publish readiness --from HEAD --output .monochange/readiness.json
- run: monochange publish packages --output .monochange/publish-result.json
```

## [0.19.1](https://github.com/monochange/monochange/releases/tag/v0.19.1) (2026-10-20)

### 🐛 Fixed

#### Publish pnpm workspaces with pnpm under trusted publishing

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #809](https://github.com/monochange/monochange/pull/809)

npm-registry packages in a pnpm workspace now always publish with `pnpm publish`, including when `publish.trusted_publishing` is enabled. Before this change, trusted publishing switched these packages to `npm publish`. npm does not understand the `workspace:` protocol, so any internal dependency declared as `workspace:*` or `workspace:^` was published verbatim and broke installs for consumers. pnpm rewrites those ranges to real versions when it packs.

pnpm 11 performs npm's OIDC trusted-publishing exchange natively, so trusted publishing from a pnpm workspace now requires pnpm 11.1.3 or later on the publishing runner:

```yaml
- uses: pnpm/action-setup@v6
  with:
    version: 11
```

pnpm publish and placeholder commands also pass `--no-git-checks`. monochange validates the release commit itself, and release jobs usually run from a detached tag checkout with build outputs in the tree, which pnpm's branch and clean-tree checks would reject. npm, Yarn, and Bun workspaces keep publishing with the `npm` CLI.

## [0.19.0](https://github.com/monochange/monochange/releases/tag/v0.19.0) (2026-10-19)

### Changed

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.19.0 as part of group `main`.

## [0.18.0](https://github.com/monochange/monochange/releases/tag/v0.18.0) (2026-10-08)

### 💥 Breaking Change

#### Breaking publish API additions for the staged publish flow

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #764](https://github.com/monochange/monochange/pull/764)

> Constructing the affected structs or matching on the affected enums outside this workspace now requires updates. `PublishRequest`, `PublishSettings`, and `PackagePublicationTarget` gained a `flow` field, `PackagePublishStatus` gained a `Staged` variant, `PackagePublishSummary` gained a `staged` counter, and `PublishProgressEvent::RunFinished` gained a `staged` field.

Add `flow: PublishFlow::Direct` (or the desired flow) to every `PublishRequest`, `PublishSettings`, and `PackagePublicationTarget` struct literal:

```rust
// Before
PublishRequest { package_id, /* … */ mode, version, /* … */ }

// After
PublishRequest { package_id, /* … */ mode, flow: PublishFlow::Direct, version, /* … */ }
```

Handle the new `PackagePublishStatus::Staged` variant in every exhaustive match; a staged outcome means the upload succeeded but the version is not installable until a maintainer approves it with 2FA. `PackagePublishSummary::staged` defaults to `0` during deserialization, and `PublishProgressEvent::RunFinished { staged, .. }` can be ignored when only totals matter.

The serialized forms stay backward compatible: JSON reports and release records without the new fields deserialize with `flow = "direct"` and `staged = 0`.

## [0.17.1](https://github.com/monochange/monochange/releases/tag/v0.17.1) (2026-10-07)

### Changed

- **No package-specific changes were recorded; `monochange_publish` was updated to 0.17.1 as part of group `main`.**

## [0.17.0](https://github.com/monochange/monochange/releases/tag/v0.17.0) (2026-10-06)

### 🐛 Fixed

#### Use the coloured monochange identity in documentation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #749](https://github.com/monochange/monochange/pull/749)

The README, crate documentation, and guide now use the selected flowing monochange mark in violet and indigo, with matching light and dark wordmarks. Square mark-only images keep the identity readable in organization avatars, Rust documentation navigation, and browser tabs.

Existing Rust documentation image URLs remain valid and receive the new artwork when this change reaches the default branch. No API, configuration, or release behavior changes.

## [0.16.0](https://github.com/monochange/monochange/releases/tag/v0.16.0) (2026-09-30)

### Changed

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.16.0 as part of group `main`.

## [0.15.0](https://github.com/monochange/monochange/releases/tag/v0.15.0) (2026-09-28)

### Changed

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.15.0 as part of group `main`.

## [0.14.0](https://github.com/monochange/monochange/releases/tag/v0.14.0) (2026-09-19)

### Changed

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.14.0 as part of group `main`.

## [0.13.0](https://github.com/monochange/monochange/releases/tag/v0.13.0) (2026-09-13)

### Changed

#### No package-specific changes were recorded; `monochange_publish` was updated to 0.13.0 as part of group `main`.

## [0.12.0](https://github.com/monochange/monochange/releases/tag/v0.12.0) (2026-09-12)

### 💥 Breaking Change

#### Replace the Dart protected-publishing warning helper with the pub.dev ref preflight

> **Breaking:** `dart_protected_publishing_warning` was removed from `monochange_publish`. Call `pub_dev_trusted_publishing_ref_error` instead. Both take `(&PublishRequest, &BTreeMap<String, String>)` and return `Option<String>`, but the new preflight detects every non-tag GitHub Actions run ref (not just `workflow_dispatch` events) and returns the message monochange fails the publish run with, so callers should surface it as an error rather than a warning.

```rust
// Before
let warning = dart_protected_publishing_warning(&request, &env_map);

// After
let error = pub_dev_trusted_publishing_ref_error(&request, &env_map);
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #692](https://github.com/monochange/monochange/pull/692)

### 🐛 Fixed

#### Fail fast when pub.dev trusted publishing runs from a non-tag ref

pub.dev rejects trusted-publishing uploads from any GitHub Actions run whose ref is not `refs/tags/<tag-pattern>` matching the published version — including `workflow_dispatch` runs dispatched on a branch, even when "Enable publishing from `workflow_dispatch` events" is enabled on pub.dev. That checkbox only allows the event name; the tag-ref requirement stays in force for every event.

Trusted pub.dev publishes from a non-tag run ref (`refs/heads/*`, `refs/pull/*`) used to log a warning and still mint a fresh OIDC token, so branch-ref dispatches failed late with an opaque registry authorization error after the token mint. They now fail before any token is minted or any dart command runs, with the working recipe: push the release tag, then `gh workflow run <workflow>.yml --ref <tag>` (or publish from the tag-push event). Runs that carry a real `PUB_TOKEN` credential keep publishing unchanged, and tag-ref runs are unaffected.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #692](https://github.com/monochange/monochange/pull/692)

## [0.11.1](https://github.com/monochange/monochange/releases/tag/v0.11.1) (2026-09-10)

### Changed

- **No package-specific changes were recorded; `monochange_publish` was updated to 0.11.1 as part of group `main`.**

## [0.11.0](https://github.com/monochange/monochange/releases/tag/v0.11.0) (2026-09-09)

### 💥 Breaking Change

#### Make package publishing outcomes obvious

Package publishing now starts human-readable output with a distinct outcome such as `Published 3 packages`, `Would publish 3 packages`, `No packages need publishing`, or `Publishing failed for 1 package`. Published or planned package versions appear immediately below the headline, with explicit counts for versions that already exist, are blocked, failed, or were not attempted.

Pass `--show-all` to `PublishPackages` or `PlaceholderPublish` when you need every package's status, trusted-publishing metadata, command, stdout, and stderr. JSON and template output always retain all package rows.

`PackagePublishSummary` now reports each domain status directly. Replace `expected`, `succeeded`, and `skipped` with `total()`, `published`, `already_exists`, `blocked`, and `not_attempted` as appropriate:

```rust
let summary = report.summary();
assert_eq!(summary.total(), report.packages.len());
assert_eq!(summary.published, 3);
assert_eq!(summary.already_exists, 2);
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #663](https://github.com/monochange/monochange/pull/663)

### 🚀 Feature

#### publish readiness verifies trusted publishing and publish order

`monochange step publish-readiness` now verifies trusted publishing for every selected package before any registry state is mutated, and validates the planned publication order against the workspace dependency graph.

##### Trusted publishing checks

For each package with `publish.trusted_publishing = true`, readiness now checks:

- the GitHub trust context (`publish.trusted_publishing.repository`, `workflow`, and the optional `environment`) resolves from configuration, source settings, or the CI environment
- the referenced workflow file exists under `.github/workflows/`
- the current environment can verify the CI/OIDC identity when a supported CI provider is detected; failures inside a supported provider block the package because the publish would fail outright
- the package exists on npm, crates.io, and pub.dev. These registries only accept trusted publishing for packages that already exist — a never-published package is blocked with guidance to bootstrap via `monochange step placeholder-publish`. Existing packages are reported as `manual_verification_required` because trusted publisher entries cannot be read back without registry credentials; the report includes the registry setup URL. Registry lookups are skipped (non-blocking) for registries without a public probe and when the network is unavailable.

Each package row in the readiness artifact gains a `trusted_publishing` finding with status `disabled`, `verified`, `manual_verification_required`, or `blocked`; blocked findings block the package and the overall report. Text and Markdown reports render the new column, and local (non-CI) runs degrade identity checks to `manual_verification_required` so the report stays useful during development.

The artifact schema advances from version 2 to 3; regenerate readiness artifacts after upgrading.

##### Publication order checks

The artifact now records the dependency-corrected `publish_order` and `order_findings`. The readiness step independently validates the planned order against the workspace dependency graph (including dev-dependencies): a package scheduled before one of its workspace dependencies is a blocking order finding that marks the package as blocked. A release record whose recorded publication order differs from the corrected plan is a non-blocking note, because `publish-packages` follows the dependency-corrected order.

##### Publish-run preflight

Real `monochange step publish-packages` runs now run every readiness checker for all packages before the first publish command executes. A package that cannot publish aborts the run before any registry mutation, instead of failing midway after other packages have already been published. Trusted-publishing project-side checks are registered for every built-in registry, so a package whose trust configuration cannot support the publish is caught in preflight too.

`monochange_publish::registry_client` now bounds every registry request with a 30-second connect timeout and a 60-second total timeout, so an unresponsive registry surfaces as a handled error instead of stalling a publish run or readiness check indefinitely.

New `monochange_publish` APIs: `registry_package_exists_with_transport` probes package existence on npm, crates.io, and pub.dev; `publish_order_dependency_edges` and `publish_order_dependency_fields` are now public for order validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #666](https://github.com/monochange/monochange/pull/666)

## [0.10.0](https://github.com/monochange/monochange/releases/tag/v0.10.0) (2026-09-03)

### 🚀 Feature

#### add `publish.fail_on_duplicate` and keep already-published packages skipped by default

`monochange step publish-packages` now documents its default behavior explicitly: when a version is already published on the target registry, the package is skipped (`skipped_existing`) instead of failing the step. Only packages that genuinely cannot publish fail the step, so re-running a partially published release stays green.

A new per-package (and per-ecosystem) publish option opts into the strict behavior:

```toml
[package.pina_sdk_ids.publish]
fail_on_duplicate = true
```

With `fail_on_duplicate` enabled, a package whose version already exists on the registry (release mode only, including dry runs) is reported as `failed` with the message `… already exists on … and`publish.fail_on_duplicate`rejects duplicate version publications`, remaining packages are marked as not attempted, and the step exits non-zero. Placeholder publishing keeps its idempotent skip behavior regardless of the setting. The option flows from `monochange.toml` into release-record publication targets and the built-in `PublishPackages` step, and is documented in the configuration guide and the regenerated JSON Schemas.

The built-in `publish-packages` step also exposes the policy as a boolean CLI input: `monochange step publish-packages --fail-on-duplicate` forces the strict policy for that run and overrides per-package settings without editing configuration. Dry-run integration tests snapshot the skip, failure, and planned outcomes for both the configuration-driven and CLI-driven variants.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #645](https://github.com/monochange/monochange/pull/645) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

#### mint a fresh pub.dev OIDC token immediately before every dart trusted publish

`monochange step publish-packages` (and every workflow that publishes Dart packages through monochange) now mints a fresh GitHub Actions OIDC token right before each `dart pub publish` invocation when the package is opted into pub.dev trusted publishing. Runtime output for successful publishes is unchanged.

GitHub OIDC tokens expire after five minutes ([actions/toolkit#2048](https://github.com/actions/toolkit/issues/2048)), but `dart-lang/setup-dart` mints the pub.dev token once, during workflow setup. Multi-ecosystem release runs that spend minutes on cargo/npm/deno work before reaching the dart publish step then present a token that pub.dev rejects with `Invalid JWT token: invalid timestamps` — and the pub client deletes the stored credential, so the next run cannot even find it. monochange now performs the same exchange setup-dart performs at setup time, but per publish and seconds before the upload:

1. Detect the runner-provided OIDC endpoint (`ACTIONS_ID_TOKEN_REQUEST_URL` plus `ACTIONS_ID_TOKEN_REQUEST_TOKEN`). When either is missing — local runs, or workflows without `permissions: id-token: write` — behavior is unchanged.
2. Request an audience-`https://pub.dev` JWT from that endpoint and export it as `PUB_TOKEN` in the publish command's environment.
3. Run `dart pub token add https://pub.dev --env-var PUB_TOKEN` so the pub client reads the fresh token from `PUB_TOKEN` at request time (re-registering is idempotent and self-heals credentials that a previous auth failure deleted).

The publish job needs `id-token: write`:

```yaml
# .github/workflows/publish.yml
permissions:
  contents: write
  id-token: write # required for pub.dev trusted publishing
```

If minting fails (for example, because `id-token: write` was not granted), the dart publish fails fast with that recovery hint instead of uploading with a stale credential: `refreshing the pub.dev trusted publishing token for package … failed: … the workflow job must grant permissions: id-token: write`. Packages that rely on stored long-lived credentials or publish outside GitHub Actions with trusted publishing disabled are unaffected.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #647](https://github.com/monochange/monochange/pull/647) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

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

- No package-specific changes were recorded; `monochange_publish` was updated to 0.9.1 as part of group `main`.

## [0.9.0](https://github.com/monochange/monochange/releases/tag/v0.9.0) (2026-08-14)

### 🚀 Feature

#### Add a configurable publish timeout with retries and a Dart protected-publishing warning

- New `publish.timeout` settings (`timeout_seconds` default 60, `retries` default 2) cap how long a single package publish command may hang before it is killed and retried. Set `timeout_seconds = 0` to disable the timeout.
- Publish commands that time out are retried up to `retries` times; after the final attempt the package is reported as timed out instead of hanging the whole job.
- Dart/pub.dev packages using protected (trusted) publishing from a GitHub Actions `workflow_dispatch` event without a `PUB_TOKEN` fallback now emit a warning explaining that pub.dev automated publishing may require publishing from a pushed tag rather than a workflow dispatch

Configure the timeout per package or ecosystem:

```toml
[package.my-dart-package.publish.timeout]
timeout_seconds = 90
retries = 3
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #630](https://github.com/monochange/monochange/pull/630)

### 🐛 Fixed

#### Report every expected package after publishing stops on failure

Sequential package publishing remains fail-fast, but its report now includes every package that was expected. Packages not attempted after the first failure are recorded as blocked with an explanation, reported as skipped in progress totals, and remain eligible for a resumed publish.

**Before:**

```text
◆ Publish complete: 13 packages, ✅ 12 published, ⏭️ 0 skipped, ❌ 1 failed
```

**After:**

```text
◆ Publish complete: 45 expected, ✅ 12 succeeded, ❌ 1 failed, ⏭️ 32 skipped
```

The library also exposes a derived summary without changing the persisted report schema:

```rust
// before
let report: PackagePublishReport = execute_publish_requests(...).await?;

// after
let report: PackagePublishReport = execute_publish_requests(...).await?;
let summary: PackagePublishSummary = report.summary();
assert_eq!(summary.total(), 45);
assert_eq!(summary.published, 12);
assert_eq!(summary.failed, 1);
assert_eq!(summary.blocked, 32);
```

Publish errors now include these aggregate counts and retain the failed package's command diagnostics. Command error rendering preserves stdout-only failures and clearly labels both streams when both are available.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #629](https://github.com/monochange/monochange/pull/629)

#### Remove colon-delimited built-in step compatibility

> **Breaking change** — colon-delimited top-level built-in step tokens are no longer accepted.
>
> Split each obsolete generated-step token into two arguments: the `step` namespace followed by the step name.

monochange now recognizes built-in steps only through the nested `step <name>` command tree. Obsolete colon-delimited names are no longer parsed, classified, reserved by configuration validation, or suggested by publishing errors, so scripts, telemetry, help text, and configuration all agree on one command shape.

Use the nested invocation:

```nu
monochange step validate
```

Update automation and argument arrays at the same boundary. For example, replace a single generated-step argument with two arguments: `["step", "validate"]`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #625](https://github.com/monochange/monochange/pull/625)

## [0.8.4](https://github.com/monochange/monochange/releases/tag/v0.8.4) (2026-07-11)

### 🐛 Fixed

#### report Dart trusted publishing authentication failures

Built-in package publishing now runs registry publish commands with stdin closed so commands cannot wait indefinitely for interactive authentication prompts in CI. This helps `dart pub publish --force` fail fast when pub.dev credentials or trusted-publishing context are missing instead of waiting until the workflow timeout.

When pub.dev publishing reports an authentication or credential error, monochange now appends guidance for the common trusted-publishing setup issues:

```text
pub.dev publishing could not authenticate non-interactively. If this package uses trusted publishing, verify the GitHub workflow has `id-token: write`, runs with the GitHub Actions environment configured on pub.dev, matches the package repository and tag/event policy, and runs `dart-lang/setup-dart` before `dart pub publish`.
```

Token fallback workflows are also pointed to the explicit pub token setup command:

```bash
dart pub token add https://pub.dev --env-var PUB_TOKEN
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #623](https://github.com/monochange/monochange/pull/623)

## [0.8.3](https://github.com/monochange/monochange/releases/tag/v0.8.3) (2026-06-29)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.8.3 as part of group `main`.

## [0.8.2](https://github.com/monochange/monochange/releases/tag/v0.8.2) (2026-06-18)

### 🐛 Fixed

#### Move rate-limit policy planning into publish core

Keep `monochange` as the CLI crate while moving publish rate-limit policy and window planning helpers into `monochange_publish`.

Ecosystem manifest update planning now lives in the relevant ecosystem crates with `monochange` acting as the CLI orchestrator. Hosted-source adapters now own release URL and release request planning behavior. The test helper crate also centralizes binary lookup for integration tests that need the `monochange` executable. `monochange_github` constrains the GitHub client transitive dependency set so release-job lockfile regeneration stays compatible with the pinned nightly toolchain.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #614](https://github.com/monochange/monochange/pull/614)

#### include CLI help markdown in published crate packages

The `monochange` crate package now includes markdown files from `src/` when Cargo builds the publish tarball. This keeps embedded CLI help text available to downstream builds and to `cargo publish` verification.

Before this fix, publishing could package `src/cli.rs` without the `src/cli_after_long_help.md` file referenced by `include_str!`, causing the crate verification step to fail with a missing-file error.

Command:

```bash
cargo publish --dry-run --manifest-path crates/monochange/Cargo.toml
```

After this change, the dry run can compile the packaged tarball because `src/cli_after_long_help.md` is included alongside the Rust sources.

The `monochange step publish-packages --stream-output` flag now streams package-manager stdout and stderr while commands run, while still capturing those streams in the publish report. The publish workflow enables this opt-in flag so Cargo verification errors from `cargo publish`, including missing packaged files, are visible in the normal CI log instead of only appearing in a later summarized report or annotation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #615](https://github.com/monochange/monochange/pull/615)

## [0.8.1](https://github.com/monochange/monochange/releases/tag/v0.8.1) (2026-06-09)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.8.1 as part of group `main`.

## [0.8.0](https://github.com/monochange/monochange/releases/tag/v0.8.0) (2026-06-04)

### 🐛 Fixed

#### Update package documentation for the nested CLI command API

Updated generated package documentation, skill guidance, provider-facing examples, and release-record schema fixture text to refer to the new `monochange step <name>` and `monochange run <name>` command paths where those packages expose or document monochange CLI workflows.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #597](https://github.com/monochange/monochange/pull/597) · _Related issues:_ [#35](https://github.com/monochange/monochange/issues/35)

#### Add group package max bump controls

Allow version group package entries to use table syntax with `max_bump` so a member can cap how much its own changes raise the group version. String package entries keep the existing behavior and table entries default to `max_bump = "major"`; `max_bump = "none"` keeps the package aligned with the group without allowing that package's own changes to raise the group bump.

Rename CLI snapshot bump-cap fields from `max_semver_bump` to `max_bump`.

```json
{
	"commands": [
		{
			"path": ["experimental"],
			"max_bump": "minor"
		}
	]
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #602](https://github.com/monochange/monochange/pull/602)

## [0.7.0](https://github.com/monochange/monochange/releases/tag/v0.7.0) (2026-06-03)

### 🚀 Feature

#### Use snake_case for durable JSON schemas

Normalize durable monochange JSON schemas, release records, and CLI/report outputs to snake_case while preserving migration support for legacy camelCase release records.

```json
{
	"schema_version": "0.4",
	"kind": "monochange.release_record"
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #589](https://github.com/monochange/monochange/pull/589)

### 🐛 Fixed

#### Add npm placeholder publish OTP support

Allow npm placeholder publishing to receive a one-time password for accounts that require 2FA during publish operations.

Before, `mc placeholder-publish` and `mc step:placeholder-publish` could only invoke `npm publish` without an OTP, causing npm `EOTP` failures for publish-time 2FA accounts.

After, pass a fresh code with `--otp`:

```sh
mc placeholder-publish --otp 123456
mc step:placeholder-publish --from HEAD --otp 123456
```

The generated npm process receives the code through `NPM_CONFIG_OTP`, keeping it out of command arguments, reports, and failure messages.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #590](https://github.com/monochange/monochange/pull/590)

## [0.6.8](https://github.com/monochange/monochange/releases/tag/v0.6.8) (2026-05-31)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.6.8 as part of group `main`.

## [0.6.7](https://github.com/monochange/monochange/releases/tag/v0.6.7) (2026-05-30)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.6.7 as part of group `main`.

## [0.6.6](https://github.com/monochange/monochange/releases/tag/v0.6.6) (2026-05-29)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.6.6 as part of group `main`.

## [0.6.5](https://github.com/monochange/monochange/releases/tag/v0.6.5) (2026-05-29)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.6.5 as part of group `main`.

## [0.6.4](https://github.com/monochange/monochange/releases/tag/v0.6.4) (2026-05-28)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.6.4 as part of group `main`.

## [0.6.3](https://github.com/monochange/monochange/releases/tag/v0.6.3) (2026-05-28)

### Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.6.3 as part of group `main`.

## [0.6.2](https://github.com/monochange/monochange/releases/tag/v0.6.2) (2026-05-27)

### 🐛 Fixed

#### Refresh documentation audit coverage

Updates documentation, CLI help text, package README content, and packaged skill guidance so the documented command surface matches the current monochange CLI and release workflow behavior.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #546](https://github.com/monochange/monochange/pull/546)

#### Include required files in placeholder publish directories

Placeholder publish directories now include a `LICENSE` and `CHANGELOG.md` alongside the placeholder `README.md` and registry manifest. This lets Dart placeholder packages pass pub.dev's required-file validation during `mc step:placeholder-publish`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #547](https://github.com/monochange/monochange/pull/547)

#### Fix placeholder publish skipping external-mode packages

Previously, `mc step:placeholder-publish` skipped packages configured with `publish.mode = "external"`, showing messages like "package opted out of built-in publishing". This was incorrect because placeholder publishing is a bootstrap utility separate from normal release publishing.

Now placeholder publishing proceeds for all publishable packages regardless of `publish.mode`. The following safeguards remain in effect:

- `publish.enabled = false` still opts out completely
- Private/unpublishable package metadata is still respected
- Registry support limitations are still enforced

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #543](https://github.com/monochange/monochange/pull/543) · _Closed issues:_ [#542](https://github.com/monochange/monochange/issues/542)

## [0.6.1](https://github.com/monochange/monochange/releases/tag/v0.6.1) (2026-05-24)

### 🚀 Feature

#### Resilient discovery and Dart/Flutter ecosystem unification

###### Discovery no longer crashes on unfamiliar ecosystems

`mc init` and `discover_all` now gracefully handle errors from individual ecosystem adapters. When an adapter (e.g. npm) fails in a monorepo that doesn't use that ecosystem (e.g. a Dart monorepo), the error is logged as a warning and discovery continues with remaining adapters instead of aborting. The npm adapter's `expand_member_patterns` also guards against workspace glob patterns that resolve to directories without a `package.json`.

###### Flutter merged into the Dart ecosystem

`Ecosystem::Flutter` and `PackageType::Flutter` have been removed. Flutter packages use `Ecosystem::Dart` with an `is_flutter` metadata flag on the package record, since Flutter and Dart share `pubspec.yaml`, `pub.dev`, and the same tooling. The publish and lockfile commands now check this metadata to choose `flutter pub get`/`flutter pub publish` vs `dart pub get`/`dart pub publish`. Config files that use the string `"flutter"` are deserialized to `Ecosystem::Dart` or `PackageType::Dart` for backward compatibility.

```toml
# Before (still works, maps to dart ecosystem):
[[packages]]
type = "flutter"

# After (preferred):
[[packages]]
type = "dart"
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #530](https://github.com/monochange/monochange/pull/530) _Introduced in:_ [`7a1ef20`](https://github.com/monochange/monochange/commit/7a1ef2061ac22a0bb9918b113009d468aa471083)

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

#### Add prerelease mode

Add first-class prerelease configuration and release planning support.

Prerelease mode now writes `.monochange/prerelease-state.json`, preserves the original stable baseline across repeated prerelease preparations, supports planned/current/fixed stable bases, and can synthesize prerelease plans without changesets.

Validation now rejects stale prerelease state when prerelease mode is disabled, stable release preparation removes the prerelease state file, and `[prerelease].branches` can override stable release branch restrictions for prerelease tag/publish steps.

Enable incrementing alpha prereleases from the next planned stable version:

```toml
[prerelease]
enabled = true
channel = "alpha"
numbering = "increment"
base = "planned"
branches = ["next", "prerelease/*"]
```

Use release-candidate prereleases from the current stable baseline when you want a tagged binary build without applying changeset bump severity yet:

```toml
[prerelease]
enabled = true
channel = "rc"
numbering = "increment"
base = "current-stable"
publish_packages = false
```

Use a fixed `0.0.0` nightly-style prerelease line with date-based identifiers:

```toml
[prerelease]
enabled = true
channel = "nightly"
numbering = "date"
base = "fixed"
base_version = "0.0.0"
keep_changesets = true
changelog = false
release_notes = true
publish_packages = false
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #522](https://github.com/monochange/monochange/pull/522) _Introduced in:_ [`9a5fe30`](https://github.com/monochange/monochange/commit/9a5fe305600c17364f8916fe9cfc160825dfda5c) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

## [0.5.1](https://github.com/monochange/monochange/releases/tag/v0.5.1) (2026-05-15)

### 📝 Changed

- No package-specific changes were recorded; `monochange_publish` was updated to 0.5.1 as part of group `main`.

## [0.5.0](https://github.com/monochange/monochange/releases/tag/v0.5.0) (2026-05-14)

### 🚀 Feature

#### Configurable publish-order dependency fields

Add configurable ecosystem-specific dependency fields for package publish ordering across npm, Cargo, Deno, Dart/Flutter, Python, and Go.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #472](https://github.com/monochange/monochange/pull/472) _Introduced in:_ [`0d9cf46`](https://github.com/monochange/monochange/commit/0d9cf461a05057b61efa987d361ebd27d800dbdb) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8) _Closed issues:_ [#465](https://github.com/monochange/monochange/issues/465)

#### Publish all configured packages

Add a `--all` flag to the PublishPackages CLI step so migration workflows can publish every configured package, including packages that were not part of the prepared release record.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #461](https://github.com/monochange/monochange/pull/461) _Introduced in:_ [`3d956cd`](https://github.com/monochange/monochange/commit/3d956cd3e34747e088add98fe0358251f388782f) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Add progress logging to `mc publish`

When running `mc publish`, each package being processed is now logged via `tracing::info!` so users can observe progress in real time. Use `--log-level info` or set `RUST_LOG=info` to see these messages. When `--quiet` is set, no tracing subscriber is initialized so the log messages are silently discarded (zero overhead).

Log events emitted during the publish loop:

- **`publishing package`** — at the start of processing each package, with `package_name`, `version`, `registry`, `dry_run`, and `mode` fields
- **`skipping external package`** — when a package opts out of built-in publishing
- **`skipping already-published version`** — when the version already exists on the registry
- **`would publish package (dry run)`** — when `--dry-run` would publish the package
- **`published package`** — on successful publish
- **`publish command failed to execute`** (`tracing::error`) — when the publish command cannot run
- **`publish command returned non-zero exit`** (`tracing::error`) — when the publish command fails

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #453](https://github.com/monochange/monochange/pull/453) _Introduced in:_ [`586ffb6`](https://github.com/monochange/monochange/commit/586ffb6b61c7f61b0a6bbcafc8dc2dbfa66d7203) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Remove automated npm trust configuration during publish

Removed the `npm trust` command execution from the publish loop. Trust configuration for npm packages must now be done manually or via separate tooling — `mc publish` no longer runs `npm trust github` or `npm trust list` automatically.

When trusted publishing is enabled for npm packages, the publish command now uses `npm` directly instead of `pnpm` (already the case via `npm_publish_program`). An environment variable override for forcing pnpm during trusted publishing can be added in a future release.

Removed `PublishTrustHandler::configure_successful_publish_trust` from the trait and its `CliPublishTrustHandler` implementation. Removed `configure_npm_trusted_publishing` from `package_publish`. Removed `build_npm_trust_list_command` from `monochange_npm`. The `trust_outcome_for_skip` and `planned_trust_outcome` methods remain, showing informational messages about how to manually configure trust.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #456](https://github.com/monochange/monochange/pull/456) _Introduced in:_ [`628a1ea`](https://github.com/monochange/monochange/commit/628a1ea18b62b60551c7648e16405a685cacb5f4) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

### 🐛 Fixed

#### Include Cargo development dependencies in publish ordering

Cargo package publishing now orders runtime, build, and development dependencies before dependents. This prevents a crate from being published before an unpublished workspace crate referenced through `dev-dependencies` or `build-dependencies`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #466](https://github.com/monochange/monochange/pull/466) _Introduced in:_ [`add0671`](https://github.com/monochange/monochange/commit/add0671b798d2dd4ab6e142801b1b5cac6842a1a) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Validate Cargo private dependency publishing hazards

Cargo linting now reports publishable packages that depend on private workspace packages through `dependencies`, `dev-dependencies`, or `build-dependencies`. Package publish dry runs now execute the registry dry-run command and preserve its stdout and stderr in the publish report instead of only planning the command.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #470](https://github.com/monochange/monochange/pull/470) _Introduced in:_ [`66ffdf7`](https://github.com/monochange/monochange/commit/66ffdf734129fb267fe61dd821e55c292dab5c0e) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Publish progress output

Add emoji-based publish progress reporting on stderr with deterministic CI-friendly output and terminal-aware loading markers.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #469](https://github.com/monochange/monochange/pull/469) _Introduced in:_ [`603c731`](https://github.com/monochange/monochange/commit/603c731a60d66f49b876a14467909efd4585408a) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

## [0.4.2](https://github.com/monochange/monochange/releases/tag/v0.4.2) (2026-05-10)

### 🚀 Feature

#### Order publish plans by dependencies

Order publish plans by workspace dependencies before applying registry rate-limit windows, and run CI publishing as one dependency-ordered publish operation.

This keeps dependent packages from publishing before their internal dependencies are available and adds realistic fixture coverage for non-alphabetical cargo dependency graphs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #364](https://github.com/monochange/monochange/pull/364) _Introduced in:_ [`67eae95`](https://github.com/monochange/monochange/commit/67eae951e6a35a9b4c7c6489e89cd4779e44234e) _Last updated in:_ [`2392845`](https://github.com/monochange/monochange/commit/2392845ec29289e3f219aca20ac343cf79ee965e)

## [0.4.1](https://github.com/monochange/monochange/releases/tag/v0.4.1) (2026-05-10)

### 🐛 Fixed

#### Split crate boundaries for changelog, config, and publish behavior

Move changelog rendering into `monochange_changelog`, shift publish planning and execution helpers into `monochange_publish`, and reduce direct concrete ecosystem/provider dependencies in `monochange_config`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #441](https://github.com/monochange/monochange/pull/441) _Introduced in:_ [`ae8ea56`](https://github.com/monochange/monochange/commit/ae8ea563ae95c6cc4e8d3d1acdc5303069ea44cf)

## [0.4.0](https://github.com/monochange/monochange/releases/tag/v0.4.0) (2026-05-09)

### 💥 Breaking Change

#### Extract publish support into a dedicated crate

Move the publish support surface out of the top-level `monochange` crate and into the new `monochange_publish` crate. The extracted crate now owns the publish report/request models, trusted-publishing capability detection, provider/registry capability messages, and built-in publish command builders for npm, pnpm, Cargo, Dart, Flutter, JSR, PyPI, and Go proxy releases.

This keeps `monochange` focused on orchestration while giving publish integrations a dedicated crate boundary for future registry checks, readiness logic, and provider-specific publishing workflows.

```text
monochange_publish owns reusable publish capabilities and command construction.
monochange wires those capabilities into CLI workflows and release orchestration.
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #397](https://github.com/monochange/monochange/pull/397) _Introduced in:_ [`fa78e4d`](https://github.com/monochange/monochange/commit/fa78e4db56fd3a6897896c6e1b1c62ea2d8e46b9) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

### 🚀 Feature

#### Consolidate adapter traits to remove ecosystem match arms

Replace hardcoded ecosystem and registry match arms in `workspace_ops`, `monochange_config`, and `monochange_publish` with adapter registry dispatch.

- Expand `EcosystemAdapter` in `monochange_core` with `load_configured`, `supported_versioned_file_kind`, and `validate_versioned_file`.
- Add `From<EcosystemType>` and `From<PackageType>` conversions for `Ecosystem`.
- Add `FromStr` for `Ecosystem` and extract `default_registry_kind_for_ecosystem` into `monochange_core`.
- Implement the new trait methods in all ecosystem adapter crates.
- Replace `discover_packages` body with `build_ecosystem_registry().discover_all(root)?`.
- Replace `discover_release_workspace` `load_configured` match arms with registry dispatch.
- Replace `path_is_supported_for_ecosystem` and `validate_ecosystem_version_readable` match arms in `monochange_config` with registry dispatch.
- Introduce `PublishAdapter` trait and `PublishCommandBuilder` in `monochange_publish` to replace `build_publish_command` registry match arms.
- Extract `default_registry_kind_for_ecosystem` mapping out of `package_publish.rs` into `monochange_core`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #429](https://github.com/monochange/monochange/pull/429) _Introduced in:_ [`271e554`](https://github.com/monochange/monochange/commit/271e55420154265e798a0de3adf26a64faba66c8)

#### Move CommandExecutor and command rendering into monochange_publish

Extract `CommandOutput`, `CommandExecutor`, `ProcessCommandExecutor`, and the helper functions `render_command` and `render_command_error` from `monochange::package_publish` into `monochange_publish`. This continues the Phase 2 crate boundary cleanup by ensuring the publish crate owns all command execution infrastructure used during publishing.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #409](https://github.com/monochange/monochange/pull/409) _Introduced in:_ [`f08c48b`](https://github.com/monochange/monochange/commit/f08c48be727539436ba7d839fa93a6ca5df7d0bb)

#### Move registry infrastructure from `monochange` into `monochange_publish`

This change relocates registry-facing utilities so the publish crate owns all HTTP transport and registry endpoint concerns:

- `RegistryEndpoints` – configurable registry base URLs with environment fallbacks
- `registry_client()` – shared blocking HTTP client with monochange user-agent
- `package_can_be_published()` – predicate that checks publish enablement and state
- `filter_pending_publish_requests()` – filters out already-published or external entries
- `filter_pending_publish_requests_with_transport()` – same with transport-aware checks
- `registry_version_exists()` – ecosystem-aware version existence probe
- `crates_io_version_exists()` – Crates.io API version lookup with index fallback
- `crates_io_index_version_exists()` – sparse-index version existence check
- `crates_io_index_entry_path()` – sparse-index path computation for a crate name

`monochange` now delegates to these via `monochange_publish` imports rather than owning the implementation. `publish_rate_limits.rs` also imports them from `monochange_publish` instead of `package_publish` directly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #404](https://github.com/monochange/monochange/pull/404) _Introduced in:_ [`7b09570`](https://github.com/monochange/monochange/commit/7b09570cd076b97c49210b6f3e1aeb33fb7eaf68)

#### Move resume and dependency ordering to monochange_publish

Move resume/artifact logic (`read_publish_report_artifact`, `write_publish_report_artifact`, `ensure_publish_report_succeeded`, `resume_publish_requests`, `merge_publish_resume_report`) and dependency ordering (`order_release_requests_by_publish_dependencies`, `render_publish_dependency_cycle`) from `monochange` into `monochange_publish`.

This continues the Phase 2 crate boundary audit by removing more publish-orchestration helpers from the top-level `monochange` crate into the dedicated `monochange_publish` crate where they belong.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #412](https://github.com/monochange/monochange/pull/412) _Introduced in:_ [`86cbd66`](https://github.com/monochange/monochange/commit/86cbd668fbbd1ce20154a7b3102eed18e26209a8)

### 🐛 Fixed

#### Move Cargo publish readiness blockers into monochange_cargo

Move `cargo_publish_readiness_blockers` and workspace package table helpers (`read_workspace_package_table`, `maybe_read_workspace_manifest_contents`, `parse_workspace_manifest_value`, `extract_workspace_package_table`) from the top-level `monochange` crate into `monochange_cargo`.

Also fixes a clippy `indexing_slicing` lint in `monochange_publish` that was introduced by the previous resume/dependency-ordering extraction.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #413](https://github.com/monochange/monochange/pull/413) _Introduced in:_ [`904ba37`](https://github.com/monochange/monochange/commit/904ba37962c1fb2db7af87ebfa2ef80230c780a5)

#### Remove grouped release member summaries

Grouped release notes no longer include generated changed or synchronized member lists, keeping the release note summary focused on the group release itself.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #395](https://github.com/monochange/monochange/pull/395) _Introduced in:_ [`2d012ff`](https://github.com/monochange/monochange/commit/2d012ff900a612f4aed6e4d7034c8c876f50aeae) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

### 🧪 Testing

#### Extract inline test modules into separate files

Move all inline `#[cfg(test)] mod tests { ... }` blocks out of source files into dedicated test files. This reduces source file sizes and keeps test code in a consistent `__tests/` directory structure next to the module it tests.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #416](https://github.com/monochange/monochange/pull/416) _Introduced in:_ [`3535c88`](https://github.com/monochange/monochange/commit/3535c887c46d66db2768377cb5f01406f6e9a8b6)

#### Normalize Rust unit test file layout

Move Rust unit tests into colocated `__tests__/` directories and name each file after the module under test with a `_tests.rs` suffix.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #428](https://github.com/monochange/monochange/pull/428) _Introduced in:_ [`b61cc3e`](https://github.com/monochange/monochange/commit/b61cc3e66989fd83ffb16a31568d2f46d7075216)
