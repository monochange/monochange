# Remove Deno and JSR support in monochange 1.0.0

## Problem statement

Deno and JSR support is deprecated. Deno's maintainers will end official development of the Deno runtime one year after [Deno joined Cloudflare](https://deno.com/blog/cloudflare), so monochange is no longer investing in the ecosystem. The deprecation is announced by `.changeset/deprecate-deno-jsr-support.md`: Deno packages still discover, version, sync, and publish exactly as before, a `tracing` warning fires whenever monochange discovers or loads a Deno package, and Deno/JSR no longer appear as a supported ecosystem in the CLI, MCP server, docs, or bundled agent skill. This plan schedules and details the complete removal, executed as part of the 1.0.0 release work.

## Scope and non-goals

In scope:

- delete the `monochange_deno` crate and every Deno/JSR dispatch, schema surface, config field, fixture, test, eval scenario, and documentation mention
- ship a 1.0.0 migration guide so repositories with Deno packages know exactly what to change

Non-goals:

- changing how the remaining ecosystems (Cargo, npm, Dart/Flutter, Python, Go, GitHub Actions, Swift, CocoaPods, Gradle) behave
- rewriting history: historical release records, tags, and published `monochange_deno` versions stay as they are
- removing the Deno-flavoured analyzer configuration inside `monochange_ecmascript` unless nothing else still uses it (decide during execution)

## Affected files and crates

Verified to exist in the tree as of the deprecation change:

- `crates/monochange_deno` — the Deno adapter crate
- `crates/monochange` — `deno` Cargo feature/optional dependency on `monochange_deno`; Deno dispatch in `workspace_ops.rs`, `sync.rs`, `versioned_files.rs`, `release_artifacts.rs`, `publish_readiness.rs`, `package_publish.rs`, `prepared_release_cache.rs`, `doctor.rs`, `cli_runtime.rs`; benches `benches/ecosystem_discovery.rs` and `benches/cli_commands.rs`
- `crates/monochange_core` — `Ecosystem::Deno`, `PackageType::Deno`, `EcosystemType::Deno`, `RegistryKind::Jsr`, and their match arms
- `crates/monochange_config` — `WorkspaceConfiguration.deno`, `[ecosystems.deno]` parsing, and validation
- `crates/monochange_publish` — JSR registry client, endpoints, rate limits, and placeholder manifest support
- `crates/monochange_analysis` — Deno analyzer dispatch
- `crates/monochange_classification` and `crates/monochange_classification/schemas/classification.schema.json` — Deno classification surfaces
- `crates/monochange_ecmascript` — Deno-flavoured analyzer configuration and `DENO_CONFIG` cases in `src/__tests__/lib_tests.rs`
- `crates/monochange_lint` — Deno references in lint tests
- `crates/monochange_schema/schemas/monochange.schema.json` and `crates/monochange_schema/schemas/release-record.schema.json` — `deno` enum values and the `ecosystems.deno` property; `SCHEMA_VERSION` in `crates/monochange_schema`
- `crates/xtask/src/lib.rs` — proptest ecosystem name arrays
- `crates/monochange/src/monochange.toml.template` — the `has_deno` init-template context and `[ecosystems.deno]` block
- `fixtures/deno/**`, `fixtures/mixed/**`, `fixtures/tests/**` — Deno parts
- `evals/monochange-skill/` — scenarios, fixtures, harness count, reports
- docs and website: `docs/src/guide/ecosystems.md`, `ARCHITECTURE.md`, `docs/agents/architecture.md`, `docs/agents/testing.md`, `docs/agents/changeset-generation.md`, `CONTRIBUTING.md`, `docs/linting-architecture-roadmap.md`, `examples/publishing-test-lab/*`, `app/crates/monochange_app/src/pages/home.rs`, `app/public/icons/deno.svg`, `app/public/icons/README.md`, `app/PRODUCT.md`
- workspace plumbing: root `Cargo.toml`, `docs/Cargo.toml`, `docs/src/lib.rs`, `monochange.toml`, `codecov.yml`, `scripts/mutation-testing.sh`, `Cargo.lock`

## Ordered checklist

