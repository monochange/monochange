<!-- {@projectReadmeOverview} -->

`monochange` is a unified release-planning, manifest-linting, and CI automation toolkit for polyglot monorepos.

It discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions, normalizes internal dependency edges into one graph, turns explicit `.changeset/*.md` files into deterministic release plans, and drives changelogs, release pull requests, tags, registry publishing, semantic change classification, and conditional CI gating from a single `monochange.toml`.

<!-- {/projectReadmeOverview} -->

<!-- {@projectWhyUse} -->

- coordinate versions, changelogs, and tags across multiple language ecosystems from one `monochange.toml`
- turn explicit `.changeset/*.md` files into deterministic, reviewable release plans and audience-specific release notes
- synchronize related packages with `[group.<id>]` and propagate dependent bumps through one normalized dependency graph
- verify manifests and changesets with `monochange check`, classify API and CLI surface diffs with `monochange change classify`, and gate expensive CI jobs with `monochange ci`
- ship with durable git-embedded release records, rolling release PRs or frozen release cuts, built-in OIDC trusted publishing, an offline agent skill (`monochange skill`), and a stdio MCP server (`monochange mcp`)

<!-- {/projectWhyUse} -->

<!-- {@projectCrateCatalog} -->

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

<!-- {@ecosystemsCapabilityMatrix} -->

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

<!-- {@projectMilestoneCapabilities} -->

- discover and plan releases across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions
- normalize internal dependency edges into one graph and synchronize shared package groups with `[group.<id>]`
- enforce workspace manifest and changeset quality rules with `monochange check` and `--fix`
- classify pull-request and latest-release API/CLI diffs with `monochange change classify` and validate changeset evidence with `monochange changeset validate`
- render audience-specific multi-stream changelogs and release notes in Markdown (`monochange`, `keep_a_changelog`), JSON, and plain text, or preview one artifact with `monochange notes`
- run rolling release PRs or frozen release cuts (`strategy = "cut"`) with prerelease states, branch-level `.monochange/overrides.toml`, and git-embedded `ReleaseRecord` bookkeeping
- gate expensive CI jobs deterministically (and optionally with an AI decision model) via `monochange ci`
- publish packages with non-mutating readiness checks, placeholder bootstrapping, rate-limit batching, and OIDC trusted publishing
- automate verified release commits and cross-repo dispatches through the free monochange GitHub App and `monochange/actions`
- integrate AI coding agents offline through the embedded skill (`monochange skill`), generated repo-local subagents (`monochange subagents`), and the stdio MCP server (`monochange mcp`)

<!-- {/projectMilestoneCapabilities} -->

<!-- {@projectCliAfterLongHelp} -->

### Quick Start

1. Generate a starter `monochange.toml` for your workspace:

```bash
monochange init
```

Run `monochange format` after editing `monochange.toml` to keep sections, packages, groups, and CLI workflows in canonical order.

2. Validate configuration, manifests, and changesets:

```bash
monochange step validate
monochange check
```

3. Discover package ids, dependency edges, and groups:

```bash
monochange discover --format json
```

4. Author a changeset and preview the release plan without mutating files:

```bash
monochange create --package <id> --bump patch --reason "describe the change"
monochange next
monochange preview --diff
```

5. Run built-in steps directly with `monochange step <name>`, or run repository-defined `[cli.<name>]` workflows with `monochange run <name>`.

### Offline Agent Skill & MCP

The full `monochange` reference skill is embedded inside this binary — no external skill install or network access is required:

```bash
monochange skill                        # read the main skill entrypoint and topic list
monochange skill read <topic>           # read any bundled topic (e.g. commands, configuration, mcp, ci-gatekeeper)
monochange skill install --dir <path>   # install the full skill bundle into an agent skills directory
monochange mcp                          # start the stdio MCP server (12 structured tools)
monochange subagents claude codex       # generate repo-local subagent definitions
```

Run `monochange help <command>` or `monochange help step <name>` for command-specific flags and examples.

