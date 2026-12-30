---
name: monochange
description: Use the monochange CLI and MCP tooling to configure monorepo package versioning, set up independent release tracks with separate release PRs per app, service, or SDK (cohorts), deploy merges to staging and graduate commits to production, create changesets, preview releases, lint manifests, classify API and CLI diffs, gate conditional CI jobs, publish packages, and integrate feedback SDKs. Use when working with monochange.toml, .monochange/overrides.toml, .changeset/*.md, [cli.*] workflows, [ci] gatekeeper rules, manifest linting, release records, or the monochange MCP server.
---

# monochange

Use this skill to operate `monochange` in a repository, author `monochange.toml`, classify changes, write changesets, configure CI gating, or integrate `monochange` automation and feedback components.

`monochange` coordinates releases, manifest lints, semantic change classification, and conditional CI across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions from one `monochange.toml`.

Inspect configuration first, prefer JSON and dry-run output while planning, and record release intent in `.changeset/*.md` files. Carry out local changes the user requested while respecting the repository's restrictions on commits, provider actions, tags, and registry publishing. A request to prepare release files does not authorize publishing.

## Classify first and check before merge

For a pull request, start release planning with semantic classification against its actual base and head. Use the CLI when a package registers a CLI snapshot. In CLI JSON or the MCP `report`, start with the top-level `breaking_changes` list when present. For older reports, read package decisions, findings, and existing changesets. Base release intent on the net PR and its release-relative evidence. [Classification workflow](skills/change-classification.md)

Rerun classification after each push and before merging. Stop for confirmed breaks until a dedicated breaking changeset explains the migration. For a disputed result, require a specific explanation in the revision under review, backed by a test or tracked decision note, and written maintainer review of that revision. Check behavioral and generated contracts even when the analyzer reports no break.

## Source-of-truth rules

- Read `monochange.toml` (and `.monochange/overrides.toml` if present) before recommending commands. Configured `[cli.<name>]` workflows run as `monochange run <name>` and differ per repository.
- Do not assume `discover`, `change`, `release`, or `publish` exist as `[cli.*]` workflows in every repository. Invoke `monochange run <name>` only when `monochange help` lists it.
- Built-in short commands (`create`, `discover`, `config`, `next`, `preview`, `prepare`, `affected`, `diagnose`, `publish packages|readiness|placeholder`) and `monochange step <name>` commands work in every repository without `[cli.*]` boilerplate.
- When authoring `[cli.*]` workflows, command inputs are explicit per step: list `inputs = ["name"]` to pass an input through unchanged, or use the map form for overrides and templates.
- Prefer configured package ids from `monochange.toml` over native manifest names. Target leaf package ids unless the change is intentionally owned by an entire group.
- Python own-version writing requires a typed `versioned_files` entry for `pyproject.toml` with `fields = ["version"]` (both PEP 621 `[project]` and Poetry `[tool.poetry]`). See [skills/configuration.md](skills/configuration.md).
- `monochange versions sync --strategy exact|caret|compatible` never writes `~` or `=`. Custom release prefixes require typed `versioned_files` entries targeting the manifests to change; `[ecosystems.<name>].dependency_version_prefix` supplies their default.
- Register package CLIs under `[package.<id>].cli = { name, snapshot }` so change classification diffs the command surface against `.monochange/cli-snapshots/<name>.json`. Refresh baselines with `monochange snapshot --package <id> --save`.
- Gate CI on a dry-run publish check (`monochange publish packages --dry-run`), ideally also against a local simulated release commit, so unpublishable changes never merge.
- Never publish with local credentials on behalf of a user unless they explicitly own that operation and project rules allow it.
- Gitignore only `.monochange/local/`. Never ignore `.monochange/` as a whole — `.monochange/releases/<id>/release.json`, `.monochange/prerelease-state.json`, `.monochange/prerelease-state/`, `.monochange/overrides.toml`, `.monochange/cli-snapshots/`, and `.monochange/ci-memory.json` are committed repository state.

## Fast workflow

1. Check whether `monochange.toml` exists, then inspect it with `monochange config` and `monochange help`. For new setups, read [skills/adoption.md](skills/adoption.md).
2. Run `monochange change classify --base "$PR_BASE_SHA" --head "$PR_HEAD_SHA" --detection-level semantic --format json --dependency-propagation public` with the PR's commit SHAs. Use `monochange_classify_changes` as a fallback when the CLI is unavailable. MCP skips external CLI snapshot emitters.
3. Inspect packages, groups, and dependency edges with `monochange discover --format json` (or `monochange_discover`).
4. Read existing `.changeset/*.md` files first so you update, merge, or remove related intent instead of duplicating it. Check `[changelog.streams]`, `[changelog.types]`, and `[changelog.outputs]` to pick the right audience stream, then author with `monochange create` (or `monochange_change`, or manual `.changeset/*.md`). Follow [skills/changesets.md](skills/changesets.md).
5. Preview versions, changelogs, and diffs safely without writing files: `monochange next --format json` and `monochange preview --diff` (or `monochange run release --dry-run --diff` if configured). When `[cohort.*]` tables exist, use `monochange preview --cohort all` or `--cohort <id>` instead. Preview is what rejects mixed-stream changeset files.
6. Extract a named release-note output for review or delivery with `monochange notes --output <id> [--target <id>] [--file <path>]`.
7. Validate configuration, lints, and API evidence: `monochange step validate`, `monochange check`, and `monochange changeset validate --api`.
8. When local preparation is explicitly requested, run `monochange prepare` (or the repository's configured release workflow) and review the diff. Keep commit, tag, hosted release, and registry publishing within explicit authorization.

## Topic routing

Read any topic offline with `monochange skill read <topic>`, or open the file directly:

| Task                                                                                  | Topic / File                                                                                          |
| ------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| Full index of focused skill modules                                                   | `readme` — [skills/readme.md](skills/readme.md)                                                       |
| Built-in commands, step commands, `[cli.*]` composition, `versions`                   | `commands` — [skills/commands.md](skills/commands.md)                                                 |
| Independent release tracks: separate release PRs per app, service, or SDK (cohorts)   | `configuration` — [Release cohorts](skills/configuration.md#release-cohorts); CI: `release-workflows` |
| `monochange.toml`, `.monochange/overrides.toml`, groups, streams, versioned files     | `configuration` — [skills/configuration.md](skills/configuration.md)                                  |
| Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, Actions | `ecosystems` — [skills/ecosystems.md](skills/ecosystems.md)                                           |
| Changeset syntax, audience streams, `caused_by`, lifecycle                            | `changesets` — [skills/changesets.md](skills/changesets.md)                                           |
| Release-note style by artifact type & practical writing examples                      | `artifact-types`, `changeset-guide`                                                                   |
| Release-aware API & CLI change classification and severity decisions                  | `change-classification` — [skills/change-classification.md](skills/change-classification.md)          |
| `[lints]` presets, `monochange check`, autofixes, scoped overrides                    | `linting` — [skills/linting.md](skills/linting.md)                                                    |
| Rolling release PRs, frozen cuts (`strategy = "cut"`), GitHub App, Actions, repair    | `release-workflows` — [skills/release-workflows.md](skills/release-workflows.md)                      |
| Deploy every merge to staging, graduate commits to production                         | `release-workflows` — [section](skills/release-workflows.md#staging-and-production-graduate-a-commit) |
| Publish readiness, placeholder bootstrap, rate limits, resume, multi-package CI       | `multi-package-publishing` — [skills/multi-package-publishing.md](skills/multi-package-publishing.md) |
| OIDC trusted publishing for npm, crates.io, pub.dev, and PyPI                         | `trusted-publishing` — [skills/trusted-publishing.md](skills/trusted-publishing.md)                   |
| Conditional CI gatekeeper (`monochange ci`), rigor/default matrix, verification       | `ci-gatekeeper` — [skills/ci-gatekeeper.md](skills/ci-gatekeeper.md)                                  |
| Stdio MCP server (`monochange mcp`), 12 tools, best practices, subagents              | `mcp` — [skills/mcp.md](skills/mcp.md)                                                                |
| Product feedback SDKs (Web, React Native, Flutter), iframe, and feedback worker       | `feedback` — [skills/feedback.md](skills/feedback.md)                                                 |
| Onboarding a repository to `monochange`                                               | `adoption` — [skills/adoption.md](skills/adoption.md)                                                 |
| End-to-end operating guide                                                            | `reference` — [skills/reference.md](skills/reference.md)                                              |
| Copyable agent-grade scenario walkthroughs                                            | `example-readme` — [examples/readme.md](examples/readme.md)                                           |

## Verified command inventory

Built-in commands in `monochange`:

- **Release**: `next` / `next-versions`, `create`, `preview`, `prepare`, `publish packages|readiness|placeholder`, `affected`, `diagnose`
- **Workspace**: `init`, `format`, `discover`, `config`, `check`, `versions list|sync` (bare `monochange versions` is read-only), `lint list|explain|new`, `doctor`, `migrate`
- **Change analysis**: `change classify`, `changeset validate`, `api diff`, `analyze`, `notes`
- **Automation & agents**: `run <workflow>`, `step <step-name>`, `gh workflow run`, `command`, `mcp`, `skill [read|install]`, `subagents`, `snapshot`, `ci decide|verify|check|analytics|history|auth`, `completions`, `help`

All 22 built-in `monochange step <name>` commands:

`config`, `validate`, `discover`, `display-versions`, `create-change-file`, `prepare-release`, `commit-release`, `verify-release-branch`, `publish-release`, `placeholder-publish`, `publish-packages`, `plan-publish-rate-limits`, `open-release-request`, `comment-released-issues`, `affected-packages`, `diagnose-changesets`, `release-record`, `publish-readiness`, `tag-release`, `retarget-release`, `sync-release`, `open-sync-request`. (`Command` is valid only inside `[cli.<name>].steps`.)

## MCP tools (`monochange mcp`)

<!-- {=mcpToolsList} -->

- `monochange_validate`: validate `monochange.toml` and `.changeset` targets
- `monochange_discover`: discover packages, dependencies, and groups across the repository
- `monochange_diagnostics`: inspect pending changesets with git and review context as structured JSON
- `monochange_change`: write a `.changeset` markdown file for one or more package or group ids
- `monochange_release_preview`: prepare a dry-run release preview from discovered `.changeset` files
- `monochange_release_manifest`: generate a dry-run release manifest JSON document for downstream automation
- `monochange_affected_packages`: evaluate changeset policy from changed paths and optional labels
- `monochange_lint_catalog`: list registered manifest lint rules and presets
- `monochange_lint_explain`: explain one manifest lint rule or preset
- `monochange_analyze_changes`: analyze git diff state and return ecosystem-specific semantic changes
- `monochange_classify_changes`: compare the pull request and latest release, then return evidence-backed package bumps
- `monochange_validate_changeset`: validate one changeset against the current semantic diff

<!-- {/mcpToolsList} -->

All tools except `monochange_change` are read-only or dry-run. Read `monochange skill read mcp` (or [skills/mcp.md](skills/mcp.md)) for tool schemas, the `skip_cli_snapshots` caveat, and MCP vs. CLI best practices.

## Semantic SemVer guardrails

`monochange change classify` reports `decision.proposed_changeset_bump` for the pull request and `decision.release_floor` for all changes since the latest release. Compare both when assessing these changes.

- a confirmed incompatibility with a released public API or CLI, including a removed package, requires `major` release intent;
- added public API or CLI surface implies at least `minor`;
- dependency or metadata updates are typically `patch` context.

Declare breaking intent for pre-1.0 packages too. monochange applies the pre-1.0 version shift when planning the release. Inspect `coverage.checks` and partial or advisory gaps before finalizing release intent. For targeted two-ref comparisons, use `monochange analyze --package <id> --main-ref <base> --head-ref <head> --format json`.
