# Tooling and commands

## Environment

- Enter the reproducible development shell with `devenv shell` before using repo task commands.
- Install workspace tooling with `install:all` when needed.

Rust verification tasks (`test:cargo`, `test:cargo:expensive`, `test:docs`, `test:agent-evals`, `coverage:all`, `snapshot:check`, and `snapshot:update`) default `SSL_CERT_FILE` to the Nix CA certificate bundle. This avoids concurrent macOS trust-store discovery when GitHub test clients initialize TLS, including clients using mocked HTTP endpoints. Set a nonempty `SSL_CERT_FILE` before running a task to use your own certificate bundle; the tasks preserve that value. The default applies only within these tasks.

## Common commands

- `monochange --help`
- `monochange help subagents`
- `monochange subagents pi`
- `monochange mcp`
- `monochange step validate`
- `build:all`
- `lint:all`
- `lint:architecture`
- `lint:leptoskit`
- `test:all`
- `test:agent-evals`
- `test:node`
- `coverage:all`
- `coverage:patch`
- `build:book`

## Useful task-specific commands

### Documentation

- `docs:check`
- `docs:update`

### JSON schemas

- `devenv shell schema:update`: regenerate current schema aliases and fixtures.
- `devenv shell schema:check`: verify current generated assets.
- `devenv shell schema:release:update`: regenerate release aliases and fixtures using the planned schema version; this wrapper does not write versioned copies.
- `devenv shell schema:release:check`: verify release aliases and fixtures.
- `devenv shell cargo xtask schema release update --versioned`: explicitly regenerate the planned version's schema copies and artifact fixtures.
- `devenv shell cargo xtask schema release check --versioned`: verify those versioned assets too.

Schema assets are generated from Rust types and documentation; do not hand-edit them. The schema-assets tests require the current schema and the versioned copy named by `SCHEMA_VERSION` to agree apart from `$id`. When documentation changes an unreleased schema's description, refresh its versioned copy with the explicit `--versioned` command. Preserve already published versioned contracts and older schema assets; a description correction does not require a wire-contract version bump.

### Skill evaluations

- `devenv shell eval:skill --list`: list scenarios and available skill variants.
- `devenv shell eval:skill:contract`: run 22 deterministic contracts without model calls.
- `devenv shell eval:skill --scenario <id> --variant package`: run one agent task; repeat either selector for a cohort.
- `devenv shell eval:skill --scenario <id> --variant shipping-current --variant concise --variant package --repeats 3`: compare installed guidance with repeated runs.
- `devenv shell eval:skill --scenario <id> --variant package --regrade`: grade saved execution without another agent call; outcomes and provenance are required.
- `test:node`: includes evaluation harness unit tests alongside npm tooling tests.

Use `--model`/`MONOCHANGE_EVAL_MODEL`, `--agent-bin`/`MONOCHANGE_EVAL_AGENT_BIN`, and `--timeout` for runtime selection. `--skill-source cli` reads guidance from the evaluated binary and cannot compare installed variants. `MONOCHANGE_EVAL_CLI_PATH` can pin a preserved executable snapshot named `monochange`; there is no fallback to a released PATH binary. See [the harness README](../../evals/monochange-skill/README.md) for authentication, isolation, and reporting requirements.

### Snapshots

- `snapshot:review`
- `snapshot:update`

### Readability and complexity

- `lint:monostyle`: score the repository with monostyle and fail when either the readability or the complexity score drops below 80. CI runs it in the `lint` job.
- `fix:monostyle`: apply monostyle's autofixable whitespace fixes.
- `monostyle check <path> --units`: list the worst-scoring functions in a path as a worklist.
- `monostyle rules`: list every rule and its threshold.

The 80 threshold is a project-wide score, passed as `--fail-under 80`; a `fail-under` key in `monostyle.toml` would instead set a floor for every individual file. Scores come from `monostyle.toml` at the repository root; only set fields override monostyle's defaults, and generated or vendored trees are ignored through `[rules.ignore]`. `lint:monostyle` runs as part of `lint:all`, and `fix:monostyle` runs as part of `fix:all`. The fixes are whitespace-only and deliberately do not conflict with rustfmt, dprint, or oxfmt.

### leptoskit UI component lints