<!-- {/projectCliAfterLongHelp} -->

<!-- {@projectCommandAutomationMatrix} -->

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

<!-- {@projectCapabilityMatrix} -->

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

<!-- {@projectTagReleaseJsonTagsMap} -->
{% raw %}
When a post-merge workflow needs to trigger follow-up release work, prefer `monochange step tag-release --from HEAD --format json` and read the release tag by package or group id from the top-level `tags` object:

```json
{
	"tags": {
		"main": "v1.2.3",
		"sdk": "sdk/v1.2.3"
	}
}
```

`name/version` examples such as `sdk/v1.2.3` correspond to a tag template like `{{ name }}/v{{ version }}`.

The `tags` object is intentionally flat because package ids and group ids share the same monochange namespace. A workspace cannot have both a package and a group with the same id, so workflows do not need separate `tags.packages` and `tags.groups` branches or prefixed lookup keys. This makes automation stable and explicit: use `.tags.<id>` for the package or group whose release should drive the next step.

A package or group might not be released in a particular release commit. Handle that by checking whether `tags` has an entry for the id you care about. If there is no tag attached to that id, you can assume that release did not include that package or group and skip that follow-up workflow.

For example, a repository with `[group.main]` can trigger a downstream GitHub release workflow from the main group tag with:

```bash
monochange step tag-release --from HEAD --format json >/tmp/tag-report.json
tag="$(jq -r '.tags.main // empty' /tmp/tag-report.json)"

if [ -z "$tag" ]; then
  echo "No main group tag found in tag-report.json, skipping release trigger"
  exit 0
fi

gh workflow run release.yml --ref "$tag" -f tag="$tag"
```

Avoid indexing `tagResults[0]` for workflow control. `tagResults` remains the audit log of tag operations, while `tags` is the stable id-addressable map for automation.
{% endraw %}
<!-- {/projectTagReleaseJsonTagsMap} -->

<!-- {@githubActionsCatalog} -->