1. Write the breaking changeset and a migration guide `docs/src/guide/migrations/1.0.md` listing every removed config surface (`[ecosystems.deno]`, `type = "deno"`, `registry = "jsr"`), the removed `deno` Cargo feature of `crates/monochange`, and the removed `monochange_deno` crate. The migration is: publish Deno packages with `deno publish` or `npx jsr publish` from your own CI, remove their `[package.<id>]` entries, and delete `[ecosystems.deno]`.
2. Remove `crates/monochange_deno` and the `deno` feature/optional dependency in `crates/monochange/Cargo.toml`; remove `monochange_deno` from the root `Cargo.toml` workspace dependencies, `docs/Cargo.toml`, the `doc_comment::doctest!` line in `docs/src/lib.rs`, `monochange.toml` (`[package.monochange_deno]` and the group member list), `codecov.yml`, and `scripts/mutation-testing.sh`; regenerate `Cargo.lock`.
3. Remove the ecosystem and registry dispatch: `Ecosystem::Deno`, `PackageType::Deno`, `EcosystemType::Deno`, `RegistryKind::Jsr`, and every match arm and `cfg(feature = "deno")` block across `crates/monochange_core`, `crates/monochange_config`, `crates/monochange_publish` (JSR registry client, endpoints, rate limits, placeholder manifest), `crates/monochange` (`workspace_ops.rs`, `sync.rs`, `versioned_files.rs`, `release_artifacts.rs`, `publish_readiness.rs`, `package_publish.rs`, `prepared_release_cache.rs`, `doctor.rs`, `cli_runtime.rs`), `crates/monochange_analysis`, `crates/monochange_classification`, and the lint crates where present.
4. Schemas: drop `deno` from every enum and the `ecosystems.deno` property in `monochange.schema.json`, `release-record.schema.json`, and `classification.schema.json`; advance `SCHEMA_VERSION` and add the migration edge following `docs/plans/active/durable-schema-migrations.md`; regenerate with `cargo xtask schema release update --versioned`; keep older versioned copies under `docs/src/schemas/` frozen.
5. Residue: `WorkspaceConfiguration.deno`, the `has_deno` init-template context and template block, the proptest ecosystem name arrays in `crates/xtask/src/lib.rs`, the benches `crates/monochange/benches/ecosystem_discovery.rs` and `cli_commands.rs`, the ecosystem parser help text in `cli_runtime.rs`, and the `sync.rs` module doc.
6. Tests and fixtures: delete `fixtures/deno/**`, the Deno parts of `fixtures/mixed/**` and `fixtures/tests/**`, the Deno/JSR cases in `crates/monochange/src/__tests__/*_tests.rs` (notably `lib_tests.rs`, `package_publish_tests.rs`, `workspace_ops_tests.rs`, `publish_readiness_tests.rs`, `sync_tests.rs`, `doctor_tests.rs`, `mcp_tests.rs`), the `DENO_CONFIG` cases in `crates/monochange_ecmascript/src/__tests__/lib_tests.rs`, the JSR rate-limit tests in `crates/monochange_publish`, the `RegistryKind::Jsr` test in `monochange_core`, and their snapshots; remove the `deno:` field from `EcosystemSettings`/`WorkspaceConfiguration` struct literals in tests.
7. Evals: delete `evals/monochange-skill/scenarios/deno-adoption-and-version-write.json`, `evals/monochange-skill/scenarios/ecosystem-deno-jsonc-version.json`, and the fixtures `evals/monochange-skill/fixtures/deno-workspace/` and `evals/monochange-skill/fixtures/ecosystem-deno-jsonc/`; update the `safetyChecks.length === 19` assertion in `evals/monochange-skill/lib/__tests__/harness.test.ts`; refresh scenario counts in `evals/monochange-skill/COVERAGE.md`, `README.md`, and `FINDINGS.md`; re-freeze the `baseline` skill variant; keep historical reports and variants as records.
8. Docs and marketing: delete the deprecation notice from `docs/src/guide/ecosystems.md`, the `monochangeDenoCrateDocs` provider block in `.templates/crates.t.md`, the `monochange_deno` row from the `projectCrateCatalog` block in `.templates/project.t.md`, and the remaining Deno/JSR behaviour lines in the skill; run `docs:update` and `docs:check`; website: drop the Deno tile and hero mention in `app/crates/monochange_app/src/pages/home.rs` and re-layout `EcosystemSection` for five tiles, delete `app/public/icons/deno.svg`, update `app/public/icons/README.md` and `app/PRODUCT.md`; update `ARCHITECTURE.md`, `docs/agents/architecture.md`, `docs/agents/testing.md`, `docs/agents/changeset-generation.md`, `CONTRIBUTING.md`, `examples/publishing-test-lab/*`, `docs/linting-architecture-roadmap.md`, and the option-value comments in `monochange.toml` and the init template.
9. Decide the fate of the already-published `monochange_deno` crate on crates.io (leave the last 0.x published; yanking is a maintainer decision), then move this plan to `docs/plans/completed/`.

## Validation

- `devenv shell -- cargo fmt --all -- --check`
- `devenv shell -- lint:all`
- `devenv shell -- test:all`
- `devenv shell -- schema:release:check`
- `devenv shell -- cargo xtask schema release check --versioned`
- `devenv shell -- docs:check`
- `devenv shell -- eval:skill:contract`
- `devenv shell -- monochange step validate`
- `devenv shell -- monochange check`
- a final `git grep -n -iE 'deno|jsr'` limited to history-free paths returns nothing outside historical release records and this plan's own mentions

## Follow-up risks and cleanup notes

- Historical release records under `.monochange/releases/**` contain `deno` packages and `jsr` publications. Record readers must keep accepting the historical enum values, or the schema migration added in step 4 must map them. Verify with `monochange step release-record --from <tag>` on a past release tag before shipping 1.0.0.
- `monochange_ecmascript` keeps its Deno-flavoured analyzer configuration only if something else still uses it; otherwise remove it with the crate-wide cleanup.
- The website tile change is a visual change: check all three breakpoints after re-laying out `EcosystemSection` for five tiles.
- The website homepage was intentionally left unchanged by the deprecation change itself; only this removal plan touches it.
