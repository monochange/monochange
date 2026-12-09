---
"@monochange/cli": patch
"@monochange/skill": patch
monochange: patch
monochange_analysis: patch
monochange_cargo: patch
monochange_changelog: patch
monochange_classification: patch
monochange_cocoapods: patch
monochange_config: patch
monochange_core: patch
monochange_dart: patch
monochange_deno: patch
monochange_ecmascript: patch
monochange_forgejo: patch
monochange_gitea: patch
monochange_github: patch
monochange_gitlab: patch
monochange_go: patch
monochange_gradle: patch
monochange_graph: patch
monochange_hosting: patch
monochange_lint: patch
monochange_linting: patch
monochange_npm: patch
monochange_publish: patch
monochange_python: patch
monochange_schema: patch
monochange_semver: patch
monochange_snapshot: patch
monochange_swift: patch
monochange_telemetry: patch
monochange_test_helpers: patch
---

# Revamp CLI help, MCP descriptions, bundled agent skill, and MDT crate docs

Reorganizes and validates the CLI, MCP server, bundled agent skill, and Rust crate documentation against current workspace behavior from shared `mdt` templates:

- **Self-sufficient CLI help and MCP guidance**: Updates root and subcommand `--help` text (`cli.rs`, `cli_after_long_help.md`) and `monochange mcp` tool descriptions (`mcp.rs`) to document all supported ecosystems, the 12 MCP tools, the `skip_cli_snapshots = true` safety boundary, and offline skill commands (`monochange skill`, `monochange skill read <topic>`).
- **Complete 24-file bundled agent skill**: Expands `@monochange/skill` and `crates/monochange/skill/` with dedicated modules for ecosystems (`ecosystems`), MCP integration (`mcp`), rolling/cut release workflows (`release-workflows`), conditional CI gating (`ci-gatekeeper`), and product feedback components (`feedback`), alongside refreshed agent-grade examples (`mixed-workspace`, `mcp-and-ci`).
- **Unified MDT crate documentation**: Moves all publishable crates from `#![doc = include_str!("crate_docs.md")]` to direct `//!` module doc comments synchronized with crate `readme.md` files via `.templates/crates.t.md`, cleans superfluous inline comments, and fixes misplaced rustdoc comments in `monochange_go` and `xtask`.
