# Architecture

`monochange` is optimized around a small set of repo-local source-of-truth documents:

- `AGENTS.md` is the table of contents for agent guidance.
- this file is the top-level architecture map.
- `docs/agents/` holds focused workflow, testing, and boundary rules.
- `docs/plans/README.md` explains how multi-step work is planned, tracked, and archived.

## Crate map

### Embedded feedback and connected agents

- `app/crates/monochange_app_feedback` owns deterministic session, conversation, quota, planning-policy, job, lease, and approval contracts. Network calls and credentials in plaintext never belong in this crate.
- `monochange_app_api::embedded_api` authenticates host backends, client sessions, and workers; applies origin and audience checks; calls a deployment-owned model; and validates returned changes. `github_app::feedback` owns GitHub request shaping for verified commits and draft PRs.
- Embedded and planning state extends the existing versioned feedback document with serde defaults. This deliberately keeps intake, idempotency, quotas, job claims, and approval under one transactional compare-and-swap instead of introducing a second document with a cross-document race. Credential digests persist; credential plaintext is returned once. Model and GitHub calls remain outside retry closures. Large projects retain the existing document-size and contention limitation and should migrate to per-item rows as a separate storage change.
- `packages/monochange__feedback` supplies the framework-independent client and browser widget. `packages/monochange__feedback-react-native` and `packages/monochange__feedback_flutter` provide native UI using the same wire contract. `packages/monochange__feedback-worker` exports pinned repository blobs, holds model credentials locally, confines writes to approved paths, and runs checks only in a container without network or host credentials.
- These app capabilities do not add ecosystem or provider dispatch to the release-planning CLI. The dedicated integration-test crate exercises the feedback domain across its complete lifecycle with file fixtures and Insta snapshots.

### Orchestration layer

- `crates/monochange` is the top-level CLI and library entrypoint.
- It wires commands, MCP tools, release planning, and adapter dispatch together.
- It may orchestrate ecosystem and provider adapters, but it should not absorb adapter-specific parsing, payload shaping, or capability matrices.

### Shared domain layer

- `crates/monochange_core` defines shared domain types, command definitions, release artifacts, and lint contracts.
- `crates/monochange_graph` builds release plans from normalized package and dependency data.
- `crates/monochange_semver`, `crates/monochange_analysis`, and `crates/monochange_classification` provide compatibility, semantic-diff, and evidence-backed change classification.
- `crates/monochange_changelog` renders changelogs and multi-stream release notes from structured change data.
- `crates/monochange_publish` handles registry publishing, placeholder bootstrapping, rate-limit batching, and trusted-publishing capability helpers.
- `crates/monochange_ecmascript` shares `oxc_parser`-based JavaScript/TypeScript export-snapshot and semantic-diff utilities across the npm and Deno adapters.
- `crates/monochange_schema` owns versioned JSON wire contracts and generated JSON Schema assets for `monochange.toml`, `.monochange/overrides.toml`, and release records.
- `crates/monochange_snapshot` owns framework-neutral CLI command-surface snapshots (`clap` extractor + foreign emitters) and semantic diffing.
- `crates/monochange_telemetry` provides the local-only telemetry event sink.
- `crates/monochange_feedback_client` sends product feedback from Rust programs. It depends on no other `monochange` crate, so a game or a browser build does not pull in the release tooling.
- `crates/monochange_test_helpers` shares fixture and assertion helpers across unit tests.

### Adapter layer

- Ecosystem crates own package-manager-specific behavior:
  - `crates/monochange_cargo`
  - `crates/monochange_npm`
  - `crates/monochange_dart`
  - `crates/monochange_python`
  - `crates/monochange_go`
  - `crates/monochange_swift`
  - `crates/monochange_cocoapods`
  - `crates/monochange_gradle`
  - `crates/monochange_deno` (deprecated)
- Source-provider crates own hosted automation behavior:
  - `crates/monochange_github`
  - `crates/monochange_gitlab`
  - `crates/monochange_gitea`
  - `crates/monochange_forgejo`
- `crates/monochange_hosting` shares release-request abstractions across the source providers.

### Configuration and linting support

- `crates/monochange_config` parses, formats, and normalizes `monochange.toml` and `.monochange/overrides.toml`, then delegates adapter-specific validation when behavior depends on a concrete ecosystem or provider.
- `crates/monochange_lint` provides the generic lint engine and `monochange_linting` provides authoring helpers and macros.

### Packages and assistant surfaces

- `packages/monochange__cli` ships the npm CLI wrapper (`@monochange/cli`).
- `packages/monochange__skill` ships the layered agent skill bundle (`@monochange/skill`), synced into `crates/monochange/skill/` for offline CLI access.
- `packages/monochange__feedback`, `packages/monochange__feedback-react-native`, `packages/monochange__feedback_flutter`, and `packages/monochange__feedback-worker` ship the product feedback SDKs and connected agent worker.

## Placement rules

When adding a feature, decide in this order:

1. Is this a shared concept or contract? Put it in `monochange_core`.
2. Is it a planning or graph concern? Put it in `monochange_graph` or `monochange_analysis`.
3. Is it ecosystem-specific? Put it in the relevant ecosystem crate.
4. Is it provider-specific? Put it in the relevant source crate.
5. Is it only command orchestration? Keep it in `crates/monochange`.

## Explicit dispatch points

Direct `SourceProvider` and `EcosystemType` branching is intentionally concentrated in a small number of files.

### Provider dispatch

These files are the reviewed exceptions inside the orchestration/config layers:

- `crates/monochange/src/hosted_sources.rs`
- `crates/monochange/src/release_artifacts.rs`
- `crates/monochange/src/release_branch_policy.rs`
- `crates/monochange/src/release_record.rs`
- `crates/monochange/src/workspace_ops.rs`
- `crates/monochange/src/package_publish.rs`
- `crates/monochange/src/trust_capabilities.rs`
- `crates/monochange_config/src/lib.rs`

### Ecosystem dispatch

These files are the reviewed exceptions inside the orchestration/config layers:

- `crates/monochange/src/versioned_files.rs`
- `crates/monochange/src/workspace_ops.rs`
- `crates/monochange_config/src/lib.rs`

New exceptions should be rare. If one is necessary, document it here and update the architecture check in the same change.

## Feedback loops and legibility

`monochange` treats machine-readable outputs as first-class APIs for agents and CI.

- prefer `--format json` surfaces for automation
- prefer MCP tools over shell scraping when a stable tool exists
- keep docs aligned with the MCP surface and command surface
- keep fixture-first tests and snapshots representative of real workflows

## Plans and long-running work

Complex work should live under `docs/plans/`:

- `docs/plans/active/` for current execution plans
- `docs/plans/completed/` for archived plans
- `docs/plans/tech-debt.md` for recurring cleanup targets and follow-up work

See [docs/plans/README.md](docs/plans/README.md) for the workflow.
