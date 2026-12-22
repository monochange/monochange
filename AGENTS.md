# AGENTS

`monochange` is a Rust-based release-planning toolkit for monorepos that span multiple package ecosystems.

## Workspace essentials

- Tooling: use `cargo` in the `devenv` shell; repository task commands are exposed as `devenv` scripts. Enter the `devenv shell` before running repo commands (e.g. `devenv shell fix:all`). See https://devenv.sh/blog/2026/05/07/devenv-21-nix-with-zsh-fish-and-nushell-via-libghostty/#__tabbed_1_4
- Fix all warnings: `fix:all`
- Build: `build:all`
- Quality/typecheck: `lint:all`
- Rust builds run through `mbx` (mr boxington), supplied by the devenv shell with its Cargo shim ahead of `cargo` on `PATH`. Dependencies come from a shared content-addressed cache instead of being recompiled per worktree, and `mbx` places `target/` under `~/Library/Caches/mbx/targets` as a symlink. Reclaim disk with `mbx gc` (`mbx gc --dry-run` to preview), never by deleting `target/` or setting `CARGO_TARGET_DIR`.
- Validation: `monochange step validate`
- Patch coverage: every pull request must keep patch coverage at or above 90% for executable changed lines. Add or adjust tests until `coverage:patch` is green.
- Rust unit tests inside crate `src/` trees must live in a `__tests__/` directory next to the module under test, with file names matching `__tests__/<module_name>_tests.rs` (`lib.rs` → `__tests__/lib_tests.rs`, `mod.rs` → `__tests__/mod_tests.rs`). Reference them with `#[cfg(test)] #[path = "__tests__/<module_name>_tests.rs"] mod tests;` instead of inline test modules or sibling `__tests.rs` files. This rule does not apply to integration tests in `<crate>/tests/`; leave those files in the standard integration-test layout.
- `#[cfg(test)]` may only reference a test module and may appear at most once per source file. Keep test-only helpers, imports, state, and re-exports in test files; if helpers must be shared across crates, put them in the test helper crate instead of gating production source with `#[cfg(test)]`. Do not add or use `#[allow(dead_code)]`; move unused or test-only code into test files instead.
- New integration tests must live in `crates/monochange_integration_tests`, use file fixtures instead of dynamically generated fixtures, and use Insta snapshots for integration output assertions.
- Snapshot readability: JSON snapshots must not embed multiline strings with escaped `\n` sequences. Redact multiline JSON fields as `"[multiline text]"` and add separate string snapshots for the multiline contents.
- Snapshot relevance: `test:cargo` and CI reject unreferenced `.snap` files. Use `snapshot:update` to regenerate snapshots and delete unreferenced snapshot files.
- Shared documentation: use `mdt` ([docs](https://github.com/ifiokjr/mdt)) to reuse doc content in multiple places instead of embedding markdown in source with `include_str!`. Put mdt consumer blocks directly in Rust doc comments so rustdoc, READMEs, and the docs site render one provider block; see [Documentation workflow](docs/agents/documentation.md).

## Naming convention

- The project name is always written in **all lowercase**: `monochange`.
- Never use `MonoChange`, `Monochange`, or `MONOCHANGE` in prose, docs, comments, or string literals.
- Issue titles must use sentence case, must not end with a full stop, and must not use conventional-commit prefixes such as `feat:` or `fix:`.
- Pull request titles must use conventional-commit style prefixes.
- Commit titles must use conventional-commit style prefixes.
- **Rust code exception**: standard Rust naming conventions apply.
  - Structs and enums may use PascalCase (e.g. `MonochangeError`, `MonochangeResult`).
  - Constants use UPPER_SNAKE_CASE (e.g. `MONOCHANGE_VERSION`).
  - Variables and functions use snake_case (e.g. `monochange_config`).

## Git rules

- Always GPG sign commits with `git commit -S` so commits show as verified on GitHub.
- Never use `--no-verify` with `git commit` or `git push`.
- Never change `commit.gpgsign` in local, global, or workspace git config.
- The only allowed exception is during `git rebase` workflows when a rebase continuation or amend step would otherwise block on hooks/editor behavior.

## Repository artifacts

- Only `.monochange/local/` may be gitignored. Never add `.monochange/` as a whole to `.gitignore`, and never add a broader pattern that also matches `.monochange/releases/`.
- The rest of `.monochange/` is committed release state. `.monochange/releases/<id>/release.json` release records, `.monochange/prerelease-state.json`, and each cohort's `.monochange/prerelease-state/<cohort>.json` are read from git history by `CommitRelease`, `publish-readiness`, `tag-release`, and provider release automation, so ignoring them makes releases unpublishable.
- `.monochange/local/` is the only home for local artifacts. monochange adds it to `.git/info/exclude` automatically; do not fix local noise by ignoring the parent directory.

## Agent authority limits

These operations are **strictly prohibited** for the agent and must only be performed by a human maintainer:

- **Never publish any package** to any registry (crates.io, npm, JSR, PyPI, pub.dev, etc.), whether via automated workflow, manual CLI command, or by using local credentials stored on the machine.
- **Never merge a release PR** (e.g. PRs titled `chore(release): prepare release`). These are managed by the automated release workflow and must not be merged by the agent.
- **Never push directly to `main`** or any protected branch. All changes must go through a pull request.
- **Never trigger release or publish workflows** (`release.yml`, `publish.yml`, `docs-release.yml`, etc.) manually.
- **Never use local credentials** (cargo tokens, npm tokens, GitHub tokens, OIDC tokens, etc.) to perform any registry-side operation.
- **Never create, delete, or modify tags or releases** on GitHub.
- **Never add the `no-changeset-required` label** to an issue or pull request. Only Ifiok Jr. may decide that a change does not need a changeset and apply this label.

The agent must only write code, open and update pull requests, review code, run tests, and perform other development tasks. Release and publish operations are the sole responsibility of the human maintainer.

## Classification and changeset writing

- Start release planning by running `monochange change classify --base "$PR_BASE_SHA" --head "$PR_HEAD_SHA" --detection-level semantic --format json --dependency-propagation public` for the actual PR endpoints. Read `breaking_changes` when present. For older reports, inspect package decisions, findings, and existing changesets. Check released compatibility before choosing a bump. See [Changeset generation](docs/agents/changeset-generation.md#classify-before-choosing-release-intent).
- Rerun classification after pushes and base updates. Before merging, require a dedicated breaking changeset with migration guidance for a confirmed break, or a specific explanation committed with the change and written maintainer review of the exact revision for a disputed result.
- Treat every `.changeset/*.md` file as one audience-specific release-note entry. All targets in that file must resolve to the same changelog stream.
- Choose the audience independently of package type. Applications can use developer streams for deployment or CI and product streams for visible behavior. See [Audience selection](docs/agents/changeset-generation.md#audience-selection) before writing notes; operator-only changes need no product entry.
- Types without an explicit `stream` belong to the built-in `default` stream, which is normally developer-facing. Custom streams such as `user` are declared in `monochange.toml` and reached through their configured types.
- When one code change matters to developers and users, write two changesets: one with precise API, function, migration, or operational detail in the default stream, and one with product-language outcomes in the user stream. Do not duplicate the same prose.
- Developer notes should name the affected API or behavior and include actionable migration/config examples. User notes should describe the visible outcome, who benefits, and any action the user must take; omit internal function names and implementation detail.
- For mobile apps, use a configured `native` major type when native binaries or app-store distribution are required. Use a configured `app_feature` minor type for changes eligible for a Shorebird release. The configured type—not subjective wording—must drive this release decision.
- Run `monochange step validate` for configuration and target errors, then inspect `monochange step prepare-release --dry-run --format json`. Release preview rejects mixed-stream files; validation alone does not. The manifest records `output` and `stream` for every rendered artifact, making the release decision auditable.
- Use `monochange notes --output <id> [--target <package-or-group>]` to inspect one configured artifact without changing versions, changesets, or configured changelog files. Redirect stdout or pass `--file <path>` when CI needs a durable artifact; never scrape a prepared changelog file as a substitute for selecting its named output.

## Task-specific guidance

- [Tooling and commands](docs/agents/tooling.md)
- [Workflow expectations](docs/agents/workflow.md)
- [GitHub templates](docs/agents/github-templates.md)
- [Testing requirements](docs/agents/testing.md)
- [Documentation workflow](docs/agents/documentation.md)
- [Feedback widget integration](docs/agents/feedback-widget.md)
- [Architecture boundaries](docs/agents/architecture.md)
- [Product and architecture rules](docs/agents/product-rules.md)
- [Rust quality and safety](docs/agents/rust-quality.md)
- [Coding style](docs/agents/coding-style.md)
- [Changeset quality](docs/agents/changeset-quality.md)
- [Downstream release rollout](docs/agents/downstream-rollout.md)
- [Plans and execution notes](docs/plans/README.md)
