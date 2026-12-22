# @monochange/cli

> One release-planning, linting, and CI automation engine for polyglot monorepos.

<!-- {=crateReadmeBadgeRow:"monochange"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange-orange?logo=rust)](https://crates.io/crates/monochange) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange-1f425f?logo=docs.rs)](https://docs.rs/monochange/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange)](https://codecov.io/gh/monochange/monochange?flag=monochange) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<!-- {=projectReadmeOverview} -->

`monochange` is a unified release-planning, manifest-linting, and CI automation toolkit for polyglot monorepos.

It discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions, normalizes internal dependency edges into one graph, turns explicit `.changeset/*.md` files into deterministic release plans, and drives changelogs, release pull requests, tags, registry publishing, semantic change classification, and conditional CI gating from a single `monochange.toml`.

<!-- {/projectReadmeOverview} -->

## Install

```bash
npm install -g @monochange/cli
monochange --help
```

Or run without a global install:

```bash
npx -y @monochange/cli --help
```

Prebuilt native binaries are distributed for macOS (`arm64`, `x64`), Linux (`x64`/`arm64`, glibc and musl), and Windows (`x64`, `arm64`).

## Quick start

<!-- {=projectCoreWorkflow} -->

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

## Why `monochange`

<!-- {=projectWhyUse} -->

- coordinate versions, changelogs, and tags across multiple language ecosystems from one `monochange.toml`
- turn explicit `.changeset/*.md` files into deterministic, reviewable release plans and audience-specific release notes
- synchronize related packages with `[group.<id>]` and propagate dependent bumps through one normalized dependency graph
- verify manifests and changesets with `monochange check`, classify API and CLI surface diffs with `monochange change classify`, and gate expensive CI jobs with `monochange ci`
- ship with durable git-embedded release records, rolling release PRs or frozen release cuts, built-in OIDC trusted publishing, an offline agent skill (`monochange skill`), and a stdio MCP server (`monochange mcp`)

<!-- {/projectWhyUse} -->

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

## Offline agent skill and MCP server

The complete `monochange` agent skill ships inside the binary — no external skill install or network access is needed:

```bash
monochange skill                        # list every bundled skill topic
monochange skill read configuration     # print raw Markdown for a topic
monochange skill read mcp               # MCP tools, safety boundaries, and best practices
monochange skill install --dir ./.claude/skills/monochange
monochange subagents claude codex       # generate repo-local subagents
monochange mcp                          # start the stdio MCP server (12 tools)
```

## Documentation

- [Start here](https://monochange.dev/book/guide/00-start-here) — shortest path from install to your first dry-run preview
- [Configuration reference](https://monochange.dev/book/guide/04-configuration) — packages, groups, changelogs, streams, versioned files, and `[cli.*]` workflows
- [Ecosystems](https://monochange.dev/book/guide/ecosystems) — Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions
- [Frozen release cuts](https://monochange.dev/book/guide/16-frozen-release-cuts) — non-blocking release cuts for high-velocity teams
- [Conditional CI gatekeeper](https://monochange.dev/book/guide/17-ci-gatekeeper) — skip unaffected CI jobs safely with `monochange ci`
- [Trusted publishing](https://monochange.dev/book/guide/07-trusted-publishing) — OIDC setup for npm, crates.io, pub.dev, and PyPI
- [Subagents and MCP](https://monochange.dev/book/guide/09-assistant-setup) — AI agent tooling and MCP best practices
- [Linting reference](https://monochange.dev/book/reference/linting) — `monochange check` rules and presets

## License

Released into the public domain under the [Unlicense](https://github.com/monochange/monochange/blob/main/license).
