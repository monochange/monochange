# Performance, binary size, and bundle size stacked PR series

This plan tracks the stacked PR series addressing the highest-ROI runtime speed, binary size, and web bundle optimizations identified across `monochange/monochange` after PRs #964, #965, and #966.

## Recorded `main` baselines (measured on this runner)

### CLI runtime (`release` profile on this repo)

- `monochange --version`: `3.8 ms`
- `monochange format --check`: `10.6 ms`
- `monochange step validate`: `27.6 ms`
- `monochange step discover --format json`: `190.8 ms` (29,346 syscalls)
- `monochange check`: `152.0 ms` (29,807 syscalls; 3,642 / 4,459 = 81.7% `openat` in `fixtures/`)
- `monochange versions --format json`: `150.1 ms` (34,206 syscalls; 4,538 / 5,305 = 85.5% `openat` in `fixtures/`)
- `monochange step prepare-release --dry-run --format json`:
  - uncached: `258 ms` (`build release plan` `74 ms`, `build versioned file updates` `37 ms`, cache save `93 ms`)
  - cached: `88 ms`

### CLI binary size (`dist` profile, stripped)

- `15.38 MiB` (`16,130,016 B`) from PR #965.

### Website bundles (`scripts/website-size-baseline.json`)

- `site/monochange_app_bg.wasm`: `769,204 B` raw / `304,336 B` gz
- `site/split___home_route_view`: `136,527 B` raw / `59,127 B` gz
- `projects/monochange_projects_web_bg.wasm`: `903,869 B` raw / `346,733 B` gz
- `projects/split___feedback_console_route_view`: `564,131 B` raw / `202,344 B` gz

## Stacked PR order (highest ROI first)

1. **PR 1 (`perf/cli-discovery-lint-release-io`)** — CLI discovery, lint, and release I/O:
   - In-memory workspace member glob matching in `monochange_core` shared across Cargo, npm, Dart, Deno, and Python adapters.
   - Early `fixtures/` pruning and single-read manifest reuse in `monochange_lint` and ecosystem lint suites.
   - Fast configured-package path in `plan_change_file` and reused configuration in `execute_discover_step`.
   - Fix `auto_discover` `.git/` traversal in `monochange_config`.
   - Batch/in-place `DocumentMut` updates in `versioned_files.rs` and single-validate `pnpm-lock.yaml` updates.
   - Scoped `git log` pending changeset pathspecs, scoped `semantic_compatibility_evidence` working-tree probes, parallel input hashing in `prepared_release_cache.rs`, and batch git tag helpers in `release_record.rs`.
   - Lock in CLI runtime budgets via `scripts/benchmark-phase-budgets.json` and `scripts/benchmark-repo-cli.ts`.
2. **PR 2 (`perf/cli-analyzers-and-wrapper`)** — Semantic analyzers, `@monochange/cli` native launcher, and feedback worker streaming:
   - Unlock `cargo-semver-checks` mutex across subprocesses and share a per-endpoint `CARGO_TARGET_DIR`.
   - Precompute directory sets, reuse programs, and batch multi-package runs in TypeScript analyzer.
   - Skip unchanged JS/TS files in `monochange_ecmascript`.
   - Hoist `git tag --merged` and replace $O(L^2)$ tag parser in `monochange_classification`.
   - Add optional POSIX binary swap/hardlink in `@monochange/cli` with safe JS fallback.
   - Stream archive reads in `@monochange/feedback-worker` and add `.pubignore` to `monochange_feedback`.
3. **PR 3 (`perf/cli-binary-size`)** — CLI binary size reduction and size regression gate:
   - Replace `taplo` (single call site) with `toml_edit` formatting.
   - Replace `rmcp` with a lean stdio JSON-RPC 2.0 MCP handler.
   - Replace `oxc_parser` in `monochange_ecmascript` if parity passes 100% of tests.
   - De-monomorphize heavy config/glob/diff hot spots and trim `.crate` tarballs.
   - Add `scripts/cli-binary-size-baseline.json` and `scripts/binary-size.ts check` regression gate.
4. **PR 4 (`perf/web-server-latency-and-n-plus-1`)** — Web app server latency and API amplification:
   - Replace N+1 `feedback_console()` summary calls with a batched stage-count query.
   - Cache GitHub App installation tokens, `/app` requested permissions, and short-TTL org membership checks; deduplicate `/dashboard` fan-out.
   - Wire already-implemented `detect_repositories_release_cut_suggestions` and `list_projects_for_organizations`.
   - Debounce portal `ShareForm` similarity queries, eliminate $O(M^2)$ similarity in `console_view()`, and stop read-only embedded API endpoints from rewriting `state_json`.
   - Add query-count and HTTP-count regression tests.
5. **PR 5 (`perf/web-public-ssr-and-bundles`)** — Public web SSR-only + interactive WASM, server, native, and extension size reductions:
   - Serve static/lightweight public pages without hydrating the 769 KB `site` WASM runtime.
   - Slim `feedback_console` `<ActionForm>` monomorphizations and `ConsoleItem` wire size.
   - Remove `leptoskit_router` server-side native-UI pull (`leptoskit_3d`/`rive`/`yoga`), compress embedded schemas/book assets, and enable size profiles + `wasm_opt` on native & extension.
   - Update `scripts/website-size-baseline.json` and tighten `scripts/website-budgets.json`.
6. **PR 6 (`perf/ci-and-build-pipeline`)** — CI deploy cache and parallel web post-build pipeline:
   - Add BuildKit GHA cache to `.github/workflows/app.yml`.
   - Parallelize `optimize-web-wasm.ts`, `web-assets-plugin.ts`, and `publish-web-site.ts`.
   - Guard Flutter SDK install in `.github/workflows/publish.yml` and remove redundant `prepack` builds.