Reusable GitHub Actions are published in [`monochange/actions`](https://github.com/monochange/actions). Invoke any variant from the root action with `name: <variant>` (for example `uses: monochange/actions@v0` with `with: { name: changeset-policy }`) or directly via its subpath (`uses: monochange/actions/changeset-policy@v0`); pin to a full commit SHA in production workflows.

| Action variant                        | Purpose                                                                                                    |
| ------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `setup-monochange`                    | Resolve and cache the pinned `monochange` CLI binary for subsequent workflow steps                         |
| `check`                               | Run `monochange check` workspace validation and manifest/changeset lints                                   |
| `changeset-policy`                    | Enforce pull-request changeset coverage via `monochange step affected-packages`                            |
| `change-classification`               | Classify PR vs. base and latest-release diffs and post evidence-backed severity guidance                   |
| `ci`                                  | Run `monochange ci` (`decide`, `verify`, or `check`) conditional gatekeeper and emit `decisions`/`run-all` |
| `release-preview`                     | Preview `monochange step prepare-release --dry-run` plans and diffs on pull requests                       |
| `open-release-request` / `release-pr` | Prepare a release and open or refresh a release pull request                                               |
| `hosted-release`                      | Create a verified release commit and PR via `monochange.dev` and the monochange GitHub App (OIDC)          |
| `merge`                               | Fast-forward-only (or `cherry-pick`) merge for release pull requests without merge commits                 |
| `post-merge-release`                  | Tag and publish after a release PR merges, with optional frozen-cut sync and next-cut chaining             |
| `release-record`                      | Inspect and expose the durable `ReleaseRecord` at a ref                                                    |
| `tag-release`                         | Create or report release tags from a merged release record                                                 |
| `publish-draft-releases`              | Publish draft GitHub releases for a release record with retries                                            |
| `publish-readiness`                   | Run non-mutating registry and OIDC readiness checks from a release record                                  |
| `publish-plan`                        | Plan dependency-ordered registry publish batches against rate limits                                       |
| `publish-packages`                    | Publish packages to configured registries from readiness and release state                                 |
| `sync-release`                        | Replay published frozen-cut release bookkeeping onto the base branch via a coalesced sync PR               |
| `fail-when`                           | Conditionally fail a workflow step with a clear message when an earlier gate requires it                   |

<!-- {/githubActionsCatalog} -->

<!-- {@mcpIntegrationBestPractices} -->

### Best practices for MCP integration

`monochange mcp` exposes a JSON-first stdio Model Context Protocol server designed around an explicit **inspect → classify → author → verify → preview** safety boundary:

- **11 of the 12 tools are strictly read-only or dry-run.** Only `monochange_change` writes to disk (creating a `.changeset/*.md` file). None of the MCP tools commit, push, create tags, open pull requests, or publish to registries.
- **Prefer the CLI when shell access is available, and use MCP for structured tool-calling harnesses.** Both surfaces share the same Rust engine. Generated repo-local subagents (`monochange subagents`) treat the CLI as primary and MCP as an optional structured fallback.
- **Watch the CLI snapshot boundary in `monochange_classify_changes`.** For safety inside unattended MCP servers, `monochange_classify_changes` runs with `skip_cli_snapshots = true` so it never executes arbitrary external snapshot commands configured under `[package.<id>].cli`. When a repository declares CLI snapshot emitters, run `monochange change classify --detection-level semantic --format json --dependency-propagation public` (or `monochange api diff`) via the CLI to include CLI-surface findings.
- **Follow the deterministic agent loop:**
  1. Read `monochange.toml` (and `.monochange/overrides.toml` if present), then call `monochange_validate` and `monochange_discover` to learn exact package ids, group ownership, and configured changelog streams/types.
  2. Call `monochange_classify_changes` with `detection_level: "semantic"` and `dependency_propagation: "public"` to separate the PR's incremental impact (`proposedChangesetBump`) from the cumulative `releaseFloor` since the latest release. Trace every proposed bump back to finding ids and inspect partial/advisory evidence before accepting it.
  3. Call `monochange_change` to author one audience-specific `.changeset/*.md` file per stream (targeting leaf package ids rather than group ids unless the change is truly group-owned; pass `caused_by` when documenting dependency-only follow-up).
  4. Call `monochange_validate_changeset` and `monochange_validate` to confirm target ids, stream consistency, and diff alignment.
  5. Call `monochange_release_preview` or `monochange_release_manifest` to verify resulting versions, rendered release notes, and changed files before handing off to human review or CI.
- **Keep MCP tool queries scoped.** Pass an explicit `path` when operating in multi-root or worktree setups, use `monochange_lint_catalog` / `monochange_lint_explain` instead of guessing lint rule options, and use `monochange_diagnostics` when auditing pending changesets and their linked commits/PRs/issues.
- **Use the offline embedded skill when external skill files are not mounted.** Any agent with access to the CLI can run `monochange skill` and `monochange skill read <topic>` (for example `monochange skill read mcp`, `monochange skill read configuration`, or `monochange skill read ci-gatekeeper`) to load the complete skill bundle directly from the binary with zero network access.

<!-- {/mcpIntegrationBestPractices} -->

<!-- {@ciGatekeeperOverview} -->

`monochange ci` is a conditional CI gatekeeper that decides which jobs actually need to run on a pull request or branch push, cutting wasted runner minutes while preserving safety.

It combines:

1. **Deterministic workspace dependency graph analysis (`G`)** — maps changed files to owning packages, expands transitive dependencies (with feature-aware Cargo resolution for facade crates), applies per-job `paths` globs and `[ci.ignore].paths`, and fails safe on unowned files.
2. **Optional AI decision model (`M`)** — supports `off` (pure graph), OpenCode Go (`opencode-go`, `opencode-go-decision` System One calibrated probabilities), OpenRouter (`openrouter`), Cloudflare (`cloudflare`), `jev`, and any HTTPS `openai-compatible` endpoint.
3. **Per-job defaults and rigor levels** — every job chooses `default = "run"` (fail open when the gate errors) or `default = "skip"` (expensive jobs like iOS/E2E that stay skipped on gate failure), plus `rigor = "lenient" | "balanced" | "strict" | "pedantic"` (floored at `strict` on `main`/`master` and raisable via `ci:rigor:<level>` PR labels).
4. **Closed-loop verification and memory (`.monochange/ci-memory.json`)** — `monochange ci verify` compares post-run outcomes against recorded `would_run` predictions, learns deterministic rules from false negatives, and feeds `monochange ci analytics` and `monochange ci history`.
5. **Workflow validation (`monochange ci check`)** — statically verifies `[ci]` config globs, root packages, and GitHub Actions job `if:` expressions so a broken gate can never silently skip required checks.

<!-- {/ciGatekeeperOverview} -->

<!-- {@repoDevEnvironmentSetupCode} -->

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

<!-- {@repoCommonDevelopmentCommands} -->

```bash
monochange --help
docs:check      # verify mdt shared-doc synchronization
docs:update     # synchronize shared docs via mdt update
schema:check    # verify committed JSON schemas are current
schema:update   # regenerate schema assets from source
monochange step validate
monochange check
lint:all
test:all
coverage:all
coverage:patch
build:all
build:book
```

<!-- {/repoCommonDevelopmentCommands} -->

<!-- {@contributingCoreCommands} -->

```bash
monochange --help
docs:check
docs:update
monochange step validate
monochange check
monochange create --package monochange --bump patch --reason "describe the change"
lint:all
test:all
coverage:all
coverage:patch
build:all
build:book
```

<!-- {/contributingCoreCommands} -->

<!-- {@projectSetupConfig} -->
{% raw %}
```toml
[defaults]
parent_bump = "patch"
warn_on_group_mismatch = true
package_type = "cargo"

[defaults.changelog]
path = "{{ path }}/changelog.md"
format = "keep_a_changelog"

[changelog]
templates = [
	"#### {{ summary }}\n\n{{ details }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ details }}",
	"- {{ summary }}",
]

[package.sdk-core]
path = "crates/sdk_core"

[package.sdk-core.changelog.types]
security = { bump = "patch", section = "security" }

[package.web-sdk]
path = "packages/web-sdk"
type = "npm"

[package.mobile-sdk]
path = "packages/mobile-sdk"
type = "dart"

[group.sdk]
packages = ["sdk-core", "web-sdk", "mobile-sdk"]
tag = true
release = true
version_format = "primary"

[group.sdk.changelog]
path = "docs/sdk-changelog.md"
format = "monochange"

[source]
provider = "github"
owner = "acme"
repo = "sdk"

[source.releases]
source = "monochange"

[source.pull_requests]
branch_prefix = "monochange/release"
base = "main"
title = "chore(release): prepare release"
labels = ["release", "automated"]
auto_merge = false

[changesets.affected]
enabled = true
required = true
skip_labels = ["no-changeset-required"]
comment_on_failure = true
changed_paths = ["crates/**", "packages/**"]
ignored_paths = ["docs/**", "README.md", "CONTRIBUTING.md", "LICENSE"]

[lints]
use = ["changesets/recommended", "cargo/recommended", "npm/recommended", "dart/recommended"]

[cli.release]
help_text = "Prepare a release from discovered change files"

[[cli.release.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.release.steps]]
name = "prepare release"
type = "PrepareRelease"
inputs = ["format"]

[cli.release-pr]
help_text = "Prepare a release and open or update a provider release request"

[[cli.release-pr.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.release-pr.steps]]
name = "prepare release"
type = "PrepareRelease"
inputs = ["format"]

[[cli.release-pr.steps]]
name = "open release request"
type = "OpenReleaseRequest"
inputs = ["format"]
```
{% endraw %}
<!-- {/projectSetupConfig} -->

<!-- {@projectSetupConfigNote} -->

This configuration combines multi-ecosystem packages, a synchronized version group, manifest and changeset linting, GitHub source automation, and optional custom `[cli.*]` workflows.

`[source.pull_requests]` applies to the whole repository rather than an independent pull request per package or group; `pull_requests` under `[package.<id>]` or `[group.<id>]` is rejected. Opt-in `[cohort.<id>]` tables partition release owners for inspection (`monochange cohorts list [--format json]`), CI selection (`monochange cohorts affected --since <ref>`), cohort-scoped release planning (`--cohort <id>` or `--cohort all --dry-run`), and one rolling release pull request or frozen release cut per cohort.

<!-- {/projectSetupConfigNote} -->

<!-- {@projectDiscoverCommand} -->

```bash
monochange discover
```

<!-- {/projectDiscoverCommand} -->

<!-- {@projectDryRunCommand} -->

```bash
monochange preview
```

<!-- {/projectDryRunCommand} -->

<!-- {@projectPlanCommand} -->

```bash
monochange preview
```

<!-- {/projectPlanCommand} -->

<!-- {@projectReleaseCommand} -->

```bash
monochange prepare
```

<!-- {/projectReleaseCommand} -->

<!-- {@projectDiscoveryOutputIncludes} -->

- normalized package records
- dependency edges
- release groups derived from configured groups
- warnings

<!-- {/projectDiscoveryOutputIncludes} -->

<!-- {@projectReleaseOutputIncludes} -->

- per-package bump decisions
- synchronized group outcomes
- compatibility evidence
- warnings and unresolved items
- optional `fileDiffs` previews when you request `--diff`

<!-- {/projectReleaseOutputIncludes} -->

<!-- {@projectCoreWorkflow} -->

Generate a starter configuration from the packages `monochange` detects:

```bash
monochange init
```

`monochange init` writes a minimal, annotated `monochange.toml`. Built-in commands such as `monochange create`, `monochange check`, `monochange next`, `monochange preview`, `monochange prepare`, and every `monochange step <name>` work immediately with no `[cli.*]` definitions required. Add `[cli.<name>]` tables (or run `monochange command` interactively) whenever you want repository-specific composite workflows. Pass `init --force` to regenerate the starter configuration from scratch.

For automated CI setup, include `--provider`:

```bash
monochange init --provider github
```

This configures `[source]` from your `origin` remote and creates GitHub Actions workflows for changeset policy and release automation.

Validate the workspace and run manifest/changeset lints:

```bash
monochange step validate
monochange check
```

Discover the package ids and groups used in commands and changesets:

```bash
monochange discover --format json
```

Create a change file for a package id:

```bash
monochange create --package <id> --bump patch --reason "describe the change"
```

Most changes should target a leaf package id; use a group id only when the change is intentionally owned by the entire group.

When a dependent package only changes because an upstream dependency or group moved first, record `caused_by` explicitly in the `.changeset/*.md` frontmatter (or via the `monochange_change` MCP tool):

```markdown
---
dependent-id:
  bump: none
  caused_by: [upstream-id]
---

# Follow up on upstream release
```

Check planned versions and preview unified diffs safely without mutating the workspace:

```bash
monochange next
monochange preview --diff
```

Durable workspace files (package manifests, lockfiles, changelogs, `.changeset/` files, and `.monochange/releases/*/release.json` unless `--release-json` is passed) are left untouched during preview, though single-cohort dry runs may write gitignored `.monochange/local/` caches (`--cohort all --dry-run` writes nothing at all). Nothing is published during preview. When you are ready to update manifests, lockfiles, and changelogs and consume applied changesets locally, run `monochange prepare` (or `monochange run <workflow>` when your repository defines a custom release workflow).

<!-- {/projectCoreWorkflow} -->

<!-- {@projectSchemaAssetIndex} -->

{{ schemaIndex }}

<!-- {/projectSchemaAssetIndex} -->
