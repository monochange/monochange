# `monochange`

<!-- {=projectBrandLogo:"https://raw.githubusercontent.com/monochange/monochange/main/assets"} -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-dark-280.png">
  <img src="https://raw.githubusercontent.com/monochange/monochange/main/assets/logo-280.png" alt="monochange" width="280" height="171">
</picture>

<!-- {/projectBrandLogo} -->

<br />

<!-- {=crateReadmeBadgeRow:"monochange"} -->

[![Crates.io](https://img.shields.io/badge/crates.io-monochange-orange?logo=rust)](https://crates.io/crates/monochange) [![Docs.rs](https://img.shields.io/badge/docs.rs-monochange-1f425f?logo=docs.rs)](https://docs.rs/monochange/) [![CI](https://github.com/monochange/monochange/actions/workflows/ci.yml/badge.svg)](https://github.com/monochange/monochange/actions/workflows/ci.yml) [![Coverage](https://codecov.io/gh/monochange/monochange/branch/main/graph/badge.svg?flag=monochange)](https://codecov.io/gh/monochange/monochange?flag=monochange) [![License](https://img.shields.io/badge/license-Unlicense-blue.svg)](https://opensource.org/license/unlicense)

<!-- {/crateReadmeBadgeRow} -->

<br />

<!-- {=releaseBumpPropagationReadme} -->

Dependency-driven version bumps are declarative too. Packages and groups declare what their own changes mean for dependents with `bump_propagation`: `"inherit"` matches the source's bump (optionally clamped by `bump_propagation_max`), and fixed severities (`none`/`patch`/`minor`/`major`) act as floors. Resolution is most-specific-first (package beats group beats defaults), so a breaking change in one core package can reach every dependent without hand-authoring a dependent bump.

<!-- {/releaseBumpPropagationReadme} -->

<!-- {=monochangeCrateDocs} -->

`monochange` is the top-level CLI and orchestration library for the workspace.

Reach for this crate when you want one API and CLI surface that discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, `CocoaPods`, Gradle, and GitHub Actions, plans synchronized releases, checks manifests, evaluates conditional CI gates, and exposes MCP tools and an offline agent skill from one `monochange.toml` config.

## Why use it?

- coordinate one release-planning, linting, and publishing model across multiple ecosystems
- expose discovery, change classification, changeset authoring, release preparation, and CI gating as both commands and library calls
- connect configuration loading, package discovery, graph propagation, semantic analysis, and hosting providers in one place

## Best for

- running the `monochange` CLI locally and in CI release workflows
- embedding the end-to-end planner instead of wiring lower-level crates together yourself
- shipping an offline-accessible agent skill (`monochange skill`) and stdio MCP server (`monochange mcp`) alongside the CLI

## Key commands

```bash
monochange init
monochange step validate
monochange discover --format json
monochange create --package monochange --bump patch --reason "describe the change"
monochange preview --diff
monochange skill
monochange mcp
```

## Responsibilities

- aggregate all supported ecosystem and source-provider adapters
- load `monochange.toml`, `.monochange/overrides.toml`, and `.changeset/*.md`
- expose short built-ins (`create`, `discover`, `preview`, `prepare`, `next`, `publish`, `affected`, `diagnose`), binary commands (`init`, `format`, `check`, `lint`, `versions`, `change`, `changeset`, `api`, `analyze`, `notes`, `ci`, `gh`, `snapshot`, `doctor`, `skill`, `subagents`, `mcp`, `completions`), and immutable `monochange step <name>` commands
- execute config-defined `[cli.*]` workflows as `monochange run <name>`
- render discovery, release plans, release records, and diagnostics in text, Markdown, or JSON (with `--jq` filtering)
- preview or execute hosted releases, release requests, frozen release cuts, and multi-registry package publishes
- expose JSON-first MCP tools and the bundled offline agent skill for AI-assisted workflows

<!-- {/monochangeCrateDocs} -->