- `lint:leptoskit`: run the official [`leptoskit lint`](https://leptoskit.dev/docs/guide/23-linting.html) rules for every `leptoskit.toml` in the repository (`component_attribute` and `markup_style`, with `markup = "builder"`, denied). The task reads the `leptoskit_cli` pin from `[workspace.metadata.bin]`, verifies every `leptoskit*` package in the app, native, and extension lockfiles resolves from crates.io at that exact version, and reuses a cached `.bin` install only when cargo's `.crates.toml`/`.crates2.json` records the pinned registry source for the `leptoskit` binary. A git-sourced or different-version binary is replaced with a forced `cargo install` of the pinned release. `cargo bin --install` alone can keep a stale binary because cargo-run-bin's install path does not include the source. For a one-off install use `cargo install leptoskit_cli --version "=<version>" --locked`; never install it from a git checkout. Every direct `leptoskit*` dependency in `app/Cargo.toml`, `app/native/Cargo.toml`, and `extension/Cargo.toml` is pinned to the same published version, so `cargo generate-lockfile` keeps the source the guard expects; upgrade by changing all manifest versions, the `[workspace.metadata.bin]` version, and the three lockfiles together in one deliberate change. Keep each workspace's `wasm-bindgen` package family pinned to the exact version embedded in the CLI's `wasm-bindgen-cli-support` (`=0.2.129` today) with direct `wasm-bindgen = "=0.2.129"` dependencies in the wasm-producing crates (`extension` and `app/native/monochange_native_app`); the CLI rejects wasm whose bindgen ABI does not match its embedded version.
- Local one-shot from a project directory: `leptoskit lint --deny-warnings --no-clippy` (workspace `lint:clippy` remains the clippy gate).
- Copy the `[lint]` / `[lint.rules]` block from `app/leptoskit.toml` into each new leptoskit surface (`extension/`, `app/native/`, …).

### leptoskit builds and the managed CLI

- `scripts/leptoskit-cli.sh` is the one resolver for the provenance-verified CLI: it reads the pin from `[workspace.metadata.bin]`, checks the lockfiles, reuses a proven cache, and force-installs the pinned release otherwise. With no arguments it prints the binary path; with arguments it runs the binary. Use it for `build`, `migrate`, and `workspace` commands — never install or resolve the CLI by another path. `scripts/lint-leptoskit.sh` calls the same resolver, so the resolver guard tests (git-source rejection, wrong-version rejection, lock drift, binary ownership, failed install never executing a stale CLI, nightly/stable toolchain keys) cover every consumer.
- `build:web`: build the server and its site with the pinned CLI into a fresh directory under `.monochange/local/web-build/<run>/`, then make the result `app/target/site` (`build:web --release` for the size/benchmark gates). A failed build leaves the last good site untouched. The configuration is `app/leptoskit.toml`. The website has no browser package: every page is HTML from the server, so `build.client_package` stays unset. `leptoskit.workspace.toml` at the repository root declares website, native, and extension; `leptoskit workspace check` validates configuration only and is never deployment evidence.
- The `[[plugins]]` tooling plugin (`scripts/leptoskit-plugin/web-assets-plugin.ts`) runs inside `leptoskit build` on the documented JSON stdin/stdout process protocol, before the build precompresses its output: it compiles the Tailwind sources to `pkg/site/monochange_app.css` and subsets the source fonts to WOFF2 using `pyftsubset` with Brotli support. It resolves as `leptoskit-plugin-monochange-web-assets` on PATH (the shim beside `web-assets-plugin.ts` locates the TypeScript plugin through symlinks; the devenv profile, CI, and Docker provide it). Missing tools fail the build loudly.
- The document shell inlines the fixed `app/crates/monochange_app/src/theme-init.js` before styles to restore the saved theme before paint. A Content Security Policy can allow this script with `'sha256-auJasmmcVlideW7zAfN089BPB1b5e53p6WV8IpoxQk0='` in `script-src`. The Node test verifies the hash against the source file.
- `leptoskit generate deploy` refuses this workspace: `monochange_core`, `monochange_github`, and `monochange_hosting` are path dependencies outside the `app/` workspace, and the exporter requires all path deps inside it (moving or vendoring them is explicitly out of scope). The hand-maintained Dockerfile documents this and builds/verifies the same registry-pinned CLI instead; a refused generation is not a generated deployment.

`lint:leptoskit` runs as part of `lint:all`, the CI lint job, and `lint:push` when that full suite is run manually.

## Git hooks

The pre-commit hook scans staged changes for secrets with `gitleaks` and runs `lint:format`. The pre-push hook runs `lint:pre-push` (`scripts/lint-pre-push.sh`), which scans only the outgoing commits for secrets and checks formatting for their changed files. `devenv shell` installs a project hook wrapper around prek's generated hook: it captures the complete raw ref input fail-closed, runs prek's configured hooks, and invokes `lint:pre-push` directly when prek skips its hook (for example based on remote-tracking refs or deletions). It preserves other configured hooks and does not modify custom, symlinked, or global hooks. Existing-ref updates use Git's old destination oids from the push input; new refs use the exact push URL Git supplies for that pre-push invocation (passed through the installed wrapper to both prek and fallback, never re-resolved from remote config) with a 10s timeout and no prompts or URL diagnostics, prioritize `HEAD`, sample at most 1024 advertised objects, and filter to locally present commits in one `git cat-file --batch-check`. Missing URL or query failure, or no verified baseline, falls back to scanning the full pushed history conservatively; no `refs/remotes` refs are used as exclusions. Formatted files are read from committed blobs through NUL-delimited `git diff -z`/`git log -z` paths into an isolated snapshot. Malformed or unreadable inputs and capture failures fail closed. It does not run the rest of `lint:push`; those checks run in the CI `lint` job (and the `security` job for `lint:workflows`). Run `lint:push` or `lint:all` by hand when you want the full local lint suite before pushing. `bash tests/test-pre-push.sh` creates disposable local repositories with local bare remotes, installs the latest hook wrapper there through the real installer, uses the normal signed commit identity, and does not change real project or shared hooks.

### Autofix

- `fix:all`
- `fix:clippy`
- `fix:format`
- `fix:monostyle`
