<div align="center">

<h1>monochange</h1>

<p><strong>One release-planning, linting, and CI automation engine for polyglot monorepos.</strong></p>

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<!-- {=crateReadmeBadgeRow:"monochange"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange-orange?logo=rust)](https://crates.io/crates/monochange) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange-1f425f?logo=docs.rs)](https://docs.rs/monochange/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange)](https://codecov.io/gh/monochange/monochange?flag=monochange) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<p>
  <a href="https://monochange.dev">Website</a> ·
  <a href="https://monochange.dev/book">Documentation</a> ·
  <a href="https://monochange.dev/install">Install</a> ·
  <a href="https://github.com/monochange/actions">GitHub Actions</a> ·
  <a href="https://monochange.dev/changelog">Changelog</a>
</p>

</div>

---

<!-- {=projectReadmeOverview} -->

`monochange` is a unified release-planning, manifest-linting, and CI automation toolkit for polyglot monorepos.

It discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions, normalizes internal dependency edges into one graph, turns explicit `.changeset/*.md` files into deterministic release plans, and drives changelogs, release pull requests, tags, registry publishing, semantic change classification, and conditional CI gating from a single `monochange.toml`.

<!-- {/projectReadmeOverview} -->

## Why `monochange`

<!-- {=projectWhyUse} -->

- coordinate versions, changelogs, and tags across multiple language ecosystems from one `monochange.toml`
- turn explicit `.changeset/*.md` files into deterministic, reviewable release plans and audience-specific release notes
- synchronize related packages with `[group.<id>]` and propagate dependent bumps through one normalized dependency graph
- verify manifests and changesets with `monochange check`, classify API and CLI surface diffs with `monochange change classify`, and gate expensive CI jobs with `monochange ci`
- ship with durable git-embedded release records, rolling release PRs or frozen release cuts, built-in OIDC trusted publishing, an offline agent skill (`monochange skill`), and a stdio MCP server (`monochange mcp`)

<!-- {/projectWhyUse} -->

## Install in 30 seconds

```bash
# Prebuilt native binary via npm (macOS, Linux, Windows)
npm install -g @monochange/cli

# Or from crates.io
cargo install monochange

# Or run directly with Nix
nix run github:ifiokjr/nixpkgs#monochange -- --help
```

## Quick start

```bash
# 1. Generate a starter monochange.toml from your workspace manifests
monochange init

# 2. Validate configuration, manifests, and changesets
monochange step validate
monochange check

# 3. Record explicit release intent
monochange create --package <id> --bump minor --reason "Add streaming export support"

# 4. Preview next versions, changelogs, and unified diffs without writing files
monochange next
monochange preview --diff
```

For automated GitHub release PRs and changeset policy workflows out of the box, run `monochange init --provider github`.

## Supported ecosystems

<!-- {=ecosystemsCapabilityMatrix} -->

| Ecosystem      | Package type      | Discovery sources                                                                                        | Version and dependency updates                                                             | Lockfile behavior                                                                                                                                                                                                             | Built-in registry publishing              |
| -------------- | ----------------- | -------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| Cargo          | `cargo`           | `Cargo.toml` workspaces and standalone crates                                                            | `Cargo.toml` package versions and internal dependency requirements                         | Direct `Cargo.lock` rewrite by default; configure `cargo generate-lockfile`, `cargo check`, or another command when you need package-manager resolution                                                                       | `crates.io`                               |
| npm-family     | `npm`             | npm workspaces, pnpm workspaces, Yarn workspaces, Bun workspaces, and standalone `package.json` packages | `package.json` versions and dependency ranges                                              | Direct `package-lock.json`, `pnpm-lock.yaml` (including pnpm 12 two-document lockfiles), `yarn.lock` (Classic and Berry), `bun.lock`, and `bun.lockb` updates by default; command overrides support package-manager refreshes | `npm`                                     |
| Dart / Flutter | `dart`, `flutter` | Dart and Flutter workspaces plus standalone `pubspec.yaml` packages                                      | `pubspec.yaml` versions and dependency ranges                                              | Direct `pubspec.lock` update by default; configure `dart pub get` or `flutter pub get` when you need full solver refreshes                                                                                                    | `pub.dev`                                 |
| Python         | `python`          | uv workspaces, Poetry projects, and standalone `pyproject.toml` packages                                 | PEP 621 `[project]` and Poetry `[tool.poetry]` package versions plus dependency specifiers | Infers `uv lock` for `uv.lock` and `poetry lock` for `poetry.lock`; unknown Python lockfiles are skipped                                                                                                                      | `pypi`                                    |
| Go             | `go`              | Standalone `go.mod` modules                                                                              | Internal `require` directives in `go.mod`; package versions stay in VCS tags               | Infers `go mod tidy` so the Go toolchain refreshes `go.mod` and `go.sum` checksum data                                                                                                                                        | Go module proxy via VCS tags              |
| GitHub Actions | `github_actions`  | Configured `[package.<id>]` declarations with `action.yml` (or `action.yaml`) in the package directory   | Releases are git tags; a sibling `package.json` `version` field is synced when present     | Not applicable                                                                                                                                                                                                                | Tag and GitHub release                    |
| Swift          | `swift`           | `Package.swift` manifests                                                                                | `Package.swift` carries no version field; releases are repository tags                     | Not applicable                                                                                                                                                                                                                | Tag and provider release                  |
| CocoaPods      | `cocoapods`       | `.podspec` and `.podspec.json` manifests                                                                 | `s.version` declarations in podspecs, including JSON podspecs                              | Not applicable                                                                                                                                                                                                                | `cocoapods_trunk`                         |
| Gradle         | `gradle`          | `gradle.properties` manifests declaring `VERSION_NAME`                                                   | `VERSION_NAME` (and configured extra keys) in `gradle.properties`                          | Not applicable                                                                                                                                                                                                                | `maven_central` (Sonatype Central Portal) |

<!-- {/ecosystemsCapabilityMatrix} -->

## Capabilities at a glance

<!-- {=projectCapabilityMatrix} -->

| Capability                                | Support                                                                                                                    |
| ----------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| Multi-ecosystem discovery & planning      | Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, GitHub Actions                               |
| Synchronized version groups & propagation | `[group.<id>]`, declarative `bump_propagation` (`inherit` / fixed floors), explicit version pinning, prerelease state      |
| Multi-stream release notes                | Developer and product streams; `monochange`, `keep_a_changelog`, JSON, and plain-text outputs via `monochange notes`       |
| Manifest & changeset linting              | `monochange check` with `--fix`, 10 presets (`changesets`, `cargo`, `npm`, `dart`), and scoped overrides                   |
| Semantic diff & change classification     | Rust, JS/TS (`oxc_parser`), Dart/Flutter, plus framework-neutral CLI surface snapshots (`monochange snapshot` / `api`)     |
| Internal dependency synchronization       | `monochange versions sync` (`default`, `exact`, `caret`, `compatible`) and automatic updates during release preparation    |
| Release workflows & durable records       | Rolling release PRs, frozen release cuts (`strategy = "cut"`), git-embedded `ReleaseRecord`, `tag-release`, `sync-release` |
| Hosted providers                          | GitHub, GitLab, Gitea, Forgejo (releases, release PRs/MRs, verified commits, hosted GitHub App backend)                    |
| Built-in registry publishing              | `crates.io`, `npm`, `pub.dev`, PyPI, Go module proxy tags, CocoaPods trunk, Maven Central (`mode = "external"` for others) |
| OIDC trusted publishing & preflight       | Built-in readiness checks, placeholder bootstrap, rate-limit batching, npm OIDC diagnostics, registry enrollment guidance  |
| Conditional CI gatekeeper                 | `monochange ci` (`decide`, `verify`, `check`, `analytics`, `history`, `auth`) with feature-aware Cargo graph + AI models   |
| AI agent integration                      | Embedded offline skill (`monochange skill`), repo-local `monochange subagents`, and 12-tool stdio MCP server               |
| Product feedback & connected agents       | Web widget/client/iframe (`@monochange/feedback`), React Native, Flutter, and `@monochange/feedback-worker`                |

<!-- {/projectCapabilityMatrix} -->

## Command reference

<!-- {=projectCommandAutomationMatrix} -->

Built-in commands such as `discover`, `check`, `create`, `next`, `preview`, `prepare`, `notes`, `affected`, `ci`, `publish`, `skill`, and `mcp` work without `[cli.*]` definitions. Every built-in step is also exposed as `monochange step <name>`. Optional `[cli.<name>]` tables run as `monochange run <name>`.

| Goal                                  | Command                                                                                 | Use it when                                                                                                |
| ------------------------------------- | --------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| Validate config and changesets        | `monochange step validate`                                                              | You edited `monochange.toml`, `.monochange/overrides.toml`, or `.changeset/*.md`                           |
| Lint manifests and changesets         | `monochange check`                                                                      | You want validation plus ecosystem manifest and changeset lint rules (`--fix` applies safe autofixes)      |
| Format configuration                  | `monochange format`                                                                     | You want canonical section, package, group, and workflow ordering in `monochange.toml`                     |
| Inspect package ids and groups        | `monochange discover --format json`                                                     | You need the normalized workspace model and dependency graph                                               |
| Sync internal dependency ranges       | `monochange versions sync --dry-run`                                                    | You want internal dependency references aligned to canonical workspace versions                            |
| Classify API and CLI diffs            | `monochange change classify --detection-level semantic --format json`                   | You want evidence-backed bump proposals comparing the PR against both base and latest release              |
| Create release intent                 | `monochange create --package <id> --bump <severity> --reason "..."`                     | You need a new `.changeset/*.md` file (or pass `-i` for the interactive wizard)                            |
| Audit pending changeset provenance    | `monochange step diagnose-changesets --format json`                                     | You need git provenance, PR/MR links, or linked issues for pending changesets                              |
| Check next versions (read-only)       | `monochange next`                                                                       | You want planned package and group versions from pending changesets without writing files                  |
| Preview release plan and file diffs   | `monochange preview --diff`                                                             | You want full changelog and manifest diffs without mutating the workspace                                  |
| Render one release-note output        | `monochange notes --output <id> [--target <id>]`                                        | You want one configured audience output (Markdown, JSON, or text) without preparing a release              |
| Evaluate PR changeset coverage        | `monochange affected --verify --from origin/main --format json`                         | CI should verify changed packages have matching changesets                                                 |
| Gate conditional CI jobs              | `monochange ci decide --format github-outputs --on-error run-all`                       | CI should skip unaffected jobs safely based on the dependency graph (and optional decision model)          |
| Create a durable release commit       | `monochange step commit-release`                                                        | You want a release commit carrying a durable `ReleaseRecord`                                               |
| Open or update a release request      | `monochange step open-release-request`                                                  | You want a rolling release PR/MR or frozen release cut updated from current release state                  |
| Inspect a past release record         | `monochange step release-record --from <ref>`                                           | You need the durable release declaration from a commit or tag                                              |
| Create post-merge release tags        | `monochange step tag-release --from HEAD`                                               | A release commit landed on the release branch and needs its declared git tags                              |
| Sync published cut bookkeeping        | `monochange step open-sync-request --from HEAD`                                         | A frozen release cut published and needs its release record and changelog synced back to the base branch   |
| Check package publish readiness       | `monochange publish readiness --from HEAD --output .monochange/local/readiness.json`    | You want non-mutating registry and OIDC preflight checks before publishing                                 |
| Bootstrap missing registry packages   | `monochange publish placeholder`                                                        | First-time packages need a `0.0.0` placeholder published before trusted-publishing enrollment              |
| Plan rate-limited publish batches     | `monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json` | You want dependency-ordered publish batches sized for registry rate limits                                 |
| Publish packages to registries        | `monochange publish packages --output .monochange/local/publish-result.json`            | You want built-in publishing to `crates.io`, `npm`, `pub.dev`, PyPI, Go proxy, CocoaPods, or Maven Central |
| Publish hosted/provider releases      | `monochange step publish-release`                                                       | You want GitHub, GitLab, Gitea, or Forgejo releases created from prepared release state                    |
| Repair a recent release               | `monochange step retarget-release --from <tag> --target <commit>`                       | You need to move a recently created release tag set to a follow-up commit                                  |
| Read offline agent skill or start MCP | `monochange skill` / `monochange mcp`                                                   | An AI agent needs full bundled documentation or structured JSON tools over stdio                           |

<!-- {/projectCommandAutomationMatrix} -->

## Built for AI coding agents

Every `monochange` binary ships with its full documentation skill embedded offline, a repo-local subagent generator, and a 12-tool stdio MCP server:

```bash
# Read the bundled skill offline (no network or external package required)
monochange skill
monochange skill read configuration
monochange skill read mcp

# Install the skill into an agent runtime's skills directory
monochange skill install --dir ./.claude/skills/monochange

# Generate repo-local subagents (claude, codex, cursor, pi, vscode, copilot)
monochange subagents claude codex

# Start the stdio MCP server (11 read-only/dry-run tools + monochange_change)
monochange mcp
```

See the [Subagents and MCP guide](https://monochange.dev/book/guide/09-assistant-setup) for MCP client setup, safety boundaries, and best practices.

## Hosted GitHub App, reusable Actions, and feedback SDKs

- **Free GitHub App ([monochange.dev](https://monochange.dev))**: creates GitHub-verified release commits via OIDC so release PRs trigger CI checks with zero personal access tokens, and dispatches cross-repo workflows with `monochange gh workflow run`. See [GitHub App](https://monochange.dev/book/guide/github-app).
- **Reusable GitHub Actions ([`monochange/actions`](https://github.com/monochange/actions))**: drop-in actions for `changeset-policy`, `change-classification`, `check`, `ci`, `hosted-release`, `merge`, `post-merge-release`, `sync-release`, and publishing.
- **Product feedback SDKs**: embed accessible feedback widgets and native mobile sheets (`@monochange/feedback`, `@monochange/feedback-react-native`, `monochange_feedback` for Flutter, hosted iframe) connected to maintainer-approved agent workflows via `@monochange/feedback-worker`. See [Feedback widget](https://monochange.dev/book/guide/feedback-widget).

## Workspace crates

<!-- {=projectCrateCatalog} -->

| Crate                       | Badges                                                                                                                                                                                                                                                                                               | Description                                                                                                  |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `monochange`                | [![Crates.io](https://img.shields.io/badge/crates.io-monochange-orange?logo=rust)](https://crates.io/crates/monochange) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange-1f425f?logo=docs.rs)](https://docs.rs/monochange/)                                                               | End-user CLI, workflow runner, CI gatekeeper, embedded agent skill, and stdio MCP server.                    |
| `monochange_core`           | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__core-orange?logo=rust)](https://crates.io/crates/monochange_core) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__core-1f425f?logo=docs.rs)](https://docs.rs/monochange_core/)                                         | Shared domain model for packages, dependency edges, groups, change signals, release plans, and lint traits.  |
| `monochange_config`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__config-orange?logo=rust)](https://crates.io/crates/monochange_config) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__config-1f425f?logo=docs.rs)](https://docs.rs/monochange_config/)                                 | Loads and formats `monochange.toml`, merges `.monochange/overrides.toml`, and parses `.changeset/*.md`.      |
| `monochange_graph`          | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__graph-orange?logo=rust)](https://crates.io/crates/monochange_graph) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__graph-1f425f?logo=docs.rs)](https://docs.rs/monochange_graph/)                                     | Propagates release impact through dependency edges and synchronized version groups.                          |
| `monochange_changelog`      | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__changelog-orange?logo=rust)](https://crates.io/crates/monochange_changelog) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__changelog-1f425f?logo=docs.rs)](https://docs.rs/monochange_changelog/)                     | Structured release-note and multi-stream changelog rendering (`monochange`, `keep_a_changelog`, JSON, text). |
| `monochange_semver`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__semver-orange?logo=rust)](https://crates.io/crates/monochange_semver) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__semver-1f425f?logo=docs.rs)](https://docs.rs/monochange_semver/)                                 | Merges requested bumps with compatibility-provider semver evidence.                                          |
| `monochange_analysis`       | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__analysis-orange?logo=rust)](https://crates.io/crates/monochange_analysis) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__analysis-1f425f?logo=docs.rs)](https://docs.rs/monochange_analysis/)                         | Semantic diff analysis across Cargo, npm/TypeScript, and Dart/Flutter packages.                              |
| `monochange_classification` | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__classification-orange?logo=rust)](https://crates.io/crates/monochange_classification) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__classification-1f425f?logo=docs.rs)](https://docs.rs/monochange_classification/) | Evidence-backed PR and latest-release change classification with API and CLI surface diffing.                |
| `monochange_lint`           | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__lint-orange?logo=rust)](https://crates.io/crates/monochange_lint) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__lint-1f425f?logo=docs.rs)](https://docs.rs/monochange_lint/)                                         | Ecosystem-agnostic manifest lint engine, preset registry, and `monochange check` runner.                     |
| `monochange_linting`        | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__linting-orange?logo=rust)](https://crates.io/crates/monochange_linting) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__linting-1f425f?logo=docs.rs)](https://docs.rs/monochange_linting/)                             | Lint rule authoring macros (`declare_lint_rule!`) and shared suite helpers.                                  |
| `monochange_publish`        | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__publish-orange?logo=rust)](https://crates.io/crates/monochange_publish) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__publish-1f425f?logo=docs.rs)](https://docs.rs/monochange_publish/)                             | Registry publishing workflows, placeholder bootstrapping, rate-limit batching, and OIDC readiness checks.    |
| `monochange_hosting`        | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__hosting-orange?logo=rust)](https://crates.io/crates/monochange_hosting) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__hosting-1f425f?logo=docs.rs)](https://docs.rs/monochange_hosting/)                             | Shared release-request abstractions for GitHub, GitLab, Gitea, and Forgejo providers.                        |
| `monochange_github`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__github-orange?logo=rust)](https://crates.io/crates/monochange_github) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__github-1f425f?logo=docs.rs)](https://docs.rs/monochange_github/)                                 | Converts release manifests into GitHub releases, pull requests, and issue comments.                          |
| `monochange_gitlab`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__gitlab-orange?logo=rust)](https://crates.io/crates/monochange_gitlab) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__gitlab-1f425f?logo=docs.rs)](https://docs.rs/monochange_gitlab/)                                 | Converts release manifests into GitLab releases and merge-request automation.                                |
| `monochange_gitea`          | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__gitea-orange?logo=rust)](https://crates.io/crates/monochange_gitea) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__gitea-1f425f?logo=docs.rs)](https://docs.rs/monochange_gitea/)                                     | Converts release manifests into Gitea releases and pull-request automation.                                  |
| `monochange_forgejo`        | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__forgejo-orange?logo=rust)](https://crates.io/crates/monochange_forgejo) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__forgejo-1f425f?logo=docs.rs)](https://docs.rs/monochange_forgejo/)                             | Converts release manifests into Forgejo release and pull-request automation.                                 |
| `monochange_cargo`          | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__cargo-orange?logo=rust)](https://crates.io/crates/monochange_cargo) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__cargo-1f425f?logo=docs.rs)](https://docs.rs/monochange_cargo/)                                     | Cargo workspace discovery, `Cargo.lock` updates, manifest lints, and Rust semver evidence.                   |
| `monochange_ecmascript`     | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__ecmascript-orange?logo=rust)](https://crates.io/crates/monochange_ecmascript) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__ecmascript-1f425f?logo=docs.rs)](https://docs.rs/monochange_ecmascript/)                 | Shared `oxc_parser`-based JavaScript and TypeScript export snapshot and diff helpers.                        |
| `monochange_npm`            | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__npm-orange?logo=rust)](https://crates.io/crates/monochange_npm) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__npm-1f425f?logo=docs.rs)](https://docs.rs/monochange_npm/)                                             | npm, pnpm, Yarn, and Bun workspace discovery, lockfile updates, and manifest lints.                          |
| `monochange_dart`           | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__dart-orange?logo=rust)](https://crates.io/crates/monochange_dart) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__dart-1f425f?logo=docs.rs)](https://docs.rs/monochange_dart/)                                         | Dart and Flutter workspace discovery, `pubspec.lock` updates, and manifest lints.                            |
| `monochange_python`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__python-orange?logo=rust)](https://crates.io/crates/monochange_python) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__python-1f425f?logo=docs.rs)](https://docs.rs/monochange_python/)                                 | Python uv workspace, Poetry, and PEP 621 `pyproject.toml` discovery and version updates.                     |
| `monochange_go`             | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__go-orange?logo=rust)](https://crates.io/crates/monochange_go) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__go-1f425f?logo=docs.rs)](https://docs.rs/monochange_go/)                                                 | Go module discovery, `go.mod` dependency rewrites, and tag-based release metadata.                           |
| `monochange_swift`          | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__swift-orange?logo=rust)](https://crates.io/crates/monochange_swift) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__swift-1f425f?logo=docs.rs)](https://docs.rs/monochange_swift/)                                     | SwiftPM `Package.swift` discovery and tag-based release planning.                                            |
| `monochange_cocoapods`      | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__cocoapods-orange?logo=rust)](https://crates.io/crates/monochange_cocoapods) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__cocoapods-1f425f?logo=docs.rs)](https://docs.rs/monochange_cocoapods/)                     | CocoaPods `.podspec` / `.podspec.json` discovery and version updates.                                        |
| `monochange_gradle`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__gradle-orange?logo=rust)](https://crates.io/crates/monochange_gradle) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__gradle-1f425f?logo=docs.rs)](https://docs.rs/monochange_gradle/)                                 | Gradle `gradle.properties` discovery and Maven Central release support.                                      |
| `monochange_deno`           | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__deno-orange?logo=rust)](https://crates.io/crates/monochange_deno) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__deno-1f425f?logo=docs.rs)](https://docs.rs/monochange_deno/)                                         | Deno `deno.json` / `deno.jsonc` discovery (deprecated).                                                      |
| `monochange_schema`         | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__schema-orange?logo=rust)](https://crates.io/crates/monochange_schema) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__schema-1f425f?logo=docs.rs)](https://docs.rs/monochange_schema/)                                 | Versioned JSON wire contracts and JSON Schema generation for config and release records.                     |
| `monochange_snapshot`       | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__snapshot-orange?logo=rust)](https://crates.io/crates/monochange_snapshot) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__snapshot-1f425f?logo=docs.rs)](https://docs.rs/monochange_snapshot/)                         | Framework-neutral CLI command-surface snapshots (`clap` extractor + foreign emitters) and semantic diffing.  |
| `monochange_telemetry`      | [![Crates.io](https://img.shields.io/badge/crates.io-monochange__telemetry-orange?logo=rust)](https://crates.io/crates/monochange_telemetry) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange__telemetry-1f425f?logo=docs.rs)](https://docs.rs/monochange_telemetry/)                     | Local-only OpenTelemetry-style JSONL telemetry sink with strict privacy boundaries.                          |

<!-- {/projectCrateCatalog} -->

## Contributing and development

<!-- {=repoDevEnvironmentSetupCode} -->

```bash
# Enter the pinned Nix/devenv shell (Rust, Node, pnpm, mdt, mdbook, dprint)
devenv shell

# Install workspace dependencies and verify the repository
install:all
monochange step validate
monochange check
monochange preview --diff
```

<!-- {/repoDevEnvironmentSetupCode} -->

See [CONTRIBUTING.md](./CONTRIBUTING.md) and [ARCHITECTURE.md](./ARCHITECTURE.md) for workspace conventions, tests, and architecture boundaries.

## License

Released into the public domain under the [Unlicense](./license).
