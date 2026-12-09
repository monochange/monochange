---
"@monochange/cli": patch
"@monochange/skill": patch
monochange: patch
monochange_analysis: docs
monochange_cargo: docs
monochange_changelog: docs
monochange_classification: docs
monochange_cocoapods: docs
monochange_config: docs
monochange_core: docs
monochange_dart: docs
monochange_deno: docs
monochange_ecmascript: docs
monochange_forgejo: docs
monochange_gitea: docs
monochange_github: docs
monochange_gitlab: docs
monochange_go: docs
monochange_gradle: docs
monochange_graph: docs
monochange_hosting: docs
monochange_lint: docs
monochange_linting: docs
monochange_npm: docs
monochange_publish: docs
monochange_python: docs
monochange_schema: docs
monochange_semver: docs
monochange_snapshot: docs
monochange_swift: docs
monochange_telemetry: docs
monochange_test_helpers: docs
---

# Revamp CLI help, MCP descriptions, bundled agent skill, and MDT crate docs

Reorganizes and validates the CLI, MCP server, bundled agent skill, and Rust crate documentation against current workspace behavior from shared `mdt` templates:

- **Self-sufficient CLI help and MCP guidance**: Updates root and subcommand `--help` text (`cli.rs`, `cli_after_long_help.md`) and `monochange mcp` tool descriptions (`mcp.rs`) to document all supported ecosystems, the 12 MCP tools, the `skip_cli_snapshots = true` safety boundary, and offline skill commands (`monochange skill`, `monochange skill read <topic>`).
- **Complete 24-file bundled agent skill**: Expands `@monochange/skill` and `crates/monochange/skill/` with dedicated modules for ecosystems (`ecosystems`), MCP integration (`mcp`), rolling/cut release workflows (`release-workflows`), conditional CI gating (`ci-gatekeeper`), and product feedback components (`feedback`), alongside refreshed agent-grade examples (`mixed-workspace`, `mcp-and-ci`).
- **Unified MDT crate documentation**: Moves all publishable crates from `#![doc = include_str!("crate_docs.md")]` to direct `//!` module doc comments synchronized with crate `readme.md` files via `.templates/crates.t.md`, cleans superfluous inline comments, and fixes misplaced rustdoc comments in `monochange_go` and `xtask`.
